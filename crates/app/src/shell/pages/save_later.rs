//! A página Save for Later (d-conta §38–§39): as abas e os cards do que a
//! conta guardou para depois. A lista é da entidade [`SaveLater`] (só ids);
//! o catálogo de cada item é pedido quando o card dele entra na vista.

use std::collections::HashMap;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Subscription, Window, div, px, size,
};
use tidalgpui_model as model;
use tidalgpui_tidal::error::ApiError;
use tidalgpui_tidal::save_later::SaveKind;

use super::cards::{self, CardExtra, CollectionCard};
use super::collection::{album_card, artist_card, playlist_card};
use super::grid::page_grid;
use crate::messages;
use crate::player::{PlayContext, Player};
use crate::router::{Route, Router};
use crate::save_later::{self, SaveKey, SaveLater};
use crate::session::{AuthState, Session};
use crate::shell::offline::{self, OfflineSwitch};
use crate::shell::skeleton;
use crate::shell::with_text_style;
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};

/// O texto sob a capa: título, subtítulo e a linha miúda.
const CARD_TEXT: f32 = 102.0;

/// As abas da página.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    All,
    Albums,
    Tracks,
    Artists,
    Playlists,
    Videos,
}

impl Tab {
    const ALL: [Self; 6] = [
        Self::All,
        Self::Albums,
        Self::Tracks,
        Self::Artists,
        Self::Playlists,
        Self::Videos,
    ];

    fn slug(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Albums => "albums",
            Self::Tracks => "tracks",
            Self::Artists => "artists",
            Self::Playlists => "playlists",
            Self::Videos => "videos",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::All => messages::ALL_TAB.text(),
            Self::Albums => messages::ALBUMS_TITLE.text(),
            Self::Tracks => messages::TRACKS_TITLE.text(),
            Self::Artists => messages::ARTISTS_TITLE.text(),
            Self::Playlists => messages::PLAYLISTS_TITLE.text(),
            Self::Videos => messages::VIDEOS_TITLE.text(),
        }
    }

    fn shows(self, kind: SaveKind) -> bool {
        match self {
            Self::All => true,
            Self::Albums => kind == SaveKind::Album,
            Self::Tracks => kind == SaveKind::Track,
            Self::Artists => kind == SaveKind::Artist,
            Self::Playlists => kind == SaveKind::Playlist,
            Self::Videos => kind == SaveKind::Video,
        }
    }

    /// O que uma aba vazia diz.
    fn empty(self) -> &'static str {
        match self {
            Self::All => messages::SAVED_NOTHING.text(),
            Self::Albums => messages::SAVED_NO_ALBUMS.text(),
            Self::Tracks => messages::SAVED_NO_TRACKS.text(),
            Self::Artists => messages::SAVED_NO_ARTISTS.text(),
            Self::Playlists => messages::SAVED_NO_PLAYLISTS.text(),
            Self::Videos => messages::SAVED_NO_VIDEOS.text(),
        }
    }
}

/// O que se sabe de um item da lista.
enum Detail {
    Asked,
    Ready(Box<Item>),
    /// A rede falhou: pede-se de novo na próxima visita.
    Unreachable,
    /// O TIDAL não o tem mais: sai da página.
    Gone,
}

#[derive(Clone)]
enum Item {
    Album(model::Album),
    Track(model::Track),
    Artist(model::Artist),
    Playlist(model::Playlist),
    Video(model::Video),
}

pub struct SaveLaterView {
    session: Entity<Session>,
    router: Entity<Router>,
    player: Entity<Player>,
    offline: OfflineSwitch,
    list: Option<Entity<SaveLater>>,
    tab: Tab,
    details: HashMap<SaveKey, Detail>,
    account: Option<u64>,
    _subscriptions: Vec<Subscription>,
}

