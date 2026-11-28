//! MPRIS no Linux: o app aparece no D-Bus como `org.mpris.MediaPlayer2.tidalgpui`,
//! e é por ele que as teclas de mídia do KDE/GNOME (e `playerctl`, widgets,
//! telas de bloqueio) chegam — sem hook de tecla próprio.
//!
//! O servidor (zbus, D-Bus puro Rust) mora numa thread própria, fora da
//! thread do GPUI, como o logind em `power.rs`:
//!
//! - **estado → D-Bus (push)**: um observador do [`Player`] monta um
//!   [`Snapshot`] a cada mudança e o guarda num slot compartilhado; a thread
//!   do servidor, acordada por um canal de capacidade 1 (acordes seguidos
//!   coalescem), compara com o último publicado e emite `PropertiesChanged`
//!   só do que mudou, mais `Seeked` quando o motor saltou. `Position` NUNCA
//!   vai em `PropertiesChanged` (a spec): é lida ao vivo, extrapolada do
//!   último tique enquanto toca.
//! - **D-Bus → app (pull)**: cada método vira um [`Stamped`] (comando +
//!   a *época* da faixa que o cliente viu) num canal; uma tarefa do primeiro
//!   plano o drena e o [`resolve`] decide a [`Action`]. Comando aimed numa
//!   faixa que já não é a corrente (época velha) é descartado — o clique
//!   atrasado numa faixa que acabou não pula a seguinte.
//!
//! A camada de decisão ([`Snapshot`], [`resolve`], [`metadata`],
//! [`changed_properties`]) é pura e testada sem barramento.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use gpui_kit::{AnyWindowHandle, App, Entity, Subscription, Task};
use tidalgpui_engine::RepeatMode;
use tidalgpui_model::TrackId;
use zbus::zvariant::{ObjectPath, OwnedValue, Value};

use crate::player::{CurrentTrack, Player, PlayerState};
use crate::shell::WindowSlot;

/// O nome no barramento (uma instância só: a segunda sai antes, na instância
/// única).
const BUS_NAME: &str = "org.mpris.MediaPlayer2.tidalgpui";
const OBJECT_PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER_IFACE: &str = "org.mpris.MediaPlayer2.Player";
/// O `.desktop` do app (o da T2).
const DESKTOP_ENTRY: &str = "tidalgpui";
/// O prefixo do object path de cada faixa (`/com/tidalgpui/track/<id>`): o
/// `tidal:track:<id>` não é um object path válido, e vai em `xesam:url`.
const TRACK_PATH: &str = "/com/tidalgpui/track/";
/// O "sem faixa" da spec.
const NO_TRACK: &str = "/org/mpris/MediaPlayer2/TrackList/NoTrack";
/// O tamanho de capa válido do TIDAL para álbum.
const ART_SIZE: u32 = 640;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    Playing,
    Paused,
    Stopped,
}

impl Status {
    fn as_str(self) -> &'static str {
        match self {
            Status::Playing => "Playing",
            Status::Paused => "Paused",
            Status::Stopped => "Stopped",
        }
    }
}

/// O que o D-Bus mostra do player, num instante.
#[derive(Clone, Debug)]
pub(crate) struct Snapshot {
    status: Status,
    repeat: RepeatMode,
    shuffle: bool,
    volume: f64,
    track: Option<CurrentTrack>,
    /// A posição no instante `at` (o último tique do player).
    position_secs: f64,
    at: Instant,
    /// Muda a cada faixa nova: o carimbo dos comandos.
    epoch: u64,
    /// Quantos seeks já foram anunciados e o destino do último (µs).
    seeked: u64,
    seeked_us: i64,
}

impl Snapshot {
    fn new(now: Instant) -> Self {
        Self {
            status: Status::Stopped,
            repeat: RepeatMode::Off,
            shuffle: false,
            volume: 1.0,
            track: None,
            position_secs: 0.0,
            at: now,
            epoch: 0,
            seeked: 0,
            seeked_us: 0,
        }
    }

    /// `mpris:length` em µs.
    fn length_us(&self) -> i64 {
        self.track
            .as_ref()
            .map_or(0, |track| i64::from(track.duration_secs) * 1_000_000)
    }

