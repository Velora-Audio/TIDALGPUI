//! Top bar do app desktop do TIDAL (spec §4 + referência): pílula
//! voltar/avançar à esquerda (habilitada por `Router::can_back`/
//! `can_forward`, despachando as ações do roteador) e, à direita, o campo
//! de busca VIVO com dropdown de sugestões e o avatar. Ela é o conteúdo da
//! barra de título desenhada pelo app; os controles de janela vêm depois
//! do avatar, no fim da linha.
//!
//! A busca (`SearchBar`, entidade própria): o input é o `Input` do
//! GPUI-KIT; cada tecla agenda um `suggest` com debounce de ~200 ms (só a
//! consulta mais recente dispara o pedido — digitar de novo cancela o
//! anterior pela geração; consulta em branco nem sai, regra F1); as setas
//! navegam no dropdown, Enter abre a rota de busca com a consulta e o
//! clique numa sugestão abre a rota do item (faixa/vídeo ainda não têm
//! tela própria: vai para a busca). Escape fecha o dropdown.
//!
//! No `SignedIn` o avatar mostra a foto do usuário (`Image::url(80, 80)`)
//! ou a inicial do nome sobre `IMAGE_PLACEHOLDER`, com o nome no tooltip, e
//! abre um menu com "Settings" e "Log out" (`Session::sign_out`).

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui_kit::base::{InteractiveElementExt, TestSupportExt};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState, MoveDown, MoveUp};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Disableable, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, InteractiveElement, IntoElement, MouseButton,
    ObjectFit, ParentElement, Render, RenderOnce, StatefulInteractiveElement, Styled, StyledImage,
    Subscription, Task, Window, div, img, px,
};
use tidalgpui_library::{LibraryHandle, RECENT_SEARCHES_CAP, RecentKind, RecentSearch};
use tidalgpui_model as model;
use tidalgpui_model::{AlbumId, ArtistId, PlaylistId, SearchTopHit};

use crate::error_text::api_error_text;
use crate::messages;
use crate::router::{self, Route, Router};
use crate::session::{AuthState, Session};
use crate::shared_library;
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{layout, radius, space, typography};

use super::pages::cards::cover_url;
use super::{icon, with_text_style};

/// Debounce das sugestões (~200 ms, como o desktop do TIDAL).
const SUGGEST_DEBOUNCE: Duration = Duration::from_millis(200);

/// Largura do campo de busca (spec §4).
const SEARCH_WIDTH: f32 = 280.0;

/// Altura do campo/linha do dropdown.
const SEARCH_HEIGHT: f32 = 36.0;
const SUGGESTION_ROW_HEIGHT: f32 = 40.0;

/// A top bar, conteúdo da barra de título da coluna principal.
#[derive(IntoElement)]
pub struct TopBar {
    session: Entity<Session>,
    router: Entity<Router>,
    search: Entity<SearchBar>,
}

impl TopBar {
    pub fn new(
        session: Entity<Session>,
        router: Entity<Router>,
        search: Entity<SearchBar>,
    ) -> Self {
        Self {
            session,
            router,
            search,
        }
    }
}

impl RenderOnce for TopBar {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        h_flex()
            .h(px(layout::HEADER_HEIGHT))
            .w_full()
            .items_center()
            .pr(px(space::SCALE[3]))
            .child(nav_pill(&self.router, &tidal, cx))
            .child(div().flex_1().min_w_0())
            .child(self.search.clone())
            .child(offline_indicator(&self.session, cx))
            // Depois do avatar, os controles de janela (desenhados pela
            // `TitleBar` no fim da linha).
            .child(div().w(px(space::SCALE[3])).flex_shrink_0())
            .child(account(&self.session, &self.router, cx))
    }
}

/// O indicador offline (F6/T9, mínimo): aparece quando a sessão está
/// guardada. A faixa completa e o "Go online" chegam na Task 10.
fn offline_indicator(session: &Entity<Session>, cx: &mut App) -> AnyElement {
    if !session.read(cx).is_offline() {
        return div().into_any_element();
    }
    with_text_style(
        div()
            .id("offline-indicator")
            .test_support()
            .child(messages::OFFLINE_INDICATOR.text()),
        typography::PARAGRAPH_20,
    )
    .text_color(cx.tidal().text_30)
    .into_any_element()
}

