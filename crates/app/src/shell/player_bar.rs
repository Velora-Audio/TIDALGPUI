//! Player bar funcional do app desktop do TIDAL (spec §11 + §15): sobreposta
//! na base da janela, largura total, fundo chapado `PLAYER_BAR_BG` (ou a
//! capa desfocada sob o véu, na preferência Blur), hairline superior. A
//! barra renderiza só do estado do [`Player`]:
//!
//! - `Idle`: controles desabilitados, sem tempo, sem pílula;
//! - `Loading`: spinner no lugar do play;
//! - `Playing`: play/pause, título/artista da faixa, barra de seek com
//!   DRAG-PREVIEW (a barra segue o ponteiro enquanto arrasta e o commit
//!   `Player::seek` acontece só no soltar), tempos `m:ss / m:ss`, volume
//!   0–100 com commit ao vivo (`SetVolume`), prev/next e a pílula de
//!   qualidade REAL;
//! - `Notice`: a linha de aviso na área da faixa (estática — o próximo
//!   evento do player a substitui; sem timer de fade nesta fase).
//!
//! Estrutura da barra em três regiões (info da faixa, transporte com a
//! linha de progresso, utilitários
//! com a pílula), o preview do seek (`SliderEvent::Dragging` lá) e o commit no
//! soltar (`SliderEvent::Committed`). O slider do kit não serve à barra fina
//! de 4px, então seek e volume são `div`s com `on_drag`/`on_drag_move` e
//! handlers de mouse; o ponteiro é mapeado em fração pelos bounds capturados
//! no `on_prepaint`, como o `SliderIndicator` do GPUI-KIT faz.

use std::sync::Arc;

use gpui_kit::base::{ElementExt, TestSupportExt};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Disableable, Icon, IconName, Sizable, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, AppContext, Bounds, Context, DragMoveEvent, Empty, Entity, FocusHandle,
    FontFeatures, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    ObjectFit, ParentElement, Pixels, Point, Render, RenderImage, ScrollEvent,
    StatefulInteractiveElement, Styled, StyledImage, Subscription, Window, div, img, px, relative,
};

use tidalgpui_engine::RepeatMode;
use tidalgpui_model as model;
use tidalgpui_model::{AudioQuality, FavoriteItem, TrackId};

use desktop_platform::paths::AppDirs;

use crate::favorites;
use crate::messages;
use crate::player::{Player, PlayerState};
use crate::router::{Route, Router};
use crate::runtime;
use crate::settings::{PlayerBackground, Settings};
use crate::theme::ActiveTidalTheme;
use crate::theme::media;
use crate::theme::palette::Palette;
use crate::theme::tokens::{layout, radius, space, typography};

use super::ToggleCompact;
use super::audio_output::{AudioOutputMenu, output_button};
use super::now_playing::backdrop::{self, BlurredImage};
use super::pages::settings::{SettingsTab, SettingsView};
use super::quality_pill::{
    BAR_PILL_HEIGHT, BAR_PILL_SLOT_WIDTH, quality_options, quality_pill_button, quality_pill_label,
};
use super::queue_panel::{QueueDrag, QueuePanel};
use super::track_menu::{self, TrackMenu};
use super::volume_popup;
use super::{icon, like, with_text_style};

/// Título da faixa no player: 14/20 w600 (spec §11).
const TRACK_TITLE: typography::TextStyle = typography::TextStyle {
    size: 14.0,
    line_height: 20.0,
    weight: 600,
    uppercase: false,
    letter_spacing: 0.0,
};

/// Tempo da barra de progresso: 12/18 com números tabulares (`tnum`).
const TIME_LABEL: typography::TextStyle = typography::TextStyle {
    size: 12.0,
    line_height: 18.0,
    weight: 400,
    uppercase: false,
    letter_spacing: 0.0,
};

/// Largura máxima da barra de progresso: 704px, sem passar de 37% da janela
/// (spec §11).
const PROGRESS_MAX_WIDTH: f32 = 704.0;
const PROGRESS_WINDOW_SHARE: f32 = 0.37;

/// Espessura da barra de progresso (spec §11: 4px, raio 2) e a altura da
/// área de hit dos sliders (16px).
const PROGRESS_BAR_HEIGHT: f32 = 4.0;
const SLIDER_HIT_HEIGHT: f32 = 16.0;

/// Quanto da barra o bloco da faixa pode tomar; o título trunca.
const TRACK_MAX_SHARE: f32 = 0.28;

/// Quanto o modal da qualidade flutua acima da pílula (a linha tem 32px:
/// 40px o põe acima dela sem encostar).
const QUALITY_MODAL_GAP: f32 = 40.0;
/// Largura do modal da qualidade pedida.
const QUALITY_MODAL_WIDTH: f32 = 240.0;

/// O véu sobre a capa desfocada da barra (o texto segue legível).
const BLUR_SCRIM: f32 = 0.65;

/// O fundo da barra: a capa desfocada sob o véu (Blur com imagem pronta)
/// ou o chapado opaco.
pub(crate) enum BarBackground {
    Blur(Arc<RenderImage>),
    Solid,
}

/// O fundo que o render pinta: Blur com a capa preparada vira o desfoque
/// sob o véu; sem imagem (ou com Color) cai no chapado opaco.
pub(crate) fn bar_background(
    preference: PlayerBackground,
    blurred: Option<&BlurredImage>,
) -> BarBackground {
    match (preference, blurred) {
        (PlayerBackground::Blur, Some(blurred)) => BarBackground::Blur(blurred.image().clone()),
        _ => BarBackground::Solid,
    }
}