    /// A posição ao vivo (µs): extrapola do último tique enquanto toca, sem
    /// passar da duração.
    pub(crate) fn position_us(&self, now: Instant) -> i64 {
        let mut secs = self.position_secs;
        if self.status == Status::Playing {
            secs += now.saturating_duration_since(self.at).as_secs_f64();
        }
        let us = (secs * 1e6) as i64;
        match self.length_us() {
            0 => us.max(0),
            length => us.clamp(0, length),
        }
    }

    /// O object path da faixa corrente.
    fn track_path(&self) -> Option<String> {
        self.track
            .as_ref()
            .map(|track| format!("{TRACK_PATH}{}", track.id.0))
    }

    fn has_track(&self) -> bool {
        self.track.is_some()
    }
}

/// Monta [`Snapshot`]s do [`Player`] guardando o que o player não guarda: a
/// época das faixas e o contador de seeks anunciados.
pub(crate) struct Publisher {
    epoch: u64,
    last_track: Option<TrackId>,
    seen_seek: Option<u64>,
    seeked: u64,
    seeked_us: i64,
    /// O destino do último seek e a posição velha do player de antes dele.
    after_seek: Option<(f64, f64)>,
}

impl Publisher {
    pub(crate) fn new() -> Self {
        Self {
            epoch: 0,
            last_track: None,
            seen_seek: None,
            seeked: 0,
            seeked_us: 0,
            after_seek: None,
        }
    }

    pub(crate) fn build(&mut self, player: &Player, now: Instant) -> Snapshot {
        let track = player.mpris_track();
        let id = track.as_ref().map(|track| track.id);
        if id != self.last_track {
            self.last_track = id;
            self.epoch += 1;
        }
        let (seq, target) = player.seek_mark();
        let raw = player.position_secs();
        // O primeiro retrato só aprende a sequência: seeks de antes de o
        // MPRIS existir não são anunciados.
        if self.seen_seek.is_some_and(|seen| seen != seq) {
            self.seeked += 1;
            self.seeked_us = (target * 1e6) as i64;
            self.after_seek = Some((target, raw));
        }
        self.seen_seek = Some(seq);
        // Até o próximo tique do player trazer a posição do motor, o destino
        // do seek é a posição.
        let mut position_secs = match self.after_seek {
            Some((target, stale)) if raw == stale => target,
            _ => {
                self.after_seek = None;
                raw
            }
        };
        let status = match player.state() {
            PlayerState::Playing { paused: false, .. } => Status::Playing,
            // Carregando lê como pausado (a faixa é a corrente, o som ainda não).
            PlayerState::Playing { paused: true, .. } | PlayerState::Loading { .. } => {
                Status::Paused
            }
            PlayerState::Idle | PlayerState::Notice(_) => Status::Stopped,
        };
        if !matches!(player.state(), PlayerState::Playing { .. }) {
            position_secs = 0.0;
        }
        Snapshot {
            status,
            repeat: player.repeat(),
            shuffle: player.shuffle(),
            volume: f64::from(player.volume_level()),
            track,
            position_secs,
            at: now,
            epoch: self.epoch,
            seeked: self.seeked,
            seeked_us: self.seeked_us,
        }
    }
}

/// O mapa `Metadata` do MPRIS.
pub(crate) fn metadata(snapshot: &Snapshot) -> HashMap<String, OwnedValue> {
    let mut map = HashMap::new();
    let Some(track) = &snapshot.track else {
        let path = ObjectPath::try_from(NO_TRACK).expect("object path fixo");
        map.insert("mpris:trackid".to_owned(), owned(path));
        return map;
    };
    let path = snapshot.track_path().expect("há faixa");
    let path = ObjectPath::try_from(path).expect("object path de id numérico");
    map.insert("mpris:trackid".to_owned(), owned(path));
    map.insert("mpris:length".to_owned(), owned(snapshot.length_us()));
    map.insert("xesam:title".to_owned(), owned(track.title.clone()));
    map.insert("xesam:artist".to_owned(), owned(track.artists.clone()));
    map.insert(
        "xesam:url".to_owned(),
        owned(format!("tidal:track:{}", track.id.0)),
    );
    if let Some(album) = &track.album {
        map.insert("xesam:album".to_owned(), owned(album.clone()));
    }
    if let Some(url) = art_url(track) {
        map.insert("mpris:artUrl".to_owned(), owned(url));
    }
    map
}

