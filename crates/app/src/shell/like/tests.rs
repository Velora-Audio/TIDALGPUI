//! Curtir e seguir numa janela real: o coração da barra, o da linha, o do
//! cabeçalho e o Follow, contra o servidor HTTP local do `tidal`.

use std::time::Duration;

use gpui_kit::test::TestWindowExt;
use std::collections::HashSet;

use gpui_kit::{AnyWindowHandle, App, AppContext, Entity, TestAppContext};
use tidalgpui_library::{FavoriteRow, FavoritesState, Library, LibraryHandle};
use tidalgpui_model as model;
use tidalgpui_model::{AudioQuality, FavoriteItem, TrackId};
use tidalgpui_tidal::test_server::{ScriptedResponse, TestServer};

use crate::favorites::Favorites;
use crate::listen_library::LIBRARY_DIR;
use crate::player::{Player, PlayerState};
use crate::router::Route;
use crate::session::Session;
use crate::session::tests::{USER_JSON, local_server, until};
use crate::shared_library;
use crate::shell::Shell;
use crate::shell::tests::{open_shell, signed_in_session, test_player};

const ADD: &str = "Add to My Collection";
const REMOVE: &str = "Remove from My Collection";
const TRACKS: &str = "/v1/users/12345678/favorites/tracks";
const ALBUMS: &str = "/v1/users/12345678/favorites/albums";
const ARTISTS: &str = "/v1/users/12345678/favorites/artists";
const REFUSAL: &str = "Couldn't update My Collection";
/// O atraso das respostas que o teste precisa ver ainda no ar.
const LATE: Duration = Duration::from_millis(300);

struct Harness {
    window: AnyWindowHandle,
    shell: Entity<Shell>,
    session: Entity<Session>,
    player: Entity<Player>,
    favorites: Entity<Favorites>,
    server: TestServer,
    /// O dir de state da conta: vive enquanto a shell (e o banco) vivem.
    _state: tempfile::TempDir,
}

fn ok() -> ScriptedResponse {
    ScriptedResponse::json(200, "{}")
}

fn refused() -> ScriptedResponse {
    ScriptedResponse::json(403, r#"{"status":403,"userMessage":"no"}"#)
}

fn track(id: u64) -> model::Track {
    model::Track {
        id: TrackId(id),
        title: "Rosewood".into(),
        version: None,
        duration_secs: 200,
        track_number: 1,
        volume_number: 1,
        explicit: false,
        ai: false,
        artists: Vec::new(),
        album: None,
        quality: None,
        streamable: true,
        isrc: None,
        date_added: None,
        added_by: None,
    }
}

/// A shell logada; `script` registra as rotas antes de a janela abrir. A
/// conta já curte a faixa 7, o álbum 1 e o artista 8847.
async fn harness(cx: &mut TestAppContext, script: impl FnOnce(&TestServer)) -> Harness {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    // A conta já curte a faixa 7, o álbum 1 e o artista 8847 — os objetos
    // inteiros, com nomes para o cache.
    server.on(
        "GET",
        TRACKS,
        ScriptedResponse::json(
            200,
            r#"{"limit":100,"offset":0,"totalNumberOfItems":1,"items":[{"item":{"id":7,"title":"Rosewood","duration":200,"allowStreaming":true,"artists":[{"id":8847,"name":"Artista"}],"album":{"id":1,"title":"Deep Cuts"}}}]}"#,
        ),
    );
    server.on(
        "GET",
        ALBUMS,
        ScriptedResponse::json(
            200,
            r#"{"limit":100,"offset":0,"totalNumberOfItems":1,"items":[{"item":{"id":1,"title":"Deep Cuts","artists":[{"id":8847,"name":"Artista"}]}}]}"#,
        ),
    );
    server.on(
        "GET",
        ARTISTS,
        ScriptedResponse::json(
            200,
            r#"{"limit":100,"offset":0,"totalNumberOfItems":1,"items":[{"item":{"id":8847,"name":"Artista"}}]}"#,
        ),
    );
    script(&server);
    let session = signed_in_session(cx, &server).await;
    let state = tempfile::tempdir().unwrap();
    let root = state.path().to_path_buf();
    cx.update(|cx| shared_library::install(session.clone(), Some(root), cx));
    let player = test_player(cx, &session);
    let (window, shell) = open_shell(cx, session.clone(), player.clone());
    let favorites = shell.read_with(cx, |shell, _| shell.favorites.clone());
    let app = Harness {
        window,
        shell,
        session,
        player,
        favorites,
        server,
        _state: state,
    };
    until(cx, Duration::from_secs(3), || {
        liked(cx, &app.favorites, FavoriteItem::Track(TrackId(7)))
    })
    .await;
    app
}

fn seed(cx: &mut TestAppContext, player: &Entity<Player>, id: u64) {
    let track = track(id);
    player.update(cx, |player, cx| {
        player.seed_for_test(
            PlayerState::Playing {
                id: track.id,
                paused: true,
                position_secs: 0.0,
                duration_secs: 200,
                actual_quality: AudioQuality::Lossless,
            },
            Some(&track),
        );
        cx.notify();
    });
    cx.run_until_parked();
}

fn liked(cx: &TestAppContext, favorites: &Entity<Favorites>, item: FavoriteItem) -> bool {
    favorites.read_with(cx, |favorites, _| favorites.is_liked(&item))
}

fn click(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn label(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) -> Option<String> {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window
            .try_find(id)
            .and_then(|element| element.label().map(str::to_string))
    })
    .unwrap()
}

