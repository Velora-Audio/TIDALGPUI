//! Sidebar viva do app desktop do TIDAL (spec §3 + referência
//! `labs/TidalFast/src/ui/sidebar.rs`): as linhas de navegação (Music,
//! Search, Collection, Liked Songs) abrem rotas no [`Router`], a seção
//! "Playlists" mostra as playlists DO USUÁRIO (cache-first: o snapshot da
//! conta em disco pinta na hora e a resposta viva entra por cima, atrás de
//! geração — resposta atrasada nunca sobrescreve) e o botão recolher
//! (Ctrl+B, persistido em [`Settings::sidebar_collapsed`]) vira a barra em
//! um rail de ícones (72px, como o TidalFast).
//!
//! O overlay de "tocando" (alto-falante) na linha da playlist do contexto
//! ficou para depois: exigiria uma dependência nova do [`crate::player`]
//! nesta entidade.

use desktop_platform::paths::AppDirs;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Context, Entity, InteractiveElement, IntoElement, ObjectFit, ParentElement, Render,
    StatefulInteractiveElement, Styled, StyledImage, Subscription, Task, Window, div, img, px,
};
use tidalgpui_model as model;
use tidalgpui_tidal::error::ApiError;

use crate::account_cache::AccountCache;
use crate::favorites;
use crate::pages::store::Loadable;
use crate::router::{Route, Router};
use crate::session::{AuthState, Session};
use crate::settings::Settings;
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{layout, radius, space, typography};

use super::{icon, with_text_style};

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

/// Página do `users/{id}/playlists` (o teto do TIDAL é 50).
const PLAYLISTS_PAGE: u32 = 50;

/// Teto de playlists carregadas de uma vez (resposta cíclica não trava).
const PLAYLISTS_FETCH_CAP: usize = 500;

/// Aviso de uma tarefa do runtime que morreu (pânico): genérico, sem ecoar
/// a mensagem do pânico.
const CRASH_NOTICE: &str = "algo deu errado ao falar com o TIDAL; tente de novo";

/// Conta aos favoritos quais playlists são da conta.
fn note_own(playlists: &[model::Playlist], cx: &mut Context<Sidebar>) {
    if let Some(favorites) = favorites::shared(cx) {
        favorites.update(cx, |favorites, cx| {
            favorites.note_own_playlists(playlists, cx)
        });
    }
}

/// A sidebar da janela: marca, botão recolher, navegação viva e as
/// playlists do usuário (cache-first).
pub struct Sidebar {
    session: Entity<Session>,
    router: Entity<Router>,
    settings: Entity<Settings>,
    /// Os diretórios do app (o cache de conta mora no de cache); `None`
    /// quando o sistema não deu diretórios.
    dirs: Option<AppDirs>,
    /// As playlists do usuário: cache pintado na hora, resposta viva por
    /// cima (geração), esqueleto enquanto carrega, aviso com retry na
    /// falha.
    playlists: Loadable<Vec<model::Playlist>>,
    /// A geração do fluxo de playlists: resposta de geração velha é
    /// descartada.
    era: u64,
    /// O id da conta corrente (o dono do cache em disco).
    account_id: Option<String>,
    /// Observa a sessão (entra/sai da conta: cache entra, purge e limpa).
    _session: Subscription,
    /// Re-renderiza ao mudar de rota (a linha selecionada segue o
    /// roteador).
    _router: Subscription,
    /// Re-renderiza ao recolher/expandir (o settings persiste).
    _settings: Subscription,
    /// As pontes das respostas em voo.
    _tasks: Vec<Task<()>>,
}

