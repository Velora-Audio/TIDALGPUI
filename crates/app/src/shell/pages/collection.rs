//! A Coleção (T12): a seção **Favorites** da conta com o trocador de
//! seções — Tracks (a tabela janelada das faixas favoritadas, a MESMA
//! página de [`Route::LikedSongs`] do armazenamento, com o coração
//! cheio: cada linha já é favorita), Albums, Artists e Playlists (grades
//! de cards). Os grids são da própria tela (uma busca por sessão,
//! atrás de geração, como as seções finais da Home); as faixas vêm do
//! armazenamento, que a tela garante carregado.
//!
//! **Favoritar/de-favoritar é F6**: aqui é só o estado — o coração da
//! linha renderiza, sem toggle.
//!
//! A rota [`Route::LikedSongs`] (a linha "Liked Songs" da sidebar) é a
//! [`LikedSongsView`]: a mesma tabela das curtidas com o título da
//! página. Estados como na Home: `Loading` → esqueleto; `Failed` →
//! aviso + "Try again" (falha de rede → estado vazio offline).

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, StatefulInteractiveElement, Styled, Subscription, Task, Window, div, px,
};
use tidalgpui_model as model;

use super::cards::{self, CardView};
use super::track_table::{TableConfig, TableLayout, TableSource, TrackTable};
use crate::pages::store::{Loadable, PageData, Pages};
use crate::player::Player;
use crate::router::{Route, Router};
use crate::session::Session;
use crate::shell::{icon, with_text_style};
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};

/// Teto da coluna da página (como a Home, recon §2).
const PAGE_CAP: f32 = 1500.0;
/// Quantos de cada grid a Coleção pede (uma página de `favorites` e a
/// primeira de `users/{id}/playlists`).
const GRID_LIMIT: u32 = 50;

/// Rótulo de pílula de seção: 14/22 w500.
const PILL_LABEL: typography::TextStyle = typography::TextStyle {
    size: 14.0,
    line_height: 22.0,
    weight: 500,
    uppercase: false,
    letter_spacing: 0.0,
};

/// A seção ativa da Coleção.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CollectionSection {
    Tracks,
    Albums,
    Artists,
    Playlists,
}

impl CollectionSection {
    /// O id do pill (e da seção) no teste.
    fn slug(self) -> &'static str {
        match self {
            Self::Tracks => "tracks",
            Self::Albums => "albums",
            Self::Artists => "artists",
            Self::Playlists => "playlists",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Tracks => "Tracks",
            Self::Albums => "Albums",
            Self::Artists => "Artists",
            Self::Playlists => "Playlists",
        }
    }
}

/// A Coleção, despachada em `Route::Collection`.
pub struct CollectionView {
    session: Entity<Session>,
    router: Entity<Router>,
    pages: Entity<Pages>,
    player: Entity<Player>,
    section: CollectionSection,
    /// A tabela das curtidas (a página de `Route::LikedSongs` no
    /// armazenamento, sem seguir a navegação).
    tracks: Entity<TrackTable>,
    /// Os grids de Álbuns/Artistas/Playlists (uma busca por sessão).
    grids: Option<CollectionGrids>,
    /// A geração dos grids em voo.
    era: u64,
    /// Os grids já foram pedidos nesta sessão?
    started: bool,
    _tasks: Vec<Task<()>>,
    _router: Subscription,
    _pages: Subscription,
    _tracks: Subscription,
}

/// Os grids da Coleção.
struct CollectionGrids {
    albums: Vec<model::Album>,
    artists: Vec<model::Artist>,
    playlists: Vec<model::Playlist>,
}

impl CollectionView {
    pub fn new(
        session: Entity<Session>,
        router: Entity<Router>,
        pages: Entity<Pages>,
        player: Entity<Player>,
        cx: &mut Context<Self>,
    ) -> Self {
        let tracks = cx.new(|cx| {
            TrackTable::new(
                pages.clone(),
                player.clone(),
                router.clone(),
                TableSource::Route(Route::LikedSongs),
                TableConfig {
                    prefix: "collection-tracks",
                    layout: TableLayout::Virtual,
                    covers: true,
                    album_links: true,
                    hearts: true,
                    row_cap: None,
                },
                cx,
            )
        });
        let _router = cx.observe(&router, |this, _, cx| this.route_changed(cx));
        let _pages = cx.observe(&pages, |_, _, cx| cx.notify());
        let _tracks = cx.observe(&tracks, |_, _, cx| cx.notify());
        let mut this = Self {
            session,
            router,
            pages,
            player,
            section: CollectionSection::Tracks,
            tracks,
            grids: None,
            era: 0,
            started: false,
            _tasks: Vec::new(),
            _router,
            _pages,
            _tracks,
        };
        this.route_changed(cx);
        this
    }