async fn settled(cx: &mut TestAppContext, favorites: &Entity<Favorites>) {
    cx.condition(favorites, |favorites, _| !favorites.writing())
        .await;
}

fn toasts(cx: &TestAppContext, shell: &Entity<Shell>) -> Vec<String> {
    shell.read_with(cx, |shell, cx| shell.toasts.read(cx).messages())
}

/// Os pedidos de escrita, na ordem, como `MÉTODO caminho`.
fn writes(server: &TestServer) -> Vec<String> {
    server
        .requests()
        .into_iter()
        .filter(|request| request.method != "GET")
        .map(|request| {
            let path = request.path.split('?').next().unwrap_or_default();
            format!("{} {path}", request.method)
        })
        .collect()
}

/// O coração muda no clique, antes de o TIDAL responder.
#[gpui_kit::test]
async fn like_toggles_optimistically(cx: &mut TestAppContext) {
    let app = harness(cx, |server| {
        server.on("POST", TRACKS, ok().with_delay(LATE));
        server.on("DELETE", &format!("{TRACKS}/42"), ok().with_delay(LATE));
    })
    .await;
    seed(cx, &app.player, 42);
    let item = FavoriteItem::Track(TrackId(42));
    assert_eq!(
        label(cx, app.window, "player-like-state").as_deref(),
        Some(ADD)
    );

    click(cx, app.window, "like");
    assert!(liked(cx, &app.favorites, item.clone()));
    assert_eq!(
        label(cx, app.window, "player-like-state").as_deref(),
        Some(REMOVE)
    );
    app.favorites
        .read_with(cx, |favorites, _| assert!(favorites.writing()));
    settled(cx, &app.favorites).await;
    assert!(liked(cx, &app.favorites, item.clone()));
    let post = app
        .server
        .requests()
        .into_iter()
        .find(|request| request.method == "POST")
        .expect("o POST do favorito");
    assert!(post.body_text().contains("trackIds=42"));

    click(cx, app.window, "like");
    assert!(!liked(cx, &app.favorites, item.clone()));
    assert_eq!(
        label(cx, app.window, "player-like-state").as_deref(),
        Some(ADD)
    );
    settled(cx, &app.favorites).await;
    assert!(!liked(cx, &app.favorites, item));
    assert_eq!(
        writes(&app.server),
        [format!("POST {TRACKS}"), format!("DELETE {TRACKS}/42")]
    );
    assert!(toasts(cx, &app.shell).is_empty());
}