impl Sidebar {
    pub fn new(
        session: Entity<Session>,
        router: Entity<Router>,
        settings: Entity<Settings>,
        dirs: Option<AppDirs>,
        cx: &mut Context<Self>,
    ) -> Self {
        let session_sub = cx.observe(&session, |this, _, cx| this.session_changed(cx));
        let router_sub = cx.observe(&router, |_, _, cx| cx.notify());
        let settings_sub = cx.observe(&settings, |_, _, cx| cx.notify());
        let mut this = Self {
            session,
            router,
            settings,
            dirs,
            playlists: Loadable::Loading,
            era: 0,
            account_id: None,
            _session: session_sub,
            _router: router_sub,
            _settings: settings_sub,
            _tasks: Vec::new(),
        };
        this.session_changed(cx);
        this
    }

    /// A sessão mudou: no `SignedIn` o cache da conta pinta as playlists na
    /// hora e a resposta viva é pedida atrás de uma geração nova; fora
    /// dele, a lista volta ao estado inicial (a próxima conta não vê nada
    /// desta — o purge do cache é do `AccountCache`).
    fn session_changed(&mut self, cx: &mut Context<Self>) {
        let account = match self.session.read(cx).state() {
            AuthState::SignedIn { user } => Some(user.id.to_string()),
            _ => None,
        };
        match account {
            // A mesma conta seguida: nada a fazer.
            Some(id) if self.account_id.as_deref() == Some(id.as_str()) => {}
            Some(id) => {
                self.era = self.era.wrapping_add(1);
                let era = self.era;
                self.account_id = Some(id.clone());
                self.playlists = Loadable::Loading;
                // Cache-first, com a leitura no FUNDO (nada de disco na
                // thread da UI): o snapshot da conta pinta quando chega e
                // a resposta viva, atrás da MESMA geração, entra por cima.
                self.load_cache(era, id.clone(), cx);
                self.fetch(era, cx);
            }
            None => {
                // Saiu (ou nunca entrou): generation nova mata as
                // respostas em voo e a lista volta ao esqueleto.
                self.era = self.era.wrapping_add(1);
                self.account_id = None;
                self.playlists = Loadable::Loading;
            }
        }
    }

    /// Lê o snapshot da biblioteca da conta no runtime — a leitura de
    /// disco fica FORA da thread da UI — e pinta ATRÁS DA GERAÇÃO: só se
    /// a lista ainda está a caminho; a resposta viva, quando chega, vem
    /// por cima (e grava o snapshot novo).
    fn load_cache(&mut self, era: u64, id: String, cx: &mut Context<Self>) {
        let Some(dirs) = self.dirs.clone() else {
            return;
        };
        let task = cx.spawn(async move |this, cx| {
            let read = crate::runtime::spawn(async move {
                let cache = AccountCache::new(&dirs, &id);
                tokio::task::spawn_blocking(move || cache.load_library()).await
            })
            .await;
            // Leitura morta é o mesmo que ausente: o esqueleto segue até
            // a resposta viva.
            let snapshot = match read {
                Ok(Ok(snapshot)) => snapshot,
                _ => None,
            };
            let _ = this.update(cx, |this, cx| this.apply_cache(era, snapshot, cx));
        });
        self._tasks.push(task);
    }

    /// O snapshot leu no fundo: pinta o cache SE a lista ainda está a
    /// caminho — a resposta viva (mesma geração) vence por cima.
    fn apply_cache(
        &mut self,
        era: u64,
        snapshot: Option<Vec<model::Playlist>>,
        cx: &mut Context<Self>,
    ) {
        if self.era != era || !matches!(self.playlists, Loadable::Loading) {
            return;
        }
        if let Some(library) = snapshot {
            note_own(&library, cx);
            self.playlists = Loadable::Ready {
                data: library,
                generation: era,
            };
            cx.notify();
        }
    }

    /// O "tentar de novo" da linha de falha: geração nova + pedido novo.
    fn retry(&mut self, cx: &mut Context<Self>) {
        self.era = self.era.wrapping_add(1);
        let era = self.era;
        self.playlists = Loadable::Loading;
        self.fetch(era, cx);
    }

