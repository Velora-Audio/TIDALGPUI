//! A saída da F6, de ponta a ponta numa janela real: as páginas Downloads,
//! History e Save for Later, as linhas sem rede, os grids virtualizados da
//! Coleção e o critério de saída (tocar o que está baixado sem rede). A rede
//! é só contra servidores locais.

use std::future::Future;
use std::net::TcpListener;
use std::path::Path;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use audio_out::fake::FakeStats;
use audio_out::{Output, OutputError, OutputFactory, PcmBuffer, StreamParams};
use desktop_platform::paths::AppDirs;
use desktop_platform::secrets::{MemoryStore, SecretStore};
use gpui_kit::http_client::{AsyncBody, HttpClient, Request, Response, Url, http::HeaderValue};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AnyWindowHandle, AppContext, Bounds, Entity, TestAppContext, WindowBounds, WindowOptions,
    point, px, size,
};
use tidalgpui_engine::{Fetch, FetchError};
use tidalgpui_library::{
    CollectionKind, CollectionRef, CollectionSlot, Container, DownloadJob, DownloadMeta,
    DownloadStore, JobState, KeptCollection, Library, LibraryHandle, ListenSource, NewDownload,
    NewListen, PauseReason,
};
use tidalgpui_model::{AlbumId, AudioQuality, TrackId};
use tidalgpui_tidal::config::Endpoints;
use tidalgpui_tidal::test_server::{ScriptedResponse, TestServer};

use crate::downloads::{self, Downloads};
use crate::player::{PlayContext, Player, PlayerState};
use crate::router::Route;
use crate::session::tests::{USER_JSON, endpoints, local_server, until};
use crate::session::{AuthState, Session, SessionDeps, VAULT_KEY};
use crate::settings::{ProxyMode, Settings};
use crate::shared_library;
use crate::shell::Shell;
use crate::shell::pages::collection::{self, CollectionSection};

const ACCOUNT: &str = "12345678";
const WAIT: Duration = Duration::from_secs(8);
/// Uma capa qualquer: o que importa é se alguém a pede à rede.
const COVER: &str = "cccc1111-2222-3333-4444-555566667780";

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("relógio do sistema")
        .as_secs()
}

fn grant_json(expires_at: u64) -> String {
    format!(
        r#"{{"version":1,"grant":{{"flow":"device","client_id":"dev-client","client_secret":"dev-secret","access_token":"at-teste","refresh_token":"rt-teste","expires_at":{expires_at},"user_id":12345678,"country_code":"BR","scope":"r_usr"}}}}"#
    )
}

fn fixture() -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../engine/tests/fixtures/long.mp4");
    std::fs::read(path).expect("fixture long.mp4")
}

// ------------------------------------------------------------ a saída falsa --

/// A saída falsa que gasta tempo em cada bloco, como um dispositivo.
struct Paced(Box<dyn Output>);

impl Output for Paced {
    fn start(&mut self, params: &StreamParams) -> Result<(), OutputError> {
        self.0.start(params)
    }
    fn write(&mut self, buf: &PcmBuffer) -> Result<(), OutputError> {
        thread::sleep(Duration::from_millis(20));
        self.0.write(buf)
    }
    fn pause(&mut self) -> Result<(), OutputError> {
        self.0.pause()
    }
    fn resume(&mut self) -> Result<(), OutputError> {
        self.0.resume()
    }
    fn stop(&mut self) -> Result<(), OutputError> {
        self.0.stop()
    }
    fn played_frames(&self) -> u64 {
        self.0.played_frames()
    }
}

struct Factory(Mutex<Option<Box<dyn Output>>>);

impl OutputFactory for Factory {
    fn open(&self) -> Result<Box<dyn Output>, OutputError> {
        self.0
            .lock()
            .expect("saída de teste")
            .take()
            .ok_or_else(|| OutputError::Unavailable("a saída de teste já foi aberta".into()))
    }

    fn name(&self) -> &'static str {
        "teste"
    }
}

fn output() -> (Factory, FakeStats) {
    let (output, stats) = audio_out::fake::FakeOutput::shared();
    (Factory(Mutex::new(Some(Box::new(Paced(output))))), stats)
}

// -------------------------------------------------------- a rede que falha --