/// A barra do player, sobreposta na base da janela. Vive como entidade para
/// guardar o preview do arraste e os bounds dos sliders entre os eventos.
pub struct PlayerBar {
    player: Entity<Player>,
    /// O roteador: os itens de navegação do menu `…` da faixa.
    router: Entity<Router>,
    settings: Entity<Settings>,
    dirs: Option<AppDirs>,
    /// O painel da fila: o botão Queue o alterna e recebe o drop quando
    /// *Playing next* está vazio.
    queue_panel: Entity<QueuePanel>,
    /// O seletor de saída de áudio (popover do botão `output`).
    output_menu: Entity<AudioOutputMenu>,
    /// Fração (0–1) do arraste em curso na barra de progresso — o preview;
    /// `None` fora do arraste, quando a barra mostra a posição real.
    seek_drag: Option<f32>,
    /// Bounds da barra de progresso, capturados no prepaint para mapear o
    /// ponteiro em fração no `on_mouse_down`.
    seek_bounds: Option<Bounds<Pixels>>,
    /// Bounds do trilho vertical do popup, para o `on_mouse_down` dele.
    volume_track_bounds: Option<Bounds<Pixels>>,
    /// O popup aberto agora (hover ou foco; fecha 0,5 s depois de sair).
    volume_open: bool,
    /// A geração do fechamento adiado: sair e voltar cancela o anterior.
    volume_close_gen: u64,
    /// O foco do controle de volume (o popup abre com o teclado junto).
    volume_focus: FocusHandle,
    /// O modal da qualidade pedida está aberto; o foco dele (só testes
    /// usam o atalho que o foca).
    quality_open: bool,
    quality_focus: FocusHandle,
    /// O foco da pílula: o Enter/Espaço nela abrem o modal (teclado).
    quality_pill_focus: FocusHandle,
    /// Os Ajustes, para o rodapé do modal abrir direto na Reprodução; a
    /// shell o entrega depois de criar a página (sem ele, o rodapé só
    /// abre a rota).
    settings_page: Option<Entity<SettingsView>>,
    /// O painel abriu/fechou: o ícone Queue (accent quando aberto)
    /// re-renderiza junto.
    _queue_panel: Subscription,
    /// Os bounds da âncora da pílula (o clique nela com o modal aberto
    /// fecha pelo toggle: o `mouse_down_out` do modal o ignora).
    quality_anchor_bounds: Option<Bounds<Pixels>>,
    /// O coração segue os favoritos.
    _favorites: Option<Subscription>,
    /// A preferência Blur/Color (o preparo segue ela).
    _settings: Subscription,
    /// A capa atual desfocada (preparada fora da UI quando a faixa muda).
    blur: Option<BlurredImage>,
    /// A capa para a qual o preparo vale (a troca dispara o próximo).
    blur_url: Option<String>,
    /// A geração do preparo em voo: resposta velha é descartada.
    blur_generation: u64,
    /// Quantas texturas o teste viu soltas (só testes: o `drop_image`).
    #[cfg(test)]
    released_for_test: usize,
    /// Quantos preparos o teste viu começar (só testes: o gate da
    /// preferência).
    #[cfg(test)]
    prepares_for_test: usize,
    /// A faixa troca: o desfoque acompanha.
    _player: Subscription,
}

/// Os campos do `PlayerState::Playing` que o transporte usa.
#[derive(Clone, Copy)]
struct Playing {
    paused: bool,
    position_secs: f64,
    duration_secs: u32,
    actual_quality: AudioQuality,
}

/// A faixa corrente como o bloco da esquerda a usa.
#[derive(Clone, Copy)]
struct CurrentTrack {
    id: Option<TrackId>,
    liked: bool,
}

/// Os valores derivados do estado do player que a barra mostra neste frame.
#[derive(Clone, Copy)]
struct BarView {
    playing: Option<Playing>,
    loading: bool,
    shown_fraction: f32,
    shown_secs: f64,
}

/// O que o bloco da faixa mostra: o título, o artista, se a faixa
/// está valendo e se os metadados (o artista) aparecem.
struct TrackText<'a> {
    title: &'a str,
    artist: &'a str,
    enabled: bool,
    show_metadata: bool,
}

impl PlayerBar {
    pub fn new(
        player: Entity<Player>,
        queue_panel: Entity<QueuePanel>,
        router: Entity<Router>,
        settings: Entity<Settings>,
        dirs: Option<AppDirs>,
        cx: &mut Context<Self>,
    ) -> Self {
        let queue_panel_subscription = cx.observe(&queue_panel, |_, _, cx| cx.notify());
        let player_subscription = cx.observe(&player, |this, _, cx| this.sync_blur(cx));
        // A preferência (Blur/Color) também rege o preparo: trocar
        // Color→Blur prepara a capa atual; Blur→Color solta.
        let settings_subscription = cx.observe(&settings, |this, _, cx| this.sync_blur(cx));
        let output_menu =
            cx.new(|_| AudioOutputMenu::new(player.clone(), settings.clone(), dirs.clone()));
        let mut this = Self {
            player,
            router,
            settings,
            dirs,
            queue_panel,
            output_menu,
            seek_drag: None,
            seek_bounds: None,
            volume_track_bounds: None,
            volume_open: false,
            volume_close_gen: 0,
            volume_focus: cx.focus_handle(),
            quality_open: false,
            quality_focus: cx.focus_handle(),
            quality_pill_focus: cx.focus_handle(),
            quality_anchor_bounds: None,
            settings_page: None,
            _queue_panel: queue_panel_subscription,
            _favorites: favorites::observe(cx),
            blur: None,
            blur_url: None,
            blur_generation: 0,
            #[cfg(test)]
            released_for_test: 0,
            #[cfg(test)]
            prepares_for_test: 0,
            _settings: settings_subscription,
            _player: player_subscription,
        };
        this.sync_blur(cx);
        this
    }

    /// O commit do seek acontece só no soltar: manda `Player::seek` com a
    /// posição da fração arrastada e limpa o preview.
    fn commit_seek(&mut self, cx: &mut Context<Self>) {
        let Some(frac) = self.seek_drag.take() else {
            return;
        };
        if let PlayerState::Playing { duration_secs, .. } = self.player.read(cx).state() {
            let secs = f64::from(frac) * f64::from(*duration_secs);
            self.player.update(cx, |player, cx| player.seek(secs, cx));
        }
        cx.notify();
    }

    /// O volume commita ao vivo (no pressionar e no arraste): `SetVolume`
    /// contínuo.
    fn set_volume_fraction(&mut self, frac: f32, cx: &mut Context<Self>) {
        self.player
            .update(cx, |player, cx| player.volume(frac.clamp(0.0, 1.0), cx));
    }

    /// Abre o popup na hora (o hover ou o foco chegaram): uma geração nova
    /// cancela o fechamento adiado que ainda esteja esperando.
    fn open_volume_popup(&mut self, cx: &mut Context<Self>) {
        self.volume_close_gen += 1;
        if !self.volume_open {
            self.volume_open = true;
            cx.notify();
        }
    }

