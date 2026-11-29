//! O perfil e o menu da conta numa janela real (rede só contra o servidor
//! local).

use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, TestAppContext};
use tidalgpui_tidal::test_server::ScriptedResponse;

use crate::router::Route;
use crate::session::tests::{USER_JSON, local_server};
use crate::settings::Settings;
use crate::shell::tests::{open_shell_with, signed_in_session, test_dirs, test_player};

const PLAYLIST_UUID: &str = "5f1d2b3c-0000-4000-8000-00000000abcd";

fn click(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) {
    let id = id.to_string();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn shown(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> bool {
    let id = id.to_string();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
    .unwrap()
}

fn text_of(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> Option<String> {
    let id = id.to_string();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_string))
    })
    .unwrap()
}

/// O perfil mostra o nome, o id da conta e as playlists da conta (a mesma
/// lista da sidebar, sem pedido novo).
#[gpui_kit::test]
async fn profile_route_renders_account(cx: &mut TestAppContext) {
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
        ScriptedResponse::json(
            200,
            &format!(
                r#"{{"limit":50,"offset":0,"totalNumberOfItems":1,"items":[{{"uuid":"{PLAYLIST_UUID}","title":"Minha Sexta","numberOfTracks":3,"duration":900,"creator":{{"id":12345678,"name":"Ada Lovelace"}}}}]}}"#
            ),
        ),
    );
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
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
    router.update(cx, |router, cx| router.open(Route::Profile, cx));
    cx.run_until_parked();

    assert!(
        text_of(cx, window, "profile-name").is_some_and(|name| name.contains("Ada")),
        "falta o nome"
    );
    assert!(
        text_of(cx, window, "profile-account-id").is_some_and(|id| id.contains("12345678")),
        "falta o id da conta"
    );
    let row = format!("profile-playlist-{PLAYLIST_UUID}");
    for _ in 0..50 {
        if shown(cx, window, &row) {
            break;
        }
        cx.background_executor
            .timer(std::time::Duration::from_millis(20))
            .await;
        cx.run_until_parked();
    }
    click(cx, window, &row);
    router.read_with(cx, |router, _| {
        assert_eq!(
            router.current(),
            &Route::Playlist(tidalgpui_model::PlaylistId(PLAYLIST_UUID.into()))
        )
    });
}

/// O menu da conta: Profile, My Activity, Settings, Manage subscription,
/// Help, Legal e Log out; Profile abre a rota.
#[gpui_kit::test]
async fn account_menu_lists_profile_items(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let (_dir, dirs) = test_dirs();
    let (window, shell) = open_shell_with(
        cx,
        session,
        player,
        Settings::default(),
        dirs,
        (1200., 900.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());

    click(cx, window, "account-avatar");
    for id in [
        "account-profile",
        "account-my-activity",
        "account-settings",
        "account-subscription",
        "account-help",
        "account-legal",
        "log-out",
    ] {
        assert!(shown(cx, window, id), "falta {id} no menu");
    }
    click(cx, window, "account-profile");
    router.read_with(cx, |router, _| {
        assert_eq!(router.current(), &Route::Profile)
    });
    assert!(!shown(cx, window, "account-profile"), "o menu fecha");
}