/// Pílula voltar/avançar: 70x36, raio `FULL`, fundo `HEADER_CHIP`, padding 2,
/// gap 2, dois botões 32x32 circulares (spec §4/§13). Habilitados por
/// `Router::can_back`/`can_forward`; o clique despacha as ações
/// [`router::Back`]/[`router::Forward`] (as mesmas do Alt+←/→, ligadas em
/// `router::init`).
fn nav_pill(router: &Entity<Router>, tidal: &Palette, cx: &mut App) -> impl IntoElement {
    let can_back = router.read(cx).can_back();
    let can_forward = router.read(cx).can_forward();
    h_flex()
        .h(px(36.0))
        .p(px(space::SCALE[1]))
        .gap(px(space::SCALE[1]))
        .rounded_full()
        .bg(tidal.header_chip)
        .child(nav_button(
            "nav-back",
            IconName::ChevronLeft,
            messages::BACK.text(),
            can_back,
            router::Back,
            tidal,
        ))
        .child(nav_button(
            "nav-forward",
            IconName::ChevronRight,
            messages::FORWARD.text(),
            can_forward,
            router::Forward,
            tidal,
        ))
}

/// Botão circular do pill de navegação: habilitado só quando há histórico
/// naquela direção; o clique despacha a ação de navegação na janela (o
/// handler global do roteador recebe).
fn nav_button<A: gpui_kit::Action + Clone>(
    id: &'static str,
    icon: IconName,
    tooltip: &'static str,
    enabled: bool,
    action: A,
    tidal: &Palette,
) -> impl IntoElement {
    Button::new(id)
        .ghost()
        .disabled(!enabled)
        .tooltip(tooltip)
        .icon(Icon::new(icon).text_color(tidal.text_30))
        .h(px(32.0))
        .w(px(32.0))
        .p_0()
        .rounded_full()
        .when(enabled, move |button| {
            button
                .on_click(move |_, window, cx| window.dispatch_action(Box::new(action.clone()), cx))
        })
}

/// O campo de busca vivo com o dropdown de sugestões: uma entidade à parte
/// (`SearchBar`), dono do `InputState`, do debounce e da navegação pelo
/// teclado.
pub struct SearchBar {
    session: Entity<Session>,
    router: Entity<Router>,
    /// O estado do input (o `Input` do kit renderiza em cima dele).
    input: Entity<InputState>,
    /// O texto de ajuda que o campo guarda (refeito ao trocar o idioma).
    hint: &'static str,
    /// As sugestões da consulta corrente.
    suggestions: Vec<SearchTopHit>,
    /// As buscas recentes da conta (mostradas com o campo vazio).
    recents: Vec<RecentSearch>,
    /// O dropdown está aberto?
    open: bool,
    /// A linha selecionada pelas setas (`None` = nenhuma).
    selected: Option<usize>,
    /// A geração do debounce: só a consulta mais recente dispara pedido.
    era: u64,
    /// Observa o input (Change → debounce; Enter → rota de busca).
    _observe_input: Subscription,
    /// A ponte do pedido de sugestões em voo.
    _task: Option<Task<()>>,
}

impl SearchBar {
    pub fn new(
        session: Entity<Session>,
        router: Entity<Router>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let hint = messages::SEARCH.text();
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let observe_input = cx.subscribe(&input, |this, _input, event, cx| match event {
            InputEvent::Change => this.on_change(cx),
            InputEvent::PressEnter { .. } => this.submit(cx),
            _ => {}
        });
        Self {
            session,
            router,
            input,
            hint,
            suggestions: Vec::new(),
            recents: Vec::new(),
            open: false,
            selected: None,
            era: 0,
            _observe_input: observe_input,
            _task: None,
        }
    }

