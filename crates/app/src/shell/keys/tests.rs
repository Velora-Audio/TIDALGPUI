//! Os atalhos e o título numa janela real: teclas de verdade passando pelo
//! mapa de teclas e pelos contextos do GPUI.

use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::time::Duration;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext, VisualTestContext};
use tidalgpui_engine::RepeatMode;
use tidalgpui_model as model;
use tidalgpui_model::{AudioQuality, TrackId};

use crate::player::{Player, PlayerState};
use crate::router::Route;
use crate::session::tests::{USER_JSON, local_server};
use crate::shell::Shell;
use crate::shell::player_bar::tests::{
    FakeFetch, TRACK, fixture_path, pacing_factory, serve_track, signed_in_player,
};
use crate::shell::tests::{open_shell, signed_in_session, test_player};
use tidalgpui_tidal::test_server::{ScriptedResponse, TestServer};

const DURATION: u32 = 200;

struct Harness {
    window: AnyWindowHandle,
    shell: Entity<Shell>,
    player: Entity<Player>,
    _server: TestServer,
}

/// A shell logada sobre um player sem motor tocando.
async fn harness(cx: &mut TestAppContext) -> Harness {
    cx.executor().allow_parking();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "POST",
        "/v1/users/12345678/favorites/tracks",
        ScriptedResponse::json(200, "{}"),
    );
    server.on(
        "DELETE",
        "/v1/users/12345678/favorites/tracks/42",
        ScriptedResponse::json(200, "{}"),
    );
    let session = signed_in_session(cx, &server).await;
    let player = test_player(cx, &session);
    let (window, shell) = open_shell(cx, session, player.clone());
    cx.run_until_parked();
    Harness {
        window,
        shell,
        player,
        _server: server,
    }
}

fn track(artist: &str) -> model::Track {
    let artists = (!artist.is_empty()).then(|| model::ArtistRef {
        id: model::ArtistId(1),
        name: artist.into(),
        picture: None,
    });
    model::Track {
        id: TrackId(42),
        title: "Rosewood".into(),
        version: None,
        duration_secs: DURATION,
        track_number: 1,
        volume_number: 1,
        explicit: false,
        ai: false,
        artists: artists.into_iter().collect(),
        album: None,
        quality: None,
        streamable: true,
        isrc: None,
        date_added: None,
        added_by: None,
    }
}

/// Põe o player tocando (ou pausado) a faixa semeada e avisa os
/// observadores.
fn seed(cx: &mut TestAppContext, player: &Entity<Player>, artist: &str, paused: bool) {
    let track = track(artist);
    player.update(cx, |player, cx| {
        player.seed_for_test(
            PlayerState::Playing {
                id: track.id,
                paused,
                position_secs: 30.0,
                duration_secs: DURATION,
                actual_quality: AudioQuality::Lossless,
            },
            Some(&track),
        );
        cx.notify();
    });
    cx.run_until_parked();
}

fn press(cx: &mut TestAppContext, window: AnyWindowHandle, key: &str) {
    cx.update_window(window, |_, window, cx| window.press(key, cx))
        .unwrap();
    cx.run_until_parked();
}

fn title(cx: &mut TestAppContext, window: AnyWindowHandle) -> Option<String> {
    VisualTestContext::from_window(window, cx).window_title()
}

fn visible(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) -> bool {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
    .unwrap()
}

