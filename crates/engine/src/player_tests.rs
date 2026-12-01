//! Testes do motor: `FakeOutput` + `FakeFetch` + `FakeResolver`, sem
//! dispositivo e sem rede.
//!
//! O `PacingOutput` dá 1 ms de relógio por write — sem ele o fake aceita a
//! faixa inteira em microssegundos e não há meio de faixa determinístico
//! para pausar ou pular (o fake de `audio-out` não consome tempo).
//!
//! Os testes de fila da F4 seguem as regras numeradas de `queue.md`
//! (cada um cita a sua); o manifesto resolve sob demanda pelo
//! `FakeResolver` — a costura que o app implementa sobre o
//! `playback_info`.

use std::collections::{HashMap, VecDeque};
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use audio_out::fake::{FakeOutput, FakeStats};
use audio_out::{Output, OutputError, OutputFactory, PcmBuffer, PcmFormat, StreamParams};

use super::{
    Clock, Command, EngineHandle, EngineSnapshot, Event, MAX_HOLD_RETRIES, POSITION_MAX_FRAMES,
    POSITION_RATE_MASK, PositionShared, apply_volume, hold_backoff, limiter_needed,
    start_engine_with_clock,
};
use crate::adaptive::SuggestedQuality;
use crate::crossfade::{MAX_CROSSFADE_MS, gains};
use crate::dash::DashManifest;
use crate::decode::{Container, decode};
use crate::queue::{BlockedSet, Origin, Queue, QueueView, RepeatMode, Start, Track};
use crate::source::{Fetch, FetchError, LoadShared, ManifestSpec, RangeDone, Resolver};

/// Prazo padrão de espera por eventos do motor.
const WAIT: Duration = Duration::from_secs(5);
/// Quanto custa cada write na saída com passinho (os testes da F2).
const WRITE_PACE: Duration = Duration::from_millis(1);
/// Passinho generoso: a faixa vive ~240 ms, tempo de sobra para os
/// comandos do teste chegarem antes do fim natural dela (os testes da
/// fila mandam Next/Prev/Clear atrás do `Started`).
const SLOW_PACE: Duration = Duration::from_millis(20);

const URL_A: &str = "https://teste/audio/a.mp4";
const URL_B: &str = "https://teste/audio/b.mp4";
const URL_LONG: &str = "https://teste/audio/long.mp4";
const URL_FLAC: &str = "https://teste/audio/hires.flac";
const URL_FADE_A: &str = "https://teste/audio/fade-a.mp4";
const URL_FADE_B: &str = "https://teste/audio/fade-b.mp4";
const URL_FADE_INIT: &str = "https://dash.test/fade/init.mp4";
/// 8 ms de look-ahead do limiter a 44,1 kHz: o atraso do primeiro bloco.
const LIMITER_DELAY: usize = 353;
const URL_INIT: &str = "https://dash.test/init.mp4";
const URL_SEG: [&str; 3] = [
    "https://dash.test/1.m4s",
    "https://dash.test/2.m4s",
    "https://dash.test/3.m4s",
];

/// O MPD do fixture fragmentado: 3 segmentos de 89 088 (2,02 s) na
/// timescale 44 100 — o que o `tfdt` de cada moof diz de verdade.
fn dash_mpd() -> String {
    r#"<MPD mediaPresentationDuration="PT6.06S"><Period><AdaptationSet>
<Representation id="audio" codecs="mp4a.40.2" audioSamplingRate="44100" bandwidth="128000">
<SegmentTemplate initialization="https://dash.test/init.mp4" media="https://dash.test/$Number$.m4s" startNumber="1" timescale="44100">
<SegmentTimeline><S t="0" d="89088" r="2"/></SegmentTimeline>
</SegmentTemplate></Representation></AdaptationSet></Period></MPD>"#
        .to_string()
}

/// O MPD do `fade.mp4`: 8 fragmentos (7 × 89 088 + 38 912 na timescale
/// 44 100) — o bastante para o crossfade longo puxar os últimos durante o
/// fade.
fn fade_mpd() -> String {
    r#"<MPD mediaPresentationDuration="PT15.023S"><Period><AdaptationSet>
<Representation id="audio" codecs="mp4a.40.2" audioSamplingRate="44100" bandwidth="128000">
<SegmentTemplate initialization="https://dash.test/fade/init.mp4" media="https://dash.test/fade/$Number$.m4s" startNumber="1" timescale="44100">
<SegmentTimeline><S t="0" d="89088" r="6"/><S t="623616" d="38912"/></SegmentTimeline>
</SegmentTemplate></Representation></AdaptationSet></Period></MPD>"#
        .to_string()
}

/// A URL do segmento `index` (1-based) do `fade.mp4` no DASH de teste.
fn fade_seg(index: usize) -> String {
    format!("https://dash.test/fade/{index}.m4s")
}

/// MPD com `ContentProtection` (Widevine): DRM.
fn protected_mpd() -> String {
    r#"<MPD><Period><AdaptationSet>
<ContentProtection schemeIdUri="urn:uuid:edef8ba9-79d6-4ace-a3c8-27dcd51d21ed"/>
<Representation id="audio" codecs="mp4a.40.2">
<SegmentTemplate initialization="https://dash.test/init.mp4" media="https://dash.test/$Number$.m4s" timescale="44100">
<SegmentTimeline><S t="0" d="89088"/></SegmentTimeline>
</SegmentTemplate></Representation></AdaptationSet></Period></MPD>"#
        .to_string()
}

// ============================== Resolver falso ==========================

/// Resolver roteirizado: manifestos por id de faixa e erros one-shot por
/// id — a costura que o app faz sobre o `playback_info`, sem rede.
struct FakeResolver {
    manifests: HashMap<u64, ManifestSpec>,
    errors: Mutex<Vec<(u64, FetchError)>>,
    /// Atraso artificial por faixa: prova que a thread de comandos
    /// segue livre durante uma resolução lenta.
    delays: HashMap<u64, Duration>,
    /// As faixas resolvidas, na ordem (T43/T42): prova re-resoluções.
    /// `Arc` para o teste ler depois de entregar o resolver ao motor.
    calls: Arc<Mutex<Vec<u64>>>,
}

impl FakeResolver {
    fn new() -> Self {
        Self {
            manifests: HashMap::new(),
            errors: Mutex::new(Vec::new()),
            delays: HashMap::new(),
            calls: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// A resolução da faixa `id` dorme `delay` antes de responder.
    fn with_delay_for(mut self, id: u64, delay: Duration) -> Self {
        self.delays.insert(id, delay);
        self
    }

    /// O diário de resoluções, partilhado com o teste antes da entrega.
    fn call_log(&self) -> Arc<Mutex<Vec<u64>>> {
        Arc::clone(&self.calls)
    }

    /// A faixa `id` resolve para este manifesto.
    fn with(mut self, id: u64, manifest: ManifestSpec) -> Self {
        self.manifests.insert(id, manifest);
        self
    }

    /// As próximas `times` resoluções da faixa `id` falham com `error`.
    fn with_error(mut self, id: u64, error: FetchError, times: usize) -> Self {
        for _ in 0..times {
            self.errors
                .get_mut()
                .expect("mutex")
                .push((id, error.clone()));
        }
        self
    }

    /// Todas as faixas resolvem para o MESMO arquivo mp4 em `url`.
    fn mp4s(mut self, ids: &[u64], url: &str) -> Self {
        for &id in ids {
            self.manifests.insert(
                id,
                ManifestSpec::HttpFile {
                    url: url.to_string(),
                    container: Container::Mp4,
                },
            );
        }
        self
    }

    /// A faixa `id` resolve para um arquivo único em `url`.
    fn file(self, id: u64, url: &str, container: Container) -> Self {
        self.with(
            id,
            ManifestSpec::HttpFile {
                url: url.to_string(),
                container,
            },
        )
    }

    /// A faixa `id` resolve para o MPD do DASH.
    fn dash(self, id: u64, mpd: &str) -> Self {
        self.with(
            id,
            ManifestSpec::Dash {
                mpd: mpd.to_string(),
            },
        )
    }
}

impl Resolver for FakeResolver {
    fn resolve(&self, track: &Track) -> Result<ManifestSpec, FetchError> {
        self.calls.lock().expect("mutex").push(track.id);
        if let Some(delay) = self.delays.get(&track.id) {
            thread::sleep(*delay);
        }
        let mut errors = self.errors.lock().expect("mutex");
        if let Some(at) = errors.iter().position(|(id, _)| *id == track.id) {
            let (_, error) = errors.remove(at);
            return Err(error);
        }
        drop(errors);
        self.manifests
            .get(&track.id)
            .cloned()
            .ok_or_else(|| FetchError::Permanent("sem manifesto".to_string()))
    }
}

// ============================== Faixas de teste ==========================

/// Faixa curta (1 s) de teste: id é a identidade.
fn track(id: u64) -> Track {
    Track {
        id,
        title: format!("faixa {id}"),
        artist: "artista".to_string(),
        duration_secs: 1,
        isrc: None,
        artist_ids: Vec::new(),
    }
}

/// Faixa longa (6 s) de teste.
fn long_track(id: u64) -> Track {
    Track {
        duration_secs: 6,
        ..track(id)
    }
}

/// Faixa de 15 s de teste (o `fade.mp4`).
fn fade_track(id: u64) -> Track {
    Track {
        duration_secs: 15,
        ..track(id)
    }
}

/// O comando `Load` de uma lista de ids começando no início.
fn load(ids: &[u64]) -> Command {
    load_tracks(ids.iter().map(|id| track(*id)).collect())
}

/// O comando `Load` de faixas prontas, começando no início.
fn load_tracks(tracks: Vec<Track>) -> Command {
    Command::Load {
        context_uri: format!(
            "list:{}",
            tracks
                .iter()
                .map(|track| track.id.to_string())
                .collect::<Vec<_>>()
                .join(",")
        ),
        tracks,
        start: Start::Beginning,
    }
}

/// Recorta o fixture fragmentado em init (até o primeiro moof) e
/// segmentos ([moof .. próximo moof|mfra)).
fn dash_parts() -> (Vec<u8>, Vec<Vec<u8>>) {
    dash_parts_of("frag.mp4")
}

/// Recorta qualquer fixture fragmentado em init e segmentos.
fn dash_parts_of(name: &str) -> (Vec<u8>, Vec<Vec<u8>>) {
    let bytes = fixture(name);
    let mut edges = Vec::new();
    let mut at = 0usize;
    while at + 8 <= bytes.len() {
        let size = u32::from_be_bytes(bytes[at..at + 4].try_into().expect("caixa")) as usize;
        let kind = &bytes[at + 4..at + 8];
        if kind == b"moof" || kind == b"mfra" {
            edges.push(at);
        }
        let size = if size == 0 { bytes.len() - at } else { size };
        at += size;
    }
    let init = bytes[..edges[0]].to_vec();
    let mut segments = Vec::new();
    for (index, start) in edges.iter().enumerate() {
        let end = edges.get(index + 1).copied().unwrap_or(bytes.len());
        if kind_at(&bytes, *start) == b"moof" {
            segments.push(bytes[*start..end].to_vec());
        }
    }
    (init, segments)
}

fn kind_at(bytes: &[u8], at: usize) -> &[u8] {
    &bytes[at + 4..at + 8]
}

fn fixture(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|error| panic!("fixture {name}: {error}"))
}

/// Decodifica um fixture fora do motor — o valor esperado dos testes.
fn decoded(bytes: Vec<u8>, container: Container) -> (StreamParams, Vec<u8>, u64) {
    let mut stream = decode(Cursor::new(bytes), container).expect("decodifica o fixture");
    let params = stream.params();
    let mut pcm = Vec::new();
    while let Some(chunk) = stream.next_pcm().expect("next_pcm") {
        pcm.extend_from_slice(&chunk.bytes);
    }
    let frames = (pcm.len() / params.frame_size()) as u64;
    (params, pcm, frames)
}

// ============================== Fetch falso ==============================

/// Fetch roteirizado: arquivos por URL e erros one-shot por URL.
struct FakeFetch {
    calls: Mutex<Vec<String>>,
    files: HashMap<String, Vec<u8>>,
    errors: Mutex<VecDeque<(String, FetchError)>>,
    /// Latência artificial por busca (os testes do medidor adaptativo).
    delay: Duration,
    /// Travas por URL (só teste): a busca da URL estaciona até liberar.
    gates: HashMap<String, Arc<Trava>>,
}

/// Trava de uma URL: a busca estaciona em `esperar` até `liberar` (a
/// troca de faixa com a busca presa prova o cancelamento da thread).
struct Trava {
    liberado: Mutex<bool>,
    cvar: std::sync::Condvar,
}

impl Trava {
    fn nova() -> Self {
        Self {
            liberado: Mutex::new(false),
            cvar: std::sync::Condvar::new(),
        }
    }

    fn liberar(&self) {
        *self.liberado.lock().expect("trava") = true;
        self.cvar.notify_all();
    }

    fn esperar(&self) {
        let mut liberado = self.liberado.lock().expect("trava");
        while !*liberado {
            liberado = self.cvar.wait(liberado).expect("trava");
        }
    }
}

impl FakeFetch {
    fn new() -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            files: HashMap::new(),
            errors: Mutex::new(VecDeque::new()),
            delay: Duration::ZERO,
            gates: HashMap::new(),
        }
    }

    /// A busca de `url` estaciona até `trava.liberar()`.
    fn com_trava(mut self, url: &str, trava: Arc<Trava>) -> Self {
        self.gates.insert(url.to_string(), trava);
        self
    }

    fn with_file(mut self, url: &str, bytes: Vec<u8>) -> Self {
        self.files.insert(url.to_string(), bytes);
        self
    }

    /// Cada busca dorme `delay` antes de responder (o medidor mede).
    fn with_delay(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }

    /// As próximas `times` buscas de `url` falham com `error`.
    fn with_error(mut self, url: &str, error: FetchError, times: usize) -> Self {
        for _ in 0..times {
            self.errors
                .get_mut()
                .expect("mutex")
                .push_back((url.to_string(), error.clone()));
        }
        self
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().expect("mutex").clone()
    }
}

impl Fetch for FakeFetch {
    fn get_bytes(&self, url: &str) -> Result<Vec<u8>, FetchError> {
        self.calls.lock().expect("mutex").push(url.to_string());
        if let Some(trava) = self.gates.get(url) {
            trava.esperar();
        }
        if !self.delay.is_zero() {
            thread::sleep(self.delay);
        }
        let mut errors = self.errors.lock().expect("mutex");
        if let Some((target, _)) = errors.front()
            && target == url
        {
            let error = errors.front().expect("fila").1.clone();
            errors.pop_front();
            return Err(error);
        }
        drop(errors);
        self.files
            .get(url)
            .cloned()
            .ok_or_else(|| FetchError::Permanent("HTTP 404".to_string()))
    }
}

// ============================ Relógio falso ==============================

/// Relógio injetado: o teste avança o tempo (o backoff não dorme de
/// verdade) e o motor acorda no prazo agendado.
struct MockClock {
    state: Mutex<MockState>,
}

struct MockState {
    now: Instant,
    wake_at: Option<Instant>,
    wake: Option<Box<dyn Fn() + Send>>,
}

impl MockClock {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(MockState {
                now: Instant::now(),
                wake_at: None,
                wake: None,
            }),
        })
    }

    /// Avança o relógio falso, acordando o motor se um prazo vencer.
    fn advance(&self, step: Duration) {
        let fire = {
            let mut state = self.state.lock().expect("mutex");
            state.now += step;
            match state.wake_at {
                Some(at) if state.now >= at => {
                    state.wake_at = None;
                    state.wake.take()
                }
                _ => None,
            }
        };
        if let Some(wake) = fire {
            wake();
        }
    }
}

impl Clock for MockClock {
    fn now(&self) -> Instant {
        self.state.lock().expect("mutex").now
    }

    fn schedule_wake(&self, at: Instant, wake: Box<dyn Fn() + Send>) {
        let mut state = self.state.lock().expect("mutex");
        state.wake_at = Some(at);
        state.wake = Some(wake);
    }
}

// ============================ Saídas de teste ============================

/// O fake de `audio-out` com passinho: cada write custa `pace`, simulando
/// o consumo do dispositivo.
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

/// Fábrica com UMA saída pré-criada (o motor abre uma por sessão).
struct FakeFactory {
    slot: Mutex<Option<Box<dyn Output>>>,
}

impl OutputFactory for FakeFactory {
    fn open(&self) -> Result<Box<dyn Output>, OutputError> {
        self.slot
            .lock()
            .expect("mutex")
            .take()
            .ok_or_else(|| OutputError::Unavailable("uma saída por motor".to_string()))
    }
    fn name(&self) -> &'static str {
        "fake"
    }
}

/// Estado gravado pela [`RecordingOutput`].
#[derive(Default)]
struct Record {
    params: Option<StreamParams>,
    playing: bool,
    bytes: Vec<u8>,
    starts: usize,
    pauses: usize,
    stops: usize,
    played: u64,
    /// Se a saída tem controle próprio de volume.
    mixer: bool,
    /// Os ganhos entregues a ela.
    gains: Vec<f64>,
}

/// Saída que grava os bytes recebidos — para conferir passthrough.
struct RecordingOutput {
    state: Arc<Mutex<Record>>,
    /// µs de sono por frame (0 = sem passinho): sem ele o recorder aceita
    /// a faixa inteira em microssegundos, mais rápido que a decodificação.
    pace_us: u64,
}

impl Output for RecordingOutput {
    fn start(&mut self, params: &StreamParams) -> Result<(), OutputError> {
        let mut state = self.state.lock().expect("mutex");
        state.params = Some(*params);
        state.playing = true;
        state.starts += 1;
        Ok(())
    }
    fn write(&mut self, buf: &PcmBuffer) -> Result<(), OutputError> {
        if self.pace_us > 0 {
            let frames = (buf.bytes.len() / buf.params.frame_size()) as u64;
            thread::sleep(Duration::from_micros(frames * self.pace_us));
        }
        let mut state = self.state.lock().expect("mutex");
        let ativos = state
            .params
            .ok_or_else(|| OutputError::Failed("write antes de start".to_string()))?;
        if ativos != buf.params {
            return Err(OutputError::Failed("params divergentes".to_string()));
        }
        if !state.playing {
            return Err(OutputError::Failed("write fora de reprodução".to_string()));
        }
        state.bytes.extend_from_slice(&buf.bytes);
        state.played += (buf.bytes.len() / buf.params.frame_size()) as u64;
        Ok(())
    }
    fn pause(&mut self) -> Result<(), OutputError> {
        let mut state = self.state.lock().expect("mutex");
        state.playing = false;
        state.pauses += 1;
        Ok(())
    }
    fn resume(&mut self) -> Result<(), OutputError> {
        let mut state = self.state.lock().expect("mutex");
        state.playing = true;
        state.pauses = state.pauses.saturating_sub(1);
        Ok(())
    }
    fn stop(&mut self) -> Result<(), OutputError> {
        let mut state = self.state.lock().expect("mutex");
        state.playing = false;
        state.stops += 1;
        Ok(())
    }
    fn played_frames(&self) -> u64 {
        self.state.lock().expect("mutex").played
    }
    fn set_volume(&mut self, gain: f64) -> bool {
        let mut state = self.state.lock().expect("mutex");
        state.gains.push(gain);
        state.mixer
    }
}

// ============================== Cenário ==================================

/// Motor de teste: handle + eventos gravados + relógio falso.
struct Harness {
    handle: EngineHandle,
    events: Receiver<Event>,
    seen: Arc<Mutex<Vec<Event>>>,
    clock: Arc<MockClock>,
}