    /// Fecha o popup 0,5 s depois de sair, salvo se o ponteiro ou o foco
    /// voltarem antes (a geração nova cancela este agendamento).
    fn schedule_volume_close(&mut self, cx: &mut Context<Self>) {
        self.volume_close_gen += 1;
        let era = self.volume_close_gen;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(volume_popup::CLOSE_DELAY)
                .await;
            let _ = this.update(cx, |bar: &mut Self, cx| {
                if bar.volume_close_gen == era {
                    bar.volume_open = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// A capa mudou: prepara o desfoque da atual fora da UI (o mesmo
    /// desfoque do now playing) e pinta quando chegar; a resposta de uma
    /// geração velha é descartada. A troca solta a anterior na hora (sem o
    /// desfoque da faixa velha sob a nova) e só prepara com a preferência
    /// Blur — com Color, nada sai para a rede.
    fn sync_blur(&mut self, cx: &mut Context<Self>) {
        let preference = self.settings.read(cx).player_background;
        let url = self
            .player
            .read(cx)
            .current_catalog_track()
            .and_then(|track| track.album)
            .and_then(|album| album.cover)
            .map(|cover| cover.url(256, 256));
        if url == self.blur_url {
            // Mesma capa: só garante o invariante da preferência (Color
            // solta; voltar a Blur com a mesma capa prepara de novo).
            if preference != PlayerBackground::Blur {
                self.drop_blur(cx);
            } else if self.blur.is_none() && url.is_some() {
                self.prepare_blur(url, cx);
            }
            return;
        }
        self.blur_url = url.clone();
        self.drop_blur(cx);
        if preference == PlayerBackground::Blur {
            self.prepare_blur(url, cx);
        }
    }

    /// Solta a capa desfocada do atlas e zera (na troca de capa e na
    /// preferência Color): a textura velha não vaza.
    fn drop_blur(&mut self, cx: &mut Context<Self>) {
        if let Some(old) = self.blur.take() {
            cx.drop_image(old.image().clone(), None);
            #[cfg(test)]
            {
                self.released_for_test += 1;
            }
            cx.notify();
        }
    }

    /// Começa o preparo da capa `url` fora da UI; a resposta de uma
    /// geração velha é descartada e a falha não ressuscita o desfoque
    /// velho (ele já caiu na troca).
    fn prepare_blur(&mut self, url: Option<String>, cx: &mut Context<Self>) {
        self.blur_generation = self.blur_generation.wrapping_add(1);
        let Some(url) = url else {
            return;
        };
        #[cfg(test)]
        {
            self.prepares_for_test += 1;
        }
        let generation = self.blur_generation;
        cx.spawn(async move |this, cx| {
            let prepared = runtime::spawn(async move {
                // A capa sai do cache (na máxima) ou baixa uma vez e guarda.
                let bytes = match crate::image_cache::global().cloned() {
                    Some(cache) => cache
                        .fetch(&url)
                        .await
                        .and_then(|caminho| std::fs::read(caminho).ok()),
                    None => reqwest::get(url)
                        .await
                        .ok()?
                        .bytes()
                        .await
                        .ok()
                        .map(|corpo| corpo.to_vec()),
                }?;
                tokio::task::spawn_blocking(move || backdrop::prepare_blur(&bytes))
                    .await
                    .ok()?
            })
            .await
            .ok()
            .flatten();
            let _ = this.update(cx, |bar: &mut Self, cx| {
                if bar.blur_generation != generation {
                    return;
                }
                let Some(prepared) = prepared else {
                    cx.notify();
                    return;
                };
                if let Some(old) = bar.blur.replace(prepared) {
                    cx.drop_image(old.image().clone(), None);
                    #[cfg(test)]
                    {
                        bar.released_for_test += 1;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for PlayerBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        let state = self.player.read(cx).state().clone();
        let now_playing = self
            .player
            .read(cx)
            .now_playing()
            .map(|(title, artist)| (title.to_owned(), artist.to_owned()));
        let volume = self.player.read(cx).volume_level();
        let current = self.player.read(cx).current_track();
        let liked = current.is_some_and(|id| like::is_liked(&FavoriteItem::Track(id), cx));

        let playing = match &state {
            PlayerState::Playing {
                paused,
                position_secs,
                duration_secs,
                actual_quality,
                ..
            } => Some(Playing {
                paused: *paused,
                position_secs: *position_secs,
                duration_secs: *duration_secs,
                actual_quality: *actual_quality,
            }),
            _ => None,
        };
        let loading = matches!(state, PlayerState::Loading { .. });
        // O aviso vira a linha de toast na área da faixa (sem auto-fade: o
        // próximo evento do player substitui o estado).
        let notice = match &state {
            PlayerState::Notice(msg) => Some(msg.clone()),
            _ => None,
        };
        let (title, artist) = notice
            .map(|msg| (msg, String::new()))
            .or(now_playing)
            .unwrap_or_else(|| {
                (
                    messages::NOTHING_PLAYING.text().to_owned(),
                    messages::PICK_SOMETHING.text().to_owned(),
                )
            });

        // A fração mostrada na barra: o preview enquanto arrasta, a posição
        // real fora do arraste.
        let shown_fraction = self
            .seek_drag
            .or(playing.map(|p| {
                if p.duration_secs > 0 {
                    (p.position_secs / f64::from(p.duration_secs)).clamp(0.0, 1.0) as f32
                } else {
                    0.0
                }
            }))
            .unwrap_or(0.0);
        // O tempo do lado esquerdo: o preview durante o arraste.
        let shown_secs = match (self.seek_drag, playing) {
            (Some(frac), Some(p)) => f64::from(frac) * f64::from(p.duration_secs),
            (_, Some(p)) => p.position_secs,
            _ => 0.0,
        };
        let view = BarView {
            playing,
            loading,
            shown_fraction,
            shown_secs,
        };

        // Em janelas menores os vãos e o volume apertam para os três blocos
        // caberem sem se sobrepor.
        let compact = window.viewport_size().width < px(layout::COMPACT_PLAYER_WIDTH);

        // O fundo: a capa desfocada sob o véu (Blur com imagem pronta) ou
        // o chapado opaco (Color, ou Blur sem imagem ainda).
        let preference = self.settings.read(cx).player_background;
        let background = bar_background(preference, self.blur.as_ref());

        let mut bar = h_flex()
            .id("player-bar")
            .test_support()
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            // A barra retém o clique nos vãos: sem isto ele atravessa para
            // a linha da sidebar ou da página que está atrás dela.
            .occlude()
            .h(px(layout::PLAYER_BAR_HEIGHT))
            .items_center()
            .px(px(18.0))
            .gap(px(if compact {
                space::SCALE[3]
            } else {
                space::SCALE[7]
            }))
            .bg(tidal.player_bar_bg)
            .border_t_1()
            .border_color(tidal.divider_20);
        if let BarBackground::Blur(image) = &background {
            bar = bar.child(
                div()
                    .id("player-bar-blur")
                    .test_support()
                    .absolute()
                    .inset_0()
                    .overflow_hidden()
                    .child(img(image.clone()).size_full().object_fit(ObjectFit::Cover))
                    .child(div().absolute().inset_0().bg(media::scrim(BLUR_SCRIM))),
            );
        }
        bar.child(self.track_info(
            &tidal,
            TrackText {
                title: &title,
                artist: &artist,
                enabled: playing.is_some(),
                show_metadata: self.settings.read(cx).show_metadata,
            },
            CurrentTrack { id: current, liked },
            self.player.read(cx).current_catalog_track(),
        ))
        .child(self.transport(window, cx, &tidal, view))
        .child(self.utilities(window, cx, &tidal, view, volume, compact))
    }
}

impl PlayerBar {
    /// Esquerda: capa 52x52 raio `COVER`, título 14/20 w600, artista 12/18,
    /// depois `heart` e "..." 20px `TEXT_20` (spec §11). No `Notice` a linha
    /// de aviso toma o lugar do título.
    ///
    /// O menu `...` é o menu de contexto da faixa
    /// ([`super::track_menu`]) com **Don't play this** (bloqueia e passa
    /// na hora) — ou **Allow this track**, quando ela já está bloqueada. O
    /// que está bloqueado se vê e se levanta em Settings > Blocked.
    fn track_info(
        &self,
        tidal: &Palette,
        text: TrackText<'_>,
        track: CurrentTrack,
        menu_track: Option<model::Track>,
    ) -> AnyElement {
        let CurrentTrack { id: current, liked } = track;
        let player = self.player.clone();
        let cover_player = player.clone();
        let cover = menu_track
            .as_ref()
            .and_then(|track| track.album.as_ref())
            .and_then(|album| album.cover.as_ref())
            .map(|cover| cover.url(160, 160));
        h_flex()
            .id("player-track")
            .test_support()
            .min_w_0()
            .max_w(relative(TRACK_MAX_SHARE))
            .items_center()
            .gap(px(space::SCALE[3]))
            .child(
                // A capa abre/fecha o now playing (o gesto do TIDAL
                // desktop); sem faixa, o clique não faz nada.
                div()
                    .id("now-playing-open")
                    .test_support()
                    .w(px(52.0))
                    .h(px(52.0))
                    .flex_shrink_0()
                    .rounded(px(radius::COVER))
                    .bg(tidal.image_placeholder)
                    .when_some(cover, |div, url| {
                        div.child(
                            crate::image_cache::cover_img(&url)
                                .object_fit(ObjectFit::Cover)
                                .size_full()
                                .rounded(px(radius::COVER))
                                .id("player-cover")
                                .test_support(),
                        )
                    })
                    .when(text.enabled, |cover| {
                        cover
                            .cursor_pointer()
                            .hover(|style| style.opacity(0.8))
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                cover_player.update(cx, |player, cx| player.toggle_now_playing(cx));
                            })
                    }),
            )
            .child(
                v_flex()
                    .min_w_0()
                    .child(with_text_style(
                        div().child(text.title.to_owned()).truncate(),
                        TRACK_TITLE,
                    ))
                    // Os metadados (o artista) saem com a preferência dos
                    // Ajustes; sem faixa, o título já diz que nada toca.
                    .when(text.show_metadata, |column| {
                        column.child(
                            with_text_style(
                                div()
                                    .id("player-artist")
                                    .test_support()
                                    .child(text.artist.to_owned())
                                    .truncate(),
                                typography::PARAGRAPH_10,
                            )
                            .text_color(tidal.text_20),
                        )
                    }),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(space::SCALE[2]))
                    .child(like::labelled(
                        "player-like",
                        like::heart_hint(liked),
                        player_button(
                            "like",
                            like::heart_icon(liked, 20.0).text_color(if liked {
                                tidal.text_10
                            } else {
                                tidal.text_20
                            }),
                            like::heart_hint(liked),
                            current.is_none(),
                        )
                        .on_click(move |_, _, cx| {
                            if let Some(id) = current {
                                like::toggle(FavoriteItem::Track(id), cx);
                            }
                        }),
                    ))
                    .child(self.more_menu(tidal, text.enabled, menu_track)),
            )
            .into_any_element()
    }
}

impl PlayerBar {
    /// O `…` da faixa: o menu de contexto compartilhado, com "Don't play
    /// this" / "Allow this track". Sem faixa o botão fica desabilitado.
    fn more_menu(&self, tidal: &Palette, enabled: bool, track: Option<model::Track>) -> AnyElement {
        let trigger = player_button(
            "track-menu",
            Icon::new(IconName::Ellipsis)
                .with_size(px(20.0))
                .text_color(tidal.text_20),
            messages::MORE.text(),
            !enabled,
        );
        let Some(track) = track.filter(|_| enabled) else {
            return trigger.into_any_element();
        };
        track_menu::more_button(
            trigger,
            TrackMenu {
                track,
                queue_row: None,
                player: self.player.clone(),
                router: self.router.clone(),
                offer_block: true,
                playlist_row: None,
            },
            |_, _| {},
        )
    }

    /// Centro (coluna): transporte shuffle/previous/play/next/repeat com gap
    /// 12 — play é ícone branco simples de 32px, os demais 24px `TEXT_20` —
    /// e, abaixo, a linha de progresso com os tempos dos dois lados
    /// (spec §11 + §15).
    fn transport(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        tidal: &Palette,
        view: BarView,
    ) -> impl IntoElement {
        let BarView {
            playing, loading, ..
        } = view;
        let enabled = playing.is_some();
        let shuffle = self.player.read(cx).shuffle();
        let repeat = self.player.read(cx).repeat();
        // A dica diz o que o próximo clique faz.
        let repeat_label = match repeat {
            RepeatMode::Off => messages::REPEAT.text(),
            RepeatMode::Context => messages::REPEAT_ONE.text(),
            RepeatMode::Track => messages::REPEAT_OFF.text(),
        };
        let repeat_icon = if repeat == RepeatMode::Track {
            "player-repeat-once"
        } else {
            "player-repeat"
        };
        v_flex()
            .id("player-transport")
            .test_support()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(space::SCALE[2]))
            .child(
                h_flex()
                    .items_center()
                    .gap(px(space::SCALE[3]))
                    .child(
                        player_button(
                            "shuffle",
                            icon("player-shuffle", 24.0).text_color(if shuffle {
                                tidal.accent
                            } else {
                                tidal.text_20
                            }),
                            messages::SHUFFLE.text(),
                            false,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.player.update(cx, |player, cx| {
                                let on = !player.shuffle();
                                player.set_shuffle(on, cx);
                            });
                        })),
                    )
                    .child(
                        player_button(
                            "previous",
                            icon("player-previous", 24.0).text_color(tidal.text_20),
                            messages::PREVIOUS.text(),
                            !enabled,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.player.update(cx, |player, cx| player.prev(cx));
                        })),
                    )
                    .child(self.play_slot(cx, tidal, playing, loading))
                    .child(
                        player_button(
                            "next",
                            icon("player-next", 24.0).text_color(tidal.text_20),
                            messages::NEXT.text(),
                            !enabled,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.player.update(cx, |player, cx| player.next(cx));
                        })),
                    )
                    .child(
                        player_button(
                            "repeat",
                            icon(repeat_icon, 24.0).text_color(if repeat == RepeatMode::Off {
                                tidal.text_20
                            } else {
                                tidal.accent
                            }),
                            repeat_label,
                            false,
                        )
                        .accessibility_label(repeat_label)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.player.update(cx, |player, cx| player.cycle_repeat(cx));
                        })),
                    ),
            )
            .child(self.progress_line(window, cx, tidal, view))
    }

    /// O slot do play: spinner no `Loading`, botão play/pause no `Playing`
    /// (ícone branco de 32px, spec §11), desabilitado nos demais estados.
    fn play_slot(
        &mut self,
        cx: &mut Context<Self>,
        tidal: &Palette,
        playing: Option<Playing>,
        loading: bool,
    ) -> AnyElement {
        if loading {
            div()
                .h(px(32.0))
                .w(px(32.0))
                .flex()
                .items_center()
                .justify_center()
                .child(Spinner::new().with_size(Size::Small).color(tidal.text_10))
                .into_any_element()
        } else {
            let (name, tooltip) = match playing {
                Some(p) if !p.paused => ("player-pause", messages::PAUSE.text()),
                _ => ("player-play", messages::PLAY.text()),
            };
            player_button("play-toggle", icon(name, 32.0), tooltip, playing.is_none())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.player.update(cx, |player, cx| player.toggle(cx));
                }))
                .into_any_element()
        }
    }

    /// A linha de progresso: tempos `m:ss` dos dois lados (vazios fora do
    /// `Playing`) e a barra de seek entre eles (spec §11 + §15).
    fn progress_line(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        tidal: &Palette,
        view: BarView,
    ) -> impl IntoElement {
        let BarView {
            playing,
            shown_fraction,
            shown_secs,
            ..
        } = view;
        let window_width = f32::from(window.viewport_size().width) * PROGRESS_WINDOW_SHARE;
        let bar_width = px(PROGRESS_MAX_WIDTH.min(window_width));
        let (elapsed, duration) = match playing {
            Some(p) => (
                format_secs(shown_secs),
                format_secs(f64::from(p.duration_secs)),
            ),
            // Sem tempo fora do `Playing`.
            None => (String::new(), String::new()),
        };
        h_flex()
            .w_full()
            .justify_center()
            .items_center()
            .gap(px(space::SCALE[3]))
            .child(time_label("elapsed", &elapsed, tidal))
            .child(self.seek_bar(
                window,
                cx,
                tidal,
                bar_width,
                shown_fraction,
                playing.is_some(),
            ))
            .child(time_label("duration", &duration, tidal))
    }

    /// A barra de seek: área de hit de 16px com a barra de 4px dentro (trilho
    /// `FILL_30`, tocada `ACCENT`, spec §15). No arraste a barra segue o
    /// ponteiro (preview, sem commit); no soltar o commit vai para o
    /// [`Player::seek`] (v. [`PlayerBar::commit_seek`]).
    fn seek_bar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        tidal: &Palette,
        bar_width: Pixels,
        shown_fraction: f32,
        enabled: bool,
    ) -> impl IntoElement {
        let this = cx.entity();
        let weak = this.downgrade();
        let mut bar = div()
            .id("seek-bar")
            .test_support()
            // Até `bar_width`, encolhendo com o espaço que há.
            .flex_1()
            .min_w_0()
            .max_w(bar_width)
            .h(px(SLIDER_HIT_HEIGHT))
            .flex()
            .items_center()
            .on_prepaint(move |bounds, _, cx| {
                let _ = weak.update(cx, |bar, _| bar.seek_bounds = Some(bounds));
            })
            .child(
                div()
                    .w_full()
                    .h(px(PROGRESS_BAR_HEIGHT))
                    .rounded(px(2.0))
                    .bg(tidal.fill_30)
                    .child(
                        div()
                            .h_full()
                            .w(relative(shown_fraction))
                            .rounded(px(2.0))
                            .bg(tidal.accent),
                    ),
            );
        if enabled {
            bar = bar
                .on_mouse_down(
                    MouseButton::Left,
                    window.listener_for(&this, |bar, event: &MouseDownEvent, _, cx| {
                        if let Some(bounds) = bar.seek_bounds {
                            bar.seek_drag = Some(fraction_at(bounds, event.position));
                            cx.notify();
                        }
                    }),
                )
                .on_drag(SeekDrag, |_, _, _, cx| {
                    cx.stop_propagation();
                    cx.new(|_| SeekDrag)
                })
                .on_drag_move(window.listener_for(
                    &this,
                    |bar, event: &DragMoveEvent<SeekDrag>, _, cx| {
                        bar.seek_drag = Some(fraction_at(event.bounds, event.event.position));
                        cx.notify();
                    },
                ))
                .on_mouse_up(
                    MouseButton::Left,
                    window.listener_for(&this, |bar, _, _, cx| bar.commit_seek(cx)),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    window.listener_for(&this, |bar, _, _, cx| bar.commit_seek(cx)),
                );
        }
        bar
    }

    /// Direita: `player-queue`, `player-output`, volume (ícone + slider),
    /// `compact` e a pílula de qualidade no fim (spec §11 + §15). O PiP
    /// vive só em `Route::Video`.
    fn utilities(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        tidal: &Palette,
        view: BarView,
        volume: f32,
        compact: bool,
    ) -> impl IntoElement {
        let quality = view.playing.map(|p| p.actual_quality);
        let enabled = quality.is_some();
        let queue_open = self.queue_panel.read(cx).is_open();
        h_flex()
            .id("player-utilities")
            .test_support()
            .flex_shrink_0()
            .items_center()
            .gap(px(if compact {
                space::SCALE[2]
            } else {
                space::SCALE[4]
            }))
            .child(
                div()
                    .id("queue-drop")
                    .test_support()
                    // Com *Playing next* vazio, o botão Queue é o alvo do
                    // drop de uma faixa vinda de fora; uma linha da própria
                    // fila só se move dentro da seção.
                    .on_drop(cx.listener(|this, drag: &QueueDrag, _, cx| {
                        // Com *Playing next* vazio, é aqui que a faixa cai;
                        // cheia, o alvo é a seção do painel. Uma linha de
                        // seção (qualquer uma) só se move dentro da própria
                        // seção.
                        if drag.from.is_none()
                            && drag.next_up_from.is_none()
                            && this.player.read(cx).queue_view().queued.is_empty()
                        {
                            let track = drag.track.clone();
                            let allowed = drag.allowed;
                            this.player.update(cx, |player, cx| {
                                player.queue_engine_track(track, allowed, cx)
                            });
                        }
                    }))
                    .child(
                        player_button(
                            "queue",
                            icon("player-queue", 24.0).text_color(if queue_open {
                                tidal.accent
                            } else {
                                tidal.text_20
                            }),
                            messages::QUEUE.text(),
                            false,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.queue_panel.update(cx, |panel, cx| panel.toggle(cx));
                        })),
                    ),
            )
            .child(output_button(
                self.output_menu.clone(),
                player_button(
                    "output",
                    icon("player-output", 24.0).text_color(tidal.text_20),
                    messages::AUDIO_OUTPUT.text(),
                    false,
                )
                .accessibility_label(messages::AUDIO_OUTPUT.text()),
            ))
            .child(self.volume_control(window, cx, tidal, volume, enabled))
            .child(
                player_button(
                    "compact",
                    icon("player-compact", 24.0).text_color(tidal.text_20),
                    messages::COMPACT_MODE.text(),
                    false,
                )
                .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleCompact), cx)),
            )
            // O PiP vive só em `Route::Video`: sem botão morto na barra.
            .child(
                div()
                    .id("quality-slot")
                    .test_support()
                    .w(px(BAR_PILL_SLOT_WIDTH))
                    .h(px(BAR_PILL_HEIGHT))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when_some(quality, |slot, actual| {
                        slot.child(self.quality_control(window, cx, tidal, actual))
                    }),
            )
    }

    /// O controle de volume: só o ícone na barra (o clique alterna o
    /// mudo); o trilho mora no popup vertical que abre por hover ou foco.
    fn volume_control(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        tidal: &Palette,
        volume: f32,
        enabled: bool,
    ) -> impl IntoElement {
        let this = cx.entity();
        // O mudo é o volume a zero (`Player::toggle_mute` guarda o de antes).
        let mute_label = if volume <= 0.0 {
            messages::UNMUTE.text()
        } else {
            messages::MUTE.text()
        };
        let open = self.volume_open || self.volume_focus.contains_focused(window, cx);
        div()
            .id("volume-anchor")
            .test_support()
            .relative()
            .track_focus(&self.volume_focus)
            .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                if *inside {
                    this.open_volume_popup(cx);
                } else {
                    this.schedule_volume_close(cx);
                }
            }))
            .child(
                player_button(
                    "volume-mute",
                    icon(volume_popup::icon_name(volume), 24.0).text_color(tidal.text_20),
                    mute_label,
                    false,
                )
                .accessibility_label(mute_label)
                .on_click(window.listener_for(&this, |bar, _, _, cx| {
                    bar.player.update(cx, |player, cx| player.toggle_mute(cx));
                    // O mudo persiste: reabrir com ele ligado volta mutado
                    // em vez de cair no padrão de 50% do primeiro unmute.
                    let before = bar.player.read(cx).volume_before_mute();
                    let dirs = bar.dirs.clone();
                    bar.settings.update(cx, |settings, _| {
                        let _ = settings.set_volume_before_mute(before, dirs.as_ref());
                    });
                })),
            )
            .when(open, |anchor| {
                anchor.child(self.volume_popup(window, cx, tidal, volume, enabled))
            })
    }

    /// O popup do volume: cartão 32x98 acima do botão, trilho vertical de
    /// 75x4 que commita ao vivo no clique e no arraste e anda ±5% na roda.
    fn volume_popup(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        tidal: &Palette,
        volume: f32,
        enabled: bool,
    ) -> impl IntoElement {
        let this = cx.entity();
        let weak = this.downgrade();
        let mut track = div()
            .id("volume-track")
            .test_support()
            .w_full()
            .h(px(volume_popup::TRACK_HEIGHT))
            .flex()
            .items_center()
            .justify_center()
            .on_prepaint(move |bounds, _, cx| {
                let _ = weak.update(cx, |bar, _| bar.volume_track_bounds = Some(bounds));
            })
            .child(
                div()
                    .w(px(volume_popup::TRACK_WIDTH))
                    .h(px(volume_popup::TRACK_HEIGHT))
                    .rounded(px(2.0))
                    .bg(tidal.fill_30)
                    .flex()
                    .flex_col()
                    .justify_end()
                    .child(
                        div()
                            .w_full()
                            .h(relative(volume.clamp(0.0, 1.0)))
                            .rounded(px(2.0))
                            .bg(tidal.text_10),
                    ),
            );
        if enabled {
            track = track
                .on_mouse_down(
                    MouseButton::Left,
                    window.listener_for(&this, |bar, event: &MouseDownEvent, _, cx| {
                        if let Some(bounds) = bar.volume_track_bounds {
                            bar.set_volume_fraction(
                                volume_popup::fraction_at_vertical(bounds, event.position),
                                cx,
                            );
                        }
                    }),
                )
                .on_drag(VolumeDrag, |_, _, _, cx| {
                    cx.stop_propagation();
                    cx.new(|_| VolumeDrag)
                })
                .on_drag_move(window.listener_for(
                    &this,
                    |bar, event: &DragMoveEvent<VolumeDrag>, _, cx| {
                        bar.set_volume_fraction(
                            volume_popup::fraction_at_vertical(event.bounds, event.event.position),
                            cx,
                        );
                    },
                ))
                .on_scroll(
                    window.listener_for(&this, |bar, event: &ScrollEvent, _, cx| {
                        let step = volume_popup::wheel_step(&event.delta);
                        if step != 0.0 {
                            let next = bar.player.read(cx).volume_level() + step;
                            bar.set_volume_fraction(next, cx);
                        }
                    }),
                );
        }
        let mut popup = div()
            .id("volume-popup")
            .test_support()
            .absolute()
            .bottom(px(volume_popup::POPUP_GAP + 32.0))
            .left(px(0.0))
            .w(px(volume_popup::POPUP_WIDTH))
            .h(px(volume_popup::POPUP_HEIGHT))
            .rounded(px(volume_popup::POPUP_RADIUS))
            .bg(tidal.field)
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            // O foco mora no popup aberto: as setas caem no `on_key_down`
            // dele (o `contains_focused` da âncora o mantém aberto).
            .track_focus(&self.volume_focus)
            .aria_label(messages::VOLUME.text());
        if enabled {
            popup = popup.on_key_down(window.listener_for(
                &this,
                |bar, event: &KeyDownEvent, _, cx| {
                    // Com modificador a tecla é dos atalhos globais
                    // (`ctrl-up`/`ctrl-down`); aqui só a seta pura.
                    if event.keystroke.modifiers.modified() {
                        return;
                    }
                    let step = volume_popup::arrow_step(&event.keystroke.key);
                    if step != 0.0 {
                        let next = bar.player.read(cx).volume_level() + step;
                        bar.set_volume_fraction(next, cx);
                    }
                },
            ));
        }
        popup.child(track)
    }

    /// A pílula clicável e o modal da qualidade pedida (C4): a pílula
    /// mostra a qualidade REAL que o TIDAL entrega; o clique abre o modal
    /// ancorado acima dela com os quatro tiers (a pedida vem marcada) e o
    /// rodapé dos Ajustes.
    fn quality_control(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        tidal: &Palette,
        actual: AudioQuality,
    ) -> impl IntoElement {
        let format = self.player.read(cx).stream_format();
        let requested = self.settings.read(cx).tidal_quality;
        let this = cx.entity();
        let weak = this.downgrade();
        div()
            .id("quality-anchor")
            .test_support()
            .relative()
            .on_prepaint(move |bounds, _, cx| {
                let _ = weak.update(cx, |bar, _| bar.quality_anchor_bounds = Some(bounds));
            })
            .child(
                quality_pill_button("quality-pill-hit", actual, format, tidal)
                    .track_focus(&self.quality_pill_focus)
                    .on_key_down(window.listener_for(
                        &this,
                        |this, event: &KeyDownEvent, window, cx| {
                            if event.keystroke.key == "enter" || event.keystroke.key == "space" {
                                this.open_quality(window, cx);
                            }
                        },
                    ))
                    .on_click(window.listener_for(&this, |this, _, window, cx| {
                        this.quality_open = !this.quality_open;
                        // Abrindo com o mouse, o foco cai no modal para o
                        // Escape alcançar o `on_key_down` dele.
                        if this.quality_open {
                            window.focus(&this.quality_focus, cx);
                        }
                        cx.notify();
                    })),
            )
            .when(self.quality_open, |anchor| {
                anchor.child(self.quality_modal(window, cx, tidal, actual, requested))
            })
    }

    /// O modal da qualidade: título com a REAL em reprodução, um item por
    /// tier (id `quality-option-*`, a pedida marcada com `✓`), rodapé
    /// `quality-modal-settings` para a rota dos Ajustes. Fecha no clique
    /// fora (`on_mouse_down_out`, como o dropdown da busca) e no Escape.
    fn quality_modal(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        tidal: &Palette,
        actual: AudioQuality,
        requested: AudioQuality,
    ) -> impl IntoElement {
        let this = cx.entity();
        let title = messages::QUALITY_NOW.fill(&[("quality", &quality_pill_label(actual))]);
        let mut modal = div()
            .id("quality-modal")
            .test_support()
            .absolute()
            .bottom(px(QUALITY_MODAL_GAP))
            .right_0()
            .w(px(QUALITY_MODAL_WIDTH))
            .rounded(px(radius::REGULAR))
            .bg(tidal.floating_surface)
            .border_1()
            .border_color(tidal.divider_20)
            .occlude()
            .track_focus(&self.quality_focus)
            .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                // O aperto na pílula não fecha aqui: o toggle do clique
                // decide (senão o fechar do mouse-down e o abrir do
                // clique se alternam e o modal pisca).
                let inside = this.quality_anchor_bounds.is_some_and(|bounds| {
                    event.position.x >= bounds.origin.x
                        && event.position.x <= bounds.origin.x + bounds.size.width
                        && event.position.y >= bounds.origin.y
                        && event.position.y <= bounds.origin.y + bounds.size.height
                });
                if !inside {
                    this.close_quality(cx);
                }
            }))
            .on_key_down(
                window.listener_for(&this, |bar, event: &KeyDownEvent, _, cx| {
                    if event.keystroke.key == "escape" {
                        bar.close_quality(cx);
                    }
                }),
            )
            .child(
                with_text_style(
                    div()
                        .id("quality-modal-title")
                        .aria_label(title.clone())
                        .test_support()
                        .child(title),
                    typography::PARAGRAPH_10,
                )
                .text_color(tidal.text_20),
            );
        for quality in quality_options() {
            let (id, name) = match quality {
                AudioQuality::Low => ("quality-option-low", messages::QUALITY_LOW),
                AudioQuality::High => ("quality-option-high", messages::QUALITY_HIGH),
                AudioQuality::Lossless => ("quality-option-lossless", messages::QUALITY_LOSSLESS),
                AudioQuality::HiResLossless => ("quality-option-max", messages::QUALITY_MAX),
            };
            let label = if quality == requested {
                format!("✓ {}", name.text())
            } else {
                name.text().to_string()
            };
            modal = modal.child(
                with_text_style(
                    div()
                        .id(id)
                        .aria_label(label.clone())
                        .test_support()
                        .cursor_pointer()
                        .px(px(space::SCALE[3]))
                        .py(px(space::SCALE[2]))
                        .rounded(px(radius::SMALL))
                        .hover(|style| style.bg(tidal.fill_30))
                        .child(label),
                    typography::PARAGRAPH_20,
                )
                .text_color(if quality == requested {
                    tidal.accent
                } else {
                    tidal.text_10
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.apply_quality(quality, cx);
                })),
            );
        }
        modal.child(
            Button::new("quality-modal-settings")
                .rounded(px(radius::PILL))
                .ghost()
                .label(messages::SETTINGS.text())
                .on_click(window.listener_for(&this, |this, _, window, cx| {
                    this.close_quality(cx);
                    if let Some(page) = this.settings_page.clone() {
                        page.update(cx, |page, cx| {
                            page.open_settings_tab(SettingsTab::Playback, window, cx)
                        });
                    } else {
                        this.router
                            .update(cx, |router, cx| router.open(Route::Settings, cx));
                    }
                })),
        )
    }

    /// A qualidade pedida nova: grava nos Ajustes e resolve no player (o
    /// mesmo caminho dos rádios da seção Reprodução), fechando o modal.
    fn apply_quality(&mut self, quality: AudioQuality, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_tidal_quality(quality, dirs.as_ref()) {
                log::warn!("não foi possível gravar a qualidade: {error}");
            }
            cx.notify();
        });
        self.player
            .update(cx, |player, cx| player.set_quality(quality, cx));
        self.close_quality(cx);
    }

    /// Guarda os Ajustes para o rodapé do modal (a shell chama depois de
    /// criar a página, que nasce depois da barra).
    pub(crate) fn set_settings_page(&mut self, page: Entity<SettingsView>, cx: &mut Context<Self>) {
        self.settings_page = Some(page);
        cx.notify();
    }

    /// Abre o modal da qualidade (o Enter/Espaço na pílula); o foco cai
    /// no modal para o Escape alcançar o `on_key_down` dele.
    fn open_quality(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.quality_open {
            self.quality_open = true;
            window.focus(&self.quality_focus, cx);
            cx.notify();
        }
    }

    /// Fecha o modal da qualidade (clique fora, Escape, escolha, Ajustes).
    fn close_quality(&mut self, cx: &mut Context<Self>) {
        if self.quality_open {
            self.quality_open = false;
            cx.notify();
        }
    }

    /// Foca o controle de volume (o teste das setas): com o popup aberto
    /// pelo hover, o foco cai nele e o `on_key_down` recebe as setas.
    #[cfg(test)]
    pub(crate) fn focus_volume(&self, window: &mut Window, cx: &mut gpui_kit::App) {
        window.focus(&self.volume_focus, cx);
    }

    /// Foca o modal da qualidade (o teste do Escape): com ele aberto, o
    /// foco cai nele e o `on_key_down` recebe o Escape.
    #[cfg(test)]
    pub(crate) fn focus_quality(&self, window: &mut Window, cx: &mut gpui_kit::App) {
        window.focus(&self.quality_focus, cx);
    }

    /// Foca a pílula (o teste do teclado): o Enter/Espaço nela abrem o
    /// modal.
    #[cfg(test)]
    pub(crate) fn focus_pill(&self, window: &mut Window, cx: &mut gpui_kit::App) {
        window.focus(&self.quality_pill_focus, cx);
    }

    /// A capa desfocada vinda de fora (só testes): injeta o preparo sem
    /// rede, para a UI provar a camada de desfoque.
    #[cfg(test)]
    pub(crate) fn set_blur_for_test(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        self.blur = backdrop::prepare_blur(bytes);
        cx.notify();
    }

    /// Há desfoque pintável agora (só testes).
    #[cfg(test)]
    pub(crate) fn has_blur_for_test(&self) -> bool {
        self.blur.is_some()
    }

    /// Quantos preparos começaram (só testes: o gate da preferência).
    #[cfg(test)]
    pub(crate) fn prepares_for_test(&self) -> usize {
        self.prepares_for_test
    }

    /// Quantas texturas foram soltas (só testes: o `drop_image`).
    #[cfg(test)]
    pub(crate) fn released_for_test(&self) -> usize {
        self.released_for_test
    }
}