impl SaveLaterView {
    pub(crate) fn new(
        router: Entity<Router>,
        player: Entity<Player>,
        offline: OfflineSwitch,
        cx: &mut Context<Self>,
    ) -> Self {
        let session = offline.session.clone();
        let list = save_later::shared(cx);
        let mut subscriptions = vec![
            cx.observe(&router, |this, router, cx| {
                if *router.read(cx).current() != Route::SaveForLater {
                    return;
                }
                this.try_again(cx);
            }),
            cx.observe(&session, |this, session, cx| {
                this.follow_account(cx);
                // A rede voltou: o que ela não entregou se pede de novo.
                if !session.read(cx).is_offline() {
                    this.forget_unreachable();
                }
                cx.notify();
            }),
            cx.observe(&player, |_, _, cx| cx.notify()),
        ];
        if let Some(list) = &list {
            subscriptions.push(cx.observe(list, |_, _, cx| cx.notify()));
        }
        let mut this = Self {
            session,
            router,
            player,
            offline,
            list,
            tab: Tab::All,
            details: HashMap::new(),
            account: None,
            _subscriptions: subscriptions,
        };
        this.follow_account(cx);
        this
    }

    /// O catálogo lido é de uma conta (o país muda a resposta).
    fn follow_account(&mut self, cx: &App) {
        let account = match self.session.read(cx).state() {
            AuthState::SignedIn { user, .. } => Some(user.id.0),
            _ => None,
        };
        if account != self.account {
            self.account = account;
            self.details.clear();
        }
    }

    fn forget_unreachable(&mut self) {
        self.details
            .retain(|_, detail| !matches!(detail, Detail::Unreachable));
    }

    /// Pede de novo o que a rede não entregou: a lista e os itens.
    fn try_again(&mut self, cx: &mut Context<Self>) {
        self.forget_unreachable();
        if let Some(list) = &self.list {
            list.update(cx, |list, cx| list.refresh(cx));
        }
        cx.notify();
    }

    /// Pede o catálogo de um item, uma vez.
    fn ask(&mut self, key: &SaveKey, cx: &mut Context<Self>) {
        if self.details.contains_key(key) {
            return;
        }
        let Some(api) = self.session.read(cx).api() else {
            return;
        };
        self.details.insert(key.clone(), Detail::Asked);
        let (kind, id) = key.clone();
        let read = crate::runtime::spawn(async move {
            let number = || {
                id.parse::<u64>()
                    .map_err(|_| ApiError::Decode("id que não é número".into()))
            };
            Ok::<_, ApiError>(match kind {
                SaveKind::Album => Item::Album(api.album(model::AlbumId(number()?)).await?),
                SaveKind::Track => Item::Track(api.track(model::TrackId(number()?)).await?),
                SaveKind::Artist => Item::Artist(api.artist(model::ArtistId(number()?)).await?),
                SaveKind::Playlist => {
                    Item::Playlist(api.playlist(&model::PlaylistId(id.clone())).await?)
                }
                SaveKind::Video => Item::Video(api.video(model::VideoId(number()?)).await?),
            })
        });
        let (key, account) = (key.clone(), self.account);
        cx.spawn(async move |this, cx| {
            let answer = read.await;
            let _ = this.update(cx, |this, cx| {
                if this.account != account {
                    return;
                }
                let detail = match answer {
                    Ok(Ok(item)) => Detail::Ready(Box::new(item)),
                    Ok(Err(ApiError::Status { status: 404, .. } | ApiError::Decode(_))) => {
                        Detail::Gone
                    }
                    _ => Detail::Unreachable,
                };
                this.details.insert(key, detail);
                cx.notify();
            });
        })
        .detach();
    }

    /// Os itens da aba, na ordem da lista.
    fn keys(&self, cx: &App) -> Vec<SaveKey> {
        let Some(list) = &self.list else {
            return Vec::new();
        };
        list.read(cx)
            .items()
            .iter()
            .filter(|key| self.tab.shows(key.0))
            .filter(|key| !matches!(self.details.get(*key), Some(Detail::Gone)))
            .cloned()
            .collect()
    }

    fn card_of(item: &Item) -> CollectionCard {
        match item {
            Item::Album(album) => album_card(album),
            Item::Artist(artist) => artist_card(artist),
            Item::Playlist(playlist) => playlist_card(playlist, ""),
            Item::Video(video) => super::collection::video_card(video),
            Item::Track(track) => CollectionCard {
                cover: track
                    .album
                    .as_ref()
                    .and_then(|album| album.cover.as_ref())
                    .map(cards::cover_url),
                round: false,
                wide: false,
                title: track.title.clone(),
                subtitle: cards::artists_names(&track.artists),
                subtitle_lines: 1,
                meta: String::new(),
                explicit: track.explicit,
                text_height: CARD_TEXT,
                route: Route::SaveForLater,
                play: PlayContext::List,
                subject: None,
                extra: Some(CardExtra::Track(Box::new(track.clone()))),
            },
        }
    }