    /// A rota mudou (ou a sessão chegou): na Coleção, garante a página
    /// das curtidas carregada (é a lista da seção Tracks) e pede os
    /// grids uma vez por sessão, atrás de geração.
    fn route_changed(&mut self, cx: &mut Context<Self>) {
        if *self.router.read(cx).current() != Route::Collection {
            cx.notify();
            return;
        }
        self.pages
            .update(cx, |pages, cx| pages.ensure_loaded(&Route::LikedSongs, cx));
        if !self.started {
            self.started = true;
            self.fetch_grids(cx);
        }
        cx.notify();
    }

    /// Pede os grids no runtime e aplica pela geração (o que falha soma
    /// um grid vazio — a seção mostra o estado vazio).
    fn fetch_grids(&mut self, cx: &mut Context<Self>) {
        let Some(api) = self.session.read(cx).api() else {
            return;
        };
        self.era = self.era.wrapping_add(1);
        let era = self.era;
        let load = crate::runtime::spawn(async move {
            let (albums, artists, playlists) = tokio::join!(
                api.favorite_albums(0, GRID_LIMIT),
                api.favorite_artists(0, GRID_LIMIT),
                api.user_playlists(0, GRID_LIMIT),
            );
            (
                albums.map(|page| page.items).unwrap_or_default(),
                artists.map(|page| page.items).unwrap_or_default(),
                playlists.map(|page| page.items).unwrap_or_default(),
            )
        });
        let task = cx.spawn(async move |this, cx| {
            let Ok((albums, artists, playlists)) = load.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if this.era != era {
                    return;
                }
                this.grids = Some(CollectionGrids {
                    albums,
                    artists,
                    playlists,
                });
                cx.notify();
            });
        });
        self._tasks.push(task);
    }

    /// O pill da seção clicado.
    fn select_section(&mut self, section: CollectionSection, _cx: &mut Context<Self>) {
        self.section = section;
    }

    /// O "tentar de novo" do aviso de falha: re-emite a página das
    /// curtidas (é a lista da Coleção).
    fn retry(&mut self, cx: &mut Context<Self>) {
        self.pages
            .update(cx, |pages, cx| pages.ensure_loaded(&Route::LikedSongs, cx));
    }

    /// A Coleção pronta: o trocador e a seção ativa.
    fn page(&mut self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let active = self.section;
        let mut pills = h_flex()
            .id("collection-sections")
            .test_support()
            .w_full()
            .gap(px(space::SCALE[2]));
        for section in [
            CollectionSection::Tracks,
            CollectionSection::Albums,
            CollectionSection::Artists,
            CollectionSection::Playlists,
        ] {
            pills = pills.child(section_pill(section, active == section, tidal, cx));
        }
        let body = match active {
            CollectionSection::Tracks => self.tracks_section(tidal, cx),
            CollectionSection::Albums => self.grid_section(
                "collection-albums",
                self.grids
                    .as_ref()
                    .map(|grids| grids.albums.iter().map(cards::album_card).collect()),
                tidal,
            ),
            CollectionSection::Artists => self.grid_section(
                "collection-artists",
                self.grids
                    .as_ref()
                    .map(|grids| grids.artists.iter().map(cards::artist_card).collect()),
                tidal,
            ),
            CollectionSection::Playlists => self.grid_section(
                "collection-playlists",
                self.grids
                    .as_ref()
                    .map(|grids| grids.playlists.iter().map(cards::playlist_card).collect()),
                tidal,
            ),
        };
        v_flex()
            .id("collection-page-body")
            .w_full()
            .gap(px(space::SCALE[4]))
            .child(pills)
            .child(body)
            .into_any_element()
    }

    /// A seção de faixas: o estado é o da página das curtidas no
    /// armazenamento (esqueleto, aviso com retry ou a tabela).
    fn tracks_section(&mut self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        match self.pages.read(cx).page(&Route::LikedSongs).cloned() {
            None | Some(Loadable::Loading) => skeleton_rows(tidal),
            Some(Loadable::Failed {
                notice, offline, ..
            }) => {
                if offline {
                    offline_blank("collection-offline", tidal)
                } else {
                    v_flex()
                        .id("collection-failed")
                        .test_support()
                        .w_full()
                        .items_center()
                        .gap(px(space::SCALE[3]))
                        .py(px(space::SCALE[10]))
                        .child(
                            with_text_style(div().child(notice.clone()), typography::PARAGRAPH_20)
                                .text_color(tidal.text_20),
                        )
                        .child(
                            Button::new("collection-retry")
                                .ghost()
                                .label("Try again")
                                .on_click(cx.listener(|this, _, _, cx| this.retry(cx))),
                        )
                        .into_any_element()
                }
            }
            Some(Loadable::Ready {
                data: PageData::LikedSongs(liked),
                ..
            }) => {
                let count = liked.tracks.total();
                v_flex()
                    .id("collection-tracks-section")
                    .test_support()
                    .w_full()
                    .child(
                        with_text_style(div().child(format_songs(count)), typography::PARAGRAPH_20)
                            .text_color(tidal.text_30),
                    )
                    .child(self.tracks.clone())
                    .into_any_element()
            }
            // A rota das curtidas só traz `PageData::LikedSongs`.
            Some(Loadable::Ready { .. }) => skeleton_rows(tidal),
        }
    }

    /// A seção de grid: o grid pronto, o esqueleto enquanto carrega e o
    /// estado vazio quando a conta não tem nada do tipo.
    fn grid_section(
        &mut self,
        id: &'static str,
        cards: Option<Vec<CardView>>,
        tidal: &Palette,
    ) -> AnyElement {
        match cards {
            None => skeleton_grid(id, tidal),
            Some(cards) if cards.is_empty() => v_flex()
                .id(format!("{id}-empty"))
                .test_support()
                .w_full()
                .py(px(space::SCALE[10]))
                .items_center()
                .child(
                    with_text_style(div().child("Nothing here yet"), typography::PARAGRAPH_20)
                        .text_color(tidal.text_30),
                )
                .into_any_element(),
            Some(cards) => cards::card_grid(id, &cards, &self.router, &self.player, tidal),
        }
    }
}