impl Harness {
    /// Motor sobre o `FakeOutput` de `audio-out` com passinho por write.
    fn on_fake(fetch: Arc<dyn Fetch>, resolver: FakeResolver) -> (Self, FakeStats) {
        Self::on_paced(fetch, resolver, WRITE_PACE)
    }

    /// Motor com passinho generoso: os comandos do teste não correm
    /// contra o fim natural da faixa.
    fn on_slow_fake(fetch: Arc<dyn Fetch>, resolver: FakeResolver) -> (Self, FakeStats) {
        Self::on_paced(fetch, resolver, SLOW_PACE)
    }

    fn on_paced(
        fetch: Arc<dyn Fetch>,
        resolver: FakeResolver,
        pace: Duration,
    ) -> (Self, FakeStats) {
        let (output, stats) = FakeOutput::shared();
        let factory = FakeFactory {
            slot: Mutex::new(Some(Box::new(PacingOutput {
                inner: output,
                pace,
            }))),
        };
        (Self::build(Box::new(factory), fetch, resolver, None), stats)
    }

    /// Motor com dir de state: a memória de recentes vira arquivo no fim
    /// da sessão (queue.md §71-73).
    fn on_fake_with_state(
        fetch: Arc<dyn Fetch>,
        resolver: FakeResolver,
        state_dir: std::path::PathBuf,
    ) -> Self {
        let (output, _stats) = FakeOutput::shared();
        let factory = FakeFactory {
            slot: Mutex::new(Some(output)),
        };
        Self::build(Box::new(factory), fetch, resolver, Some(state_dir))
    }

    /// Motor sobre a saída que grava bytes (sem passinho).
    fn on_recording(fetch: Arc<dyn Fetch>, resolver: FakeResolver) -> (Self, Arc<Mutex<Record>>) {
        Self::on_recording_with_crossfade(fetch, resolver, 0)
    }

    /// A gravação com o crossfade já pedido no nascimento do motor (entre
    /// o `SetCrossfade` e o `Load`, a pré-carga da `Seek(0)` da largada
    /// pode abrir a janela do load cedo — não aqui).
    fn on_recording_with_crossfade(
        fetch: Arc<dyn Fetch>,
        resolver: FakeResolver,
        crossfade_secs: u32,
    ) -> (Self, Arc<Mutex<Record>>) {
        Self::on_recording_paced(fetch, resolver, crossfade_secs, 0)
    }

    /// A gravação com o crossfade pedido e um passinho por frame
    /// (`pace_us` µs): o consumo acompanha o som, e o decodificador da
    /// antiga tem tempo de continuar enchendo o anel durante o fade.
    fn on_recording_paced(
        fetch: Arc<dyn Fetch>,
        resolver: FakeResolver,
        crossfade_secs: u32,
        pace_us: u64,
    ) -> (Self, Arc<Mutex<Record>>) {
        let state = Arc::new(Mutex::new(Record::default()));
        let output = RecordingOutput {
            state: Arc::clone(&state),
            pace_us,
        };
        let factory = FakeFactory {
            slot: Mutex::new(Some(Box::new(output))),
        };
        (
            Self::build_with_crossfade(Box::new(factory), fetch, resolver, crossfade_secs),
            state,
        )
    }

    fn build(
        factory: Box<dyn OutputFactory>,
        fetch: Arc<dyn Fetch>,
        resolver: FakeResolver,
        state_dir: Option<std::path::PathBuf>,
    ) -> Self {
        Self::assemble(factory, fetch, resolver, state_dir, 0)
    }

    /// Motor sobre uma saída que grava bytes, com o crossfade pedido já
    /// na montagem (como o app faz no começo: `SetCrossfade` antes de
    /// qualquer `Load`).
    fn build_with_crossfade(
        factory: Box<dyn OutputFactory>,
        fetch: Arc<dyn Fetch>,
        resolver: FakeResolver,
        crossfade_secs: u32,
    ) -> Self {
        Self::assemble(factory, fetch, resolver, None, crossfade_secs)
    }

    fn assemble(
        factory: Box<dyn OutputFactory>,
        fetch: Arc<dyn Fetch>,
        resolver: FakeResolver,
        state_dir: Option<std::path::PathBuf>,
        crossfade_secs: u32,
    ) -> Self {
        let (event_tx, events) = std::sync::mpsc::channel::<Event>();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let seen_for_events = Arc::clone(&seen);
        let on_event: Box<dyn Fn(Event) + Send> = Box::new(move |event| {
            seen_for_events.lock().expect("mutex").push(event.clone());
            let _ = event_tx.send(event);
        });
        let clock = MockClock::new();
        let fetch: Arc<dyn Fetch> = fetch;
        let resolver: Arc<dyn Resolver> = Arc::new(resolver);
        if crossfade_secs > 0 {
            // como o app: o crossfade das configurações vai no começo
            let (tx, rx) = mpsc::channel();
            let position = Arc::new(PositionShared::default());
            let video_slot = Arc::new(Mutex::new(super::VideoSlot::default()));
            let mut engine = super::Engine::new(
                factory,
                fetch,
                resolver,
                on_event,
                Arc::clone(&clock) as Arc<dyn Clock>,
                state_dir,
                tx.clone(),
                Arc::clone(&position),
                Arc::clone(&video_slot),
            );
            engine.command(Command::SetCrossfade(crossfade_secs as f32));
            let join = thread::Builder::new()
                .name("tidalgpui-engine-teste".to_string())
                .spawn(move || engine.run(rx))
                .expect("thread do motor");
            return Self {
                handle: EngineHandle {
                    tx,
                    position,
                    video_slot,
                    join: Some(join),
                },
                events,
                seen,
                clock,
            };
        }
        let handle = start_engine_with_clock(
            factory,
            fetch,
            resolver,
            on_event,
            state_dir,
            Arc::clone(&clock) as Arc<dyn Clock>,
        );
        Self {
            handle,
            events,
            seen,
            clock,
        }
    }

    fn send(&self, command: Command) {
        self.handle.send(command);
    }

    fn position(&self) -> Option<f64> {
        self.handle.position_secs()
    }

    fn seen(&self) -> Vec<Event> {
        self.seen.lock().expect("mutex").clone()
    }
}

/// Espera o próximo evento que casa; os que não casam passam direto.
fn wait_for(events: &Receiver<Event>, predicate: impl Fn(&Event) -> bool) -> Event {
    wait_within(events, WAIT, predicate)
}

/// [`wait_for`] com orçamento próprio (os testes que tocam faixas inteiras).
fn wait_within(
    events: &Receiver<Event>,
    budget: Duration,
    predicate: impl Fn(&Event) -> bool,
) -> Event {
    let deadline = Instant::now() + budget;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match events.recv_timeout(remaining) {
            Ok(event) if predicate(&event) => return event,
            Ok(_) => continue,
            Err(RecvTimeoutError::Timeout) => panic!("evento não chegou em {budget:?}"),
            Err(RecvTimeoutError::Disconnected) => panic!("a thread do motor caiu"),
        }
    }
}

/// Espera o próximo retrato da fila que casa a condição.
fn wait_for_view(events: &Receiver<Event>, predicate: impl Fn(&QueueView) -> bool) -> QueueView {
    match wait_for(
        events,
        |event| matches!(event, Event::QueueChanged(view) if predicate(view)),
    ) {
        Event::QueueChanged(view) => view,
        _ => unreachable!("o wait_for só devolve o que casou"),
    }
}

/// O último retrato da fila que casa a condição, dos que JÁ chegaram —
/// o retrato de um comando vem ANTES do `Started` da faixa que ele pôs
/// para tocar, então quem esperou o `Started` já o consumiu do canal.
fn last_view(seen: &[Event], predicate: impl Fn(&QueueView) -> bool) -> QueueView {
    seen.iter()
        .rev()
        .find_map(|event| match event {
            Event::QueueChanged(view) if predicate(view) => Some(view.clone()),
            _ => None,
        })
        .expect("nenhum retrato da fila casa a condição")
}

fn started(id: u64) -> impl Fn(&Event) -> bool {
    move |event| matches!(event, Event::Started { id: seen, .. } if *seen == id)
}

/// O `Started` que vier, de quem for (o shuffle da fila viva não é
/// semeado — o teste descobre quem começou).
fn started_any() -> impl Fn(&Event) -> bool {
    |event| matches!(event, Event::Started { .. })
}

/// O id de um `Started`, se o evento for um.
fn started_id(event: &Event) -> Option<u64> {
    match event {
        Event::Started { id, .. } => Some(*id),
        _ => None,
    }
}

fn finished(id: u64) -> impl Fn(&Event) -> bool {
    move |event| matches!(event, Event::Finished { id: seen } if *seen == id)
}

fn queue_ended(event: &Event) -> bool {
    matches!(event, Event::QueueEnded)
}

/// Os ids das faixas, na ordem dada.
fn ids(tracks: &[Track]) -> Vec<u64> {
    tracks.iter().map(|track| track.id).collect()
}

/// Sondagem com prazo: a condição precisa vir antes de `WAIT`.
fn wait_until(mut probe: impl FnMut() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !probe() {
        assert!(
            Instant::now() < deadline,
            "a condição não chegou em {WAIT:?}"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

// ====================== A fila com contexto e ordem ======================

/// (regra 3) A faixa que começa sai da fila: toca e não volta como
/// futura — seja como começou (aqui, o começo de um contexto).
#[test]
fn start_consumes_the_row() {
    let bytes = fixture("gapless.mp4");
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes));
    let resolver = FakeResolver::new().mp4s(&[1, 2, 3], URL_A);
    let (harness, _stats) = Harness::on_slow_fake(fetch, resolver);
    harness.send(load(&[1, 2, 3]));
    wait_for(&harness.events, started(1));
    let view = last_view(&harness.seen(), |view| {
        view.current.as_ref().is_some_and(|track| track.id == 1)
    });
    assert_eq!(ids(&view.next_up), vec![2, 3], "as outras seguem");
    assert!(view.queued.is_empty());
    assert_eq!(view.current, Some(track(1)));
    harness.send(Command::Stop);
    wait_for(&harness.events, |event| matches!(event, Event::Stopped));
}

/// (regras 2 e 3) A fila manual toca antes do contexto; duplicatas
/// ficam e cada cópia sai quando a sua vez começa; o contexto continua.
#[test]
fn queued_first_and_started_leaves() {
    let bytes = fixture("gapless.mp4");
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes));
    let resolver = FakeResolver::new().mp4s(&[1, 2, 9], URL_A);
    let (harness, _stats) = Harness::on_slow_fake(fetch, resolver);
    harness.send(load(&[1, 2]));
    wait_for(&harness.events, started(1));
    // regra 2: enfileirar duas vezes vale; entra depois das que já estão
    harness.send(Command::AddToQueue(track(9)));
    harness.send(Command::AddToQueue(track(9)));
    let view = wait_for_view(&harness.events, |view| view.queued.len() == 2);
    assert_eq!(ids(&view.queued), vec![9, 9], "duplicatas mantidas");
    // regra 3: a fila manual antes do contexto; a cópia que começa sai
    harness.send(Command::Next);
    wait_for(&harness.events, started(9));
    let view = last_view(&harness.seen(), |view| {
        view.current.as_ref().is_some_and(|track| track.id == 9) && view.queued.len() == 1
    });
    assert_eq!(ids(&view.queued), vec![9], "só a cópia que começou saiu");
    // a segunda cópia toca de novo — enfileirar duas vezes toca duas
    harness.send(Command::Next);
    wait_for(&harness.events, started(9));
    let view = last_view(&harness.seen(), |view| {
        view.current.as_ref().is_some_and(|track| track.id == 9) && view.queued.is_empty()
    });
    assert!(view.queued.is_empty(), "a segunda cópia saiu também");
    // e o contexto continua depois da fila manual
    harness.send(Command::Next);
    wait_for(&harness.events, started(2));
    harness.send(Command::Stop);
    wait_for(&harness.events, |event| matches!(event, Event::Stopped));
}

/// (regras 6 e 7) Um contexto novo mantém a fila manual (o começo do
/// contexto toca agora; a fila manual segue e toca antes de o contexto
/// continuar) e o Clear remove SÓ a fila manual.
#[test]
fn load_keeps_queued_and_clear_removes_only_them() {
    let bytes = fixture("gapless.mp4");
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes));
    let resolver = FakeResolver::new().mp4s(&[1, 2, 3, 4, 9], URL_A);
    let (harness, _stats) = Harness::on_slow_fake(fetch, resolver);
    harness.send(load(&[1, 2]));
    wait_for(&harness.events, started(1));
    harness.send(Command::AddToQueue(track(9)));
    // regra 6: o contexto novo começa na faixa pedida; a fila manual fica
    harness.send(load(&[3, 4]));
    wait_for(&harness.events, started(3));
    let view = last_view(&harness.seen(), |view| {
        view.current.as_ref().is_some_and(|track| track.id == 3)
    });
    assert_eq!(
        ids(&view.queued),
        vec![9],
        "a fila manual sobrevive ao load (regra 6)"
    );
    assert_eq!(ids(&view.next_up), vec![4]);
    // regra 7: Clear remove só as manuais; o contexto segue embaixo
    harness.send(Command::ClearQueue);
    let view = wait_for_view(&harness.events, |view| {
        view.current.as_ref().is_some_and(|track| track.id == 3) && view.queued.is_empty()
    });
    assert_eq!(ids(&view.next_up), vec![4], "o contexto fica (regra 7)");
    harness.send(Command::Next);
    wait_for(&harness.events, started(4));
    harness.send(Command::Stop);
    wait_for(&harness.events, |event| matches!(event, Event::Stopped));
}

/// (regra 4) Next remove a linha de cima NA HORA: a fila anda com o
/// comando, antes mesmo de a faixa anunciar que toca.
#[test]
fn next_removes_top_row_immediately() {
    let bytes = fixture("gapless.mp4");
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes));
    let resolver = FakeResolver::new().mp4s(&[1, 2, 3], URL_A);
    let (harness, _stats) = Harness::on_slow_fake(fetch, resolver);
    harness.send(load(&[1, 2, 3]));
    wait_for(&harness.events, started(1));
    harness.send(Command::Next);
    let view = wait_for_view(&harness.events, |view| {
        view.current.as_ref().is_some_and(|track| track.id == 2)
    });
    assert_eq!(ids(&view.next_up), vec![3], "a linha de cima saiu na hora");
    wait_for(&harness.events, started(2));
    // a fila andou ANTES do Started da faixa 2
    let seen = harness.seen();
    let queue_moved = seen
        .iter()
        .position(|event| {
            matches!(event, Event::QueueChanged(view)
                if view.current.as_ref().is_some_and(|track| track.id == 2))
        })
        .expect("a fila andou com o Next");
    let started_at = seen
        .iter()
        .position(|event| matches!(event, Event::Started { id: 2, .. }))
        .expect("a faixa 2 tocou");
    assert!(
        queue_moved < started_at,
        "a fila anda com o comando, antes do Started"
    );
    harness.send(Command::Stop);
    wait_for(&harness.events, |event| matches!(event, Event::Stopped));
}

/// (regra 5) Tocar uma linha — começar o contexto nela — pula as de
/// cima (saem da lista) e as de baixo ficam; Previous alcança as de
/// cima por trás. (O clique no painel de fila é a Task 10; a semântica
/// da linha clicada é esta.)
#[test]
fn skip_to_row_drains_above_keeps_below() {
    let bytes = fixture("gapless.mp4");
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes));
    let resolver = FakeResolver::new().mp4s(&[1, 2, 3, 4], URL_A);
    let (harness, _stats) = Harness::on_slow_fake(fetch, resolver);
    // começa na linha de índice 2 (faixa 3): as de cima saem
    harness.send(Command::Load {
        context_uri: "list:1,2,3,4".into(),
        tracks: vec![track(1), track(2), track(3), track(4)],
        start: Start::Index(2),
    });
    wait_for(&harness.events, started(3));
    let view = last_view(&harness.seen(), |view| {
        view.current.as_ref().is_some_and(|track| track.id == 3)
    });
    assert_eq!(
        ids(&view.next_up),
        vec![4],
        "as de cima saíram; as de baixo ficam"
    );
    harness.send(Command::Next);
    wait_for(&harness.events, started(4));
    let view = last_view(&harness.seen(), |view| {
        view.current.as_ref().is_some_and(|track| track.id == 4)
    });
    assert!(view.next_up.is_empty());
    // as de cima continuam alcançáveis por Previous
    harness.send(Command::Prev);
    wait_for(&harness.events, started(3));
    harness.send(Command::Prev);
    wait_for(&harness.events, started(2));
    harness.send(Command::Stop);
    wait_for(&harness.events, |event| matches!(event, Event::Stopped));
}

/// Previous recua uma; no Repeat all dá a volta.
#[test]
fn previous_steps_and_wraps() {
    let bytes = fixture("gapless.mp4");
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes));
    let resolver = FakeResolver::new().mp4s(&[1, 2, 3], URL_A);
    let (harness, _stats) = Harness::on_slow_fake(fetch, resolver);
    harness.send(load(&[1, 2, 3]));
    wait_for(&harness.events, started(1));
    harness.send(Command::Next);
    wait_for(&harness.events, started(2));
    // posição < 3 s: recua em vez de recomeçar
    harness.send(Command::Prev);
    wait_for(&harness.events, started(1));
    // Repeat all: Next dá a volta e Previous também
    harness.send(Command::Repeat(RepeatMode::Context));
    harness.send(Command::Next);
    wait_for(&harness.events, started(2));
    harness.send(Command::Next);
    wait_for(&harness.events, started(3));
    harness.send(Command::Next);
    wait_for(&harness.events, started(1));
    harness.send(Command::Prev);
    wait_for(&harness.events, started(3));
    harness.send(Command::Stop);
    wait_for(&harness.events, |event| matches!(event, Event::Stopped));
}

/// Repeat track replaya a MESMA faixa só no fim natural; Next manual
/// segue em frente.
#[test]
fn repeat_track_only_on_natural_end() {
    let bytes = fixture("gapless.mp4");
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes));
    let resolver = FakeResolver::new().mp4s(&[1, 2], URL_A);
    let (harness, _stats) = Harness::on_slow_fake(fetch, resolver);
    harness.send(Command::Repeat(RepeatMode::Track));
    harness.send(load(&[1, 2]));
    wait_for(&harness.events, started(1));
    // fim natural: a MESMA faixa outra vez
    wait_for(&harness.events, started(1));
    assert!(
        !harness
            .seen()
            .iter()
            .any(|event| matches!(event, Event::Started { id: 2, .. })),
        "repeat track não avança sozinho"
    );
    // salto manual: segue em frente mesmo com Repeat track
    harness.send(Command::Next);
    wait_for(&harness.events, started(2));
    harness.send(Command::Stop);
    wait_for(&harness.events, |event| matches!(event, Event::Stopped));
}

/// Repeat all dá a volta no fim do contexto — e a volta aparece no
/// *Next up* do retrato da fila.
#[test]
fn repeat_context_wraps() {
    let bytes = fixture("gapless.mp4");
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes));
    let resolver = FakeResolver::new().mp4s(&[1, 2], URL_A);
    let (harness, _stats) = Harness::on_slow_fake(fetch, resolver);
    harness.send(Command::Repeat(RepeatMode::Context));
    harness.send(load(&[1, 2]));
    wait_for(&harness.events, started(1));
    wait_for(&harness.events, started(2));
    wait_for(&harness.events, started(1));
    let view = last_view(&harness.seen(), |view| {
        view.current.as_ref().is_some_and(|track| track.id == 1)
    });
    assert_eq!(ids(&view.next_up), vec![2, 1], "a volta aparece no Next up");
    harness.send(Command::Stop);
    wait_for(&harness.events, |event| matches!(event, Event::Stopped));
}