/// O fetch do motor que recusa tudo e conta o que pediram.
#[derive(Default)]
struct DeadFetch(AtomicUsize);

impl Fetch for DeadFetch {
    fn get_bytes(&self, _url: &str) -> Result<Vec<u8>, FetchError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Err(FetchError::Transient)
    }
}

/// O cliente das imagens que recusa tudo e conta o que pediram.
#[derive(Default)]
struct DeadImages(Arc<AtomicUsize>);

impl HttpClient for DeadImages {
    fn user_agent(&self) -> Option<&HeaderValue> {
        None
    }

    fn proxy(&self) -> Option<&Url> {
        None
    }

    fn send(
        &self,
        _request: Request<AsyncBody>,
    ) -> Pin<Box<dyn Future<Output = anyhow::Result<Response<AsyncBody>>> + Send>> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Err(anyhow::anyhow!("sem rede")) })
    }
}

/// Um endereço que derruba toda conexão e conta quantas chegaram.
fn dead_network() -> (Endpoints, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("porta local");
    let base = format!("http://{}", listener.local_addr().expect("endereço"));
    let hits = Arc::new(AtomicUsize::new(0));
    let counted = hits.clone();
    thread::spawn(move || {
        for connection in listener.incoming() {
            counted.fetch_add(1, Ordering::SeqCst);
            drop(connection);
        }
    });
    let endpoints = Endpoints {
        auth: format!("{base}/oauth2"),
        v1: format!("{base}/v1"),
        v2: format!("{base}/v2"),
        openapi: format!("{base}/openapi"),
        ec: format!("{base}/ec"),
    };
    (endpoints, hits)
}

// ------------------------------------------------------------- o que há no disco --

/// Um disco de um processo anterior: o banco da conta e a loja dela.
async fn open_disk(state: &Path) -> (LibraryHandle, DownloadStore) {
    let library = Library::open(&state.join("library"), ACCOUNT).expect("banco da conta");
    let root = state.join("offline");
    let handle = library.clone();
    let store = crate::runtime::spawn(async move { DownloadStore::open(&handle, &root).await })
        .await
        .expect("tarefa do runtime")
        .expect("loja");
    (library, store)
}

async fn keep_copy(store: &DownloadStore, id: u64, collection: CollectionRef, position: i64) {
    keep_quality(store, id, collection, position, AudioQuality::Lossless).await;
}

async fn keep_quality(
    store: &DownloadStore,
    id: u64,
    collection: CollectionRef,
    position: i64,
    quality: AudioQuality,
) {
    // O caminho da produção: o baixador escreve no `staging`, renomeia sem o
    // `.part` e a loja adota o arquivo pronto.
    let staging = store.staging(&id.to_string(), "t").expect("staging");
    std::fs::write(&staging, fixture()).expect("bytes");
    let finished = staging.with_extension("");
    std::fs::rename(&staging, &finished).expect("renome");
    let new = NewDownload {
        track_id: id.to_string(),
        container: Container::Mp4,
        codec: "mp4a.40.2".into(),
        quality,
        meta: meta(id),
        contexts: vec![CollectionSlot::new(collection, position)],
    };
    let store = store.clone();
    crate::runtime::spawn(async move { store.adopt(&finished, new).await })
        .await
        .expect("tarefa do runtime")
        .expect("cópia");
}

fn meta(id: u64) -> DownloadMeta {
    DownloadMeta {
        title: format!("Guardada {id}"),
        artists: vec!["Artista".into()],
        artist_ids: vec!["8847".into()],
        album_id: "9".into(),
        album_title: "Álbum Nove".into(),
        cover: Some(COVER.into()),
        duration_ms: 369_000,
        explicit: false,
        ai: false,
    }
}

fn album() -> CollectionRef {
    CollectionRef::new(CollectionKind::Album, "9")
}

// ------------------------------------------------------------------ o app --

/// Um processo novo do app: entidades novas sobre o disco `state`.
struct App_ {
    session: Entity<Session>,
    player: Entity<Player>,
    downloads: Entity<Downloads>,
    window: AnyWindowHandle,
    shell: Entity<Shell>,
    output: FakeStats,
    fetch: Arc<DeadFetch>,
    images: Arc<AtomicUsize>,
}

struct Launch {
    endpoints: Endpoints,
    expires_at: u64,
}