impl Render for CollectionView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        v_flex()
            .id("collection-page")
            .test_support()
            .w_full()
            .max_w(px(PAGE_CAP))
            .mx_auto()
            .pt(px(space::SCALE[6]))
            .child(
                with_text_style(div().child("Collection"), typography::PAGE_TITLE)
                    .text_color(tidal.text_10),
            )
            .child(self.page(&tidal, cx))
    }
}

/// A página "Liked Songs", despachada em `Route::LikedSongs`: a tabela
/// janelada das faixas favoritadas com o título da página — o mesmo
/// dado da seção Tracks da Coleção (a página de `Route::LikedSongs` no
/// armazenamento).
pub struct LikedSongsView {
    pages: Entity<Pages>,
    table: Entity<TrackTable>,
    _pages: Subscription,
    _table: Subscription,
}

impl LikedSongsView {
    pub fn new(
        router: Entity<Router>,
        pages: Entity<Pages>,
        player: Entity<Player>,
        cx: &mut Context<Self>,
    ) -> Self {
        let table = cx.new(|cx| {
            TrackTable::new(
                pages.clone(),
                player.clone(),
                router.clone(),
                TableSource::Route(Route::LikedSongs),
                TableConfig {
                    prefix: "liked",
                    layout: TableLayout::Virtual,
                    covers: true,
                    album_links: true,
                    hearts: true,
                    row_cap: None,
                },
                cx,
            )
        });
        let _pages = cx.observe(&pages, |_, _, cx| cx.notify());
        let _table = cx.observe(&table, |_, _, cx| cx.notify());
        Self {
            pages,
            table,
            _pages,
            _table,
        }
    }