/// (queue.md §39-41) A faixa listada duas vezes começa na LINHA
/// clicada (`Start::Index`), não na primeira ocorrência: o Next segue
/// dali e o Previous alcança a de cima da clicada.
#[test]
fn duplicate_starts_at_clicked_occurrence() {
    let bytes = fixture("gapless.mp4");
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes));
    let resolver = FakeResolver::new().mp4s(&[1, 2, 3], URL_A);
    let (harness, _stats) = Harness::on_slow_fake(fetch, resolver);
    // a faixa 1 aparece nos índices 0 e 2; a linha clicada é a 2
    harness.send(Command::Load {
        context_uri: "list:1,2,1,3".into(),
        tracks: vec![track(1), track(2), track(1), track(3)],
        start: Start::Index(2),
    });
    wait_for(&harness.events, started(1));
    let view = last_view(&harness.seen(), |view| {
        view.current.as_ref().is_some_and(|track| track.id == 1)
    });
    assert_eq!(
        ids(&view.next_up),
        vec![3],
        "segue da linha clicada, não da primeira ocorrência (seria a 2)"
    );
    harness.send(Command::Next);
    wait_for(&harness.events, started(3));
    harness.send(Command::Prev);
    wait_for(&harness.events, started(1));
    harness.send(Command::Prev);
    wait_for(&harness.events, started(2));
    harness.send(Command::Stop);
    wait_for(&harness.events, |event| matches!(event, Event::Stopped));
}

/// (regra 13) Sem começo nomeado o contexto começa na primeira
/// DESBLOQUEADA; a nomeada toca mesmo bloqueada; o painel omite as
/// bloqueadas.
#[test]
fn unnamed_start_skips_blocked() {
    let bytes = fixture("gapless.mp4");
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes));
    let resolver = FakeResolver::new().mp4s(&[1, 2, 3], URL_A);
    let (harness, _stats) = Harness::on_slow_fake(fetch, resolver);
    let mut blocked = BlockedSet::default();
    blocked.tracks.insert(1);
    harness.send(Command::SetBlocked(blocked));
    harness.send(load(&[1, 2, 3]));
    wait_for(&harness.events, started(2));
    let view = last_view(&harness.seen(), |view| {
        view.current.as_ref().is_some_and(|track| track.id == 2)
    });
    assert_eq!(
        ids(&view.next_up),
        vec![3],
        "a bloqueada não aparece no painel"
    );
    // a nomeada toca mesmo bloqueada (regra 13)
    harness.send(Command::Load {
        context_uri: "list:1,2,3".into(),
        tracks: vec![track(1), track(2), track(3)],
        start: Start::Track(track(1)),
    });
    wait_for(&harness.events, started(1));
    // e o salto dela passa à desbloqueada
    harness.send(Command::Next);
    wait_for(&harness.events, started(2));
    harness.send(Command::Stop);
    wait_for(&harness.events, |event| matches!(event, Event::Stopped));
}

/// A costura resolve NA HORA de começar: transitória segura a faixa (o
/// hold resolve de novo no prazo do backoff), definitiva pula.
#[test]
fn resolver_transient_holds_the_track() {
    let bytes = fixture("gapless.mp4");
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes));
    let resolver = FakeResolver::new()
        .mp4s(&[5], URL_A)
        .with_error(5, FetchError::Transient, 2);
    let (harness, _stats) = Harness::on_fake(fetch, resolver);
    harness.send(load(&[5]));
    wait_for(&harness.events, |event| {
        matches!(event, Event::Held { id: 5, attempt: 1 })
    });
    harness.clock.advance(Duration::from_secs(2)); // backoff da 1ª
    wait_for(&harness.events, |event| {
        matches!(event, Event::Held { id: 5, attempt: 2 })
    });
    harness.clock.advance(Duration::from_secs(4)); // backoff dobrado da 2ª
    wait_for(&harness.events, started(5));
    wait_for(&harness.events, queue_ended);
}

/// Resolução definitiva (4xx): Skipped e a próxima faixa toca — pinnado
/// como `permanent_resolve_failure_skips_to_next` na Task 3 (o nome
/// vinculante, com o avanço da fila por cima da recusada).
#[test]
fn resolver_permanent_skips_to_next() {
    let bytes = fixture("gapless.mp4");
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes));
    let resolver = FakeResolver::new()
        .with_error(1, FetchError::Permanent("sem licença".to_string()), 1)
        .mp4s(&[2], URL_A);
    let (harness, _stats) = Harness::on_fake(fetch, resolver);
    harness.send(load(&[1, 2]));
    let skipped = wait_for(&harness.events, |event| {
        matches!(event, Event::Skipped { id: 1, .. })
    });
    match skipped {
        Event::Skipped { reason, .. } => assert_eq!(reason, "sem licença"),
        _ => unreachable!("já conferido no wait_for"),
    }
    wait_for(&harness.events, started(2));
    wait_for(&harness.events, queue_ended);
}

/// Com a resolução lenta, o Stop responde antes dela terminar: a
/// thread de comandos não bloqueia mais no `resolve` (o Talune resolve
/// no runtime e consome por `loads_rx` do mesmo jeito). No caminho
/// antigo o `Stopped` só sairia depois dos 15 s da resolução (bem além
/// do orçamento do `wait_for`).
#[test]
fn stop_answers_before_a_slow_resolve_finishes() {
    let bytes = fixture("gapless.mp4");
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes));
    let resolver = FakeResolver::new()
        .mp4s(&[1], URL_A)
        .with_delay_for(1, Duration::from_secs(15));
    let (harness, _stats) = Harness::on_fake(fetch, resolver);
    harness.send(load(&[1]));
    // O Load passa na frente na fila de comandos: o despacho da
    // resolução acontece antes do Stop, então o Stop a invalida.
    harness.send(Command::Stop);
    wait_for(&harness.events, |event| matches!(event, Event::Stopped));
}

/// Com a resolução lenta da 1, o Next troca antes dela terminar:
/// a resposta morta é ignorada e a 2 toca sem a 1 ter soado.
#[test]
fn next_answers_before_a_slow_resolve_finishes() {
    let bytes = fixture("gapless.mp4");
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes));
    let resolver = FakeResolver::new()
        .mp4s(&[1, 2], URL_A)
        .with_delay_for(1, Duration::from_secs(15));
    let log = resolver.call_log();
    let (harness, _stats) = Harness::on_fake(fetch, resolver);
    harness.send(load(&[1, 2]));
    // A 1 em voo, já no sono: espera o registro no diário antes do Next
    // (sem isso o Next chega antes e o `vec![1, 2]` depende da ordem).
    let limite = Instant::now() + WAIT;
    loop {
        if *log.lock().expect("mutex") == vec![1] {
            break;
        }
        if Instant::now() >= limite {
            panic!("o resolve da 1 não entrou em voo em {WAIT:?}");
        }
        thread::sleep(Duration::from_millis(5));
    }
    harness.send(Command::Next);
    wait_for(&harness.events, started(2));
    assert!(
        !harness
            .seen()
            .iter()
            .any(|event| matches!(event, Event::Started { id: 1, .. })),
        "a resolução morta da 1 nunca virou som"
    );
    // A 1 chegou a ser resolvida em voo (antes do sono) e foi invalidada
    // pelo Next; a 2 resolveu para valer.
    assert_eq!(
        *log.lock().expect("mutex"),
        vec![1, 2],
        "a 1 em voo + a 2 da troca"
    );
    wait_for(&harness.events, queue_ended);
}

/// A pré-carga de um clipe HLS resolve uma vez só: sem o marcador, cada
/// bomba nos últimos 15 s despacharia outro `resolve` (a enxurrada de
/// 429 que o B6 proíbe).
#[test]
fn preload_hls_resolve_uma_vez() {
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, fixture("fade.mp4")));
    let resolver = FakeResolver::new().mp4s(&[1], URL_A).with(
        2,
        ManifestSpec::Video {
            mpd: None,
            hls_master: Some("https://video-teste/master.m3u8".to_string()),
            quality: crate::video::VideoQuality::P360,
        },
    );
    let log = resolver.call_log();
    let (harness, _stats) = Harness::on_slow_fake(fetch, resolver);
    harness.send(load(&[1, 2]));
    // A pré-carga despacha na janela de 30 s do fim (a faixa tem 1 s):
    // espera o id do clipe no diário…
    let limite = Instant::now() + WAIT;
    loop {
        if log.lock().expect("mutex").contains(&2) {
            break;
        }
        if Instant::now() >= limite {
            panic!("a pré-carga do clipe não despachou em {WAIT:?}");
        }
        thread::sleep(Duration::from_millis(5));
    }
    // …e deixa a bomba girar: sem o marcador seriam dezenas de resolves.
    thread::sleep(Duration::from_millis(500));
    let vezes = log
        .lock()
        .expect("mutex")
        .iter()
        .filter(|id| **id == 2)
        .count();
    assert_eq!(vezes, 1, "o clipe HLS pré-carrega uma vez só");
}

/// A pré-carga que falha não repete: um 429 na pré-carga vira UMA chamada
/// (a próxima só no avanço real), nunca uma rajada a cada bomba.
#[test]
fn preload_falha_nao_repete() {
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, fixture("fade.mp4")));
    let resolver =
        FakeResolver::new()
            .mp4s(&[1], URL_A)
            .with_error(2, FetchError::RateLimited(None), 1000);
    let log = resolver.call_log();
    let (harness, _stats) = Harness::on_slow_fake(fetch, resolver);
    harness.send(load(&[1, 2]));
    let limite = Instant::now() + WAIT;
    loop {
        if log.lock().expect("mutex").contains(&2) {
            break;
        }
        if Instant::now() >= limite {
            panic!("a pré-carga da 2 não despachou em {WAIT:?}");
        }
        thread::sleep(Duration::from_millis(5));
    }
    thread::sleep(Duration::from_millis(500));
    let vezes = log
        .lock()
        .expect("mutex")
        .iter()
        .filter(|id| **id == 2)
        .count();
    assert_eq!(vezes, 1, "a pré-carga que falha não repete");
}

/// Dois `begin_video_stream` seguidos: a geração sobe e o receptor velho
/// desconecta (a página troca de canal sem esperar a thread velha).
#[test]
fn begin_video_stream_publica_geracao_nova() {
    let (output, _stats) = FakeOutput::shared();
    let factory = FakeFactory {
        slot: Mutex::new(Some(output)),
    };
    let fetch: Arc<dyn Fetch> = Arc::new(FakeFetch::new());
    let resolver: Arc<dyn Resolver> = Arc::new(FakeResolver::new());
    let (tx, _rx) = std::sync::mpsc::channel();
    let position = Arc::new(PositionShared::default());
    let video_slot = Arc::new(Mutex::new(super::VideoSlot::default()));
    let clock = MockClock::new();
    let mut engine = super::Engine::new(
        Box::new(factory),
        fetch,
        resolver,
        Box::new(|_| {}),
        clock,
        None,
        tx,
        Arc::clone(&position),
        Arc::clone(&video_slot),
    );
    let hls = ManifestSpec::Video {
        mpd: None,
        hls_master: Some("https://video-teste/master.m3u8".to_string()),
        quality: crate::video::VideoQuality::P360,
    };
    assert_eq!(
        video_slot.lock().expect("mutex").generation,
        0,
        "a geração nasce zerada"
    );
    let coletor_velho = engine.begin_video_stream(&hls).expect("coletor do clipe");
    assert_eq!(
        video_slot.lock().expect("mutex").generation,
        1,
        "o 1.º clipe sobe a geração"
    );
    let rx_velho = video_slot
        .lock()
        .expect("mutex")
        .rx
        .take()
        .expect("canal novo");
    // A thread velha morre com o coletor: o receptor dela desconecta.
    drop(coletor_velho);
    let _coletor_novo = engine.begin_video_stream(&hls).expect("coletor novo");
    assert_eq!(
        video_slot.lock().expect("mutex").generation,
        2,
        "o 2.º clipe sobe de novo"
    );
    assert!(
        matches!(
            rx_velho.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Disconnected)
        ),
        "o canal velho desconecta sem esperar a thread"
    );
    // O canal novo nasce vazio: a página o toma na geração nova.
    let rx_novo = video_slot
        .lock()
        .expect("mutex")
        .rx
        .take()
        .expect("canal novo");
    assert!(
        matches!(
            rx_novo.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Empty)
        ),
        "o canal novo nasce vazio"
    );
}

/// O link expirou no meio da carga: o hold volta SEM o manifesto
/// e cada retry resolve DE NOVO (manifesto novo, URL nova) em vez de
/// reutilizar a URL velha — que falharia para sempre.
#[test]
fn expired_load_resolves_again_instead_of_reusing() {
    let fetch = Arc::new(FakeFetch::new().with_error(URL_A, FetchError::Expired, 10));
    let resolver = FakeResolver::new().mp4s(&[5], URL_A);
    let log = resolver.call_log();
    let (harness, _stats) = Harness::on_fake(fetch, resolver);
    harness.send(load(&[5]));
    wait_for(&harness.events, |event| {
        matches!(event, Event::Held { id: 5, attempt: 1 })
    });
    harness.clock.advance(hold_backoff(1));
    wait_for(&harness.events, |event| {
        matches!(event, Event::Held { id: 5, attempt: 2 })
    });
    harness.clock.advance(hold_backoff(2));
    wait_for(&harness.events, |event| {
        matches!(event, Event::Held { id: 5, attempt: 3 })
    });
    assert_eq!(
        *log.lock().expect("mutex"),
        vec![5, 5, 5],
        "um resolve por tentativa: nada de manifesto velho reutilizado"
    );
}

/// (queue.md §71-73) A costura do dir de state: o que tocou vira
/// `recent_plays.json` (ids+ISRCs só) quando a sessão do motor acaba.
#[test]
fn state_dir_remember_recent_plays() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("recent_plays.json");
    let bytes = fixture("gapless.mp4");
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes));
    let resolver = FakeResolver::new().mp4s(&[3], URL_A);
    let harness = Harness::on_fake_with_state(fetch, resolver, dir.path().to_path_buf());
    harness.send(load(&[3]));
    wait_for(&harness.events, started(3));
    wait_for(&harness.events, queue_ended);
    drop(harness); // o Shutdown da thread grava a memória agora
    let bytes = std::fs::read(&path).expect("recent_plays.json gravado");
    let text = String::from_utf8_lossy(&bytes);
    assert!(
        text.contains("\"u\":3"),
        "o id da tocada está lá, ids+ISRCs só: {text}"
    );
    assert!(!text.contains("faixa"), "sem títulos: {text}");
}

/// (autoplay, queue.md §76-77) A exaustão pede a rádio com a semente —
/// a pré-carga pergunta ANTES do fim — e a resposta (`ContinueWith`)
/// troca o contexto pela estação SEM encerrar a fila no meio: o fim
/// natural pega a primeira da estação (gapless). O pedido não se repete
/// para a mesma exaustão.
#[test]
fn exhaustion_asks_autoplay_and_the_station_continues() {
    let bytes = fixture("gapless.mp4");
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes));
    let resolver = FakeResolver::new().mp4s(&[1, 7, 8], URL_A);
    let (harness, _stats) = Harness::on_slow_fake(fetch, resolver);
    harness.send(load(&[1]));
    wait_for(&harness.events, started(1));
    // a pré-carga vê a exaustão vindo e pede a rádio antes do fim
    let ask = wait_for(&harness.events, |event| {
        matches!(event, Event::NeedAutoplay { .. })
    });
    match ask {
        Event::NeedAutoplay { seed } => assert_eq!(seed.id, 1, "a semente é a tocando"),
        _ => unreachable!("o wait_for só devolve o que casou"),
    }
    // a resposta chega com a última ainda tocando: a estação entra na
    // ordem e a fila NÃO encerra no meio
    harness.send(Command::ContinueWith {
        tracks: vec![track(7), track(8)],
        station_uri: Some("tidal:station:1".into()),
    });
    wait_for(&harness.events, started(7));
    let view = last_view(&harness.seen(), |view| {
        view.current.as_ref().is_some_and(|track| track.id == 7)
    });
    assert_eq!(
        view.context_uri, "tidal:station:1",
        "a estação virou o contexto"
    );
    assert_eq!(ids(&view.next_up), vec![8], "a ordem da estação segue");
    assert!(
        !harness
            .seen()
            .iter()
            .any(|event| matches!(event, Event::QueueEnded)),
        "a estação entrou sem encerrar a fila"
    );
    // o pedido não se repete para a mesma exaustão
    let asks = harness
        .seen()
        .iter()
        .filter(|event| matches!(event, Event::NeedAutoplay { .. }))
        .count();
    assert_eq!(asks, 1, "um pedido por exaustão");
    harness.send(Command::Stop);
    wait_for(&harness.events, |event| matches!(event, Event::Stopped));
}

/// (autoplay) Resposta atrasada: a fila JÁ tinha encerrado quando o
/// `ContinueWith` chega — a primeira da estação toca a partir do Idle.
#[test]
fn continue_with_after_the_queue_ended_restarts_playback() {
    let bytes = fixture("gapless.mp4");
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes));
    let resolver = FakeResolver::new().mp4s(&[1, 7], URL_A);
    let (harness, _stats) = Harness::on_fake(fetch, resolver);
    harness.send(load(&[1]));
    wait_for(&harness.events, started(1));
    wait_for(&harness.events, queue_ended);
    harness.send(Command::ContinueWith {
        tracks: vec![track(7)],
        station_uri: Some("tidal:station:9".into()),
    });
    wait_for(&harness.events, started(7));
    let view = last_view(&harness.seen(), |view| {
        view.current.as_ref().is_some_and(|track| track.id == 7)
    });
    assert_eq!(view.context_uri, "tidal:station:9");
    assert!(view.next_up.is_empty());
    harness.send(Command::Stop);
    wait_for(&harness.events, |event| matches!(event, Event::Stopped));
}

// ============== Task 3: sessão da fila (regra 9) + janela de carga ==============

/// A sessão salva de um contexto reto na faixa `current_id`, `position`
/// segundos adiante — como o app a traria do `queue.json` (Task 9).
fn session_of(context: &str, ids: &[u64], current_id: u64, position: f64) -> EngineSnapshot {
    let at = ids
        .iter()
        .position(|id| *id == current_id)
        .expect("a faixa da barra no contexto");
    EngineSnapshot {
        context_uri: context.into(),
        order: (0..ids.len()).collect(),
        pos: Some(at),
        queued: Vec::new(),
        current: Some((track(current_id), Origin::Context)),
        shuffle: false,
        repeat: RepeatMode::Off,
        position_secs: Some(position),
    }
}

