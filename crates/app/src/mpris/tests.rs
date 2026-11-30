//! Testes do MPRIS: a camada pura (estado → propriedades, comandos → ações)
//! sobre um `Player` real de saída falsa, sem barramento; o teste com
//! barramento é `#[ignore]` (precisa de `dbus-run-session`).

use std::sync::Arc;
use std::time::{Duration, Instant};

use desktop_platform::secrets::MemoryStore;
use gpui_kit::{AppContext, Entity, TestAppContext};
use tidalgpui_engine::{Fetch, FetchError, RepeatMode};
use tidalgpui_model::{
    AlbumId, AlbumRef, ArtistId, ArtistRef, AudioQuality, Image, Track, TrackId,
};
use tidalgpui_tidal::config::Endpoints;

use audio_out::{Output, OutputError, OutputFactory};

use super::{
    Action, Command, Publisher, Snapshot, Stamped, Status, art_url, changed_properties, metadata,
    resolve,
};
use crate::player::{Player, PlayerState};
use crate::session::{Session, SessionDeps};
use crate::settings::Settings;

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

pub(crate) fn player(cx: &mut TestAppContext) -> Entity<Player> {
    player_in(cx, None)
}

/// O mesmo player, com um dir de state (a sessão de fila grava nele).
pub(crate) fn player_in(
    cx: &mut TestAppContext,
    state_dir: Option<std::path::PathBuf>,
) -> Entity<Player> {
    cx.executor().allow_parking();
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
    cx.update(|cx| {
        cx.new(|cx| {
            Player::with_parts_in(
                Box::new(FakeFactory),
                Arc::new(NoFetch),
                session,
                AudioQuality::Lossless,
                state_dir,
                cx,
            )
        })
    })
}

fn track(id: u64, cover: Option<&str>) -> Track {
    Track {
        id: TrackId(id),
        title: format!("Faixa {id}"),
        version: None,
        duration_secs: 200,
        track_number: 1,
        volume_number: 1,
        explicit: false,
        ai: false,
        artists: vec![
            ArtistRef {
                id: ArtistId(1),
                name: "Tyler, The Creator".into(),
                picture: None,
            },
            ArtistRef {
                id: ArtistId(2),
                name: "Outra".into(),
                picture: None,
            },
        ],
        album: Some(AlbumRef {
            id: AlbumId(9),
            title: "Álbum".into(),
            cover: cover.map(|uuid| Image(uuid.into())),
        }),
        quality: None,
        streamable: true,
        isrc: None,
        date_added: None,
        added_by: None,
    }
}

pub(crate) fn playing(id: u64, paused: bool) -> PlayerState {
    PlayerState::Playing {
        id: TrackId(id),
        paused,
        position_secs: 30.0,
        duration_secs: 200,
        actual_quality: AudioQuality::Lossless,
    }
}

pub(crate) fn seed(cx: &mut TestAppContext, player: &Entity<Player>, state: PlayerState, id: u64) {
    cx.update(|cx| {
        player.update(cx, |p, _| {
            p.seed_for_test(state, Some(&track(id, Some("aa-bb"))))
        });
    });
}

fn build(
    cx: &mut TestAppContext,
    publisher: &mut Publisher,
    player: &Entity<Player>,
    at: Instant,
) -> Snapshot {
    cx.update(|cx| publisher.build(player.read(cx), at))
}

fn string(value: &zbus::zvariant::OwnedValue) -> String {
    String::try_from(value.clone()).expect("string")
}