/// A recusa desfaz o coração e avisa.
#[gpui_kit::test]
async fn like_refusal_rolls_back_and_toasts(cx: &mut TestAppContext) {
    let app = harness(cx, |server| {
        server.on("POST", TRACKS, refused().with_delay(LATE));
        server.on("DELETE", &format!("{TRACKS}/7"), refused());
    })
    .await;
    seed(cx, &app.player, 42);
    let item = FavoriteItem::Track(TrackId(42));

    click(cx, app.window, "like");
    assert!(liked(cx, &app.favorites, item.clone()), "otimista");
    settled(cx, &app.favorites).await;
    assert!(!liked(cx, &app.favorites, item), "desfeito");
    assert_eq!(
        label(cx, app.window, "player-like-state").as_deref(),
        Some(ADD)
    );
    assert_eq!(toasts(cx, &app.shell), [REFUSAL]);

    // O mesmo ao descurtir: volta a curtida.
    seed(cx, &app.player, 7);
    click(cx, app.window, "like");
    settled(cx, &app.favorites).await;
    assert!(liked(cx, &app.favorites, FavoriteItem::Track(TrackId(7))));
}

/// A resposta atrasada de um clique velho não desfaz o clique novo.
#[gpui_kit::test]
async fn late_response_does_not_undo_user_toggle(cx: &mut TestAppContext) {
    let app = harness(cx, |server| {
        server.on("POST", TRACKS, ok().with_delay(LATE));
        server.on("POST", TRACKS, refused().with_delay(LATE));
        server.on("DELETE", &format!("{TRACKS}/42"), ok());
    })
    .await;
    seed(cx, &app.player, 42);
    let item = FavoriteItem::Track(TrackId(42));

    // Curte e descurte com o POST no ar: o sim atrasado não volta.
    click(cx, app.window, "like");
    click(cx, app.window, "like");
    assert!(!liked(cx, &app.favorites, item.clone()));
    settled(cx, &app.favorites).await;
    assert!(!liked(cx, &app.favorites, item.clone()));
    assert_eq!(
        writes(&app.server),
        [format!("POST {TRACKS}"), format!("DELETE {TRACKS}/42")],
        "uma escrita por vez, e a última vence no TIDAL"
    );

    // A recusa de um clique já desfeito pelo usuário passa calada.
    click(cx, app.window, "like");
    click(cx, app.window, "like");
    settled(cx, &app.favorites).await;
    assert!(!liked(cx, &app.favorites, item));
    assert!(toasts(cx, &app.shell).is_empty());
    assert_eq!(writes(&app.server).len(), 3, "nada a desfazer no TIDAL");
}

fn album_script(server: &TestServer) {
    server.on(
        "GET",
        "/v1/albums/1",
        ScriptedResponse::json(
            200,
            r#"{"id":1,"title":"Deep Cuts","artists":[{"id":8847,"name":"Artista"}],"numberOfTracks":2,"duration":400}"#,
        ),
    );
    server.on(
        "GET",
        "/v1/albums/1/tracks",
        ScriptedResponse::json(
            200,
            r#"{"limit":100,"offset":0,"totalNumberOfItems":2,"items":[{"id":7,"title":"Sete","duration":200},{"id":8,"title":"Oito","duration":200}]}"#,
        ),
    );
}