/// (regra 9) A sessão volta: o Restore põe a barra PAUSADA na posição
/// salva (nada toca no começo do app), o `Place` completa a ordem EXATA
/// em volta — as tocadas antes, o que vem depois — e o Play retoma a
/// MESMA faixa da posição salva, com a fila manual (duplicatas) de
/// volta.
#[test]
fn restore_resumes_paused_with_exact_order() {
    let bytes = fixture("long.mp4");
    let fetch = Arc::new(FakeFetch::new().with_file(URL_LONG, bytes));
    let make_resolver = || FakeResolver::new().mp4s(&[1, 2, 3, 4, 5, 6, 9], URL_LONG);
    let (a, _stats) = Harness::on_slow_fake(Arc::clone(&fetch) as Arc<dyn Fetch>, make_resolver());
    // a sessão viva: embaralhada, andou duas, com a 9 enfileirada duas vezes
    a.send(Command::Shuffle(true));
    a.send(load(&[1, 2, 3, 4, 5, 6]));
    let _first = started_id(&wait_for(&a.events, started_any())).expect("primeira");
    a.send(Command::Next);
    let second = started_id(&wait_for(&a.events, started_any())).expect("segunda");
    a.send(Command::AddToQueue(track(9)));
    a.send(Command::AddToQueue(track(9)));
    wait_until(|| a.position().is_some_and(|position| position > 0.5));
    a.send(Command::Pause);
    wait_for(&a.events, |event| matches!(event, Event::Paused));
    let before = last_view(&a.seen(), |view| {
        view.current
            .as_ref()
            .is_some_and(|track| track.id == second)
    });
    let snapshot = a.handle.snapshot();
    assert_eq!(
        snapshot.current.as_ref().map(|(track, _)| track.id),
        Some(second),
        "o retrato traz a faixa da barra"
    );
    assert_eq!(
        ids(&snapshot.queued),
        vec![9, 9],
        "a fila manual, duplicatas"
    );
    let saved = snapshot.position_secs.unwrap_or(0.0);
    assert!(saved > 0.4, "a posição ouvida foi salva: {saved}");

    // o app reinicia: nada toca, a barra espera pausada na posição salva
    let (b, _stats) = Harness::on_slow_fake(fetch, make_resolver());
    b.send(Command::Restore(snapshot));
    let restored = wait_for_view(&b.events, |view| {
        view.current
            .as_ref()
            .is_some_and(|track| track.id == second)
    });
    assert!(
        b.handle
            .position_secs()
            .is_some_and(|position| (position - saved).abs() < 0.05),
        "pausada na posição salva"
    );
    assert!(
        !b.seen().iter().any(|event| started_id(event).is_some()),
        "começar o app não toca nada (regra 9)"
    );
    assert_eq!(restored.context_uri, before.context_uri);
    assert_eq!(ids(&restored.queued), vec![9, 9], "a fila manual voltou");
    // o contexto chega: a ordem EXATA completa em volta
    b.send(Command::Place {
        tracks: (1..=6).map(track).collect(),
        at: None,
    });
    let after = wait_for_view(&b.events, |view| {
        view.current
            .as_ref()
            .is_some_and(|track| track.id == second)
            && !view.next_up.is_empty()
    });
    assert_eq!(
        ids(&after.next_up),
        ids(&before.next_up),
        "a ordem exata: as tocadas ficaram antes, o que vem segue"
    );
    assert_eq!(ids(&after.queued), vec![9, 9]);
    // e o Play retoma a MESMA faixa, da posição salva
    b.send(Command::Resume);
    wait_for(&b.events, started(second));
    wait_until(|| b.position().is_some_and(|position| position > saved + 0.2));
    assert!(
        b.position()
            .is_some_and(|position| position >= saved - 0.05),
        "retoma da posição salva, não do começo"
    );
    b.send(Command::Stop);
    wait_for(&b.events, |event| matches!(event, Event::Stopped));
}

/// (regra 9) Um play que vem depois do Restore vence: o contexto da
/// sessão chega atrasado e não muda nada — o novo contexto segue intacto.
#[test]
fn restore_then_play_takes_precedence() {
    let bytes = fixture("gapless.mp4");
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes));
    let resolver = FakeResolver::new().mp4s(&[5, 6, 11, 12], URL_A);
    let (harness, _stats) = Harness::on_slow_fake(fetch, resolver);
    harness.send(Command::Restore(session_of("list:5,6", &[5, 6], 5, 2.0)));
    wait_for_view(&harness.events, |view| {
        view.current.as_ref().is_some_and(|track| track.id == 5)
    });
    assert_eq!(harness.position(), Some(2.0), "a barra espera na posição");
    // o usuário toca outra coisa antes do contexto da sessão chegar
    harness.send(load(&[11, 12]));
    wait_for(&harness.events, started(11));
    // o contexto da sessão chega ATRASADO: um load em curso vence
    harness.send(Command::Place {
        tracks: vec![track(5), track(6)],
        at: None,
    });
    thread::sleep(Duration::from_millis(100));
    let view = last_view(&harness.seen(), |view| {
        view.current.as_ref().is_some_and(|track| track.id == 11)
    });
    assert_eq!(ids(&view.next_up), vec![12], "o play novo vence");
    assert!(
        !harness
            .seen()
            .iter()
            .any(|event| matches!(event, Event::Started { id: 5, .. })),
        "a sessão não tocou pelo caminho"
    );
    // e o novo contexto segue intacto
    harness.send(Command::Next);
    wait_for(&harness.events, started(12));
    harness.send(Command::Stop);
    wait_for(&harness.events, |event| matches!(event, Event::Stopped));
}

/// (§21-44) A linha de uma playlist longa começa JÁ — só a faixa dela —
/// e Next enquanto o contexto vem aplica quando ele chega: a linha de
/// baixo toca, a faixa que tocava antes NUNCA volta, e nada de autoplay.
#[test]
fn next_while_loading_applies_when_known() {
    let bytes = fixture("gapless.mp4");
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes));
    let resolver = FakeResolver::new().mp4s(&[1, 2, 3, 7, 8, 9], URL_A);
    let (harness, _stats) = Harness::on_slow_fake(fetch, resolver);
    // a faixa que tocava antes da janela abrir
    harness.send(load(&[1, 2]));
    wait_for(&harness.events, started(1));
    // a linha clicada começa sozinha: "Playing from" já nomeia a playlist
    harness.send(Command::Load {
        context_uri: "list:3,7,8,9".into(),
        tracks: vec![track(7)],
        start: Start::Track(track(7)),
    });
    wait_for(&harness.events, started(7));
    let at_seven = harness
        .seen()
        .iter()
        .position(|event| matches!(event, Event::Started { id: 7, .. }))
        .expect("a 7 começou");
    // Next enquanto o contexto ainda é lido: o passo espera
    harness.send(Command::Next);
    thread::sleep(Duration::from_millis(150));
    let meanwhile = &harness.seen()[at_seven + 1..];
    assert!(
        !meanwhile.iter().any(|event| started_id(event).is_some()),
        "nada toca enquanto o contexto vem — a anterior nunca volta"
    );
    assert!(
        !meanwhile
            .iter()
            .any(|event| matches!(event, Event::NeedAutoplay { .. })),
        "sem autoplay enquanto o contexto vem (§21-44)"
    );
    // o contexto chega: o passo aplica da faixa carregando
    harness.send(Command::Place {
        tracks: vec![track(3), track(7), track(8), track(9)],
        at: Some(1),
    });
    wait_for(&harness.events, started(8));
    let seen = harness.seen();
    let played_after: Vec<u64> = seen[at_seven + 1..].iter().filter_map(started_id).collect();
    assert_eq!(
        played_after,
        vec![8],
        "só o alvo do passo tocou depois da janela abrir"
    );
    // a fila segue do alvo: o resto embaixo, as de cima por Previous
    let view = last_view(&harness.seen(), |view| {
        view.current.as_ref().is_some_and(|track| track.id == 8)
    });
    assert_eq!(ids(&view.next_up), vec![9]);
    assert_eq!(view.context_uri, "list:3,7,8,9");
    harness.send(Command::Prev);
    wait_for(&harness.events, started(7));
    harness.send(Command::Prev);
    wait_for(&harness.events, started(3));
    harness.send(Command::Stop);
    wait_for(&harness.events, |event| matches!(event, Event::Stopped));
}

/// (§21-44) As páginas seguintes da lista podem chegar antes OU depois
/// do `Place`: antes, esperam na janela e entram com o contexto; depois,
/// juntam ao fim da ordem. Nenhuma duplica a que já estava.
#[test]
fn late_pages_join_the_context() {
    let bytes = fixture("gapless.mp4");
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes));
    let resolver = FakeResolver::new().mp4s(&[7, 8, 9, 10], URL_A);
    let (harness, _stats) = Harness::on_fake(fetch, resolver);
    harness.send(Command::Load {
        context_uri: "tidal:album:1".into(),
        tracks: vec![track(7)],
        start: Start::Track(track(7)),
    });
    wait_for(&harness.events, started(7));
    // A página chega antes do contexto completo: entra junto com ele.
    harness.send(Command::ExtendContext {
        tracks: vec![track(9)],
    });
    harness.send(Command::Place {
        tracks: vec![track(7), track(8)],
        at: Some(0),
    });
    let view = wait_for_view(&harness.events, |view| {
        view.current.as_ref().is_some_and(|track| track.id == 7)
    });
    assert_eq!(ids(&view.next_up), vec![8, 9]);
    // E uma página que chega DEPOIS do Place junta no fim.
    harness.send(Command::ExtendContext {
        tracks: vec![track(10)],
    });
    wait_for_view(&harness.events, |view| ids(&view.next_up) == vec![8, 9, 10]);
    harness.send(Command::Stop);
    wait_for(&harness.events, |event| matches!(event, Event::Stopped));
}

/// (§34-44) Play/Space durante a carga decide a faixa carregando: com o
/// passo pendente, Pause faz o ALVO nascer pausado — nada soa até o
/// Resume entregar.
#[test]
fn play_during_load_decides_the_loading_song() {
    let bytes = fixture("gapless.mp4");
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes));
    let resolver = FakeResolver::new().mp4s(&[1, 2, 3, 7, 8, 9], URL_A);
    let (harness, _stats) = Harness::on_slow_fake(fetch, resolver);
    harness.send(load(&[1, 2]));
    wait_for(&harness.events, started(1));
    harness.send(Command::Load {
        context_uri: "list:3,7,8,9".into(),
        tracks: vec![track(7)],
        start: Start::Track(track(7)),
    });
    wait_for(&harness.events, started(7));
    harness.send(Command::Next);
    // Play/Space durante a carga: o alvo NÃO vai tocar quando chegar
    harness.send(Command::Pause);
    wait_for(&harness.events, |event| matches!(event, Event::Paused));
    harness.send(Command::Place {
        tracks: vec![track(3), track(7), track(8), track(9)],
        at: Some(1),
    });
    // a fila andou para o alvo, mas nada soa: a decisão vale
    let view = wait_for_view(&harness.events, |view| {
        view.current.as_ref().is_some_and(|track| track.id == 8)
    });
    assert_eq!(ids(&view.next_up), vec![9]);
    thread::sleep(Duration::from_millis(150));
    assert!(
        !harness
            .seen()
            .iter()
            .any(|event| matches!(event, Event::Started { id: 8, .. })),
        "o alvo nasceu pausado: a decisão de Play/Space vale"
    );
    // e o Play entrega o alvo
    harness.send(Command::Resume);
    wait_for(&harness.events, started(8));
    harness.send(Command::Stop);
    wait_for(&harness.events, |event| matches!(event, Event::Stopped));
}

/// (§21-44) O fim natural da faixa carregando, com o contexto ainda
/// vindo, espera por ele: sem autoplay, sem encerrar — o fim vale um
/// passo e a linha de baixo toca quando o contexto chega.
#[test]
fn loading_song_end_waits_for_context() {
    let bytes = fixture("gapless.mp4");
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes));
    let resolver = FakeResolver::new().mp4s(&[7, 8, 9], URL_A);
    let (harness, _stats) = Harness::on_fake(fetch, resolver);
    harness.send(Command::Load {
        context_uri: "list:7,8,9".into(),
        tracks: vec![track(7)],
        start: Start::Track(track(7)),
    });
    wait_for(&harness.events, started(7));
    // a faixa carregando acaba ANTES do contexto chegar
    wait_for(&harness.events, finished(7));
    assert!(
        !harness
            .seen()
            .iter()
            .any(|event| matches!(event, Event::NeedAutoplay { .. })),
        "a exaustão não pede rádio enquanto o contexto vem"
    );
    assert!(
        !harness
            .seen()
            .iter()
            .any(|event| matches!(event, Event::QueueEnded)),
        "a fila não encerra enquanto o contexto vem"
    );
    harness.send(Command::Place {
        tracks: vec![track(7), track(8), track(9)],
        at: Some(0),
    });
    wait_for(&harness.events, started(8));
    // e o contexto segue até o fim de verdade
    wait_for(&harness.events, started(9));
    wait_for(&harness.events, queue_ended);
}

/// (§21-44) Passos que se cancelam (Next e depois Previous, com o
/// contexto ainda vindo): a própria faixa carregando toca de novo, do
/// começo — quem decide é o líquido dos passos.
#[test]
fn cancelled_steps_replay_the_loading_song() {
    let bytes = fixture("long.mp4");
    let fetch = Arc::new(FakeFetch::new().with_file(URL_LONG, bytes));
    let resolver = FakeResolver::new().mp4s(&[1, 2, 7, 8], URL_LONG);
    let (harness, _stats) = Harness::on_slow_fake(fetch, resolver);
    harness.send(load(&[1, 2]));
    wait_for(&harness.events, started(1));
    harness.send(Command::Load {
        context_uri: "list:7,8".into(),
        tracks: vec![track(7)],
        start: Start::Track(track(7)),
    });
    wait_for(&harness.events, started(7));
    harness.send(Command::Next);
    harness.send(Command::Prev);
    thread::sleep(Duration::from_millis(100));
    harness.send(Command::Place {
        tracks: vec![track(7), track(8)],
        at: Some(0),
    });
    // os passos se cancelaram: a MESMA faixa, do começo
    wait_for(&harness.events, started(7));
    let seen = harness.seen();
    let at_seven = seen
        .iter()
        .position(|event| matches!(event, Event::Started { id: 7, .. }))
        .expect("a 7 começou");
    let played_after: Vec<u64> = seen[at_seven + 1..].iter().filter_map(started_id).collect();
    assert_eq!(
        played_after,
        vec![7],
        "só a própria faixa de novo — a anterior nunca voltou"
    );
    harness.send(Command::Stop);
    wait_for(&harness.events, |event| matches!(event, Event::Stopped));
}

/// (regra 9 — o alinhamento do `failed` do recon) Inacessível NÃO pula:
/// a faixa que falha o RESOLVE por transitório segura a fila NA posição
/// dela — `Held` com backoff, a fila não avança, nada é `Skipped` — e a
/// rede voltando toca a PRÓPRIA faixa, não a seguinte.
#[test]
fn unreachable_holds_position_not_skips() {
    let bytes = fixture("gapless.mp4");
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes));
    let resolver = FakeResolver::new()
        .with_error(2, FetchError::Transient, 6)
        .mp4s(&[1, 2, 3], URL_A);
    let (harness, _stats) = Harness::on_fake(fetch, resolver);
    harness.send(load(&[1, 2, 3]));
    wait_for(&harness.events, started(1));
    // a 2 não alcança o TIDAL: hold NA POSIÇÃO dela
    harness.send(Command::Next);
    let first_held = wait_for(&harness.events, |event| {
        matches!(event, Event::Held { id: 2, .. })
    });
    let mut first_attempt = 0;
    if let Event::Held { attempt, .. } = first_held {
        first_attempt = attempt;
    }
    let view = wait_for_view(&harness.events, |view| {
        view.current.as_ref().is_some_and(|track| track.id == 2)
    });
    assert_eq!(
        ids(&view.next_up),
        vec![3],
        "a fila segura na 2 — não avança por cima dela"
    );
    assert!(
        !harness
            .seen()
            .iter()
            .any(|event| matches!(event, Event::Skipped { .. })),
        "inacessível não é pulado (regra 9)"
    );
    // o backoff: 2 s dobrando, Held a cada tentativa — e a fila não anda
    // (a pré-carga da 2 pode ter gastado algumas das falhas em silêncio,
    // então o teste acompanha as tentativas que sobraram em vez de
    // fixá-las de antemão)
    let mut attempt = first_attempt;
    while !harness
        .seen()
        .iter()
        .any(|event| matches!(event, Event::Started { id: 2, .. }))
    {
        harness.clock.advance(hold_backoff(attempt));
        wait_for(&harness.events, |event| match event {
            Event::Held {
                id: 2,
                attempt: seen,
            } => *seen == attempt + 1,
            Event::Started { id: 2, .. } => true,
            _ => false,
        });
        attempt += 1;
        assert!(attempt < first_attempt + 8, "a faixa nunca voltou da rede");
        let held = last_view(&harness.seen(), |view| {
            view.current.as_ref().is_some_and(|track| track.id == 2)
        });
        assert_eq!(
            ids(&held.next_up),
            vec![3],
            "a posição segurou por todas as tentativas"
        );
    }
    let attempts: Vec<u32> = harness
        .seen()
        .iter()
        .filter_map(|event| match event {
            Event::Held { id: 2, attempt } => Some(*attempt),
            Event::Held { .. } => None,
            _ => None,
        })
        .collect();
    assert!(
        attempts.len() >= 2,
        "uma série de Held com backoff: {attempts:?}"
    );
    assert_eq!(
        attempts,
        (first_attempt..=first_attempt + attempts.len() as u32 - 1).collect::<Vec<u32>>(),
        "tentativas consecutivas: {attempts:?}"
    );
    // a rede voltou: a PRÓPRIA faixa toca (não a seguinte)
    assert!(
        !harness
            .seen()
            .iter()
            .any(|event| matches!(event, Event::Started { id: 3, .. })),
        "a seguinte não tocou no lugar da inacessível"
    );
    assert!(
        !harness
            .seen()
            .iter()
            .any(|event| matches!(event, Event::Skipped { .. })),
        "a faixa inacessível nunca foi pulada"
    );
    // e a fila segue dela até o fim
    wait_for(&harness.events, started(3));
    wait_for(&harness.events, queue_ended);
}

/// (regra 9 + r. 13-like) Recusa DEFINITIVA do resolve (4xx/DRM): a
/// faixa é pulada pelo avanço — `Skipped` com a razão, a seguinte toca e
/// a fila anda por cima dela.
#[test]
fn permanent_resolve_failure_skips_to_next() {
    let bytes = fixture("gapless.mp4");
    let (_, _, frames) = decoded(bytes.clone(), Container::Mp4);
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes));
    let resolver = FakeResolver::new()
        .with_error(1, FetchError::Permanent("sem licença".to_string()), 1)
        .mp4s(&[2, 3], URL_A);
    let (harness, stats) = Harness::on_fake(fetch, resolver);
    harness.send(load(&[1, 2, 3]));
    let skipped = wait_for(&harness.events, |event| {
        matches!(event, Event::Skipped { id: 1, .. })
    });
    match skipped {
        Event::Skipped { reason, .. } => {
            assert_eq!(reason, "sem licença");
            assert!(!reason.contains("https://"), "URL vazou na razão");
        }
        _ => unreachable!("já conferido no wait_for"),
    }
    wait_for(&harness.events, started(2));
    // a fila ANDOU pela recusada: a 2 é a corrente, a 3 vem
    let view = last_view(&harness.seen(), |view| {
        view.current.as_ref().is_some_and(|track| track.id == 2)
    });
    assert_eq!(ids(&view.next_up), vec![3], "o avanço passou por cima");
    wait_for(&harness.events, started(3));
    wait_for(&harness.events, queue_ended);
    assert_eq!(
        stats.played_frames(),
        frames * 2,
        "só as faixas boas tocaram"
    );
}

