//! Sidebar viva do app desktop do TIDAL (spec §3 + referência
//! `labs/TidalFast/src/ui/sidebar.rs`): as linhas de navegação (Music,
//! Search, Collection, Liked Songs) abrem rotas no [`Router`], a seção
//! "Playlists" mostra as playlists DO USUÁRIO (de [`crate::playlists`],
//! cache-first) e o botão recolher
//! (Ctrl+B, persistido em [`Settings::sidebar_collapsed`]) vira a barra em
//! um rail de ícones (72px, como o TidalFast).
//!
//! O overlay de "tocando" (alto-falante) na linha da playlist do contexto
//! ficou para depois: exigiria uma dependência nova do [`crate::player`]
//! nesta entidade.

use desktop_platform::paths::AppDirs;
#[cfg(test)]
use gpui_kit::App;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Context, Entity, InteractiveElement, IntoElement, ObjectFit, ParentElement, Render,
    StatefulInteractiveElement, Styled, StyledImage, Subscription, Window, div, img, px,
};
use tidalgpui_model as model;

use crate::pages::store::Loadable;
use crate::playlists::Playlists;
use crate::router::{Route, Router};
use crate::settings::Settings;
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{layout, radius, space, typography};

use super::{icon, playlist_menu, with_text_style};

/// Rótulo de item de navegação: 14/22 w600 (spec §3).
const NAV_LABEL: typography::TextStyle = typography::TextStyle {
    size: 14.0,
    line_height: 22.0,
    weight: 600,
    uppercase: false,
    letter_spacing: 0.0,
};

/// Rótulo da seção "Playlists": 14/22 w500 (spec §3).
const SECTION_LABEL: typography::TextStyle = typography::TextStyle {
    size: 14.0,
    line_height: 22.0,
    weight: 500,
    uppercase: false,
    letter_spacing: 0.0,
};

/// Rótulo de linha de playlist: 14/22 w400.
const PLAYLIST_LABEL: typography::TextStyle = typography::TextStyle {
    size: 14.0,
    line_height: 22.0,
    weight: 400,
    uppercase: false,
    letter_spacing: 0.0,
};

/// Altura do item de navegação (spec §3).
const NAV_ITEM_HEIGHT: f32 = 40.0;

/// Altura da linha de playlist na seção.
const PLAYLIST_ROW_HEIGHT: f32 = 32.0;

/// Largura do rail (sidebar recolhida), como o `RAIL_WIDTH` do TidalFast.
const RAIL_WIDTH: f32 = 72.0;

/// Quantas linhas esqueleto enquanto as playlists carregam.
const SKELETON_ROWS: usize = 6;

/// A sidebar da janela: marca, botão recolher, navegação viva e as
/// playlists do usuário ([`crate::playlists`]).
pub struct Sidebar {
    playlists: Entity<Playlists>,
    router: Entity<Router>,
    settings: Entity<Settings>,
    /// Os diretórios do app (a gravação das configurações usa); `None`
    /// quando o sistema não deu diretórios.
    dirs: Option<AppDirs>,
    /// Re-renderiza quando as playlists mudam.
    _playlists: Subscription,
    /// Re-renderiza ao mudar de rota (a linha selecionada segue o
    /// roteador).
    _router: Subscription,
    /// Re-renderiza ao recolher/expandir (o settings persiste).
    _settings: Subscription,
}

impl Sidebar {
    pub fn new(
        playlists: Entity<Playlists>,
        router: Entity<Router>,
        settings: Entity<Settings>,
        dirs: Option<AppDirs>,
        cx: &mut Context<Self>,
    ) -> Self {
        let playlists_sub = cx.observe(&playlists, |_, _, cx| cx.notify());
        let router_sub = cx.observe(&router, |_, _, cx| cx.notify());
        let settings_sub = cx.observe(&settings, |_, _, cx| cx.notify());
        Self {
            playlists,
            router,
            settings,
            dirs,
            _playlists: playlists_sub,
            _router: router_sub,
            _settings: settings_sub,
        }
    }

    /// As playlists do usuário, por estado (cache pintado, carregando,
    /// falha com retry) — os testes conferem o cache-first por aqui.
    #[cfg(test)]
    pub fn playlists<'a>(&self, cx: &'a App) -> &'a Loadable<Vec<model::Playlist>> {
        self.playlists.read(cx).list()
    }

    /// Recolhe/expande a sidebar (o botão dela; o Ctrl+B chama o mesmo
    /// toggle pela shell): persiste em `Settings`.
    fn toggle_collapsed(&mut self, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        if let Err(error) = self.settings.update(cx, |settings, _| {
            settings.toggle_sidebar_collapsed(dirs.as_ref())
        }) {
            log::warn!("não foi possível gravar o estado da sidebar: {error}");
        }
    }
}