    /// O "tentar de novo" do aviso de falha: re-emite a página das
    /// curtidas.
    fn retry(&mut self, cx: &mut Context<Self>) {
        self.pages
            .update(cx, |pages, cx| pages.ensure_loaded(&Route::LikedSongs, cx));
    }
}

impl Render for LikedSongsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        let state = self.pages.read(cx).page(&Route::LikedSongs).cloned();
        let body: AnyElement = match &state {
            None | Some(Loadable::Loading) => skeleton_rows(&tidal),
            Some(Loadable::Failed {
                notice, offline, ..
            }) => {
                if *offline {
                    offline_blank("liked-offline", &tidal)
                } else {
                    v_flex()
                        .id("liked-failed")
                        .test_support()
                        .w_full()
                        .items_center()
                        .gap(px(space::SCALE[3]))
                        .py(px(space::SCALE[10]))
                        .child(
                            with_text_style(div().child(notice.clone()), typography::PARAGRAPH_20)
                                .text_color(tidal.text_20),
                        )
                        .child(
                            Button::new("liked-retry")
                                .ghost()
                                .label("Try again")
                                .on_click(cx.listener(|this, _, _, cx| this.retry(cx))),
                        )
                        .into_any_element()
                }
            }
            Some(Loadable::Ready {
                data: PageData::LikedSongs(liked),
                ..
            }) => v_flex()
                .id("liked-page-body")
                .w_full()
                .gap(px(space::SCALE[4]))
                .child(
                    h_flex()
                        .w_full()
                        .items_end()
                        .gap(px(space::SCALE[4]))
                        .child(
                            with_text_style(div().child("Liked Songs"), typography::PAGE_TITLE)
                                .text_color(tidal.text_10),
                        )
                        .child(
                            with_text_style(
                                div().child(format_songs(liked.tracks.total())),
                                typography::PARAGRAPH_20,
                            )
                            .text_color(tidal.text_30),
                        ),
                )
                .child(self.table.clone())
                .into_any_element(),
            // A rota só traz as curtidas.
            Some(Loadable::Ready { .. }) => skeleton_rows(&tidal),
        };
        v_flex()
            .id("liked-songs-page")
            .test_support()
            .w_full()
            .max_w(px(PAGE_CAP))
            .mx_auto()
            .pt(px(space::SCALE[6]))
            .child(body)
    }
}

/// A contagem como o desktop do TIDAL: "1 song", "12 songs".
fn format_songs(count: u32) -> String {
    if count == 1 {
        "1 song".into()
    } else {
        format!("{count} songs")
    }
}

/// O pill de seção da Coleção.
fn section_pill(
    section: CollectionSection,
    active: bool,
    tidal: &Palette,
    cx: &mut Context<CollectionView>,
) -> AnyElement {
    h_flex()
        .id(format!("collection-section-{}", section.slug()))
        .test_support()
        .h(px(36.0))
        .px(px(space::SCALE[3]))
        .items_center()
        .cursor_pointer()
        .rounded_full()
        .bg(if active {
            tidal.fill_30
        } else {
            tidal.window_bg
        })
        .text_color(if active { tidal.text_10 } else { tidal.text_20 })
        .when(!active, |el| {
            el.hover(|style| style.bg(tidal.surface_10).text_color(tidal.text_10))
        })
        .on_click(cx.listener(move |this, _, _, cx| this.select_section(section, cx)))
        .child(with_text_style(div().child(section.label()), PILL_LABEL))
        .into_any_element()
}

/// As linhas esqueleto enquanto a lista carrega.
fn skeleton_rows(tidal: &Palette) -> AnyElement {
    v_flex()
        .id("collection-skeleton")
        .test_support()
        .w_full()
        .gap(px(space::SCALE[2]))
        .children((0..8).map(|_| {
            div()
                .w_full()
                .h(px(48.0))
                .rounded(px(radius::EXTRA_SMALL))
                .bg(tidal.surface_10)
        }))
        .into_any_element()
}

/// O grid esqueleto enquanto os grids carregam.
fn skeleton_grid(id: &'static str, tidal: &Palette) -> AnyElement {
    h_flex()
        .id(format!("{id}-skeleton"))
        .test_support()
        .w_full()
        .flex_wrap()
        .gap(px(cards::CARD_GAP))
        .children((0..5).map(|_| {
            div()
                .w(px(cards::CARD_WIDTH))
                .h(px(cards::CARD_WIDTH))
                .flex_shrink_0()
                .rounded(px(radius::EXTRA_SMALL))
                .bg(tidal.surface_10)
        }))
        .into_any_element()
}