    /// Leva o teclado para o campo.
    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
        if self.input.read(cx).value().trim().is_empty() {
            self.show_recents(cx);
        }
    }

    /// Mudou o texto: agenda o `suggest` com debounce. Consulta em branco
    /// nem agenda (regra F1 — sem requisição); cada tecla nova cancela o
    /// pedido anterior pela geração.
    fn on_change(&mut self, cx: &mut Context<Self>) {
        self.era = self.era.wrapping_add(1);
        let era = self.era;
        let query = self.input.read(cx).value().to_string();
        if query.trim().is_empty() {
            self.suggestions.clear();
            self.open = false;
            self.selected = None;
            cx.notify();
            self.show_recents(cx);
            return;
        }
        self.open = true;
        self.selected = None;
        cx.notify();
        let Some(api) = self.session.read(cx).api() else {
            return;
        };
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SUGGEST_DEBOUNCE).await;
            // Só a era corrente dispara o pedido: digitou de novo no meio
            // do debounce, o timer velho morre aqui sem requisição.
            let alive = this.update(cx, |this, _| this.era == era).unwrap_or(false);
            if !alive {
                return;
            }
            let load = crate::runtime::spawn({
                let api = api.clone();
                let query = query.clone();
                async move { api.suggest(&query).await }
            });
            let result = load
                .await
                .map_err(|_| messages::SOMETHING_WRONG.text().to_string())
                .and_then(|hits| hits.map_err(|error| api_error_text(&error)));
            let _ = this.update(cx, |this, cx| this.apply(era, result, cx));
        });
        self._task = Some(task);
    }

    /// A resposta do `suggest` chegou: entra só se a geração ainda é a
    /// corrente (resposta atrasada não sobrescreve a consulta do usuário).
    fn apply(
        &mut self,
        era: u64,
        result: Result<Vec<SearchTopHit>, String>,
        cx: &mut Context<Self>,
    ) {
        if self.era != era {
            return;
        }
        match result {
            Ok(hits) => {
                self.suggestions = hits;
                self.open = !self.suggestions.is_empty();
                self.selected = None;
            }
            Err(_) => {
                // Falha: o dropdown fecha, a consulta segue no campo.
                self.suggestions.clear();
                self.open = false;
                self.selected = None;
            }
        }
        cx.notify();
    }

    /// Enter: abre a página de busca com a consulta corrente (e fecha o
    /// dropdown).
    fn submit(&mut self, cx: &mut Context<Self>) {
        let query = self.input.read(cx).value().to_string();
        self.open = false;
        self.selected = None;
        cx.notify();
        if query.trim().is_empty() {
            return;
        }
        let route = Route::Search { query };
        self.router.update(cx, |router, cx| router.open(route, cx));
    }

    /// Seta para baixo/alto no dropdown: move a linha selecionada.
    fn move_selection(&mut self, delta: i64, cx: &mut Context<Self>) {
        if !self.open || self.suggestions.is_empty() {
            return;
        }
        let len = self.suggestions.len() as i64;
        self.selected = Some(match self.selected {
            None => {
                if delta > 0 {
                    0
                } else {
                    (len - 1) as usize
                }
            }
            Some(index) => (index as i64 + delta).clamp(0, len - 1) as usize,
        });
        cx.notify();
    }

    /// Escape: fecha o dropdown.
    fn close(&mut self, cx: &mut Context<Self>) {
        self.open = false;
        self.selected = None;
        cx.notify();
    }

    /// Clique numa sugestão: abre a rota do item (álbum/artista/playlist);
    /// faixa e vídeo ainda não têm tela própria nesta fase — vão para a
    /// busca com a consulta corrente.
    fn open_hit(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(hit) = self.suggestions.get(index).cloned() else {
            return;
        };
        self.remember(recent_of(&hit), cx);
        let route = match hit {
            SearchTopHit::Album(album) => Some(Route::Album(album.id)),
            SearchTopHit::Artist(artist) => Some(Route::Artist(artist.id)),
            SearchTopHit::Playlist(playlist) => Some(Route::Playlist(playlist.id)),
            SearchTopHit::Track(_) | SearchTopHit::Video(_) => None,
        };
        self.close(cx);
        let query = self.input.read(cx).value().to_string();
        let route = route.unwrap_or(Route::Search { query });
        self.router.update(cx, |router, cx| router.open(route, cx));
    }
}

impl SearchBar {
    /// O banco da biblioteca da conta da sessão, se já abriu.
    fn library(&self, cx: &App) -> Option<LibraryHandle> {
        shared_library::shared(cx)?.read(cx).handle()
    }