impl Render for Sidebar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        if self.settings.read(cx).sidebar_collapsed {
            self.render_rail(&tidal, cx).into_any_element()
        } else {
            self.render_panel(&tidal, cx).into_any_element()
        }
    }
}

impl Sidebar {
    /// O painel expandido (240px): marca + botão recolher, navegação viva
    /// e a seção "Playlists" rolável.
    fn render_panel(&mut self, tidal: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self.router.read(cx).current().clone();
        v_flex()
            .w(px(layout::SIDEBAR_WIDTH))
            .h_full()
            .flex_shrink_0()
            .bg(tidal.window_bg)
            .border_r_1()
            .border_color(tidal.divider_20)
            // Topo: marca à esquerda centrada na linha de 56 e, à direita,
            // o botão recolher. No macOS os semáforos ficam sobre a sidebar
            // e a marca começa em x=80. A linha inteira arrasta a janela.
            .child(
                h_flex()
                    .id("sidebar-header")
                    .h(px(layout::HEADER_HEIGHT))
                    .items_center()
                    .justify_between()
                    .px(px(space::SCALE[4]))
                    .when(cfg!(target_os = "macos"), |row| row.pl(px(80.0)))
                    .on_mouse_down(gpui_kit::MouseButton::Left, |_, window, _| {
                        if !window.default_prevented() {
                            window.start_window_move();
                        }
                    })
                    .child(with_text_style(
                        div().child("TIDAL"),
                        typography::SMALL_HEADER_TITLE,
                    ))
                    .child(
                        Button::new("collapse-sidebar")
                            .ghost()
                            .tooltip("Collapse sidebar (Ctrl+B)")
                            .icon(icon("arrow-left-to-line", 16.0).text_color(tidal.text_30))
                            .h(px(32.0))
                            .w(px(32.0))
                            .p_0()
                            .rounded_full()
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_collapsed(cx))),
                    ),
            )
            // Grupo de navegação: x16, itens de 40 (passo 40). Cada linha
            // abre a rota no roteador; a selecionada segue a rota corrente.
            .child(
                v_flex()
                    .px(px(space::SCALE[4]))
                    .child(nav_row(
                        "nav-music",
                        icon("music", 24.0),
                        "Music",
                        Route::Home,
                        current == Route::Home,
                        &self.router,
                        tidal,
                    ))
                    .child(nav_row(
                        "nav-search",
                        Icon::new(IconName::Search).with_size(px(24.0)),
                        "Search",
                        Route::Search {
                            query: String::new(),
                        },
                        matches!(current, Route::Search { .. }),
                        &self.router,
                        tidal,
                    ))
                    .child(nav_row(
                        "nav-collection",
                        icon("library", 24.0),
                        "Collection",
                        Route::Collection,
                        current == Route::Collection,
                        &self.router,
                        tidal,
                    ))
                    .child(nav_row(
                        "nav-liked-songs",
                        icon("heart", 24.0),
                        "Liked Songs",
                        Route::LikedSongs,
                        current == Route::LikedSongs,
                        &self.router,
                        tidal,
                    )),
            )
            // A seção "Playlists" rola no espaço que sobra.
            .child(
                v_flex()
                    .mt(px(space::SCALE[6]))
                    .flex_1()
                    .min_h_0()
                    .child(
                        h_flex()
                            .h(px(32.0))
                            .px(px(space::SCALE[4]))
                            .items_center()
                            .child(
                                with_text_style(div().child("Playlists"), SECTION_LABEL)
                                    .text_color(tidal.text_30),
                            ),
                    )
                    .child(
                        v_flex()
                            .id("playlists")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scrollbar()
                            .px(px(space::SCALE[4]))
                            .pb(px(space::SCALE[4]))
                            .children(self.playlist_rows(cx, tidal)),
                    ),
            )
    }

    /// O rail recolhido (72px): botão expandir no topo e as linhas de
    /// navegação só com ícone (como o `rail` do TidalFast).
    fn render_rail(&mut self, tidal: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self.router.read(cx).current().clone();
        v_flex()
            .w(px(RAIL_WIDTH))
            .h_full()
            .flex_shrink_0()
            .bg(tidal.window_bg)
            .border_r_1()
            .border_color(tidal.divider_20)
            .child(
                h_flex()
                    .id("sidebar-rail-header")
                    .h(px(layout::HEADER_HEIGHT))
                    .w_full()
                    .items_center()
                    .justify_center()
                    .child(
                        Button::new("expand-sidebar")
                            .ghost()
                            .tooltip("Expand sidebar (Ctrl+B)")
                            .icon(icon("arrow-right-to-line", 16.0).text_color(tidal.text_30))
                            .h(px(32.0))
                            .w(px(32.0))
                            .p_0()
                            .rounded_full()
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_collapsed(cx))),
                    ),
            )
            .child(
                v_flex()
                    .items_center()
                    .child(rail_row(
                        "nav-music",
                        icon("music", 24.0),
                        "Music",
                        Route::Home,
                        current == Route::Home,
                        &self.router,
                        tidal,
                    ))
                    .child(rail_row(
                        "nav-search",
                        Icon::new(IconName::Search).with_size(px(24.0)),
                        "Search",
                        Route::Search {
                            query: String::new(),
                        },
                        matches!(current, Route::Search { .. }),
                        &self.router,
                        tidal,
                    ))
                    .child(rail_row(
                        "nav-collection",
                        icon("library", 24.0),
                        "Collection",
                        Route::Collection,
                        current == Route::Collection,
                        &self.router,
                        tidal,
                    ))
                    .child(rail_row(
                        "nav-liked-songs",
                        icon("heart", 24.0),
                        "Liked Songs",
                        Route::LikedSongs,
                        current == Route::LikedSongs,
                        &self.router,
                        tidal,
                    )),
            )
    }

    /// As linhas da seção "Playlists", por estado: prontas (as da conta),
    /// esqueleto (carregando) ou o aviso com retry (falhou).
    fn playlist_rows(&self, cx: &mut Context<Self>, tidal: &Palette) -> Vec<gpui_kit::AnyElement> {
        match self.playlists.read(cx).list().clone() {
            Loadable::Ready { data, .. } => {
                if data.is_empty() {
                    return vec![
                        with_text_style(div().child("No playlists yet"), PLAYLIST_LABEL)
                            .text_color(tidal.text_30)
                            .into_any_element(),
                    ];
                }
                data.iter()
                    .map(|playlist| {
                        playlist_row(playlist, &self.playlists, &self.router, tidal)
                            .into_any_element()
                    })
                    .collect()
            }
            Loadable::Loading => (0..SKELETON_ROWS)
                .map(|index| {
                    h_flex()
                        .id(format!("playlist-skeleton-{index}"))
                        .test_support()
                        .w_full()
                        .h(px(PLAYLIST_ROW_HEIGHT))
                        .items_center()
                        .gap(px(space::SCALE[3]))
                        .px(px(space::SCALE[2]))
                        .child(
                            div()
                                .w(px(24.0))
                                .h(px(24.0))
                                .rounded(px(4.0))
                                .bg(tidal.surface_10),
                        )
                        .child(
                            div()
                                .w(px(120.0))
                                .h(px(12.0))
                                .rounded_full()
                                .bg(tidal.surface_10),
                        )
                        .into_any_element()
                })
                .collect(),
            Loadable::Failed { notice, .. } => {
                let retry = cx.listener(|this, _, _, cx| {
                    this.playlists
                        .update(cx, |playlists, cx| playlists.retry(cx));
                });
                vec![
                    v_flex()
                        .id("playlists-failed")
                        .test_support()
                        .w_full()
                        .gap(px(space::SCALE[1]))
                        .px(px(space::SCALE[2]))
                        .py(px(space::SCALE[2]))
                        .cursor_pointer()
                        .rounded(px(radius::REGULAR))
                        .hover(|style| style.bg(tidal.surface_10))
                        .on_click(retry)
                        .child(
                            with_text_style(div().child(notice.clone()), PLAYLIST_LABEL)
                                .text_color(tidal.text_20),
                        )
                        .child(
                            with_text_style(div().child("Click to retry"), PLAYLIST_LABEL)
                                .text_color(tidal.text_30),
                        )
                        .into_any_element(),
                ]
            }
        }
    }
}