async fn launch(cx: &mut TestAppContext, dirs: &AppDirs, how: Launch) -> App_ {
    cx.executor().allow_parking();
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::init(cx);
        crate::router::init(cx);
        crate::shell::init(cx);
    });
    let mut settings = Settings::load(dirs);
    settings.proxy_mode = ProxyMode::Off;
    let vault = Arc::new(MemoryStore::default());
    vault
        .save(VAULT_KEY, &grant_json(how.expires_at))
        .expect("grant no cofre");
    let session = cx.new(|cx| {
        Session::new(
            SessionDeps {
                store: vault,
                settings: settings.clone(),
                endpoints: how.endpoints,
                user_agent: "TidalGPUI-teste/0.1".into(),
            },
            cx,
        )
    });
    let images = DeadImages::default();
    let image_requests = images.0.clone();
    cx.update(|cx| crate::http::install(Arc::new(images), &session, cx));
    session.update(cx, |session, cx| session.restore(cx));
    let state = dirs.state.clone();
    cx.update(|cx| shared_library::install(session.clone(), Some(state.clone()), cx));
    let settings_entity = cx.new(|_| settings.clone());
    let downloads =
        cx.update(|cx| downloads::install(session.clone(), settings_entity.clone(), cx));
    let (factory, output) = output();
    let fetch = Arc::new(DeadFetch::default());
    let player = cx.new(|cx| {
        Player::with_parts_in(
            Box::new(factory),
            fetch.clone(),
            session.clone(),
            AudioQuality::Lossless,
            Some(state),
            cx,
        )
    });
    let (window, shell) = cx.update(|cx| {
        let (session, player, dirs) = (session.clone(), player.clone(), dirs.clone());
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
                cx.new(|cx| Shell::new(session, player, settings_entity, Some(dirs), window, cx))
            },
        )
        .expect("janela de teste")
    });
    cx.condition(&session, |session, _| {
        matches!(session.state(), AuthState::SignedIn { .. })
    })
    .await;
    until(cx, WAIT, || {
        cx.read_entity(&downloads, |downloads, _| downloads.ready())
            && cx.read_entity(&player, |player, _| player.has_local_store())
    })
    .await;
    App_ {
        session,
        player,
        downloads,
        window,
        shell,
        output,
        fetch,
        images: image_requests,
    }
}

impl App_ {
    fn open(&self, cx: &mut TestAppContext, route: Route) {
        let router = self.shell.read_with(cx, |shell, _| shell.router().clone());
        router.update(cx, |router, cx| router.open(route, cx));
    }

    fn shows(&self, cx: &mut TestAppContext, id: &str) -> bool {
        let id = id.to_string();
        cx.update_window(self.window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id).is_some()
        })
        .expect("janela")
    }

    async fn until_shows(&self, cx: &mut TestAppContext, id: &str) {
        for _ in 0..600 {
            if self.shows(cx, id) {
                return;
            }
            cx.executor().timer(Duration::from_millis(10)).await;
        }
        panic!("o elemento {id} não apareceu na janela");
    }

    async fn until_gone(&self, cx: &mut TestAppContext, id: &str) {
        for _ in 0..600 {
            if !self.shows(cx, id) {
                return;
            }
            cx.executor().timer(Duration::from_millis(10)).await;
        }
        panic!("o elemento {id} continua na janela");
    }

    fn click(&self, cx: &mut TestAppContext, id: &str) {
        let id = id.to_string();
        cx.update_window(self.window, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .expect("janela");
    }

    /// Redesenha por um tempo: é desenhando que as capas são pedidas.
    async fn linger(&self, cx: &mut TestAppContext) {
        for _ in 0..40 {
            self.shows(cx, "shell-root");
            cx.executor().timer(Duration::from_millis(10)).await;
        }
    }
}

/// Os diretórios de um processo, num temporário.
fn disk() -> (tempfile::TempDir, AppDirs) {
    let dir = tempfile::tempdir().expect("diretório temporário");
    let dirs = AppDirs::under(dir.path());
    (dir, dirs)
}

fn account_server() -> TestServer {
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server
}

fn online(server: &TestServer) -> Launch {
    Launch {
        endpoints: endpoints(server),
        expires_at: now_secs() + 3600,
    }
}