#[gpui_kit::test]
async fn mpris_state_follows_player(cx: &mut TestAppContext) {
    // #given: nada tocando
    let player = player(cx);
    let mut publisher = Publisher::new();
    let now = Instant::now();
    let idle = build(cx, &mut publisher, &player, now);
    // #then: parado, sem faixa — e sem fingir que pode tocar/buscar
    assert_eq!(idle.status, Status::Stopped);
    assert!(!super::can_play(&idle) && !super::can_seek(&idle) && !super::can_go(&idle));

    // #when: tocando a faixa 7
    seed(cx, &player, playing(7, false), 7);
    let on = build(cx, &mut publisher, &player, now);
    // #then: o status, a faixa e os metadados seguem o player
    assert_eq!(on.status, Status::Playing);
    let meta = metadata(&on);
    match &*meta["mpris:trackid"] {
        zbus::zvariant::Value::ObjectPath(path) => {
            assert_eq!(path.as_str(), "/com/tidalgpui/track/7");
        }
        other => panic!("trackid deve ser object path, veio {other:?}"),
    }
    assert_eq!(string(&meta["xesam:title"]), "Faixa 7");
    assert_eq!(string(&meta["xesam:album"]), "Álbum");
    assert_eq!(string(&meta["xesam:url"]), "tidal:track:7");
    assert_eq!(
        Vec::<String>::try_from(meta["xesam:artist"].clone()).expect("artistas"),
        vec!["Tyler, The Creator", "Outra"],
        "os artistas vão um a um, sem remendar a vírgula do nome"
    );
    assert_eq!(
        i64::try_from(&meta["mpris:length"]).expect("µs"),
        200_000_000
    );
    assert!(super::can_play(&on) && super::can_seek(&on) && super::can_go(&on));
    let changed: Vec<&str> = changed_properties(&idle, &on)
        .iter()
        .map(|(name, _)| *name)
        .collect();
    for name in ["PlaybackStatus", "Metadata", "CanPlay", "CanSeek"] {
        assert!(changed.contains(&name), "{name} em {changed:?}");
    }
    assert!(!changed.contains(&"Position"), "Position nunca por sinal");

    // #when: pausa — e carregando também lê como pausado
    seed(cx, &player, playing(7, true), 7);
    let paused = build(cx, &mut publisher, &player, now);
    assert_eq!(paused.status, Status::Paused);
    seed(cx, &player, PlayerState::Loading { id: TrackId(7) }, 7);
    assert_eq!(
        build(cx, &mut publisher, &player, now).status,
        Status::Paused
    );
    let only: Vec<&str> = changed_properties(&on, &paused)
        .iter()
        .map(|(name, _)| *name)
        .collect();
    assert_eq!(only, ["PlaybackStatus"], "só o que mudou");

    // #then: volume, shuffle e repeat saem do player; a posição é ao vivo
    cx.update(|cx| {
        player.update(cx, |p, cx| {
            p.volume(0.5, cx);
            p.set_shuffle(true, cx);
            p.set_repeat(RepeatMode::Context, cx);
        });
    });
    seed(cx, &player, playing(7, false), 7);
    let later = build(cx, &mut publisher, &player, now);
    assert_eq!((later.volume, later.shuffle), (0.5, true));
    assert_eq!(super::loop_status(later.repeat), "Playlist");
    assert_eq!(later.position_us(now), 30_000_000);
    assert_eq!(
        later.position_us(now + Duration::from_secs(2)),
        32_000_000,
        "tocando, a posição anda sem tique"
    );
    assert_eq!(
        paused.position_us(now + Duration::from_secs(2)),
        30_000_000,
        "pausado, ela fica"
    );
}

#[gpui_kit::test]
async fn seeked_signal_on_seek(cx: &mut TestAppContext) {
    // #given
    let player = player(cx);
    let mut publisher = Publisher::new();
    seed(cx, &player, playing(7, false), 7);
    let now = Instant::now();
    let before = build(cx, &mut publisher, &player, now);

    // #when: sem seek
    let again = build(cx, &mut publisher, &player, now);
    // #then: nada anunciado
    assert_eq!(again.seeked, before.seeked);

    // #when: seek para 42 s
    cx.update(|cx| player.update(cx, |p, cx| p.seek(42.0, cx)));
    let after = build(cx, &mut publisher, &player, now);
    // #then: Seeked pendente com o destino em µs, e a posição já é o destino
    assert_eq!(after.seeked, before.seeked + 1);
    assert_eq!(after.seeked_us, 42_000_000);
    assert_eq!(after.position_us(now), 42_000_000);
    // #then: Seeked não é propriedade: o PropertiesChanged não o carrega
    assert!(
        changed_properties(&before, &after)
            .iter()
            .all(|(name, _)| *name != "Position")
    );
}

#[test]
fn set_position_filters_foreign_trackid() {
    // #given: a faixa 7 tocando
    let now = Instant::now();
    let mut snapshot = Snapshot::new(now);
    snapshot.status = Status::Playing;
    snapshot.track = Some(crate::player::CurrentTrack {
        id: TrackId(7),
        title: "t".into(),
        artists: vec!["a".into()],
        album: None,
        cover: None,
        duration_secs: 200,
    });
    let ask = |track: &str, position_us: i64| {
        resolve(
            &Stamped {
                command: Command::SetPosition {
                    track: track.into(),
                    position_us,
                },
                epoch: snapshot.epoch,
            },
            &snapshot,
            now,
        )
    };
    // #then: a faixa certa salta
    assert_eq!(
        ask("/com/tidalgpui/track/7", 60_000_000),
        Some(Action::Seek(60.0))
    );
    // #then: outra faixa, o NoTrack e posições fora da faixa são ignorados
    assert_eq!(ask("/com/tidalgpui/track/8", 60_000_000), None);
    assert_eq!(
        ask("/org/mpris/MediaPlayer2/TrackList/NoTrack", 60_000_000),
        None
    );
    assert_eq!(ask("/com/tidalgpui/track/7", -1), None);
    assert_eq!(ask("/com/tidalgpui/track/7", 201_000_000), None);
}

