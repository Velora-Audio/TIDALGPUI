//! O login com Max (PKCE) passa a qualidade para Max, salvo escolha do
//! usuário. Janela real, rede só contra o servidor HTTP local.

use std::sync::Arc;
use std::time::Duration;

use desktop_platform::paths::AppDirs;
use desktop_platform::secrets::MemoryStore;
use gpui_kit::{Entity, TestAppContext};
use tidalgpui_model::{AudioQuality, TrackId};
use tidalgpui_tidal::test_server::{ScriptedResponse, TestServer};

use crate::player::Player;
use crate::session::tests::{
    PKCE_TOKEN, REDIRECT, USER_JSON, endpoints, local_server, new_session, until,
};
use crate::session::{AuthState, Session};
use crate::settings::Settings;
use crate::shell::Shell;
use crate::shell::tests::{open_shell_with, test_dirs, test_player};

const TRACK: u64 = 77_646_168;

struct App {
    session: Entity<Session>,
    player: Entity<Player>,
    shell: Entity<Shell>,
    dirs: AppDirs,
    _dir: tempfile::TempDir,
}

fn server() -> TestServer {
    let server = local_server();
    server.on(
        "POST",
        "/oauth2/token",
        ScriptedResponse::json(200, PKCE_TOKEN),
    );
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server
}

fn open(cx: &mut TestAppContext, server: &TestServer) -> App {
    let session = new_session(cx, Arc::new(MemoryStore::default()), endpoints(server));
    let player = test_player(cx, &session);
    let (dir, dirs) = test_dirs();
    let (_, shell) = open_shell_with(
        cx,
        session.clone(),
        player.clone(),
        Settings::default(),
        dirs.clone(),
        (1200., 800.),
    );
    App {
        session,
        player,
        shell,
        dirs,
        _dir: dir,
    }
}

async fn sign_in_max(cx: &mut TestAppContext, session: &Entity<Session>) {
    session.update(cx, |session, cx| session.sign_in_pkce(cx));
    session.update(cx, |session, cx| {
        session.submit_redirect(REDIRECT.to_string(), cx)
    });
    cx.condition(session, |session, _| {
        matches!(session.state(), AuthState::SignedIn { .. })
    })
    .await;
    cx.run_until_parked();
}

fn qualities(cx: &mut TestAppContext, app: &App) -> [AudioQuality; 3] {
    [
        app.shell
            .read_with(cx, |shell, cx| shell.settings().read(cx).tidal_quality),
        Settings::load(&app.dirs).tidal_quality,
        app.player.read_with(cx, |player, _| player.quality()),
    ]
}

#[gpui_kit::test]
async fn max_login_sets_hires_quality(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = server();
    let app = open(cx, &server);

    sign_in_max(cx, &app.session).await;

    assert_eq!(qualities(cx, &app), [AudioQuality::HiResLossless; 3]);
}

#[gpui_kit::test]
async fn manual_quality_survives_next_login(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = server();
    let app = open(cx, &server);
    sign_in_max(cx, &app.session).await;
    let settings = app.shell.read_with(cx, |shell, _| shell.settings().clone());

    // O que os Ajustes fazem quando o usuário escolhe: inclusive voltar ao
    // padrão de fábrica.
    settings.update(cx, |settings, cx| {
        settings
            .set_tidal_quality(AudioQuality::Lossless, Some(&app.dirs))
            .unwrap();
        cx.notify();
    });
    app.player.update(cx, |player, cx| {
        player.set_quality(AudioQuality::Lossless, cx)
    });
    cx.run_until_parked();
    app.session.update(cx, |session, cx| session.sign_out(cx));
    sign_in_max(cx, &app.session).await;

    assert_eq!(qualities(cx, &app), [AudioQuality::Lossless; 3]);
}

#[gpui_kit::test]
async fn playback_uses_hires_for_hires_track(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = server();
    server.on(
        "GET",
        &format!("/v1/tracks/{TRACK}"),
        ScriptedResponse::json(
            200,
            &format!(
                r#"{{"id":{TRACK},"title":"Faixa","duration":369,"allowStreaming":true,"audioQuality":"HI_RES_LOSSLESS","artists":[{{"id":8847,"name":"Artista"}}]}}"#
            ),
        ),
    );
    // O v1 recusa e o pedido cai no `trackManifests`, que leva os formatos.
    server.on(
        "GET",
        &format!("/v1/tracks/{TRACK}/playbackinfopostpaywall"),
        ScriptedResponse::json(403, r#"{"status":403,"subStatus":4033}"#),
    );
    let app = open(cx, &server);
    sign_in_max(cx, &app.session).await;

    app.player
        .update(cx, |player, cx| player.play_ids(&[TrackId(TRACK)], cx));
    let manifests = || {
        server
            .requests()
            .into_iter()
            .filter(|request| {
                request
                    .path
                    .starts_with(&format!("/openapi/trackManifests/{TRACK}"))
            })
            .map(|request| request.path)
            .collect::<Vec<_>>()
    };
    until(cx, Duration::from_secs(5), || !manifests().is_empty()).await;

    assert!(
        manifests()[0].contains("formats=FLAC_HIRES"),
        "o pedido não levou FLAC_HIRES"
    );
}
