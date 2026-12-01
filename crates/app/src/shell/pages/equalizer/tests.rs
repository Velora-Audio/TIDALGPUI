//! A página do equalizador numa janela real: bandas, presets e AutoEq por
//! modelo, persistidos por conta, com entrada a partir dos Ajustes.

use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext};
use tidalgpui_engine::EqSettings;
use tidalgpui_tidal::test_server::ScriptedResponse;

use crate::router::Route;
use crate::session::tests::{USER_JSON, local_server};
use crate::settings::Settings;
use crate::shell::Shell;
use crate::shell::tests::{open_shell_with, signed_in_session, test_dirs, test_player};

/// A conta dos testes (o `signed_in_session` entra como ela).
const ACCOUNT: &str = "12345678";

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

async fn open_equalizer(
    cx: &mut TestAppContext,
) -> (
    AnyWindowHandle,
    Entity<Shell>,
    desktop_platform::paths::AppDirs,
    tempfile::TempDir,
) {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let (dir, dirs) = test_dirs();
    let (window, shell) = open_shell_with(
        cx,
        session,
        player,
        Settings::default(),
        dirs.clone(),
        // Alta para a entrada do equalizador aparecer: ela mora na seção
        // de áudio, a última da aba Reprodução.
        (1200., 3600.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Equalizer, cx));
    cx.run_until_parked();
    (window, shell, dirs, dir)
}

#[gpui_kit::test]
async fn equalizer_page_applies_preset_and_persists(cx: &mut TestAppContext) {
    let (window, shell, dirs, _dir) = open_equalizer(cx).await;

    // As seções da página.
    assert!(shown(cx, window, "eq-section-bands"), "faltam as bandas");
    assert!(shown(cx, window, "eq-section-presets"), "faltam os presets");
    assert!(shown(cx, window, "eq-section-autoeq"), "falta o autoeq");

    // O preset entra na conta e persiste.
    click(cx, window, "eq-preset-bass-boost");
    let saved = Settings::load(&dirs).eq_of(Some(ACCOUNT));
    assert!(saved.enabled(), "o preset liga o eq");
    assert_eq!(saved.band(0), 4.5, "o grave do bass boost");

    // A banda sobe e desce em passos de 0,5 dB, e grava.
    click(cx, window, "eq-band-60-up");
    assert_eq!(
        Settings::load(&dirs).eq_of(Some(ACCOUNT)).band(0),
        5.0,
        "subiu meio dB"
    );
    click(cx, window, "eq-band-60-down");
    click(cx, window, "eq-band-60-down");
    assert_eq!(
        Settings::load(&dirs).eq_of(Some(ACCOUNT)).band(0),
        4.0,
        "desceu um dB"
    );

    // O AutoEq aplica a curva do modelo na conta.
    click(cx, window, "eq-autoeq-hd-650");
    let saved = Settings::load(&dirs).eq_of(Some(ACCOUNT));
    assert_eq!(
        saved,
        EqSettings::from_autoeq(
            tidalgpui_engine::eq::find_model("hd-650").expect("o modelo embutido existe")
        )
    );

    // Desligar grava e zera o caminho do motor (flat desligado).
    click(cx, window, "eq-enable");
    assert!(!Settings::load(&dirs).eq_of(Some(ACCOUNT)).enabled());
    shell.read_with(cx, |shell, cx| {
        assert!(!shell.player_for_test().read(cx).eq_for_test().is_active())
    });

    // A entrada a partir dos Ajustes.
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    cx.run_until_parked();
    click(cx, window, "settings-tab-playback");
    click(cx, window, "settings-open-equalizer");
    router.read_with(cx, |router, _| {
        assert_eq!(router.current(), &Route::Equalizer)
    });
}

/// No teto (±12 dB) o botão correspondente mostra `disabled` e o clique não
/// muda nada; os rótulos acessíveis vêm do catálogo (com o nome da banda).
#[gpui_kit::test]
async fn gain_buttons_disable_at_cap_with_catalog_labels(cx: &mut TestAppContext) {
    use tidalgpui_engine::eq::MAX_GAIN_DB;

    let (window, _, dirs, _dir) = open_equalizer(cx).await;

    // Sobe a banda de 60 Hz até o teto.
    for _ in 0..30 {
        click(cx, window, "eq-band-60-up");
    }
    assert_eq!(
        Settings::load(&dirs).eq_of(Some(ACCOUNT)).band(0),
        MAX_GAIN_DB,
        "segurado no teto"
    );
    let (up_disabled, up_label) = cx
        .update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let found = window.find("eq-band-60-up".to_string());
            (found.disabled(), found.label().map(str::to_string))
        })
        .unwrap();
    assert_eq!(up_disabled, Some(true), "o + mostra disabled no teto");
    assert_eq!(
        up_label.as_deref(),
        Some("Increase 60 Hz by 0.5 dB"),
        "o rótulo vem do catálogo"
    );
    // No teto, outro clique não muda nada.
    click(cx, window, "eq-band-60-up");
    assert_eq!(
        Settings::load(&dirs).eq_of(Some(ACCOUNT)).band(0),
        MAX_GAIN_DB
    );

    // Desce até o piso: o − desabilita lá.
    for _ in 0..60 {
        click(cx, window, "eq-band-60-down");
    }
    assert_eq!(
        Settings::load(&dirs).eq_of(Some(ACCOUNT)).band(0),
        -MAX_GAIN_DB,
        "segurado no piso"
    );
    let (down_disabled, down_label) = cx
        .update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let found = window.find("eq-band-60-down".to_string());
            (found.disabled(), found.label().map(str::to_string))
        })
        .unwrap();
    assert_eq!(down_disabled, Some(true), "o − mostra disabled no piso");
    assert_eq!(
        down_label.as_deref(),
        Some("Decrease 60 Hz by 0.5 dB"),
        "o rótulo vem do catálogo"
    );
}
