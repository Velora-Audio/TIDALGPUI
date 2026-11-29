//! A sidebar (inventário egui §10–§12): as linhas de navegação (Music,
//! Search, Collection, Liked Songs) abrem rotas no [`Router`]; embaixo,
//! "All playlists" com as playlists e pastas DO USUÁRIO (de
//! [`crate::playlists`], cache-first) na ordem escolhida, com as fixadas no
//! topo ([`crate::library`]), o play sobre a capa e o menu de cada linha. O
//! botão recolher (Ctrl+B, persistido em [`Settings::sidebar_collapsed`])
//! vira a barra em um rail de 72px com as capas.
//!
//! Passar o ponteiro em "Collection" abre o submenu das páginas da Coleção.

use std::rc::Rc;

use desktop_platform::paths::AppDirs;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, AppContext, ClickEvent, Context, Entity, InteractiveElement, IntoElement,
    ObjectFit, ParentElement, Render, StatefulInteractiveElement, Styled, StyledImage,
    Subscription, Window, anchored, deferred, div, img, px,
};
use tidalgpui_model as model;
use tidalgpui_model::PlaylistId;

use crate::feed;
use crate::library::{
    Entry, LIKED_KEY, LibraryPrefs, SidebarSort, sidebar_entries, unpinned_order,
};
use crate::messages;
use crate::pages::store::Loadable;
use crate::player::{PlayContext, Player};
use crate::playlists::Playlists;
use crate::router::{Route, Router};
use crate::settings::Settings;
use crate::theme::ActiveTidalTheme;
use crate::theme::media;
use crate::theme::palette::Palette;
use crate::theme::tokens::{layout, radius, space, typography};

use super::dialogs::{self, Request};
use super::pages::cards::ContextPlay;
use super::pages::collection::{self, CollectionSection};
use super::pages::explore;
use super::pages::track_table::TrackDrag;
use super::window::MAC_SIDEBAR_INSET;
use super::{icon, is_narrow, playlist_menu, with_text_style};

#[cfg(test)]
mod tests;

/// Rótulo de navegação, do submenu e do título de linha: 14 w600.
const STRONG: typography::TextStyle = text_style(14.0, 22.0, 600);
/// O título da seção e o nome de pasta: 14 w500.
const MEDIUM: typography::TextStyle = text_style(14.0, 22.0, 500);
/// O subtítulo das linhas: 12 w400.
const SUBTITLE: typography::TextStyle = text_style(12.0, 18.0, 400);
/// Os avisos da lista: 14 w400.
const NOTICE: typography::TextStyle = text_style(14.0, 22.0, 400);

const fn text_style(size: f32, line_height: f32, weight: u16) -> typography::TextStyle {
    typography::TextStyle {
        size,
        line_height,
        weight,
        uppercase: false,
        letter_spacing: 0.0,
    }
}

const HEAD_HEIGHT: f32 = 58.0;
const NAV_ITEM_HEIGHT: f32 = 40.0;
const LIST_HEADER_HEIGHT: f32 = 54.0;
/// A linha da lista, a capa dela e o recuo por nível de pasta.
const ROW_HEIGHT: f32 = 52.0;
const ROW_ART: f32 = 36.0;
const ROW_PADDING: f32 = 8.0;
const INDENT: f32 = 14.0;
/// A margem das linhas dentro do painel.
const ROW_INSET: f32 = 10.0;
/// Largura do rail (sidebar recolhida).
const RAIL_WIDTH: f32 = 72.0;
/// A caixa de uma playlist no rail.
const RAIL_TILE: f32 = 52.0;
const FLYOUT_ROW: (f32, f32) = (190.0, 40.0);
/// Quantas linhas esqueleto enquanto as playlists carregam.
const SKELETON_ROWS: usize = 8;

/// O que a barra toca, no que importa às linhas.
#[derive(Clone, Default, PartialEq)]
struct Playing {
    context: String,
    name: Option<String>,
    playing: bool,
}

impl Playing {
    fn of(player: &Player) -> Self {
        Self {
            context: player.context_uri().to_string(),
            name: player.playing_from_name().map(str::to_string),
            playing: player.is_playing(),
        }
    }
}

/// O arraste de uma linha da lista ("Liked Songs" ou uma playlist).
#[derive(Clone)]
struct SidebarDrag {
    key: String,
    title: String,
}

impl Render for SidebarDrag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        with_text_style(div().child(self.title.clone()), STRONG)
            .max_w(px(220.0))
            .px(px(space::SCALE[3]))
            .py(px(space::SCALE[2]))
            .rounded(px(radius::REGULAR))
            .bg(tidal.floating_surface)
            .text_color(tidal.text_10)
            .truncate()
    }
}

/// A sidebar da janela.
pub struct Sidebar {
    playlists: Entity<Playlists>,
    router: Entity<Router>,
    settings: Entity<Settings>,
    player: Entity<Player>,
    /// Os diretórios do app (a gravação das configurações usa); `None`
    /// quando o sistema não deu diretórios.
    dirs: Option<AppDirs>,
    playing: Playing,
    /// A conta a que o contexto visto pertence.
    account: Option<String>,
    /// O ponteiro está na linha "Collection" ou no submenu dela.
    over_collection: bool,
    over_flyout: bool,
    _subscriptions: [Subscription; 4],
    /// O badge do Feed (`None` fora da shell).
    _feed: Option<Subscription>,
}

