//! A Coleção (T12): a seção **Favorites** da conta com o trocador de
//! seções — Tracks (a tabela janelada das faixas favoritadas, a MESMA
//! página de [`Route::LikedSongs`] do armazenamento), Albums, Artists e
//! Playlists (grades de cards). Os grids são da própria tela (uma busca
//! por sessão, atrás de geração, como as seções finais da Home); as faixas
//! vêm do armazenamento, que a tela garante carregado.
//!
//! O coração de cada linha curte e descurte ([`crate::favorites`]); as
//! playlists lidas aqui informam os favoritos de quais são da conta.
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
use super::header;
use super::track_table::{TableConfig, TableLayout, TableSource, TrackTable};
use crate::favorites;
use crate::pages::store::{Loadable, PageData, Pages};
use crate::player::Player;
use crate::playlists;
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
    /// Os grids de Álbuns/Artistas/Playlists (uma busca por conta).
    grids: Option<CollectionGrids>,
    /// A geração dos grids em voo.
    era: u64,
    /// Os grids já foram pedidos para a conta corrente?
    started: bool,
    /// A conta dona dos grids carregados: trocou de conta (ou saiu), os
    /// grids caem e a conta nova recomeça do zero — o dado de uma conta
    /// nunca sobra na tela da outra.
    account_id: Option<String>,
    _tasks: Vec<Task<()>>,
    _router: Subscription,
    _pages: Subscription,
    _tracks: Subscription,
    /// Observa a sessão: o login chegando com a Coleção aberta carrega
    /// os grids da conta nova (nada fica preso no esqueleto).
    _session: Subscription,
    /// Re-renderiza quando as playlists da conta mudam.
    _playlists: Option<Subscription>,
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
                    row_cap: None,
                },
                cx,
            )
        });
        let _router = cx.observe(&router, |this, _, cx| this.route_changed(cx));
        let _pages = cx.observe(&pages, |_, _, cx| cx.notify());
        let _tracks = cx.observe(&tracks, |_, _, cx| cx.notify());
        let _session = cx.observe(&session, |this, _, cx| this.session_changed(cx));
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
            account_id: None,
            _tasks: Vec::new(),
            _router,
            _pages,
            _tracks,
            _session,
            _playlists: playlists::observe(cx),
        };
        this.route_changed(cx);
        this.session_changed(cx);
        this
    }

    /// A rota mudou (ou a sessão chegou): na Coleção, garante a página
    /// das curtidas carregada (é a lista da seção Tracks) e pede os
    /// grids da conta corrente, atrás de geração.
    fn route_changed(&mut self, cx: &mut Context<Self>) {
        if *self.router.read(cx).current() != Route::Collection {
            cx.notify();
            return;
        }
        self.pages
            .update(cx, |pages, cx| pages.ensure_loaded(&Route::LikedSongs, cx));
        self.start_grids(cx);
        cx.notify();
    }

    /// A sessão mudou: os grids são da conta corrente — trocou de conta
    /// (entrou outra, ou saiu), eles caem e a conta nova re-pede; a
    /// MESMA conta seguida não re-pede (a observação dispara para mais
    /// que trocas de estado).
    fn session_changed(&mut self, cx: &mut Context<Self>) {
        let account = match self.session.read(cx).state() {
            crate::session::AuthState::SignedIn { user } => Some(user.id.to_string()),
            _ => None,
        };
        if self.account_id.as_deref() == account.as_deref() {
            cx.notify();
            return;
        }
        self.account_id = account;
        // O que é de uma conta não sobra para a outra: os grids caem, a
        // geração mata as respostas em voo e a conta nova re-pede.
        self.era = self.era.wrapping_add(1);
        self.started = false;
        self.grids = None;
        // Com a Coleção aberta (ou vindo a abrir), a conta nova carrega
        // agora que há API — nada fica preso no esqueleto.
        if *self.router.read(cx).current() == Route::Collection {
            self.pages
                .update(cx, |pages, cx| pages.ensure_loaded(&Route::LikedSongs, cx));
            self.start_grids(cx);
        }
        cx.notify();
    }

    /// Pede os grids UMA vez por conta — só marca "pedido" DEPOIS de ter
    /// API na mão: sem sessão, a página aberta não trava o pedido (o
    /// login que chega re-pede).
    fn start_grids(&mut self, cx: &mut Context<Self>) {
        if self.started || self.session.read(cx).api().is_none() {
            return;
        }
        self.started = true;
        self.fetch_grids(cx);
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
                if let Some(favorites) = favorites::shared(cx) {
                    favorites.update(cx, |favorites, cx| {
                        favorites.note_own_playlists(&playlists, cx)
                    });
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
                self.grids.as_ref().map(|grids| {
                    // A lista viva da conta (criar e apagar aparecem na
                    // hora); antes dela, a leitura da própria tela.
                    let live = playlists::shared(cx).and_then(|playlists| {
                        match playlists.read(cx).list() {
                            Loadable::Ready { data, .. } => Some(data.clone()),
                            _ => None,
                        }
                    });
                    live.as_ref()
                        .unwrap_or(&grids.playlists)
                        .iter()
                        .map(cards::playlist_card)
                        .collect()
                }),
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
                    row_cap: None,
                },
                cx,
            )
        });
        table.update(cx, |table, _| {
            table.enable_sorting();
            table.enable_filter("Filter tracks");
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
                .child(
                    // Só os pills, como o TidalFast (b-paginas §8).
                    h_flex()
                        .id("liked-actions")
                        .test_support()
                        .w_full()
                        .items_center()
                        .gap(px(space::SCALE[3]))
                        .child(header::play_button("liked-play", &self.table, cx))
                        .child(header::shuffle_button("liked-shuffle", &self.table, cx)),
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

    /// `liked_songs_table_rows_visible_in_window`: numa janela 1200x800 as
    /// linhas das curtidas aparecem com altura, abaixo do título.
    #[gpui_kit::test]
    async fn liked_songs_table_rows_visible_in_window(cx: &mut TestAppContext) {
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
        router.update(cx, |router, cx| router.open(Route::LikedSongs, cx));
        until_visible(cx, window, "liked-row-1").await;

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let page = window.find("liked-songs-page").bounds();
            let first = window.find("liked-row-0");
            let second = window.find("liked-row-1");
            assert!(first.visible(), "a linha 0 está recortada: {first:?}");
            assert!(second.visible(), "a linha 1 está recortada: {second:?}");
            assert_eq!(first.bounds().size.height, px(48.));
            assert!(first.bounds().size.width > px(0.));
            assert!(
                first.bounds().top() >= page.top() + px(40.),
                "a linha 0 vem abaixo do título: {first:?}"
            );
            assert_eq!(second.bounds().top(), first.bounds().bottom());
        })
        .unwrap();
    }

    /// O grant no cofre para a conta dada (id do usuário), válido por uma
    /// hora: o restore não refresca.
    fn grant_json_user(user_id: u64) -> String {
        format!(
            r#"{{"version":1,"grant":{{"flow":"device","client_id":"dev-client","client_secret":"dev-secret","access_token":"at-teste","refresh_token":"rt-teste","expires_at":{},"user_id":{user_id},"country_code":"BR","scope":"r_usr"}}}}"#,
            now_secs() + 3600
        )
    }

    /// A sessão sobre o cofre dado (o teste troca de conta guardando
    /// grants nele, como o app faz com o cofre do sistema).
    fn session_with_store(
        cx: &mut TestAppContext,
        server: &TestServer,
        store: Arc<MemoryStore>,
    ) -> Entity<Session> {
        cx.new(|cx| {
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
        })
    }

    /// GETs de um caminho exato (a query fica de fora do casamento).
    fn gets_to(server: &TestServer, path: &str) -> Vec<String> {
        server
            .requests()
            .into_iter()
            .filter(|request| {
                request.method == "GET" && request.path.split('?').next() == Some(path)
            })
            .map(|request| request.path)
            .collect()
    }

    /// A página de uma lista com um álbum (o caminho de `favorites` é por
    /// conta: cada uma tem a sua resposta; os favoritos vêm embrulhados
    /// em `{item}`, como os curtidos).
    fn albums_json(album_id: u64, title: &str) -> String {
        format!(
            r#"{{"limit":50,"offset":0,"totalNumberOfItems":1,"items":[{{"item":{{"id":{album_id},"title":"{title}","artists":[{{"id":8847,"name":"Daft Punk"}}],"numberOfTracks":10,"duration":600}}}}]}}"#
        )
    }

    /// `collection_resets_between_accounts`: os grids da Coleção são da
    /// conta corrente — depois do logout da A e do login da B (com a
    /// Coleção ABERTA na tela), os grids são re-pedidos e mostram o dado
    /// de B, nunca o de A (uma conta não vê o que é da outra; e o login
    /// chegando com a tela parada carrega as seções — nada fica preso).
    #[gpui_kit::test]
    async fn collection_resets_between_accounts(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = local_server();
        // As duas contas: A é a 12345678, B é a 87654321.
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        server.on(
            "GET",
            "/v1/users/87654321",
            ScriptedResponse::json(
                200,
                r#"{"id":87654321,"firstName":"Grace","lastName":"Hopper","countryCode":"BR"}"#,
            ),
        );
        // Os grids de cada conta (caminhos por conta).
        server.on(
            "GET",
            "/v1/users/12345678/favorites/albums",
            ScriptedResponse::json(200, &albums_json(501, "Album A")),
        );
        server.on(
            "GET",
            "/v1/users/87654321/favorites/albums",
            ScriptedResponse::json(200, &albums_json(601, "Album B")),
        );
        server.on(
            "GET",
            "/v1/users/12345678/favorites/artists",
            ScriptedResponse::json(
                200,
                r#"{"limit":50,"offset":0,"totalNumberOfItems":1,"items":[{"item":{"id":11,"name":"Artist A"}}]}"#,
            ),
        );
        server.on(
            "GET",
            "/v1/users/87654321/favorites/artists",
            ScriptedResponse::json(
                200,
                r#"{"limit":50,"offset":0,"totalNumberOfItems":1,"items":[{"item":{"id":22,"name":"Artist B"}}]}"#,
            ),
        );
        server.on(
            "GET",
            "/v1/users/12345678/playlists",
            ScriptedResponse::json(
                200,
                r#"{"limit":50,"offset":0,"totalNumberOfItems":0,"items":[]}"#,
            ),
        );
        server.on(
            "GET",
            "/v1/users/87654321/playlists",
            ScriptedResponse::json(
                200,
                r#"{"limit":50,"offset":0,"totalNumberOfItems":0,"items":[]}"#,
            ),
        );
        // As curtidas (a seção Tracks): página vazia para as duas.
        server.on(
            "GET",
            "/v1/users/12345678/favorites/tracks",
            ScriptedResponse::json(
                200,
                r#"{"limit":100,"offset":0,"totalNumberOfItems":0,"items":[]}"#,
            ),
        );
        server.on(
            "GET",
            "/v1/users/87654321/favorites/tracks",
            ScriptedResponse::json(
                200,
                r#"{"limit":100,"offset":0,"totalNumberOfItems":0,"items":[]}"#,
            ),
        );

        // Entra a conta A e abre a Coleção.
        let store = Arc::new(MemoryStore::default());
        store
            .save(VAULT_KEY, &grant_json_user(12345678))
            .expect("grant A no cofre");
        let session = session_with_store(cx, &server, store.clone());
        session.update(cx, |session, cx| session.restore(cx));
        cx.condition(&session, |session, _| {
            matches!(session.state(), AuthState::SignedIn { .. })
        })
        .await;
        let player = test_player(cx, &session);
        let (_dir, dirs) = test_dirs();
        let (window, shell) = open_shell(cx, session.clone(), player, dirs);
        let router = shell.read_with(cx, |shell, _| shell.router().clone());
        router.update(cx, |router, cx| router.open(Route::Collection, cx));
        until_visible(cx, window, "collection-page").await;

        // Os grids de A chegam.
        crate::session::tests::until(cx, Duration::from_secs(4), || {
            shell.read_with(cx, |shell, cx| {
                shell
                    .collection_view()
                    .read(cx)
                    .grids
                    .as_ref()
                    .is_some_and(|grids| grids.albums.first().map(|a| a.id.0) == Some(501))
            })
        })
        .await;
        shell.read_with(cx, |shell, cx| {
            let grids = shell.collection_view().read(cx).grids.as_ref().unwrap();
            assert_eq!(grids.albums[0].id, model::AlbumId(501), "albums de A");
            assert_eq!(grids.artists[0].id, model::ArtistId(11), "artistas de A");
        });

        // Sai da conta A — o cofre esvazia antes do próximo login.
        session.update(cx, |session, cx| session.sign_out(cx));
        cx.condition(&session, |session, _| {
            matches!(session.state(), AuthState::SignedOut { .. })
        })
        .await;
        crate::session::tests::until(cx, Duration::from_secs(2), || {
            store.load(VAULT_KEY).unwrap().is_none()
        })
        .await;

        // Entra a conta B SEM SAIR da Coleção: a tela está parada na
        // rota — os grids são re-pedidos e mostram B.
        store
            .save(VAULT_KEY, &grant_json_user(87654321))
            .expect("grant B no cofre");
        session.update(cx, |session, cx| session.restore(cx));
        cx.condition(&session, |session, _| {
            matches!(session.state(), AuthState::SignedIn { user } if user.id.0 == 87654321)
        })
        .await;
        crate::session::tests::until(cx, Duration::from_secs(4), || {
            shell.read_with(cx, |shell, cx| {
                shell
                    .collection_view()
                    .read(cx)
                    .grids
                    .as_ref()
                    .is_some_and(|grids| grids.albums.first().map(|a| a.id.0) == Some(601))
            })
        })
        .await;
        shell.read_with(cx, |shell, cx| {
            let grids = shell.collection_view().read(cx).grids.as_ref().unwrap();
            assert_eq!(
                grids.albums[0].id,
                model::AlbumId(601),
                "albums de B (o de A não sobrou)"
            );
            assert_eq!(grids.artists[0].id, model::ArtistId(22), "artistas de B");
            assert!(
                !grids.albums.iter().any(|album| album.id.0 == 501),
                "nada de A nos grids de B"
            );
        });
        assert_eq!(
            gets_to(&server, "/v1/users/87654321/favorites/albums").len(),
            1,
            "os grids foram re-pedidos para a conta B"
        );
    }
}
