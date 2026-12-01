//! O painel flutuante da fila: 334 px, 8 da borda direita,
//! raio 12, totalmente opaco, do topo (sob a top bar) até acima da player
//! bar. UMA área de rolagem com o History (mais novo no fim, esmaecido),
//! "Playing from" com Clear, a faixa tocando, "Playing next" com a
//! lixeira e "Next up from <contexto>".
//!
//! As regras interativas do painel: o clique numa linha de
//! *Next up* pula PARA ela (o segundo clique de um duplo é ignorado), o X
//! (e o "Remove from queue" do menu de faixa, o `…` e o clique direito de
//! cada linha) tira uma ocorrência, o arraste reordena dentro da própria
//! seção (*Playing next* e *Next up*; entre seções é recusado; em
//! *Next up* só as linhas da rodada atual — as da volta do Repeat all
//! não arrastam nem recebem drop) e o Clear
//! só esvazia a fila manual. O History é do app
//! (a fila do motor só entrega a tocando e o que vem) e mora no
//! [`Player`], que o guarda com a sessão; o painel só o mostra e pede
//! a volta (`replay_history`).
//!
//! "Save as a playlist" abre o diálogo de criar com a faixa tocando e o
//! que vem, na ordem em que o painel mostra (sem repetir).

use std::collections::HashSet;
use std::time::{Duration, Instant, SystemTime};

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, AppContext, Context, Entity, InteractiveElement, IntoElement, ObjectFit,
    ParentElement, Render, ScrollEvent, ScrollHandle, StatefulInteractiveElement, Styled,
    StyledImage, Subscription, Window, div, px,
};
use tidalgpui_engine::{QueueView, Track as EngineTrack};
use tidalgpui_model as model;

use crate::messages;
use crate::player::Player;
use crate::router::{Route, Router};
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{layout, radius, space, typography};

use super::track_menu::{self, QueueRow, TrackMenu};
use super::{dialogs, icon, toast, with_text_style};

/// Largura do painel, como o TIDAL desktop mede.
pub const PANEL_WIDTH: f32 = 334.0;
/// A margem até a borda direita da janela.
pub const PANEL_MARGIN: f32 = 8.0;
/// O raio dos cantos.
pub const PANEL_RADIUS: f32 = 12.0;
/// O painel começa logo abaixo da top bar e termina 20 px acima da
/// player bar.
pub const PANEL_TOP_GAP: f32 = 4.0;
pub const PANEL_BOTTOM_GAP: f32 = 20.0;
/// Quanto a página recua para o painel não cobri-la: a largura do painel,
/// a margem da direita e o vão de 8 px.
pub const PAGE_RESERVE: f32 = PANEL_WIDTH + PANEL_MARGIN + 8.0;
/// A linha do painel e a capa (TIDAL desktop).
pub const ROW_HEIGHT: f32 = 60.0;
pub const ROW_COVER: f32 = 44.0;

/// O History é mais apagado que o resto (opacidade 0.55).
const HISTORY_DIM: f32 = 0.55;
/// A janela em que o segundo clique de um duplo clique é ignorado: o
/// primeiro já tocou e a linha saiu; o segundo cairia na seguinte.
const DOUBLE_CLICK_GUARD: Duration = Duration::from_millis(400);
/// O espaço entre as seções do painel.
const SECTION_GAP: f32 = 16.0;

const ROW_TITLE: typography::TextStyle = typography::TextStyle {
    size: 14.0,
    line_height: 20.0,
    weight: 600,
    uppercase: false,
    letter_spacing: 0.0,
};
const ROW_ARTIST: typography::TextStyle = typography::TextStyle {
    size: 12.0,
    line_height: 18.0,
    weight: 400,
    uppercase: false,
    letter_spacing: 0.0,
};
const PANEL_TITLE: typography::TextStyle = typography::TextStyle {
    size: 18.0,
    line_height: 24.0,
    weight: 700,
    uppercase: false,
    letter_spacing: 0.0,
};

/// O `QueueFollow`: recém-aberto, o painel mostra "Playing from" no topo
/// e o mantém ali quando a faixa
/// muda; o primeiro scroll do usuário solta a âncora de vez.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueueFollow {
    active: bool,
}

impl Default for QueueFollow {
    fn default() -> Self {
        Self { active: true }
    }
}

impl QueueFollow {
    /// O painel abriu de novo: a âncora volta.
    pub fn reopen(&mut self) {
        self.active = true;
    }

    /// A faixa mudou: ainda seguramos "Playing from" no topo?
    pub fn keeps_playing_from(&self) -> bool {
        self.active
    }

    /// O usuário rolou a lista (≥ 1 px): a âncora solta até reabrir.
    pub fn user_scrolled(&mut self) {
        self.active = false;
    }

    /// Para o teste.
    #[cfg(test)]
    pub fn is_active(&self) -> bool {
        self.active
    }
}