#[gpui_kit::test]
async fn commands_apply_with_generation(cx: &mut TestAppContext) {
    // #given: a faixa 7 tocando; o cliente a vê e pede "próxima" e "buscar"
    let player = player(cx);
    let mut publisher = Publisher::new();
    seed(cx, &player, playing(7, false), 7);
    let now = Instant::now();
    let seen = build(cx, &mut publisher, &player, now);
    let stamp = |command: Command, epoch: u64| Stamped { command, epoch };
    assert_eq!(
        resolve(&stamp(Command::Next, seen.epoch), &seen, now),
        Some(Action::Next),
        "faixa corrente: vale"
    );

    // #when: a faixa acaba e a 8 entra antes de o comando chegar
    seed(cx, &player, playing(8, false), 8);
    let current = build(cx, &mut publisher, &player, now);
    assert_ne!(current.epoch, seen.epoch, "faixa nova, época nova");

    // #then: os comandos mirados na faixa velha caem...
    for command in [
        Command::Next,
        Command::Previous,
        Command::Stop,
        Command::Seek(5_000_000),
        Command::SetPosition {
            track: "/com/tidalgpui/track/8".into(),
            position_us: 1,
        },
    ] {
        assert_eq!(
            resolve(&stamp(command.clone(), seen.epoch), &current, now),
            None,
            "{command:?} de época velha"
        );
    }
    // #then: ...os que não miram faixa seguem valendo, e o fresco também
    assert_eq!(
        resolve(&stamp(Command::PlayPause, seen.epoch), &current, now),
        Some(Action::Toggle)
    );
    assert_eq!(
        resolve(&stamp(Command::SetVolume(2.0), seen.epoch), &current, now),
        Some(Action::Volume(1.0))
    );
    assert_eq!(
        resolve(&stamp(Command::Next, current.epoch), &current, now),
        Some(Action::Next)
    );
    // #then: buscar além do fim pula para a próxima; antes do início, zero
    assert_eq!(
        resolve(
            &stamp(Command::Seek(1_000_000_000), current.epoch),
            &current,
            now
        ),
        Some(Action::Next)
    );
    assert_eq!(
        resolve(
            &stamp(Command::Seek(-1_000_000_000), current.epoch),
            &current,
            now
        ),
        Some(Action::Seek(0.0))
    );
    // #then: sem faixa, play/pause não fingem
    let idle = Snapshot::new(now);
    assert_eq!(resolve(&stamp(Command::Play, idle.epoch), &idle, now), None);
    assert_eq!(
        resolve(&stamp(Command::Quit, idle.epoch), &idle, now),
        Some(Action::Quit)
    );
}

#[gpui_kit::test]
async fn art_url_points_to_cover(cx: &mut TestAppContext) {
    // #given: uma faixa com capa e outra sem
    let player = player(cx);
    let mut publisher = Publisher::new();
    seed(cx, &player, playing(7, false), 7);
    let now = Instant::now();
    let snapshot = build(cx, &mut publisher, &player, now);
    // #then: a URL é a da capa do álbum a 640
    let url = art_url(snapshot.track.as_ref().expect("faixa")).expect("capa");
    assert_eq!(url, "https://resources.tidal.com/images/aa/bb/640x640.jpg");
    assert_eq!(string(&metadata(&snapshot)["mpris:artUrl"]), url);

    // #when: a faixa não tem capa
    cx.update(|cx| {
        player.update(cx, |p, _| {
            p.seed_for_test(playing(9, false), Some(&track(9, None)))
        });
    });
    let bare = build(cx, &mut publisher, &player, now);
    // #then: sem artUrl no mapa (nada de URL inventada)
    assert!(!metadata(&bare).contains_key("mpris:artUrl"));
}

/// No barramento de verdade: sobe o servidor, um cliente lê propriedades e
/// chama `PlayPause` (o comando chega carimbado). Precisa de sessão D-Bus:
/// `dbus-run-session -- cargo test -p tidalgpui mpris::tests::bus -- --ignored`.
#[test]
#[ignore = "precisa de um barramento de sessão (dbus-run-session)"]
fn bus_serves_properties_and_commands() {
    use std::sync::Mutex;

    let now = Instant::now();
    let mut snapshot = Snapshot::new(now);
    snapshot.status = Status::Paused;
    snapshot.epoch = 3;
    let shared = Arc::new(Mutex::new(snapshot));
    let (command_tx, command_rx) = async_channel::bounded(8);
    let (_wake_tx, wake_rx) = async_channel::bounded(1);
    super::spawn_service(Arc::clone(&shared), command_tx, wake_rx).expect("thread");

    let connection = zbus::blocking::Connection::session().expect("sessão D-Bus");
    let proxy = zbus::blocking::Proxy::new(
        &connection,
        super::BUS_NAME,
        super::OBJECT_PATH,
        super::PLAYER_IFACE,
    );
    // O nome demora a aparecer: tenta por até 3 s.
    let deadline = Instant::now() + Duration::from_secs(3);
    let proxy = loop {
        match &proxy {
            Ok(proxy) if proxy.get_property::<String>("PlaybackStatus").is_ok() => break proxy,
            _ if Instant::now() > deadline => panic!("o nome MPRIS não apareceu"),
            _ => std::thread::sleep(Duration::from_millis(50)),
        }
    };
    assert_eq!(
        proxy
            .get_property::<String>("PlaybackStatus")
            .expect("status"),
        "Paused"
    );
    proxy.call_method("PlayPause", &()).expect("PlayPause");
    let stamped = command_rx.recv_blocking().expect("comando");
    assert_eq!(
        stamped,
        Stamped {
            command: Command::PlayPause,
            epoch: 3
        }
    );
}