/// Os corações saem dos favoritos da conta: barra, linha e cabeçalho, e uma
/// escrita atualiza todos sem reler a lista.
#[gpui_kit::test]
async fn heart_state_follows_ids_cache(cx: &mut TestAppContext) {
    let app = harness(cx, |server| {
        album_script(server);
        server.on("DELETE", &format!("{TRACKS}/7"), ok());
        server.on("DELETE", "/v1/users/12345678/favorites/albums/1", ok());
    })
    .await;
    assert!(liked(
        cx,
        &app.favorites,
        FavoriteItem::Artist(model::ArtistId(8847))
    ));
    seed(cx, &app.player, 7);
    assert_eq!(
        label(cx, app.window, "player-like-state").as_deref(),
        Some(REMOVE)
    );
    seed(cx, &app.player, 8);
    assert_eq!(
        label(cx, app.window, "player-like-state").as_deref(),
        Some(ADD)
    );

    open(
        cx,
        &app,
        Route::Album(model::AlbumId(1)),
        "album-row-1-like",
    )
    .await;
    assert_eq!(
        label(cx, app.window, "album-row-0-like-state").as_deref(),
        Some(REMOVE)
    );
    assert_eq!(
        label(cx, app.window, "album-row-1-like-state").as_deref(),
        Some(ADD)
    );
    assert_eq!(
        label(cx, app.window, "album-like-state").as_deref(),
        Some(REMOVE)
    );

    click(cx, app.window, "album-like");
    settled(cx, &app.favorites).await;
    assert_eq!(
        label(cx, app.window, "album-like-state").as_deref(),
        Some(ADD)
    );
    // A barra e a linha são o mesmo estado.
    seed(cx, &app.player, 7);
    click(cx, app.window, "like");
    assert_eq!(
        label(cx, app.window, "album-row-0-like-state").as_deref(),
        Some(ADD)
    );
    settled(cx, &app.favorites).await;
    // A sincronização lê uma página de 100 por tipo (a página inicial do
    // app lê com outros limites e não entra aqui).
    let reads: Vec<String> = app
        .server
        .requests()
        .iter()
        .filter(|request| {
            request.method == "GET"
                && (request.path.starts_with(TRACKS)
                    || request.path.starts_with(ALBUMS)
                    || request.path.starts_with(ARTISTS))
                && request.path.contains("limit=100")
        })
        .map(|request| request.path.clone())
        .collect();
    assert_eq!(reads.len(), 3, "uma leitura por tipo, com nomes: {reads:?}");
}

/// O coração da linha curte sem tocar a faixa, e a barra acompanha.
#[gpui_kit::test]
async fn row_heart_toggles_without_playing(cx: &mut TestAppContext) {
    let app = harness(cx, |server| {
        artist_script(server);
        server.on("POST", TRACKS, ok());
    })
    .await;
    open(
        cx,
        &app,
        Route::Artist(model::ArtistId(8847)),
        "artist-top-row-0",
    )
    .await;
    seed(cx, &app.player, 42);
    click(cx, app.window, "artist-top-row-0-like");
    assert_eq!(
        label(cx, app.window, "artist-top-row-0-like-state").as_deref(),
        Some(REMOVE)
    );
    assert_eq!(
        label(cx, app.window, "player-like-state").as_deref(),
        Some(REMOVE)
    );
    settled(cx, &app.favorites).await;
    app.player.read_with(cx, |player, _| {
        assert_eq!(player.current_track(), Some(TrackId(42)))
    });
}

fn artist_script(server: &TestServer) {
    server.on(
        "GET",
        "/v1/artists/8847",
        ScriptedResponse::json(200, r#"{"id":8847,"name":"Artista"}"#),
    );
    server.on(
        "GET",
        "/v1/artists/8847/toptracks",
        ScriptedResponse::json(
            200,
            r#"{"limit":100,"offset":0,"totalNumberOfItems":1,"items":[{"id":42,"title":"Rosewood","duration":200}]}"#,
        ),
    );
}

/// Abre a rota e espera o elemento `id` aparecer.
async fn open(cx: &mut TestAppContext, app: &Harness, route: Route, id: &'static str) {
    let router = app.shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(route, cx));
    for _ in 0..300 {
        let found = cx
            .update_window(app.window, |_, window, cx| {
                window.render_frame(cx);
                window.try_find(id).is_some()
            })
            .unwrap();
        if found {
            return;
        }
        cx.executor().timer(Duration::from_millis(10)).await;
    }
    panic!("o elemento {id} não apareceu na janela");
}

