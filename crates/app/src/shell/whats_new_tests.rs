//! O What's New e a checagem manual de update numa janela real. A rede é
//! só contra o servidor HTTP local do `tidal`.

use desktop_platform::paths::AppDirs;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext};
use tidalgpui_tidal::test_server::{ScriptedResponse, TestServer};

use super::tests::{open_shell_with, signed_in_session, test_dirs, test_player};
use crate::router::Route;
use crate::session::tests::{USER_JSON, local_server};
use crate::settings::Settings;
use crate::shell::Shell;

const RUNNING: &str = env!("CARGO_PKG_VERSION");
const LATEST: &str = "/releases/latest";

fn account_server() -> TestServer {
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        "/v2/home/feed/static",
        ScriptedResponse::json(200, r#"{"page":{"cursor":null},"items":[]}"#),
    );
    server
}

async fn open(
    cx: &mut TestAppContext,
    server: &TestServer,
    settings: Settings,
    dirs: &AppDirs,
) -> (AnyWindowHandle, Entity<Shell>) {
    let session = signed_in_session(cx, server).await;
    let player = test_player(cx, &session);
    open_shell_with(
        cx,
        session,
        player,
        settings,
        dirs.clone(), // Alta: o Sobre dos Ajustes fica à vista para o clique.
        (1200., 3000.),
    )
}

fn shows(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> bool {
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

async fn wait(
    cx: &mut TestAppContext,
    what: &str,
    mut ready: impl FnMut(&mut TestAppContext) -> bool,
) {
    for _ in 0..800 {
        cx.run_until_parked();
        if ready(cx) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("não chegou: {what}");
}

async fn until_label(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str, expected: &str) {
    wait(cx, &format!("{id} = {expected}"), |cx| {
        label(cx, window, id).as_deref() == Some(expected)
    })
    .await;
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

fn seen(cx: &mut TestAppContext, shell: &Entity<Shell>) -> Option<String> {
    shell.read_with(cx, |shell, cx| {
        shell.settings().read(cx).whats_new_seen.clone()
    })
}

/// Quem atualizou vê as novidades da versão que roda uma vez; fechar grava
/// a versão e a próxima abertura não mostra de novo. Instalação nova não
/// abre o diálogo (só grava a versão). Os Ajustes reabrem sob pedido.
#[gpui_kit::test]
async fn whats_new_shows_once_per_version(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = account_server();
    let (_dir, dirs) = test_dirs();
    let updated = Settings {
        whats_new_seen: Some("0.0.1".into()),
        ..Settings::default()
    };
    let (window, shell) = open(cx, &server, updated, &dirs).await;
    wait(cx, "o What's New", |cx| shows(cx, window, "whats-new-card")).await;
    assert_eq!(
        label(cx, window, "whats-new-version").as_deref(),
        Some(format!("Version {RUNNING}").as_str())
    );
    assert!(shows(cx, window, "whats-new-notes"));
    click(cx, window, "whats-new-close");
    assert!(!shows(cx, window, "whats-new-card"));
    assert_eq!(seen(cx, &shell).as_deref(), Some(RUNNING));
    assert_eq!(
        Settings::load(&dirs).whats_new_seen.as_deref(),
        Some(RUNNING)
    );

    // A mesma versão de novo: nada.
    let (again, _) = open(cx, &server, Settings::load(&dirs), &dirs).await;
    cx.run_until_parked();
    assert!(!shows(cx, again, "whats-new-card"));

    // Instalação nova: grava sem abrir; os Ajustes reabrem sob pedido.
    let (_fresh_dir, fresh_dirs) = test_dirs();
    let (fresh, fresh_shell) = open(cx, &server, Settings::default(), &fresh_dirs).await;
    cx.run_until_parked();
    assert!(!shows(cx, fresh, "whats-new-card"));
    assert_eq!(seen(cx, &fresh_shell).as_deref(), Some(RUNNING));
    fresh_shell.update(cx, |shell, cx| {
        shell
            .router()
            .clone()
            .update(cx, |router, cx| router.open(Route::Settings, cx));
    });
    cx.run_until_parked();
    click(cx, fresh, "settings-tab-about");
    click(cx, fresh, "settings-whats-new");
    assert!(shows(cx, fresh, "whats-new-card"));
}

/// A checagem só sai com o clique: falha mostra o aviso e "Retry"; versão
/// mais nova mostra o aviso com o link; a mesma versão diz que está em dia.
#[gpui_kit::test]
async fn update_check_reports_new_version(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = account_server();
    server.on("GET", LATEST, ScriptedResponse::json(500, "{}"));
    server.on(
        "GET",
        LATEST,
        ScriptedResponse::json(
            200,
            r#"{"tag_name":"v99.0.0","html_url":"https://example.invalid/releases/v99.0.0"}"#,
        ),
    );
    server.on(
        "GET",
        LATEST,
        ScriptedResponse::json(
            200,
            &format!(r#"{{"tag_name":"v{RUNNING}","html_url":"https://example.invalid/r"}}"#),
        ),
    );
    let (_dir, dirs) = test_dirs();
    let settings = Settings {
        whats_new_seen: Some(RUNNING.into()),
        update_url: Some(format!("{}{LATEST}", server.base_url())),
        ..Settings::default()
    };
    let (window, shell) = open(cx, &server, settings, &dirs).await;
    shell.update(cx, |shell, cx| {
        shell
            .router()
            .clone()
            .update(cx, |router, cx| router.open(Route::Settings, cx));
    });
    cx.run_until_parked();
    assert!(
        server.requests_to("GET", LATEST).is_empty(),
        "sem checagem automática"
    );

    click(cx, window, "settings-tab-about");
    click(cx, window, "settings-check-updates");
    until_label(cx, window, "update-status", "Couldn't check for updates.").await;
    assert!(shows(cx, window, "update-retry"));

    click(cx, window, "update-retry");
    until_label(
        cx,
        window,
        "update-status",
        "TidalGPUI 99.0.0 is available.",
    )
    .await;
    assert!(shows(cx, window, "update-open"));

    click(cx, window, "settings-check-updates");
    until_label(cx, window, "update-status", "You're up to date.").await;
    assert!(!shows(cx, window, "update-open"));
    assert_eq!(server.requests_to("GET", LATEST).len(), 3);
}