/// Tocando, a janela se chama "Artista - Título" (a compacta também); sem o
/// artista, o título vem antes do nome do app.
#[gpui_kit::test]
async fn title_follows_playing_track(cx: &mut TestAppContext) {
    let app = harness(cx).await;
    seed(cx, &app.player, "Bonobo", false);
    assert_eq!(title(cx, app.window).as_deref(), Some("Bonobo - Rosewood"));

    cx.update_window(app.window, |_, window, cx| {
        app.shell
            .update(cx, |shell, cx| shell.set_compact(true, window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    let compact = cx.update(|cx| cx.windows()[0]);
    assert_ne!(compact, app.window);
    assert_eq!(
        title(cx, compact).as_deref(),
        Some("Bonobo - Rosewood"),
        "a compacta nasce com o título"
    );

    seed(cx, &app.player, "", false);
    assert_eq!(title(cx, compact).as_deref(), Some("Rosewood - TidalGPUI"));
}

/// A regra do TidalFast: só quem está TOCANDO dá nome à janela — pausar ou
/// parar devolve "TidalGPUI".
#[gpui_kit::test]
async fn title_resets_when_paused(cx: &mut TestAppContext) {
    let app = harness(cx).await;
    seed(cx, &app.player, "Bonobo", false);
    assert_eq!(title(cx, app.window).as_deref(), Some("Bonobo - Rosewood"));

    seed(cx, &app.player, "Bonobo", true);
    assert_eq!(title(cx, app.window).as_deref(), Some("TidalGPUI"));

    seed(cx, &app.player, "Bonobo", false);
    app.player.update(cx, |player, cx| {
        player.seed_for_test(PlayerState::Idle, None);
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(title(cx, app.window).as_deref(), Some("TidalGPUI"));
}

/// Space pausa e retoma a faixa que o motor está tocando.
#[gpui_kit::test]
async fn space_toggles_play(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    serve_track(&server, "HIGH");
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    let (session, player) = signed_in_player(
        cx,
        &server,
        Box::new(pacing_factory()),
        Arc::new(FakeFetch {
            bytes,
            calls: AtomicUsize::new(0),
        }),
    )
    .await;
    let (window, _shell) = open_shell(cx, session, player.clone());
    player.update(cx, |player, cx| player.play_ids(&[TrackId(TRACK)], cx));
    cx.condition(&player, |player, _| player.is_playing()).await;

    press(cx, window, "space");
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { paused: true, .. })
    })
    .await;

    press(cx, window, "space");
    cx.condition(&player, |player, _| player.is_playing()).await;

    // Com o foco num botão (o de play, depois do clique), Space continua a
    // alternar uma vez só: o clique de teclado do botão não soma outra.
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click("play-toggle", cx);
    })
    .unwrap();
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { paused: true, .. })
    })
    .await;
    press(cx, window, "space");
    cx.condition(&player, |player, _| player.is_playing()).await;
    cx.executor().timer(Duration::from_millis(300)).await;
    player.read_with(cx, |player, _| {
        assert!(player.is_playing(), "um toque, um toggle")
    });
}

#[gpui_kit::test]
async fn ctrl_up_changes_volume_by_five(cx: &mut TestAppContext) {
    let app = harness(cx).await;
    app.player.update(cx, |player, cx| player.volume(0.5, cx));
    let level = |cx: &mut TestAppContext| {
        app.player
            .read_with(cx, |player, _| (player.volume_level() * 100.0).round())
    };

    press(cx, app.window, "ctrl-up");
    assert_eq!(level(cx), 55.0);
    press(cx, app.window, "ctrl-down");
    press(cx, app.window, "ctrl-down");
    assert_eq!(level(cx), 45.0);

    app.player.update(cx, |player, cx| player.volume(0.98, cx));
    press(cx, app.window, "ctrl-up");
    assert_eq!(level(cx), 100.0, "o teto");
}

/// M zera o volume e devolve o de antes.
#[gpui_kit::test]
async fn m_mutes_and_restores(cx: &mut TestAppContext) {
    let app = harness(cx).await;
    app.player.update(cx, |player, cx| player.volume(0.7, cx));
    press(cx, app.window, "m");
    app.player
        .read_with(cx, |player, _| assert_eq!(player.volume_level(), 0.0));
    press(cx, app.window, "m");
    app.player
        .read_with(cx, |player, _| assert_eq!(player.volume_level(), 0.7));
}

#[gpui_kit::test]
async fn shift_right_seeks_ten_seconds(cx: &mut TestAppContext) {
    let app = harness(cx).await;
    seed(cx, &app.player, "Bonobo", true);
    let mark = |cx: &mut TestAppContext| app.player.read_with(cx, |player, _| player.seek_mark());
    let (before, _) = mark(cx);

    press(cx, app.window, "shift-right");
    assert_eq!(mark(cx), (before + 1, 40.0));
    // Dois toques seguidos somam, sem esperar o motor.
    press(cx, app.window, "shift-right");
    assert_eq!(mark(cx), (before + 2, 50.0));
    press(cx, app.window, "shift-left");
    assert_eq!(mark(cx), (before + 3, 40.0));

    for _ in 0..5 {
        press(cx, app.window, "shift-left");
    }
    assert_eq!(mark(cx).1, 0.0, "não passa do começo");
}