/// (regra 9) A faixa da barra era da fila manual: a sessão traz ela de
/// volta COM a origem — o contexto completa em volta da posição e
/// Previous alcança a do contexto antes dela.
#[test]
fn restore_brings_back_a_queued_bar_song() {
    let bytes = fixture("long.mp4");
    let fetch = Arc::new(FakeFetch::new().with_file(URL_LONG, bytes));
    let make_resolver = || FakeResolver::new().mp4s(&[1, 2, 3, 9], URL_LONG);
    let (a, _stats) = Harness::on_slow_fake(Arc::clone(&fetch) as Arc<dyn Fetch>, make_resolver());
    a.send(load(&[1, 2, 3]));
    wait_for(&a.events, started(1));
    a.send(Command::Next);
    wait_for(&a.events, started(2));
    a.send(Command::AddToQueue(track(9)));
    a.send(Command::Next);
    wait_for(&a.events, started(9));
    wait_until(|| a.position().is_some_and(|position| position > 0.3));
    a.send(Command::Pause);
    wait_for(&a.events, |event| matches!(event, Event::Paused));
    let before = last_view(&a.seen(), |view| {
        view.current.as_ref().is_some_and(|track| track.id == 9)
    });
    let snapshot = a.handle.snapshot();
    assert_eq!(
        snapshot
            .current
            .as_ref()
            .map(|(track, origin)| (track.id, *origin)),
        Some((9, Origin::Queued)),
        "o retrato guarda a origem da fila manual"
    );
    // restaura: a 9 na barra, o contexto em volta da posição dele
    let (b, _stats) = Harness::on_slow_fake(fetch, make_resolver());
    b.send(Command::Restore(snapshot));
    b.send(Command::Place {
        tracks: vec![track(1), track(2), track(3)],
        at: None,
    });
    let after = wait_for_view(&b.events, |view| {
        view.current.as_ref().is_some_and(|track| track.id == 9) && !view.next_up.is_empty()
    });
    assert_eq!(ids(&after.next_up), ids(&before.next_up));
    assert_eq!(after.context_uri, before.context_uri);
    // o Play retoma a 9; Previous dela alcança a do contexto antes (a 2)
    b.send(Command::Resume);
    wait_for(&b.events, started(9));
    b.send(Command::Prev);
    wait_for(&b.events, started(2));
    b.send(Command::Stop);
    wait_for(&b.events, |event| matches!(event, Event::Stopped));
}

/// (regra 9) A sessão de uma RÁDIO volta como estação: o uri
/// `tidal:station:` carrega o autoplay — a faixa entra só na memória
/// global de tocadas, nunca na do "contexto" da estação.
#[test]
fn station_session_restores_as_autoplay() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("recent_plays.json");
    let bytes = fixture("gapless.mp4");
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes));
    let resolver = FakeResolver::new().mp4s(&[7], URL_A);
    let harness = Harness::on_fake_with_state(fetch, resolver, dir.path().to_path_buf());
    let snapshot = session_of("tidal:station:42", &[7], 7, 0.0);
    harness.send(Command::Restore(snapshot));
    harness.send(Command::Place {
        tracks: vec![track(7)],
        at: None,
    });
    let view = wait_for_view(&harness.events, |view| {
        view.current.as_ref().is_some_and(|track| track.id == 7)
    });
    assert_eq!(view.context_uri, "tidal:station:42", "a estação nomeia");
    drop(harness); // o Shutdown grava a memória agora
    let bytes = std::fs::read(&path).expect("recent_plays.json gravado");
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("\"u\":7"), "a faixa entrou no total: {text}");
    let value: serde_json::Value = serde_json::from_slice(&bytes).expect("json válido");
    let contexts = value
        .get("contexts")
        .and_then(|value| value.as_array())
        .cloned()
        .unwrap_or_default();
    let station_entries = contexts
        .iter()
        .filter(|entry| {
            entry
                .as_array()
                .and_then(|pair| pair.first())
                .and_then(|uri| uri.as_str())
                .is_some_and(|uri| uri == "tidal:station:42")
        })
        .count();
    assert_eq!(
        station_entries, 0,
        "autoplay levado: a estação não suja a memória por contexto"
    );
}

// ============================== Reprodução ===============================

/// Pausa: nenhuma escrita depois (a thread estaciona; o fake registra os
/// instantes) e nada se perde — a faixa completa toca após o `Resume`.
#[test]
fn pause_stops_all_writes() {
    let bytes = fixture("long.mp4");
    let (_, _, frames) = decoded(bytes.clone(), Container::Mp4);
    let fetch = Arc::new(FakeFetch::new().with_file(URL_LONG, bytes));
    let resolver = FakeResolver::new().mp4s(&[7], URL_LONG);
    let (harness, stats) = Harness::on_fake(fetch, resolver);
    harness.send(load_tracks(vec![long_track(7)]));
    // a pré-carga da durável não existe: o contexto é uma faixa só
    wait_for(&harness.events, started(7));
    wait_until(|| !stats.writes().is_empty());
    harness.send(Command::Pause);
    wait_for(&harness.events, |event| matches!(event, Event::Paused));

    let before = stats.writes();
    assert!(!before.is_empty(), "nada foi escrito antes da pausa");
    // 1 s inteiro (relógio falso) sem nenhuma escrita: a thread está
    // estacionada em recv() e o carregador está no portão
    harness.clock.advance(Duration::from_secs(1));
    thread::sleep(Duration::from_millis(100));
    let after = stats.writes();
    assert_eq!(after.len(), before.len(), "escreveu durante a pausa");
    assert!(
        after.iter().zip(before.iter()).all(|(a, b)| a.at == b.at),
        "os instantes de write mudaram durante a pausa"
    );

    // retoma: a faixa inteira toca até o fim — o anel não perdeu nada
    harness.send(Command::Resume);
    wait_for(&harness.events, |event| matches!(event, Event::Resumed));
    wait_for(&harness.events, queue_ended);
    assert_eq!(stats.played_frames(), frames);
    assert_eq!(stats.pauses(), 1);
    assert_eq!(stats.resumes(), 1);
}

/// Fim da fila: `Finished` e depois `QueueEnded`, a saída é parada
/// (drenada/liberada) e nenhuma escrita vem depois.
#[test]
fn queue_end_releases_output() {
    let bytes = fixture("gapless.mp4");
    let (_, _, frames) = decoded(bytes.clone(), Container::Mp4);
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes));
    let resolver = FakeResolver::new().mp4s(&[3], URL_A);
    let (harness, stats) = Harness::on_fake(fetch, resolver);
    harness.send(load(&[3]));
    wait_for(&harness.events, started(3));
    wait_for(&harness.events, queue_ended);

    let seen = harness.seen();
    let finished = seen
        .iter()
        .position(|event| matches!(event, Event::Finished { id: 3 }));
    let ended = seen
        .iter()
        .position(|event| matches!(event, Event::QueueEnded));
    assert!(
        finished.is_some_and(|at| ended.is_some_and(|end| at < end)),
        "Finished deve vir antes de QueueEnded: {seen:?}"
    );
    assert_eq!(stats.stops(), 1, "a saída não foi parada no fim da fila");
    assert_eq!(stats.starts().len(), 1);
    assert_eq!(stats.played_frames(), frames);
    let writes = stats.writes().len();
    thread::sleep(Duration::from_millis(100));
    assert_eq!(
        stats.writes().len(),
        writes,
        "escreveu depois do fim da fila"
    );
    assert_eq!(harness.position(), None);
}

/// `SetVolume(1.0)` (o padrão): os bytes na saída são idênticos aos do anel.
#[test]
fn full_volume_is_passthrough() {
    let bytes = fixture("gapless.mp4");
    let (_, expected_pcm, expected_frames) = decoded(bytes.clone(), Container::Mp4);
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes));
    let resolver = FakeResolver::new().mp4s(&[3], URL_A);
    let (harness, record) = Harness::on_recording(fetch, resolver);
    harness.send(load(&[3]));
    wait_for(&harness.events, queue_ended);
    let record = record.lock().expect("mutex");
    assert_eq!(record.bytes, expected_pcm, "os bytes divergem do anel");
    assert_eq!(record.played, expected_frames);
}

/// Volume em software: 0.5 escala cada amostra S16 pela metade.
#[test]
fn half_volume_scales_the_samples() {
    let bytes = fixture("gapless.mp4");
    let (_, expected_pcm, _) = decoded(bytes.clone(), Container::Mp4);
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes));
    let resolver = FakeResolver::new().mp4s(&[3], URL_A);
    let (harness, record) = Harness::on_recording(fetch, resolver);
    harness.send(Command::SetVolume(0.5));
    harness.send(load(&[3]));
    wait_for(&harness.events, queue_ended);
    let record = record.lock().expect("mutex");
    assert_eq!(record.bytes.len(), expected_pcm.len());
    assert_ne!(record.bytes, expected_pcm, "o volume não foi aplicado");
    let scaled = record.bytes.as_chunks::<2>().0;
    let plain = expected_pcm.as_chunks::<2>().0;
    for (out, expect) in scaled.iter().zip(plain.iter()) {
        let out = i16::from_le_bytes(*out);
        let expect = i16::from_le_bytes(*expect);
        let wanted = (f32::from(expect) * 0.5).round() as i16;
        assert_eq!(
            out, wanted,
            "amostra {expect} não foi escalada para {wanted}"
        );
    }
}

/// Saída com controle próprio de volume: o ganho vai para ela e as amostras
/// chegam intactas.
#[test]
fn hardware_volume_leaves_samples_untouched() {
    let bytes = fixture("gapless.mp4");
    let (_, expected_pcm, _) = decoded(bytes.clone(), Container::Mp4);
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes));
    let resolver = FakeResolver::new().mp4s(&[3], URL_A);
    let (harness, record) = Harness::on_recording(fetch, resolver);
    record.lock().expect("mutex").mixer = true;
    harness.send(Command::SetVolume(0.5));
    harness.send(load(&[3]));
    wait_for(&harness.events, queue_ended);
    let record = record.lock().expect("mutex");
    assert_eq!(record.bytes, expected_pcm, "o software mexeu nas amostras");
    assert_eq!(
        record.gains.last(),
        Some(&0.5),
        "o ganho não chegou à saída"
    );
}

/// Com volume de hardware o crossfade pedido é PULADO (sem mistura): a
/// saída é idêntica à sem crossfade — o status do app conta a
/// indisponibilidade em vez de sugerir uma mistura.
#[test]
fn hardware_volume_skips_crossfade_mix() {
    fn play_hw(crossfade_secs: u32) -> Vec<i16> {
        let (harness, record) =
            Harness::on_recording_paced(Arc::new(fade_pair()), fade_resolver(), crossfade_secs, 2);
        record.lock().expect("mutex").mixer = true;
        harness.send(Command::SetVolume(0.5));
        harness.send(load_tracks(vec![fade_track(1), fade_track(2)]));
        wait_for(&harness.events, started(2));
        wait_for(&harness.events, queue_ended);
        pcm16(&record.lock().expect("mutex").bytes)
    }

    assert_eq!(
        play_hw(10),
        play_hw(0),
        "com o mixer do dispositivo, o fade não mistura"
    );
}

/// O `resume` pergunta de novo: a saída pode ter mudado durante a pausa.
#[test]
fn volume_is_offered_again_after_resume() {
    let bytes = fixture("long.mp4");
    let fetch = Arc::new(FakeFetch::new().with_file(URL_LONG, bytes));
    let resolver = FakeResolver::new().mp4s(&[7], URL_LONG);
    let (harness, record) = Harness::on_recording_paced(fetch, resolver, 0, 20);
    harness.send(Command::SetVolume(0.5));
    harness.send(load_tracks(vec![long_track(7)]));
    wait_for(&harness.events, started(7));
    harness.send(Command::Pause);
    wait_for(&harness.events, |event| matches!(event, Event::Paused));
    let before = record.lock().expect("mutex").gains.len();
    harness.send(Command::Resume);
    wait_for(&harness.events, |event| matches!(event, Event::Resumed));
    wait_until(|| record.lock().expect("mutex").gains.len() > before);
}

/// Seek no meio da faixa: a posição reportada cai no alvo (±1 s) e a
/// reprodução segue até o fim.
#[test]
fn seek_lands_within_one_second() {
    let bytes = fixture("long.mp4");
    let fetch = Arc::new(FakeFetch::new().with_file(URL_LONG, bytes));
    let resolver = FakeResolver::new().mp4s(&[9], URL_LONG);
    let (harness, _stats) = Harness::on_fake(fetch, resolver);
    harness.send(load_tracks(vec![long_track(9)]));
    wait_for(&harness.events, started(9));
    // meio da faixa
    harness.send(Command::Seek(3.0));

    wait_until(|| {
        harness
            .position()
            .is_some_and(|position| (position - 3.0).abs() <= 1.0)
    });
    // e segue andando para frente do alvo
    wait_until(|| harness.position().is_some_and(|position| position > 4.0));
    wait_for(&harness.events, queue_ended);
    let seen = harness.seen();
    assert!(
        seen.iter()
            .any(|event| matches!(event, Event::Finished { id: 9 }))
    );
}

/// `Next` pula para a segunda faixa; `Prev` (no comecinho) volta.
#[test]
fn next_and_prev_switch_tracks() {
    let bytes = fixture("gapless.mp4");
    let fetch = Arc::new(
        FakeFetch::new()
            .with_file(URL_A, bytes.clone())
            .with_file(URL_B, bytes),
    );
    let resolver = FakeResolver::new()
        .mp4s(&[1], URL_A)
        .file(2, URL_B, Container::Mp4);
    let (harness, _stats) = Harness::on_fake(fetch, resolver);
    harness.send(load(&[1, 2]));
    wait_for(&harness.events, started(1));
    harness.send(Command::Next);
    wait_for(&harness.events, started(2));
    // posição < 3 s: Prev volta para a primeira
    harness.send(Command::Prev);
    wait_for(&harness.events, started(1));
    harness.send(Command::Stop);
    wait_for(&harness.events, |event| matches!(event, Event::Stopped));
    assert_eq!(harness.position(), None);
}

/// (regra 2) `AddToQueue` entra no fim da fila manual e toca depois da
/// atual — o fim natural da atual leva até ele.
#[test]
fn append_next_plays_after_current() {
    let bytes = fixture("gapless.mp4");
    let fetch = Arc::new(
        FakeFetch::new()
            .with_file(URL_A, bytes.clone())
            .with_file(URL_B, bytes),
    );
    let resolver = FakeResolver::new()
        .mp4s(&[1], URL_A)
        .file(2, URL_B, Container::Mp4);
    let (harness, _stats) = Harness::on_fake(fetch, resolver);
    harness.send(load(&[1]));
    wait_for(&harness.events, started(1));
    harness.send(Command::AddToQueue(track(2)));

    wait_for(&harness.events, finished(1));
    wait_for(&harness.events, started(2));
    wait_for(&harness.events, queue_ended);
    let seen = harness.seen();
    let first = seen
        .iter()
        .position(|event| matches!(event, Event::Finished { id: 1 }))
        .expect("Finished da faixa 1");
    let second = seen
        .iter()
        .position(|event| matches!(event, Event::Started { id: 2, .. }))
        .expect("Started da faixa 2");
    assert!(first < second, "Finished(1) deve vir antes de Started(2)");
}

// ======================== Unidades do player ==============================

/// Gapless: a próxima faixa é pré-carregada (≤ 30 s restando) e a troca
/// natural NÃO reinicia a saída — um único `start`, frames contínuos,
/// `Finished` e depois `Started`.
#[test]
fn gapless_swap_does_not_restart_output() {
    let track1 = fixture("gapless.mp4");
    let track2 = fixture("long.mp4");
    let (_, _, frames1) = decoded(track1.clone(), Container::Mp4);
    let (_, _, frames2) = decoded(track2.clone(), Container::Mp4);
    let fetch = Arc::new(
        FakeFetch::new()
            .with_file(URL_A, track1)
            .with_file(URL_LONG, track2),
    );
    let resolver = FakeResolver::new()
        .mp4s(&[1], URL_A)
        .file(2, URL_LONG, Container::Mp4);
    let calls = Arc::clone(&fetch);
    let (harness, stats) = Harness::on_fake(fetch, resolver);
    harness.send(load_tracks(vec![track(1), long_track(2)]));
    wait_for(&harness.events, started(1));
    // a pré-carga acontece ENQUANTO a faixa 1 toca (faltam ≤ 30 s)
    wait_until(|| calls.calls().iter().any(|url| url == URL_LONG));
    wait_for(&harness.events, finished(1));
    wait_for(&harness.events, started(2));
    wait_for(&harness.events, queue_ended);

    assert_eq!(stats.starts().len(), 1, "gapless reiniciou a saída");
    assert_eq!(stats.stops(), 1, "só o stop do fim da fila");
    assert_eq!(stats.played_frames(), frames1 + frames2);
    let seen = harness.seen();
    let first = seen
        .iter()
        .position(|event| matches!(event, Event::Finished { id: 1 }))
        .expect("Finished da faixa 1");
    let second = seen
        .iter()
        .position(|event| matches!(event, Event::Started { id: 2, .. }))
        .expect("Started da faixa 2");
    assert!(first < second, "Finished(1) deve vir antes de Started(2)");
}

/// Gapless com params diferentes: a troca drena, reabre no formato novo
/// e recomeça o contador — um stop + um start a mais.
#[test]
fn gapless_swap_with_different_params_restarts_output() {
    let track1 = fixture("gapless.mp4");
    let track2 = fixture("hires.flac");
    let (_, _, frames1) = decoded(track1.clone(), Container::Mp4);
    let (_, _, frames2) = decoded(track2.clone(), Container::Flac);
    let fetch = Arc::new(
        FakeFetch::new()
            .with_file(URL_A, track1)
            .with_file(URL_FLAC, track2),
    );
    let resolver = FakeResolver::new()
        .mp4s(&[1], URL_A)
        .file(2, URL_FLAC, Container::Flac);
    let (harness, stats) = Harness::on_fake(fetch, resolver);
    harness.send(load(&[1, 2]));
    wait_for(&harness.events, finished(1));
    wait_for(&harness.events, started(2));
    wait_for(&harness.events, queue_ended);
    assert_eq!(stats.starts().len(), 2, "params novos exigem stop+start");
    assert_eq!(stats.stops(), 2);
    assert_eq!(stats.played_frames(), frames1 + frames2);
}

/// Transitório (2 falhas, depois funciona): Held ×2 na MESMA faixa com
/// backoff 2 s → 4 s (relógio falso), e a faixa toca.
#[test]
fn transient_failure_holds_and_retries() {
    let bytes = fixture("gapless.mp4");
    let (_, _, frames) = decoded(bytes.clone(), Container::Mp4);
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes).with_error(
        URL_A,
        FetchError::Transient,
        2,
    ));
    let resolver = FakeResolver::new().mp4s(&[5], URL_A);
    let (harness, stats) = Harness::on_fake(fetch, resolver);
    harness.send(load(&[5]));

    wait_for(&harness.events, |event| {
        matches!(event, Event::Held { id: 5, attempt: 1 })
    });
    harness.clock.advance(Duration::from_secs(2)); // backoff da 1ª
    wait_for(&harness.events, |event| {
        matches!(event, Event::Held { id: 5, attempt: 2 })
    });
    harness.clock.advance(Duration::from_secs(4)); // backoff dobrado da 2ª
    wait_for(&harness.events, started(5));
    wait_for(&harness.events, queue_ended);

    let seen = harness.seen();
    let held: Vec<u32> = seen
        .iter()
        .filter_map(|event| match event {
            Event::Held { attempt, .. } => Some(*attempt),
            _ => None,
        })
        .collect();
    assert_eq!(held, vec![1, 2], "dois Held, tentativas 1 e 2");
    assert!(
        !seen
            .iter()
            .any(|event| matches!(event, Event::Skipped { .. })),
        "transitório não pode pular"
    );
    assert_eq!(stats.played_frames(), frames);
}