/// O que uma interação do painel pede ao player. Separado do GPUI para os
/// testes fixarem a regra (e para a UI só despachar).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PanelAction {
    /// O clique numa linha de *Next up*.
    SkipToNextUp { id: u64, occurrence: usize },
    /// O X de *Playing next*.
    RemoveQueued { id: u64, occurrence: usize },
    /// O X de *Next up*.
    RemoveNextUp { id: u64, occurrence: usize },
    /// O arraste dentro de *Playing next*.
    ReorderQueued { from: usize, to: usize },
    /// (C5) O arraste dentro de *Next up*.
    ReorderNextUp { from: usize, to: usize },
    /// O Clear/lixeira: só a fila manual.
    ClearQueue,
}

/// De que seção veio o arraste: cada seção só aceita drop da própria.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DragSource {
    Queued(usize),
    NextUp(usize),
}

/// O estado de interação do painel: o guarda do duplo clique e o arraste
/// ativo. As views leem a fila e o History do [`Player`].
#[derive(Debug, Default)]
pub(crate) struct PanelInteractions {
    last_next_up_click: Option<Instant>,
    drag_from: Option<DragSource>,
}

impl PanelInteractions {
    /// Um clique numa linha de *Next up*: o primeiro pula; o segundo de um
    /// duplo clique (dentro de 400 ms) é ignorado, porque a linha já saiu
    /// e o ponteiro agora está na seguinte.
    pub(crate) fn next_up_clicked(
        &mut self,
        id: u64,
        occurrence: usize,
        now: Instant,
    ) -> Option<PanelAction> {
        if self
            .last_next_up_click
            .is_some_and(|last| now.duration_since(last) < DOUBLE_CLICK_GUARD)
        {
            return None;
        }
        self.last_next_up_click = Some(now);
        Some(PanelAction::SkipToNextUp { id, occurrence })
    }

    /// Começa o arraste de uma linha de *Playing next*.
    pub(crate) fn drag_started(&mut self, from: usize) {
        self.drag_from = Some(DragSource::Queued(from));
    }

    /// Começa o arraste de uma linha de *Next up*.
    pub(crate) fn drag_started_next_up(&mut self, from: usize) {
        self.drag_from = Some(DragSource::NextUp(from));
    }

    /// Solta sobre a linha `to` de *Playing next* (o espaço antes dela);
    /// um arraste de outra seção é recusado.
    pub(crate) fn drop_on_playing_next(
        &mut self,
        to: usize,
        queued_len: usize,
    ) -> Option<PanelAction> {
        let DragSource::Queued(from) = self.drag_from.take()? else {
            return None;
        };
        if from >= queued_len || to > queued_len || to == from || to == from + 1 {
            return None;
        }
        Some(PanelAction::ReorderQueued { from, to })
    }

    /// Solta sobre a linha `to` de *Next up* (o espaço antes dela); um
    /// arraste de outra seção é recusado.
    pub(crate) fn drop_on_next_up(&mut self, to: usize, next_up_len: usize) -> Option<PanelAction> {
        let DragSource::NextUp(from) = self.drag_from.take()? else {
            return None;
        };
        if from >= next_up_len || to > next_up_len || to == from || to == from + 1 {
            return None;
        }
        Some(PanelAction::ReorderNextUp { from, to })
    }
}

/// A seção que pinta o realce de alvo de soltura.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DropSection {
    PlayingNext,
    NextUp,
}

/// O realce de alvo vale quando o arraste vem da mesma seção (o `on_drop`
/// da outra o recusa: soltar lá não move nada).
fn accepts(section: DropSection, drag: &QueueDrag) -> bool {
    match section {
        DropSection::PlayingNext => drag.from.is_some(),
        DropSection::NextUp => drag.next_up_from.is_some(),
    }
}

/// O arraste de uma faixa da fila: `from` é a linha em *Playing next*
/// quando o arraste começou nela, `next_up_from` a linha em *Next up*;
/// `None` nos dois para uma faixa vinda de fora (a única que o botão
/// Queue da barra aceita com a seção vazia).
#[derive(Clone)]
pub struct QueueDrag {
    pub track: EngineTrack,
    /// O filtro de conteúdo já decidiu esta faixa no produtor do arraste;
    /// o drop da barra não fura o veredito. Uma linha que já
    /// está na fila passou pelo portão ao entrar (`true`).
    pub allowed: bool,
    pub from: Option<usize>,
    /// A linha em *Next up* quando o arraste começou nela.
    pub next_up_from: Option<usize>,
    /// A capa 160 da faixa, quando o catálogo a conhece.
    pub cover_url: Option<String>,
}