/// O disco com um álbum baixado (a faixa 2 terminou antes da 4, mas na
/// lista a 4 vem antes) por um processo anterior.
async fn downloaded_album(dirs: &AppDirs) {
    let (_library, store) = open_disk(&dirs.state).await;
    keep_copy(&store, 2, album(), 1).await;
    keep_copy(&store, 4, album(), 0).await;
}

fn queue_ids(cx: &TestAppContext, player: &Entity<Player>) -> Vec<u64> {
    player.read_with(cx, |player, _| {
        let view = player.queue_view();
        view.current
            .iter()
            .chain(view.next_up.iter())
            .map(|track| track.id)
            .collect()
    })
}

// ------------------------------------------------------- critério de saída --

/// Processo novo, modo offline guardado, credencial (vencida) no cofre em
/// memória, arquivos no disco e toda rede falhando: a sessão entra, o álbum
/// baixado toca, e NADA é pedido à rede.
#[gpui_kit::test]
async fn offline_plays_downloads_with_no_network(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (_dir, dirs) = disk();
    downloaded_album(&dirs).await;
    Settings {
        offline_mode: true,
        ..Settings::default()
    }
    .save(&dirs)
    .expect("ajustes do processo anterior");
    let (endpoints, requests) = dead_network();

    let app = launch(
        cx,
        &dirs,
        Launch {
            endpoints,
            expires_at: 1,
        },
    )
    .await;
    app.session
        .read_with(cx, |session, _| assert!(session.is_offline()));
    app.player.update(cx, |player, cx| {
        player.play_whole_context(PlayContext::Album(AlbumId(9)), "Álbum Nove".into(), cx)
    });

    until(cx, WAIT, || app.output.played_frames() > 0).await;
    until(cx, WAIT, || queue_ids(cx, &app.player) == vec![4, 2]).await;
    app.player.read_with(cx, |player, _| {
        assert!(
            matches!(player.state(), PlayerState::Playing { id, .. } if *id == TrackId(4)),
            "{:?}",
            player.state()
        );
    });
    // A página dos downloads desenha as capas do que está guardado.
    app.open(cx, Route::Downloads);
    app.until_shows(cx, "downloads-row-1").await;
    app.linger(cx).await;
    assert_eq!(requests.load(Ordering::SeqCst), 0, "API sem requisições");
    assert_eq!(app.fetch.0.load(Ordering::SeqCst), 0, "stream sem buscas");
    assert_eq!(
        app.images.load(Ordering::SeqCst),
        0,
        "capas sem requisições"
    );
}

/// Sem o modo offline ligado, a rede morta custa só a sonda do login; dali
/// em diante o app toca o baixado sem pedir mais nada.
#[gpui_kit::test]
async fn a_start_without_network_plays_downloads_after_the_sign_in_probe(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (_dir, dirs) = disk();
    downloaded_album(&dirs).await;
    let (endpoints, requests) = dead_network();
    let app = launch(
        cx,
        &dirs,
        Launch {
            endpoints,
            expires_at: now_secs() + 3600,
        },
    )
    .await;
    app.session
        .read_with(cx, |session, _| assert!(session.is_offline()));
    let probes = requests.load(Ordering::SeqCst);
    assert!(probes >= 1, "o login tentou a rede");

    app.player
        .update(cx, |player, cx| player.play_downloads(cx));
    until(cx, WAIT, || app.output.played_frames() > 0).await;
    app.linger(cx).await;
    assert_eq!(requests.load(Ordering::SeqCst), probes);
    assert_eq!(app.fetch.0.load(Ordering::SeqCst), 0);
    assert_eq!(app.images.load(Ordering::SeqCst), 0);
}

/// Sem rede, a cópia que há toca, mesmo abaixo da qualidade do streaming
/// (a linha dela não fica cinza: ela precisa tocar).
#[gpui_kit::test]
async fn offline_plays_a_copy_below_the_streaming_quality(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (_dir, dirs) = disk();
    {
        let (_library, store) = open_disk(&dirs.state).await;
        keep_quality(&store, 4, album(), 0, AudioQuality::High).await;
    }
    Settings {
        offline_mode: true,
        ..Settings::default()
    }
    .save(&dirs)
    .expect("ajustes");
    let (endpoints, requests) = dead_network();
    let app = launch(
        cx,
        &dirs,
        Launch {
            endpoints,
            expires_at: 1,
        },
    )
    .await;
    app.player
        .update(cx, |player, cx| player.play_downloads(cx));
    until(cx, WAIT, || app.output.played_frames() > 0).await;
    assert_eq!(requests.load(Ordering::SeqCst), 0);
}

