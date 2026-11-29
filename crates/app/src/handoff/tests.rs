//! Testes da ponte da instância única: o canal de verdade (lock + socket num
//! slot descartável), uma janela de teste e o `Player` sobre saída falsa.

use std::path::PathBuf;
use std::sync::Arc;

use desktop_platform::instance::{self, Reply};
use desktop_platform::paths::AppDirs;
use desktop_platform::secrets::MemoryStore;
use gpui_kit::{
    AnyWindowHandle, AppContext, Context, Entity, IntoElement, Render, TestAppContext, Window,
    WindowOptions, div,
};
use tidalgpui_engine::{Fetch, FetchError};
use tidalgpui_model::{AudioQuality, TrackId};
use tidalgpui_tidal::config::Endpoints;

use audio_out::{Output, OutputError, OutputFactory};

use super::{Handoff, HandoffDeps, attach, request_from_args, startup_link};
use crate::player::{Player, PlayerState};
use crate::router::{Route, Router};
use crate::session::{Session, SessionDeps};
use crate::settings::Settings;
use crate::shell::WindowSlot;

struct FakeFactory;

impl OutputFactory for FakeFactory {
    fn open(&self) -> Result<Box<dyn Output>, OutputError> {
        let (output, _stats) = audio_out::fake::FakeOutput::shared();
        Ok(output)
    }

    fn name(&self) -> &'static str {
        "teste"
    }
}

struct NoFetch;

impl Fetch for NoFetch {
    fn get_bytes(&self, _url: &str) -> Result<Vec<u8>, FetchError> {
        Err(FetchError::Permanent("sem stream nos testes".into()))
    }
}

/// Uma janela que só existe para ser focada.
struct Blank;