impl Render for QueueDrag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        let ghost_cover: AnyElement = match self.cover_url.clone() {
            Some(url) => crate::image_cache::cover_img(&url)
                .id("queue-drag-cover")
                .w(px(32.0))
                .h(px(32.0))
                .flex_shrink_0()
                .rounded(px(radius::COVER))
                .object_fit(ObjectFit::Cover)
                .test_support()
                .into_any_element(),
            None => div()
                .w(px(32.0))
                .h(px(32.0))
                .rounded(px(radius::COVER))
                .bg(tidal.image_placeholder)
                .into_any_element(),
        };
        h_flex()
            .w(px(220.0))
            .h(px(52.0))
            .items_center()
            .gap(px(space::SCALE[3]))
            .px(px(space::SCALE[3]))
            .rounded(px(radius::REGULAR))
            .bg(tidal.surface_10)
            .opacity(0.92)
            .child(ghost_cover)
            .child(
                v_flex()
                    .min_w_0()
                    .child(
                        with_text_style(div().child(self.track.title.clone()), ROW_TITLE)
                            .text_color(tidal.text_10)
                            .text_ellipsis(),
                    )
                    .child(
                        with_text_style(
                            div().child(self.track.artist.clone()),
                            typography::PARAGRAPH_10,
                        )
                        .text_color(tidal.text_20)
                        .text_ellipsis(),
                    ),
            )
    }
}

/// De que seção é a linha (e o que ela aceita).
#[derive(Debug, Clone, Copy)]
enum RowKind {
    History(usize),
    Current,
    Queued {
        index: usize,
        occurrence: usize,
        queued_len: usize,
    },
    NextUp {
        index: usize,
        occurrence: usize,
        upcoming_len: usize,
        /// Só as linhas da rodada atual arrastam e recebem drop; as da
        /// volta do Repeat all ficam sem os dois (o motor as recusa).
        draggable: bool,
    },
}

/// A capa 160 de uma linha, quando o catálogo conhece a faixa.
fn cover_url(track: &model::Track) -> Option<String> {
    track
        .album
        .as_ref()?
        .cover
        .as_ref()
        .map(|cover| cover.url(160, 160))
}

/// O painel da fila: uma entidade viva da shell, aberta/fechada pelo botão
/// Queue da player bar.
pub struct QueuePanel {
    player: Entity<Player>,
    router: Entity<Router>,
    open: bool,
    follow: QueueFollow,
    interactions: PanelInteractions,
    scroll: ScrollHandle,
    /// A faixa em que a âncora foi posta por último: uma troca de faixa
    /// re-ancora "Playing from" no topo (QueueFollow).
    followed_current: Option<u64>,
    /// O offset que o último `scroll_to_top_of_item` deixou: um offset
    /// diferente no quadro seguinte é scroll do usuário (a roda já solta
    /// na hora; isto cobre a barra de rolagem).
    pinned_offset: Option<f32>,
    /// O pedido de âncora ainda não foi pintado.
    pin_pending: bool,
    /// O player: o painel re-renderiza a cada retrato/History.
    _player: Subscription,
    /// Os downloads: o que baixa muda quais linhas tocam sem rede.
    _downloads: Option<Subscription>,
}