// ------------------------------------------------------------ as linhas --

/// Sem rede, a linha sem cópia fica cinza e não toca; a baixada segue
/// normal. Online nada muda.
#[gpui_kit::test]
async fn rows_not_downloaded_are_greyed_offline(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (_dir, dirs) = disk();
    {
        let (_library, store) = open_disk(&dirs.state).await;
        keep_copy(&store, 1, album(), 0).await;
    }
    let server = account_server();
    server.on(
        "GET",
        "/v1/albums/9",
        ScriptedResponse::json(
            200,
            r#"{"id":9,"title":"Álbum Nove","artists":[{"id":8847,"name":"Artista"}],"numberOfTracks":2,"duration":400}"#,
        ),
    );
    server.on(
        "GET",
        "/v1/albums/9/tracks",
        ScriptedResponse::json(
            200,
            r#"{"limit":100,"offset":0,"totalNumberOfItems":2,"items":[{"id":1,"title":"Um","duration":200,"allowStreaming":true,"artists":[{"id":8847,"name":"Artista"}]},{"id":2,"title":"Dois","duration":200,"allowStreaming":true,"artists":[{"id":8847,"name":"Artista"}]}]}"#,
        ),
    );
    let app = launch(cx, &dirs, online(&server)).await;
    app.open(cx, Route::Album(AlbumId(9)));
    app.until_shows(cx, "album-row-1").await;
    assert!(
        !app.shows(cx, "album-row-1-unavailable"),
        "online nada fica cinza"
    );
    assert!(!app.shows(cx, "offline-banner"));

    app.session
        .update(cx, |session, cx| session.set_offline_mode(true, cx));
    app.until_shows(cx, "album-row-1-unavailable").await;
    assert!(!app.shows(cx, "album-row-0-unavailable"), "a baixada toca");
    assert!(app.shows(cx, "offline-banner"));

    // A cinza não toca no duplo clique.
    let table = app.shell.read_with(cx, |shell, cx| {
        shell.album_view().read(cx).table_for_test().clone()
    });
    table.update(cx, |table, cx| table.play_from(1, cx));
    app.linger(cx).await;
    app.player.read_with(cx, |player, _| {
        assert!(
            matches!(player.state(), PlayerState::Idle),
            "{:?}",
            player.state()
        );
    });
    // O Play da página leva só o que está guardado.
    table.update(cx, |table, cx| table.play_all(cx));
    until(cx, WAIT, || app.output.played_frames() > 0).await;
    until(cx, WAIT, || queue_ids(cx, &app.player) == vec![1]).await;
}

/// A fila também: sem rede, a linha sem cópia fica cinza.
#[gpui_kit::test]
async fn queue_rows_not_downloaded_are_greyed_offline(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (_dir, dirs) = disk();
    {
        let (_library, store) = open_disk(&dirs.state).await;
        keep_copy(&store, 1, album(), 0).await;
    }
    let server = account_server();
    let app = launch(cx, &dirs, online(&server)).await;
    app.player.update(cx, |player, cx| {
        for id in [1, 2] {
            let engine = tidalgpui_engine::Track {
                id,
                title: format!("Faixa {id}"),
                artist: "Artista".into(),
                duration_secs: 200,
                isrc: None,
                artist_ids: Vec::new(),
            };
            player.queue_engine_track(engine, true, cx);
        }
    });
    app.shell.update(cx, |shell, cx| {
        shell.queue_panel.update(cx, |panel, cx| panel.toggle(cx))
    });
    app.until_shows(cx, "queue-playing-next-1").await;
    assert!(!app.shows(cx, "queue-playing-next-1-unavailable"));
    app.session
        .update(cx, |session, cx| session.set_offline_mode(true, cx));
    app.until_shows(cx, "queue-playing-next-1-unavailable")
        .await;
    assert!(!app.shows(cx, "queue-playing-next-0-unavailable"));
}