impl Render for Blank {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// O que um teste precisa: o slot do canal, o player (sem sessão: o play
/// fica pendente, sem rede), o roteador, duas janelas e o `Handoff`.
struct Fixture {
    _temp: tempfile::TempDir,
    slot: PathBuf,
    player: Entity<Player>,
    settings: Entity<Settings>,
    router: Entity<Router>,
    /// A janela do app (a primeira aberta).
    app_window: AnyWindowHandle,
    _handoff: Handoff,
}

fn fixture(cx: &mut TestAppContext) -> Fixture {
    cx.executor().allow_parking();
    let temp = tempfile::tempdir().expect("diretório temporário");
    // Nome curto: o caminho de um socket Unix tem ~104 bytes no macOS.
    let slot = temp.path().join("gp-handoff");
    let guard = instance::claim_in(&slot, "tidalgpui-test").expect("slot livre");

    let session = cx.update(|cx| {
        cx.new(|cx| {
            Session::new(
                SessionDeps {
                    store: Arc::new(MemoryStore::default()),
                    settings: Settings::default(),
                    endpoints: Endpoints::default(),
                    user_agent: "TidalGPUI-teste/0.1".into(),
                },
                cx,
            )
        })
    });
    let player = cx.update(|cx| {
        cx.new(|cx| {
            Player::with_parts(
                Box::new(FakeFactory),
                Arc::new(NoFetch),
                session,
                AudioQuality::Lossless,
                cx,
            )
        })
    });
    let router = cx.update(|cx| cx.new(|cx| Router::new(Route::Home, cx)));
    let settings = cx.update(|cx| cx.new(|_| Settings::default()));
    let dirs = Some(AppDirs::under(temp.path()));
    let app_window: AnyWindowHandle = cx.update(|cx| {
        cx.open_window(WindowOptions::default(), |_, cx| cx.new(|_| Blank))
            .expect("janela de teste")
            .into()
    });
    let handoff = {
        let slot = WindowSlot::new(app_window);
        cx.update(|cx| {
            attach(
                guard,
                HandoffDeps {
                    player: player.clone(),
                    settings: settings.clone(),
                    dirs,
                    router: router.clone(),
                    window: slot,
                },
                None,
                cx,
            )
        })
    };
    Fixture {
        _temp: temp,
        slot,
        player,
        settings,
        router,
        app_window,
        _handoff: handoff,
    }
}

/// Um cliente (a "segunda instância") pede um verbo pelo socket.
fn send(fixture: &Fixture, request: &str) -> Reply {
    instance::send_in(&fixture.slot, request).expect("a primeira instância responde")
}

/// `--play`/link da segunda instância chega ao `Player` da primeira.
#[gpui_kit::test]
async fn second_instance_play_uri_reaches_player(cx: &mut TestAppContext) {
    // #given
    let fixture = fixture(cx);
    let request = request_from_args(&["--play".into(), "77646168".into()]).expect("verbo");
    assert_eq!(request, "play-uri tidal:track:77646168");

    // #when
    assert_eq!(send(&fixture, &request), Reply::Ok);

    // #then
    // Sem sessão o play fica pendente e o player não notifica: lê o estado.
    for _ in 0..200 {
        let loading = fixture.player.read_with(cx, |player, _| {
            matches!(player.state(), PlayerState::Loading { id } if *id == TrackId(77_646_168))
        });
        if loading {
            return;
        }
        cx.executor()
            .timer(std::time::Duration::from_millis(10))
            .await;
    }
    panic!("o play-uri não chegou ao player");
}

/// `--play a,b` na segunda instância toca o mesmo que na primeira: a lista
/// inteira, num play só (um `play-uri` por faixa substituiria a anterior e
/// sobraria a última).
#[gpui_kit::test]
async fn second_instance_play_list_reaches_player_whole(cx: &mut TestAppContext) {
    // #given
    let fixture = fixture(cx);
    let request = request_from_args(&["--play".into(), "77646168,1".into(), "--play=2".into()])
        .expect("verbo");

    // #when
    assert_eq!(send(&fixture, &request), Reply::Ok);

    // #then: sem sessão a lista fica pendente, inteira e em ordem
    let expected = vec![TrackId(77_646_168), TrackId(1), TrackId(2)];
    for _ in 0..200 {
        let pending = fixture
            .player
            .read_with(cx, |player, _| player.pending_for_test());
        if pending.as_ref() == Some(&expected) {
            return;
        }
        cx.executor()
            .timer(std::time::Duration::from_millis(10))
            .await;
    }
    panic!("a lista do --play não chegou ao player");
}

/// Um link `tidal:` abre a página da rota; busca abre a rota de busca com o
/// texto depois do tipo.
#[gpui_kit::test]
async fn links_and_searches_reach_the_router(cx: &mut TestAppContext) {
    // #given
    let fixture = fixture(cx);

    // #when
    assert_eq!(
        send(&fixture, "open-link tidal://album/77646168"),
        Reply::Ok
    );

    // #then
    cx.condition(
        &fixture.router,
        |router, _| matches!(router.current(), Route::Album(id) if id.0 == 77_646_168),
    )
    .await;

    // #when: o texto livre carrega espaços; só o primeiro separa o tipo
    assert_eq!(send(&fixture, "play-search artist soda stereo"), Reply::Ok);

    // #then
    cx.condition(&fixture.router, |router, _| {
        *router.current()
            == Route::Search {
                query: "soda stereo".into(),
            }
    })
    .await;
}

/// `show` traz a janela do app para a frente de outra janela ativa.
#[gpui_kit::test]
async fn show_focuses_window(cx: &mut TestAppContext) {
    // #given: a janela do app não é a ativa
    let fixture = fixture(cx);
    assert_ne!(cx.update(|cx| cx.active_window()), Some(fixture.app_window));

    // #when
    assert_eq!(send(&fixture, "show"), Reply::Ok);

    // #then
    for _ in 0..200 {
        if cx.update(|cx| cx.active_window()) == Some(fixture.app_window) {
            return;
        }
        cx.executor()
            .timer(std::time::Duration::from_millis(10))
            .await;
    }
    panic!("a janela do app não veio para a frente");
}

/// O estado do player vira o snapshot tab-separado do `nowplaying`.
#[gpui_kit::test]
async fn nowplaying_reports_stopped_until_something_plays(cx: &mut TestAppContext) {
    // #given
    let fixture = fixture(cx);

    // #then
    assert_eq!(
        send(&fixture, "nowplaying"),
        Reply::NowPlaying("stopped".into())
    );
}

#[test]
fn play_search_and_links_come_from_the_command_line() {
    let args = |list: &[&str]| list.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();

    assert_eq!(
        request_from_args(&args(&["tidal://album/77646168"])).as_deref(),
        Some("open-link tidal://album/77646168")
    );
    assert_eq!(
        request_from_args(&args(&["https://tidal.com/browse/artist/3346"])).as_deref(),
        Some("open-link https://tidal.com/browse/artist/3346")
    );
    assert_eq!(
        request_from_args(&args(&["tidaLuna://login-callback?code=1"])).as_deref(),
        Some("open-link tidaLuna://login-callback?code=1")
    );
    assert_eq!(
        request_from_args(&args(&["--play=42"])).as_deref(),
        Some("play-uri tidal:track:42")
    );
    assert_eq!(request_from_args(&args(&["--play", "x,y"])), None);
    assert_eq!(request_from_args(&args(&["--verbose", "file.mp3"])), None);
    assert_eq!(request_from_args(&[]), None);
    assert_eq!(
        startup_link(&args(&["--x", "tidal:album:7"])).as_deref(),
        Some("tidal:album:7")
    );
}

/// O mudo do tray/remoto é o mesmo da barra: mudo na barra e o `mute`
/// remoto devolve o volume de antes, sem ficar preso no zero.
#[gpui_kit::test]
async fn tray_mute_after_bar_mute_unmutes_to_previous_volume(cx: &mut TestAppContext) {
    // #given
    let fixture = fixture(cx);
    fixture.player.update(cx, |player, cx| {
        player.volume(0.8, cx);
        player.toggle_mute(cx);
    });
    assert_eq!(fixture.player.read_with(cx, |p, _| p.volume_level()), 0.0);

    // #when
    assert_eq!(send(&fixture, "mute"), Reply::Ok);

    // #then
    for _ in 0..200 {
        cx.run_until_parked();
        if fixture.player.read_with(cx, |p, _| p.volume_level()) > 0.0 {
            break;
        }
        cx.executor()
            .timer(std::time::Duration::from_millis(10))
            .await;
    }
    let level = fixture.player.read_with(cx, |p, _| p.volume_level());
    assert!((level - 0.8).abs() < 1e-6, "volume restaurado: {level}");
}

/// Mutar pela bandeja/segunda instância grava o de antes no settings: fechar
/// assim volta mutado em vez de cair no padrão de 50% do primeiro unmute.
#[gpui_kit::test]
async fn tray_mute_persists_for_restart(cx: &mut TestAppContext) {
    // #given: tocando a 0.8, sem nada guardado.
    let fixture = fixture(cx);
    fixture.player.update(cx, |player, cx| {
        player.volume(0.8, cx);
    });
    assert_eq!(
        fixture.settings.read_with(cx, |s, _| s.volume_before_mute),
        None
    );

    // #when: o verbo chega como chegaria da bandeja.
    assert_eq!(send(&fixture, "mute"), Reply::Ok);
    for _ in 0..200 {
        cx.run_until_parked();
        if fixture.player.read_with(cx, |p, _| p.volume_level()) == 0.0 {
            break;
        }
        cx.executor()
            .timer(std::time::Duration::from_millis(10))
            .await;
    }

    // #then: mutou e o settings guardou o de antes.
    assert_eq!(fixture.player.read_with(cx, |p, _| p.volume_level()), 0.0);
    let saved = fixture.settings.read_with(cx, |s, _| s.volume_before_mute);
    assert_eq!(saved, Some(0.8), "o mudo persiste: {saved:?}");

    // #and: desmutar limpa o guardado.
    assert_eq!(send(&fixture, "mute"), Reply::Ok);
    for _ in 0..200 {
        cx.run_until_parked();
        if fixture.player.read_with(cx, |p, _| p.volume_level()) > 0.0 {
            break;
        }
        cx.executor()
            .timer(std::time::Duration::from_millis(10))
            .await;
    }
    assert_eq!(
        fixture.settings.read_with(cx, |s, _| s.volume_before_mute),
        None,
        "o unmute limpa o guardado"
    );
}