impl Sidebar {
    pub fn new(
        playlists: Entity<Playlists>,
        router: Entity<Router>,
        settings: Entity<Settings>,
        player: Entity<Player>,
        dirs: Option<AppDirs>,
        cx: &mut Context<Self>,
    ) -> Self {
        let _subscriptions = [
            cx.observe(&playlists, |this, _, cx| this.playlists_changed(cx)),
            cx.observe(&router, |_, _, cx| cx.notify()),
            cx.observe(&settings, |_, _, cx| cx.notify()),
            cx.observe(&player, |this, _, cx| this.player_changed(cx)),
        ];
        let _feed = feed::shared(cx).map(|feed| cx.observe(&feed, |_, _, cx| cx.notify()));
        let playing = Playing::of(player.read(cx));
        let account = playlists.read(cx).account().map(str::to_string);
        Self {
            playlists,
            router,
            settings,
            player,
            dirs,
            playing,
            account,
            over_collection: false,
            over_flyout: false,
            _subscriptions,
            _feed,
        }
    }

    /// As playlists do usuário, por estado (cache pintado, carregando,
    /// falha com retry) — os testes conferem o cache-first por aqui.
    #[cfg(test)]
    pub fn playlists<'a>(&self, cx: &'a App) -> &'a Loadable<Vec<model::Playlist>> {
        self.playlists.read(cx).list()
    }

    fn playlists_changed(&mut self, cx: &mut Context<Self>) {
        self.account = self.playlists.read(cx).account().map(str::to_string);
        cx.notify();
    }

    /// O player mudou: um contexto novo de playlist entra nas tocadas há
    /// pouco da conta. O relógio da posição não redesenha a sidebar.
    fn player_changed(&mut self, cx: &mut Context<Self>) {
        let now = Playing::of(self.player.read(cx));
        if now == self.playing {
            return;
        }
        if now.context != self.playing.context
            && let Some(id) = now.context.strip_prefix("tidal:playlist:")
        {
            let id = id.to_string();
            self.edit_prefs(cx, |prefs| prefs.note_played(&id));
        }
        self.playing = now;
        cx.notify();
    }

    fn prefs(&self, cx: &gpui_kit::App) -> LibraryPrefs {
        self.settings.read(cx).library_of(self.account.as_deref())
    }

    /// Muda a arrumação da conta corrente e grava.
    fn edit_prefs(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut LibraryPrefs)) {
        if let Some(account) = &self.account {
            edit_prefs(&self.settings, account, self.dirs.as_ref(), cx, edit);
        }
    }

    /// Uma linha solta sobre a linha `target`: vai para a pasta dela (ou
    /// para a raiz) e, fora das pastas, toma o lugar dela na lista.
    fn drop_on_row(&mut self, dragged: &str, target: &str, cx: &mut Context<Self>) {
        if dragged == target {
            return;
        }
        let prefs = self.prefs(cx);
        if !prefs.is_pinned(target) && dragged != LIKED_KEY {
            let folder = self.folder_of(target, cx);
            self.move_to_folder(dragged, folder.clone(), cx);
            // Dentro de uma pasta vale a ordem do TIDAL.
            if folder.is_some() {
                return;
            }
        }
        let shown = {
            let playlists = self.playlists.read(cx);
            unpinned_order(playlists.all(), playlists.history(), &prefs)
        };
        self.edit_prefs(cx, |prefs| prefs.arrange(shown, dragged, target));
    }

    fn folder_of(&self, key: &str, cx: &App) -> Option<String> {
        self.playlists
            .read(cx)
            .shown_folders()
            .iter()
            .find(|folder| folder.playlists.iter().any(|id| id.0 == key))
            .map(|folder| folder.id.clone())
    }

    fn move_to_folder(&mut self, key: &str, folder: Option<String>, cx: &mut Context<Self>) {
        if key == LIKED_KEY || self.folder_of(key, cx) == folder {
            return;
        }
        let id = PlaylistId(key.to_string());
        self.playlists
            .update(cx, |playlists, cx| playlists.move_to_folder(id, folder, cx));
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

fn edit_prefs(
    settings: &Entity<Settings>,
    account: &str,
    dirs: Option<&AppDirs>,
    cx: &mut gpui_kit::App,
    edit: impl FnOnce(&mut LibraryPrefs),
) {
    settings.update(cx, |settings, cx| {
        if let Err(error) = settings.edit_library(account, dirs, edit) {
            log::warn!("não foi possível gravar a arrumação da biblioteca: {error}");
        }
        cx.notify();
    });
}

impl Render for Sidebar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        // Na janela estreita o rail vale sempre; a preferência fica como está.
        let narrow = is_narrow(window);
        if narrow || self.settings.read(cx).sidebar_collapsed {
            self.render_rail(narrow, &tidal, cx).into_any_element()
        } else {
            self.render_panel(&tidal, cx).into_any_element()
        }
    }
}