/// O estado vazio offline (sem cache de página): texto curto, sem
/// spinner — o `id` identifica a página.
fn offline_blank(id: &'static str, tidal: &Palette) -> AnyElement {
    v_flex()
        .id(id)
        .test_support()
        .w_full()
        .items_center()
        .gap(px(space::SCALE[4]))
        .py(px(space::SCALE[11]))
        .child(icon("wifi-off", 48.0).text_color(tidal.text_30))
        .child(
            with_text_style(div().child("You're offline"), typography::HEADING_20)
                .text_color(tidal.text_10),
        )
        .child(
            with_text_style(
                div().child("Your collection will be here when you're back online."),
                typography::PARAGRAPH_20,
            )
            .text_color(tidal.text_30),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    //! `liked_songs_list_loads` (T12): a rota "Liked Songs" renderiza a
    //! tabela janelada das faixas favoritadas, com as linhas da resposta
    //! do servidor local (janela real, rede só contra ele).

    use std::sync::Arc;
    use std::time::Duration;

    use desktop_platform::paths::AppDirs;
    use desktop_platform::secrets::{MemoryStore, SecretStore};
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{
        AnyWindowHandle, AppContext, Bounds, Entity, TestAppContext, WindowBounds, WindowOptions,
        point, px, size,
    };
    use tidalgpui_engine::{Fetch, FetchError};
    use tidalgpui_model::AudioQuality;
    use tidalgpui_tidal::test_server::{ScriptedResponse, TestServer};

    use audio_out::{Output, OutputError, OutputFactory};

    use super::*;
    use crate::player::Player;
    use crate::session::tests::{USER_JSON, endpoints, local_server};
    use crate::session::{AuthState, Session, SessionDeps, VAULT_KEY};
    use crate::settings::{ProxyMode, Settings};
    use crate::shell::Shell;

    /// As duas faixas favoritadas da conta (a segunda sem capa — o
    /// placeholder serve).
    const FAVORITES_TRACKS: &str = r#"{"limit":100,"offset":0,"totalNumberOfItems":2,"items":[{"created":"2026-10-01T12:00:00.000+0000","item":{"id":31,"title":"Liked One","duration":200,"artists":[{"id":8847,"name":"Daft Punk"}],"album":{"id":1,"title":"Album Um","cover":"cccc1111-2222-3333-4444-555566667780"}}},{"created":"2026-10-02T12:00:00.000+0000","item":{"id":32,"title":"Liked Two","duration":210,"artists":[{"id":8847,"name":"Daft Punk"}]}}]}"#;

    fn now_secs() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("relógio do sistema")
            .as_secs()
    }

    /// O grant no cofre, válido por uma hora: o restore não refresca.
    fn grant_json() -> String {
        format!(
            r#"{{"version":1,"grant":{{"flow":"device","client_id":"dev-client","client_secret":"dev-secret","access_token":"at-teste","refresh_token":"rt-teste","expires_at":{},"user_id":12345678,"country_code":"BR","scope":"r_usr"}}}}"#,
            now_secs() + 3600
        )
    }

    /// A sessão logada no servidor local — a conta 12345678 do `USER_JSON`.
    async fn signed_in_session(cx: &mut TestAppContext, server: &TestServer) -> Entity<Session> {
        let store = Arc::new(MemoryStore::default());
        store
            .save(VAULT_KEY, &grant_json())
            .expect("grant no cofre de teste");
        let session = cx.new(|cx| {
            Session::new(
                SessionDeps {
                    store,
                    settings: Settings {
                        proxy_mode: ProxyMode::Off,
                        ..Settings::default()
                    },
                    endpoints: endpoints(server),
                    user_agent: "TidalGPUI-teste/0.1".into(),
                },
                cx,
            )
        });
        session.update(cx, |session, cx| session.restore(cx));
        cx.condition(&session, |session, _| {
            matches!(session.state(), AuthState::SignedIn { .. })
        })
        .await;
        session
    }

    /// Diretórios de teste isolados por teste.
    fn test_dirs() -> (tempfile::TempDir, AppDirs) {
        let dir = tempfile::tempdir().expect("diretório temporário");
        let dirs = AppDirs::under(dir.path());
        (dir, dirs)
    }

    /// A fábrica de saída falsa do teste (nada é tocado aqui).
    struct FakeFactory;

    impl OutputFactory for FakeFactory {
        fn open(&self) -> Result<Box<dyn Output>, OutputError> {
            let (output, _stats) = audio_out::fake::FakeOutput::shared();
            Ok(output)
        }

        fn name(&self) -> &'static str {
            "teste"
        }
    }

    /// Um fetch que não serve nada (nada é tocado nestes testes).
    struct NoFetch;

    impl Fetch for NoFetch {
        fn get_bytes(&self, _url: &str) -> Result<Vec<u8>, FetchError> {
            Err(FetchError::Permanent("sem stream nos testes".into()))
        }
    }

    /// O player sobre a sessão, com saída e fetch falsos.
    fn test_player(cx: &mut TestAppContext, session: &Entity<Session>) -> Entity<Player> {
        cx.update(|cx| {
            cx.new(|cx| {
                Player::with_parts(
                    Box::new(FakeFactory),
                    Arc::new(NoFetch),
                    session.clone(),
                    AudioQuality::Lossless,
                    cx,
                )
            })
        })
    }

    /// Liga o kit uma vez, abre a janela real com o `Shell`.
    fn open_shell(
        cx: &mut TestAppContext,
        session: Entity<Session>,
        player: Entity<Player>,
        dirs: AppDirs,
    ) -> (AnyWindowHandle, Entity<Shell>) {
        let settings = cx.update(|cx| cx.new(|_| Settings::default()));
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            crate::router::init(cx);
            crate::shell::init(cx);
        });
        cx.update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: point(px(0.), px(0.)),
                        size: size(px(1200.), px(800.)),
                    })),
                    ..Default::default()
                },
                cx,
                |window, cx| {
                    cx.new(|cx| Shell::new(session, player, settings, Some(dirs), window, cx))
                },
            )
        })
        .expect("janela de teste")
    }

    /// Espera o elemento com o id dado aparecer na janela.
    async fn until_visible(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) {
        let id = id.to_string();
        for _ in 0..500 {
            let found = cx
                .update_window(window, |_, window, cx| {
                    window.render_frame(cx);
                    window.try_find(id.clone()).is_some()
                })
                .unwrap();
            if found {
                return;
            }
            cx.executor().timer(Duration::from_millis(10)).await;
        }
        panic!("o elemento {id} não apareceu na janela");
    }

    /// `liked_songs_list_loads`: a rota "Liked Songs" carrega a página
    /// das curtidas no armazenamento e a tabela renderiza as linhas da
    /// resposta — com o coração de cada linha (estado local, sem toggle:
    /// favoritar é F6).
    #[gpui_kit::test]
    async fn liked_songs_list_loads(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        server.on(
            "GET",
            "/v1/users/12345678/favorites/tracks",
            ScriptedResponse::json(200, FAVORITES_TRACKS),
        );
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let (_dir, dirs) = test_dirs();
        let (window, shell) = open_shell(cx, session, player, dirs);
        let router = shell.read_with(cx, |shell, _| shell.router().clone());

        // Navega para "Liked Songs": a página carrega e a tabela pinta as
        // duas linhas das curtidas.
        router.update(cx, |router, cx| router.open(Route::LikedSongs, cx));
        until_visible(cx, window, "liked-songs-page").await;
        until_visible(cx, window, "liked-row-0").await;
        until_visible(cx, window, "liked-row-1").await;

        // A página das curtidas está pronta no armazenamento (a lista
        // é janelada: o scroll fundo segue por `request_window`).
        let pages = shell.read_with(cx, |shell, _| shell.pages().clone());
        pages.read_with(cx, |pages, _| {
            assert!(
                matches!(pages.page(&Route::LikedSongs), Some(Loadable::Ready { .. })),
                "a página das curtidas carregou: {:?}",
                pages
                    .page(&Route::LikedSongs)
                    .map(|page| matches!(page, Loadable::Loading))
            );
        });
    }
}