/// Botão de ícone do player: ghost, 32x32, sem círculo de fundo.
fn player_button(id: &'static str, icon: Icon, tooltip: &'static str, disabled: bool) -> Button {
    Button::new(id)
        .ghost()
        .disabled(disabled)
        .tooltip(tooltip)
        .icon(icon)
        .h(px(32.0))
        .w(px(32.0))
        .p_0()
        .rounded_full()
}

/// Rótulo de tempo `m:ss` 12/18 `TEXT_20` com números tabulares.
fn time_label(id: &'static str, text: &str, tidal: &Palette) -> impl IntoElement {
    with_text_style(div().id(id).child(text.to_owned()), TIME_LABEL)
        .text_color(tidal.text_20)
        .font_features(FontFeatures(Arc::new(vec![("tnum".to_string(), 1)])))
}

/// `m:ss` de `secs` (arredondado para o segundo), como os tempos da barra.
fn format_secs(secs: f64) -> String {
    let secs = secs.max(0.0).round() as u64;
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// A fração 0–1 de `position` dentro de `bounds` (eixo x).
fn fraction_at(bounds: Bounds<Pixels>, position: Point<Pixels>) -> f32 {
    if bounds.size.width <= px(0.0) {
        return 0.0;
    }
    ((position.x - bounds.origin.x) / bounds.size.width).clamp(0.0, 1.0)
}

/// O payload do arraste na barra de progresso: o preview é local da barra e
/// o commit acontece no soltar (v. [`PlayerBar::commit_seek`]).
struct SeekDrag;

impl Render for SeekDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

/// O payload do arraste no slider de volume (o volume commita ao vivo, então
/// só o tipo diferencia o arraste ativo).
struct VolumeDrag;

impl Render for VolumeDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

#[cfg(test)]
pub(super) mod tests;