/// Sem rede, o coração sai do cache da conta: a faixa 7 curtida de antes
/// aparece sem nenhuma resposta do TIDAL, e a leitura que falha não a tira.
#[gpui_kit::test]
async fn favorites_load_from_cache_without_network(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let state = tempfile::tempdir().unwrap();
    let library = Library::open(&state.path().join(LIBRARY_DIR), "12345678").unwrap();
    let mut sync = library.favorites_sync();
    sync.read(
        "track",
        vec![FavoriteRow {
            item: FavoriteItem::Track(TrackId(7)),
            title: "Rosewood".into(),
            subtitle: String::new(),
            cover: None,
            added_ms: 1,
        }],
    );
    sync.commit_detached();
    library.favorites().await.unwrap();
    drop(library);

    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let session = signed_in_session(cx, &server).await;
    // A rede cai depois do login: nenhuma leitura de favoritos chega.
    drop(server);
    let root = state.path().to_path_buf();
    cx.update(|cx| shared_library::install(session.clone(), Some(root), cx));
    let player = test_player(cx, &session);
    let (_window, shell) = open_shell(cx, session.clone(), player.clone());
    let favorites = shell.read_with(cx, |shell, _| shell.favorites.clone());

    until(cx, Duration::from_secs(3), || {
        liked(cx, &favorites, FavoriteItem::Track(TrackId(7)))
    })
    .await;
    cx.executor().timer(Duration::from_millis(100)).await;
    cx.run_until_parked();
    assert!(liked(cx, &favorites, FavoriteItem::Track(TrackId(7))));
    assert!(!liked(cx, &favorites, FavoriteItem::Track(TrackId(8))));
}

/// A sincronização grava nomes no cache: a faixa, o álbum e o artista que
/// a conta curte aparecem com título na leitura offline — e uma linha sem
/// nome usa a cópia guardada (loja de downloads) quando há.
#[gpui_kit::test]
async fn cached_favorites_have_names_offline(cx: &mut TestAppContext) {
    use tidalgpui_library::{Container, DownloadEntry, DownloadMeta};

    let app = harness(cx, |_| {}).await;
    until(cx, Duration::from_secs(3), || {
        app.shell.read_with(cx, |_, cx| owned_library(cx).is_some())
    })
    .await;
    // O cache da conta guarda os nomes que o TIDAL mandou.
    let mut named = None;
    until(cx, Duration::from_secs(5), || {
        let library = app
            .shell
            .read_with(cx, |_, cx| owned_library(cx))
            .expect("biblioteca aberta");
        let rows = crate::runtime::runtime()
            .block_on(library.favorites())
            .expect("leitura do cache");
        let known = matches!(rows, FavoritesState::Known(ref rows) if rows.iter().any(|row| !row.title.is_empty()));
        if known {
            named = Some(rows);
        }
        known
    })
    .await;
    let FavoritesState::Known(rows) = named.unwrap() else {
        panic!("a sincronização devia ter nomeado o cache");
    };
    let by_item = |item: &FavoriteItem| {
        rows.iter()
            .find(|row| &row.item == item)
            .unwrap_or_else(|| panic!("sem linha para {item:?}"))
            .clone()
    };
    let track = by_item(&FavoriteItem::Track(TrackId(7)));
    assert_eq!(track.title, "Rosewood");
    assert_eq!(track.subtitle, "Artista");
    let album = by_item(&FavoriteItem::Album(model::AlbumId(1)));
    assert_eq!(album.title, "Deep Cuts");
    assert_eq!(album.subtitle, "Artista");
    let artist = by_item(&FavoriteItem::Artist(model::ArtistId(8847)));
    assert_eq!(artist.title, "Artista");

    // Linha sem nome (sincronização antiga, só com ids): a cópia guardada
    // dá título, artistas e capa para a tela offline.
    let entry = DownloadEntry {
        track_id: "8".into(),
        container: Container::Flac,
        codec: "flac".into(),
        quality: AudioQuality::Lossless,
        size: 10,
        file: "abc.bin".into(),
        meta: DownloadMeta {
            title: "Oito".into(),
            artists: vec!["Artista".into()],
            artist_ids: vec!["8847".into()],
            album_id: "1".into(),
            album_title: "Deep Cuts".into(),
            cover: Some("capa-8".into()),
            duration_ms: 200_000,
            explicit: false,
            ai: false,
        },
        created_ms: 1,
    };
    let bare = FavoriteRow {
        item: FavoriteItem::Track(TrackId(8)),
        title: String::new(),
        subtitle: String::new(),
        cover: None,
        added_ms: 0,
    };
    let filled = crate::favorites::with_download_fallback(bare, Some(&entry));
    assert_eq!(filled.title, "Oito");
    assert_eq!(filled.subtitle, "Artista");
    assert_eq!(filled.cover.as_deref(), Some("capa-8"));
    // Nome do cache vence a cópia guardada.
    let kept = crate::favorites::with_download_fallback(track, Some(&entry));
    assert_eq!(kept.title, "Rosewood");
}