    fn grid(&self, keys: Vec<SaveKey>, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let width = cards::COLLECTION_CARD_WIDTH;
        // Na aba de vídeos a célula soma o thumb 16:9 em vez do quadrado.
        let cover = if self.tab == Tab::Videos {
            cards::video_thumb_height(width)
        } else {
            width
        };
        let view = cx.entity();
        let tidal = tidal.clone();
        page_grid(
            "save-later-grid",
            keys.len(),
            size(px(width), px(cover + CARD_TEXT)),
            px(cards::CARD_GAP),
            move |index, cell, _, cx| {
                let key = &keys[index];
                let width = f32::from(cell);
                view.update(cx, |this, cx| {
                    this.ask(key, cx);
                    let id = format!("save-later-card-{index}");
                    match this.details.get(key) {
                        Some(Detail::Ready(item)) => cards::grid_card(
                            &id,
                            &Self::card_of(item),
                            width,
                            &this.router,
                            &this.player,
                            &tidal,
                            cx,
                        ),
                        _ => div()
                            .id(format!("{id}-skeleton"))
                            .test_support()
                            .child(
                                skeleton::block(&tidal)
                                    .size(px(width))
                                    .rounded(px(radius::EXTRA_SMALL)),
                            )
                            .into_any_element(),
                    }
                })
            },
        )
        .into_any_element()
    }

    fn tabs(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        h_flex()
            .w_full()
            .flex_wrap()
            .gap(px(8.0))
            .children(Tab::ALL.map(|tab| {
                let active = tab == self.tab;
                h_flex()
                    .id(format!("save-later-tab-{}", tab.slug()))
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
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tab = tab;
                        cx.notify();
                    }))
                    .child(with_text_style(div().child(tab.label()), typography::BODY))
            }))
            .into_any_element()
    }
}