impl QueuePanel {
    pub fn new(player: Entity<Player>, router: Entity<Router>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&player, |_, _, cx| cx.notify());
        let downloads = crate::downloads::shared(cx)
            .map(|downloads| cx.observe(&downloads, |_, _, cx| cx.notify()));
        Self {
            player,
            router,
            open: false,
            follow: QueueFollow::default(),
            interactions: PanelInteractions::default(),
            scroll: ScrollHandle::new(),
            followed_current: None,
            pinned_offset: None,
            pin_pending: false,
            _player: subscription,
            _downloads: downloads,
        }
    }

    /// O botão Queue da barra alterna o painel.
    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        self.open = !self.open;
        if self.open {
            self.follow.reopen();
            self.followed_current = None;
            self.pinned_offset = None;
            self.pin_pending = false;
        }
        cx.notify();
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Fecha pelo X do cabeçalho.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.open {
            self.open = false;
            cx.notify();
        }
    }

    /// Despacha a ação que a UI montou.
    fn apply(&mut self, action: PanelAction, cx: &mut Context<Self>) {
        match action {
            PanelAction::SkipToNextUp { id, occurrence } => {
                self.player
                    .update(cx, |player, cx| player.skip_to_next_up(id, occurrence, cx));
            }
            PanelAction::RemoveQueued { id, occurrence } => {
                self.player
                    .update(cx, |player, cx| player.remove_queued(id, occurrence, cx));
            }
            PanelAction::RemoveNextUp { id, occurrence } => {
                self.player.update(cx, |player, cx| {
                    player.remove_from_queue(id, occurrence, cx)
                });
            }
            PanelAction::ReorderQueued { from, to } => {
                self.player
                    .update(cx, |player, cx| player.reorder_queued(from, to, cx));
            }
            PanelAction::ReorderNextUp { from, to } => {
                self.player
                    .update(cx, |player, cx| player.reorder_upcoming(from, to, cx));
            }
            PanelAction::ClearQueue => {
                self.player.update(cx, |player, cx| player.clear_queue(cx));
            }
        }
    }

    /// A ocorrência visível de `id` antes da linha `index` (as bloqueadas
    /// não entram: a fila já as omite do view).
    fn occurrence_before(tracks: &[EngineTrack], index: usize) -> usize {
        let id = tracks[index].id;
        tracks[..index]
            .iter()
            .filter(|track| track.id == id)
            .count()
    }

    /// As duas linhas de texto (título e artista) de uma linha.
    fn row_text(track: &EngineTrack, tidal: &Palette, current: bool) -> AnyElement {
        v_flex()
            .flex_1()
            .min_w_0()
            .child(
                with_text_style(div().child(track.title.clone()), ROW_TITLE)
                    .text_color(if current { tidal.accent } else { tidal.text_10 })
                    .text_ellipsis(),
            )
            .child(
                with_text_style(div().child(track.artist.clone()), ROW_ARTIST)
                    .text_color(tidal.text_20)
                    .text_ellipsis(),
            )
            .into_any_element()
    }

    /// A capa 44 de uma linha: o `img` com a URL do catálogo, ou o
    /// placeholder com o ícone quando o catálogo não conhece a faixa.
    fn row_cover(
        cover_id: &str,
        tidal: &Palette,
        current: bool,
        cover_url: Option<String>,
    ) -> AnyElement {
        match cover_url {
            Some(url) => div()
                .w(px(ROW_COVER))
                .h(px(ROW_COVER))
                .flex_shrink_0()
                .rounded(px(radius::COVER))
                .bg(tidal.image_placeholder)
                .child(
                    crate::image_cache::cover_img(&url)
                        .id(cover_id.to_owned())
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .rounded(px(radius::COVER))
                        .test_support(),
                )
                .into_any_element(),
            None => div()
                .w(px(ROW_COVER))
                .h(px(ROW_COVER))
                .flex_shrink_0()
                .rounded(px(radius::COVER))
                .bg(tidal.image_placeholder)
                .flex()
                .items_center()
                .justify_center()
                .child(icon("music", 16.0).text_color(if current {
                    tidal.accent
                } else {
                    tidal.text_30
                }))
                .into_any_element(),
        }
    }

    /// O X de uma linha futura.
    fn cross(
        &self,
        id: String,
        tidal: &Palette,
        action: PanelAction,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id(id)
            .test_support()
            .w(px(28.0))
            .h(px(28.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.0))
            .cursor_pointer()
            .hover(|style| style.bg(tidal.fill_30))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.apply(action, cx);
            }))
            .child(
                Icon::new(IconName::Close)
                    .with_size(px(14.0))
                    .text_color(tidal.text_20),
            )
            .into_any_element()
    }

    /// Uma linha do painel com as interações da sua seção.
    fn row(
        &self,
        kind: RowKind,
        id: String,
        track: &EngineTrack,
        tidal: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let current = matches!(kind, RowKind::Current);
        // O alvo do arraste: o fundo da linha sob o fantasma.
        let drop_highlight = tidal.fill_30;
        // A faixa do catálogo (a capa) e o menu de faixa vêm da mesma
        // fonte: sem catálogo, a linha leve do motor não tem álbum.
        let catalog = self.player.read(cx).queue_row_track(track);
        let cover = cover_url(&catalog);
        // O menu de faixa: o `…` e o clique direito abrem o mesmo.
        let menu = TrackMenu {
            track: catalog,
            queue_row: match kind {
                RowKind::History(_) | RowKind::Current => None,
                RowKind::Queued { occurrence, .. } => Some(QueueRow::PlayingNext(occurrence)),
                RowKind::NextUp { occurrence, .. } => Some(QueueRow::NextUp(occurrence)),
            },
            player: self.player.clone(),
            router: self.router.clone(),
            offer_block: false,
            playlist_row: None,
        };
        // Abrir o menu não é clicar a linha.
        let more = div()
            .id(format!("{id}-more"))
            .flex_shrink_0()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(track_menu::more_button(
                track_menu::row_trigger(format!("{id}-menu-button"), tidal, 16.0),
                menu.clone(),
                |_, _| {},
            ));
        // Sem rede, a linha sem cópia fica cinza e o clique não a toca.
        let missing = !current
            && self
                .player
                .read(cx)
                .unplayable_offline(model::TrackId(track.id), cx);
        let unavailable = missing.then(|| {
            div()
                .id(format!("{id}-unavailable"))
                .aria_label(messages::NOT_DOWNLOADED.text())
                .absolute()
                .size(px(1.0))
                .test_support()
        });
        let cover_id = format!("{id}-cover");
        let mut row = h_flex()
            .id(id)
            .test_support()
            .w_full()
            .h(px(ROW_HEIGHT))
            .flex_shrink_0()
            .items_center()
            .gap(px(space::SCALE[3]))
            .px(px(space::SCALE[2]))
            .rounded(px(6.0))
            .cursor_pointer()
            .hover(|style| style.bg(tidal.fill_30))
            .child(Self::row_cover(&cover_id, tidal, current, cover.clone()))
            .child(Self::row_text(track, tidal, current))
            .child(more);
        if current {
            row = row.bg(tidal.fill_30);
        }
        match kind {
            RowKind::History(index) => {
                let player = self.player.clone();
                row = row
                    .opacity(HISTORY_DIM)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        if !missing {
                            player.update(cx, |player, cx| player.replay_history(index, cx));
                        }
                    }));
            }
            RowKind::Current => {}
            RowKind::Queued {
                index,
                occurrence,
                queued_len,
            } => {
                let remove = PanelAction::RemoveQueued {
                    id: track.id,
                    occurrence,
                };
                row = row
                    .drag_over::<QueueDrag>(move |style, drag: &QueueDrag, _, _| {
                        if accepts(DropSection::PlayingNext, drag) {
                            style.bg(drop_highlight)
                        } else {
                            style
                        }
                    })
                    .on_drag(
                        QueueDrag {
                            track: track.clone(),
                            allowed: true,
                            from: Some(index),
                            next_up_from: None,
                            cover_url: cover.clone(),
                        },
                        |drag, _, _, cx| {
                            cx.stop_propagation();
                            cx.new(|_| drag.clone())
                        },
                    )
                    .on_drop(cx.listener(move |this, drag: &QueueDrag, _, cx| {
                        if let Some(from) = drag.from {
                            this.interactions.drag_started(from);
                            if let Some(action) =
                                this.interactions.drop_on_playing_next(index, queued_len)
                            {
                                this.apply(action, cx);
                            }
                        }
                    }))
                    .child(self.cross(
                        format!("queue-playing-next-remove-{index}"),
                        tidal,
                        remove,
                        cx,
                    ));
            }
            RowKind::NextUp {
                index,
                occurrence,
                upcoming_len,
                draggable,
            } => {
                let remove = PanelAction::RemoveNextUp {
                    id: track.id,
                    occurrence,
                };
                let id = track.id;
                if draggable {
                    row = row
                        .drag_over::<QueueDrag>(move |style, drag: &QueueDrag, _, _| {
                            if accepts(DropSection::NextUp, drag) {
                                style.bg(drop_highlight)
                            } else {
                                style
                            }
                        })
                        .on_drag(
                            QueueDrag {
                                track: track.clone(),
                                allowed: true,
                                from: None,
                                next_up_from: Some(index),
                                cover_url: cover.clone(),
                            },
                            |drag, _, _, cx| {
                                cx.stop_propagation();
                                cx.new(|_| drag.clone())
                            },
                        )
                        .on_drop(cx.listener(move |this, drag: &QueueDrag, _, cx| {
                            if let Some(from) = drag.next_up_from {
                                this.interactions.drag_started_next_up(from);
                                if let Some(action) =
                                    this.interactions.drop_on_next_up(index, upcoming_len)
                                {
                                    this.apply(action, cx);
                                }
                            }
                        }));
                }
                row = row
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if missing {
                            return;
                        }
                        if let Some(action) =
                            this.interactions
                                .next_up_clicked(id, occurrence, Instant::now())
                        {
                            this.apply(action, cx);
                        }
                    }))
                    .child(self.cross(format!("queue-next-up-remove-{index}"), tidal, remove, cx));
            }
        }
        if missing {
            row = row.opacity(0.4);
        }
        track_menu::on_right_click(row.children(unavailable), menu).into_any_element()
    }

    /// O cabeçalho "Playing from" com o nome do contexto (link quando há
    /// rota) e o Clear à direita.
    fn playing_from_header(
        &self,
        info: Option<ContextInfo>,
        clear: bool,
        tidal: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut row = h_flex()
            .id("queue-from")
            .test_support()
            .w_full()
            .h(px(28.0))
            .flex_shrink_0()
            .items_center()
            .gap(px(space::SCALE[1]))
            .px(px(space::SCALE[2]))
            .child(
                with_text_style(
                    div().child(if info.is_some() {
                        messages::PLAYING_FROM_COLON.text()
                    } else {
                        messages::PLAYING_FROM.text()
                    }),
                    typography::HEADING_10,
                )
                .text_color(tidal.text_10),
            );
        if let Some(ContextInfo {
            name,
            route: Some(route),
        }) = &info
        {
            let router = self.router.clone();
            let route = route.clone();
            row = row.child(
                with_text_style(
                    div()
                        .id("queue-from-link")
                        .child(name.to_owned())
                        .underline()
                        .cursor_pointer()
                        .on_click(cx.listener(move |_, _, _, cx| {
                            router.update(cx, |router, cx| router.open(route.clone(), cx));
                        })),
                    typography::HEADING_10,
                )
                .text_color(tidal.text_10),
            );
        } else if let Some(info) = &info {
            row = row.child(
                with_text_style(div().child(info.name.to_owned()), typography::HEADING_10)
                    .text_color(tidal.text_10),
            );
        }
        row = row.child(div().flex_1());
        if clear {
            row = row.child(
                div()
                    .id("queue-clear")
                    .test_support()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.apply(PanelAction::ClearQueue, cx);
                    }))
                    .child(
                        with_text_style(
                            div().child(messages::CLEAR.text()),
                            typography::HEADING_10,
                        )
                        .text_color(tidal.text_20),
                    ),
            );
        }
        row.into_any_element()
    }

    /// Abre "Create playlist" com o que a fila vai tocar.
    fn save_as_playlist(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let player = self.player.read(cx);
        // A fila inteira: o retrato do painel para em 100 de *Next up*.
        let view = player.whole_queue();
        let tracks = playlist_tracks(&view);
        if tracks.is_empty() {
            return;
        }
        let station = view.context_uri.starts_with("tidal:station:");
        let name = player
            .playing_from_name()
            .filter(|_| station)
            .map_or_else(|| queue_name(SystemTime::now()), str::to_string);
        if player.context_loading() {
            toast::info(messages::QUEUE_STILL_LOADING.text(), cx);
        }
        dialogs::show(dialogs::Request::Create { name, tracks }, window, cx);
    }

    fn heading(label: String, id: &'static str, tidal: &Palette) -> AnyElement {
        h_flex()
            .id(id)
            .test_support()
            .w_full()
            .h(px(28.0))
            .flex_shrink_0()
            .items_center()
            .px(px(space::SCALE[2]))
            .child(
                with_text_style(div().child(label), typography::HEADING_10)
                    .text_color(tidal.text_10),
            )
            .into_any_element()
    }
}