/// A capa da faixa (a do álbum) num tamanho válido do TIDAL.
pub(crate) fn art_url(track: &CurrentTrack) -> Option<String> {
    track
        .cover
        .as_ref()
        .map(|cover| cover.url(ART_SIZE, ART_SIZE))
}

fn owned<'a, T: Into<Value<'a>>>(value: T) -> OwnedValue {
    OwnedValue::try_from(value.into()).expect("valor sem fd")
}

fn loop_status(repeat: RepeatMode) -> &'static str {
    match repeat {
        RepeatMode::Off => "None",
        RepeatMode::Track => "Track",
        RepeatMode::Context => "Playlist",
    }
}

/// As propriedades do player que mudaram de `old` para `new` — o corpo do
/// `PropertiesChanged`. `Position` nunca entra (a spec manda `Seeked`).
pub(crate) fn changed_properties(
    old: &Snapshot,
    new: &Snapshot,
) -> Vec<(&'static str, OwnedValue)> {
    let mut changed = Vec::new();
    if old.status != new.status {
        changed.push(("PlaybackStatus", owned(new.status.as_str())));
    }
    if old.repeat != new.repeat {
        changed.push(("LoopStatus", owned(loop_status(new.repeat))));
    }
    if old.shuffle != new.shuffle {
        changed.push(("Shuffle", owned(new.shuffle)));
    }
    if old.volume != new.volume {
        changed.push(("Volume", owned(new.volume)));
    }
    if old.track != new.track {
        changed.push(("Metadata", owned(zbus::zvariant::Dict::from(metadata(new)))));
    }
    for (name, was, now) in [
        ("CanGoNext", can_go(old), can_go(new)),
        ("CanGoPrevious", can_go(old), can_go(new)),
        ("CanPlay", can_play(old), can_play(new)),
        ("CanPause", can_pause(old), can_pause(new)),
        ("CanSeek", can_seek(old), can_seek(new)),
    ] {
        if was != now {
            changed.push((name, owned(now)));
        }
    }
    changed
}

fn can_go(snapshot: &Snapshot) -> bool {
    snapshot.has_track()
}

fn can_play(snapshot: &Snapshot) -> bool {
    snapshot.has_track()
}

fn can_pause(snapshot: &Snapshot) -> bool {
    snapshot.has_track()
}

/// Só se busca numa faixa que está de pé (tocando ou pausada): carregando,
/// o motor ainda não tem o que saltar.
fn can_seek(snapshot: &Snapshot) -> bool {
    snapshot.has_track() && snapshot.status != Status::Stopped
}

/// O que um cliente D-Bus pediu.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Command {
    Raise,
    Quit,
    Play,
    Pause,
    PlayPause,
    Stop,
    Next,
    Previous,
    /// `Seek(offset_µs)`.
    Seek(i64),
    /// `SetPosition(track_id, position_µs)`.
    SetPosition {
        track: String,
        position_us: i64,
    },
    SetVolume(f64),
    SetLoop(RepeatMode),
    SetShuffle(bool),
}

impl Command {
    /// O nome da variante, sem o que o cliente mandou: o que vai ao log.
    fn name(&self) -> &'static str {
        match self {
            Command::Raise => "Raise",
            Command::Quit => "Quit",
            Command::Play => "Play",
            Command::Pause => "Pause",
            Command::PlayPause => "PlayPause",
            Command::Stop => "Stop",
            Command::Next => "Next",
            Command::Previous => "Previous",
            Command::Seek(_) => "Seek",
            Command::SetPosition { .. } => "SetPosition",
            Command::SetVolume(_) => "SetVolume",
            Command::SetLoop(_) => "SetLoop",
            Command::SetShuffle(_) => "SetShuffle",
        }
    }
}

/// O comando e a época da faixa que o cliente via quando o pediu.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Stamped {
    pub(crate) command: Command,
    pub(crate) epoch: u64,
}

/// O que o [`Player`] (ou a janela) faz.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Action {
    Raise,
    Quit,
    Resume,
    Pause,
    Toggle,
    Stop,
    Next,
    Previous,
    Seek(f64),
    Volume(f32),
    Shuffle(bool),
    Repeat(RepeatMode),
}

