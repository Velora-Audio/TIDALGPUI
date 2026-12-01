//! Testes de comportamento da player bar viva: a pílula mostra a qualidade
//! REAL do `PlayerState::Playing` e o arraste da barra de seek faz preview
//! sem commit até o soltar (`Player::seek`). A sessão fala com o servidor
//! HTTP local e o stream sai do `FakeFetch` com o fixture do engine, numa
//! saída falsa com passinho — o mesmo harness dos testes do `Player`.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use desktop_platform::secrets::{MemoryStore, SecretStore};
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{
    AppContext, Bounds, Entity, MouseButton, ScrollDelta, TestAppContext, WindowBounds,
    WindowOptions, point, px, size,
};
use tidalgpui_engine::{Fetch, FetchError, RepeatMode};
use tidalgpui_model::{ArtistId, ArtistRef, AudioQuality, TrackId, Video, VideoId};
use tidalgpui_tidal::test_server::{ScriptedResponse, TestServer};

use audio_out::{Output, OutputError, OutputFactory, PcmBuffer, StreamParams};

use crate::player::{Player, PlayerState};
use crate::router::Route;
use crate::session::tests::{USER_JSON, endpoints, local_server};
use crate::session::{AuthState, Session, SessionDeps, VAULT_KEY};
use crate::settings::{PlayerBackground, ProxyMode, Settings, ThemeChoice};
use crate::shell::Shell;
use crate::shell::tests::{open_shell_with, signed_in_session, test_dirs, test_player};
use crate::theme::ActiveTidalTheme;

/// O id da faixa que os testes pedem.
pub(in crate::shell) const TRACK: u64 = 7;

/// Cada write na saída falsa custa esse tempo, simulando o consumo do
/// dispositivo (sem isso a faixa de 6 s acabaria antes do teste olhar).
const WRITE_PACE: Duration = Duration::from_millis(100);

/// A faixa do catálogo que o teste pede (o `v1/tracks/{id}`), com a duração
/// do fixture (6 s) para o seek cair dentro dela.
fn track_json(id: u64) -> String {
    format!(
        r#"{{"id":{id},"title":"Faixa {id}","duration":6,"artists":[{{"id":8847,"name":"Artista"}}],"album":{{"id":1,"title":"Album","cover":"cccc1111-2222-3333-4444-555566667780"}}}}"#
    )
}

/// A resposta `playbackinfopostpaywall` com manifesto BTS apontando a URL
/// de stream dada e a qualidade `quality` como a REAL entregue.
fn bts_playbackinfo(track_id: u64, stream_url: &str, quality: &str) -> String {
    let manifest = format!(
        r#"{{"mimeType":"audio/mp4","codecs":"mp4a.40.2","encryptionType":"NONE","urls":["{stream_url}"]}}"#
    );
    let escaped = manifest.replace('"', "\\\"");
    format!(
        r#"{{"trackId":{track_id},"assetPresentation":"FULL","audioQuality":"{quality}","manifestMimeType":"application/vnd.tidal.bts","manifest":"{escaped}"}}"#
    )
}

/// O grant no cofre, com `expires_at` no futuro: o restore não refresca.
fn grant_json(expires_at: u64) -> String {
    format!(
        r#"{{"version":1,"grant":{{"flow":"device","client_id":"dev-client","client_secret":"dev-secret","access_token":"at-teste","refresh_token":"rt-teste","expires_at":{expires_at},"user_id":12345678,"country_code":"BR","scope":"r_usr"}}}}"#
    )
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("relógio do sistema")
        .as_secs()
}

/// O fake de `audio-out` com passinho: cada write custa `pace`.
struct PacingOutput {
    inner: Box<dyn Output>,
    pace: Duration,
}

impl Output for PacingOutput {
    fn start(&mut self, params: &StreamParams) -> Result<(), OutputError> {
        self.inner.start(params)
    }
    fn write(&mut self, buf: &PcmBuffer) -> Result<(), OutputError> {
        thread::sleep(self.pace);
        self.inner.write(buf)
    }
    fn pause(&mut self) -> Result<(), OutputError> {
        self.inner.pause()
    }
    fn resume(&mut self) -> Result<(), OutputError> {
        self.inner.resume()
    }
    fn stop(&mut self) -> Result<(), OutputError> {
        self.inner.stop()
    }
    fn played_frames(&self) -> u64 {
        self.inner.played_frames()
    }
}

/// A fábrica do teste: entrega a ÚNICA saída com passinho que o motor abre.
pub(in crate::shell) struct TestFactory {
    slot: Mutex<Option<Box<dyn Output>>>,
}

impl OutputFactory for TestFactory {
    fn open(&self) -> Result<Box<dyn Output>, OutputError> {
        self.slot
            .lock()
            .expect("slot da saída de teste")
            .take()
            .ok_or_else(|| OutputError::Unavailable("a saída de teste já foi aberta".into()))
    }

    fn name(&self) -> &'static str {
        "teste"
    }
}

pub(in crate::shell) fn pacing_factory() -> TestFactory {
    let (output, _stats) = audio_out::fake::FakeOutput::shared();
    TestFactory {
        slot: Mutex::new(Some(Box::new(PacingOutput {
            inner: output,
            pace: WRITE_PACE,
        }))),
    }
}

/// O fetch do teste: serve o fixture dado para qualquer URL pedida.
pub(in crate::shell) struct FakeFetch {
    pub(in crate::shell) bytes: Vec<u8>,
    pub(in crate::shell) calls: AtomicUsize,
}

impl Fetch for FakeFetch {
    fn get_bytes(&self, _url: &str) -> Result<Vec<u8>, FetchError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(self.bytes.clone())
    }
}

/// A sessão SignedIn no servidor local e o player sobre ela.
pub(in crate::shell) async fn signed_in_player(
    cx: &mut TestAppContext,
    server: &TestServer,
    factory: Box<dyn OutputFactory>,
    fetch: Arc<dyn Fetch>,
) -> (Entity<Session>, Entity<Player>) {
    let store = Arc::new(MemoryStore::default());
    store
        .save(VAULT_KEY, &grant_json(now_secs() + 3600))
        .expect("grant no cofre de teste");
    let session = cx.new(|cx| {
        Session::new(
            SessionDeps {
                store,
                settings: Settings {
                    proxy_mode: ProxyMode::Off,
                    ..Settings::default()
                },
                endpoints: endpoints(server),
                user_agent: "TidalGPUI-teste/0.1".into(),
            },
            cx,
        )
    });
    session.update(cx, |session, cx| session.restore(cx));
    cx.condition(&session, |session, _| {
        matches!(session.state(), AuthState::SignedIn { .. })
    })
    .await;
    let player = cx
        .new(|cx| Player::with_parts(factory, fetch, session.clone(), AudioQuality::Lossless, cx));
    (session, player)
}