impl Sidebar {
    /// O painel expandido (240px): marca + botão recolher, navegação viva
    /// e a lista rolável.
    fn render_panel(&mut self, tidal: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self.router.read(cx).current().clone();
        let liked = self.liked_menu(cx);
        let unseen = unseen(cx);
        v_flex()
            .id("sidebar-panel")
            .test_support()
            .w(px(layout::SIDEBAR_WIDTH))
            .h_full()
            .flex_shrink_0()
            .bg(tidal.window_bg)
            .border_r_1()
            .border_color(tidal.divider_20)
            // Topo: marca à esquerda e, à direita, o botão recolher. No
            // macOS os semáforos ficam sobre a sidebar e a marca começa em
            // x=80. A linha inteira arrasta a janela.
            .child(
                h_flex()
                    .id("sidebar-header")
                    .h(px(HEAD_HEIGHT))
                    .flex_shrink_0()
                    .items_center()
                    .justify_between()
                    .pt(px(2.0))
                    .pl(px(24.0))
                    .pr(px(20.0))
                    .when(cfg!(target_os = "macos"), |row| {
                        row.pl(px(MAC_SIDEBAR_INSET))
                    })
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
                            .tooltip(messages::HIDE_SIDEBAR.text())
                            .icon(icon("arrow-left-to-line", 16.0).text_color(tidal.text_30))
                            .h(px(28.0))
                            .w(px(28.0))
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
                        icon("music", 18.0),
                        messages::NAV_MUSIC.text(),
                        Route::Home,
                        current == Route::Home,
                        &self.router,
                        tidal,
                    ))
                    .child(nav_row(
                        "nav-explore",
                        icon("globe", 18.0),
                        messages::NAV_EXPLORE.text(),
                        Route::Explore,
                        explore::is_explore(&current),
                        &self.router,
                        tidal,
                    ))
                    .child(
                        nav_row(
                            "nav-feed",
                            icon("bell", 18.0),
                            messages::NAV_FEED.text(),
                            Route::Feed,
                            current == Route::Feed,
                            &self.router,
                            tidal,
                        )
                        .when(unseen > 0, |row| {
                            row.child(div().flex_1()).child(counter(unseen, tidal))
                        }),
                    )
                    .child(nav_row(
                        "nav-upload",
                        icon("arrow-up", 18.0),
                        messages::NAV_UPLOAD.text(),
                        Route::Uploads,
                        current == Route::Uploads,
                        &self.router,
                        tidal,
                    ))
                    .child(nav_row(
                        "nav-search",
                        Icon::new(IconName::Search).with_size(px(18.0)),
                        messages::SEARCH.text(),
                        Route::Search {
                            query: String::new(),
                        },
                        matches!(current, Route::Search { .. }),
                        &self.router,
                        tidal,
                    ))
                    .child(self.with_flyout(
                        nav_row(
                            "nav-collection",
                            icon("library", 18.0),
                            messages::NAV_COLLECTION.text(),
                            Route::Collection,
                            current == Route::Collection,
                            &self.router,
                            tidal,
                        ),
                        layout::SIDEBAR_WIDTH - 2.0 * space::SCALE[4] - 12.0,
                        tidal,
                        cx,
                    ))
                    .child(
                        nav_row(
                            "nav-liked-songs",
                            icon("heart", 18.0),
                            messages::LIKED_SONGS.text(),
                            Route::LikedSongs,
                            current == Route::LikedSongs,
                            &self.router,
                            tidal,
                        )
                        .context_menu(move |menu, _, cx| liked(menu, cx)),
                    ),
            )
            .child(self.list_header(tidal, cx))
            // A lista rola no espaço que sobra.
            .child(
                v_flex().flex_1().min_h_0().child(
                    v_flex()
                        .id("playlists")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scrollbar()
                        .px(px(ROW_INSET))
                        .pb(px(space::SCALE[2]))
                        .children(self.list_rows(tidal, cx)),
                ),
            )
    }

    /// "All playlists" com os botões de criar e de ordem.
    fn list_header(&self, tidal: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let prefs = self.prefs(cx);
        let sort = prefs.sort();
        // A ordem própria só se oferece depois de arrumada.
        let arranged = !prefs.playlist_order.is_empty();
        let sidebar = cx.entity();
        div()
            .id("sidebar-list-header")
            .test_support()
            .relative()
            .w_full()
            .h(px(LIST_HEADER_HEIGHT))
            .flex_shrink_0()
            .child(
                with_text_style(
                    div()
                        .id("sidebar-list-title")
                        .aria_label(messages::ALL_PLAYLISTS.text())
                        .test_support()
                        .child(messages::ALL_PLAYLISTS.text()),
                    MEDIUM,
                )
                .absolute()
                .left(px(18.0))
                .top(px(24.0))
                .text_color(tidal.text_30),
            )
            .child(
                div()
                    .absolute()
                    .left(px(180.0))
                    .top(px(23.0))
                    .child(create_button(tidal)),
            )
            .child(
                div().absolute().left(px(208.0)).top(px(23.0)).child(
                    header_button("sidebar-sort", icon("arrow-up-down", 16.0), tidal)
                        .tooltip(messages::SORT_PLAYLISTS.text())
                        .dropdown_menu(move |menu, _, _| {
                            let choices = SidebarSort::CHOICES
                                .into_iter()
                                .filter(|choice| arranged || *choice != SidebarSort::Custom);
                            choices.fold(menu, |menu, choice| {
                                let sidebar = sidebar.clone();
                                menu.item(
                                    PopupMenuItem::new(choice.label())
                                        .checked(choice == sort)
                                        .on_click(move |_, _, cx| {
                                            sidebar.update(cx, |sidebar, cx| {
                                                sidebar.edit_prefs(cx, |prefs| {
                                                    prefs.sidebar_sort = Some(choice)
                                                });
                                            });
                                        }),
                                )
                            })
                        }),
                ),
            )
    }

    /// As linhas da lista, por estado: as da conta, o vazio, o esqueleto
    /// (carregando) ou o aviso com retry (falhou).
    fn list_rows(&self, tidal: &Palette, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let prefs = self.prefs(cx);
        let (list, folders, history) = {
            let playlists = self.playlists.read(cx);
            (
                playlists.list().clone(),
                playlists.shown_folders().to_vec(),
                playlists.history().to_vec(),
            )
        };
        match list {
            Loadable::Ready { data, .. } => {
                let rows: Vec<AnyElement> = sidebar_entries(&data, &folders, &history, &prefs)
                    .into_iter()
                    .map(|entry| match entry {
                        Entry::Liked { pinned } => self.liked_row(pinned, tidal, cx),
                        Entry::Playlist {
                            playlist,
                            depth,
                            pinned,
                        } => self.playlist_row(playlist, depth, pinned, tidal, cx),
                        Entry::Folder {
                            folder,
                            depth,
                            collapsed,
                        } => self.folder_row(folder, depth, collapsed, tidal, cx),
                    })
                    .collect();
                if rows.is_empty() {
                    return vec![
                        with_text_style(div().child(messages::SIDEBAR_EMPTY.text()), NOTICE)
                            .p(px(12.0))
                            .text_color(tidal.text_30)
                            .into_any_element(),
                    ];
                }
                rows
            }
            Loadable::Loading => (0..SKELETON_ROWS)
                .map(|index| {
                    h_flex()
                        .id(format!("playlist-skeleton-{index}"))
                        .test_support()
                        .w_full()
                        .h(px(ROW_HEIGHT))
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(space::SCALE[3]))
                        .px(px(ROW_PADDING))
                        .child(
                            div()
                                .size(px(ROW_ART))
                                .rounded(px(2.0))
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
                            with_text_style(div().child(notice), NOTICE).text_color(tidal.text_20),
                        )
                        .child(
                            with_text_style(div().child(messages::CLICK_TO_RETRY.text()), NOTICE)
                                .text_color(tidal.text_30),
                        )
                        .into_any_element(),
                ]
            }
        }
    }

    /// Linha de playlist: capa com o play no hover, título e tamanho; o
    /// clique abre a página, o duplo clique toca e o direito abre o menu.
    fn playlist_row(
        &self,
        playlist: &model::Playlist,
        depth: u8,
        pinned: bool,
        tidal: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = format!("playlist-row-{}", playlist.id.0);
        let route = Route::Playlist(playlist.id.clone());
        let selected = *self.router.read(cx).current() == route;
        let play = ContextPlay::new(
            &self.player,
            PlayContext::Playlist(playlist.id.clone()),
            playlist.title.clone(),
            cx,
        );
        let menu = self.playlist_menu(&playlist.id, cx);
        // A visibilidade se pede já no ponteiro, para o menu abrir completo.
        let hovered = self.playlists.clone();
        let hovered_id = playlist.id.clone();
        let router = self.router.clone();
        let double = play.clone();
        let drag = SidebarDrag {
            key: playlist.id.0.clone(),
            title: playlist.title.clone(),
        };
        let reordered = playlist.id.0.clone();
        let added = playlist.id.clone();
        let target = tidal.fill_30;
        library_row(
            Row {
                id: &id,
                depth,
                selected,
                playing: play.playing,
                pinned,
                title: playlist.title.clone(),
                subtitle: items_count(playlist.number_of_tracks as usize),
                art: cover_with_play(&id, playlist_cover(playlist, tidal), play),
                title_style: STRONG,
            },
            tidal,
        )
        .on_hover(move |inside, _, cx| {
            if *inside {
                hovered.update(cx, |playlists, cx| {
                    playlists.ensure_visibility(&hovered_id, cx);
                    playlists.ensure_folders(cx);
                });
            }
        })
        .on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone()))
        .drag_over::<SidebarDrag>(move |style, _, _, _| style.bg(target))
        .drag_over::<TrackDrag>(move |style, _, _, _| style.bg(target))
        .on_drop(cx.listener(move |this, drag: &SidebarDrag, _, cx| {
            this.drop_on_row(&drag.key, &reordered, cx);
        }))
        .on_drop(cx.listener(move |this, drag: &TrackDrag, _, cx| {
            let tracks = drag.tracks(cx);
            if !tracks.is_empty() {
                this.playlists
                    .update(cx, |playlists, cx| playlists.add(added.clone(), tracks, cx));
            }
        }))
        .on_click(move |event: &ClickEvent, _, cx| {
            if event.click_count() > 1 {
                if !double.current {
                    double.start(cx);
                }
                return;
            }
            router.update(cx, |router, cx| router.open(route.clone(), cx));
        })
        .context_menu(move |popup, window, cx| menu(popup, window, cx))
        .into_any_element()
    }

    /// A linha "Liked Songs" fixada na lista.
    fn liked_row(&self, pinned: bool, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let id = format!("playlist-row-{LIKED_KEY}");
        let play = ContextPlay::liked(&self.player, cx);
        let menu = self.liked_menu(cx);
        let router = self.router.clone();
        let art = div()
            .size(px(ROW_ART))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(2.0))
            .bg(tidal.fill_30)
            .child(icon("heart-filled", 16.0).text_color(tidal.text_10))
            .into_any_element();
        let drag = SidebarDrag {
            key: LIKED_KEY.into(),
            title: messages::LIKED_SONGS.text().into(),
        };
        let target = tidal.fill_30;
        library_row(
            Row {
                id: &id,
                depth: 0,
                selected: *self.router.read(cx).current() == Route::LikedSongs,
                playing: play.playing,
                pinned,
                title: messages::LIKED_SONGS.text().into(),
                subtitle: messages::PLAYLIST.text().into(),
                art: cover_with_play(&id, art, play),
                title_style: STRONG,
            },
            tidal,
        )
        .on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone()))
        .drag_over::<SidebarDrag>(move |style, _, _, _| style.bg(target))
        .on_drop(cx.listener(|this, drag: &SidebarDrag, _, cx| {
            this.drop_on_row(&drag.key, LIKED_KEY, cx);
        }))
        .on_click(move |_, _, cx| {
            router.update(cx, |router, cx| router.open(Route::LikedSongs, cx))
        })
        .context_menu(move |popup, _, cx| menu(popup, cx))
        .into_any_element()
    }

    /// Linha de pasta: o clique abre e recolhe; o direito renomeia e apaga.
    fn folder_row(
        &self,
        folder: &model::PlaylistFolder,
        depth: u8,
        collapsed: bool,
        tidal: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = format!("folder-row-{}", folder.id);
        let glyph = if collapsed {
            icon("sidebar-folder", 32.0)
        } else {
            Icon::new(IconName::ChevronDown).with_size(px(16.0))
        };
        let art = div()
            .size(px(ROW_ART))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(2.0))
            .bg(tidal.folder_plate)
            .child(glyph.text_color(tidal.folder_ink))
            .into_any_element();
        let toggled = folder.id.clone();
        let row = library_row(
            Row {
                id: &id,
                depth,
                selected: false,
                playing: false,
                pinned: false,
                title: folder.name.clone(),
                subtitle: items_count(folder.playlists.len()),
                art,
                title_style: MEDIUM,
            },
            tidal,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            this.edit_prefs(cx, |prefs| prefs.toggle_folder(&toggled));
        }));
        // A pasta que o TIDAL ainda não confirmou não tem o que renomear.
        let confirmed = self
            .playlists
            .read(cx)
            .folders()
            .any(|known| known.id == folder.id);
        if !confirmed {
            return row.into_any_element();
        }
        let into = folder.id.clone();
        let target = tidal.fill_30;
        let row = row
            .drag_over::<SidebarDrag>(move |style, _, _, _| style.bg(target))
            .on_drop(cx.listener(move |this, drag: &SidebarDrag, _, cx| {
                this.move_to_folder(&drag.key, Some(into.clone()), cx);
            }));
        let playlists = self.playlists.clone();
        let folder = folder.id.clone();
        row.context_menu(move |menu, _, _| {
            let renamed = folder.clone();
            let deleted = folder.clone();
            let playlists = playlists.clone();
            menu.min_w(px(240.0))
                .item(
                    PopupMenuItem::new(messages::RENAME.text())
                        .icon(lucide("pencil"))
                        .on_click(move |_, window, cx| {
                            let id = renamed.clone();
                            dialogs::show(Request::RenameFolder { id }, window, cx);
                        }),
                )
                .item(
                    PopupMenuItem::new(messages::DELETE_FOLDER.text())
                        .icon(lucide("trash"))
                        .on_click(move |_, _, cx| {
                            playlists.update(cx, |playlists, cx| {
                                playlists.delete_folder(deleted.clone(), cx)
                            });
                        }),
                )
        })
        .into_any_element()
    }

    /// O menu da playlist: o dela, mais fixar.
    fn playlist_menu(
        &self,
        id: &PlaylistId,
        cx: &mut Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut gpui_kit::Context<PopupMenu>) -> PopupMenu + use<>
    {
        let sidebar = cx.entity();
        let id = id.clone();
        move |menu, window, cx| {
            let sidebar = sidebar.clone();
            let key = id.0.clone();
            let extra = Rc::new(move |menu: PopupMenu, cx: &mut gpui_kit::App| {
                let prefs = sidebar.read(cx).prefs(cx);
                menu.item(pin_item(&sidebar, &key, prefs.is_pinned(&key)))
            });
            playlist_menu::fill_with(menu, &id, extra, window, cx)
        }
    }

    /// O menu de "Liked Songs": *Play now* e fixar.
    fn liked_menu(
        &self,
        cx: &mut Context<Self>,
    ) -> impl Fn(PopupMenu, &mut gpui_kit::App) -> PopupMenu + use<> {
        let sidebar = cx.entity();
        move |menu, cx| {
            let this = sidebar.read(cx);
            let play = ContextPlay::liked(&this.player, cx);
            let pinned = this.prefs(cx).is_pinned(LIKED_KEY);
            menu.min_w(px(240.0))
                .item(
                    PopupMenuItem::new(messages::PLAY_NOW.text())
                        .icon(icon("play-filled", 16.0))
                        .on_click(move |_, _, cx| play.start(cx)),
                )
                .item(pin_item(&sidebar, LIKED_KEY, pinned))
        }
    }

    /// A linha "Collection" com o submenu das páginas dela, aberto enquanto
    /// o ponteiro está num dos dois; `left` é onde ele começa.
    fn with_flyout(
        &self,
        row: impl IntoElement,
        left: f32,
        tidal: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = self.over_collection || self.over_flyout;
        div()
            .id("collection-menu-anchor")
            .relative()
            .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                this.over_collection = *inside;
                cx.notify();
            }))
            .child(row)
            .when(open, |el| {
                el.child(
                    div().absolute().top_0().left(px(left)).child(
                        deferred(anchored().snap_to_window().child(self.flyout(tidal, cx)))
                            .with_priority(1),
                    ),
                )
            })
            .into_any_element()
    }

    fn flyout(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let rows = [
            CollectionSection::Mixes,
            CollectionSection::Playlists,
            CollectionSection::Albums,
            CollectionSection::Tracks,
            CollectionSection::Videos,
            CollectionSection::Artists,
        ]
        .map(|section| {
            let glyph = match section {
                CollectionSection::Mixes => icon("radio", 16.0),
                CollectionSection::Playlists => icon("list-music", 16.0),
                CollectionSection::Albums => icon("disc-3", 16.0),
                CollectionSection::Tracks => icon("music", 16.0),
                CollectionSection::Videos => icon("videos", 16.0),
                CollectionSection::Artists => Icon::new(IconName::User).with_size(px(16.0)),
            };
            flyout_row(section.slug(), glyph, section.label(), tidal).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.over_collection = false;
                    this.over_flyout = false;
                    collection::show_section(section, cx);
                    this.router
                        .update(cx, |router, cx| router.open(Route::Collection, cx));
                    cx.notify();
                },
            ))
        });
        // As páginas próprias da conta, depois das seções.
        let pages = [
            (
                "save-for-later",
                "bookmark",
                messages::SAVE_FOR_LATER.text(),
                Route::SaveForLater,
            ),
            ("history", "clock", messages::HISTORY.text(), Route::History),
            (
                "downloads",
                "arrow-down-to-line",
                messages::DOWNLOADS.text(),
                Route::Downloads,
            ),
        ]
        .map(|(slug, glyph, label, route)| {
            flyout_row(slug, icon(glyph, 16.0), label, tidal).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.over_collection = false;
                    this.over_flyout = false;
                    this.router
                        .update(cx, |router, cx| router.open(route.clone(), cx));
                    cx.notify();
                },
            ))
        });
        v_flex()
            .id("collection-flyout")
            .test_support()
            .occlude()
            .p(px(4.0))
            .rounded(px(12.0))
            .border_1()
            .border_color(tidal.divider_20)
            .bg(tidal.floating_surface)
            .shadow_lg()
            .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                this.over_flyout = *inside;
                cx.notify();
            }))
            .children(rows)
            .children(pages)
            .into_any_element()
    }

    /// O rail recolhido (72px): expandir, a navegação só com ícones, o criar
    /// e as capas das playlists.
    fn render_rail(
        &mut self,
        narrow: bool,
        tidal: &Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let current = self.router.read(cx).current().clone();
        let liked = self.liked_menu(cx);
        v_flex()
            .id("sidebar-rail")
            .test_support()
            .w(px(RAIL_WIDTH))
            .h_full()
            .flex_shrink_0()
            .items_center()
            .bg(tidal.window_bg)
            .border_r_1()
            .border_color(tidal.divider_20)
            .child(
                h_flex()
                    .id("sidebar-rail-header")
                    .test_support()
                    .h(px(HEAD_HEIGHT))
                    .flex_shrink_0()
                    .w_full()
                    .items_center()
                    .justify_center()
                    .gap(px(2.0))
                    // Marca genérica (glifo de música, sem logo da TIDAL).
                    .child(
                        div()
                            .id("sidebar-rail-mark")
                            .test_support()
                            .child(icon("music", 18.0).text_color(tidal.text_10)),
                    )
                    .child(
                        Button::new("expand-sidebar")
                            .ghost()
                            .tooltip(if narrow {
                                messages::SIDEBAR_NEEDS_ROOM.text()
                            } else {
                                messages::SHOW_SIDEBAR.text()
                            })
                            .disabled(narrow)
                            .icon(icon("arrow-right-to-line", 20.0).text_color(tidal.text_30))
                            .h(px(40.0))
                            .w(px(40.0))
                            .p_0()
                            .rounded(px(12.0))
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_collapsed(cx))),
                    ),
            )
            .child(rail_row(
                "nav-music",
                icon("music", 18.0),
                messages::NAV_MUSIC.text(),
                Route::Home,
                current == Route::Home,
                &self.router,
                tidal,
            ))
            .child(rail_row(
                "nav-explore",
                icon("globe", 18.0),
                messages::NAV_EXPLORE.text(),
                Route::Explore,
                explore::is_explore(&current),
                &self.router,
                tidal,
            ))
            .child(
                rail_row(
                    "nav-feed",
                    icon("bell", 18.0),
                    messages::NAV_FEED.text(),
                    Route::Feed,
                    current == Route::Feed,
                    &self.router,
                    tidal,
                )
                .relative()
                .when(unseen(cx) > 0, |row| {
                    row.child(
                        div()
                            .id("nav-feed-dot")
                            .absolute()
                            .top(px(9.0))
                            .right(px(9.0))
                            .size(px(6.0))
                            .rounded_full()
                            .bg(tidal.counter)
                            .test_support(),
                    )
                }),
            )
            .child(rail_row(
                "nav-upload",
                icon("arrow-up", 18.0),
                messages::NAV_UPLOAD.text(),
                Route::Uploads,
                current == Route::Uploads,
                &self.router,
                tidal,
            ))
            .child(rail_row(
                "nav-search",
                Icon::new(IconName::Search).with_size(px(18.0)),
                messages::SEARCH.text(),
                Route::Search {
                    query: String::new(),
                },
                matches!(current, Route::Search { .. }),
                &self.router,
                tidal,
            ))
            .child(self.with_flyout(
                rail_row(
                    "nav-collection",
                    icon("library", 18.0),
                    messages::NAV_COLLECTION.text(),
                    Route::Collection,
                    current == Route::Collection,
                    &self.router,
                    tidal,
                ),
                // Sobre a beirada da linha, como no painel.
                36.0,
                tidal,
                cx,
            ))
            .child(
                rail_row(
                    "nav-liked-songs",
                    icon("heart", 18.0),
                    messages::LIKED_SONGS.text(),
                    Route::LikedSongs,
                    current == Route::LikedSongs,
                    &self.router,
                    tidal,
                )
                .context_menu(move |menu, _, cx| liked(menu, cx)),
            )
            .child(
                h_flex()
                    .h(px(LIST_HEADER_HEIGHT))
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .pt(px(16.0))
                    .child(create_button(tidal)),
            )
            .child(
                v_flex().flex_1().min_h_0().w_full().child(
                    v_flex()
                        .id("rail-playlists")
                        .flex_1()
                        .min_h_0()
                        .items_center()
                        .overflow_y_scrollbar()
                        .children(self.rail_tiles(tidal, cx)),
                ),
            )
    }

    /// As capas do rail, na ordem da lista, sem as pastas.
    fn rail_tiles(&self, tidal: &Palette, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let prefs = self.prefs(cx);
        let (loading, playlists, history) = {
            let playlists = self.playlists.read(cx);
            (
                matches!(playlists.list(), Loadable::Loading),
                playlists.all().to_vec(),
                playlists.history().to_vec(),
            )
        };
        if loading {
            return (0..SKELETON_ROWS)
                .map(|_| {
                    div()
                        .size(px(ROW_ART))
                        .my(px((RAIL_TILE - ROW_ART) / 2.0))
                        .flex_shrink_0()
                        .rounded(px(2.0))
                        .bg(tidal.surface_10)
                        .into_any_element()
                })
                .collect();
        }
        sidebar_entries(&playlists, &[], &history, &prefs)
            .into_iter()
            .filter_map(|entry| match entry {
                Entry::Playlist { playlist, .. } => Some(self.rail_tile(playlist, tidal, cx)),
                _ => None,
            })
            .collect()
    }

    fn rail_tile(
        &self,
        playlist: &model::Playlist,
        tidal: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let route = Route::Playlist(playlist.id.clone());
        let selected = *self.router.read(cx).current() == route;
        let playing = ContextPlay::new(
            &self.player,
            PlayContext::Playlist(playlist.id.clone()),
            playlist.title.clone(),
            cx,
        )
        .playing;
        let menu = self.playlist_menu(&playlist.id, cx);
        let router = self.router.clone();
        let name = playlist.title.clone();
        div()
            .id(format!("rail-playlist-{}", playlist.id.0))
            .aria_label(name.clone())
            .test_support()
            .size(px(RAIL_TILE))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(12.0))
            .cursor_pointer()
            .when(selected, |el| el.bg(tidal.fill_30))
            .when(!selected, |el| el.hover(|style| style.bg(tidal.surface_10)))
            .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
            .on_click(move |_, _, cx| {
                router.update(cx, |router, cx| router.open(route.clone(), cx))
            })
            .child(
                div()
                    .relative()
                    .size(px(ROW_ART))
                    .child(playlist_cover(playlist, tidal))
                    .when(playing, |el| {
                        el.child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(2.0))
                                .bg(media::scrim(150.0 / 255.0))
                                .child(lucide("volume-2").text_color(media::accent())),
                        )
                    }),
            )
            .context_menu(move |popup, window, cx| menu(popup, window, cx))
            .into_any_element()
    }
}