    /// Com o campo vazio, o dropdown mostra as buscas recentes da conta.
    fn show_recents(&mut self, cx: &mut Context<Self>) {
        let Some(library) = self.library(cx) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = library.recent_searches().await;
            let _ = this.update(cx, |this, cx| {
                if !this.input.read(cx).value().trim().is_empty() {
                    return;
                }
                match result {
                    Ok(list) => {
                        this.recents = list;
                        this.open = !this.recents.is_empty();
                    }
                    Err(error) => log::warn!("as buscas recentes não foram lidas: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Põe um resultado aberto no topo das buscas recentes, aqui e no banco.
    fn remember(&mut self, item: RecentSearch, cx: &mut Context<Self>) {
        self.recents
            .retain(|known| !(known.kind == item.kind && known.id == item.id));
        self.recents.insert(0, item.clone());
        self.recents.truncate(RECENT_SEARCHES_CAP);
        if let Some(library) = self.library(cx) {
            let opened_ms = now_ms();
            cx.spawn(async move |_, _| {
                if let Err(error) = library.remember_recent_search(item, opened_ms).await {
                    log::warn!("a busca recente não foi gravada: {error}");
                }
            })
            .detach();
        }
    }

    /// Clique numa busca recente: sobe para o topo e abre o item.
    fn open_recent(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(item) = self.recents.get(index).cloned() else {
            return;
        };
        self.remember(item.clone(), cx);
        self.close(cx);
        let route = recent_route(&item);
        self.router.update(cx, |router, cx| router.open(route, cx));
    }

    /// O botão de limpar: esquece as buscas recentes da conta.
    fn clear_recents(&mut self, cx: &mut Context<Self>) {
        self.recents.clear();
        self.open = false;
        cx.notify();
        if let Some(library) = self.library(cx) {
            cx.spawn(async move |_, _| {
                if let Err(error) = library.clear_recent_searches().await {
                    log::warn!("as buscas recentes não foram apagadas: {error}");
                }
            })
            .detach();
        }
    }

    /// As buscas recentes, com o campo vazio: as dez mais recentes e o
    /// botão de limpar no cabeçalho.
    fn render_recents(&self, tidal: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .id("recent-searches")
            .test_support()
            .absolute()
            .top(px(SEARCH_HEIGHT + 4.0))
            .left_0()
            .w(px(SEARCH_WIDTH + 40.0))
            .max_h(px(SUGGESTION_ROW_HEIGHT * 11.0))
            .overflow_hidden()
            .bg(tidal.floating_surface)
            .border_1()
            .border_color(tidal.divider_20)
            .rounded(px(radius::REGULAR))
            .shadow_lg()
            .py(px(space::SCALE[1]))
            .child(
                h_flex()
                    .id("recent-searches-header")
                    .w_full()
                    .h(px(SUGGESTION_ROW_HEIGHT))
                    .items_center()
                    .justify_between()
                    .px(px(space::SCALE[3]))
                    .child(
                        with_text_style(
                            div().child(messages::RECENT_SEARCHES.text()),
                            typography::PARAGRAPH_20,
                        )
                        .text_color(tidal.text_30),
                    )
                    .child(
                        div()
                            .id("clear-recent-searches")
                            .cursor_pointer()
                            .text_color(tidal.text_30)
                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                window.prevent_default()
                            })
                            .on_click(cx.listener(|this, _, _, cx| this.clear_recents(cx)))
                            .child(icon("list-x", 16.0)),
                    ),
            )
            .children(
                self.recents
                    .iter()
                    .take(RECENT_ROWS)
                    .enumerate()
                    .map(|(index, item)| {
                        h_flex()
                            .id(format!("recent-{index}"))
                            .test_support()
                            .w_full()
                            .h(px(SUGGESTION_ROW_HEIGHT))
                            .items_center()
                            .gap(px(space::SCALE[3]))
                            .px(px(space::SCALE[3]))
                            .cursor_pointer()
                            .rounded(px(radius::REGULAR))
                            .text_color(tidal.text_20)
                            .hover(|style| style.bg(tidal.surface_10))
                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                window.prevent_default()
                            })
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.open_recent(index, cx)),
                            )
                            .child(recent_icon(item.kind, tidal))
                            .child(
                                v_flex()
                                    .overflow_hidden()
                                    .child(
                                        with_text_style(
                                            div().child(item.title.clone()),
                                            typography::PARAGRAPH_20,
                                        )
                                        .overflow_hidden()
                                        .text_ellipsis(),
                                    )
                                    .child(
                                        with_text_style(
                                            div().child(recent_detail(item)),
                                            typography::PARAGRAPH_20,
                                        )
                                        .text_color(tidal.text_30)
                                        .overflow_hidden()
                                        .text_ellipsis(),
                                    ),
                            )
                            .into_any_element()
                    }),
            )
    }
}

