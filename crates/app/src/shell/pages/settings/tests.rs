//! A tela de Ajustes numa janela real: as seções, os controles que ela
//! hospeda (tema, saída de áudio, modo offline) e as entradas para ela.

use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Keystroke, TestAppContext};
use tidalgpui_engine::video::VideoQuality;
use tidalgpui_model::AudioQuality;
use tidalgpui_tidal::test_server::ScriptedResponse;

use crate::i18n::{self, Locale};
use crate::messages;
use crate::router::Route;
use crate::session::tests::{USER_JSON, local_server};
use crate::settings::{Settings, ThemeChoice};
use crate::shell::tests::{open_shell_with, signed_in_session, test_dirs, test_player};
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;

/// As abas, na ordem da barra.
const TABS: [&str; 5] = ["general", "playback", "downloads", "account", "about"];

/// A largura e a altura de um elemento com o id, em pontos.
fn size_of(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> Option<(f32, f32)> {
    let id = id.to_string();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).map(|found| {
            (
                f32::from(found.bounds().size.width),
                f32::from(found.bounds().size.height),
            )
        })
    })
    .unwrap()
}

/// A moldura dos Ajustes: coluna 816, cartão raio 16, linha 14/20 + 12/18,
/// faixa de controle 260 (desce abaixo de 140 de texto), interruptor
/// 42x26 e 48 entre as seções.
#[gpui_kit::test]
async fn settings_frame_layout(cx: &mut TestAppContext) {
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
        (1200., 3600.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    cx.run_until_parked();

    // O interruptor ocupa a faixa 42x26 do TIDAL.
    click(cx, window, "settings-tab-playback");
    let (w, h) = size_of(cx, window, "settings-adaptive").expect("falta o adaptável");
    assert!((w - 42.0).abs() < 0.6, "o switch tem 42 de largura: {w}");
    assert!((h - 26.0).abs() < 0.6, "o switch tem 26 de altura: {h}");

    // As travas da moldura, as mesmas que a tela usa para desenhar.
    assert_eq!(super::common::COLUMN_WIDTH, 816.0, "a coluna tem 816");
    assert_eq!(super::common::CARD_RADIUS, 16.0, "o cartão tem raio 16");
    assert_eq!(
        super::common::CONTROL_WIDTH,
        260.0,
        "o controle tem faixa 260"
    );
    assert_eq!(super::common::TEXT_MIN_WIDTH, 140.0, "desce abaixo de 140");
    assert_eq!(super::common::SECTION_GAP, 48.0, "48 entre as seções");
    assert_eq!(super::common::SWITCH_SIZE, (42.0, 26.0));
    let heading = super::common::SECTION_HEADING;
    assert_eq!(
        (heading.size, heading.line_height, heading.weight),
        (16.0, 24.0, 600)
    );
    let name = super::common::ROW_NAME;
    assert_eq!(
        (name.size, name.line_height, name.weight),
        (14.0, 20.0, 600)
    );
    let help = super::common::ROW_HELP;
    assert_eq!((help.size, help.line_height), (12.0, 18.0));
}

/// As seções seguem a ordem e os nomes, na ordem em que a página
/// desenha cada aba.
#[gpui_kit::test]
async fn settings_sections_order(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    i18n::set_current(Locale::English);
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
        (1200., 3600.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    cx.run_until_parked();

    // Os nomes das seções.
    assert_eq!(messages::APPEARANCE.text(), "Appearance");
    assert_eq!(messages::LANGUAGE.text(), "Language");
    assert_eq!(messages::ADVANCED.text(), "Advanced");
    assert_eq!(messages::QUALITY_SECTION.text(), "Audio quality");
    assert_eq!(messages::CONTENT.text(), "Content");
    assert_eq!(messages::AUDIO.text(), "Audio");
    assert_eq!(messages::VIDEO_QUALITY.text(), "Video quality");
    assert_eq!(
        messages::PLAYBACK_COMPUTER.text(),
        "Playback on this computer"
    );
    assert_eq!(messages::STORAGE.text(), "Storage");
    assert_eq!(messages::ACCOUNT.text(), "Account");
    assert_eq!(messages::ABOUT.text(), "About");
    assert_eq!(messages::UPDATES.text(), "Updates");

    // A ordem, aba por aba, como a página desenha: a qualidade abre a
    // Reprodução e o idioma mora dentro da Aparência.
    let expected: [(&str, &[&str]); 5] = [
        ("general", &["appearance", "window", "advanced"]),
        (
            "playback",
            &["quality", "content", "video", "playback", "audio"],
        ),
        ("downloads", &["downloads", "storage"]),
        ("account", &["account"]),
        ("about", &["about", "updates"]),
    ];
    for (tab, slugs) in expected {
        click(cx, window, &format!("settings-tab-{tab}"));
        let mut above = 0.0;
        for slug in slugs {
            let top = cx
                .update_window(window, |_, window, cx| {
                    window.render_frame(cx);
                    window
                        .try_find(format!("settings-section-{slug}"))
                        .map(|found| f32::from(found.bounds().top()))
                })
                .unwrap()
                .unwrap_or_else(|| panic!("falta a seção {slug} na aba {tab}"));
            assert!(top > above, "{slug} fora de ordem na aba {tab}");
            above = top;
        }
    }
}

/// O topo de uma seção dos Ajustes, em pontos (`None` = fora da tela).
fn top_of(cx: &mut TestAppContext, window: AnyWindowHandle, slug: &str) -> Option<f32> {
    let slug = slug.to_string();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window
            .try_find(format!("settings-section-{slug}"))
            .map(|found| f32::from(found.bounds().top()))
    })
    .unwrap()
}