// ----------------------------------------------------------- Downloads --

/// "Remove all downloads", confirmado, esvazia a loja, a fila e as coleções
/// mantidas.
#[gpui_kit::test]
async fn removing_all_downloads_empties_the_store_and_the_queue(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (_dir, dirs) = disk();
    {
        let (_library, store) = open_disk(&dirs.state).await;
        keep_copy(&store, 4, album(), 0).await;
        keep_copy(&store, 2, album(), 1).await;
        let seeded = store.clone();
        crate::runtime::spawn(async move {
            seeded
                .save_kept_collection(KeptCollection {
                    collection: album(),
                    title: "Álbum Nove".into(),
                    synced_ms: 1,
                })
                .await
                .expect("coleção");
            seeded
                .save_jobs(vec![DownloadJob {
                    track_id: "3".into(),
                    quality: AudioQuality::Lossless,
                    contexts: vec![CollectionSlot::new(
                        CollectionRef::new(CollectionKind::Track, "3"),
                        0,
                    )],
                    state: JobState::Waiting,
                    attempts: 0,
                    error: None,
                    next_attempt_ms: 0,
                    meta: meta(3),
                }])
                .await
                .expect("fila");
            seeded
                .set_paused(Some(PauseReason::User))
                .await
                .expect("pausa");
        })
        .await
        .expect("tarefa do runtime");
    }
    let server = account_server();
    let app = launch(cx, &dirs, online(&server)).await;
    app.open(cx, Route::Downloads);
    app.until_shows(cx, "downloads-queue-row-0").await;
    app.until_shows(cx, "downloads-row-1").await;
    app.until_shows(cx, "downloads-kept-albums-card-0").await;

    app.click(cx, "downloads-remove-all");
    app.until_shows(cx, "dialog-confirm").await;
    app.downloads.read_with(cx, |downloads, _| {
        assert_eq!(downloads.queue().len(), 1, "sem confirmar nada sai");
    });
    app.click(cx, "dialog-confirm");

    until(cx, WAIT, || {
        cx.read_entity(&app.downloads, |downloads, _| {
            downloads.saved() && downloads.downloaded().is_empty()
        })
    })
    .await;
    app.downloads.read_with(cx, |downloads, _| {
        assert!(downloads.queue().is_empty());
        assert!(downloads.kept().is_empty());
        assert_eq!(downloads.paused(), None);
    });
    app.until_shows(cx, "downloads-empty").await;
    assert!(!app.shows(cx, "downloads-queue-row-0"));

    let (_library, store) = open_disk(&dirs.state).await;
    let (entries, jobs, kept) = crate::runtime::spawn(async move {
        (
            store.list().await.expect("lista"),
            store.jobs().await.expect("fila"),
            store.kept_collections().await.expect("coleções"),
        )
    })
    .await
    .expect("tarefa do runtime");
    assert!(entries.is_empty() && jobs.is_empty() && kept.is_empty());
    let account_dir = std::fs::read_dir(dirs.state.join("offline"))
        .expect("pasta offline")
        .next()
        .expect("pasta da conta")
        .expect("entrada")
        .path();
    assert_eq!(
        std::fs::read_dir(account_dir).expect("pasta").count(),
        0,
        "nenhum arquivo fica"
    );
}

/// O interruptor da página liga o modo offline (gravado), o aviso aparece e o
/// "Go online" dele desliga.
#[gpui_kit::test]
async fn the_downloads_page_turns_offline_mode_on_and_the_banner_turns_it_off(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let (_dir, dirs) = disk();
    let server = account_server();
    let app = launch(cx, &dirs, online(&server)).await;
    app.open(cx, Route::Downloads);
    app.until_shows(cx, "downloads-offline-mode").await;
    app.until_shows(cx, "downloads-empty").await;
    app.click(cx, "downloads-offline-mode");
    app.until_shows(cx, "offline-banner").await;
    assert!(Settings::load(&dirs).offline_mode, "o modo é gravado");
    app.session
        .read_with(cx, |session, _| assert!(session.is_offline()));

    app.click(cx, "offline-go-online");
    app.until_gone(cx, "offline-banner").await;
    assert!(!Settings::load(&dirs).offline_mode);
    app.session
        .read_with(cx, |session, _| assert!(!session.is_offline()));
}

