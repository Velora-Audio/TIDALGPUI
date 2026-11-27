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

use super::{Command, EngineHandle, Event, apply_volume, start_engine};
use crate::decode::{Container, decode};
use crate::source::{Fetch, FetchError, ManifestSpec, PlayRequest};

/// Prazo padrão de espera por eventos do motor.
const WAIT: Duration = Duration::from_secs(5);
/// Quanto custa cada write na saída com passinho.
const WRITE_PACE: Duration = Duration::from_millis(1);

const URL_A: &str = "https://teste/audio/a.mp4";
const URL_B: &str = "https://teste/audio/b.mp4";
const URL_LONG: &str = "https://teste/audio/long.mp4";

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
    PlayRequest {
        id,
        title: format!("faixa {id}"),
        artist: "artista".to_string(),
        duration_secs,
        manifest: ManifestSpec::HttpFile {
            url: url.to_string(),
            container: Container::Mp4,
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
    #[allow(dead_code)] // entra em cena nos testes de política de falha
    fn with_error(mut self, url: &str, error: FetchError, times: usize) -> Self {
        for _ in 0..times {
            self.errors
                .get_mut()
                .expect("mutex")
                .push_back((url.to_string(), error.clone()));
        }
        self
    }

    #[allow(dead_code)] // entra em cena nos testes de política de falha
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

/// Motor de teste: handle + eventos gravados.
struct Harness {
    handle: EngineHandle,
    events: Receiver<Event>,
    seen: Arc<Mutex<Vec<Event>>>,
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
        let fetch: Arc<dyn Fetch> = fetch;
        let handle = start_engine(factory, fetch, on_event);
        Self {
            handle,
            events,
            seen,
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
    // 1 s inteiro sem nenhuma escrita: a thread está estacionada em recv()
    thread::sleep(Duration::from_secs(1));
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