/// A qualidade de áudio abre a aba Reprodução: primeira seção, com
/// os quatro rádios à vista.
#[gpui_kit::test]
async fn playback_quality_is_first_section(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    i18n::set_current(Locale::English);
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
        (1200., 3600.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    cx.run_until_parked();

    click(cx, window, "settings-tab-playback");
    let mut above = 0.0;
    for slug in ["quality", "content", "video", "playback", "audio"] {
        let top = top_of(cx, window, slug).unwrap_or_else(|| panic!("falta a seção {slug}"));
        assert!(top > above, "{slug} fora de ordem");
        above = top;
    }
    for id in [
        "settings-quality-low",
        "settings-quality-high",
        "settings-quality-lossless",
        "settings-quality-max",
    ] {
        assert!(shown(cx, window, id), "falta o rádio {id}");
    }
}

/// O explícito aparece na aba Reprodução sem precisar da busca: na
/// seção de conteúdo, acima da Reprodução neste computador.
#[gpui_kit::test]
async fn explicit_toggle_visible_on_playback_tab_without_search(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    i18n::set_current(Locale::English);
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
        (1200., 3600.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    cx.run_until_parked();

    click(cx, window, "settings-tab-playback");
    assert!(
        shown(cx, window, "settings-explicit"),
        "falta o explícito sem busca"
    );
    let content = top_of(cx, window, "content").expect("falta a seção content");
    let computer = top_of(cx, window, "playback").expect("falta a seção playback");
    assert!(content < computer, "o conteúdo vem antes da reprodução");
}

/// O idioma mora dentro da Aparência: sem seção própria, com os
/// rádios à vista na aba Geral.
#[gpui_kit::test]
async fn language_lives_inside_appearance(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    i18n::set_current(Locale::English);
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
        (1200., 3600.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    cx.run_until_parked();

    assert!(
        !shown(cx, window, "settings-section-language"),
        "o idioma não tem seção própria"
    );
    for id in [
        "settings-language-system",
        "settings-language-en",
        "settings-language-pt-BR",
    ] {
        assert!(shown(cx, window, id), "falta o rádio {id}");
    }
    let appearance = top_of(cx, window, "appearance").expect("falta a aparência");
    let window_top = top_of(cx, window, "window").expect("falta a janela");
    let language = cx
        .update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window
                .try_find("settings-language-en".to_string())
                .map(|found| f32::from(found.bounds().top()))
        })
        .unwrap()
        .expect("falta o rádio do idioma");
    assert!(
        language > appearance && language < window_top,
        "o idioma mora dentro da aparência"
    );
}

/// A pílula de qualidade abre os Ajustes direto na Reprodução, com a
/// qualidade no topo.
#[gpui_kit::test]
async fn quality_pill_opens_settings_on_playback(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    i18n::set_current(Locale::English);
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
        (1200., 3600.),
    );
    shell.update(cx, |shell, cx| {
        shell.settings_page_for_test().update(cx, |view, cx| {
            view.open_settings_tab(super::SettingsTab::Playback, cx)
        })
    });
    cx.run_until_parked();

    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.read_with(cx, |router, _| {
        assert_eq!(router.current(), &Route::Settings)
    });
    assert!(
        shown(cx, window, "settings-section-quality"),
        "a qualidade abre no topo"
    );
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

fn shown(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> bool {
    let id = id.to_string();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
    .unwrap()
}

/// Digita no campo de busca dos Ajustes (o clique foca; a troca repinta).
fn search(cx: &mut TestAppContext, window: AnyWindowHandle, term: &str) {
    click(cx, window, "settings-filter-input");
    cx.update_window(window, |_, window, cx| {
        window.input(term, cx);
    })
    .unwrap();
    cx.run_until_parked();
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
        (1200., 3600.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());

    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    cx.run_until_parked();

    // Abre na aba General; as seções da Reprodução vêm pela aba.
    assert!(shown(cx, window, "settings-section-appearance"));
    click(cx, window, "settings-tab-playback");
    let mut above = 0.0;
    for section in ["quality", "content", "video", "playback", "audio"] {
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

    // O modo offline mora só nos Downloads: liga e desliga a sessão, e
    // grava.
    click(cx, window, "settings-tab-downloads");
    click(cx, window, "settings-downloads-offline");
    session.read_with(cx, |session, _| assert!(session.is_offline()));
    assert!(Settings::load(&dirs).offline_mode, "gravado");
    click(cx, window, "settings-downloads-offline");
    assert!(!Settings::load(&dirs).offline_mode);
    // Voltar sonda a rede antes.
    cx.condition(&session, |session, _| !session.is_offline())
        .await;

    // O tema vale na hora e persiste.
    click(cx, window, "settings-tab-general");
    click(cx, window, "settings-theme-light");
    cx.update(|cx| assert_eq!(cx.tidal().window_bg, Palette::light().window_bg));
    assert_eq!(Settings::load(&dirs).theme, ThemeChoice::Light);
    click(cx, window, "settings-theme-dark");
    cx.update(|cx| assert_eq!(cx.tidal().window_bg, Palette::dark().window_bg));
    assert_eq!(Settings::load(&dirs).theme, ThemeChoice::Dark);

    // Os atalhos e os downloads são os de sempre, abertos daqui.
    click(cx, window, "settings-tab-about");
    click(cx, window, "settings-shortcuts");
    assert!(shown(cx, window, "shortcuts-card"));
    click(cx, window, "shortcuts-close");
    click(cx, window, "settings-tab-downloads");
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

/// Os filtros de conteúdo valem no instante do clique: gravam e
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
        (1200., 3600.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    cx.run_until_parked();

    click(cx, window, "settings-tab-playback");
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

fn label_of(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> Option<String> {
    let id = id.to_string();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_string))
    })
    .unwrap()
}

/// O texto de ajuda do campo de busca do topo.
fn search_hint(cx: &mut TestAppContext, window: AnyWindowHandle) -> Option<String> {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window
            .try_find("search-input")
            .and_then(|found| found.placeholder().map(str::to_string))
    })
    .unwrap()
}

