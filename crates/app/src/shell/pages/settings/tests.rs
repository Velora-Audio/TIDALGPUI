//! A tela de Ajustes numa janela real: as seções, os controles que ela
//! hospeda (tema, saída de áudio, modo offline) e as entradas para ela.

use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Keystroke, TestAppContext};
use tidalgpui_tidal::test_server::ScriptedResponse;

use crate::router::Route;
use crate::session::tests::{USER_JSON, local_server};
use crate::settings::{Settings, ThemeChoice};
use crate::shell::tests::{open_shell_with, signed_in_session, test_dirs, test_player};
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;

/// As seções, na ordem em que aparecem.
const SECTIONS: [&str; 7] = [
    "account",
    "playback",
    "audio",
    "appearance",
    "language",
    "storage",
    "about",
];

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

#[gpui_kit::test]
async fn settings_route_renders_sections(cx: &mut TestAppContext) {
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
        session.clone(),
        player,
        Settings::default(),
        dirs.clone(),
        (1200., 2400.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());

    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    cx.run_until_parked();

    let mut above = 0.0;
    for section in SECTIONS {
        let id = format!("settings-section-{section}");
        let top = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window
                    .try_find(id.clone())
                    .map(|found| f32::from(found.bounds().top()))
            })
            .unwrap()
            .unwrap_or_else(|| panic!("falta a seção {section}"));
        assert!(top > above, "{section} fora de ordem");
        above = top;
    }

    // A saída de áudio: a mesma lista do popover da barra.
    assert!(shown(cx, window, "settings-output-default"));
    assert!(shown(cx, window, "settings-output-status"));

    // O modo offline liga e desliga a sessão, e grava.
    click(cx, window, "settings-offline");
    session.read_with(cx, |session, _| assert!(session.is_offline()));
    assert!(Settings::load(&dirs).offline_mode, "gravado");
    click(cx, window, "settings-offline");
    assert!(!Settings::load(&dirs).offline_mode);
    // Voltar sonda a rede antes.
    cx.condition(&session, |session, _| !session.is_offline())
        .await;

    // O tema vale na hora e persiste.
    click(cx, window, "settings-theme-light");
    cx.update(|cx| assert_eq!(cx.tidal().window_bg, Palette::light().window_bg));
    assert_eq!(Settings::load(&dirs).theme, ThemeChoice::Light);
    click(cx, window, "settings-theme-dark");
    cx.update(|cx| assert_eq!(cx.tidal().window_bg, Palette::dark().window_bg));
    assert_eq!(Settings::load(&dirs).theme, ThemeChoice::Dark);

    // Os atalhos e os downloads são os de sempre, abertos daqui.
    click(cx, window, "settings-shortcuts");
    assert!(shown(cx, window, "shortcuts-card"));
    click(cx, window, "shortcuts-close");
    click(cx, window, "settings-open-downloads");
    router.read_with(cx, |router, _| {
        assert_eq!(router.current(), &Route::Downloads)
    });

    // O menu da conta e o Ctrl+, levam aos Ajustes.
    click(cx, window, "account-avatar");
    click(cx, window, "account-settings");
    router.read_with(cx, |router, _| {
        assert_eq!(router.current(), &Route::Settings)
    });
    assert!(!shown(cx, window, "account-settings"), "o menu fecha");
    router.update(cx, |router, cx| router.open(Route::Home, cx));
    cx.run_until_parked();
    cx.dispatch_keystroke(window, Keystroke::parse("ctrl-,").unwrap());
    cx.run_until_parked();
    router.read_with(cx, |router, _| {
        assert_eq!(router.current(), &Route::Settings)
    });
}

/// A janela abre no tema gravado.
#[gpui_kit::test]
async fn saved_theme_applies_on_open(cx: &mut TestAppContext) {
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
    let saved = Settings {
        theme: ThemeChoice::Light,
        ..Settings::default()
    };
    open_shell_with(cx, session, player, saved, dirs, (1200., 800.));
    cx.update(|cx| assert_eq!(cx.tidal().window_bg, Palette::light().window_bg));
    cx.update(|cx| assert!(!gpui_kit::component::ActiveTheme::theme(cx).mode.is_dark()));
}

/// (regra 14) Os filtros de conteúdo valem no instante do clique: gravam e
/// chegam ao player.
#[gpui_kit::test]
async fn content_switches_apply_at_once(cx: &mut TestAppContext) {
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
        player.clone(),
        Settings::default(),
        dirs.clone(),
        (1200., 2400.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    cx.run_until_parked();

    assert!(shown(cx, window, "settings-explicit"), "falta o explícito");
    click(cx, window, "settings-explicit");
    player.read_with(cx, |player, _| {
        assert!(!player.content_filter().explicit);
        assert!(player.content_filter().ai);
    });
    assert!(!Settings::load(&dirs).allow_explicit, "gravado");
    click(cx, window, "settings-ai");
    player.read_with(cx, |player, _| assert!(!player.content_filter().ai));
    assert!(!Settings::load(&dirs).allow_ai, "gravado");
    click(cx, window, "settings-explicit");
    player.read_with(cx, |player, _| assert!(player.content_filter().explicit));
    assert!(Settings::load(&dirs).allow_explicit);
}
