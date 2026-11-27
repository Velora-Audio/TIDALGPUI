//! Testes do motor: `FakeOutput` + `FakeFetch`, sem dispositivo e sem rede.
//!
//! O `PacingOutput` dá 1 ms de relógio por write — sem ele o fake aceita a
//! faixa inteira em microssegundos e não há meio de faixa determinístico
//! para pausar ou pular (o fake de `audio-out` não consome tempo).

use std::collections::{HashMap, VecDeque};
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use audio_out::fake::{FakeOutput, FakeStats};
use audio_out::{Output, OutputError, OutputFactory, PcmBuffer, StreamParams};

use super::{
    Clock, Command, EngineHandle, Event, POSITION_MAX_FRAMES, POSITION_RATE_MASK, PositionShared,
    apply_volume, hold_backoff, start_engine_with_clock,
};
use crate::dash::DashManifest;
use crate::decode::{Container, decode};
use crate::queue::Queue;
use crate::source::{Fetch, FetchError, ManifestSpec, PlayRequest};

/// Prazo padrão de espera por eventos do motor.
const WAIT: Duration = Duration::from_secs(5);
/// Quanto custa cada write na saída com passinho.
const WRITE_PACE: Duration = Duration::from_millis(1);

const URL_A: &str = "https://teste/audio/a.mp4";
const URL_B: &str = "https://teste/audio/b.mp4";
const URL_LONG: &str = "https://teste/audio/long.mp4";
const URL_FLAC: &str = "https://teste/audio/hires.flac";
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

fn dash_request(id: u64, mpd: &str, duration_secs: u32) -> PlayRequest {
    PlayRequest {
        id,
        title: format!("faixa {id}"),
        artist: "artista".to_string(),
        duration_secs,
        manifest: ManifestSpec::Dash {
            mpd: mpd.to_string(),
        },
    }
}

/// Recorta o fixture fragmentado em init (até o primeiro moof) e
/// segmentos ([moof .. próximo moof|mfra)).
fn dash_parts() -> (Vec<u8>, Vec<Vec<u8>>) {
    let bytes = fixture("frag.mp4");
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

fn mp4_request(id: u64, url: &str, duration_secs: u32) -> PlayRequest {
    file_request(id, url, Container::Mp4, duration_secs)
}

fn file_request(id: u64, url: &str, container: Container, duration_secs: u32) -> PlayRequest {
    PlayRequest {
        id,
        title: format!("faixa {id}"),
        artist: "artista".to_string(),
        duration_secs,
        manifest: ManifestSpec::HttpFile {
            url: url.to_string(),
            container,
        },
    }
}

// ============================== Fetch falso ==============================

/// Fetch roteirizado: arquivos por URL e erros one-shot por URL.
struct FakeFetch {
    calls: Mutex<Vec<String>>,
    files: HashMap<String, Vec<u8>>,
    errors: Mutex<VecDeque<(String, FetchError)>>,
}

impl FakeFetch {
    fn new() -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            files: HashMap::new(),
            errors: Mutex::new(VecDeque::new()),
        }
    }

    fn with_file(mut self, url: &str, bytes: Vec<u8>) -> Self {
        self.files.insert(url.to_string(), bytes);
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
}

/// Saída que grava os bytes recebidos — para conferir passthrough.
struct RecordingOutput {
    state: Arc<Mutex<Record>>,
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
    fn on_fake(fetch: Arc<FakeFetch>) -> (Self, FakeStats) {
        let (output, stats) = FakeOutput::shared();
        let factory = FakeFactory {
            slot: Mutex::new(Some(Box::new(PacingOutput {
                inner: output,
                pace: WRITE_PACE,
            }))),
        };
        (Self::build(Box::new(factory), fetch), stats)
    }

