//! A página dos bloqueados numa janela real: as duas listas com os nomes, o
//! Unblock otimista, a recusa que devolve a linha e a leitura que falha.

use std::time::Duration;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext};
use tidalgpui_tidal::test_server::{ScriptedResponse, TestServer};

use crate::router::Route;
use crate::session::tests::{USER_JSON, local_server};
use crate::settings::Settings;
use crate::shell::Shell;
use crate::shell::tests::{open_shell_with, signed_in_session, test_dirs, test_player};

const ARTISTS: &str = "/v1/users/12345678/blocks/artists";
const TRACKS: &str = "/v1/users/12345678/blocks/tracks";

fn page_of(ids: &[u64]) -> String {
    let items = ids
        .iter()
        .map(|id| format!(r#"{{"item":{{"id":{id}}}}}"#))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r#"{{"limit":100,"offset":0,"totalNumberOfItems":{},"items":[{items}]}}"#,
        ids.len()
    )
}

fn serve_account(server: &TestServer) {
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        "/v1/artists/8847",
        ScriptedResponse::json(200, r#"{"id":8847,"name":"Blocked Band"}"#),
    );
    server.on(
        "GET",
        "/v1/tracks/1",
        ScriptedResponse::json(
            200,
            r#"{"id":1,"title":"Blocked Song","duration":200,"artists":[{"id":9,"name":"Someone"}]}"#,
        ),
    );
}

/// Os pedidos de um método ao caminho exato (sem a query).
fn hits(server: &TestServer, method: &str, path: &str) -> Vec<String> {
    server
        .requests()
        .into_iter()
        .filter(|request| request.method == method && request.path.split('?').next() == Some(path))
        .map(|request| request.path)
        .collect()
}

fn shown(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> bool {
    let id = id.to_string();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
    .unwrap()
}

fn label(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> Option<String> {
    let id = id.to_string();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_string))
    })
    .unwrap()
}

fn click(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) {
    let id = id.to_string();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

/// Espera a condição, deixando a rede e a janela andarem (até 3 s).
async fn wait(cx: &mut TestAppContext, mut ready: impl FnMut(&mut TestAppContext) -> bool) {
    for _ in 0..300 {
        cx.run_until_parked();
        if ready(cx) {
            return;
        }
        cx.executor().timer(Duration::from_millis(10)).await;
    }
    panic!("condição não chegou");
}

async fn open(cx: &mut TestAppContext, server: &TestServer) -> (AnyWindowHandle, Entity<Shell>) {
    let session = signed_in_session(cx, server).await;
    let player = test_player(cx, &session);
    let (_dir, dirs) = test_dirs();
    let (window, shell) = open_shell_with(
        cx,
        session,
        player,
        Settings::default(),
        dirs,
        // Alta para a entrada dos bloqueados aparecer: ela mora na seção
        // Reprodução, a última da aba (ordem do TidalFast).
        (1200., 3600.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    cx.run_until_parked();
    click(cx, window, "settings-tab-playback");
    assert!(
        shown(cx, window, "settings-open-blocked"),
        "falta a entrada dos bloqueados nos Ajustes"
    );
    click(cx, window, "settings-open-blocked");
    router.read_with(cx, |router, _| {
        assert_eq!(router.current(), &Route::Blocked)
    });
    (window, shell)
}

#[gpui_kit::test]
async fn blocked_list_unblocks_and_restores(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    serve_account(&server);
    server.on(
        "GET",
        ARTISTS,
        ScriptedResponse::json(200, &page_of(&[8847])),
    );
    server.on("GET", TRACKS, ScriptedResponse::json(200, &page_of(&[1])));
    // O TIDAL recusa levantar o artista (com tempo de ver a linha sumida) e
    // aceita levantar a faixa.
    server.on(
        "DELETE",
        &format!("{ARTISTS}/8847"),
        ScriptedResponse::json(400, r#"{"status":400,"subStatus":400}"#)
            .with_delay(Duration::from_millis(600)),
    );
    server.on(
        "DELETE",
        &format!("{TRACKS}/1"),
        ScriptedResponse::json(200, "{}"),
    );
    let (window, shell) = open(cx, &server).await;

    wait(cx, |cx| {
        label(cx, window, "blocked-artist-8847").as_deref() == Some("Blocked Band")
            && label(cx, window, "blocked-track-1").as_deref() == Some("Blocked Song · Someone")
    })
    .await;
    // Abrir a página relê as listas (podem ter mudado em outro aparelho).
    wait(cx, |_| hits(&server, "GET", TRACKS).len() >= 2).await;

    // A linha some enquanto o pedido viaja…
    click(cx, window, "blocked-artist-8847-unblock");
    assert!(!shown(cx, window, "blocked-artist-8847"), "oculta em voo");
    assert!(shown(cx, window, "blocked-artists-empty"));
    // …e a recusa a devolve, com o aviso.
    wait(cx, |cx| shown(cx, window, "blocked-artist-8847")).await;
    shell.read_with(cx, |shell, cx| {
        assert_eq!(
            shell.toasts.read(cx).messages(),
            vec!["Couldn't unblock the artist".to_string()]
        );
    });

    // Aceito: a linha não volta.
    click(cx, window, "blocked-track-1-unblock");
    assert!(!shown(cx, window, "blocked-track-1"));
    wait(cx, |_| {
        !hits(&server, "DELETE", &format!("{TRACKS}/1")).is_empty()
    })
    .await;
    for _ in 0..20 {
        cx.run_until_parked();
        cx.executor().timer(Duration::from_millis(10)).await;
    }
    assert!(!shown(cx, window, "blocked-track-1"));
    assert!(shown(cx, window, "blocked-tracks-empty"));
    shell.read_with(cx, |shell, cx| {
        assert_eq!(shell.toasts.read(cx).messages().len(), 1);
    });
}

/// A leitura que falha diz isso e oferece tentar de novo.
#[gpui_kit::test]
async fn a_failed_block_read_offers_retry(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    serve_account(&server);
    let refused = r#"{"status":400,"subStatus":400}"#;
    // A leitura da sessão e a da abertura falham; a do Retry responde.
    server.on("GET", ARTISTS, ScriptedResponse::json(400, refused));
    server.on("GET", ARTISTS, ScriptedResponse::json(400, refused));
    server.on(
        "GET",
        ARTISTS,
        ScriptedResponse::json(200, &page_of(&[8847])),
    );
    server.on("GET", TRACKS, ScriptedResponse::json(200, &page_of(&[])));
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    wait(cx, |_| !hits(&server, "GET", ARTISTS).is_empty()).await;
    let (_dir, dirs) = test_dirs();
    let (window, shell) = open_shell_with(
        cx,
        session,
        player,
        Settings::default(),
        dirs,
        (1200., 1600.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Blocked, cx));

    wait(cx, |cx| shown(cx, window, "blocked-retry")).await;
    click(cx, window, "blocked-retry-button");
    wait(cx, |cx| shown(cx, window, "blocked-artist-8847")).await;
}