/// Linha de navegação do painel: ícone 24 + rótulo 14/22 w600, 40px de
/// altura, gap 8, padding 8, raio 12; selecionada em `FILL_30`, hover em
/// `SURFACE_10` (spec §3). O clique abre a rota no roteador.
fn nav_row(
    id: &'static str,
    icon: Icon,
    label: &'static str,
    route: Route,
    selected: bool,
    router: &Entity<Router>,
    tidal: &Palette,
) -> impl IntoElement {
    let router = router.clone();
    h_flex()
        .id(id)
        .test_support()
        .w_full()
        .h(px(NAV_ITEM_HEIGHT))
        .items_center()
        .gap(px(space::SCALE[2]))
        .px(px(space::SCALE[2]))
        .rounded(px(radius::REGULAR))
        .cursor_pointer()
        .bg(if selected {
            tidal.fill_30
        } else {
            tidal.window_bg
        })
        .text_color(if selected {
            tidal.text_10
        } else {
            tidal.text_20
        })
        .when(!selected, |this| {
            this.hover(|style| style.bg(tidal.surface_10).text_color(tidal.text_10))
        })
        .on_click(move |_, _, cx| router.update(cx, |router, cx| router.open(route.clone(), cx)))
        .child(icon)
        .child(with_text_style(div().child(label), NAV_LABEL))
}