/// O fixture do engine, pelos mesmos caminhos que os testes dele usam.
pub(in crate::shell) fn fixture_path(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../engine/tests/fixtures")
        .join(name)
}

/// Abre a janela real com o `Shell` (que observa o player) sobre a sessão e o
/// player dados.
fn open_shell(
    cx: &mut TestAppContext,
    session: Entity<Session>,
    player: Entity<Player>,
) -> gpui_kit::AnyWindowHandle {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::init(cx);
        crate::router::init(cx);
        crate::shell::init(cx);
    });
    // Diretórios e configurações de teste (a shell guarda os dois).
    let root = tempfile::tempdir().expect("diretório temporário").keep();
    let dirs = desktop_platform::paths::AppDirs::under(&root);
    let settings = cx.update(|cx| cx.new(|_| Settings::default()));
    cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: point(px(0.), px(0.)),
                    size: size(px(1200.), px(800.)),
                })),
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| Shell::new(session, player, settings, Some(dirs), window, cx)),
        )
        .expect("janela de teste")
        .0
    })
}

/// Registra os endpoints da faixa `TRACK` com a qualidade real `quality`.
pub(in crate::shell) fn serve_track(server: &TestServer, quality: &str) {
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        &format!("/v1/tracks/{TRACK}"),
        ScriptedResponse::json(200, &track_json(TRACK)),
    );
    server.on(
        "GET",
        &format!("/v1/tracks/{TRACK}/playbackinfopostpaywall"),
        ScriptedResponse::json(
            200,
            &bts_playbackinfo(TRACK, "https://cdn-teste/a.mp4?token=t1~x", quality),
        ),
    );
}

/// `pill_shows_actual_quality`: uma entidade com `actual_quality` LOSSLESS
/// mostra o formato real do stream na pílula da barra (o fixture é
/// 16-bit 44.1kHz) — e no `Idle` não há pílula.
#[gpui_kit::test]
async fn pill_shows_actual_quality(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    serve_track(&server, "LOSSLESS");
    let factory = pacing_factory();
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    let (session, player) = signed_in_player(
        cx,
        &server,
        Box::new(factory),
        Arc::new(FakeFetch {
            bytes,
            calls: AtomicUsize::new(0),
        }),
    )
    .await;
    let window = open_shell(cx, session, player.clone());

    // Idle: sem pílula de qualidade, mas o slot existe (o transporte
    // não pula quando a pílula aparece).
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("quality-pill").is_none(),
            "sem pílula no Idle"
        );
        assert!(
            window.find("quality-slot").visible(),
            "slot reservado mesmo sem pílula"
        );
    })
    .unwrap();

    player.update(cx, |player, cx| player.play_ids(&[TrackId(TRACK)], cx));
    cx.condition(&player, |player, _| {
        matches!(
            player.state(),
            PlayerState::Playing {
                actual_quality: AudioQuality::Lossless,
                ..
            }
        )
    })
    .await;

    // Playing com a qualidade REAL LOSSLESS: a pílula mostra o formato
    // real do stream (o fixture decodifica em 16-bit 44.1kHz).
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let pill = window.find_by_label("16-bit 44.1kHz");
        assert!(pill.visible(), "a pílula está visível: {pill:?}");
    })
    .unwrap();

    // Na janela mais estreita, com tempos e pílula à vista, nada se sobrepõe.
    cx.simulate_window_resize(window, size(px(800.), px(600.)));
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let [track, transport, utilities] =
            ["player-track", "player-transport", "player-utilities"]
                .map(|id| window.find(id).bounds());
        assert!(track.right() <= transport.left(), "{track:?} {transport:?}");
        assert!(transport.right() <= utilities.left());
        assert!(utilities.right() <= px(800.));
        for id in ["previous", "next", "elapsed", "seek-bar", "duration"] {
            let Some(found) = window.try_find(id) else {
                assert!(id == "elapsed" || id == "duration", "falta {id}");
                continue;
            };
            let found = found.bounds();
            assert!(
                found.left() >= transport.left() && found.right() <= transport.right(),
                "{id} sai do transporte: {found:?} {transport:?}"
            );
        }
        assert!(window.find("seek-bar").bounds().size.width >= px(80.));
        let pill = window.find_by_label("16-bit 44.1kHz").bounds();
        assert!(pill.right() <= utilities.right());
    })
    .unwrap();
}

/// `seek_commit_calls_player`: arrastar a barra de seek mostra o preview sem
/// commit e, ao soltar, manda `Player::seek` — a posição ouvida pula para o
/// alvo do arraste (0.5 * 6 s = 3 s, dentro da faixa de 6 s do fixture).
#[gpui_kit::test]
async fn seek_commit_calls_player(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let server = local_server();
    serve_track(&server, "HIGH");
    let factory = pacing_factory();
    let bytes = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    let (session, player) = signed_in_player(
        cx,
        &server,
        Box::new(factory),
        Arc::new(FakeFetch {
            bytes,
            calls: AtomicUsize::new(0),
        }),
    )
    .await;
    let window = open_shell(cx, session, player.clone());

    player.update(cx, |player, cx| player.play_ids(&[TrackId(TRACK)], cx));
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { .. })
    })
    .await;

    // A barra de seek existe e tem largura de barra (não o placeholder).
    let bounds = cx
        .update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.find("seek-bar").bounds()
        })
        .unwrap();
    assert!(bounds.size.width > px(100.0), "bounds: {bounds:?}");

    let y = bounds.origin.y + bounds.size.height / 2.0;
    let at = |frac: f32| point(bounds.origin.x + bounds.size.width * frac, y);
    let (quarter, half) = (at(0.25), at(0.5));

    // Arrasta de 25% a 50%: o preview segue o ponteiro, sem commit.
    cx.update_window(window, |_, window, cx| {
        window.pointer_move(quarter, None, cx);
        window.pointer_down(quarter, MouseButton::Left, cx);
        window.pointer_move(half, Some(MouseButton::Left), cx);
    })
    .unwrap();
    player.read_with(cx, |player, _| match player.state() {
        PlayerState::Playing { position_secs, .. } => assert!(
            *position_secs < 2.5,
            "sem commit durante o arraste (posição {position_secs})"
        ),
        other => panic!("estado: {other:?}"),
    });

    // Solta em 50%: o commit manda `Player::seek(3 s)` e a posição ouvida vai
    // para o alvo (o motor já põe a posição no alvo do seek).
    cx.update_window(window, |_, window, cx| {
        window.pointer_up(half, MouseButton::Left, cx);
    })
    .unwrap();
    cx.condition(&player, |player, _| {
        matches!(
            player.state(),
            PlayerState::Playing { position_secs, .. } if *position_secs > 2.5 && *position_secs < 4.0
        )
    })
    .await;
}