/// Um ícone do conjunto do GPUI-KIT, 16px.
fn lucide(name: &str) -> Icon {
    Icon::empty()
        .path(format!("icons/{name}.svg"))
        .with_size(px(16.0))
}

fn pin_item(sidebar: &Entity<Sidebar>, key: &str, pinned: bool) -> PopupMenuItem {
    let sidebar = sidebar.clone();
    let key = key.to_string();
    PopupMenuItem::new(if pinned {
        messages::UNPIN.text()
    } else {
        messages::PIN_TO_TOP.text()
    })
    .icon(lucide(if pinned { "pin-off" } else { "pin" }))
    .on_click(move |_, _, cx| {
        sidebar.update(cx, |sidebar, cx| {
            sidebar.edit_prefs(cx, |prefs| prefs.toggle_pin(&key));
        });
    })
}

fn header_button(id: &'static str, glyph: Icon, tidal: &Palette) -> Button {
    Button::new(id)
        .ghost()
        .icon(glyph.text_color(tidal.text_30))
        .h(px(24.0))
        .w(px(24.0))
        .p_0()
        .rounded_full()
}

/// O "+" do TIDAL: uma playlist ou uma pasta.
fn create_button(tidal: &Palette) -> impl IntoElement {
    header_button("sidebar-create", icon("circle-plus-filled", 16.0), tidal)
        .tooltip(messages::CREATE_A_PLAYLIST.text())
        .dropdown_menu(|menu, _, _| {
            menu.min_w(px(240.0))
                .item(
                    PopupMenuItem::new(messages::PLAYLIST.text())
                        .icon(icon("note-plus", 16.0))
                        .on_click(|_, window, cx| {
                            let request = Request::Create {
                                name: String::new(),
                                tracks: Vec::new(),
                            };
                            dialogs::show(request, window, cx);
                        }),
                )
                .item(
                    PopupMenuItem::new(messages::FOLDER.text())
                        .icon(icon("folder-plus", 16.0))
                        .on_click(|_, window, cx| {
                            dialogs::show(Request::NewFolder { playlist: None }, window, cx);
                        }),
                )
        })
}