/// A capa recusada sem rede é pedida de novo quando a rede volta.
#[gpui_kit::test]
async fn covers_refused_offline_are_asked_again_online(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (_dir, dirs) = disk();
    downloaded_album(&dirs).await;
    Settings {
        offline_mode: true,
        ..Settings::default()
    }
    .save(&dirs)
    .expect("ajustes");
    let server = account_server();
    let app = launch(cx, &dirs, online(&server)).await;
    app.open(cx, Route::Downloads);
    app.until_shows(cx, "downloads-row-1").await;
    app.linger(cx).await;
    assert_eq!(app.images.load(Ordering::SeqCst), 0);

    app.click(cx, "offline-go-online");
    for _ in 0..300 {
        app.shows(cx, "downloads-page");
        if app.images.load(Ordering::SeqCst) > 0 {
            return;
        }
        cx.executor().timer(Duration::from_millis(10)).await;
    }
    panic!("a capa não foi pedida de novo");
}

// ------------------------------------------------------------- History --

fn listen(track: u64, started_ms: i64) -> NewListen {
    NewListen {
        track_id: track.to_string(),
        title: format!("Ouvida {track}"),
        artists: vec![("8847".into(), "Artista".into())],
        album_id: "9".into(),
        album_title: "Álbum Nove".into(),
        quality: Some("LOSSLESS".into()),
        duration_ms: 200_000,
        listened_ms: 200_000,
        completed: true,
        started_ms,
        ended_ms: started_ms + 200_000,
        source: ListenSource::Local,
        context: String::new(),
    }
}

/// A página mostra as escutas, a mais nova primeiro, em páginas; "Clear
/// history", confirmado, a esvazia e esvazia a tabela.
#[gpui_kit::test]
async fn clearing_history_empties_the_page(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (_dir, dirs) = disk();
    {
        let (library, _store) = open_disk(&dirs.state).await;
        crate::runtime::spawn(async move {
            for index in 0..150u64 {
                library
                    .record_listen(listen(
                        1000 + index,
                        1_790_000_000_000 + index as i64 * 600_000,
                    ))
                    .await
                    .expect("escuta");
            }
        })
        .await
        .expect("tarefa do runtime");
    }
    let server = account_server();
    let app = launch(cx, &dirs, online(&server)).await;
    app.open(cx, Route::History);
    app.until_shows(cx, "history-row-0").await;
    assert!(
        !app.shows(cx, "history-row-99"),
        "só o que está à vista é montado"
    );
    let history = app
        .shell
        .read_with(cx, |shell, _| shell.history_view().clone());
    history.read_with(cx, |history, _| {
        assert_eq!(
            history.titles().first().map(String::as_str),
            Some("Ouvida 1149")
        );
        assert_eq!(history.titles().len(), 100, "a primeira página");
    });
    // Perto do fim, a página seguinte entra.
    app.scroll_to_end(cx, Route::History);
    for _ in 0..600 {
        app.shows(cx, "shell-root");
        app.scroll_to_end(cx, Route::History);
        if history.read_with(cx, |history, _| history.titles().len() == 150) {
            break;
        }
        cx.executor().timer(Duration::from_millis(10)).await;
    }
    history.read_with(cx, |history, _| assert_eq!(history.titles().len(), 150));
    app.scroll_to(cx, Route::History, 0.);

    app.click(cx, "history-clear");
    app.until_shows(cx, "dialog-confirm").await;
    app.click(cx, "dialog-confirm");
    app.until_shows(cx, "history-empty").await;
    assert!(!app.shows(cx, "history-row-0"));
    let (library, _store) = open_disk(&dirs.state).await;
    let left = crate::runtime::spawn(async move { library.history(None, 10).await })
        .await
        .expect("tarefa do runtime")
        .expect("histórico");
    assert!(left.items.is_empty());
}

impl App_ {
    fn scroll_to(&self, cx: &mut TestAppContext, route: Route, y: f32) {
        let handle = self
            .shell
            .update(cx, |shell, _| shell.scroll_handle_for_test(&route));
        handle.set_offset(point(px(0.), px(y)));
    }