/// Uma shell sem rede tocando nada: os modos valem assim mesmo.
async fn idle_bar(
    cx: &mut TestAppContext,
    server: &TestServer,
) -> (gpui_kit::AnyWindowHandle, Entity<Player>) {
    cx.executor().allow_parking();
    serve_track(server, "LOSSLESS");
    let (session, player) = signed_in_player(
        cx,
        server,
        Box::new(pacing_factory()),
        Arc::new(FakeFetch {
            bytes: Vec::new(),
            calls: AtomicUsize::new(0),
        }),
    )
    .await;
    let window = open_shell(cx, session, player.clone());
    (window, player)
}

fn click(cx: &mut TestAppContext, window: gpui_kit::AnyWindowHandle, id: &'static str) {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

/// Digita no campo com o id (o clique foca; a troca repinta).
fn typed(cx: &mut TestAppContext, window: gpui_kit::AnyWindowHandle, id: &'static str, text: &str) {
    click(cx, window, id);
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.input(text, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
async fn shuffle_button_toggles_shuffle(cx: &mut TestAppContext) {
    let server = local_server();
    let (window, player) = idle_bar(cx, &server).await;
    click(cx, window, "shuffle");
    player.read_with(cx, |player, _| assert!(player.shuffle()));
    click(cx, window, "shuffle");
    player.read_with(cx, |player, _| assert!(!player.shuffle()));
}

#[gpui_kit::test]
async fn repeat_button_cycles_repeat(cx: &mut TestAppContext) {
    let server = local_server();
    let (window, player) = idle_bar(cx, &server).await;
    for mode in [RepeatMode::Context, RepeatMode::Track, RepeatMode::Off] {
        click(cx, window, "repeat");
        player.read_with(cx, |player, _| assert_eq!(player.repeat(), mode));
    }
}

/// A shell tocando a faixa `TRACK` (fixture de 6 s, capa no catálogo); o
/// `Idle` antes do play não tem capa.
async fn playing_bar(
    cx: &mut TestAppContext,
) -> (gpui_kit::AnyWindowHandle, Entity<Player>, TestServer) {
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
    let window = open_shell(cx, session, player.clone());
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("player-cover").is_none(),
            "sem capa no Idle"
        );
    })
    .unwrap();
    player.update(cx, |player, cx| player.play_ids(&[TrackId(TRACK)], cx));
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { .. })
    })
    .await;
    (window, player, server)
}

/// `player_bar_shows_cover_of_playing_track`: sem faixa, só o placeholder;
/// tocando uma faixa com capa, a barra pinta a capa 52x52.
#[gpui_kit::test]
async fn player_bar_shows_cover_of_playing_track(cx: &mut TestAppContext) {
    let (window, player, _server) = playing_bar(cx).await;
    cx.condition(&player, |player, _| {
        player.current_catalog_track().is_some()
    })
    .await;
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let cover = window.find("player-cover").bounds();
        assert_eq!(cover.size, size(px(52.), px(52.)), "{cover:?}");
    })
    .unwrap();
}

/// `volume_icon_toggles_mute`: o ícone do volume muda e desmuda, com a dica
/// acompanhando (Mute → Unmute → Mute).
#[gpui_kit::test]
async fn volume_icon_toggles_mute(cx: &mut TestAppContext) {
    let server = local_server();
    let (window, player) = idle_bar(cx, &server).await;
    let before = player.read_with(cx, |player, _| player.volume_level());
    assert!(before > 0.0);
    let has_label = |cx: &mut TestAppContext, label: &'static str| {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find_by_label(label).is_some()
        })
        .unwrap()
    };
    assert!(has_label(cx, "Mute"));
    click(cx, window, "volume-mute");
    player.read_with(cx, |player, _| assert_eq!(player.volume_level(), 0.0));
    assert!(has_label(cx, "Unmute"));
    click(cx, window, "volume-mute");
    player.read_with(cx, |player, _| assert_eq!(player.volume_level(), before));
    assert!(has_label(cx, "Mute"));
}

/// `volume_popup_opens_on_hover`: passar o ponteiro no ícone abre o popup
/// vertical 32x98 acima do botão.
#[gpui_kit::test]
async fn volume_popup_opens_on_hover(cx: &mut TestAppContext) {
    let server = local_server();
    let (window, _player) = idle_bar(cx, &server).await;
    cx.update_window(window, |_, window, cx| {
        window.hover("volume-mute", cx);
        window.render_frame(cx);
        let popup = window.find("volume-popup").bounds();
        assert_eq!(popup.size, size(px(32.), px(98.)), "{popup:?}");
        let button = window.find("volume-mute").bounds();
        assert!(
            popup.origin.y + popup.size.height <= button.origin.y,
            "popup {popup:?} acima do botão {button:?}"
        );
    })
    .unwrap();
}