#[gpui_kit::test]
async fn keys_switch_modes_panels_and_pages(cx: &mut TestAppContext) {
    let app = harness(cx).await;
    press(cx, app.window, "s");
    press(cx, app.window, "r");
    app.player.read_with(cx, |player, _| {
        assert!(player.shuffle());
        assert_eq!(player.repeat(), RepeatMode::Context);
    });

    press(cx, app.window, "q");
    assert!(visible(cx, app.window, "queue-panel"));
    press(cx, app.window, "q");
    assert!(!visible(cx, app.window, "queue-panel"));

    seed(cx, &app.player, "Bonobo", true);
    press(cx, app.window, "l");
    app.player
        .read_with(cx, |player, _| assert!(player.now_playing_open()));
    press(cx, app.window, "escape");
    app.player
        .read_with(cx, |player, _| assert!(!player.now_playing_open()));

    let router = app.shell.read_with(cx, |shell, _| shell.router().clone());
    press(cx, app.window, "ctrl-l");
    router.read_with(cx, |router, _| {
        assert_eq!(router.current(), &Route::LikedSongs)
    });
    press(cx, app.window, "ctrl-h");
    router.read_with(cx, |router, _| assert_eq!(router.current(), &Route::Home));
}

/// `?` abre o cartão de atalhos; Escape fecha.
#[gpui_kit::test]
async fn question_mark_opens_shortcuts_card(cx: &mut TestAppContext) {
    let app = harness(cx).await;
    assert!(!visible(cx, app.window, "shortcuts-card"));
    press(cx, app.window, "?");
    assert!(visible(cx, app.window, "shortcuts-card"));
    press(cx, app.window, "escape");
    assert!(!visible(cx, app.window, "shortcuts-card"));

    press(cx, app.window, "ctrl-/");
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("shortcuts-close", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(!visible(cx, app.window, "shortcuts-card"));
}

/// Review Focus 3: com o campo de busca focado, Space e as letras são do
/// campo, e as setas movem o cursor em vez de mexer no player.
#[gpui_kit::test]
async fn keys_ignored_while_text_focused(cx: &mut TestAppContext) {
    let app = harness(cx).await;
    app.player.update(cx, |player, cx| player.volume(0.5, cx));
    seed(cx, &app.player, "Bonobo", true);
    let mark = app.player.read_with(cx, |player, _| player.seek_mark());

    // `/` foca a busca sem escrever a barra nela.
    press(cx, app.window, "/");
    for key in [
        "a",
        "space",
        "m",
        "s",
        "r",
        "q",
        "l",
        "/",
        "?",
        "shift-right",
        "shift-left",
        "ctrl-up",
        "ctrl-right",
    ] {
        press(cx, app.window, key);
    }
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("search-input").value(), Some("a msrql/?"));
    })
    .unwrap();
    app.player.read_with(cx, |player, _| {
        assert_eq!(player.volume_level(), 0.5);
        assert_eq!(player.seek_mark(), mark);
        assert!(!player.shuffle());
        assert_eq!(player.repeat(), RepeatMode::Off);
        assert!(!player.now_playing_open());
    });
    assert!(!visible(cx, app.window, "queue-panel"));
    assert!(!visible(cx, app.window, "shortcuts-card"));

    // Clicar fora devolve o teclado ao app.
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.click("page-column", cx);
    })
    .unwrap();
    press(cx, app.window, "m");
    app.player
        .read_with(cx, |player, _| assert_eq!(player.volume_level(), 0.0));
}

/// `B` curte e descurte a faixa tocando — menos com um campo focado.
#[gpui_kit::test]
async fn b_key_toggles_like_of_playing_track(cx: &mut TestAppContext) {
    let app = harness(cx).await;
    let favorites = crate::favorites::shared;
    let liked = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let item = model::FavoriteItem::Track(TrackId(42));
            favorites(cx).is_some_and(|favorites| favorites.read(cx).is_liked(&item))
        })
    };

    // Sem faixa, nada acontece.
    press(cx, app.window, "b");
    assert!(!liked(cx));

    seed(cx, &app.player, "Bonobo", true);
    press(cx, app.window, "b");
    assert!(liked(cx));
    settle_writes(cx).await;
    press(cx, app.window, "b");
    assert!(!liked(cx));
    settle_writes(cx).await;

    press(cx, app.window, "/");
    press(cx, app.window, "b");
    assert!(!liked(cx));
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("search-input").value(), Some("b"));
    })
    .unwrap();
}

async fn settle_writes(cx: &mut TestAppContext) {
    let favorites = cx
        .update(|cx| crate::favorites::shared(cx))
        .expect("os favoritos da shell");
    cx.condition(&favorites, |favorites, _| !favorites.writing())
        .await;
}