/// Permanente (4xx): Skipped e a próxima faixa toca.
#[test]
fn permanent_failure_skips_to_next() {
    let good = fixture("gapless.mp4");
    let (_, _, frames) = decoded(good.clone(), Container::Mp4);
    let fetch = Arc::new(
        FakeFetch::new()
            .with_file(URL_A, fixture("gapless.mp4"))
            .with_error(URL_A, FetchError::Permanent("HTTP 403".to_string()), 1)
            .with_file(URL_B, good),
    );
    let resolver = FakeResolver::new()
        .mp4s(&[1], URL_A)
        .file(2, URL_B, Container::Mp4);
    let calls = Arc::clone(&fetch);
    let (harness, stats) = Harness::on_fake(fetch, resolver);
    harness.send(load(&[1, 2]));
    let skipped = wait_for(&harness.events, |event| {
        matches!(event, Event::Skipped { id: 1, .. })
    });
    match skipped {
        Event::Skipped { reason, .. } => {
            assert_eq!(reason, "HTTP 403");
            assert!(!reason.contains("https://"), "URL vazou na razão");
        }
        _ => unreachable!("já conferido no wait_for"),
    }
    wait_for(&harness.events, started(2));
    wait_for(&harness.events, finished(2));
    wait_for(&harness.events, queue_ended);
    assert_eq!(stats.played_frames(), frames);
    assert_eq!(calls.calls(), vec![URL_A.to_string(), URL_B.to_string()]);
}

/// Backoff do hold: 2 s dobrando, teto 15 s.
#[test]
fn hold_backoff_doubles_to_the_cap() {
    assert_eq!(hold_backoff(1), Duration::from_secs(2));
    assert_eq!(hold_backoff(2), Duration::from_secs(4));
    assert_eq!(hold_backoff(3), Duration::from_secs(8));
    assert_eq!(hold_backoff(4), Duration::from_secs(15));
    assert_eq!(hold_backoff(5), Duration::from_secs(15));
    assert_eq!(hold_backoff(9), Duration::from_secs(15));
}

/// MPD protegido (ContentProtection): recusado ANTES de qualquer busca —
/// nada além do próprio MPD (que aqui é inline) é baixado — e a faixa é
/// pulada; a próxima toca.
#[test]
fn protected_track_is_skipped_to_next() {
    let good = fixture("gapless.mp4");
    let (_, _, frames) = decoded(good.clone(), Container::Mp4);
    let fetch = Arc::new(FakeFetch::new().with_file(URL_B, good));
    let resolver = FakeResolver::new()
        .dash(1, &protected_mpd())
        .mp4s(&[2], URL_B);
    let calls = Arc::clone(&fetch);
    let (harness, stats) = Harness::on_fake(fetch, resolver);
    harness.send(load(&[1, 2]));
    let skipped = wait_for(&harness.events, |event| {
        matches!(event, Event::Skipped { id: 1, .. })
    });
    match skipped {
        Event::Skipped { reason, .. } => {
            assert!(reason.contains("DRM"), "a razão deve dizer DRM: {reason}");
            assert!(!reason.contains("https://"), "URL vazou na razão");
        }
        _ => unreachable!("já conferido no wait_for"),
    }
    wait_for(&harness.events, started(2));
    wait_for(&harness.events, queue_ended);
    // nada do manifeste protegido foi baixado: nenhum init, nenhum segmento
    let mut calls = calls.calls();
    calls.retain(|url| url != URL_B);
    assert!(
        calls.is_empty(),
        "o MPD protegido não pode baixar nada: {calls:?}"
    );
    assert_eq!(stats.played_frames(), frames);
}

/// DASH ponta a ponta: init + segmentos buscados em SÉRIE pelo Fetch,
/// decodificados como um fluxo só até o fim da fila.
#[test]
fn dash_track_plays_segments_serially() {
    let (init, segments) = dash_parts();
    assert_eq!(segments.len(), 3, "o fixture tem 3 fragmentos");
    let mut whole = init.clone();
    for segment in &segments {
        whole.extend_from_slice(segment);
    }
    let (params, _, frames) = decoded(whole, Container::Mp4);
    assert_eq!(params.sample_rate, 44_100);

    let fetch = Arc::new(
        FakeFetch::new()
            .with_file(URL_INIT, init)
            .with_file(URL_SEG[0], segments[0].clone())
            .with_file(URL_SEG[1], segments[1].clone())
            .with_file(URL_SEG[2], segments[2].clone()),
    );
    let resolver = FakeResolver::new().dash(4, &dash_mpd());
    let calls = Arc::clone(&fetch);
    let (harness, stats) = Harness::on_fake(fetch, resolver);
    harness.send(load_tracks(vec![long_track(4)]));
    let started = wait_for(&harness.events, started(4));
    match started {
        Event::Started { params, .. } => assert_eq!(params.sample_rate, 44_100),
        _ => unreachable!("já conferido no wait_for"),
    }
    wait_for(&harness.events, queue_ended);
    assert_eq!(
        stats.played_frames(),
        frames,
        "o DASH tocou menos que o fluxo"
    );
    // buscas em série: init e os segmentos na ordem
    assert_eq!(
        calls.calls(),
        vec![
            URL_INIT.to_string(),
            URL_SEG[0].to_string(),
            URL_SEG[1].to_string(),
            URL_SEG[2].to_string(),
        ]
    );
}

/// Seek no DASH: o segmento certo via MPD refinado pelo `tfdt`, e a
/// posição cai no alvo (±1 s).
#[test]
fn dash_seek_lands_within_one_second() {
    let (init, segments) = dash_parts();
    let fetch = Arc::new(
        FakeFetch::new()
            .with_file(URL_INIT, init)
            .with_file(URL_SEG[0], segments[0].clone())
            .with_file(URL_SEG[1], segments[1].clone())
            .with_file(URL_SEG[2], segments[2].clone()),
    );
    let resolver = FakeResolver::new().dash(8, &dash_mpd());
    let calls = Arc::clone(&fetch);
    let (harness, _stats) = Harness::on_fake(fetch, resolver);
    harness.send(load_tracks(vec![long_track(8)]));
    wait_for(&harness.events, started(8));
    // 5 s: dentro do terceiro segmento (tfdt 4,04 s)
    harness.send(Command::Seek(5.0));
    wait_until(|| {
        harness
            .position()
            .is_some_and(|position| (position - 5.0).abs() <= 1.0)
    });
    wait_for(&harness.events, queue_ended);
    // o seek rebuscou o init e o segmento certo (3.m4s), não os anteriores
    let calls = calls.calls();
    assert_eq!(calls.iter().filter(|url| *url == URL_INIT).count(), 2);
    // Em fluxo, o alvo vem no prefixo do seek: ao menos uma busca (a
    // inicial pode já tê-lo puxado antes do salto, sem determinismo).
    assert!(
        calls.iter().filter(|url| *url == URL_SEG[2]).count() >= 1,
        "o seek precisa rebuscar o segmento do alvo: {calls:?}"
    );
    assert_eq!(calls.iter().filter(|url| *url == URL_SEG[0]).count(), 1);
}

/// Troca de faixa cancela a thread de busca: com o 3.º segmento do DASH
/// travado, a faixa A começa a tocar, o Next abandona a carga — a thread
/// da A morre no cancelamento (nada além do travado é pedido) e a B toca
/// até o fim da fila.
#[test]
fn troca_de_faixa_cancela_a_thread_de_busca() {
    let (init, segments) = dash_parts();
    assert_eq!(segments.len(), 3, "o fixture tem 3 fragmentos");
    // MPD com 6 segmentos (os 3 fragmentos em rodada): a busca da A nunca
    // pode passar do 3.º.
    let mpd = r#"<MPD mediaPresentationDuration="PT12.12S"><Period><AdaptationSet>
<Representation id="audio" codecs="mp4a.40.2" audioSamplingRate="44100" bandwidth="128000">
<SegmentTemplate initialization="https://dash.test/init.mp4" media="https://dash.test/6/$Number$.m4s" startNumber="1" timescale="44100">
<SegmentTimeline><S t="0" d="89088" r="5"/></SegmentTimeline>
</SegmentTemplate></Representation></AdaptationSet></Period></MPD>"#
        .to_string();
    let urls: Vec<String> = (1..=6)
        .map(|indice| format!("https://dash.test/6/{indice}.m4s"))
        .collect();
    let trava = Arc::new(Trava::nova());
    let mut fetch = FakeFetch::new()
        .with_file(URL_INIT, init)
        .com_trava(&urls[2], Arc::clone(&trava))
        .with_file(URL_B, fixture("gapless.mp4"));
    for (indice, url) in urls.iter().enumerate() {
        fetch = fetch.with_file(url, segments[indice % segments.len()].clone());
    }
    let fetch = Arc::new(fetch);
    let resolver = FakeResolver::new()
        .dash(7, &mpd)
        .file(8, URL_B, Container::Mp4);
    let calls = Arc::clone(&fetch);
    let (harness, stats) = Harness::on_fake(fetch, resolver);
    harness.send(load_tracks(vec![long_track(7), long_track(8)]));
    wait_for(&harness.events, started(7));
    // A thread da A chegou ao 3.º segmento e travou nele.
    wait_until(|| calls.calls().iter().any(|url| url == &urls[2]));
    // A troca abandona a carga da A: a B toca até o fim da fila.
    harness.send(Command::Next);
    wait_for(&harness.events, started(8));
    wait_for(&harness.events, queue_ended);
    // Libera a trava: a thread da A, cancelada, morre sem pedir o resto.
    trava.liberar();
    thread::sleep(Duration::from_millis(300));
    let chamadas = calls.calls();
    for url in &urls[3..] {
        assert!(
            !chamadas.iter().any(|pedido| pedido == url),
            "a thread cancelada buscou {url} depois da troca: {chamadas:?}"
        );
    }
    assert!(stats.played_frames() > 0, "a B tocou até o fim");
}

#[test]
fn unity_volume_is_passthrough() {
    let mut bytes = Vec::new();
    bytes.extend(1234i16.to_le_bytes());
    bytes.extend((-2i16).to_le_bytes());
    apply_volume(&mut bytes, audio_out::PcmFormat::S16Le, 1.0);
    assert_eq!(i16::from_le_bytes([bytes[0], bytes[1]]), 1234);
    assert_eq!(i16::from_le_bytes([bytes[2], bytes[3]]), -2);
}

/// (M3) Volume de volta em 1.0 no MEIO do fade: o limiter continua
/// enquanto a faixa que sai ainda mistura (o `outgoing` carrega o fator
/// antigo); sem fade, 1.0 volta ao passthrough bit-perfect.
#[test]
fn limiter_stays_while_the_outgoing_mixes_at_volume_one() {
    assert!(limiter_needed(3_000, 1.0, true), "fade ainda misturando");
    assert!(!limiter_needed(3_000, 1.0, false), "sem fade: passthrough");
    assert!(limiter_needed(3_000, 0.5, false), "volume fora de 1.0");
    assert!(!limiter_needed(0, 0.5, true), "crossfade desligado");
}

#[test]
fn half_volume_scales_s16_and_s32() {
    let mut bytes = Vec::new();
    bytes.extend(1000i16.to_le_bytes());
    apply_volume(&mut bytes, audio_out::PcmFormat::S16Le, 0.5);
    assert_eq!(i16::from_le_bytes([bytes[0], bytes[1]]), 500);

    let mut bytes = Vec::new();
    bytes.extend(1_000_000i32.to_le_bytes());
    apply_volume(&mut bytes, audio_out::PcmFormat::S32Le, 0.5);
    assert_eq!(
        i32::from_le_bytes(bytes[..4].try_into().expect("amostra")),
        500_000
    );
}

#[test]
fn volume_zero_silences() {
    let mut bytes = Vec::new();
    bytes.extend((-30_000i16).to_le_bytes());
    apply_volume(&mut bytes, audio_out::PcmFormat::S16Le, 0.0);
    assert_eq!(i16::from_le_bytes([bytes[0], bytes[1]]), 0);
}

/// Debug de nenhum tipo do motor vazam a URL assinada (nem o token):
/// manifesto, comando, fila e MPD já parseado.
#[test]
fn debug_never_leaks_the_stream_url() {
    const URL: &str = "https://x.example/stream?token=deadbeef";
    let mpd = format!(
        r#"<MPD><Period><AdaptationSet><Representation id="a" codecs="mp4a.40.2"><SegmentTemplate initialization="{URL}" media="{URL}/$Number$" timescale="44100"><SegmentTimeline><S t="0" d="44100"/></SegmentTimeline></SegmentTemplate></Representation></AdaptationSet></Period></MPD>"#
    );
    let manifest = ManifestSpec::HttpFile {
        url: URL.to_string(),
        container: Container::Flac,
    };
    let command = Command::Load {
        context_uri: "list:7".into(),
        tracks: vec![track(7)],
        start: Start::Beginning,
    };
    let mut queue = Queue::seeded(1);
    queue.load(
        "list:7".into(),
        vec![track(7)],
        Start::Beginning,
        &BlockedSet::default(),
    );
    let parsed = DashManifest::parse(&mpd).expect("MPD");

    let debugs = [
        format!("{manifest:?}"),
        format!("{command:?}"),
        format!("{queue:?}"),
        format!("{parsed:?}"),
    ];
    for debug in &debugs {
        assert!(!debug.contains("deadbeef"), "token no Debug: {debug}");
        assert!(!debug.contains("x.example"), "URL no Debug: {debug}");
        assert!(!debug.contains("https://"), "URL no Debug: {debug}");
    }
    // os placeholders aparecem e o resto não some
    assert!(debugs[0].contains("<stream url>"), "{}'", debugs[0]);
}

/// A palavra da posição: ida e volta, saturação e taxa 0 = nada tocando.
#[test]
fn position_word_roundtrips_and_saturates() {
    for (frames, rate_hz) in [
        (0, 44_100),
        (132_300, 44_100),
        (18_432_000, 96_000),
        (1, 192_000),
    ] {
        let word = PositionShared::pack(frames, rate_hz);
        assert_eq!(PositionShared::unpack(word), (frames, rate_hz));
    }
    // frames satura no teto dos 44 bits; taxa satura na máscara dos 20
    assert_eq!(
        PositionShared::unpack(PositionShared::pack(u64::MAX, 44_100)),
        (POSITION_MAX_FRAMES, 44_100)
    );
    assert_eq!(
        PositionShared::unpack(PositionShared::pack(1_000, u32::MAX)),
        (1_000, POSITION_RATE_MASK as u32)
    );
    // taxa 0: palavra 0, nada tocando
    assert_eq!(PositionShared::pack(1_000, 0), 0);
    assert_eq!(PositionShared::unpack(0), (0, 0));
}

/// A posição sai da palavra única: set, divisão e clear.
#[test]
fn position_shared_sets_divides_and_clears() {
    let shared = PositionShared::default();
    assert_eq!(shared.position_secs(), None);
    shared.set(44_100, 44_100);
    assert_eq!(shared.position_secs(), Some(1.0));
    shared.set(22_050, 44_100);
    assert_eq!(shared.position_secs(), Some(0.5));
    shared.clear();
    assert_eq!(shared.position_secs(), None);
}
// =============== Task 6a: crossfade de potência igual + limiter ===============

/// Amostras S16 (intercaladas) dos bytes da saída.
fn pcm16(bytes: &[u8]) -> Vec<i16> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|chunk| i16::from_le_bytes(*chunk))
        .collect()
}

/// Uma janela de `frames` frames de um PCM estéreo a partir do frame `at`.
fn window(pcm: &[i16], at: usize, frames: usize) -> Vec<i16> {
    pcm[at * 2..(at + frames) * 2].to_vec()
}

/// Onde `inner` aparece em `outer` (frames estéreo), a partir do frame
/// `from`; devolve o frame.
fn find_frames(outer: &[i16], inner: &[i16], from: usize) -> Option<usize> {
    let width = inner.len();
    if width == 0 || outer.len() < width {
        return None;
    }
    (from * 2..=outer.len() - width)
        .step_by(2)
        .find(|at| &outer[*at..*at + width] == inner)
        .map(|at| at / 2)
}

/// O PCM no volume `factor` (o mesmo arredondamento do `apply_volume`).
fn scaled(pcm: &[i16], factor: f32) -> Vec<i16> {
    pcm.iter()
        .map(|sample| (f32::from(*sample) * factor).round() as i16)
        .collect()
}

/// O PCM S16 decodificado do fixture (o que o limiter vê no anel).
fn decoded16(name: &str) -> (StreamParams, Vec<i16>, u64) {
    let (params, bytes, frames) = decoded(fixture(name), Container::Mp4);
    (params, pcm16(&bytes), frames)
}

/// O fetch com a `gapless.mp4` em `URL_A` e a `long.mp4` em `URL_LONG`.
fn gapless_then_long() -> FakeFetch {
    FakeFetch::new()
        .with_file(URL_A, fixture("gapless.mp4"))
        .with_file(URL_LONG, fixture("long.mp4"))
}

/// O par (faixa 1, faixa 2) da `gapless.mp4`/`long.mp4` no resolver.
fn gapless_long_resolver() -> FakeResolver {
    FakeResolver::new()
        .mp4s(&[1], URL_A)
        .file(2, URL_LONG, Container::Mp4)
}

/// Reproduz as duas faixas até o fim e devolve o PCM S16 que chegou à
/// saída.
fn play_pair(
    fetch: FakeFetch,
    resolver: FakeResolver,
    volume: f32,
    crossfade_secs: u32,
) -> Vec<i16> {
    // o crossfade vai na MONTAGEM (como o app: `SetCrossfade` no começo)
    let (harness, record) =
        Harness::on_recording_with_crossfade(Arc::new(fetch), resolver, crossfade_secs);
    harness.send(Command::SetVolume(volume));
    harness.send(load_tracks(vec![track(1), long_track(2)]));
    wait_for(&harness.events, started(2));
    wait_for(&harness.events, queue_ended);
    pcm16(&record.lock().expect("mutex").bytes)
}

/// Gapless ligado (o padrão): a próxima faixa é pré-carregada num
/// segundo anel enquanto a atual toca — a busca dela chega antes do fim.
#[test]
fn gapless_on_preloads_next_while_first_plays() {
    let fetch = Arc::new(fade_pair());
    let calls = Arc::clone(&fetch);
    let (harness, _stats) = Harness::on_slow_fake(fetch, fade_resolver());
    harness.send(load_tracks(vec![fade_track(1), fade_track(2)]));
    wait_for(&harness.events, started(1));
    // a pré-carga roda a cada pump: a busca da 2 chega com a 1 tocando
    wait_until(|| calls.calls().iter().any(|url| url == URL_FADE_B));
    assert!(
        !harness
            .seen()
            .iter()
            .any(|event| matches!(event, Event::Finished { id: 1 })),
        "a 2 foi buscada antes do fim da 1"
    );
    harness.send(Command::Stop);
    wait_for(&harness.events, |event| matches!(event, Event::Stopped));
}