/// Decide o que fazer com `stamped` diante do estado `now`. `None` = descartado.
///
/// Comandos mirados numa faixa (parar, pular, buscar) só valem para a faixa
/// que o cliente via: de época velha, caem. `SetPosition` ainda confere o
/// `trackid` e a faixa de destino da posição, como a spec manda.
pub(crate) fn resolve(stamped: &Stamped, now: &Snapshot, at: Instant) -> Option<Action> {
    let current = stamped.epoch == now.epoch;
    let action = match &stamped.command {
        Command::Raise => Action::Raise,
        Command::Quit => Action::Quit,
        Command::Play => now.has_track().then_some(Action::Resume)?,
        Command::Pause => now.has_track().then_some(Action::Pause)?,
        Command::PlayPause => now.has_track().then_some(Action::Toggle)?,
        Command::SetVolume(volume) if volume.is_finite() => {
            Action::Volume(volume.clamp(0.0, 1.0) as f32)
        }
        Command::SetVolume(_) => return None,
        Command::SetLoop(repeat) => Action::Repeat(*repeat),
        Command::SetShuffle(on) => Action::Shuffle(*on),
        Command::Stop if current && now.has_track() => Action::Stop,
        Command::Next if current && can_go(now) => Action::Next,
        Command::Previous if current && can_go(now) => Action::Previous,
        Command::Seek(offset) if current && can_seek(now) => {
            let target = now.position_us(at).saturating_add(*offset);
            if target > now.length_us() {
                // Passar do fim pula para a próxima (a spec).
                Action::Next
            } else {
                Action::Seek(target.max(0) as f64 / 1e6)
            }
        }
        Command::SetPosition { track, position_us } if current && can_seek(now) => {
            // A faixa que o cliente apontou precisa ser a corrente, e a
            // posição cair dentro dela; senão a spec manda ignorar.
            if now.track_path().as_deref() != Some(track.as_str())
                || *position_us < 0
                || *position_us > now.length_us()
            {
                return None;
            }
            Action::Seek(*position_us as f64 / 1e6)
        }
        Command::Stop
        | Command::Next
        | Command::Previous
        | Command::Seek(_)
        | Command::SetPosition { .. } => return None,
    };
    Some(action)
}

/// Executa `action` no player (ou na janela).
pub(crate) fn perform(
    action: Action,
    player: &Entity<Player>,
    window: AnyWindowHandle,
    cx: &mut App,
) {
    match action {
        Action::Raise => crate::handoff::raise(window, cx),
        Action::Quit => cx.quit(),
        Action::Resume => player.update(cx, |p, cx| p.resume(cx)),
        Action::Pause => player.update(cx, |p, cx| p.pause(cx)),
        Action::Toggle => player.update(cx, |p, cx| p.toggle(cx)),
        // O player não tem "parar" sem esvaziar a fila: pausa e volta ao início.
        Action::Stop => player.update(cx, |p, cx| {
            p.pause(cx);
            p.seek(0.0, cx);
        }),
        Action::Next => player.update(cx, |p, cx| p.next(cx)),
        Action::Previous => player.update(cx, |p, cx| p.prev(cx)),
        Action::Seek(secs) => player.update(cx, |p, cx| p.seek(secs, cx)),
        Action::Volume(volume) => player.update(cx, |p, cx| p.volume(volume, cx)),
        Action::Shuffle(on) => player.update(cx, |p, cx| p.set_shuffle(on, cx)),
        Action::Repeat(repeat) => player.update(cx, |p, cx| p.set_repeat(repeat, cx)),
    }
}

// --- o servidor D-Bus -------------------------------------------------------

type Shared = Arc<Mutex<Snapshot>>;