    /// Motor sobre a saída que grava bytes (sem passinho).
    fn on_recording(fetch: Arc<FakeFetch>) -> (Self, Arc<Mutex<Record>>) {
        let state = Arc::new(Mutex::new(Record::default()));
        let output = RecordingOutput {
            state: Arc::clone(&state),
        };
        let factory = FakeFactory {
            slot: Mutex::new(Some(Box::new(output))),
        };
        (Self::build(Box::new(factory), fetch), state)
    }

    fn build(factory: Box<dyn OutputFactory>, fetch: Arc<FakeFetch>) -> Self {
        let (event_tx, events) = std::sync::mpsc::channel::<Event>();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let seen_for_events = Arc::clone(&seen);
        let on_event: Box<dyn Fn(Event) + Send> = Box::new(move |event| {
            seen_for_events.lock().expect("mutex").push(event.clone());
            let _ = event_tx.send(event);
        });
        let clock = MockClock::new();
        let fetch: Arc<dyn Fetch> = fetch;
        let handle = start_engine_with_clock(
            factory,
            fetch,
            on_event,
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
    let deadline = Instant::now() + WAIT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match events.recv_timeout(remaining) {
            Ok(event) if predicate(&event) => return event,
            Ok(_) => continue,
            Err(RecvTimeoutError::Timeout) => panic!("evento não chegou em {WAIT:?}"),
            Err(RecvTimeoutError::Disconnected) => panic!("a thread do motor caiu"),
        }
    }
}

fn started(id: u64) -> impl Fn(&Event) -> bool {
    move |event| matches!(event, Event::Started { id: seen, .. } if *seen == id)
}

fn finished(id: u64) -> impl Fn(&Event) -> bool {
    move |event| matches!(event, Event::Finished { id: seen } if *seen == id)
}

fn queue_ended(event: &Event) -> bool {
    matches!(event, Event::QueueEnded)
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

// =============================== Testes ==================================

/// Pausa: nenhuma escrita depois (a thread estaciona; o fake registra os
/// instantes) e nada se perde — a faixa completa toca após o `Resume`.
#[test]
fn pause_stops_all_writes() {
    let bytes = fixture("long.mp4");
    let (_, _, frames) = decoded(bytes.clone(), Container::Mp4);
    let fetch = Arc::new(FakeFetch::new().with_file(URL_LONG, bytes));
    let (harness, stats) = Harness::on_fake(fetch);
    harness.send(Command::Play {
        queue: vec![mp4_request(7, URL_LONG, 6)],
        index: 0,
    });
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
    let (harness, stats) = Harness::on_fake(fetch);
    harness.send(Command::Play {
        queue: vec![mp4_request(3, URL_A, 1)],
        index: 0,
    });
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
    let (harness, record) = Harness::on_recording(fetch);
    harness.send(Command::Play {
        queue: vec![mp4_request(3, URL_A, 1)],
        index: 0,
    });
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
    let (harness, record) = Harness::on_recording(fetch);
    harness.send(Command::SetVolume(0.5));
    harness.send(Command::Play {
        queue: vec![mp4_request(3, URL_A, 1)],
        index: 0,
    });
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

/// Seek no meio da faixa: a posição reportada cai no alvo (±1 s) e a
/// reprodução segue até o fim.
#[test]
fn seek_lands_within_one_second() {
    let bytes = fixture("long.mp4");
    let fetch = Arc::new(FakeFetch::new().with_file(URL_LONG, bytes));
    let (harness, _stats) = Harness::on_fake(fetch);
    harness.send(Command::Play {
        queue: vec![mp4_request(9, URL_LONG, 6)],
        index: 0,
    });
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
    let (harness, _stats) = Harness::on_fake(fetch);
    harness.send(Command::Play {
        queue: vec![mp4_request(1, URL_A, 1), mp4_request(2, URL_B, 1)],
        index: 0,
    });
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

/// `AppendNext` entra no fim da fila e toca depois da atual.
#[test]
fn append_next_plays_after_current() {
    let bytes = fixture("gapless.mp4");
    let fetch = Arc::new(
        FakeFetch::new()
            .with_file(URL_A, bytes.clone())
            .with_file(URL_B, bytes),
    );
    let (harness, _stats) = Harness::on_fake(fetch);
    harness.send(Command::Play {
        queue: vec![mp4_request(1, URL_A, 1)],
        index: 0,
    });
    wait_for(&harness.events, started(1));
    harness.send(Command::AppendNext(mp4_request(2, URL_B, 1)));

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

/// Gapless: a próxima faixa é pré-carregada (≤ 15 s restando) e a troca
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
    let calls = Arc::clone(&fetch);
    let (harness, stats) = Harness::on_fake(fetch);
    harness.send(Command::Play {
        queue: vec![mp4_request(1, URL_A, 1), mp4_request(2, URL_LONG, 6)],
        index: 0,
    });
    wait_for(&harness.events, started(1));
    // a pré-carga acontece ENQUANTO a faixa 1 toca (faltam ≤ 15 s)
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
    let (harness, stats) = Harness::on_fake(fetch);
    harness.send(Command::Play {
        queue: vec![
            mp4_request(1, URL_A, 1),
            file_request(2, URL_FLAC, Container::Flac, 1),
        ],
        index: 0,
    });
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
    let calls = Arc::clone(&fetch);
    let (harness, stats) = Harness::on_fake(fetch);
    harness.send(Command::Play {
        queue: vec![mp4_request(5, URL_A, 1)],
        index: 0,
    });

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
    assert_eq!(
        calls.calls(),
        vec![URL_A.to_string(), URL_A.to_string(), URL_A.to_string()],
        "três buscas: falhou, falhou, funcionou"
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
    let calls = Arc::clone(&fetch);
    let (harness, stats) = Harness::on_fake(fetch);
    harness.send(Command::Play {
        queue: vec![mp4_request(1, URL_A, 1), mp4_request(2, URL_B, 1)],
        index: 0,
    });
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
    let calls = Arc::clone(&fetch);
    let (harness, stats) = Harness::on_fake(fetch);
    harness.send(Command::Play {
        queue: vec![
            dash_request(1, &protected_mpd(), 6),
            mp4_request(2, URL_B, 1),
        ],
        index: 0,
    });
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
    let calls = Arc::clone(&fetch);
    let (harness, stats) = Harness::on_fake(fetch);
    harness.send(Command::Play {
        queue: vec![dash_request(4, &dash_mpd(), 6)],
        index: 0,
    });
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
    let calls = Arc::clone(&fetch);
    let (harness, _stats) = Harness::on_fake(fetch);
    harness.send(Command::Play {
        queue: vec![dash_request(8, &dash_mpd(), 6)],
        index: 0,
    });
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
    assert!(
        calls.iter().filter(|url| *url == URL_SEG[2]).count() >= 2,
        "o seek precisa rebuscar o segmento do alvo: {calls:?}"
    );
    assert_eq!(calls.iter().filter(|url| *url == URL_SEG[0]).count(), 1);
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
/// manifesto, pedido, comando, fila e MPD já parseado.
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
    let request = PlayRequest {
        id: 7,
        title: "faixa".to_string(),
        artist: "artista".to_string(),
        duration_secs: 1,
        manifest: manifest.clone(),
    };
    let dash_request = dash_request(8, &mpd, 6);
    let command = Command::Play {
        queue: vec![request.clone(), dash_request.clone()],
        index: 0,
    };
    let mut queue = Queue::new();
    queue.replace(vec![request.clone(), dash_request.clone()], 0);
    let parsed = DashManifest::parse(&mpd).expect("MPD");

    let debugs = [
        format!("{manifest:?}"),
        format!("{request:?}"),
        format!("{dash_request:?}"),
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
    assert!(debugs[0].contains("<stream url>"), "{:?}'", debugs[0]);
    assert!(
        debugs[2].contains("<mpd xml>"),
        "o MPD inline deve virar placeholder: {:?}",
        debugs[2]
    );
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