/// A capa com o véu e o play que aparecem com o ponteiro na linha.
fn cover_with_play(row: &str, cover: AnyElement, play: ContextPlay) -> AnyElement {
    div()
        .id(format!("{row}-cover"))
        .test_support()
        .relative()
        .size(px(ROW_ART))
        .flex_shrink_0()
        .rounded(px(2.0))
        .child(cover)
        .child(play.overlay(format!("{row}-play"), row, ROW_ART))
        .into_any_element()
}

/// O que uma linha da lista mostra.
struct Row<'a> {
    id: &'a str,
    depth: u8,
    selected: bool,
    playing: bool,
    pinned: bool,
    title: String,
    subtitle: String,
    art: AnyElement,
    title_style: typography::TextStyle,
}

/// A linha de 52: capa, título e subtítulo; à direita, o alto-falante do
/// que toca ou o pin.
fn library_row(
    row: Row,
    tidal: &Palette,
) -> impl StatefulInteractiveElement + ParentElement + Styled + IntoElement + use<> {
    let id = row.id.to_string();
    let title_id = format!("{id}-title");
    let subtitle_id = format!("{id}-subtitle");
    let marked = row.playing || row.pinned;
    h_flex()
        .id(id.clone())
        .group(id.clone())
        .relative()
        .w_full()
        .h(px(ROW_HEIGHT))
        .flex_shrink_0()
        .items_center()
        .gap(px(space::SCALE[3]))
        .pl(px(ROW_PADDING + INDENT * f32::from(row.depth)))
        .pr(px(if marked { 28.0 } else { ROW_PADDING }))
        .rounded(px(12.0))
        .cursor_pointer()
        .when(row.selected, |el| el.bg(tidal.fill_30))
        .when(!row.selected, |el| {
            el.hover(|style| style.bg(tidal.surface_10))
        })
        .child(row.art)
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    with_text_style(
                        div()
                            .id(title_id)
                            .aria_label(row.title.clone())
                            .test_support()
                            .child(row.title),
                        row.title_style,
                    )
                    .truncate()
                    .text_color(if row.playing {
                        tidal.accent
                    } else {
                        tidal.text_10
                    }),
                )
                .child(
                    with_text_style(
                        div()
                            .id(subtitle_id)
                            .aria_label(row.subtitle.clone())
                            .test_support()
                            .child(row.subtitle),
                        SUBTITLE,
                    )
                    .truncate()
                    .text_color(tidal.text_30),
                ),
        )
        .when(row.playing, |el| {
            el.child(
                div()
                    .absolute()
                    .right(px(8.0))
                    .top(px((ROW_HEIGHT - 16.0) / 2.0))
                    .child(lucide("volume-2").text_color(tidal.accent)),
            )
        })
        .when(!row.playing && row.pinned, |el| {
            el.child(
                div()
                    .id(format!("{id}-pin"))
                    .test_support()
                    .absolute()
                    .right(px(9.5))
                    .top(px((ROW_HEIGHT - 13.0) / 2.0))
                    .child(lucide("pin").with_size(px(13.0)).text_color(tidal.text_20)),
            )
        })
        .test_support()
}