/// `volume_popup_click_commits_live`: clicar no trilho vertical muda o
/// volume na hora (a 75% da altura, fração 0,25).
#[gpui_kit::test]
async fn volume_popup_click_commits_live(cx: &mut TestAppContext) {
    // O trilho só responde com faixa tocando.
    let (window, player, _server) = playing_bar(cx).await;
    let bounds = cx
        .update_window(window, |_, window, cx| {
            window.hover("volume-mute", cx);
            window.render_frame(cx);
            window.find("volume-track").bounds()
        })
        .unwrap();
    let at = point(
        bounds.origin.x + bounds.size.width / 2.0,
        bounds.origin.y + bounds.size.height * 0.75,
    );
    cx.update_window(window, |_, window, cx| {
        window.pointer_move(at, None, cx);
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_up(at, MouseButton::Left, cx);
    })
    .unwrap();
    player.read_with(cx, |player, _| {
        let level = player.volume_level();
        assert!((level - 0.25).abs() < 0.05, "volume {level}");
    });
}

/// `volume_popup_drag_sets_half`: arrastar o trilho até o meio deixa o
/// volume em 0,5 ± 0,05.
#[gpui_kit::test]
async fn volume_popup_drag_sets_half(cx: &mut TestAppContext) {
    let (window, player, _server) = playing_bar(cx).await;
    let track = cx
        .update_window(window, |_, window, cx| {
            window.hover("volume-mute", cx);
            window.render_frame(cx);
            window.find("volume-track").bounds()
        })
        .unwrap();
    let top = point(
        track.origin.x + track.size.width / 2.0,
        track.origin.y + px(2.0),
    );
    let mid = point(
        track.origin.x + track.size.width / 2.0,
        track.origin.y + track.size.height / 2.0,
    );
    cx.update_window(window, |_, window, cx| {
        window.drag(top, mid, cx);
    })
    .unwrap();
    player.read_with(cx, |player, _| {
        let level = player.volume_level();
        assert!((level - 0.5).abs() < 0.05, "volume {level}");
    });
}

/// `volume_popup_wheel_steps`: um tique da roda muda o volume em 0,05
/// Para cima sobe, para baixo desce. Para cima é `delta` positivo
/// nos dois backends (o botão 4 do X11 vira `+SCROLL_LINES`; no Wayland
/// o tique passa pelo modificador vertical de `-1.0`).
#[gpui_kit::test]
async fn volume_popup_wheel_steps(cx: &mut TestAppContext) {
    let (window, player, _server) = playing_bar(cx).await;
    player.update(cx, |player, cx| player.volume(0.5, cx));
    cx.update_window(window, |_, window, cx| {
        window.hover("volume-mute", cx);
        window.render_frame(cx);
        window.scroll(
            "volume-popup",
            ScrollDelta::Pixels(point(px(0.), px(120.))),
            cx,
        );
    })
    .unwrap();
    player.read_with(cx, |player, _| {
        let level = player.volume_level();
        assert!((level - 0.55).abs() < 0.015, "volume {level}");
    });
    cx.update_window(window, |_, window, cx| {
        window.scroll(
            "volume-popup",
            ScrollDelta::Pixels(point(px(0.), px(-120.))),
            cx,
        );
    })
    .unwrap();
    player.read_with(cx, |player, _| {
        let level = player.volume_level();
        assert!((level - 0.5).abs() < 0.015, "volume {level}");
    });
}

/// `volume_popup_arrow_keys`: com o popup aberto e focado, as setas
/// andam ±5% (cima/direita sobe, baixo/esquerda desce); outra tecla não
/// mexe no volume.
#[gpui_kit::test]
async fn volume_popup_arrow_keys(cx: &mut TestAppContext) {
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
    let (_dir, dirs) = test_dirs();
    let (window, shell) = open_shell_with(
        cx,
        session,
        player.clone(),
        Settings::default(),
        dirs,
        (1200., 800.),
    );
    player.update(cx, |player, cx| player.play_ids(&[TrackId(TRACK)], cx));
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { .. })
    })
    .await;
    player.update(cx, |player, cx| player.volume(0.5, cx));
    cx.update_window(window, |_, window, cx| {
        window.hover("volume-mute", cx);
        window.render_frame(cx);
        assert!(
            window.try_find("volume-popup").is_some(),
            "o hover abre o popup"
        );
        let bar = shell.read_with(cx, |shell, _| shell.player_bar_for_test().clone());
        // O foco cai no popup pelo `track_focus` dele.
        bar.update(cx, |bar, cx| bar.focus_volume(window, cx));
        window.render_frame(cx);
        window.press("up", cx);
    })
    .unwrap();
    cx.run_until_parked();
    player.read_with(cx, |player, _| {
        let level = player.volume_level();
        assert!((level - 0.55).abs() < 0.015, "volume {level}");
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.press("down", cx);
    })
    .unwrap();
    cx.run_until_parked();
    player.read_with(cx, |player, _| {
        let level = player.volume_level();
        assert!((level - 0.5).abs() < 0.015, "volume {level}");
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.press("a", cx);
    })
    .unwrap();
    cx.run_until_parked();
    player.read_with(cx, |player, _| {
        let level = player.volume_level();
        assert!((level - 0.5).abs() < 0.015, "volume {level}");
    });
}

/// `volume_popup_closes_after_leave`: sair com o ponteiro fecha o popup
/// depois de 0,5 s — não na hora.
#[gpui_kit::test]
async fn volume_popup_closes_after_leave(cx: &mut TestAppContext) {
    let server = local_server();
    let (window, _player) = idle_bar(cx, &server).await;
    cx.update_window(window, |_, window, cx| {
        window.hover("volume-mute", cx);
        window.render_frame(cx);
        assert!(window.try_find("volume-popup").is_some());
        // Sai para o canto da barra...
        let bar = window.find("player-bar").bounds();
        window.pointer_move(bar.origin, None, cx);
        window.render_frame(cx);
        // ...mas o popup aguenta o período de graça.
        assert!(window.try_find("volume-popup").is_some());
    })
    .unwrap();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("volume-popup").is_none());
    })
    .unwrap();
}