fn read(shared: &Shared) -> Snapshot {
    shared
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// A porta de entrada dos métodos: carimba com a época vista e enfileira.
#[derive(Clone)]
struct Inbox {
    shared: Shared,
    commands: async_channel::Sender<Stamped>,
}

impl Inbox {
    fn push(&self, command: Command) {
        let epoch = read(&self.shared).epoch;
        if self.commands.try_send(Stamped { command, epoch }).is_err() {
            log::debug!("mpris: fila de comandos cheia ou fechada");
        }
    }
}

struct Root(Inbox);

#[zbus::interface(name = "org.mpris.MediaPlayer2")]
impl Root {
    fn raise(&self) {
        self.0.push(Command::Raise);
    }

    fn quit(&self) {
        self.0.push(Command::Quit);
    }

    #[zbus(property)]
    fn can_quit(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_raise(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn fullscreen(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn can_set_fullscreen(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn has_track_list(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn identity(&self) -> String {
        "TidalGPUI".to_owned()
    }

    #[zbus(property)]
    fn desktop_entry(&self) -> String {
        DESKTOP_ENTRY.to_owned()
    }

    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<String> {
        Vec::new()
    }

    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<String> {
        Vec::new()
    }
}

struct PlayerIface(Inbox);

#[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
impl PlayerIface {
    fn next(&self) {
        self.0.push(Command::Next);
    }

    fn previous(&self) {
        self.0.push(Command::Previous);
    }

    fn pause(&self) {
        self.0.push(Command::Pause);
    }

    fn play_pause(&self) {
        self.0.push(Command::PlayPause);
    }

    fn stop(&self) {
        self.0.push(Command::Stop);
    }

    fn play(&self) {
        self.0.push(Command::Play);
    }

    fn seek(&self, offset: i64) {
        self.0.push(Command::Seek(offset));
    }

    fn set_position(&self, track_id: ObjectPath<'_>, position: i64) {
        self.0.push(Command::SetPosition {
            track: track_id.to_string(),
            position_us: position,
        });
    }

    #[zbus(signal)]
    async fn seeked(
        emitter: &zbus::object_server::SignalEmitter<'_>,
        position: i64,
    ) -> zbus::Result<()>;

    #[zbus(property)]
    fn playback_status(&self) -> String {
        read(&self.0.shared).status.as_str().to_owned()
    }

    #[zbus(property)]
    fn loop_status(&self) -> String {
        loop_status(read(&self.0.shared).repeat).to_owned()
    }

    #[zbus(property)]
    fn set_loop_status(&self, value: String) {
        let repeat = match value.as_str() {
            "None" => RepeatMode::Off,
            "Track" => RepeatMode::Track,
            "Playlist" => RepeatMode::Context,
            _ => return,
        };
        self.0.push(Command::SetLoop(repeat));
    }

    #[zbus(property)]
    fn rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn minimum_rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn maximum_rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn shuffle(&self) -> bool {
        read(&self.0.shared).shuffle
    }

    #[zbus(property)]
    fn set_shuffle(&self, value: bool) {
        self.0.push(Command::SetShuffle(value));
    }

    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, OwnedValue> {
        metadata(&read(&self.0.shared))
    }

    #[zbus(property)]
    fn volume(&self) -> f64 {
        read(&self.0.shared).volume
    }

    #[zbus(property)]
    fn set_volume(&self, value: f64) {
        self.0.push(Command::SetVolume(value));
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        read(&self.0.shared).position_us(Instant::now())
    }

    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        can_go(&read(&self.0.shared))
    }

    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        can_go(&read(&self.0.shared))
    }

    #[zbus(property)]
    fn can_play(&self) -> bool {
        can_play(&read(&self.0.shared))
    }

    #[zbus(property)]
    fn can_pause(&self) -> bool {
        can_pause(&read(&self.0.shared))
    }

    #[zbus(property)]
    fn can_seek(&self) -> bool {
        can_seek(&read(&self.0.shared))
    }

    #[zbus(property)]
    fn can_control(&self) -> bool {
        true
    }
}

/// Sobe o servidor numa thread própria: registra o nome, serve os dois
/// objetos e emite as mudanças a cada acorde de `wake`. A thread termina
/// quando o lado do app solta o canal. Sem barramento de sessão (CI,
/// contêiner) ou com o nome já tomado, só registra no log e o app segue.
fn spawn_service(
    shared: Shared,
    commands: async_channel::Sender<Stamped>,
    wake: async_channel::Receiver<()>,
) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("mpris".to_owned())
        .spawn(move || {
            let inbox = Inbox {
                shared: Arc::clone(&shared),
                commands,
            };
            let connection = match zbus::blocking::connection::Builder::session()
                .and_then(|builder| builder.name(BUS_NAME))
                .and_then(|builder| builder.serve_at(OBJECT_PATH, Root(inbox.clone())))
                .and_then(|builder| builder.serve_at(OBJECT_PATH, PlayerIface(inbox)))
                .and_then(|builder| builder.build())
            {
                Ok(connection) => connection,
                Err(error) => {
                    log::info!("sem MPRIS: {error}");
                    return;
                }
            };
            let mut last = read(&shared);
            while wake.recv_blocking().is_ok() {
                let now = read(&shared);
                if let Err(error) = emit(&connection, &last, &now) {
                    log::debug!("mpris: não consegui emitir: {error}");
                }
                last = now;
            }
        })
        .map(|_| ())
}

/// Emite o que mudou de `last` para `now`.
fn emit(
    connection: &zbus::blocking::Connection,
    last: &Snapshot,
    now: &Snapshot,
) -> zbus::Result<()> {
    let changed = changed_properties(last, now);
    if !changed.is_empty() {
        let changed: HashMap<&str, Value<'_>> = changed
            .iter()
            .map(|(name, value)| (*name, Value::from(value.clone())))
            .collect();
        let invalidated: Vec<&str> = Vec::new();
        connection.emit_signal(
            None::<&str>,
            OBJECT_PATH,
            "org.freedesktop.DBus.Properties",
            "PropertiesChanged",
            &(PLAYER_IFACE, changed, invalidated),
        )?;
    }
    if now.seeked != last.seeked {
        connection.emit_signal(
            None::<&str>,
            OBJECT_PATH,
            PLAYER_IFACE,
            "Seeked",
            &(now.seeked_us,),
        )?;
    }
    Ok(())
}

// --- a ponte com o app ------------------------------------------------------

/// Mantém vivos o observador do player e a tarefa que drena os comandos;
/// soltar o `Handle` solta o canal de acorde e a thread do servidor termina.
pub(crate) struct Handle {
    _observe: Subscription,
    _drain: Task<()>,
}

/// Liga o MPRIS ao app: o servidor sobe numa thread, o player o alimenta e
/// os comandos dos clientes voltam como ações no player e na janela.
pub(crate) fn attach(cx: &mut App, player: &Entity<Player>, window: WindowSlot) -> Handle {
    let publisher = Rc::new(RefCell::new(Publisher::new()));
    let shared: Shared = Arc::new(Mutex::new(Snapshot::new(Instant::now())));
    let (command_tx, command_rx) = async_channel::bounded::<Stamped>(64);
    let (wake_tx, wake_rx) = async_channel::bounded::<()>(1);

    let refresh = {
        let publisher = Rc::clone(&publisher);
        let shared = Arc::clone(&shared);
        let player = player.clone();
        Rc::new(move |cx: &App| -> Snapshot {
            let snapshot = publisher
                .borrow_mut()
                .build(player.read(cx), Instant::now());
            *shared.lock().unwrap_or_else(PoisonError::into_inner) = snapshot.clone();
            snapshot
        })
    };
    // O primeiro retrato antes de o servidor existir: nada nasce "parado" por
    // engano com uma faixa já restaurada.
    refresh(cx);
    if let Err(error) = spawn_service(Arc::clone(&shared), command_tx, wake_rx) {
        log::warn!("mpris: não consegui criar a thread: {error}");
    }

    let observe = {
        let refresh = Rc::clone(&refresh);
        cx.observe(player, move |_, cx| {
            refresh(cx);
            let _ = wake_tx.try_send(());
        })
    };
    let player = player.clone();
    let drain = cx.spawn(async move |cx| {
        while let Ok(stamped) = command_rx.recv().await {
            cx.update(|cx| {
                // Retrato fresco: a época de agora, não a do último tique.
                let now = refresh(cx);
                // Só o nome: o `trackid` do `SetPosition` é texto do cliente.
                log::debug!("comando MPRIS: {}", stamped.command.name());
                if let Some(action) = resolve(&stamped, &now, Instant::now()) {
                    perform(action, &player, window.get(), cx);
                }
            });
        }
    });
    Handle {
        _observe: observe,
        _drain: drain,
    }
}

#[cfg(test)]
pub(crate) mod tests;
