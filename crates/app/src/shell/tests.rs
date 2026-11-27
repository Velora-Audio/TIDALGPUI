//! Testes da chrome viva (T9): a sidebar com as playlists do usuário
//! (cache-first e clique que abre a rota) e a busca do topo com o dropdown
//! de sugestões (debounce de ~200 ms + teclado numa janela real). A rede é
//! só contra o servidor HTTP local do `tidal`, no runtime real do app.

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
use tidalgpui_model as model;
use tidalgpui_model::AudioQuality;
use tidalgpui_tidal::test_server::{ScriptedResponse, TestServer};

use audio_out::{Output, OutputError, OutputFactory};

use crate::account_cache::AccountCache;
use crate::pages::store::Loadable;
use crate::player::Player;
use crate::router::{Route, Router};
use crate::session::tests::{USER_JSON, endpoints, local_server, until};
use crate::session::{AuthState, Session, SessionDeps, VAULT_KEY};
use crate::settings::{ProxyMode, Settings};
use crate::shell::{Shell, Sidebar};

/// O uuid da playlist dos testes.
const PLAYLIST_UUID: &str = "aaaaaaaa-1111-4222-8333-444444444444";

/// A página de `users/{id}/playlists` com uma playlist de título dado.
fn playlists_json(title: &str) -> String {
    format!(
        r#"{{"limit":50,"offset":0,"totalNumberOfItems":1,"items":[{{"uuid":"{PLAYLIST_UUID}","title":"{title}","numberOfTracks":3,"duration":900,"creator":{{"id":12345678,"name":"Ada Lovelace"}}}}]}}"#
    )
}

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

/// GETs de um caminho exato (a query fica de fora do casamento).
fn gets_to(server: &TestServer, path: &str) -> Vec<String> {
    server
        .requests()
        .into_iter()
        .filter(|request| request.method == "GET" && request.path.split('?').next() == Some(path))
        .map(|request| request.path)
        .collect()
}

/// Diretórios de teste isolados por teste.
fn test_dirs() -> (tempfile::TempDir, AppDirs) {
    let dir = tempfile::tempdir().expect("diretório temporário");
    let dirs = AppDirs::under(dir.path());
    (dir, dirs)
}

/// A sessão logada no servidor local — a conta 12345678 do `USER_JSON`.
async fn signed_in_session(cx: &mut TestAppContext, server: &TestServer) -> Entity<Session> {
    let store = Arc::new(MemoryStore::default());
    store
        .save(VAULT_KEY, &grant_json())
        .expect("grant no cofre de teste");
    let session = cx.update(|cx| {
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
    });
    session.update(cx, |session, cx| session.restore(cx));
    cx.condition(&session, |session, _| {
        matches!(session.state(), AuthState::SignedIn { .. })
    })
    .await;
    session
}

/// A fábrica de saída falsa do teste (o player não toca nada aqui).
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

/// Abre a janela real com o `Shell` (que observa sessão, roteador e
/// configurações) sobre a sessão e o player dados.
fn open_shell(
    cx: &mut TestAppContext,
    session: Entity<Session>,
    player: Entity<Player>,
) -> (AnyWindowHandle, Entity<Shell>) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::init(cx);
        crate::router::init(cx);
        crate::shell::init(cx);
    });
    let (_dir, dirs) = test_dirs();
    let settings = cx.update(|cx| cx.new(|_| Settings::default()));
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
            |window, cx| cx.new(|cx| Shell::new(session, player, settings, Some(dirs), window, cx)),
        )
        .expect("janela de teste")
    })
}

/// Espera o elemento com o id dado aparecer na janela (renderiza de novo a
/// cada passo de 10 ms).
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

/// `sidebar_opens_route`: clicar numa playlist do usuário na sidebar abre a
/// rota da playlist no roteador (janela real, clique de verdade).
#[gpui_kit::test]
async fn sidebar_opens_route(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        "/v1/users/12345678/playlists",
        ScriptedResponse::json(200, &playlists_json("My Friday")),
    );
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let (window, shell) = open_shell(cx, session, player);
    let router = shell.read_with(cx, |shell, _| shell.router().clone());

    // A linha da playlist aparece quando a resposta viva chega.
    let row = format!("playlist-row-{PLAYLIST_UUID}");
    until_visible(cx, window, &row).await;

    // Clica nela: o roteador abriu a rota da playlist.
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click(row.clone(), cx);
    })
    .unwrap();
    router.read_with(cx, |router, _| {
        assert_eq!(
            router.current(),
            &Route::Playlist(model::PlaylistId(PLAYLIST_UUID.into())),
            "o clique na playlist abriu a rota dela"
        );
    });

    assert!(
        gets_to(&server, "/v1/users/12345678/playlists").len() == 1,
        "uma única requisição de playlists"
    );
}

/// `sidebar_playlists_cache_first`: com o snapshot da conta em disco, a
/// sidebar pinta o cache ANTES de a resposta viva chegar (atrasada no
/// servidor) e a resposta viva troca por cima, atrás da geração.
#[gpui_kit::test]
async fn sidebar_playlists_cache_first(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    // A resposta viva vem atrasada: o cache pinta antes dela.
    server.on(
        "GET",
        "/v1/users/12345678/playlists",
        ScriptedResponse::json(200, &playlists_json("Ao vivo"))
            .with_delay(Duration::from_millis(800)),
    );
    let session = signed_in_session(cx, &server).await;
    let (_dir, dirs) = test_dirs();

    // O snapshot da conta já existe (login anterior): uma playlist de cache.
    let cache = AccountCache::new(&dirs, "12345678");
    cache.save_library(&[model::Playlist {
        id: model::PlaylistId(PLAYLIST_UUID.into()),
        title: "Do cache".into(),
        description: None,
        creator_name: Some("Ada Lovelace".into()),
        image: None,
        square_image: None,
        number_of_tracks: 3,
        duration_secs: 900,
    }]);
    until(cx, Duration::from_secs(2), || {
        cache.load_library().is_some()
    })
    .await;

    let settings = cx.update(|cx| cx.new(|_| Settings::default()));
    let router = cx.new(|cx| Router::new(Route::Home, cx));
    let sidebar = cx.new(|cx| Sidebar::new(session, router, settings, Some(dirs), cx));

    // O cache pintou na hora — a resposta viva (atrasada 800 ms) ainda não
    // chegou, embora o pedido já tenha saído.
    cx.run_until_parked();
    sidebar.read_with(cx, |sidebar, _| {
        assert!(
            matches!(sidebar.playlists(), Loadable::Ready { data, .. } if data[0].title == "Do cache"),
            "o cache pintou antes da resposta viva: {:?}",
            sidebar.playlists()
        );
    });

    // A resposta viva chega e troca por cima (geração certa), uma vez só.
    until(cx, Duration::from_secs(5), || {
        sidebar.read_with(cx, |sidebar, _| {
            matches!(sidebar.playlists(), Loadable::Ready { data, .. } if data[0].title == "Ao vivo")
        })
    })
    .await;
    assert_eq!(
        gets_to(&server, "/v1/users/12345678/playlists").len(),
        1,
        "a resposta viva foi pedida uma única vez"
    );
}