impl Render for QueuePanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.open {
            return gpui_kit::Empty.into_any_element();
        }
        let tidal = cx.tidal().clone();
        let view: QueueView = self.player.read(cx).queue_view().clone();
        let history = self.player.read(cx).queue_history().to_vec();
        let current_id = view.current.as_ref().map(|track| track.id);

        // QueueFollow: uma troca de faixa (ou a abertura) re-ancora
        // "Playing from" no topo até o primeiro scroll do usuário. A roda
        // solta no próprio evento; um offset diferente do que a âncora
        // deixou cobre a barra de rolagem.
        if self.follow.keeps_playing_from() {
            let offset = f32::from(self.scroll.offset().y);
            if self.pin_pending {
                self.pinned_offset = Some(offset);
                self.pin_pending = false;
            } else if self
                .pinned_offset
                .is_some_and(|pinned| (offset - pinned).abs() >= 1.0)
            {
                self.follow.user_scrolled();
            }
        }
        if self.follow.keeps_playing_from() && self.followed_current != current_id {
            let anchor = usize::from(!history.is_empty());
            self.scroll.scroll_to_top_of_item(anchor);
            self.followed_current = current_id;
            self.pin_pending = true;
        }

        let context = context_info(&view.context_uri, self.player.read(cx).playing_from_name());
        let clear = !view.queued.is_empty();
        // A linha "Playing from" só aparece com uma faixa tocando; sem
        // contexto nomeável ela ainda aparece quando o
        // Clear tem o que limpar.
        let show_from = view.current.is_some() && (context.is_some() || clear);
        let mut children: Vec<AnyElement> = Vec::new();

        // History: mais antigo primeiro (mais novo por último), 0.55.
        if !history.is_empty() {
            let mut section = v_flex()
                .id("queue-history")
                .w_full()
                .flex_shrink_0()
                .gap(px(space::SCALE[1]))
                .child(Self::heading(
                    messages::HISTORY.text().to_owned(),
                    "queue-history-title",
                    &tidal,
                ));
            for (index, track) in history.iter().enumerate() {
                let row = self.row(
                    RowKind::History(index),
                    format!("queue-history-{index}"),
                    track,
                    &tidal,
                    cx,
                );
                section = section.child(row);
            }
            children.push(section.into_any_element());
        }

        // "Playing from" + Clear (sem contexto nomeável, o cabeçalho só
        // aparece quando o Clear tem o que limpar).
        if show_from {
            children.push(self.playing_from_header(context.clone(), clear, &tidal, cx));
        }

        // A linha tocando.
        if let Some(track) = &view.current {
            children.push(self.row(
                RowKind::Current,
                "queue-current".to_owned(),
                track,
                &tidal,
                cx,
            ));
        }

        // Playing next: só as faixas manuais; a lixeira limpa só esta
        // seção.
        let queued_len = view.queued.len();
        if queued_len > 0 {
            let mut section = v_flex().w_full().flex_shrink_0().gap(px(space::SCALE[1]));
            section = section.child(
                h_flex()
                    .id("queue-playing-next")
                    .test_support()
                    .w_full()
                    .h(px(28.0))
                    .items_center()
                    .px(px(space::SCALE[2]))
                    .child(
                        with_text_style(
                            div().child(messages::PLAYING_NEXT.text()),
                            typography::HEADING_10,
                        )
                        .text_color(tidal.text_10),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("queue-trash")
                            .rounded(px(radius::PILL))
                            .ghost()
                            .tooltip(messages::CLEAR_QUEUE.text())
                            .icon(
                                Icon::new(IconName::Delete)
                                    .with_size(px(16.0))
                                    .text_color(tidal.text_20),
                            )
                            .h(px(24.0))
                            .w(px(24.0))
                            .p_0()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.apply(PanelAction::ClearQueue, cx);
                            })),
                    )
                    .into_any_element(),
            );
            for (index, track) in view.queued.iter().enumerate() {
                let occurrence = Self::occurrence_before(&view.queued, index);
                let row = self.row(
                    RowKind::Queued {
                        index,
                        occurrence,
                        queued_len,
                    },
                    format!("queue-playing-next-{index}"),
                    track,
                    &tidal,
                    cx,
                );
                section = section.child(row);
            }
            // O espaço depois da última linha: soltar ali põe no fim.
            let drop_highlight = tidal.fill_30;
            section = section.child(
                div()
                    .id("queue-playing-next-end")
                    .test_support()
                    .w_full()
                    .h(px(10.0))
                    .flex_shrink_0()
                    .drag_over::<QueueDrag>(move |style, drag: &QueueDrag, _, _| {
                        if accepts(DropSection::PlayingNext, drag) {
                            style.bg(drop_highlight)
                        } else {
                            style
                        }
                    })
                    .on_drop(cx.listener(move |this, drag: &QueueDrag, _, cx| {
                        if let Some(from) = drag.from {
                            this.interactions.drag_started(from);
                            if let Some(action) = this
                                .interactions
                                .drop_on_playing_next(queued_len, queued_len)
                            {
                                this.apply(action, cx);
                            }
                        }
                    })),
            );
            children.push(section.into_any_element());
        }

        // Next up: a continuação do contexto, que também reordena por
        // arraste dentro da própria seção.
        if !view.next_up.is_empty() {
            let label = match &context {
                Some(info) => messages::NEXT_UP_FROM.fill(&[("name", &info.name)]),
                None => messages::NEXT_UP.text().to_owned(),
            };
            // Só a rodada atual reordena: as linhas da volta do Repeat
            // all (depois de `next_up_current`) não arrastam nem recebem.
            let upcoming_len = view.next_up_current;
            let mut section = v_flex().w_full().flex_shrink_0().gap(px(space::SCALE[1]));
            section = section.child(Self::heading(label, "queue-next-up-title", &tidal));
            for (index, track) in view.next_up.iter().enumerate() {
                let occurrence = Self::occurrence_before(&view.next_up, index);
                let row = self.row(
                    RowKind::NextUp {
                        index,
                        occurrence,
                        upcoming_len,
                        draggable: index < upcoming_len,
                    },
                    format!("queue-next-up-{index}"),
                    track,
                    &tidal,
                    cx,
                );
                section = section.child(row);
            }
            // O espaço depois da última linha: soltar ali põe no fim.
            let drop_highlight = tidal.fill_30;
            section = section.child(
                div()
                    .id("queue-next-up-end")
                    .test_support()
                    .w_full()
                    .h(px(10.0))
                    .flex_shrink_0()
                    .drag_over::<QueueDrag>(move |style, drag: &QueueDrag, _, _| {
                        if accepts(DropSection::NextUp, drag) {
                            style.bg(drop_highlight)
                        } else {
                            style
                        }
                    })
                    .on_drop(cx.listener(move |this, drag: &QueueDrag, _, cx| {
                        if let Some(from) = drag.next_up_from {
                            this.interactions.drag_started_next_up(from);
                            if let Some(action) = this
                                .interactions
                                .drop_on_next_up(upcoming_len, upcoming_len)
                            {
                                this.apply(action, cx);
                            }
                        }
                    })),
            );
            children.push(section.into_any_element());
        }

        if children.is_empty() {
            children.push(
                v_flex()
                    .id("queue-empty")
                    .test_support()
                    .w_full()
                    .items_center()
                    .gap(px(space::SCALE[2]))
                    .py(px(space::SCALE[8]))
                    .child(
                        with_text_style(
                            div().child(messages::NOTHING_QUEUED.text()),
                            typography::HEADING_10,
                        )
                        .text_color(tidal.text_10),
                    )
                    .child(
                        with_text_style(
                            div().child(messages::QUEUED_HERE.text()),
                            typography::PARAGRAPH_10,
                        )
                        .text_color(tidal.text_20),
                    )
                    .into_any_element(),
            );
        }

        v_flex()
            .id("queue-panel")
            .test_support()
            .absolute()
            .top(px(layout::HEADER_HEIGHT + PANEL_TOP_GAP))
            .bottom(px(layout::PLAYER_BAR_HEIGHT + PANEL_BOTTOM_GAP))
            .right(px(PANEL_MARGIN))
            .w(px(PANEL_WIDTH))
            .rounded(px(PANEL_RADIUS))
            .border_1()
            .border_color(tidal.divider_20)
            .bg(tidal.queue_panel)
            .overflow_hidden()
            .child(
                h_flex()
                    .id("queue-header")
                    .w_full()
                    .h(px(52.0))
                    .flex_shrink_0()
                    .items_center()
                    .px(px(space::SCALE[3]))
                    .child(
                        with_text_style(div().child(messages::PLAY_QUEUE.text()), PANEL_TITLE)
                            .text_color(tidal.text_10),
                    )
                    .child(div().flex_1())
                    .when(!playlist_tracks(&view).is_empty(), |header| {
                        header.child(
                            Button::new("queue-save")
                                .ghost()
                                .tooltip(messages::SAVE_QUEUE.text())
                                .icon(icon("list-plus", 18.0).text_color(tidal.text_20))
                                .h(px(28.0))
                                .w(px(28.0))
                                .p_0()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.save_as_playlist(window, cx)
                                })),
                        )
                    })
                    .child(
                        div()
                            .id("queue-close")
                            .test_support()
                            .w(px(28.0))
                            .h(px(28.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .hover(|style| style.bg(tidal.fill_30))
                            .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
                            .child(
                                Icon::new(IconName::Close)
                                    .with_size(px(18.0))
                                    .text_color(tidal.text_20),
                            ),
                    ),
            )
            .child(
                div()
                    .id("queue-scroll")
                    .test_support()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(SECTION_GAP))
                    .p(px(space::SCALE[3]))
                    .overflow_y_scroll()
                    .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                        if f32::from(event.delta.pixel_delta(px(16.0)).y).abs() >= 1.0 {
                            this.follow.user_scrolled();
                            cx.notify();
                        }
                    }))
                    .track_scroll(&self.scroll)
                    .children(children),
            )
            .into_any_element()
    }
}