/// Linha de navegação só com ícone, no rail (40x40, centralizada).
fn rail_row(
    id: &'static str,
    icon: Icon,
    _label: &'static str,
    route: Route,
    selected: bool,
    router: &Entity<Router>,
    tidal: &Palette,
) -> impl IntoElement {
    let router = router.clone();
    div()
        .id(id)
        .w(px(40.0))
        .h(px(40.0))
        .mt(px(space::SCALE[2]))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(radius::REGULAR))
        .cursor_pointer()
        .bg(if selected {
            tidal.fill_30
        } else {
            tidal.window_bg
        })
        .text_color(if selected {
            tidal.text_10
        } else {
            tidal.text_20
        })
        .when(!selected, |this| {
            this.hover(|style| style.bg(tidal.surface_10).text_color(tidal.text_10))
        })
        .on_click(move |_, _, cx| router.update(cx, |router, cx| router.open(route.clone(), cx)))
        .child(icon)
}

/// Linha de playlist do usuário: capa quadrada 24 (ou o placeholder), o
/// título, o clique abre a página da playlist no roteador e o clique
/// direito o menu dela. A capa pede
/// 160 — o menor tamanho quadrado de playlist válido no TIDAL (80 dá
/// 403; recon §6).
fn playlist_row(
    playlist: &model::Playlist,
    playlists: &Entity<Playlists>,
    router: &Entity<Router>,
    tidal: &Palette,
) -> impl IntoElement {
    let id = format!("playlist-row-{}", playlist.id.0);
    let route = Route::Playlist(playlist.id.clone());
    let router = router.clone();
    let title = playlist.title.clone();
    let cover = playlist.square_image.clone().or(playlist.image.clone());
    let title_id = format!("{id}-title");
    // A visibilidade se pede já no ponteiro, para o menu abrir completo.
    let hovered = playlists.clone();
    let hovered_id = playlist.id.clone();
    let row = h_flex()
        .id(id)
        .on_hover(move |inside, _, cx| {
            if *inside {
                hovered.update(cx, |playlists, cx| {
                    playlists.ensure_visibility(&hovered_id, cx);
                    playlists.ensure_folders(cx);
                });
            }
        })
        .test_support()
        .w_full()
        .h(px(PLAYLIST_ROW_HEIGHT))
        .items_center()
        .gap(px(space::SCALE[3]))
        .px(px(space::SCALE[2]))
        .rounded(px(radius::REGULAR))
        .cursor_pointer()
        .text_color(tidal.text_20)
        .hover(|style| style.bg(tidal.surface_10).text_color(tidal.text_10))
        .on_click(move |_, _, cx| router.update(cx, |router, cx| router.open(route.clone(), cx)))
        .child(match cover {
            Some(image) => img(image.url(160, 160))
                .w(px(24.0))
                .h(px(24.0))
                .flex_shrink_0()
                .rounded(px(4.0))
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            None => div()
                .w(px(24.0))
                .h(px(24.0))
                .flex_shrink_0()
                .rounded(px(4.0))
                .bg(tidal.image_placeholder)
                .into_any_element(),
        })
        .child(
            with_text_style(
                div()
                    .id(title_id)
                    .aria_label(title.clone())
                    .test_support()
                    .child(title),
                PLAYLIST_LABEL,
            )
            .overflow_hidden()
            .text_ellipsis(),
        );
    playlist_menu::on_right_click(row, playlist.id.clone())
}