/// A capa quadrada 36 da playlist (ou o placeholder). A capa pede 160 — o
/// menor tamanho quadrado de playlist válido no TIDAL (80 dá 403; recon §6).
fn playlist_cover(playlist: &model::Playlist, tidal: &Palette) -> AnyElement {
    match playlist.square_image.as_ref().or(playlist.image.as_ref()) {
        Some(image) => img(image.url(160, 160))
            .size(px(ROW_ART))
            .flex_shrink_0()
            .rounded(px(2.0))
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        None => div()
            .size(px(ROW_ART))
            .flex_shrink_0()
            .rounded(px(2.0))
            .bg(tidal.image_placeholder)
            .into_any_element(),
    }
}

/// "1 item", "3 items".
fn items_count(count: usize) -> String {
    messages::ITEMS.fill(count as u64, &[])
}

/// Quantas atividades do Feed a conta ainda não viu.
fn unseen(cx: &gpui_kit::App) -> u32 {
    feed::shared(cx).map_or(0, |feed| feed.read(cx).unseen())
}

/// O contador vermelho à direita da linha do Feed.
fn counter(count: u32, tidal: &Palette) -> impl IntoElement {
    let text = count.to_string();
    div()
        .id("nav-feed-count")
        .aria_label(text.clone())
        .flex()
        .h(px(18.0))
        .min_w(px(18.0))
        .px(px(4.0))
        .mr(px(8.0))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(px(9.0))
        .bg(tidal.counter)
        .text_size(px(12.0))
        .line_height(px(18.0))
        .text_color(tidal.counter_ink)
        .child(text)
        .test_support()
}