/// `player_bar_bg_is_opaque`: a barra renderiza opaca nos dois temas — o
/// elemento `player-bar` está no quadro e o fundo que o render preenche
/// nele (`tidal.player_bar_bg`) tem alfa 1.0. O token sozinho não prova:
/// o render poderia pintar outro valor.
#[gpui_kit::test]
async fn player_bar_bg_is_opaque(cx: &mut TestAppContext) {
    use crate::theme::tokens::color::{self, alpha};
    assert_eq!(alpha(color::dark::PLAYER_BAR_BG), 1.0);
    assert_eq!(alpha(color::light::PLAYER_BAR_BG), 1.0);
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
    let (window, _shell) = open_shell_with(
        cx,
        session,
        player,
        Settings::default(),
        dirs,
        (1200., 800.),
    );
    cx.run_until_parked();
    // Com cada tema ativo, a barra está no quadro e o fundo que o render
    // preenche nela é opaco.
    for (theme, window_bg) in [
        (
            ThemeChoice::Dark,
            crate::theme::palette::Palette::dark().window_bg,
        ),
        (
            ThemeChoice::Light,
            crate::theme::palette::Palette::light().window_bg,
        ),
    ] {
        cx.update(|cx| crate::theme::apply(theme, cx));
        cx.run_until_parked();
        let bg = cx
            .update_window(window, |_, window, cx| {
                window.render_frame(cx);
                assert!(
                    window.try_find("player-bar").is_some(),
                    "a barra renderizou ({theme:?})"
                );
                let tidal = cx.tidal().clone();
                // O tema pegou mesmo: o fundo da janela é o dele.
                assert_eq!(tidal.window_bg, window_bg, "tema ativo ({theme:?})");
                tidal.player_bar_bg
            })
            .unwrap();
        // O valor que o `.bg()` do render preenche na barra é opaco.
        assert_eq!(bg.a, 1.0, "o fundo renderizado é opaco ({theme:?})");
    }
}

/// Abre a shell baixa (300px): as linhas de navegação da sidebar ficam
/// geometricamente atrás da barra do player, como as linhas da biblioteca
/// cheia ficam na janela alta.
async fn short_shell(
    cx: &mut TestAppContext,
    server: &TestServer,
) -> (
    gpui_kit::AnyWindowHandle,
    Entity<crate::shell::Shell>,
    Entity<Player>,
) {
    cx.executor().allow_parking();
    serve_track(server, "LOSSLESS");
    let (session, player) = signed_in_player(
        cx,
        server,
        Box::new(pacing_factory()),
        Arc::new(FakeFetch {
            bytes: Vec::new(),
            calls: AtomicUsize::new(0),
        }),
    )
    .await;
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::init(cx);
        crate::router::init(cx);
        crate::shell::init(cx);
    });
    let root = tempfile::tempdir().expect("diretório temporário").keep();
    let dirs = desktop_platform::paths::AppDirs::under(&root);
    // O Upload à vista: com 5 linhas a Coleção cai atrás da barra na
    // janela baixa, que é o que o teste do vão precisa.
    let settings = cx.update(|cx| {
        cx.new(|_| Settings {
            hide_uploads_tab: false,
            ..Settings::default()
        })
    });
    let (window, shell) = cx.update(|cx| {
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
                cx.new(|cx| {
                    crate::shell::Shell::new(
                        session,
                        player.clone(),
                        settings,
                        Some(dirs),
                        window,
                        cx,
                    )
                })
            },
        )
        .expect("janela de teste")
    });
    cx.simulate_window_resize(window, size(px(1200.), px(300.)));
    (window, shell, player)
}

/// `gap_click_does_not_pass_through`: a barra retém o clique nos vãos —
/// clicar no recuo esquerdo dela (vão, fora de qualquer filho) sobre uma
/// linha de navegação não muda a rota nem tira o player do `Idle`.
#[gpui_kit::test]
async fn gap_click_does_not_pass_through(cx: &mut TestAppContext) {
    let server = local_server();
    let (window, shell, player) = short_shell(cx, &server).await;
    let before = shell.read_with(cx, |shell, cx| shell.router().read(cx).current().clone());
    // O vão: o recuo esquerdo de 18px da barra, à esquerda do bloco da faixa
    // e dentro da linha de navegação que está atrás dela.
    let at = cx
        .update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let bar = window.find("player-bar").bounds();
            let x = bar.origin.x + px(17.0);
            for id in ["nav-collection", "nav-feed", "nav-explore", "nav-music"] {
                let row = window.find(id).bounds();
                let at = point(x, row.origin.y + row.size.height / 2.0);
                if bar.contains(&at) && row.contains(&at) {
                    return at;
                }
            }
            panic!("nenhuma linha de navegação atrás da barra para o teste do vão");
        })
        .unwrap();
    cx.update_window(window, |_, window, cx| {
        window.pointer_move(at, None, cx);
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_up(at, MouseButton::Left, cx);
    })
    .unwrap();
    cx.run_until_parked();
    shell.read_with(cx, |shell, cx| {
        assert_eq!(
            shell.router().read(cx).current(),
            &before,
            "o clique no vão atravessou a barra"
        );
    });
    player.read_with(cx, |player, _| {
        assert!(
            matches!(player.state(), PlayerState::Idle),
            "o clique no vão tirou o player do Idle: {:?}",
            player.state()
        );
    });
}

/// As dicas do repetir: o repetir diz o próximo passo e a saída é
/// "Sound output".
#[gpui_kit::test]
async fn bar_tooltips_follow_the_inventory(cx: &mut TestAppContext) {
    let server = local_server();
    let (window, _player) = idle_bar(cx, &server).await;
    let has_label = |cx: &mut TestAppContext, label: &'static str| {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find_by_label(label).is_some()
        })
        .unwrap()
    };
    assert!(has_label(cx, "Sound output"));
    for label in ["Repeat", "Repeat one", "Repeat off", "Repeat"] {
        assert!(has_label(cx, label), "faltou {label}");
        click(cx, window, "repeat");
    }
}

/// `bar_sem_pip_morto`: sem controle morto na barra — o `picture-in-picture`
/// não aparece nela (o PiP vive só em `Route::Video`, botão `video-pip`);
/// o `compact` (o modo compacto único) continua na barra.
#[gpui_kit::test]
async fn bar_sem_pip_morto(cx: &mut TestAppContext) {
    let server = local_server();
    let (window, _player) = idle_bar(cx, &server).await;
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("picture-in-picture").is_none(),
            "o PiP morto continua na barra"
        );
        assert!(
            window.try_find("compact").is_some(),
            "o modo compacto único sumiu da barra"
        );
    })
    .unwrap();
}