/// O contexto que "Playing from" nomeia: a rota quando o TIDAL reporta um
/// contexto navegável (álbum, playlist, mix, Liked Songs/artista); a
/// estação e as listas `list:` não têm página nesta fase. O `name` que a
/// página carregou ("Abbey Road") vence o rótulo genérico.
#[derive(Debug, Clone)]
struct ContextInfo {
    name: String,
    route: Option<Route>,
}

fn context_info(uri: &str, loaded_name: Option<&str>) -> Option<ContextInfo> {
    if uri.is_empty() {
        return None;
    }
    let named = |fallback: &str| loaded_name.unwrap_or(fallback).to_owned();
    if uri.starts_with("tidal:station:") {
        return Some(ContextInfo {
            name: named(messages::RADIO.text()),
            route: None,
        });
    }
    if uri.starts_with("list:") {
        // As listas sem página (rádio/sugestões) só aparecem quando uma
        // página lhes deu um nome; o id de faixa não é nome de contexto.
        return loaded_name.map(|name| ContextInfo {
            name: name.to_owned(),
            route: None,
        });
    }
    let rest = uri.strip_prefix("tidal:")?;
    if rest == "collection" || rest == "liked" || rest.ends_with(":collection") {
        return Some(ContextInfo {
            name: named(messages::LIKED_SONGS.text()),
            route: Some(Route::LikedSongs),
        });
    }
    let (kind, id) = rest.split_once(':')?;
    match kind {
        "album" => id.parse().ok().map(|id| ContextInfo {
            name: named(messages::ALBUM.text()),
            route: Some(Route::Album(model::AlbumId(id))),
        }),
        "artist" => id.parse().ok().map(|id| ContextInfo {
            name: named(messages::ARTIST.text()),
            route: Some(Route::Artist(model::ArtistId(id))),
        }),
        "playlist" => Some(ContextInfo {
            name: named(messages::PLAYLIST.text()),
            route: Some(Route::Playlist(model::PlaylistId(id.to_owned()))),
        }),
        "mix" => Some(ContextInfo {
            name: named(messages::MIX.text()),
            route: Some(Route::Mix(model::MixId(id.to_owned()))),
        }),
        _ => None,
    }
}

/// As faixas que viram playlist: a tocando, *Playing next* e *Next up*, cada
/// uma uma vez, na ordem.
fn playlist_tracks(view: &QueueView) -> Vec<model::TrackId> {
    let mut seen = HashSet::new();
    view.current
        .iter()
        .chain(&view.queued)
        .chain(&view.next_up)
        .filter(|track| seen.insert(track.id))
        .map(|track| model::TrackId(track.id))
        .collect()
}

/// "Queue AAAA-MM-DD", com a data (UTC) de `now`.
fn queue_name(now: SystemTime) -> String {
    let days = now
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() / 86_400);
    // Do dia desde 1970 à data civil (o algoritmo de Howard Hinnant).
    let z = days + 719_468;
    let era = z / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    messages::QUEUE_NAME.fill(&[("date", &format!("{year:04}-{month:02}-{day:02}"))])
}

#[cfg(test)]
mod tests;