/// Gapless desligado: sem pré-carga — a próxima faixa só é buscada
/// quando a atual termina, e a fila anda mesmo assim.
#[test]
fn gapless_off_skips_preload() {
    let fetch = Arc::new(fade_pair());
    let calls = Arc::clone(&fetch);
    let (harness, _stats) = Harness::on_slow_fake(fetch, fade_resolver());
    harness.send(Command::SetGapless(false));
    harness.send(load_tracks(vec![fade_track(1), fade_track(2)]));
    wait_for(&harness.events, started(1));
    // uma janela em que a pré-carga teria corrido dezenas de vezes
    // (passinho generoso: a faixa 1 dura ~15 s de áudio)
    let watch = Instant::now();
    while watch.elapsed() < Duration::from_millis(500) {
        assert!(
            !calls.calls().iter().any(|url| url == URL_FADE_B),
            "gapless desligado não pré-carrega"
        );
        thread::sleep(Duration::from_millis(10));
    }
    // a fila anda quando a 1 termina — e só aí a 2 é buscada
    wait_for(&harness.events, started(2));
    assert!(
        calls.calls().iter().any(|url| url == URL_FADE_B),
        "sem pré-carga, a 2 resolve na vez"
    );
    harness.send(Command::Stop);
    wait_for(&harness.events, |event| matches!(event, Event::Stopped));
}

/// O fetch das duas faixas do `fade.mp4` (15 s), cada uma no seu URL.
fn fade_pair() -> FakeFetch {
    FakeFetch::new()
        .with_file(URL_FADE_A, fixture("fade.mp4"))
        .with_file(URL_FADE_B, fixture("fade.mp4"))
}

/// O par (faixa 1, faixa 2) do `fade.mp4` no resolver.
fn fade_resolver() -> FakeResolver {
    FakeResolver::new()
        .file(1, URL_FADE_A, Container::Mp4)
        .file(2, URL_FADE_B, Container::Mp4)
}

/// Toca as duas faixas de 15 s até o fim, com o crossfade pedido, volume
/// 0.5 e um passinho de ~11× tempo real (o decodificador acompanha o som)
/// — devolve o PCM S16 que chegou à saída.
fn play_fades(crossfade_secs: u32) -> Vec<i16> {
    let (harness, record) =
        Harness::on_recording_paced(Arc::new(fade_pair()), fade_resolver(), crossfade_secs, 2);
    harness.send(Command::SetVolume(0.5));
    harness.send(load_tracks(vec![fade_track(1), fade_track(2)]));
    wait_for(&harness.events, started(2));
    wait_for(&harness.events, queue_ended);
    pcm16(&record.lock().expect("mutex").bytes)
}

/// Confere a sobreposição EXATA: `w` frames da antiga já saíram quando a
/// nova entra; o fade dura `fade` frames, e cada frame é
/// `nova·sin + antiga·cos` (a antiga no volume, a nova já escalada). O
/// limiter atrasa tudo em [`LIMITER_DELAY`] frames (e devolve a cauda no
/// fechamento) — abaixo do fundo de escala ele não reescreve nada.
fn check_fade_window(
    out: &[i16],
    outgoing: &[i16],
    incoming: &[i16],
    w: usize,
    fade: usize,
    volume: f32,
) {
    let mut bad = None;
    for k in 0..fade {
        let (rise, fall) = gains(k, fade);
        for channel in 0..2 {
            let new = (f64::from(incoming[2 * k + channel]) * f64::from(volume)).round();
            let old = f64::from(outgoing[2 * (w + k) + channel]) * f64::from(volume);
            let want = (new * rise + old * fall).round() as i16;
            let got = out[2 * (LIMITER_DELAY + w + k) + channel];
            if got != want {
                bad = Some((k, channel, got, want));
                break;
            }
        }
        if bad.is_some() {
            break;
        }
    }
    assert!(
        bad.is_none(),
        "a sobreposição diverge (frame, canal, saída, esperado): {bad:?}"
    );
}

/// Crossfade de 10 s entre duas faixas de 15 s: a nova entra aos 5 s da
/// antiga e a antiga continua decodificando, por baixo, até o fim natural
/// dela — a sobreposição inteira é a soma de potência igual, exata. O
/// pedido de 13 s vale 12 (o teto), e o fade começa aos 3 s.
#[test]
fn crossfade_equal_power_and_cap() {
    let (params, plain_a, frames_a) = decoded16("fade.mp4");
    let (_, plain_b, frames_b) = decoded16("fade.mp4");
    assert_eq!(frames_a, frames_b, "as duas faixas de 15 s");
    let rate = params.sample_rate as usize;
    // a duração do manifesto é 15 s (inteira, como o TIDAL a dá): o fade
    // mede o resto por ela, não pelos frames decodificados (que trazem o
    // priming do AAC)
    let duration = 15 * rate;
    assert_eq!(MAX_CROSSFADE_MS, 12_000);

    // a curva de potência igual: quadrados somam 1 em todo ponto
    for k in [0, 1, 441, rate / 2, rate - 1, 10 * rate - 1] {
        let (rise, fall) = gains(k, 10 * rate);
        assert!((rise * rise + fall * fall - 1.0).abs() < 1e-12);
    }

    let out = play_fades(10);
    let recorded = out.len() / 2;
    let mixed = recorded - LIMITER_DELAY;
    let w = mixed - frames_b as usize;
    let fade = duration - w;
    assert!(
        (10 * rate - 4096..=10 * rate).contains(&fade),
        "o fade dura ~10 s (o resto da antiga): {fade}"
    );
    check_fade_window(&out, &plain_a, &plain_b, w, fade, 0.5);
    // a energia não some em nenhum ponto da janela
    for k in [0, fade / 4, fade / 2, 3 * fade / 4, fade - 1] {
        let at = 2 * (LIMITER_DELAY + w + k);
        assert!(
            out[at] != 0 || out[at + 1] != 0,
            "silêncio no frame {k} da sobreposição"
        );
    }

    // 13 s segurados no teto de 12: o fade começa aos 3 s e a saída
    // encurta 12 s (não 13)
    let capped = play_fades(13);
    let recorded = capped.len() / 2;
    let expected = 3 * rate + frames_b as usize + LIMITER_DELAY;
    assert!(
        recorded.abs_diff(expected) <= 4096,
        "o teto de 12 s vale (saída {recorded}, esperado ~{expected})"
    );
}

/// Crossfade só no fim NATURAL e com a MESMA taxa: o Next manual derruba
/// a antiga na hora (a nova começa limpa, sem sobreposição) e a faixa de
/// outra taxa (FLAC 96 kHz) entra por gapless seco — a saída reabre.
#[test]
fn crossfade_only_natural_and_equal_rate() {
    // skip manual (crossfade pedido na montagem, o fade só engataria aos
    // 10 s): nada da antiga por baixo da nova
    let (_, plain_b, _) = decoded16("fade.mp4");
    let (harness, record) =
        Harness::on_recording_paced(Arc::new(fade_pair()), fade_resolver(), 5, 2);
    harness.send(Command::SetVolume(0.5));
    harness.send(load_tracks(vec![fade_track(1), fade_track(2)]));
    wait_for(&harness.events, started(1));
    harness.send(Command::Next);
    wait_for(&harness.events, started(2));
    wait_for(&harness.events, queue_ended);
    {
        let out = pcm16(&record.lock().expect("mutex").bytes);
        let half_b = scaled(&plain_b, 0.5);
        let at = find_frames(&out, &window(&half_b, 0, 4410), 0)
            .expect("a faixa 2 começa limpa na saída");
        // até o fim, a faixa 2 sai exatamente em 0.5: nenhum frame da
        // antiga somado por baixo
        let tail = plain_b.len() / 2 - 4410;
        assert_eq!(window(&out, at, tail), window(&half_b, 0, tail));
    }

    // taxas diferentes: a saída reabre e o fim natural não mistura
    let fetch = FakeFetch::new()
        .with_file(URL_A, fixture("gapless.mp4"))
        .with_file(URL_FLAC, fixture("hires.flac"));
    let resolver = FakeResolver::new()
        .mp4s(&[1], URL_A)
        .file(2, URL_FLAC, Container::Flac);
    let (harness, stats) = Harness::on_fake(Arc::new(fetch), resolver);
    harness.send(Command::SetVolume(0.5));
    harness.send(Command::SetCrossfade(2.0));
    harness.send(load(&[1, 2]));
    wait_for(&harness.events, queue_ended);
    assert_eq!(
        stats.starts().len(),
        2,
        "taxas diferentes: a saída reabre (gapless seco)"
    );
}

/// Sem a próxima PRONTA (contexto de uma faixa só), o fim natural não tem
/// com o que misturar: a faixa toca inteira, sem sobreposição (só o
/// atraso de 8 ms do look-ahead do limiter).
#[test]
fn crossfade_engages_only_preloaded_ready() {
    let (bytes, fetch) = {
        let bytes = fixture("gapless.mp4");
        (bytes.clone(), FakeFetch::new().with_file(URL_A, bytes))
    };
    let (_, _, frames) = decoded(bytes, Container::Mp4);
    let resolver = FakeResolver::new().mp4s(&[1], URL_A);
    let (harness, stats) = Harness::on_fake(Arc::new(fetch), resolver);
    harness.send(Command::SetVolume(0.5));
    harness.send(Command::SetCrossfade(2.0));
    harness.send(load(&[1]));
    wait_for(&harness.events, started(1));
    wait_for(&harness.events, queue_ended);
    assert_eq!(
        stats.played_frames(),
        frames + LIMITER_DELAY as u64,
        "a faixa tocou inteira (nada consumido por uma sobreposição)"
    );
    assert_eq!(stats.starts().len(), 1);
}

/// Crossfade 0 (o padrão): o fim natural continua gapless SECO — a saída
/// é a antiga (no volume) seguida da nova, sem sobreposição.
#[test]
fn crossfade_disabled_at_zero_secs() {
    // a referência: o MESMO caminho sem crossfade e sem ser pedido — o
    // gapless seco de sempre (bit a bit)
    let expected = play_pair(gapless_then_long(), gapless_long_resolver(), 0.5, 0);
    let out = play_pair(gapless_then_long(), gapless_long_resolver(), 0.5, 0);
    assert_eq!(
        out, expected,
        "crossfade 0: o gapless seco de sempre, byte a byte"
    );
}

/// Bit-perfect: volume 1.0 — os bytes na saída são os do anel, idênticos
/// em TODA a fila, mesmo com crossfade pedido (bit-perfect → 0) e sem o
/// limiter tocar em nada.
#[test]
fn bit_perfect_disables_crossfade_and_limiter() {
    let (_, plain_a, _) = decoded16("gapless.mp4");
    let (_, plain_b, _) = decoded16("long.mp4");
    let out = play_pair(gapless_then_long(), gapless_long_resolver(), 1.0, 4);
    let mut expected = plain_a;
    expected.extend_from_slice(&plain_b);
    assert_eq!(out, expected, "bit-perfect: bytes idênticos ao anel");
}

/// O EQ na cadeia do motor (F7/T2): com um boost, a saída difere do anel
/// (o EQ é audível) e sobe de nível sem estourar — o limiter segura o teto
/// depois dele. Sem EQ, os mesmos bytes passam bit-exatos (o
/// `full_volume_is_passthrough` cobre: o padrão é flat desligado).
#[test]
fn eq_chain_applies_before_limiter() {
    use crate::eq::EqSettings;
    let bytes = fixture("gapless.mp4");
    let (_, expected_pcm, _) = decoded(bytes.clone(), Container::Mp4);
    let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes));
    let resolver = FakeResolver::new().mp4s(&[3], URL_A);
    let (harness, record) = Harness::on_recording(fetch, resolver);
    harness.send(Command::SetEq(
        EqSettings::new().with_enabled(true).with_band(2, 6.0),
    ));
    harness.send(load(&[3]));
    wait_for(&harness.events, queue_ended);
    let record = record.lock().expect("mutex");
    assert_ne!(record.bytes, expected_pcm, "o boost do EQ mudou a saída");
    let peak = |bytes: &[u8]| {
        pcm16(bytes)
            .iter()
            .fold(0i32, |loudest, sample| loudest.max(sample.abs() as i32))
    };
    assert!(
        peak(&record.bytes) >= peak(&expected_pcm),
        "o boost de +6 dB não baixou o nível"
    );
}

/// O limiter `catch_overs` na cadeia do motor: abaixo do fundo de escala
/// a saída continua bit-exata (o volume de software, a sobreposição e o
/// atraso do look-ahead são as únicas mudanças) — nenhum sample reescrito
/// pelo limitador.
#[test]
fn limiter_passthrough_below_full_scale() {
    let (_, plain_b, _) = decoded16("long.mp4");
    let out = play_pair(gapless_then_long(), gapless_long_resolver(), 0.5, 1);
    let half = scaled(&plain_b, 0.5);
    let tail = 4410;
    assert_eq!(
        window(&out, out.len() / 2 - tail, tail),
        window(&half, half.len() / 2 - tail, tail),
        "abaixo do fundo de escala o limiter não reescreve um byte"
    );
}

/// Skip manual (Next) com o crossfade ligado: a antiga é derrubada na
/// hora, sem sobreposição — a faixa nova sai limpa, do começo ao fim.
#[test]
fn manual_skip_drops_crossfade() {
    let (_, plain_b, _) = decoded16("fade.mp4");
    let (harness, record) =
        Harness::on_recording_paced(Arc::new(fade_pair()), fade_resolver(), 5, 2);
    harness.send(Command::SetVolume(0.5));
    harness.send(load_tracks(vec![fade_track(1), fade_track(2)]));
    wait_for(&harness.events, started(1));
    harness.send(Command::Next);
    wait_for(&harness.events, queue_ended);
    let out = pcm16(&record.lock().expect("mutex").bytes);
    let half = scaled(&plain_b, 0.5);
    let at = find_frames(&out, &window(&half, 0, 4410), 0).expect("a faixa 2 na saída");
    let tail = half.len() / 2 - 4410;
    assert_eq!(
        window(&out, at, tail),
        window(&half, 0, tail),
        "o skip manual não misturou a antiga"
    );
}

/// Crossfade LONGO (10 s) com a antiga decodificando durante o fade: o
/// anel dela guarda 3 s, então o fade só fica audível até o fim se o
/// decodificador continuar enchendo o anel DURANTE a sobreposição.
/// Pino: a janela de 10 s é a soma de potência igual exata, inclusive
/// depois dos 3 s do anel — se a antiga tivesse parado no começo do fade,
/// o resto da janela seria silêncio e a soma divergiria.
#[test]
fn long_crossfade_stays_audible() {
    let (init, segments) = dash_parts_of("fade.mp4");
    let whole = {
        let mut all = init.clone();
        for segment in &segments {
            all.extend_from_slice(segment);
        }
        all
    };
    let (params, plain_a, frames_a) = decoded(whole, Container::Mp4);
    let plain_a = pcm16(&plain_a);
    let (_, plain_b, frames_b) = decoded(fixture("fade.mp4"), Container::Mp4);
    let plain_b = pcm16(&plain_b);
    assert_eq!(frames_a, frames_b);
    let rate = params.sample_rate as usize;
    // a antiga vem de um DASH de 8 segmentos (o caminho real de stream)
    let mut fetch = FakeFetch::new().with_file(URL_FADE_INIT, init);
    for (index, segment) in segments.iter().enumerate() {
        fetch = fetch.with_file(&fade_seg(index + 1), segment.clone());
    }
    let fetch = fetch.with_file(URL_FADE_B, fixture("fade.mp4"));
    let resolver = FakeResolver::new()
        .dash(1, &fade_mpd())
        .file(2, URL_FADE_B, Container::Mp4);
    let (harness, record) = Harness::on_recording_paced(Arc::new(fetch), resolver, 10, 2);
    harness.send(Command::SetVolume(0.5));
    harness.send(load_tracks(vec![fade_track(1), fade_track(2)]));
    wait_for(&harness.events, started(2));
    wait_for(&harness.events, queue_ended);

    let out = pcm16(&record.lock().expect("mutex").bytes);
    let mixed = out.len() / 2 - LIMITER_DELAY;
    let w = mixed - frames_b as usize;
    let fade = 15 * rate - w;
    assert!(
        (10 * rate - 4096..=10 * rate).contains(&fade),
        "o fade corre os 10 s inteiros: {fade}"
    );
    // a sobreposição inteira é a soma de potência igual exata; além dos
    // 3 s do anel, ela só existe se a antiga continuou decodificando
    check_fade_window(&out, &plain_a, &plain_b, w, fade, 0.5);
    // e a antiga ainda CONTRIBUI de verdade depois dos 3 s do anel (não é
    // a nova sozinha): 3,5 s e o meio do fade
    for k in [3 * rate + rate / 2, fade / 2] {
        let at = 2 * (LIMITER_DELAY + w + k);
        let (rise, fall) = gains(k, fade);
        let new = (f64::from(plain_b[2 * k]) * 0.5).round();
        let old = f64::from(plain_a[2 * (w + k)]) * 0.5;
        let want = (new * rise + old * fall).round() as i16;
        assert_eq!(out[at], want, "a antiga ainda soa no frame {k}");
        // a contribuição da antiga é audível (bem acima do arredondamento)
        assert!(
            (f64::from(out[at]) - (new * rise).round()).abs() > 100.0,
            "no frame {k} a antiga deixou de contribuir"
        );
    }
}

// ===================== Qualidade adaptativa entre faixas =================

/// Orçamento de cada espera do teste adaptativo: uma faixa de 15 s no
/// passinho de 20 ms leva ~3,3 s (161 writes); o teto dá ~4,5× de folga
/// para a carga da máquina.
const ADAPTIVE_TRACK_WAIT: Duration = Duration::from_secs(15);

/// Duas faixas de 15 s (245 KB: acima do piso de 128 KiB) baixadas na
/// hora: a primeira só conta a folga; a segunda, com duas janelas
/// seguidas, pede o degrau acima. O evento sai no FIM da segunda.
///
/// Toca no passinho lento: com 1 ms por write o consumo passa de 90×
/// o tempo real e o decodificador perde a corrida quando a CPU está
/// disputada — o anel seca, a faixa vira `stalled` e o medidor pede
/// Down (a direção, não a medida, é que muda). Com 20 ms o consumo fica
/// em ~4,6× e o decodificador acompanha.
#[test]
fn adaptive_engine_up_after_two_fast_tracks() {
    let bytes = fixture("fade.mp4");
    let fetch = Arc::new(
        FakeFetch::new()
            .with_file(URL_FADE_A, bytes.clone())
            .with_file(URL_FADE_B, bytes),
    );
    let resolver = FakeResolver::new()
        .file(1, URL_FADE_A, Container::Mp4)
        .file(2, URL_FADE_B, Container::Mp4);
    let (harness, _stats) = Harness::on_slow_fake(fetch, resolver);
    harness.send(load_tracks(vec![fade_track(1), fade_track(2)]));
    wait_within(&harness.events, ADAPTIVE_TRACK_WAIT, finished(1));
    match wait_within(&harness.events, ADAPTIVE_TRACK_WAIT, |event| {
        matches!(event, Event::QualitySuggestion { .. })
    }) {
        Event::QualitySuggestion {
            track_id,
            direction,
        } => {
            assert_eq!(track_id, 2, "a faixa medida é a que terminou");
            assert_eq!(
                direction,
                SuggestedQuality::Up,
                "duas buscas rápidas seguidas pedem o degrau acima"
            );
        }
        _ => unreachable!("o wait_for só devolve o que casou"),
    }
}