/// `pip_vive_na_rota_de_video`: abrir `Route::Video` mostra o PiP lá — o
/// botão `video-pip` está na tela e abre o PiP de verdade; na barra segue
/// sem `picture-in-picture`.
#[gpui_kit::test]
async fn pip_vive_na_rota_de_video(cx: &mut TestAppContext) {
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
        dirs,
        (1200., 800.),
    );
    let router = shell.read_with(cx, |shell, _| shell.router().clone());

    // Na barra, nada de PiP morto.
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("picture-in-picture").is_none(),
            "o PiP morto continua na barra"
        );
    })
    .unwrap();

    // Abrir a rota de vídeo mostra o PiP lá.
    router.update(cx, |router, cx| {
        router.open(Route::Video(VideoId(113_264)), cx)
    });
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("video-pip").is_some(),
            "o PiP está na tela de vídeo"
        );
    })
    .unwrap();

    // O botão abre o PiP de verdade no vídeo corrente.
    player.update(cx, |player, cx| {
        player.play_video(
            &Video {
                id: VideoId(113_264),
                title: "Around the World".into(),
                artists: vec![ArtistRef {
                    id: ArtistId(8847),
                    name: "Daft Punk".into(),
                    picture: None,
                }],
                cover: None,
                duration_secs: 244,
                release_date: Some("2007-05-14".into()),
            },
            cx,
        )
    });
    cx.run_until_parked();
    click(cx, window, "video-pip");
    shell.read_with(cx, |shell, cx| {
        assert!(
            shell.video_view().read(cx).pip().is_open(),
            "o PiP abriu na tela de vídeo"
        );
    });
}

/// Uma capa sintética (metade vermelha, metade azul): o `prepare_blur`
/// aceita e o desfoque sai opaco.
fn blur_cover_bytes() -> Vec<u8> {
    use image::{ImageFormat, Rgba, RgbaImage};
    let mut image = RgbaImage::from_pixel(64, 64, Rgba([255, 0, 0, 255]));
    for y in 0..64 {
        for x in 0..64 {
            if x > 32 {
                image.put_pixel(x, y, Rgba([0, 0, 255, 255]));
            }
        }
    }
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut png, ImageFormat::Png)
        .expect("png");
    png.into_inner()
}

/// `bar_background_follows_preference`: Blur com a capa preparada vira o
/// fundo desfocado; sem imagem (ou com Color) cai no chapado opaco.
#[test]
fn bar_background_follows_preference() {
    use crate::shell::now_playing::backdrop::prepare_blur;

    let blurred = prepare_blur(&blur_cover_bytes()).expect("capa desfocada");
    assert!(
        matches!(
            super::bar_background(PlayerBackground::Blur, Some(&blurred)),
            super::BarBackground::Blur(_)
        ),
        "Blur com imagem pinta o desfoque"
    );
    assert!(
        matches!(
            super::bar_background(PlayerBackground::Blur, None),
            super::BarBackground::Solid
        ),
        "Blur sem imagem cai no chapado"
    );
    assert!(
        matches!(
            super::bar_background(PlayerBackground::Color, Some(&blurred)),
            super::BarBackground::Solid
        ),
        "Color ignora a imagem"
    );
}

/// `player_bar_paints_blurred_cover`: com Blur e a capa preparada, a barra
/// pinta o desfoque (`player-bar-blur`) sob o véu; com Color, a camada não
/// existe mesmo com a capa preparada.
#[gpui_kit::test]
async fn player_bar_paints_blurred_cover(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let bytes = blur_cover_bytes();

    // Blur (o padrão) com a capa preparada: o desfoque está no quadro.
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
        (1200., 800.),
    );
    cx.run_until_parked();
    let bar = shell.read_with(cx, |shell, _| shell.player_bar_for_test().clone());
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("player-bar-blur").is_none(),
            "sem capa não há desfoque"
        );
    })
    .unwrap();
    bar.update(cx, |bar, cx| {
        bar.set_blur_for_test(&bytes, cx);
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("player-bar-blur").is_some(),
            "com Blur e capa, o desfoque pinta"
        );
    })
    .unwrap();

    // Color com a capa preparada: sem camada de desfoque.
    let color_server = local_server();
    color_server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let color_session = signed_in_session(cx, &color_server).await;
    let color_player = test_player(cx, &color_session);
    let (_color_dir, color_dirs) = test_dirs();
    let (color_window, color_shell) = open_shell_with(
        cx,
        color_session,
        color_player,
        Settings {
            player_background: PlayerBackground::Color,
            ..Settings::default()
        },
        color_dirs,
        (1200., 800.),
    );
    cx.run_until_parked();
    let color_bar = color_shell.read_with(cx, |shell, _| shell.player_bar_for_test().clone());
    color_bar.update(cx, |bar, cx| {
        bar.set_blur_for_test(&bytes, cx);
    });
    cx.update_window(color_window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("player-bar-blur").is_none(),
            "com Color não há desfoque"
        );
    })
    .unwrap();
}