    /// Pede as playlists do usuário no runtime (paginado até o fim, com
    /// teto) e aplica pela geração.
    fn fetch(&mut self, era: u64, cx: &mut Context<Self>) {
        let Some(api) = self.session.read(cx).api() else {
            // Sem sessão não há o que buscar; a tela re-age no SignedIn.
            return;
        };
        let load = crate::runtime::spawn(async move {
            let mut all: Vec<model::Playlist> = Vec::new();
            loop {
                let page = api.user_playlists(all.len() as u32, PLAYLISTS_PAGE).await?;
                let more = page.has_more();
                all.extend(page.items);
                if !more || all.len() >= PLAYLISTS_FETCH_CAP {
                    break;
                }
            }
            Ok::<_, tidalgpui_tidal::error::ApiError>(all)
        });
        let account_id = self.account_id.clone();
        let dirs = self.dirs.clone();
        let task = cx.spawn(async move |this, cx| {
            let result = load
                .await
                .map_err(|_| (CRASH_NOTICE.to_string(), false))
                .and_then(|page| {
                    page.map_err(|error| {
                        let offline = matches!(error, ApiError::Network(_));
                        (error.to_string(), offline)
                    })
                });
            // A entidade pode ter sumido; a resposta morre com ela.
            let _ = this.update(cx, |this, cx| {
                this.apply_playlists(era, result, account_id, dirs, cx)
            });
        });
        self._tasks.push(task);
    }

    /// A resposta chegou: SE a geração ainda é a corrente, a lista viva
    /// entra (e vira o novo snapshot da conta); geração velha é descartada
    /// — dado ou falha. Falha com a lista em `Loading` vira `Failed` com
    /// o aviso legível (a linha avisa e o clique tenta de novo); com o
    /// cache pintado, o cache fica (como a Home offline).
    fn apply_playlists(
        &mut self,
        era: u64,
        result: Result<Vec<model::Playlist>, (String, bool)>,
        account_id: Option<String>,
        dirs: Option<AppDirs>,
        cx: &mut Context<Self>,
    ) {
        if self.era != era {
            return;
        }
        match result {
            Ok(list) => {
                if let (Some(dirs), Some(id)) = (&dirs, &account_id) {
                    AccountCache::new(dirs, id).save_library(&list);
                }
                note_own(&list, cx);
                self.playlists = Loadable::Ready {
                    data: list,
                    generation: era,
                };
            }
            Err((notice, offline)) => {
                if matches!(self.playlists, Loadable::Loading) {
                    self.playlists = Loadable::Failed {
                        notice,
                        offline,
                        generation: era,
                    };
                }
            }
        }
        cx.notify();
    }

    /// As playlists do usuário, por estado (cache pintado, carregando,
    /// falha com retry) — os testes conferem o cache-first por aqui.
    #[cfg(test)]
    pub fn playlists(&self) -> &Loadable<Vec<model::Playlist>> {
        &self.playlists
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
        match &self.playlists {
            Loadable::Ready { data, .. } => {
                if data.is_empty() {
                    return vec![
                        with_text_style(div().child("No playlists yet"), PLAYLIST_LABEL)
                            .text_color(tidal.text_30)
                            .into_any_element(),
                    ];
                }
                data.iter()
                    .map(|playlist| playlist_row(playlist, &self.router, tidal).into_any_element())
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
                let retry = cx.listener(|this, _, _, cx| this.retry(cx));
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
/// título e o clique abre a página da playlist no roteador. A capa pede
/// 160 — o menor tamanho quadrado de playlist válido no TIDAL (80 dá
/// 403; recon §6).
fn playlist_row(
    playlist: &model::Playlist,
    router: &Entity<Router>,
    tidal: &Palette,
) -> impl IntoElement {
    let id = format!("playlist-row-{}", playlist.id.0);
    let route = Route::Playlist(playlist.id.clone());
    let router = router.clone();
    let title = playlist.title.clone();
    let cover = playlist.square_image.clone().or(playlist.image.clone());
    h_flex()
        .id(id)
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
            with_text_style(div().child(title), PLAYLIST_LABEL)
                .overflow_hidden()
                .text_ellipsis(),
        )
}