/// Cada escrita confirmada chega ao cache da conta; a sincronização deixou
/// nele as faixas, álbuns e artistas que a conta já tinha.
#[gpui_kit::test]
async fn confirmed_writes_reach_the_cache(cx: &mut TestAppContext) {
    let app = harness(cx, |server| {
        server.on("POST", TRACKS, ok());
        server.on("DELETE", &format!("{TRACKS}/7"), ok());
    })
    .await;
    until(cx, Duration::from_secs(3), || {
        app.shell.read_with(cx, |_, cx| owned_library(cx).is_some())
    })
    .await;
    seed(cx, &app.player, 42);
    click(cx, app.window, "like");
    settled(cx, &app.favorites).await;
    seed(cx, &app.player, 7);
    click(cx, app.window, "like");
    settled(cx, &app.favorites).await;

    let library = app
        .shell
        .read_with(cx, |_, cx| owned_library(cx))
        .expect("biblioteca aberta");
    let FavoritesState::Known(rows) = library.favorites().await.unwrap() else {
        panic!("a conta já foi sincronizada");
    };
    let items: HashSet<FavoriteItem> = rows.into_iter().map(|row| row.item).collect();
    assert_eq!(
        items,
        HashSet::from([
            FavoriteItem::Track(TrackId(42)),
            FavoriteItem::Album(model::AlbumId(1)),
            FavoriteItem::Artist(model::ArtistId(8847)),
        ])
    );
}

/// A biblioteca aberta da conta da sessão.
fn owned_library(cx: &App) -> Option<LibraryHandle> {
    shared_library::shared(cx).and_then(|owner| owner.read(cx).handle())
}

/// Sair da conta apaga o que se sabia dela, e a escrita no ar morre calada.
#[gpui_kit::test]
async fn signout_clears_favorites_state(cx: &mut TestAppContext) {
    let app = harness(cx, |server| {
        server.on("POST", TRACKS, refused().with_delay(LATE));
    })
    .await;
    seed(cx, &app.player, 42);
    click(cx, app.window, "like");

    app.session.update(cx, |session, cx| session.sign_out(cx));
    cx.run_until_parked();
    for id in [7, 42] {
        assert!(!liked(cx, &app.favorites, FavoriteItem::Track(TrackId(id))));
    }
    assert!(!liked(
        cx,
        &app.favorites,
        FavoriteItem::Album(model::AlbumId(1))
    ));
    app.favorites
        .read_with(cx, |favorites, _| assert!(!favorites.writing()));
    cx.executor().timer(LATE * 2).await;
    cx.run_until_parked();
    assert!(!liked(cx, &app.favorites, FavoriteItem::Track(TrackId(42))));
    assert!(toasts(cx, &app.shell).is_empty());
    // Sem conta não há o que curtir.
    app.favorites.update(cx, |favorites, cx| {
        favorites.toggle(FavoriteItem::Track(TrackId(42)), cx)
    });
    assert!(!liked(cx, &app.favorites, FavoriteItem::Track(TrackId(42))));
}