/// Na compacta os atalhos do player valem também.
#[gpui_kit::test]
async fn compact_window_keeps_player_keys(cx: &mut TestAppContext) {
    let app = harness(cx).await;
    app.player.update(cx, |player, cx| player.volume(0.5, cx));
    cx.update_window(app.window, |_, window, cx| {
        app.shell
            .update(cx, |shell, cx| shell.set_compact(true, window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    let compact = cx.update(|cx| cx.windows()[0]);
    press(cx, compact, "ctrl-up");
    app.player.read_with(cx, |player, _| {
        assert_eq!((player.volume_level() * 100.0).round(), 55.0)
    });
}

#[test]
fn shortcut_keys_become_keycaps_joined_by_their_words() {
    use super::KeyPart::{Between, Key};
    let key = |text: &str| Key(text.to_string());
    assert_eq!(
        super::key_parts("Ctrl+←  /  Ctrl+→"),
        [key("CTRL"), key("←"), Between("/"), key("CTRL"), key("→")]
    );
    assert_eq!(
        super::key_parts("Ctrl+F  or  /"),
        [key("CTRL"), key("F"), Between("or"), key("/")]
    );
    assert_eq!(
        super::key_parts("Cmd+/ or ?"),
        [key("CMD"), key("/"), Between("or"), key("?")]
    );
}

/// Escape sai de uma camada por vez, na ordem do inventário: as letras em
/// tela cheia, a tela cheia da janela e, por último, o now playing.
#[gpui_kit::test]
async fn escape_leaves_fullscreen(cx: &mut TestAppContext) {
    let app = harness(cx).await;
    app._server.on(
        "GET",
        "/openapi/tracks/42/relationships/lyrics",
        ScriptedResponse::json(
            200,
            r#"{"data":[{"id":"l1","type":"lyrics"}],"included":[{"id":"l1","type":"lyrics","attributes":{"lrcText":"[00:01.00]Hello\n[00:03.00]World"}}]}"#,
        ),
    );
    let now = app
        .shell
        .read_with(cx, |shell, _| shell.now_playing.clone());
    now.update(cx, |now, cx| now.show_track_for_test(track("Artista"), cx));
    app.player
        .update(cx, |player, cx| player.set_now_playing_open(true, cx));
    let click = |cx: &mut TestAppContext, id: &'static str| {
        cx.update_window(app.window, |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    let fullscreen = |cx: &mut TestAppContext| {
        cx.update_window(app.window, |_, window, _| window.is_fullscreen())
            .unwrap()
    };
    let open = |cx: &mut TestAppContext| app.player.read_with(cx, |p, _| p.now_playing_open());
    let lyrics_full = |cx: &mut TestAppContext| now.read_with(cx, |now, _| now.lyrics_fullscreen());
    for _ in 0..300 {
        if visible(cx, app.window, "np-tab-lyrics") {
            break;
        }
        cx.executor().timer(Duration::from_millis(10)).await;
    }
    click(cx, "np-tab-lyrics");
    for _ in 0..300 {
        if visible(cx, app.window, "np-lyrics-line-0") {
            break;
        }
        cx.executor().timer(Duration::from_millis(10)).await;
    }

    // A janela em tela cheia e, sobre ela, as letras (a aba e a capa saem
    // da frente).
    click(cx, "np-fullscreen");
    assert!(fullscreen(cx), "a janela em tela cheia");
    click(cx, "np-lyrics-fullscreen");
    assert!(lyrics_full(cx), "as letras em tela cheia");
    assert!(!visible(cx, app.window, "np-tab-similar"), "sem as abas");

    press(cx, app.window, "escape");
    assert!(!lyrics_full(cx), "o 1º Esc sai das letras em tela cheia");
    assert!(fullscreen(cx) && open(cx));
    press(cx, app.window, "escape");
    assert!(!fullscreen(cx), "o 2º Esc sai da tela cheia da janela");
    assert!(open(cx), "o now playing segue aberto");
    press(cx, app.window, "escape");
    assert!(!open(cx), "o 3º Esc fecha o now playing");
}

fn click_id(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

async fn until(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) {
    for _ in 0..300 {
        if visible(cx, window, id) {
            return;
        }
        cx.executor().timer(Duration::from_millis(10)).await;
    }
    panic!("{id} never appeared");
}

/// O now playing aberto na aba Lyrics, com letras sincronizadas cuja
/// primeira linha já vale na posição 0.
async fn synced_lyrics_tab(
    cx: &mut TestAppContext,
    app: &Harness,
) -> Entity<crate::shell::NowPlaying> {
    app._server.on(
        "GET",
        "/openapi/tracks/42/relationships/lyrics",
        ScriptedResponse::json(
            200,
            r#"{"data":[{"id":"l1","type":"lyrics"}],"included":[{"id":"l1","type":"lyrics","attributes":{"lrcText":"[00:00.00]Hello\n[00:03.00]World"}}]}"#,
        ),
    );
    let now = app
        .shell
        .read_with(cx, |shell, _| shell.now_playing.clone());
    now.update(cx, |now, cx| now.show_track_for_test(track("Artista"), cx));
    app.player
        .update(cx, |player, cx| player.set_now_playing_open(true, cx));
    until(cx, app.window, "np-tab-lyrics").await;
    click_id(cx, app.window, "np-tab-lyrics");
    until(cx, app.window, "np-lyrics-line-0").await;
    now
}

/// O painel lateral de letras abre pelo botão do now playing, encaixa ao
/// lado da página (o now playing sai da frente) e mostra a MESMA sincronia
/// da aba: a mesma linha ativa, linhas clicáveis.
#[gpui_kit::test]
async fn lyrics_panel_opens_synced_with_tab(cx: &mut TestAppContext) {
    let app = harness(cx).await;
    let _now = synced_lyrics_tab(cx, &app).await;
    assert!(
        visible(cx, app.window, "np-lyrics-active-0"),
        "a aba ativa a 1ª linha"
    );
    assert!(!visible(cx, app.window, "lyrics-panel"));

    click_id(cx, app.window, "np-lyrics-panel");
    let open = |cx: &mut TestAppContext| app.player.read_with(cx, |p, _| p.now_playing_open());
    assert!(!open(cx), "o now playing sai da frente do painel");
    assert!(visible(cx, app.window, "lyrics-panel"));
    assert!(visible(cx, app.window, "lyrics-panel-line-1"));
    assert!(
        visible(cx, app.window, "lyrics-panel-active-0"),
        "o painel segue a mesma linha ativa da aba"
    );

    // O botão do now playing também fecha o painel; o X dele idem.
    app.player
        .update(cx, |player, cx| player.set_now_playing_open(true, cx));
    until(cx, app.window, "np-lyrics-panel").await;
    click_id(cx, app.window, "np-lyrics-panel");
    assert!(!visible(cx, app.window, "lyrics-panel"));
    click_id(cx, app.window, "np-lyrics-panel");
    assert!(visible(cx, app.window, "lyrics-panel"));
    click_id(cx, app.window, "lyrics-panel-close");
    assert!(!visible(cx, app.window, "lyrics-panel"));
}

/// Com o painel aberto, a ordem do Esc continua: letras em tela cheia →
/// tela cheia → now playing; só depois o Esc fecha o painel.
#[gpui_kit::test]
async fn escape_order_covers_panel(cx: &mut TestAppContext) {
    let app = harness(cx).await;
    let now = synced_lyrics_tab(cx, &app).await;
    click_id(cx, app.window, "np-lyrics-panel");
    assert!(visible(cx, app.window, "lyrics-panel"));
    app.player
        .update(cx, |player, cx| player.set_now_playing_open(true, cx));
    until(cx, app.window, "np-fullscreen").await;
    click_id(cx, app.window, "np-fullscreen");
    click_id(cx, app.window, "np-lyrics-fullscreen");

    let fullscreen = |cx: &mut TestAppContext| {
        cx.update_window(app.window, |_, window, _| window.is_fullscreen())
            .unwrap()
    };
    let open = |cx: &mut TestAppContext| app.player.read_with(cx, |p, _| p.now_playing_open());
    let lyrics_full = |cx: &mut TestAppContext| now.read_with(cx, |now, _| now.lyrics_fullscreen());
    assert!(lyrics_full(cx) && fullscreen(cx) && open(cx));

    press(cx, app.window, "escape");
    assert!(!lyrics_full(cx) && fullscreen(cx) && open(cx));
    press(cx, app.window, "escape");
    assert!(!fullscreen(cx) && open(cx));
    press(cx, app.window, "escape");
    assert!(!open(cx), "o 3º Esc fecha o now playing");
    assert!(visible(cx, app.window, "lyrics-panel"), "o painel fica");
    press(cx, app.window, "escape");
    assert!(
        !visible(cx, app.window, "lyrics-panel"),
        "o 4º Esc fecha o painel"
    );
}

/// Duplo clique no campo de busca (seleciona a palavra) não pode chegar à
/// barra de título: a janela de teste entra em pânico se pedirem zoom.
#[gpui_kit::test]
async fn double_click_search_does_not_zoom(cx: &mut TestAppContext) {
    let app = harness(cx).await;
    cx.update_window(app.window, |_, window, cx| {
        window.render_frame(cx);
        window.double_click("search-input", cx);
    })
    .unwrap();
}