impl Render for SearchBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hint = messages::SEARCH.text();
        if self.hint != hint {
            self.hint = hint;
            self.input
                .update(cx, |input, cx| input.set_placeholder(hint, window, cx));
        }
        let tidal = cx.tidal().clone();
        let input = self.input.clone();
        let blank = self.input.read(cx).value().trim().is_empty();
        let dropdown = self.open
            && if blank {
                !self.recents.is_empty()
            } else {
                !self.suggestions.is_empty()
            };
        div()
            .id("search-bar")
            .relative()
            // Teclado com o input focado: as setas do dropdown llegan aqui
            // porque o input single-line não as consome (só em multi-linha)
            // e o Escape propaga. O Enter chega pelo evento `PressEnter`.
            .on_action(cx.listener(|this, _: &MoveDown, _, cx| this.move_selection(1, cx)))
            .on_action(cx.listener(|this, _: &MoveUp, _, cx| this.move_selection(-1, cx)))
            .on_action(cx.listener(|this, _: &Escape, _, cx| this.close(cx)))
            .child(
                h_flex()
                    .id("search-field")
                    // O duplo clique seleciona a palavra; sem parar aqui ele
                    // sobe até a `TitleBar`, que dá zoom na janela.
                    .on_double_click(|_, _, cx| cx.stop_propagation())
                    .h(px(SEARCH_HEIGHT))
                    .w(px(SEARCH_WIDTH))
                    .items_center()
                    .pl(px(space::SCALE[4]))
                    .pr(px(space::SCALE[3]))
                    .gap(px(space::SCALE[3]))
                    .rounded_full()
                    .bg(tidal.header_chip)
                    .text_color(tidal.text_20)
                    .child(
                        Input::new(&input)
                            .id("search-input")
                            .appearance(false)
                            .prefix(Icon::new(IconName::Search).with_size(px(16.0))),
                    ),
            )
            .when(dropdown && blank, |this| {
                this.child(self.render_recents(&tidal, cx))
            })
            .when(dropdown && !blank, |this| {
                this.child(self.render_dropdown(&tidal, cx))
            })
    }
}

impl SearchBar {
    /// O dropdown de sugestões, absolute embaixo do campo.
    fn render_dropdown(&self, tidal: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let selected = self.selected;
        v_flex()
            .id("suggestions-dropdown")
            .test_support()
            .absolute()
            .top(px(SEARCH_HEIGHT + 4.0))
            .left_0()
            .w(px(SEARCH_WIDTH + 40.0))
            .max_h(px(SUGGESTION_ROW_HEIGHT * 8.0))
            .overflow_hidden()
            .bg(tidal.floating_surface)
            .border_1()
            .border_color(tidal.divider_20)
            .rounded(px(radius::REGULAR))
            .shadow_lg()
            .py(px(space::SCALE[1]))
            .children(self.suggestions.iter().enumerate().map(|(index, hit)| {
                let is_selected = selected == Some(index);
                h_flex()
                    .id(format!("suggestion-{index}"))
                    .test_support()
                    .w_full()
                    .h(px(SUGGESTION_ROW_HEIGHT))
                    .items_center()
                    .gap(px(space::SCALE[3]))
                    .px(px(space::SCALE[3]))
                    .cursor_pointer()
                    .rounded(px(radius::REGULAR))
                    .when(is_selected, |row| row.bg(tidal.surface_10))
                    .hover(|style| style.bg(tidal.surface_10))
                    .text_color(if is_selected {
                        tidal.text_10
                    } else {
                        tidal.text_20
                    })
                    // Segura o foco no input (o clique não derruba o dropdown
                    // antes do click).
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(cx.listener(move |this, _, _, cx| this.open_hit(index, cx)))
                    .child(hit_icon(hit, tidal))
                    .child(
                        with_text_style(div().child(hit_title(hit)), typography::PARAGRAPH_20)
                            .overflow_hidden()
                            .text_ellipsis(),
                    )
                    .into_any_element()
            }))
    }
}