/// `player_bar_blur_follows_track`: a troca de faixa solta o desfoque
/// anterior na hora (o fetch que falha não o ressuscita) e a textura vai
/// para o `drop_image`; com Color, nenhum preparo começa.
#[gpui_kit::test]
async fn player_bar_blur_follows_track(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let bytes = blur_cover_bytes();
    let server = local_server();
    serve_track(&server, "HIGH");
    let stream = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    let (session, player) = signed_in_player(
        cx,
        &server,
        Box::new(pacing_factory()),
        Arc::new(FakeFetch {
            bytes: stream,
            calls: AtomicUsize::new(0),
        }),
    )
    .await;
    let (_dir, dirs) = test_dirs();
    let (window, shell) = open_shell_with(
        cx,
        session,
        player.clone(),
        Settings::default(),
        dirs,
        (1200., 800.),
    );
    let bar = shell.read_with(cx, |shell, _| shell.player_bar_for_test().clone());

    // O desfoque velho (o da faixa anterior) pinta.
    bar.update(cx, |bar, cx| bar.set_blur_for_test(&bytes, cx));
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("player-bar-blur").is_some(),
            "o velho pinta"
        );
    })
    .unwrap();
    let released_before = bar.read_with(cx, |bar, _| bar.released_for_test());

    // Troca de faixa: solta o velho na hora, antes de qualquer rede.
    player.update(cx, |player, cx| player.play_ids(&[TrackId(TRACK)], cx));
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { .. })
    })
    .await;
    cx.run_until_parked();
    bar.read_with(cx, |bar, _| {
        assert!(!bar.has_blur_for_test(), "a troca limpa o desfoque velho");
        assert!(
            bar.released_for_test() > released_before,
            "a textura velha foi solta"
        );
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("player-bar-blur").is_none(),
            "sem camada do velho"
        );
    })
    .unwrap();
    // O fetch da capa (que falha sem rede) não ressuscita nada.
    cx.executor().timer(Duration::from_secs(2)).await;
    cx.run_until_parked();
    bar.read_with(cx, |bar, _| {
        assert!(!bar.has_blur_for_test(), "a falha não ressuscita o velho");
    });

    // Com Color, nenhum preparo começa (mesmo com capa na faixa).
    let color_server = local_server();
    serve_track(&color_server, "HIGH");
    let color_stream = std::fs::read(fixture_path("long.mp4")).expect("fixture long.mp4");
    let (color_session, color_player) = signed_in_player(
        cx,
        &color_server,
        Box::new(pacing_factory()),
        Arc::new(FakeFetch {
            bytes: color_stream,
            calls: AtomicUsize::new(0),
        }),
    )
    .await;
    let (_color_dir, color_dirs) = test_dirs();
    let (color_window, color_shell) = open_shell_with(
        cx,
        color_session,
        color_player.clone(),
        Settings {
            player_background: PlayerBackground::Color,
            ..Settings::default()
        },
        color_dirs,
        (1200., 800.),
    );
    color_player.update(cx, |player, cx| player.play_ids(&[TrackId(TRACK)], cx));
    cx.condition(&color_player, |player, _| {
        matches!(player.state(), PlayerState::Playing { .. })
    })
    .await;
    cx.run_until_parked();
    let color_bar = color_shell.read_with(cx, |shell, _| shell.player_bar_for_test().clone());
    color_bar.read_with(cx, |bar, _| {
        assert_eq!(bar.prepares_for_test(), 0, "Color não prepara desfoque");
        assert!(!bar.has_blur_for_test(), "Color não pinta desfoque");
    });
    cx.update_window(color_window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("player-bar-blur").is_none(),
            "com Color não há camada"
        );
    })
    .unwrap();
}

/// `options_cover_every_tier_in_order`: o modal oferece os quatro tiers em
/// ordem crescente (Low → High → Lossless → HiResLossless).
#[test]
fn options_cover_every_tier_in_order() {
    assert_eq!(
        crate::shell::quality_pill::quality_options(),
        [
            AudioQuality::Low,
            AudioQuality::High,
            AudioQuality::Lossless,
            AudioQuality::HiResLossless,
        ]
    );
}

/// `quality_modal_applies_choice`: clicar na pílula abre o modal com o
/// título da qualidade REAL e a pedida marcada; Escape e o clique fora
/// fecham sem trocar; clicar numa opção grava nos Ajustes, manda ao
/// `Player` e fecha; o rodapé abre a rota dos Ajustes.
#[gpui_kit::test]
async fn quality_modal_applies_choice(cx: &mut TestAppContext) {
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
    let (_dir, dirs) = test_dirs();
    // A pedida começa em Alta para os cliques provarem cada troca.
    let (window, shell) = open_shell_with(
        cx,
        session,
        player.clone(),
        Settings {
            tidal_quality: AudioQuality::High,
            ..Settings::default()
        },
        dirs,
        (1200., 800.),
    );
    player.update(cx, |player, cx| player.play_ids(&[TrackId(TRACK)], cx));
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { .. })
    })
    .await;

    // Fechado: sem modal na barra.
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("quality-modal").is_none());
    })
    .unwrap();

    // Abre na pílula: o título mostra a REAL (HIGH) e a pedida (Alta) vem
    // marcada.
    click(cx, window, "quality-pill-hit");
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("quality-modal").is_some(), "o modal abriu");
        assert!(
            window.try_find_by_label("Now playing in HIGH").is_some(),
            "o título mostra a real"
        );
        assert!(
            window.try_find_by_label("✓ High").is_some(),
            "a pedida vem marcada"
        );
    })
    .unwrap();

    // Escape fecha sem trocar nada.
    let bar = shell.read_with(cx, |shell, _| shell.player_bar_for_test().clone());
    cx.update_window(window, |_, window, cx| {
        bar.update(cx, |bar, cx| bar.focus_quality(window, cx));
        window.render_frame(cx);
        window.press("escape", cx);
        window.render_frame(cx);
        assert!(
            window.try_find("quality-modal").is_none(),
            "Escape fechou o modal"
        );
    })
    .unwrap();
    shell.read_with(cx, |shell, cx| {
        assert_eq!(
            shell.settings().read(cx).tidal_quality,
            AudioQuality::High,
            "Escape não troca a pedida"
        );
    });

    // Reabre e o clique fora fecha sem trocar.
    click(cx, window, "quality-pill-hit");
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("quality-modal").is_some());
        let bar = window.find("player-bar").bounds();
        let at = point(bar.origin.x + px(10.0), bar.origin.y + px(10.0));
        window.pointer_move(at, None, cx);
        window.pointer_down(at, MouseButton::Left, cx);
        window.pointer_up(at, MouseButton::Left, cx);
        window.render_frame(cx);
        assert!(
            window.try_find("quality-modal").is_none(),
            "o clique fora fechou o modal"
        );
    })
    .unwrap();
    shell.read_with(cx, |shell, cx| {
        assert_eq!(
            shell.settings().read(cx).tidal_quality,
            AudioQuality::High,
            "o clique fora não troca a pedida"
        );
    });

    // Máxima: grava e resolve no player (a troca real prova o `set_quality`).
    click(cx, window, "quality-pill-hit");
    click(cx, window, "quality-option-max");
    shell.read_with(cx, |shell, cx| {
        assert_eq!(
            shell.settings().read(cx).tidal_quality,
            AudioQuality::HiResLossless
        );
    });
    player.read_with(cx, |player, _| {
        assert_eq!(player.quality(), AudioQuality::HiResLossless)
    });

    // Sem perdas: grava, manda ao player e fecha o modal.
    click(cx, window, "quality-pill-hit");
    click(cx, window, "quality-option-lossless");
    shell.read_with(cx, |shell, cx| {
        assert_eq!(
            shell.settings().read(cx).tidal_quality,
            AudioQuality::Lossless
        );
    });
    player.read_with(cx, |player, _| {
        assert_eq!(player.quality(), AudioQuality::Lossless)
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("quality-modal").is_none(),
            "aplicou e fechou"
        );
    })
    .unwrap();

    // O rodapé abre a rota dos Ajustes.
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    click(cx, window, "quality-pill-hit");
    click(cx, window, "quality-modal-settings");
    router.read_with(cx, |router, _| {
        assert_eq!(router.current(), &Route::Settings)
    });
}