/// Uma linha do submenu da Coleção.
fn flyout_row(
    slug: &str,
    glyph: Icon,
    label: &'static str,
    tidal: &Palette,
) -> impl StatefulInteractiveElement + ParentElement + Styled + IntoElement + use<> {
    h_flex()
        .id(format!("collection-flyout-{slug}"))
        .test_support()
        .w(px(FLYOUT_ROW.0))
        .h(px(FLYOUT_ROW.1))
        .items_center()
        .gap(px(12.0))
        .pl(px(12.0))
        .rounded(px(12.0))
        .cursor_pointer()
        .text_color(tidal.text_20)
        .hover({
            let (veil, text) = (tidal.hover_veil, tidal.text_10);
            move |style| style.bg(veil).text_color(text)
        })
        .child(glyph)
        .child(with_text_style(div().child(label), STRONG))
}

/// Linha de navegação do painel: o ícone de 18 e o rótulo 14 w600 numa
/// pílula de 40 com raio 12. O clique abre a rota no roteador.
fn nav_row(
    id: &'static str,
    icon: Icon,
    label: &'static str,
    route: Route,
    selected: bool,
    router: &Entity<Router>,
    tidal: &Palette,
) -> impl StatefulInteractiveElement + ParentElement + Styled + IntoElement + use<> {
    let router = router.clone();
    h_flex()
        .id(id)
        .test_support()
        .w_full()
        .h(px(NAV_ITEM_HEIGHT))
        .flex_shrink_0()
        .items_center()
        .gap(px(11.0))
        .pl(px(11.0))
        .rounded(px(12.0))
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
        .child(with_text_style(div().child(label), STRONG))
}

/// Linha de navegação só com ícone, no rail (40x40, centralizada).
fn rail_row(
    id: &'static str,
    icon: Icon,
    label: &'static str,
    route: Route,
    selected: bool,
    router: &Entity<Router>,
    tidal: &Palette,
) -> impl StatefulInteractiveElement + ParentElement + Styled + IntoElement + use<> {
    let router = router.clone();
    div()
        .id(id)
        .aria_label(label)
        .test_support()
        .size(px(40.0))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(12.0))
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
        // O rótulo do "Collection" é o próprio submenu.
        .when(id != "nav-collection", |el| {
            el.tooltip(move |window, cx| Tooltip::new(label).build(window, cx))
        })
        .on_click(move |_, _, cx| router.update(cx, |router, cx| router.open(route.clone(), cx)))
        .child(icon)
}