/// Follow no artista: o rótulo segue o estado e a recusa o devolve.
#[gpui_kit::test]
async fn follow_button_toggles_artist(cx: &mut TestAppContext) {
    let app = harness(cx, |server| {
        artist_script(server);
        server.on("DELETE", "/v1/users/12345678/favorites/artists/8847", ok());
        server.on(
            "POST",
            "/v1/users/12345678/favorites/artists",
            refused().with_delay(LATE),
        );
    })
    .await;
    open(
        cx,
        &app,
        Route::Artist(model::ArtistId(8847)),
        "artist-follow",
    )
    .await;
    let state = |cx: &mut TestAppContext| label(cx, app.window, "artist-follow-state");
    assert_eq!(state(cx).as_deref(), Some("Following"));
    click(cx, app.window, "artist-follow");
    assert_eq!(state(cx).as_deref(), Some("Follow"));
    settled(cx, &app.favorites).await;
    click(cx, app.window, "artist-follow");
    assert_eq!(state(cx).as_deref(), Some("Following"));
    settled(cx, &app.favorites).await;
    assert_eq!(state(cx).as_deref(), Some("Follow"));
    assert_eq!(toasts(cx, &app.shell), [REFUSAL]);
}

/// A playlist da própria conta não tem coração; a alheia e o mix têm, e o
/// estado deles fica no app (o `favorites/ids` não os traz).
#[gpui_kit::test]
async fn playlist_and_mix_headers_keep_state_in_app(cx: &mut TestAppContext) {
    const OWN: &str = "aaaaaaaa-1111-4222-8333-444444444444";
    const OTHER: &str = "bbbbbbbb-1111-4222-8333-444444444444";
    let playlist = |uuid: &str| {
        format!(r#"{{"uuid":"{uuid}","title":"Mixtape","numberOfTracks":0,"duration":0}}"#)
    };
    let app = harness(cx, |server| {
        server.on(
            "GET",
            "/v1/users/12345678/playlists",
            ScriptedResponse::json(
                200,
                &format!(
                    r#"{{"limit":50,"offset":0,"totalNumberOfItems":1,"items":[{}]}}"#,
                    playlist(OWN)
                ),
            ),
        );
        for uuid in [OWN, OTHER] {
            server.on(
                "GET",
                &format!("/v1/playlists/{uuid}"),
                ScriptedResponse::json(200, &playlist(uuid)),
            );
            server.on(
                "GET",
                &format!("/v1/playlists/{uuid}/items"),
                ScriptedResponse::json(
                    200,
                    r#"{"limit":100,"offset":0,"totalNumberOfItems":0,"items":[]}"#,
                ),
            );
        }
        server.on(
            "PUT",
            "/v2/my-collection/playlists/folders/add-favorites",
            ok(),
        );
        server.on(
            "GET",
            "/v1/mixes/m1/items",
            ScriptedResponse::json(
                200,
                r#"{"limit":100,"offset":0,"totalNumberOfItems":0,"items":[]}"#,
            ),
        );
        server.on("PUT", "/v2/favorites/mixes/add", refused().with_delay(LATE));
    })
    .await;
    let own = FavoriteItem::Playlist(model::PlaylistId(OWN.into()));
    until(cx, Duration::from_secs(3), || {
        liked(cx, &app.favorites, own.clone())
    })
    .await;

    let other = Route::Playlist(model::PlaylistId(OTHER.into()));
    open(cx, &app, other, "playlist-like").await;
    assert_eq!(
        label(cx, app.window, "playlist-like-state").as_deref(),
        Some(ADD)
    );
    click(cx, app.window, "playlist-like");
    settled(cx, &app.favorites).await;
    assert_eq!(
        label(cx, app.window, "playlist-like-state").as_deref(),
        Some(REMOVE)
    );

    let mine = Route::Playlist(model::PlaylistId(OWN.into()));
    open(cx, &app, mine, "playlist-hero").await;
    assert_eq!(label(cx, app.window, "playlist-like-state"), None);

    open(cx, &app, Route::Mix(model::MixId("m1".into())), "mix-like").await;
    click(cx, app.window, "mix-like");
    assert_eq!(
        label(cx, app.window, "mix-like-state").as_deref(),
        Some(REMOVE)
    );
    settled(cx, &app.favorites).await;
    assert_eq!(
        label(cx, app.window, "mix-like-state").as_deref(),
        Some(ADD)
    );
    assert_eq!(toasts(cx, &app.shell), [REFUSAL]);
}