/// `quality_modal_link_opens_playback_tab`: com um filtro velho nos
/// Ajustes, o rodapé do modal abre os Ajustes na aba Reprodução com a
/// busca limpa (a seção de qualidade à vista).
#[gpui_kit::test]
async fn quality_modal_link_opens_playback_tab(cx: &mut TestAppContext) {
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
    let (_dir, dirs) = test_dirs();
    let (window, shell) = open_shell_with(
        cx,
        session,
        player.clone(),
        Settings {
            tidal_quality: AudioQuality::High,
            ..Settings::default()
        },
        dirs,
        (1200., 800.),
    );
    player.update(cx, |player, cx| player.play_ids(&[TrackId(TRACK)], cx));
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { .. })
    })
    .await;

    // Um filtro velho nos Ajustes: a qualidade some da vista.
    let router = shell.read_with(cx, |shell, _| shell.router().clone());
    router.update(cx, |router, cx| router.open(Route::Settings, cx));
    typed(cx, window, "settings-filter-input", "xyz");
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("settings-section-quality").is_none(),
            "o filtro velho esconde a qualidade"
        );
    })
    .unwrap();

    // A pílula abre o modal e o rodapé leva à Reprodução limpa.
    click(cx, window, "quality-pill-hit");
    click(cx, window, "quality-modal-settings");
    router.read_with(cx, |router, _| {
        assert_eq!(router.current(), &Route::Settings)
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("settings-section-quality").is_some(),
            "o rodapé abre a Reprodução sem filtro"
        );
    })
    .unwrap();
}

/// `quality_pill_click_toggles_closed`: com o modal aberto, clicar de
/// novo na pílula fecha (o aperto nela não reabre pelo toggle).
#[gpui_kit::test]
async fn quality_pill_click_toggles_closed(cx: &mut TestAppContext) {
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
    let (_dir, dirs) = test_dirs();
    let (window, _shell) = open_shell_with(
        cx,
        session,
        player.clone(),
        Settings::default(),
        dirs,
        (1200., 800.),
    );
    player.update(cx, |player, cx| player.play_ids(&[TrackId(TRACK)], cx));
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { .. })
    })
    .await;

    click(cx, window, "quality-pill-hit");
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("quality-modal").is_some(),
            "a pílula abre o modal"
        );
    })
    .unwrap();

    // O segundo clique na pílula fecha e não reabre.
    click(cx, window, "quality-pill-hit");
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("quality-modal").is_none(),
            "clicar na pílula com o modal aberto fecha"
        );
    })
    .unwrap();

    // E a pílula segue abrindo.
    click(cx, window, "quality-pill-hit");
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("quality-modal").is_some(),
            "a pílula reabre o modal"
        );
    })
    .unwrap();
}

/// `quality_pill_button_metrics`: a pílula da barra mede 40 de altura e
/// ao menos 121 de largura, como no player web.
#[gpui_kit::test]
async fn quality_pill_button_metrics(cx: &mut TestAppContext) {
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
    let (_dir, dirs) = test_dirs();
    let (window, _shell) = open_shell_with(
        cx,
        session,
        player.clone(),
        Settings::default(),
        dirs,
        (1200., 800.),
    );
    player.update(cx, |player, cx| player.play_ids(&[TrackId(TRACK)], cx));
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { .. })
    })
    .await;
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let bounds = window.find("quality-pill-hit").bounds();
        assert_eq!(
            f32::from(bounds.size.height),
            40.0,
            "a pílula da barra tem 40 de altura"
        );
        assert!(
            f32::from(bounds.size.width) >= 121.0,
            "a pílula da barra tem ao menos 121 de largura"
        );
    })
    .unwrap();
}

/// Com o stream tocando, a pílula da barra mostra o formato real que o
/// motor decodificou (o fixture é AAC 16-bit 44.1kHz), não o tier.
#[gpui_kit::test]
async fn quality_pill_shows_stream_format(cx: &mut TestAppContext) {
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
    let (_dir, dirs) = test_dirs();
    let (window, _shell) = open_shell_with(
        cx,
        session,
        player.clone(),
        Settings::default(),
        dirs,
        (1200., 800.),
    );
    player.update(cx, |player, cx| player.play_ids(&[TrackId(TRACK)], cx));
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { .. }) && player.stream_format().is_some()
    })
    .await;
    assert_eq!(
        player.read_with(cx, |player, _| player.stream_format()),
        Some(crate::player::StreamFormat {
            bit_depth: 16,
            sample_rate: 44_100,
        }),
        "o formato do stream chega ao player"
    );
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find("quality-pill-hit").label(),
            Some("16-bit 44.1kHz"),
            "a pílula mostra o formato real"
        );
    })
    .unwrap();
}

/// `quality_pill_keyboard_opens_modal`: com a pílula focada, o Enter
/// abre o modal (o Espaço vale o mesmo).
#[gpui_kit::test]
async fn quality_pill_keyboard_opens_modal(cx: &mut TestAppContext) {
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
    let (_dir, dirs) = test_dirs();
    let (window, shell) = open_shell_with(
        cx,
        session,
        player.clone(),
        Settings::default(),
        dirs,
        (1200., 800.),
    );
    player.update(cx, |player, cx| player.play_ids(&[TrackId(TRACK)], cx));
    cx.condition(&player, |player, _| {
        matches!(player.state(), PlayerState::Playing { .. })
    })
    .await;

    let bar = shell.read_with(cx, |shell, _| shell.player_bar_for_test().clone());
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("quality-modal").is_none());
        bar.update(cx, |bar, cx| bar.focus_pill(window, cx));
        window.render_frame(cx);
        window.press("enter", cx);
        window.render_frame(cx);
        assert!(
            window.try_find("quality-modal").is_some(),
            "o Enter na pílula abre o modal"
        );
    })
    .unwrap();
}