impl Render for SaveLaterView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        let (loaded, failed) = self.list.as_ref().map_or((false, false), |list| {
            let list = list.read(cx);
            (list.loaded(), list.failed())
        });
        let keys = self.keys(cx);
        let body: AnyElement = if !keys.is_empty() {
            self.grid(keys, &tidal, cx)
        } else if loaded {
            offline::empty_state(
                "save-later-empty",
                "bookmark",
                messages::NOTHING_SAVED.text(),
                self.tab.empty(),
                None,
                &tidal,
            )
        } else if self.session.read(cx).is_offline() {
            offline::blank(&self.offline, &tidal, cx)
        } else if failed {
            v_flex()
                .id("save-later-failed")
                .test_support()
                .w_full()
                .items_center()
                .gap(px(space::SCALE[3]))
                .py(px(space::SCALE[10]))
                .child(
                    with_text_style(
                        div().child(messages::SAVE_LATER_LOAD_FAILED.text()),
                        typography::PARAGRAPH_20,
                    )
                    .text_color(tidal.text_20),
                )
                .child(
                    Button::new("save-later-retry")
                        .ghost()
                        .label(messages::TRY_AGAIN.text())
                        .on_click(cx.listener(|this, _, _, cx| this.try_again(cx))),
                )
                .into_any_element()
        } else {
            h_flex()
                .id("save-later-skeleton")
                .test_support()
                .w_full()
                .flex_wrap()
                .gap(px(cards::CARD_GAP))
                .children((0..5).map(|_| {
                    skeleton::block(&tidal)
                        .size(px(cards::COLLECTION_CARD_WIDTH))
                        .flex_shrink_0()
                        .rounded(px(radius::EXTRA_SMALL))
                }))
                .into_any_element()
        };
        v_flex()
            .id("save-later-page")
            .test_support()
            .w_full()
            .pt(px(space::SCALE[6]))
            .child(
                with_text_style(
                    div().child(messages::SAVE_FOR_LATER.text()),
                    typography::PAGE_TITLE,
                )
                .text_color(tidal.text_10),
            )
            .child(div().w_full().mt(px(24.0)).child(self.tabs(&tidal, cx)))
            .child(v_flex().w_full().mt(px(32.0)).child(body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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

    use crate::player::Player;
    use crate::session::tests::{USER_JSON, endpoints, local_server};
    use crate::session::{AuthState, Session, SessionDeps, VAULT_KEY};
    use crate::settings::{ProxyMode, Settings};
    use crate::shell::Shell;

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

    /// Clica no elemento com o id dado e espera a interface assentar.
    fn click(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) {
        let id = id.to_string();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    /// A aba de vídeos mostra só vídeos (e o "All" inclui eles): a lista
    /// com um vídeo o guarda, e o card abre a rota do vídeo.
    #[test]
    fn save_for_later_shows_videos_tab() {
        assert_eq!(Tab::ALL.len(), 6);
        assert!(Tab::All.shows(SaveKind::Video));
        assert!(Tab::Videos.shows(SaveKind::Video));
        for tab in [Tab::Albums, Tab::Tracks, Tab::Artists, Tab::Playlists] {
            assert!(!tab.shows(SaveKind::Video), "{tab:?}");
        }
        for tab in Tab::ALL {
            assert!(tab.shows(SaveKind::Album) == (tab == Tab::All || tab == Tab::Albums));
        }
        assert_eq!(Tab::Videos.slug(), "videos");
        assert_eq!(Tab::Videos.label(), messages::VIDEOS_TITLE.text());
        assert_eq!(Tab::Videos.empty(), messages::SAVED_NO_VIDEOS.text());
        let card = SaveLaterView::card_of(&Item::Video(model::Video {
            id: model::VideoId(496871321),
            title: "Around the World".into(),
            artists: vec![model::ArtistRef {
                id: model::ArtistId(8847),
                name: "Daft Punk".into(),
                picture: None,
            }],
            cover: None,
            duration_secs: 244,
            release_date: None,
        }));
        assert_eq!(card.route, Route::Video(model::VideoId(496871321)));
        assert_eq!(card.title, "Around the World");
    }

    /// `save_later_videos_are_16_by_9`: a aba Vídeos mostra miniaturas
    /// 16:9 — a capa do 1.º card mede largura × 9/16 (±1 px), não o
    /// quadrado.
    #[gpui_kit::test]
    async fn save_later_videos_are_16_by_9(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        server.on(
            "GET",
            "/v1/videos/113264",
            ScriptedResponse::json(
                200,
                r#"{"id":113264,"title":"Around the World","duration":244,
                    "imageId":"9a8b7c6d-5e4f-3a2b-1c0d-9e8f7a6b5c4d",
                    "artists":[{"id":8847,"name":"Daft Punk"}],
                    "releaseDate":"2007-05-14"}"#,
            ),
        );
        // A escrita de Salvar para depois (o guardar do teste).
        server.on(
            "POST",
            "/openapi/userCollectionSaveForLaters/me/relationships/items",
            ScriptedResponse::json(200, "{}"),
        );
        let session = signed_in_session(cx, &server).await;
        let player = test_player(cx, &session);
        let (_dir, dirs) = test_dirs();
        let (window, shell) = open_shell(cx, session, player, dirs);
        let router = shell.read_with(cx, |shell, _| shell.router().clone());

        // Guarda o vídeo para depois e abre a página na aba de vídeos.
        cx.update(|cx| {
            if let Some(list) = crate::save_later::shared(cx) {
                list.update(cx, |list, cx| {
                    list.toggle((SaveKind::Video, "113264".to_string()), cx);
                });
            }
        });
        router.update(cx, |router, cx| router.open(Route::SaveForLater, cx));
        until_visible(cx, window, "save-later-tab-videos").await;
        click(cx, window, "save-later-tab-videos");
        until_visible(cx, window, "save-later-card-0-cover").await;

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let cover = window.find("save-later-card-0-cover").bounds();
            let width = f32::from(cover.size.width);
            let height = f32::from(cover.size.height);
            assert!(
                (height - width * 9.0 / 16.0).abs() <= 1.0,
                "a capa do vídeo é 16:9 ({width}×{height})"
            );
        })
        .unwrap();
    }
}