    fn scroll_to_end(&self, cx: &mut TestAppContext, route: Route) {
        let handle = self
            .shell
            .update(cx, |shell, _| shell.scroll_handle_for_test(&route));
        handle.set_offset(point(px(0.), -handle.max_offset().y));
    }
}

// ------------------------------------------------------------- os grids --

/// O grid de 200 álbuns monta só os cards à vista; rolando, os do fim entram
/// e os do começo saem.
#[gpui_kit::test]
async fn collection_grid_renders_only_visible_cards(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (_dir, dirs) = disk();
    let server = account_server();
    let items: Vec<String> = (0..200)
        .map(|index| {
            format!(
                r#"{{"item":{{"id":{},"title":"Disco {index}","artists":[{{"id":8847,"name":"Artista"}}],"numberOfTracks":10,"duration":600}}}}"#,
                5000 + index
            )
        })
        .collect();
    server.on(
        "GET",
        "/v1/users/12345678/favorites/albums",
        ScriptedResponse::json(
            200,
            &format!(
                r#"{{"limit":200,"offset":0,"totalNumberOfItems":200,"items":[{}]}}"#,
                items.join(",")
            ),
        ),
    );
    let app = launch(cx, &dirs, online(&server)).await;
    app.open(cx, Route::Collection);
    cx.update(|cx| collection::show_section(CollectionSection::Albums, cx));
    app.until_shows(cx, "collection-albums-card-0").await;

    assert!(!app.shows(cx, "collection-albums-card-199"));
    let mut count = 0;
    for index in 0..200 {
        count += usize::from(app.shows(cx, &format!("collection-albums-card-{index}")));
    }
    assert!((4..=32).contains(&count), "cards montados: {count}");

    app.shows(cx, "shell-root");
    app.scroll_to_end(cx, Route::Collection);
    app.until_shows(cx, "collection-albums-card-199").await;
    assert!(!app.shows(cx, "collection-albums-card-0"));
}

// ------------------------------------------------------ Save for Later --

/// A página lê a lista da conta, desenha o card de cada item pelo catálogo e
/// separa por abas.
#[gpui_kit::test]
async fn save_for_later_shows_the_cards_of_the_open_tab(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (_dir, dirs) = disk();
    let server = account_server();
    server.on(
        "GET",
        "/openapi/userCollectionSaveForLaters/me/relationships/items",
        ScriptedResponse::json(
            200,
            r#"{"data":[{"id":"9","type":"albums"},{"id":"7","type":"videos"},{"id":"31","type":"tracks"}]}"#,
        ),
    );
    server.on(
        "GET",
        "/v1/albums/9",
        ScriptedResponse::json(
            200,
            r#"{"id":9,"title":"Álbum Nove","artists":[{"id":8847,"name":"Artista"}],"numberOfTracks":2,"duration":400}"#,
        ),
    );
    server.on(
        "GET",
        "/v1/tracks/31",
        ScriptedResponse::json(
            200,
            r#"{"id":31,"title":"Guardada","duration":200,"artists":[{"id":8847,"name":"Artista"}]}"#,
        ),
    );
    let app = launch(cx, &dirs, online(&server)).await;
    app.open(cx, Route::SaveForLater);
    app.until_shows(cx, "save-later-card-0-title").await;
    app.until_shows(cx, "save-later-card-1-title").await;
    assert!(!app.shows(cx, "save-later-card-2"), "vídeo fica para a F8");
    app.click(cx, "save-later-tab-artists");
    app.until_shows(cx, "save-later-empty").await;
    app.click(cx, "save-later-tab-albums");
    app.until_shows(cx, "save-later-card-0-title").await;
    assert!(!app.shows(cx, "save-later-card-1"));
}

/// Sem rede e sem a lista lida, a página diz que está offline.
#[gpui_kit::test]
async fn save_for_later_offline_and_unread_shows_the_offline_blank(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (_dir, dirs) = disk();
    Settings {
        offline_mode: true,
        ..Settings::default()
    }
    .save(&dirs)
    .expect("ajustes");
    let server = account_server();
    let app = launch(cx, &dirs, online(&server)).await;
    app.open(cx, Route::SaveForLater);
    app.until_shows(cx, "offline-blank").await;
    app.until_shows(cx, "offline-blank-go-online").await;
    assert!(server.requests().is_empty());
}