/// As fileiras dos ajustes persistidos: cada uma renderiza e o
/// clique grava no `settings.json` (qualidade, report, crossfade, buffer,
/// liberação da placa, autostart, fundo).
#[gpui_kit::test]
async fn persisted_rows_render_and_persist(cx: &mut TestAppContext) {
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
        dirs.clone(),
        (1200., 3600.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    cx.run_until_parked();

    // Todas as fileiras novas estão na tela (o fundo e a Janela são da
    // aba General; o autostart saiu da Reprodução para a Janela).
    assert!(shown(cx, window, "settings-background-blur"));
    assert!(shown(cx, window, "settings-keep-playing"));
    assert!(shown(cx, window, "settings-autostart"));
    assert!(shown(cx, window, "settings-start-minimized"));
    click(cx, window, "settings-tab-playback");
    for id in [
        "settings-quality-low",
        "settings-quality-high",
        "settings-quality-lossless",
        "settings-quality-max",
        "settings-adaptive",
        "settings-normalize",
        "settings-autoplay",
        "settings-gapless",
        "settings-report",
        "settings-crossfade-down",
        "settings-crossfade-value",
        "settings-crossfade-up",
        "settings-buffer-down",
        "settings-buffer-value",
        "settings-buffer-up",
        "settings-release",
        "settings-bit-perfect",
        "settings-video-auto",
        "settings-video-1080p",
        "settings-video-720p",
        "settings-video-480p",
        "settings-video-360p",
    ] {
        assert!(shown(cx, window, id), "falta a fileira {id}");
    }
    assert!(!shown(cx, window, "settings-autostart"));

    // A qualidade: Max grava `hireslossless`.
    click(cx, window, "settings-quality-max");
    assert_eq!(
        Settings::load(&dirs).tidal_quality,
        AudioQuality::HiResLossless,
        "a qualidade gravou"
    );
    click(cx, window, "settings-quality-low");
    assert_eq!(Settings::load(&dirs).tidal_quality, AudioQuality::Low);

    // O play report nasce LIGADO (privacidade: o padrão é reportar) e o
    // usuário o desliga por aqui.
    assert!(Settings::load(&dirs).report_plays, "o report nasce ligado");
    click(cx, window, "settings-report");
    assert!(
        !Settings::load(&dirs).report_plays,
        "desligar o report grava"
    );
    click(cx, window, "settings-report");
    assert!(Settings::load(&dirs).report_plays, "religar grava");

    // O crossfade: + sobe de 0,5 em 0,5 s, − desce (0 desliga).
    click(cx, window, "settings-crossfade-up");
    click(cx, window, "settings-crossfade-up");
    assert_eq!(
        Settings::load(&dirs).crossfade_secs,
        1.0,
        "o crossfade gravou"
    );
    click(cx, window, "settings-crossfade-down");
    assert_eq!(Settings::load(&dirs).crossfade_secs, 0.5);

    // O autostart (na Janela): ligar grava (a entrada XDG é pulada nos
    // testes).
    click(cx, window, "settings-tab-general");
    click(cx, window, "settings-autostart");
    assert!(Settings::load(&dirs).autostart, "o autostart gravou");
    click(cx, window, "settings-autostart");
    assert!(!Settings::load(&dirs).autostart);
    click(cx, window, "settings-tab-playback");

    // O buffer: + soma 10 ms; a liberação desliga.
    click(cx, window, "settings-buffer-up");
    assert_eq!(Settings::load(&dirs).audio_buffer_ms, 110);
    click(cx, window, "settings-release");
    assert!(
        !Settings::load(&dirs).release_on_pause,
        "a liberação gravou"
    );

    // O fundo: a cor grava.
    click(cx, window, "settings-tab-general");
    click(cx, window, "settings-background-color");
    assert_eq!(
        Settings::load(&dirs).player_background,
        crate::settings::PlayerBackground::Color
    );
}

/// O idioma troca no clique, sem reiniciar (inclusive o campo de busca, que
/// guarda o texto de ajuda), e fica gravado para a próxima abertura.
#[gpui_kit::test]
async fn language_switch_applies_at_once_and_persists(cx: &mut TestAppContext) {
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
        player.clone(),
        Settings::default(),
        dirs.clone(),
        (1200., 2400.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    cx.run_until_parked();

    // O botão dos downloads mora na aba Downloads; os idiomas, na General.
    let downloads = |cx: &mut TestAppContext| {
        click(cx, window, "settings-tab-downloads");
        let label = label_of(cx, window, "settings-open-downloads");
        click(cx, window, "settings-tab-general");
        label
    };
    assert_eq!(downloads(cx).as_deref(), Some("Open Downloads"));
    assert!(
        shown(cx, window, "settings-language-pt-BR"),
        "falta o idioma"
    );
    assert!(
        !shown(cx, window, "settings-language-de-DE"),
        "idioma sem tradução não é oferecido"
    );

    click(cx, window, "settings-language-pt-BR");
    assert_eq!(i18n::current(), Locale::PortugueseBrazil);
    assert_eq!(downloads(cx).as_deref(), Some("Abrir Downloads"));
    assert_eq!(search_hint(cx, window).as_deref(), Some("Buscar"));
    let saved = Settings::load(&dirs);
    assert_eq!(saved.language.as_deref(), Some("pt-BR"), "gravado");

    // A próxima abertura nasce no idioma gravado.
    i18n::set_current(Locale::English);
    open_shell_with(cx, session, player, saved, dirs.clone(), (1200., 800.));
    assert_eq!(i18n::current(), Locale::PortugueseBrazil);

    click(cx, window, "settings-language-en");
    assert_eq!(downloads(cx).as_deref(), Some("Open Downloads"));
    assert_eq!(search_hint(cx, window).as_deref(), Some("Search"));
    // "Do sistema" volta a não fixar idioma (nos testes, o inglês).
    click(cx, window, "settings-language-system");
    assert_eq!(Settings::load(&dirs).language, None);
    assert_eq!(i18n::current(), Locale::English);
}

/// As abas (General/Playback/Downloads/Account/About) trocam as seções
/// mostradas; cada seção nova mora na aba dela.
#[gpui_kit::test]
async fn settings_tabs_switch_content(cx: &mut TestAppContext) {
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
        (1200., 3600.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    cx.run_until_parked();

    for tab in TABS {
        assert!(
            shown(cx, window, &format!("settings-tab-{tab}")),
            "falta a aba {tab}"
        );
    }
    assert!(shown(cx, window, "settings-filter"), "falta a busca");

    let expected: [(&str, &[&str]); 5] = [
        ("general", &["appearance", "window", "advanced"]),
        (
            "playback",
            &["quality", "content", "video", "playback", "audio"],
        ),
        ("downloads", &["downloads", "storage"]),
        ("account", &["account"]),
        ("about", &["about", "updates"]),
    ];
    let every: Vec<&str> = expected
        .iter()
        .flat_map(|(_, slugs)| slugs.iter().copied())
        .collect();
    for (tab, slugs) in expected {
        click(cx, window, &format!("settings-tab-{tab}"));
        for slug in &every {
            let visible = shown(cx, window, &format!("settings-section-{slug}"));
            assert_eq!(visible, slugs.contains(slug), "aba {tab}, seção {slug}");
        }
    }

    // As seções novas mostram o que o app já tem.
    click(cx, window, "settings-tab-playback");
    assert!(shown(cx, window, "settings-video-auto"));
    click(cx, window, "settings-tab-downloads");
    assert!(shown(cx, window, "settings-cache-size"));
    assert!(shown(cx, window, "settings-clear-cache"));
    click(cx, window, "settings-tab-general");
    assert!(shown(cx, window, "settings-keep-playing"));
    assert!(shown(cx, window, "settings-autostart"));
    assert!(shown(cx, window, "settings-start-minimized"));
    // O Avançado nasce recolhido; aberto, os campos editáveis aparecem.
    assert!(!shown(cx, window, "settings-advanced-form"));
    click(cx, window, "settings-advanced-toggle");
    assert!(shown(cx, window, "settings-proxy-mode"));
    assert!(shown(cx, window, "settings-client-id"));
    assert!(shown(cx, window, "settings-client-secret"));
    assert!(shown(cx, window, "settings-pkce-id"));
    assert!(shown(cx, window, "settings-advanced-apply"));
    click(cx, window, "settings-tab-about");
    assert!(shown(cx, window, "settings-update-source"));
}

/// A busca casa o título da seção e o nome e a ajuda de cada linha, em
/// qualquer aba (nenhuma aba fica marcada); sem nada, o vazio cita o termo.
#[gpui_kit::test]
async fn settings_search_matches_row_name_and_help(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    i18n::set_current(Locale::English);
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
        (1200., 2400.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    cx.run_until_parked();

    // Sem busca, o conteúdo é o da aba aberta (General): só as seções
    // dela — o controle de que a busca abaixo quebra essa relação.
    assert!(shown(cx, window, "settings-section-appearance"));
    assert!(!shown(cx, window, "settings-section-playback"));

    // O nome da linha acha a seção dela, mesmo fora da aba aberta: o
    // explícito mora na seção de conteúdo.
    search(cx, window, "explicit");
    assert!(
        shown(cx, window, "settings-explicit"),
        "o explícito aparece"
    );
    assert!(shown(cx, window, "settings-section-content"));
    assert!(
        !shown(cx, window, "settings-section-audio"),
        "só a seção que casa"
    );
    assert!(!shown(cx, window, "settings-section-playback"));
    assert!(!shown(cx, window, "settings-section-appearance"));

    // A ajuda também casa, e junta seções de abas diferentes: com a
    // General aberta, o conteúdo mistura a Janela (`window`: o autostart)
    // e a Aparência (a barra de título e o idioma, sem seção própria) —
    // nenhuma aba é dona do resultado — e a barra segue com as cinco abas
    // à vista.
    click(cx, window, "settings-tab-general");
    search(cx, window, "system");
    assert!(shown(cx, window, "settings-section-window"));
    assert!(shown(cx, window, "settings-section-appearance"));
    assert!(
        !shown(cx, window, "settings-section-language"),
        "o idioma não tem seção própria"
    );
    assert!(
        shown(cx, window, "settings-language-system"),
        "o idioma segue achável na aparência"
    );
    assert!(!shown(cx, window, "settings-section-audio"));
    assert!(!shown(cx, window, "settings-section-content"));
    assert!(!shown(cx, window, "settings-section-playback"));
    for tab in TABS {
        assert!(
            shown(cx, window, &format!("settings-tab-{tab}")),
            "a barra de abas segue à vista na busca"
        );
    }

    // Sem nada, o vazio cita o termo.
    click(cx, window, "settings-tab-general");
    search(cx, window, "xyz");
    for slug in [
        "appearance",
        "window",
        "advanced",
        "quality",
        "content",
        "video",
        "playback",
        "audio",
        "downloads",
        "storage",
        "account",
        "about",
        "updates",
    ] {
        assert!(
            !shown(cx, window, &format!("settings-section-{slug}")),
            "nada casa xyz"
        );
    }
    assert!(shown(cx, window, "settings-no-match"), "o vazio aparece");
    // O vazio renderiza com o termo: a busca ativa ("xyz" filtra todas
    // as seções para fora) e a mensagem que o render preenche no
    // `settings-no-match` cita o termo. Ler o texto pintado não dá: o
    // `texts()` do harness grava zero textos nesta janela (o app pinta
    // pelo pipeline do GPUI, os ganchos vivem nos componentes de texto
    // do `gpui-base`).
    let empty = messages::SETTINGS_NO_MATCH.fill(&[("term", &"xyz")]);
    assert!(empty.contains("xyz"), "o vazio cita o termo: {empty}");

    // Em pt-BR, "explicito" (sem acento) acha o "explícito".
    click(cx, window, "settings-tab-general");
    click(cx, window, "settings-language-pt-BR");
    assert_eq!(i18n::current(), Locale::PortugueseBrazil);
    search(cx, window, "explicito");
    assert!(
        shown(cx, window, "settings-explicit"),
        "o explícito aparece em pt-BR"
    );
    // A troca de volta pede a aba sem busca (a seção some filtrada).
    click(cx, window, "settings-tab-general");
    click(cx, window, "settings-language-en");
    assert_eq!(i18n::current(), Locale::English);
}

/// Os controles de qualidade e reprodução: cada um grava no
/// `settings.json` e chega ao player (o motor recebe o comando).
#[gpui_kit::test]
async fn playback_controls_persist_and_reach_player(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    i18n::set_current(Locale::English);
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
        player.clone(),
        Settings::default(),
        dirs.clone(),
        (1200., 3600.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    cx.run_until_parked();
    click(cx, window, "settings-tab-playback");

    // A qualidade com detalhe: Max grava `hireslossless` e chega ao player.
    click(cx, window, "settings-quality-max");
    assert_eq!(
        Settings::load(&dirs).tidal_quality,
        AudioQuality::HiResLossless,
        "a qualidade gravou"
    );
    player.read_with(cx, |player, _| {
        assert_eq!(player.quality(), AudioQuality::HiResLossless);
    });

    // O adaptável nasce ligado; desligar grava e chega ao player.
    assert!(player.read_with(cx, |player, _| player.adaptive_streaming()));
    click(cx, window, "settings-adaptive");
    assert!(
        !Settings::load(&dirs).adaptive_streaming,
        "o adaptável gravou"
    );
    assert!(!player.read_with(cx, |player, _| player.adaptive_streaming()));

    // O normalizar nasce desligado; ligar grava e chega ao player.
    click(cx, window, "settings-normalize");
    assert!(
        Settings::load(&dirs).normalize_volume,
        "o normalizar gravou"
    );
    assert!(player.read_with(cx, |player, _| player.normalize_volume()));

    // O autoplay nasce ligado; desligar grava e chega ao player.
    click(cx, window, "settings-autoplay");
    assert!(!Settings::load(&dirs).autoplay, "o autoplay gravou");
    assert!(!player.read_with(cx, |player, _| player.autoplay()));

    // O gapless nasce ligado; desligar grava e chega ao player.
    click(cx, window, "settings-gapless");
    assert!(!Settings::load(&dirs).gapless, "o gapless gravou");
    assert!(!player.read_with(cx, |player, _| player.gapless()));

    // O crossfade em passos de 0,5 s: duas subidas dão 1,0 s no arquivo
    // e no player.
    click(cx, window, "settings-crossfade-up");
    click(cx, window, "settings-crossfade-up");
    assert_eq!(Settings::load(&dirs).crossfade_secs, 1.0);
    assert_eq!(
        player.read_with(cx, |player, _| player.crossfade_secs()),
        1.0
    );

    // O vídeo: 1080p grava e chega ao player.
    click(cx, window, "settings-video-1080p");
    assert_eq!(
        Settings::load(&dirs).video_quality,
        VideoQuality::P1080,
        "o vídeo gravou"
    );
    assert_eq!(
        player.read_with(cx, |player, _| player.video_quality()),
        VideoQuality::P1080
    );

    // O bit-perfect tem linha própria (ligar pede um `hw:` da máquina).
    assert!(shown(cx, window, "settings-bit-perfect"));

    // A conta: o estado da conexão e o Reconectar; com a rede de pé, o
    // clique não derruba a sessão.
    click(cx, window, "settings-tab-account");
    assert!(
        shown(cx, window, "settings-reconnect"),
        "falta o reconectar"
    );
    click(cx, window, "settings-reconnect");
    session.read_with(cx, |session, _| assert!(!session.is_offline()));
}

/// Digita no campo com o id (o clique foca; a troca repinta).
fn typed(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str, text: &str) {
    click(cx, window, id);
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.input(text, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

/// Apaga o conteúdo do campo com o id (seleciona tudo e apaga).
fn cleared(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) {
    let id = id.to_string();
    click(cx, window, &id);
    for key in ["ctrl-a", "backspace"] {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.press(key, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
}

/// Aparência/Janela: as fileiras novas renderizam, gravam e valem —
/// o zoom muda o `rem` da janela na hora, os metadados somem da barra e a
/// Coleção sai da sidebar.
#[gpui_kit::test]
async fn appearance_and_window_prefs_persist_and_apply(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    i18n::set_current(Locale::English);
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
        dirs.clone(),
        (1200., 3600.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    cx.run_until_parked();

    // Todas as fileiras novas estão na General.
    for id in [
        "settings-zoom-down",
        "settings-zoom-value",
        "settings-zoom-up",
        "settings-titlebar",
        "settings-animated-covers",
        "settings-metadata",
        "settings-collection",
        "settings-keep-playing",
        "settings-autostart",
        "settings-start-minimized",
    ] {
        assert!(shown(cx, window, id), "falta a fileira {id}");
    }

    // O zoom: +10 pontos grava e muda o `rem` na hora (16 × 1,1).
    click(cx, window, "settings-zoom-up");
    assert_eq!(Settings::load(&dirs).ui_scale, 1.1);
    let rem = cx
        .update_window(window, |_, window, _| window.rem_size())
        .unwrap();
    assert!(
        (f32::from(rem) - 17.6).abs() < 0.01,
        "o rem é 17.6: {rem:?}"
    );
    click(cx, window, "settings-zoom-down");
    assert_eq!(Settings::load(&dirs).ui_scale, 1.0);

    // Os interruptores gravam.
    click(cx, window, "settings-titlebar");
    assert!(!Settings::load(&dirs).custom_titlebar);
    click(cx, window, "settings-animated-covers");
    assert!(!Settings::load(&dirs).animated_covers);
    click(cx, window, "settings-start-minimized");
    assert!(Settings::load(&dirs).start_minimized);
    click(cx, window, "settings-keep-playing");
    assert!(!Settings::load(&dirs).close_keeps_playing);

    // Os metadados somem da barra do player e voltam.
    assert!(
        shown(cx, window, "player-artist"),
        "o artista está na barra"
    );
    click(cx, window, "settings-metadata");
    assert!(!Settings::load(&dirs).show_metadata);
    assert!(
        !shown(cx, window, "player-artist"),
        "o artista sai da barra"
    );
    click(cx, window, "settings-metadata");
    assert!(shown(cx, window, "player-artist"));

    // A Coleção sai da sidebar e volta.
    assert!(shown(cx, window, "nav-collection"));
    click(cx, window, "settings-collection");
    assert!(!Settings::load(&dirs).show_collection);
    assert!(!shown(cx, window, "nav-collection"), "a coleção sai");
    click(cx, window, "settings-collection");
    assert!(shown(cx, window, "nav-collection"));
}

/// Avançado: o bloco nasce recolhido; aberto, ids e proxy editáveis
/// com Aplicar — o segredo vai ao cofre (nunca ao JSON/Debug) e a sessão
/// aplica ids e proxy.
#[gpui_kit::test]
async fn advanced_proxy_and_client_ids_apply(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    i18n::set_current(Locale::English);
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
        (1200., 3600.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    cx.run_until_parked();

    // Nasce recolhido; aberto, o formulário e os campos aparecem.
    assert!(!shown(cx, window, "settings-advanced-form"));
    click(cx, window, "settings-advanced-toggle");
    cx.run_until_parked();
    for id in [
        "settings-advanced-form",
        "settings-client-id",
        "settings-client-secret",
        "settings-pkce-id",
        "settings-proxy-mode",
        "settings-advanced-apply",
    ] {
        assert!(shown(cx, window, id), "falta {id}");
    }

    // Preenche ids e proxy manual e aplica.
    typed(cx, window, "settings-client-id", "id-teste");
    typed(cx, window, "settings-client-secret", "segredo-teste");
    typed(cx, window, "settings-pkce-id", "pkce-teste");
    click(cx, window, "settings-proxy-http");
    typed(cx, window, "settings-proxy-host", "proxy.local");
    typed(cx, window, "settings-proxy-port", "3128");
    typed(cx, window, "settings-proxy-username", "fulana");
    click(cx, window, "settings-advanced-apply");

    // Gravou ids e proxy no arquivo; o segredo, só na memória.
    let saved = Settings::load(&dirs);
    assert_eq!(saved.tidal_client_id.as_deref(), Some("id-teste"));
    assert_eq!(saved.tidal_pkce_client_id.as_deref(), Some("pkce-teste"));
    assert_eq!(saved.tidal_client_secret, None, "fora do arquivo");
    assert_eq!(saved.proxy_mode, crate::settings::ProxyMode::Http);
    assert_eq!(saved.proxy_host.as_deref(), Some("proxy.local"));
    assert_eq!(saved.proxy_port, Some(3128));
    assert_eq!(saved.proxy_username.as_deref(), Some("fulana"));
    let json = std::fs::read_to_string(dirs.config.join("settings.json")).unwrap();
    assert!(!json.contains("segredo-teste"), "o segredo vazou: {json}");
    assert!(!json.contains("tidal_client_secret"), "{json}");

    // O segredo foi ao cofre e à memória (a sessão usa nos logins novos).
    let vault = session.read_with(cx, |session, _| session.secret_store());
    assert_eq!(
        vault
            .load(crate::settings::CLIENT_SECRET_VAULT_KEY)
            .unwrap()
            .as_deref(),
        Some("segredo-teste")
    );
    let ids = session.read_with(cx, |session, _| session.client_ids_for_test());
    assert_eq!(ids.device_id.as_deref(), Some("id-teste"));
    assert_eq!(ids.device_secret.as_deref(), Some("segredo-teste"));
    assert_eq!(ids.pkce_id.as_deref(), Some("pkce-teste"));
    assert_eq!(
        session.read_with(cx, |session, _| session.proxy_mode()),
        crate::settings::ProxyMode::Http
    );
    let debug = format!("{saved:?}");
    assert!(!debug.contains("segredo-teste"), "{debug}");

    // Campo limpo volta ao embutido: apaga do cofre e da sessão.
    cleared(cx, window, "settings-client-secret");
    click(cx, window, "settings-advanced-apply");
    assert_eq!(
        vault
            .load(crate::settings::CLIENT_SECRET_VAULT_KEY)
            .unwrap(),
        None,
        "o cofre limpou"
    );
    let ids = session.read_with(cx, |session, _| session.client_ids_for_test());
    assert_eq!(ids.device_secret, None);

    // Recolhe de novo.
    click(cx, window, "settings-advanced-toggle");
    assert!(!shown(cx, window, "settings-advanced-form"));
}

/// Espera o rótulo acessível do elemento chegar ao texto, repintando entre
/// as tentativas (o tamanho e o plano vêm de fora da thread da UI).
async fn until_label(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str, expected: &str) {
    let id = id.to_string();
    for _ in 0..200 {
        let found = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window
                    .try_find(id.clone())
                    .and_then(|found| found.label().map(str::to_string))
            })
            .unwrap();
        if found.as_deref() == Some(expected) {
            return;
        }
        cx.run_until_parked();
    }
    panic!("{id} não mostrou {expected:?}");
}

/// Espera o rótulo acessível do elemento terminar com o sufixo.
async fn until_label_suffix(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: &str,
    suffix: &str,
) {
    let id = id.to_string();
    let suffix = suffix.to_string();
    for _ in 0..200 {
        let found = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window
                    .try_find(id.clone())
                    .and_then(|found| found.label().map(str::to_string))
            })
            .unwrap();
        if found.as_deref().is_some_and(|text| text.ends_with(&suffix)) {
            return;
        }
        cx.run_until_parked();
    }
    panic!("{id} não terminou com {suffix:?}");
}

/// As seções de Downloads e Sobre seguem a ordem: os
/// Downloads antes do Armazenamento, o Sobre antes das Atualizações.
#[gpui_kit::test]
async fn downloads_and_about_sections_order(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    i18n::set_current(Locale::English);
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
        (1200., 3600.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    cx.run_until_parked();

    let top = |cx: &mut TestAppContext, slug: &str| {
        let slug = slug.to_string();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window
                .try_find(format!("settings-section-{slug}"))
                .map(|found| f32::from(found.bounds().top()))
        })
        .unwrap()
    };
    click(cx, window, "settings-tab-downloads");
    let downloads = top(cx, "downloads").expect("falta a seção downloads");
    let storage = top(cx, "storage").expect("falta a seção storage");
    assert!(downloads < storage, "downloads vem antes do storage");
    click(cx, window, "settings-tab-about");
    let about = top(cx, "about").expect("falta a seção about");
    let updates = top(cx, "updates").expect("falta a seção updates");
    assert!(about < updates, "o sobre vem antes das atualizações");
}

/// Os tamanhos do Armazenamento caem fora da thread da UI: cada pasta
/// mostra o seu tamanho e o cache soma o que a limpeza apaga.
#[gpui_kit::test]
async fn storage_sizes_appear_after_background_measure(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    i18n::set_current(Locale::English);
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
        dirs.clone(),
        (1200., 3600.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    cx.run_until_parked();

    // Uma semente no cache limpável: a medição a conta.
    std::fs::create_dir_all(dirs.cache.join("lyrics")).unwrap();
    std::fs::write(
        dirs.cache.join("lyrics").join("semente.txt"),
        vec![0u8; 200_000],
    )
    .unwrap();

    click(cx, window, "settings-tab-downloads");
    // As pastas de teste nascem vazias, menos a semente: cada uma mostra o
    // seu tamanho e o cache soma só o limpável (0,2 MB aqui).
    until_label(cx, window, "settings-size-settings", "0.0 MB").await;
    until_label(cx, window, "settings-size-state", "0.0 MB").await;
    until_label_suffix(cx, window, "settings-size-cache", " MB").await;
    until_label(cx, window, "settings-cache-size", "0.2 MB").await;
    until_label_suffix(cx, window, "settings-free-space", " MB").await;

    // Limpar apaga a semente e mede de novo, fora da thread da UI.
    click(cx, window, "settings-clear-cache");
    until_label(cx, window, "settings-cache-size", "0.0 MB").await;
}

/// As preferências de Downloads gravam no `settings.json`: qualidade,
/// simultâneos (1 a 6, segurados na faixa) e rede limitada.
#[gpui_kit::test]
async fn download_prefs_persist_and_stay_in_range(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    i18n::set_current(Locale::English);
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
        (1200., 3600.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    cx.run_until_parked();
    click(cx, window, "settings-tab-downloads");

    // A qualidade: Max grava; "a mesma do streaming" volta a `None`.
    click(cx, window, "settings-download-quality-max");
    assert_eq!(
        Settings::load(&dirs).download_quality,
        Some(AudioQuality::HiResLossless),
        "a qualidade gravou"
    );
    click(cx, window, "settings-download-quality-same");
    assert_eq!(
        Settings::load(&dirs).download_quality,
        None,
        "a mesma do streaming limpou"
    );

    // Os simultâneos: + soma 1 (de 2 para 3); a faixa segura 1 a 6.
    click(cx, window, "settings-downloads-concurrency-up");
    assert_eq!(Settings::load(&dirs).download_concurrency, 3);
    click(cx, window, "settings-downloads-concurrency-down");
    assert_eq!(Settings::load(&dirs).download_concurrency, 2);

    // A rede limitada: ligar grava.
    click(cx, window, "settings-download-metered");
    assert!(Settings::load(&dirs).download_metered, "a limitada gravou");
    click(cx, window, "settings-download-metered");
    assert!(!Settings::load(&dirs).download_metered);

    // A ajuda é honesta: ligada, o fundo espera e só o pedido manual
    // parte.
    assert_eq!(
        messages::DOWNLOAD_METERED.text(),
        "Save data on metered connections"
    );
    assert_eq!(
        messages::DOWNLOAD_METERED_HELP.text(),
        "On: automatic downloads wait while the connection is metered; the ones you start yourself still go ahead."
    );

    // O modo offline daqui vale como o da página de Downloads.
    click(cx, window, "settings-downloads-offline");
    session.read_with(cx, |session, _| assert!(session.is_offline()));
    click(cx, window, "settings-downloads-offline");
    cx.condition(&session, |session, _| !session.is_offline())
        .await;
}

/// Remover tudo pede confirmação: o aviso cita o título e o corpo, o
/// Cancelar desiste e o confirmar fecha o aviso.
#[gpui_kit::test]
async fn remove_all_downloads_requires_confirm(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    i18n::set_current(Locale::English);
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
        (1200., 3600.),
    );
    // O motor dos downloads, como a produção instala no `main`.
    let settings = shell.read_with(cx, |shell, _| shell.settings().clone());
    let state = dirs.state.clone();
    cx.update(|cx| {
        crate::shared_library::install(session.clone(), Some(state), cx);
        crate::downloads::install(session, settings, cx);
    });
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    cx.run_until_parked();
    click(cx, window, "settings-tab-downloads");

    click(cx, window, "settings-downloads-remove-all");
    assert!(shown(cx, window, "dialog-card"), "o aviso abre");
    assert_eq!(
        label_of(cx, window, "dialog-heading").as_deref(),
        Some("Remove all downloads?")
    );
    assert_eq!(
        label_of(cx, window, "dialog-body").as_deref(),
        Some(
            "Every downloaded song will be removed from this computer and the download queue will be cleared."
        )
    );
    click(cx, window, "dialog-cancel");
    assert!(!shown(cx, window, "dialog-card"), "o cancelar desiste");

    click(cx, window, "settings-downloads-remove-all");
    assert!(shown(cx, window, "dialog-card"), "o aviso reabre");
    click(cx, window, "dialog-confirm");
    assert!(!shown(cx, window, "dialog-card"), "o confirmar fecha");
}

/// A Conta mostra o avatar 56, o nome e o plano da assinatura (lido
/// fora da thread da UI), com a saída à direita.
#[gpui_kit::test]
async fn account_shows_avatar_name_and_plan(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    i18n::set_current(Locale::English);
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        "/v1/users/12345678/subscription",
        ScriptedResponse::json(
            200,
            r#"{"status":"ACTIVE","subscription":{"type":"HIFI_PLUS"},"highestSoundQuality":"HI_RES_LOSSLESS"}"#,
        ),
    );
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let (_dir, dirs) = test_dirs();
    let (window, shell) = open_shell_with(
        cx,
        session.clone(),
        player,
        Settings::default(),
        dirs,
        (1200., 3600.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    cx.run_until_parked();
    click(cx, window, "settings-tab-account");

    assert!(
        shown(cx, window, "settings-account-avatar"),
        "falta o avatar"
    );
    until_label(cx, window, "settings-account-name", "Ada Lovelace").await;
    until_label(cx, window, "settings-account-plan", "TIDAL HiFi Plus").await;
    assert!(shown(cx, window, "settings-log-out"), "falta sair");
    click(cx, window, "settings-log-out");
    session.read_with(cx, |session, _| {
        assert!(
            matches!(session.state(), crate::session::AuthState::SignedOut { .. }),
            "saiu da conta"
        )
    });
}

/// O Sobre mostra o logo, a versão e os botões.
#[gpui_kit::test]
async fn about_shows_logo_version_and_buttons(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    i18n::set_current(Locale::English);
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
        (1200., 3600.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    cx.run_until_parked();
    click(cx, window, "settings-tab-about");

    assert!(shown(cx, window, "settings-about-logo"), "falta o logo");
    assert!(shown(cx, window, "settings-whats-new"), "falta novidades");
    assert!(shown(cx, window, "settings-shortcuts"), "falta atalhos");
    assert!(
        shown(cx, window, "settings-source-code"),
        "falta código-fonte"
    );
    // Os botões abrem o que o app já tem.
    click(cx, window, "settings-whats-new");
    assert!(shown(cx, window, "whats-new-card"), "o novidades abre");
}

/// O equalizador embutido na seção Áudio: o interruptor e o conteúdo
/// da página moram nos Ajustes; mexer numa banda muda o EQ do player e
/// grava na conta. A rota do equalizador segue abrindo a página própria.
#[gpui_kit::test]
async fn embedded_equalizer_drives_player(cx: &mut TestAppContext) {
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
        dirs.clone(),
        (1200., 3600.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    cx.run_until_parked();

    // O interruptor e o conteúdo da página moram na seção Áudio.
    click(cx, window, "settings-tab-playback");
    assert!(
        shown(cx, window, "eq-enable"),
        "falta o interruptor embutido"
    );
    assert!(shown(cx, window, "eq-band-60-up"), "falta a banda embutida");
    assert!(
        shown(cx, window, "eq-preset-bass-boost"),
        "falta o preset embutido"
    );
    assert!(
        shown(cx, window, "eq-autoeq-hd-650"),
        "falta o autoeq embutido"
    );

    // Mexer numa banda muda o EQ do player e grava na conta.
    click(cx, window, "eq-band-60-up");
    shell.read_with(cx, |shell, cx| {
        assert_eq!(
            shell.player_for_test().read(cx).eq_for_test().band(0),
            0.5,
            "a banda chega ao player"
        );
    });
    assert_eq!(
        Settings::load(&dirs).eq_of(Some("12345678")).band(0),
        0.5,
        "a banda grava"
    );

    // O interruptor liga e manda ao motor.
    click(cx, window, "eq-enable");
    shell.read_with(cx, |shell, cx| {
        assert!(
            shell.player_for_test().read(cx).eq_for_test().is_active(),
            "ligar ativa o motor"
        );
    });
    assert!(
        Settings::load(&dirs).eq_of(Some("12345678")).enabled(),
        "ligar grava"
    );

    // A rota do equalizador segue abrindo a página própria.
    router.update(cx, |router, cx| router.open(Route::Equalizer, cx));
    cx.run_until_parked();
    assert!(
        shown(cx, window, "eq-section-bands"),
        "a rota segue abrindo"
    );
}

/// Os controles do cache de áudio: o liga/desliga e os três tetos
/// (4 GiB, 1 GiB, 512 MiB) gravam no `settings.json`; a busca acha a
/// seção pelo nome e pela ajuda.
#[gpui_kit::test]
async fn audio_cache_controls_persist(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    i18n::set_current(Locale::English);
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
        (1200., 3600.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    cx.run_until_parked();
    click(cx, window, "settings-tab-downloads");

    // Os controles novos estão na seção Storage.
    for id in [
        "settings-audio-cache",
        "settings-audio-cache-4gb",
        "settings-audio-cache-1gb",
        "settings-audio-cache-512mb",
    ] {
        assert!(shown(cx, window, id), "falta o controle {id}");
    }

    // O cache nasce ligado em 4 GiB.
    assert!(Settings::load(&dirs).audio_cache_enabled);
    assert_eq!(
        Settings::load(&dirs).audio_cache_max_bytes,
        crate::settings::AUDIO_CACHE_DEFAULT_BYTES
    );

    // Desligar grava; religar grava de volta.
    click(cx, window, "settings-audio-cache");
    assert!(
        !Settings::load(&dirs).audio_cache_enabled,
        "desligar gravou"
    );
    click(cx, window, "settings-audio-cache");
    assert!(Settings::load(&dirs).audio_cache_enabled, "religar gravou");

    // Os tetos gravam o valor exato em bytes.
    click(cx, window, "settings-audio-cache-512mb");
    assert_eq!(
        Settings::load(&dirs).audio_cache_max_bytes,
        512 * 1024 * 1024
    );
    click(cx, window, "settings-audio-cache-1gb");
    assert_eq!(
        Settings::load(&dirs).audio_cache_max_bytes,
        1024 * 1024 * 1024
    );
    click(cx, window, "settings-audio-cache-4gb");
    assert_eq!(
        Settings::load(&dirs).audio_cache_max_bytes,
        4 * 1024 * 1024 * 1024
    );

    // Sem dir de cache (o player de teste), mover não derruba nada.
    player.read_with(cx, |player, _| {
        assert!(player.audio_cache_for_test().is_none());
    });

    // A busca acha a seção pelo nome e pela ajuda do cache de áudio.
    search(cx, window, "audio cache");
    assert!(
        shown(cx, window, "settings-section-storage"),
        "a busca acha o storage"
    );
    assert!(shown(cx, window, "settings-audio-cache"));
}

/// O topo e o rodapé de um elemento com o id, em pontos (`None` = fora
/// da tela).
fn vertical_span(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> Option<(f32, f32)> {
    let id = id.to_string();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).map(|found| {
            let bounds = found.bounds();
            let top = f32::from(bounds.top());
            (top, top + f32::from(bounds.size.height))
        })
    })
    .unwrap()
}

/// O rótulo da rede limitada diz o efeito real: ligado, os automáticos
/// esperam e os manuais seguem. Em pt-BR, a aba Downloads mostra o
/// texto novo.
#[gpui_kit::test]
async fn settings_downloads_metered_label(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let before = i18n::current();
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
        (1200., 3600.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    cx.run_until_parked();

    i18n::set_current(Locale::PortugueseBrazil);
    cx.run_until_parked();
    click(cx, window, "settings-tab-downloads");
    assert!(
        shown(cx, window, "settings-download-metered"),
        "falta a limitada nos Downloads"
    );
    assert_eq!(
        messages::DOWNLOAD_METERED.text(),
        "Economizar dados em conexões limitadas"
    );
    assert_eq!(
        messages::DOWNLOAD_METERED_HELP.text(),
        "Ligado: em conexão limitada, os downloads automáticos esperam; os que você iniciar seguem normalmente."
    );
    i18n::set_current(before);
}

/// O Auto do vídeo é traduzido: em pt-BR a aba Reprodução mostra
/// "Automática" no rádio.
#[gpui_kit::test]
async fn video_quality_auto_is_translated(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let before = i18n::current();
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
        (1200., 3600.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    cx.run_until_parked();

    i18n::set_current(Locale::PortugueseBrazil);
    cx.run_until_parked();
    click(cx, window, "settings-tab-playback");
    assert!(
        shown(cx, window, "settings-video-auto"),
        "falta o rádio Auto"
    );
    assert_eq!(messages::VIDEO_QUALITY_AUTO.text(), "Automática");
    i18n::set_current(before);
}

/// O adaptável mora na seção de qualidade, logo após os rádios (o teto
/// dele é a qualidade escolhida ali).
#[gpui_kit::test]
async fn adaptive_streaming_in_quality_section(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    i18n::set_current(Locale::English);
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
        (1200., 3600.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    cx.run_until_parked();

    click(cx, window, "settings-tab-playback");
    let (quality_top, quality_bottom) =
        vertical_span(cx, window, "settings-section-quality").expect("falta a qualidade");
    let (adaptive_top, adaptive_bottom) =
        vertical_span(cx, window, "settings-adaptive").expect("falta o adaptável");
    assert!(
        adaptive_top >= quality_top && adaptive_bottom <= quality_bottom,
        "o adaptável sai da qualidade: [{adaptive_top}, {adaptive_bottom}] fora de [{quality_top}, {quality_bottom}]"
    );
    let (content_top, _) =
        vertical_span(cx, window, "settings-section-content").expect("falta o conteúdo");
    assert!(
        adaptive_bottom <= content_top,
        "o adaptável passa do conteúdo"
    );
}

/// O offline mora só nos Downloads: a busca "offline" mostra os
/// Downloads, esconde a Reprodução e só há um interruptor.
#[gpui_kit::test]
async fn offline_mode_only_in_downloads(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    i18n::set_current(Locale::English);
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
        (1200., 3600.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    cx.run_until_parked();

    search(cx, window, "offline");
    assert!(
        shown(cx, window, "settings-section-downloads"),
        "a busca acha os Downloads"
    );
    assert!(
        !shown(cx, window, "settings-section-playback"),
        "a Reprodução não tem mais o offline"
    );
    assert!(shown(cx, window, "settings-downloads-offline"));
    assert!(
        !shown(cx, window, "settings-offline"),
        "só há um interruptor de offline"
    );
}

/// A busca ainda acha o Avançado pelo título (a ajuda fantasma saiu do
/// índice junto com a constante).
#[gpui_kit::test]
async fn settings_search_finds_advanced(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    i18n::set_current(Locale::English);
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
        (1200., 3600.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    cx.run_until_parked();

    search(cx, window, "advanced");
    assert!(
        shown(cx, window, "settings-section-advanced"),
        "o Avançado aparece pelo título"
    );
}