/// Quantas buscas recentes o dropdown mostra com o campo vazio.
const RECENT_ROWS: usize = 10;

/// O resultado de uma sugestão, como fica nas buscas recentes.
fn recent_of(hit: &SearchTopHit) -> RecentSearch {
    match hit {
        SearchTopHit::Track(track) => RecentSearch {
            kind: RecentKind::Track,
            id: track.id.0.to_string(),
            title: track.title.clone(),
            subtitle: artist_names(&track.artists),
            cover: track
                .album
                .as_ref()
                .and_then(|album| album.cover.as_ref())
                .map(cover_url),
        },
        SearchTopHit::Album(album) => RecentSearch {
            kind: RecentKind::Album,
            id: album.id.0.to_string(),
            title: album.title.clone(),
            subtitle: artist_names(&album.artists),
            cover: album.cover.as_ref().map(cover_url),
        },
        SearchTopHit::Artist(artist) => RecentSearch {
            kind: RecentKind::Artist,
            id: artist.id.0.to_string(),
            title: artist.name.clone(),
            subtitle: String::new(),
            cover: artist.picture.as_ref().map(cover_url),
        },
        SearchTopHit::Playlist(playlist) => RecentSearch {
            kind: RecentKind::Playlist,
            id: playlist.id.0.clone(),
            title: playlist.title.clone(),
            subtitle: String::new(),
            cover: playlist.image.as_ref().map(cover_url),
        },
        SearchTopHit::Video(video) => RecentSearch {
            kind: RecentKind::Video,
            id: video.id.0.to_string(),
            title: video.title.clone(),
            subtitle: artist_names(&video.artists),
            cover: video.cover.as_ref().map(cover_url),
        },
    }
}

/// A rota que abre um resultado guardado. Faixa e vídeo não têm tela
/// própria: a busca pelo título os traz de volta.
fn recent_route(item: &RecentSearch) -> Route {
    match (item.kind, item.id.parse::<u64>()) {
        (RecentKind::Album, Ok(id)) => Route::Album(AlbumId(id)),
        (RecentKind::Artist, Ok(id)) => Route::Artist(ArtistId(id)),
        (RecentKind::Playlist, _) => Route::Playlist(PlaylistId(item.id.clone())),
        _ => Route::Search {
            query: item.title.clone(),
        },
    }
}

/// O rótulo do tipo e os nomes, na linha de baixo de uma busca recente
/// ("Album · Artista"; artista fica só com o nome).
fn recent_detail(item: &RecentSearch) -> String {
    let label = match item.kind {
        RecentKind::Track => messages::TRACK.text(),
        RecentKind::Album => messages::ALBUM.text(),
        RecentKind::Artist => return String::new(),
        RecentKind::Playlist => messages::PLAYLIST.text(),
        RecentKind::Video => messages::VIDEO.text(),
    };
    if item.subtitle.is_empty() {
        label.to_string()
    } else {
        format!("{label} · {}", item.subtitle)
    }
}

/// O ícone de uma busca recente, pelo tipo.
fn recent_icon(kind: RecentKind, tidal: &Palette) -> Icon {
    let icon = match kind {
        RecentKind::Track => icon("music", 16.0),
        RecentKind::Album => icon("disc-3", 16.0),
        RecentKind::Artist => Icon::new(IconName::User).with_size(px(16.0)),
        RecentKind::Playlist => icon("list-music", 16.0),
        RecentKind::Video => icon("videos", 16.0),
    };
    icon.text_color(tidal.text_30)
}

fn artist_names(artists: &[model::ArtistRef]) -> String {
    artists
        .iter()
        .map(|artist| artist.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as i64)
}

/// O ícone da linha, pelo tipo do hit.
fn hit_icon(hit: &SearchTopHit, tidal: &Palette) -> Icon {
    let icon = match hit {
        SearchTopHit::Track(_) => icon("music", 16.0),
        SearchTopHit::Album(_) => icon("disc-3", 16.0),
        // Artista cai no lucide do kit (não há `user.svg` nos ícones próprios).
        SearchTopHit::Artist(_) => Icon::new(IconName::User).with_size(px(16.0)),
        SearchTopHit::Playlist(_) => icon("list-music", 16.0),
        SearchTopHit::Video(_) => icon("videos", 16.0),
    };
    icon.text_color(tidal.text_30)
}