/// Uma faixa declara 1 s mas pesa 245 KB (~1,96 Mbit/s); a busca leva 1 s
/// — entrega a taxa "justa", que já é abaixo do KEEP 0.95 de histerese.
/// O evento do fim da faixa pede o degrau abaixo.
#[test]
fn adaptive_engine_suggests_down_on_a_slow_fetch() {
    let fetch = Arc::new(
        FakeFetch::new()
            .with_file(URL_FLAC, fixture("fade.mp4"))
            .with_delay(Duration::from_millis(1000)),
    );
    let resolver = FakeResolver::new().file(1, URL_FLAC, Container::Mp4);
    let slow = Track {
        duration_secs: 1,
        ..track(1)
    };
    let (harness, _stats) = Harness::on_fake(fetch, resolver);
    harness.send(load_tracks(vec![slow]));
    match wait_for(&harness.events, |event| {
        matches!(event, Event::QualitySuggestion { .. })
    }) {
        Event::QualitySuggestion {
            track_id,
            direction,
        } => {
            assert_eq!(track_id, 1);
            assert_eq!(
                direction,
                SuggestedQuality::Down,
                "a busca não segura a taxa declarada"
            );
        }
        _ => unreachable!("o wait_for só devolve o que casou"),
    }
}

// ==================== Task 8: arquivo local como fonte ====================

/// Um FLAC local (BTS) e um MP4 local (DASH montado) tocam em sequência
/// sem rede: o `LocalFile` abre pelo decode de sempre, gapless com o
/// vizinho — `Finished(1)` antes de `Started(2)` — e nenhuma busca sai.
#[test]
fn a_local_flac_and_a_local_dash_file_play_gapless() {
    let dir = tempfile::tempdir().expect("dir temporário");
    let flac_bytes = fixture("hires.flac");
    let (init, segments) = dash_parts();
    let mut dash_bytes = init.clone();
    for segment in &segments {
        dash_bytes.extend_from_slice(segment);
    }
    let (_, _, flac_frames) = decoded(flac_bytes.clone(), Container::Flac);
    let (_, _, dash_frames) = decoded(dash_bytes.clone(), Container::Mp4);
    let flac_path = dir.path().join("a.bin");
    let dash_path = dir.path().join("b.bin");
    std::fs::write(&flac_path, &flac_bytes).expect("flac local");
    std::fs::write(&dash_path, &dash_bytes).expect("dash local");
    let fetch = Arc::new(FakeFetch::new());
    let calls = Arc::clone(&fetch);
    let resolver = FakeResolver::new()
        .with(
            1,
            ManifestSpec::LocalFile {
                path: flac_path,
                container: Container::Flac,
            },
        )
        .with(
            2,
            ManifestSpec::LocalFile {
                path: dash_path,
                container: Container::Mp4,
            },
        );
    let (harness, stats) = Harness::on_fake(fetch, resolver);
    harness.send(load_tracks(vec![track(1), long_track(2)]));
    wait_for(&harness.events, finished(1));
    wait_for(&harness.events, started(2));
    wait_for(&harness.events, queue_ended);
    assert_eq!(
        stats.played_frames(),
        flac_frames + dash_frames,
        "as duas faixas locais tocam inteiras"
    );
    assert!(calls.calls().is_empty(), "local não busca na rede");
    let seen = harness.seen();
    let first = seen
        .iter()
        .position(|event| matches!(event, Event::Finished { id: 1 }))
        .expect("Finished da faixa 1");
    let second = seen
        .iter()
        .position(|event| matches!(event, Event::Started { id: 2, .. }))
        .expect("Started da faixa 2");
    assert!(first < second, "Finished(1) deve vir antes de Started(2)");
}

/// Leituras locais não alimentam o medidor adaptativo: duas faixas
/// grandes em disco terminam sem nenhuma sugestão de qualidade.
#[test]
fn local_reads_do_not_feed_the_adaptive_meter() {
    let dir = tempfile::tempdir().expect("dir temporário");
    let bytes = fixture("fade.mp4");
    let first_path = dir.path().join("a.bin");
    let second_path = dir.path().join("b.bin");
    std::fs::write(&first_path, &bytes).expect("local 1");
    std::fs::write(&second_path, &bytes).expect("local 2");
    let fetch = Arc::new(FakeFetch::new());
    let resolver = FakeResolver::new()
        .with(
            1,
            ManifestSpec::LocalFile {
                path: first_path,
                container: Container::Mp4,
            },
        )
        .with(
            2,
            ManifestSpec::LocalFile {
                path: second_path,
                container: Container::Mp4,
            },
        );
    let (harness, _stats) = Harness::on_slow_fake(fetch, resolver);
    harness.send(load_tracks(vec![fade_track(1), fade_track(2)]));
    wait_within(&harness.events, ADAPTIVE_TRACK_WAIT, finished(1));
    wait_within(&harness.events, ADAPTIVE_TRACK_WAIT, finished(2));
    wait_within(&harness.events, ADAPTIVE_TRACK_WAIT, queue_ended);
    assert!(
        !harness
            .seen()
            .iter()
            .any(|event| matches!(event, Event::QualitySuggestion { .. })),
        "leitura local não sugere qualidade"
    );
}

/// O `Debug` do manifesto local esconde o caminho (ele revela a pasta da
/// conta) e mostra só o container.
#[test]
fn local_manifest_debug_hides_the_path() {
    let manifest = ManifestSpec::LocalFile {
        path: PathBuf::from("/tmp/TidalGPUI/state/offline/bc614e/deadbeef.bin"),
        container: Container::Flac,
    };
    let debug = format!("{manifest:?}");
    assert!(!debug.contains("bc614e"), "conta no Debug: {debug}");
    assert!(!debug.contains("deadbeef"), "arquivo no Debug: {debug}");
    assert!(!debug.contains("offline"), "pasta no Debug: {debug}");
    assert!(!debug.contains(".bin"), "extensão no Debug: {debug}");
    assert!(
        debug.contains("Flac"),
        "o container continua visível: {debug}"
    );
}

/// `Expired`/`RateLimited` repetidos não seguram para sempre: após 5
/// tentativas o hold desiste e a faixa é pulada com aviso (`Skipped` com
/// o motivo) — a fila anda em vez de girar no mesmo lugar.
#[test]
fn hold_desiste_apos_teto_de_tentativas() {
    for (id, error, palavra) in [
        (5u64, FetchError::RateLimited(None), "limitando"),
        (7u64, FetchError::Expired, "expirado"),
    ] {
        let bytes = fixture("gapless.mp4");
        let fetch = Arc::new(FakeFetch::new().with_file(URL_A, bytes));
        let resolver = FakeResolver::new()
            .mp4s(&[id, id + 1], URL_A)
            .with_error(id, error, 10);
        let (harness, _stats) = Harness::on_fake(fetch, resolver);
        harness.send(load(&[id, id + 1]));
        for attempt in 1u32..=MAX_HOLD_RETRIES {
            wait_for(
                &harness.events,
                |event| matches!(event, Event::Held { id: seen, attempt: got } if *seen == id && *got == attempt),
            );
            harness.clock.advance(hold_backoff(attempt));
        }
        // O teto: em vez do 6.º hold, a faixa é pulada com o aviso e a
        // próxima toca.
        let skipped = wait_for(
            &harness.events,
            |event| matches!(event, Event::Skipped { id: seen, .. } if *seen == id),
        );
        match skipped {
            Event::Skipped { reason, .. } => assert!(
                reason.contains(palavra),
                "o aviso diz por que a faixa {id} foi pulada: {reason}"
            ),
            _ => unreachable!("já conferido no wait_for"),
        }
        wait_for(&harness.events, started(id + 1));
        wait_for(&harness.events, queue_ended);
    }
}

/// 429 persistente na CARGA segura com o teto do expirado: `Held` até o
/// 5.º e depois o skip (antes, o 429 virava `Transient` sem teto e
/// segurava a faixa para sempre).
#[test]
fn carga_429_desiste_apos_teto() {
    let fetch = Arc::new(
        FakeFetch::new()
            .with_file(URL_A, fixture("gapless.mp4"))
            .with_error(URL_A, FetchError::RateLimited(None), 6),
    );
    let resolver = FakeResolver::new().mp4s(&[5, 6], URL_A);
    let (harness, _stats) = Harness::on_fake(fetch, resolver);
    harness.send(load(&[5, 6]));
    for attempt in 1u32..=MAX_HOLD_RETRIES {
        wait_for(
            &harness.events,
            |event| matches!(event, Event::Held { id: 5, attempt: got } if *got == attempt),
        );
        harness.clock.advance(hold_backoff(attempt));
    }
    let skipped = wait_for(&harness.events, |event| {
        matches!(event, Event::Skipped { id: 5, .. })
    });
    match skipped {
        Event::Skipped { reason, .. } => assert!(
            reason.contains("limitando"),
            "o aviso diz que o TIDAL segue limitando: {reason}"
        ),
        _ => unreachable!("já conferido no wait_for"),
    }
    wait_for(&harness.events, started(6));
    wait_for(&harness.events, queue_ended);
}

/// Expirado persistente na CARGA: o mesmo teto do 429 — `Held` até o 5.º
/// e depois o skip (cobre o ramo já existente).
#[test]
fn carga_expired_desiste_apos_teto() {
    let fetch = Arc::new(
        FakeFetch::new()
            .with_file(URL_A, fixture("gapless.mp4"))
            .with_error(URL_A, FetchError::Expired, 6),
    );
    let resolver = FakeResolver::new().mp4s(&[5, 6], URL_A);
    let (harness, _stats) = Harness::on_fake(fetch, resolver);
    harness.send(load(&[5, 6]));
    for attempt in 1u32..=MAX_HOLD_RETRIES {
        wait_for(
            &harness.events,
            |event| matches!(event, Event::Held { id: 5, attempt: got } if *got == attempt),
        );
        harness.clock.advance(hold_backoff(attempt));
    }
    let skipped = wait_for(&harness.events, |event| {
        matches!(event, Event::Skipped { id: 5, .. })
    });
    match skipped {
        Event::Skipped { reason, .. } => assert!(
            reason.contains("expirado"),
            "o aviso diz que o link segue expirado: {reason}"
        ),
        _ => unreachable!("já conferido no wait_for"),
    }
    wait_for(&harness.events, started(6));
    wait_for(&harness.events, queue_ended);
}

/// O hold honra o `Retry-After` do servidor quando ele passa do recuo:
/// com 30 s pedidos, avançar só o backoff (2 s) não retenta.
#[test]
fn hold_respeita_retry_after() {
    let fetch = Arc::new(
        FakeFetch::new()
            .with_file(URL_A, fixture("gapless.mp4"))
            .with_error(
                URL_A,
                FetchError::RateLimited(Some(Duration::from_secs(30))),
                10,
            ),
    );
    let resolver = FakeResolver::new().mp4s(&[5], URL_A);
    let (harness, _stats) = Harness::on_fake(fetch, resolver);
    harness.send(load(&[5]));
    wait_for(&harness.events, |event| {
        matches!(event, Event::Held { id: 5, attempt: 1 })
    });
    // Só o backoff andou: nada retenta antes dos 30 s pedidos.
    harness.clock.advance(hold_backoff(1));
    thread::sleep(Duration::from_secs(3));
    let adiantado = harness
        .events
        .try_iter()
        .any(|event| matches!(event, Event::Held { attempt: 2, .. }));
    assert!(
        !adiantado,
        "o retry respeita o Retry-After de 30 s, não o backoff de 2 s"
    );
    // Com os 30 s cumpridos, a retentativa parte.
    harness.clock.advance(Duration::from_secs(30));
    wait_for(&harness.events, |event| {
        matches!(event, Event::Held { id: 5, attempt: 2 })
    });
}

/// Soluços com recuperação não contam para o teto: 4 transitórios (cada
/// um depois do primeiro PCM, que zera as tentativas) e 1 expirado
/// seguram com `attempt: 1`, sem pular.
#[test]
fn attempts_zera_apos_voltar_a_tocar() {
    use std::collections::VecDeque;

    /// Janelas de 32 KiB do zero (o decode abre e o primeiro PCM zera as
    /// tentativas) e erro scriptado no resto: cada carga consome um.
    struct Janelado {
        bytes: Vec<u8>,
        erros: Mutex<VecDeque<FetchError>>,
    }

    impl Fetch for Janelado {
        fn get_bytes(&self, _url: &str) -> Result<Vec<u8>, FetchError> {
            panic!("o fluxo usa janelas, não o corpo inteiro");
        }

        fn get_range(
            &self,
            _url: &str,
            offset: u64,
            sink: &mut dyn FnMut(&[u8], Option<u64>) -> bool,
        ) -> Result<RangeDone, FetchError> {
            let total = Some(self.bytes.len() as u64);
            if offset == 0 {
                // Prefixo curto em pedaços (cobre o moov + 1.º áudio: o
                // decode abre e o primeiro PCM zera as tentativas); o
                // resto vem nas buscas, uma por carga.
                let teto = self.bytes.len().min(8192);
                let mut at = 0;
                while at < teto {
                    let fim = (at + 4096).min(teto);
                    if !sink(&self.bytes[at..fim], total) {
                        break;
                    }
                    at = fim;
                }
                return Ok(RangeDone {
                    resumed: true,
                    complete: false,
                    total,
                });
            }
            if self.erros.lock().expect("mutex").front().is_some() {
                // Dá tempo de o PCM da janela sair para a saída (o
                // `written` prova a recuperação): sem a pausa, a falha
                // instantânea correria contra os writes.
                thread::sleep(Duration::from_millis(300));
            }
            if let Some(error) = self.erros.lock().expect("mutex").pop_front() {
                return Err(error);
            }
            let mut at = offset as usize;
            let mut completo = true;
            while at < self.bytes.len() {
                let fim = (at + 8192).min(self.bytes.len());
                if !sink(&self.bytes[at..fim], total) {
                    completo = false;
                    break;
                }
                at = fim;
            }
            Ok(RangeDone {
                resumed: true,
                complete: completo,
                total,
            })
        }
    }

    // Cada soluço transitório consome 3 erros (a busca retenta duas
    // vezes antes de entregar a carga ao hold); o expirado, um só.
    let mut solucoes = Vec::new();
    for _ in 0..4 {
        solucoes.extend([
            FetchError::Transient,
            FetchError::Transient,
            FetchError::Transient,
        ]);
    }
    solucoes.push(FetchError::Expired);
    let fetch = Arc::new(Janelado {
        bytes: fixture("gapless.mp4"),
        erros: Mutex::new(solucoes.into()),
    });
    let resolver = FakeResolver::new().mp4s(&[5], URL_A);
    let (harness, _stats) = Harness::on_fake(fetch, resolver);
    harness.send(load(&[5]));
    // O primeiro PCM sai na 1.ª carga; os soluços vêm depois, um por
    // carga, cada um com attempt 1 (o PCM zerou o contador).
    wait_for(&harness.events, started(5));
    for _ in 0..5 {
        let got = wait_for(&harness.events, |event| {
            matches!(
                event,
                Event::Held { id: 5, .. } | Event::Skipped { id: 5, .. }
            )
        });
        assert!(
            matches!(got, Event::Held { attempt: 1, .. }),
            "esperava Held attempt 1, veio {got:?}"
        );
        harness.clock.advance(hold_backoff(1));
    }
    // A recuperação final toca até o fim, sem pular.
    wait_for(&harness.events, queue_ended);
    let seen = harness.seen();
    let held: Vec<u32> = seen
        .iter()
        .filter_map(|event| match event {
            Event::Held { attempt, .. } => Some(*attempt),
            _ => None,
        })
        .collect();
    assert_eq!(held, vec![1, 1, 1, 1, 1], "todo soluço reteve attempt 1");
    assert!(
        !seen
            .iter()
            .any(|event| matches!(event, Event::Skipped { .. })),
        "soluços com recuperação nunca pulam"
    );
}

/// (R7-7) A pré-carga dispara a 30 s do fim: com 29 s restantes a
/// próxima já resolve; com 31 s, ainda não.
#[test]
fn prefetch_a_30s_inclui_capa() {
    // Uma faixa longa fingida (100 s declarados — é o declarado que
    // agenda a pré-carga) com a posição real vindo dos frames da saída.
    fn engine_at(position_secs: u64) -> super::Engine {
        let fetch: Arc<dyn Fetch> = Arc::new(FakeFetch::new());
        let resolver: Arc<dyn Resolver> = Arc::new(FakeResolver::new().mp4s(&[2], URL_B));
        let (tx, _rx) = mpsc::channel();
        let position = Arc::new(PositionShared::default());
        let video_slot = Arc::new(Mutex::new(super::VideoSlot::default()));
        let (output, _stats) = FakeOutput::shared();
        let clock = MockClock::new();
        let mut engine = super::Engine::new(
            Box::new(FakeFactory {
                slot: Mutex::new(None),
            }),
            fetch,
            resolver,
            Box::new(|_| {}),
            Arc::clone(&clock) as Arc<dyn Clock>,
            None,
            tx,
            position,
            video_slot,
        );
        let first = Track {
            duration_secs: 100,
            ..track(1)
        };
        let second = track(2);
        engine.queue.load(
            "list:1,2".into(),
            vec![first.clone(), second],
            Start::Beginning,
            &engine.blocked,
        );
        engine.output = Some(output);
        // Sem despacho aqui: quem chama decide quando bombear (o teste do
        // gatilho troca o aquecedor antes da primeira volta).
        engine.current = Some(super::Current {
            track: first,
            manifest: ManifestSpec::HttpFile {
                url: URL_A.into(),
                container: Container::Mp4,
            },
            shared: Arc::new(LoadShared::new(false)),
            params: Some(StreamParams::new(44_100, 2, PcmFormat::S16Le)),
            origin: 0,
            base: position_secs * 44_100,
            base_secs: position_secs as f64,
            written: 0,
            ended: false,
            announce_at_ready: false,
            ever_started: true,
            attempts: 0,
            starved: false,
        });
        engine
    }

    // O aquecedor de mentira: grava os ids aquecidos, na ordem.
    struct WarmRecorder {
        warmed: Mutex<Vec<u64>>,
    }

    impl super::CoverWarmer for WarmRecorder {
        fn warm(&self, track_id: u64) {
            self.warmed.lock().expect("mutex").push(track_id);
        }
    }

    // O motor com o aquecedor de mentira no lugar do nada-padrão.
    fn engine_warming_at(position_secs: u64) -> (super::Engine, Arc<WarmRecorder>) {
        let mut engine = engine_at(position_secs);
        let warmer = Arc::new(WarmRecorder {
            warmed: Mutex::new(Vec::new()),
        });
        engine.cover_warmer = Arc::clone(&warmer) as Arc<dyn super::CoverWarmer>;
        engine.maybe_preload();
        (engine, warmer)
    }

    // A 31 s do fim, nada despacha — e nada aquece.
    let (early, early_warm) = engine_warming_at(69);
    assert!(
        early.pending_preload.is_none(),
        "a 31 s do fim, nada despacha"
    );
    assert!(
        early_warm.warmed.lock().expect("mutex").is_empty(),
        "sem despacho, sem aquecimento"
    );

    // A 29 s do fim, despacha a próxima e aquece a capa dela, uma vez só.
    let (mut late, late_warm) = engine_warming_at(71);
    let pending = late
        .pending_preload
        .as_ref()
        .expect("a 29 s do fim, despacha");
    assert_eq!(pending.track.id, 2, "a pré-carga é a próxima faixa");
    let dispatched = pending.id;
    assert_eq!(
        *late_warm.warmed.lock().expect("mutex"),
        vec![2],
        "o gatilho aquece a capa da próxima"
    );
    // O gatilho não repete: a bomba chama a cada volta, mas o despacho
    // (e o aquecimento) sai uma vez por faixa.
    late.maybe_preload();
    late.maybe_preload();
    let pending = late.pending_preload.as_ref().expect("segue pendente");
    assert_eq!(pending.id, dispatched, "sem redespacho");
    assert_eq!(pending.track.id, 2, "segue a próxima faixa");
    assert_eq!(
        *late_warm.warmed.lock().expect("mutex"),
        vec![2],
        "sem reaquescer"
    );
}