/// O texto da linha, pelo tipo do hit.
fn hit_title(hit: &SearchTopHit) -> String {
    match hit {
        SearchTopHit::Track(track) => track.title.clone(),
        SearchTopHit::Album(album) => album.title.clone(),
        SearchTopHit::Artist(artist) => artist.name.clone(),
        SearchTopHit::Playlist(playlist) => playlist.title.clone(),
        SearchTopHit::Video(video) => video.title.clone(),
    }
}

/// Avatar da conta: no `SignedIn`, foto do usuário (ou a inicial do nome)
/// com o nome no tooltip, abrindo o menu com "Log out"; fora dele, o
/// placeholder circular.
fn account(session: &Entity<Session>, router: &Entity<Router>, cx: &mut App) -> AnyElement {
    let tidal = cx.tidal().clone();
    match session.read(cx).state() {
        AuthState::SignedIn { user, .. } => {
            let name = user.name.clone();
            let session = session.clone();
            let router = router.clone();
            Popover::new("account-menu")
                .trigger(
                    Button::new("account-avatar")
                        .ghost()
                        .tooltip(name)
                        .h(px(32.0))
                        .w(px(32.0))
                        .p_0()
                        .rounded_full()
                        .child(avatar_visual(user, &tidal)),
                )
                .content(move |_, _, cx| {
                    let menu = cx.entity();
                    v_flex()
                        .w(px(180.0))
                        .child(
                            div().id("account-my-activity").test_support().child(
                                Button::new("account-my-activity-button")
                                    .ghost()
                                    .label(messages::MY_ACTIVITY.text())
                                    .w_full()
                                    .on_click({
                                        let router = router.clone();
                                        let menu = menu.clone();
                                        move |_, window, cx| {
                                            menu.update(cx, |menu, cx| menu.dismiss(window, cx));
                                            router.update(cx, |router, cx| {
                                                router.open(Route::MyActivity, cx)
                                            });
                                        }
                                    }),
                            ),
                        )
                        .child(
                            Button::new("account-settings")
                                .ghost()
                                .label(messages::SETTINGS.text())
                                .w_full()
                                .on_click({
                                    let router = router.clone();
                                    move |_, window, cx| {
                                        menu.update(cx, |menu, cx| menu.dismiss(window, cx));
                                        router.update(cx, |router, cx| {
                                            router.open(Route::Settings, cx)
                                        });
                                    }
                                }),
                        )
                        .child(
                            Button::new("log-out")
                                .ghost()
                                .label(messages::LOG_OUT.text())
                                .w_full()
                                .on_click({
                                    let session = session.clone();
                                    move |_, _, cx| {
                                        session.update(cx, |session, cx| session.sign_out(cx))
                                    }
                                }),
                        )
                })
                .into_any_element()
        }
        _ => avatar_placeholder(&tidal).into_any_element(),
    }
}

/// Avatar circular 32x32 com a foto do usuário (`Image::url(80, 80)` via
/// `img()`), ou a inicial do nome sobre `IMAGE_PLACEHOLDER` quando não há
/// foto.
fn avatar_visual(user: &model::User, tidal: &Palette) -> impl IntoElement {
    match &user.picture {
        Some(picture) => img(picture.url(80, 80))
            .w(px(32.0))
            .h(px(32.0))
            .rounded_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        None => div()
            .w(px(32.0))
            .h(px(32.0))
            .flex_shrink_0()
            .rounded_full()
            .bg(tidal.image_placeholder)
            .flex()
            .items_center()
            .justify_center()
            .child(
                with_text_style(div().child(initial(&user.name)), typography::BODY)
                    .text_color(tidal.text_10),
            )
            .into_any_element(),
    }
}

/// A inicial do nome do usuário (maiúscula), ou vazio se o nome é vazio.
fn initial(name: &str) -> String {
    name.chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_default()
}

/// Avatar circular placeholder: 32x32, fundo `IMAGE_PLACEHOLDER`.
fn avatar_placeholder(tidal: &Palette) -> impl IntoElement {
    div()
        .w(px(32.0))
        .h(px(32.0))
        .flex_shrink_0()
        .rounded_full()
        .bg(tidal.image_placeholder)
}
