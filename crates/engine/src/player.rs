//! Motor de reprodução: uma thread de comandos com fila simples.
//!
//! Porta a estrutura do `talune-player` (mesmo autor): a thread do motor
//! empurra PCM do anel para a [`Output`] em blocos, processa comandos
//! entre um bloco e outro e — pausada ou parada — **estaciona** em
//! `recv()` do canal: nada de polling, nada de CPU. A pausa drena e
//! libera o dispositivo ([`Output::pause`]); o `Resume` reabre.
//!
//! Posição: um `Arc<AtomicU64>` de frames mantido pela thread do motor,
//! convertido pela taxa da faixa corrente (`None` quando nada toca).
//!
//! Volume: software, aplicado no caminho anel→saída, com teto de avanço
//! de 150 ms sobre o que já foi ouvido (porta do Talune) — `SetVolume(1.0)`
//! é passthrough bit-perfect.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use audio_out::{Output, OutputError, OutputFactory, PcmBuffer, PcmFormat, StreamParams};

use crate::queue::Queue;
use crate::source::{Fetch, LoadError, LoadPhase, LoadShared, PlayRequest, spawn_load};

/// Espera da thread do motor quando não há o que escrever (decodificando).
const STARVED_WAIT: Duration = Duration::from_millis(5);
/// Blocos de até 4096 frames por write (porta do Talune).
const WRITE_CHUNK_FRAMES: u64 = 4096;
/// Teto de avanço sobre o ouvido: mudanças de volume em ~150 ms.
const LEAD_CAP_MS: u64 = 150;
/// Tentativas de abrir a saída (porta do Talune).
const OPEN_ATTEMPTS: usize = 3;
/// Pausa entre tentativas de abrir a saída.
const OPEN_RETRY: Duration = Duration::from_millis(80);
/// `Prev` além disso recomeça a faixa atual (porta do TidalFast).
const PREVIOUS_RESTART_SECS: f64 = 3.0;
/// Recusas definitivas em série param a reprodução (porta do MAX_FAILURES).
const MAX_CONSECUTIVE_SKIPS: u32 = 5;

/// Comando para o motor (a fila de reprodução vem no `Play`).
#[derive(Debug, Clone)]
pub enum Command {
    /// Troca a fila e começa em `index`.
    Play {
        /// A fila completa de pedidos.
        queue: Vec<PlayRequest>,
        /// Índice da faixa inicial.
        index: usize,
    },
    /// Acrescenta uma faixa ao fim da fila.
    AppendNext(PlayRequest),
    /// Pula para a próxima faixa.
    Next,
    /// Volta uma faixa (recomeça a atual além de 3 s ouvidos).
    Prev,
    /// Pausa: drena/libera o dispositivo e estaciona.
    Pause,
    /// Retoma: reabre o dispositivo.
    Resume,
    /// Para e libera tudo.
    Stop,
    /// Salta para a posição em segundos.
    Seek(f64),
    /// Volume de 0.0 a 1.0 (software, no caminho anel→saída).
    SetVolume(f32),
}

/// Evento do motor para o app.
#[derive(Debug, Clone)]
pub enum Event {
    /// A faixa começou a tocar com esses parâmetros.
    Started {
        /// Id da faixa.
        id: u64,
        /// Parâmetros do PCM que chega à saída.
        params: StreamParams,
    },
    /// Pausado (dispositivo liberado, thread estacionada).
    Paused,
    /// Retomado.
    Resumed,
    /// Parado por comando.
    Stopped,
    /// A faixa tocou até o fim.
    Finished {
        /// Id da faixa.
        id: u64,
    },
    /// A faixa foi pulada: recusa definitiva (4xx/DRM).
    Skipped {
        /// Id da faixa.
        id: u64,
        /// A razão curta, sem URL.
        reason: String,
    },
    /// A faixa falhou por transitório e o motor a segura (backoff).
    Held {
        /// Id da faixa segurada.
        id: u64,
        /// Número da tentativa (1, 2, …).
        attempt: u32,
    },
    /// A fila acabou: a saída foi drenada e liberada.
    QueueEnded,
}

/// Posição partilhada com o app: frames da faixa corrente + taxa.
#[derive(Default)]
struct PositionShared {
    frames: AtomicU64,
    /// Taxa da faixa corrente; 0 = nada tocando.
    rate_hz: AtomicU64,
}

impl PositionShared {
    fn set(&self, frames: u64, rate_hz: u32) {
        self.rate_hz.store(u64::from(rate_hz), Ordering::SeqCst);
        self.frames.store(frames, Ordering::SeqCst);
    }

    fn clear(&self) {
        self.rate_hz.store(0, Ordering::SeqCst);
    }

    fn position_secs(&self) -> Option<f64> {
        let rate = self.rate_hz.load(Ordering::SeqCst);
        (rate > 0).then(|| self.frames.load(Ordering::SeqCst) as f64 / rate as f64)
    }
}

/// Mensagem interna da thread do motor.
enum Msg {
    Cmd(Command),
    Shutdown,
}

/// Handle do motor: envia comandos e lê a posição.
pub struct EngineHandle {
    tx: Sender<Msg>,
    position: Arc<PositionShared>,
    join: Option<JoinHandle<()>>,
}

impl EngineHandle {
    /// Envia um comando (nunca bloqueia).
    pub fn send(&self, command: Command) {
        let _ = self.tx.send(Msg::Cmd(command));
    }

    /// Posição ouvida da faixa corrente em segundos (`None` sem faixa).
    pub fn position_secs(&self) -> Option<f64> {
        self.position.position_secs()
    }
}

impl Drop for EngineHandle {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Shutdown);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

/// Sobe o motor: a thread de comandos, a fila e a saída.
///
/// O `on_event` é chamado NA thread do motor; o app decide para onde vai
/// (a ponte do F2 usa um canal).
pub fn start_engine(
    factory: Box<dyn OutputFactory>,
    fetch: Arc<dyn Fetch>,
    on_event: Box<dyn Fn(Event) + Send>,
) -> EngineHandle {
    let (tx, rx) = mpsc::channel();
    let position = Arc::new(PositionShared::default());
    let engine = Engine::new(factory, fetch, on_event, Arc::clone(&position));
    let join = thread::Builder::new()
        .name("tidalgpui-engine".to_string())
        .spawn(move || engine.run(rx))
        .expect("thread do motor");
    EngineHandle {
        tx,
        position,
        join: Some(join),
    }
}

/// Estado de reprodução do motor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    /// Nada toca; a thread estaciona em `recv()`.
    Idle,
    /// Escrevendo anel→saída (ou esperando a carga da faixa).
    Playing,
    /// Pausado: dispositivo liberado, thread estacionada.
    Paused,
}

/// A faixa corrente: o anel que alimenta a saída e sua contabilidade.
struct Current {
    index: usize,
    request: PlayRequest,
    shared: Arc<LoadShared>,
    /// Parâmetros do PCM (definitivos no primeiro bloco).
    params: Option<StreamParams>,
    /// Contador da saída onde o primeiro frame deste anel é ouvido.
    origin: u64,
    /// Posição da faixa (frames) do primeiro frame do anel (seek/retomada).
    base: u64,
    /// Alvo em segundos com que a carga nasceu.
    base_secs: f64,
    /// Frames escritos na saída a partir deste anel.
    written: u64,
    /// A carga acabou: todo o PCM está no anel.
    ended: bool,
    /// Emite `Started` no primeiro PCM; trocas por anéis agendam na fronteira.
    announce_at_ready: bool,
    /// `Started` já saiu para esta faixa.
    ever_started: bool,
}

/// Fronteira ouvida pendente: o `Finished` da faixa anterior (e o
/// `Started` da seguinte, quando há) disparam quando o dispositivo
/// alcança `at_heard`.
struct PendingFinish {
    id: u64,
    at_heard: u64,
    /// `Started` da próxima faixa junto com o `Finished`.
    start_next: Option<(u64, StreamParams)>,
    /// Depois do `Finished` vem `QueueEnded` e a saída é liberada.
    queue_ends: bool,
    /// Contabilidade da faixa anterior, para a posição até cruzar.
    prev_origin: u64,
    prev_base: u64,
    prev_rate: u32,
}

/// O motor: mora na thread de comandos.
struct Engine {
    factory: Box<dyn OutputFactory>,
    fetch: Arc<dyn Fetch>,
    on_event: Box<dyn Fn(Event) + Send>,
    queue: Queue,
    status: Status,
    volume: f32,
    output: Option<Box<dyn Output>>,
    /// Formato do fluxo aberto na saída (`None` = fechado).
    output_params: Option<StreamParams>,
    /// `played_frames` da saída no último `start`.
    install_played: u64,
    /// Frames escritos desde o último `start`.
    enqueued: u64,
    current: Option<Current>,
    pending_finished: Option<PendingFinish>,
    consecutive_skips: u32,
    position: Arc<PositionShared>,
    /// Bloco de trabalho reutilizado entre writes.
    scratch: Vec<u8>,
}

impl Engine {
    fn new(
        factory: Box<dyn OutputFactory>,
        fetch: Arc<dyn Fetch>,
        on_event: Box<dyn Fn(Event) + Send>,
        position: Arc<PositionShared>,
    ) -> Self {
        Self {
            factory,
            fetch,
            on_event,
            queue: Queue::new(),
            status: Status::Idle,
            volume: 1.0,
            output: None,
            output_params: None,
            install_played: 0,
            enqueued: 0,
            current: None,
            pending_finished: None,
            consecutive_skips: 0,
            position,
            scratch: Vec::new(),
        }
    }

    fn run(mut self, rx: Receiver<Msg>) {
        loop {
            match self.status {
                Status::Playing => {
                    // drena os comandos pendentes e escreve um bloco por volta
                    loop {
                        match rx.try_recv() {
                            Ok(Msg::Shutdown) => return self.shutdown(),
                            Ok(msg) => self.handle(msg),
                            Err(TryRecvError::Empty) => break,
                            Err(TryRecvError::Disconnected) => return self.shutdown(),
                        }
                    }
                    if self.status == Status::Playing {
                        self.pump();
                    }
                }
                Status::Paused | Status::Idle => {
                    // estacionado: sem polling, sem CPU — acorda em comando
                    match rx.recv() {
                        Ok(Msg::Shutdown) => return self.shutdown(),
                        Ok(msg) => self.handle(msg),
                        Err(_) => return self.shutdown(),
                    }
                }
            }
        }
    }

    fn shutdown(mut self) {
        self.abandon_current();
        self.close_stream();
        self.status = Status::Idle;
        self.position.clear();
    }

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Cmd(command) => self.command(command),
            Msg::Shutdown => {}
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Play { queue, index } => self.play(queue, index),
            Command::AppendNext(request) => self.queue.append(request),
            Command::Next => self.next_track(),
            Command::Prev => self.prev_track(),
            Command::Pause => self.pause(),
            Command::Resume => self.resume(),
            Command::Stop => self.stop(),
            Command::Seek(secs) => self.seek(secs),
            Command::SetVolume(volume) => self.volume = volume.clamp(0.0, 1.0),
        }
    }

    fn play(&mut self, tracks: Vec<PlayRequest>, index: usize) {
        if index >= tracks.len() {
            return; // fila vazia ou índice fora dela: ignora
        }
        self.queue.replace(tracks, index);
        self.begin_index(index, 0.0, true);
    }

    /// Começa a faixa `index` da fila na posição `base_secs`.
    fn begin_index(&mut self, index: usize, base_secs: f64, announce: bool) {
        self.abandon_current();
        self.queue.begin(index);
        let Some(request) = self.queue.current().cloned() else {
            return;
        };
        self.position.clear();
        let parked = self.status == Status::Paused;
        let shared = spawn_load(&request, base_secs, &self.fetch, parked);
        self.current = Some(Current {
            index,
            request,
            shared,
            params: None,
            origin: 0,
            base: 0,
            base_secs,
            written: 0,
            ended: false,
            announce_at_ready: announce,
            ever_started: false,
        });
        self.status = Status::Playing;
    }

    /// Cancela a carga corrente e a fronteira pendente (a saída fica).
    fn abandon_current(&mut self) {
        if let Some(current) = self.current.take() {
            current.shared.cancel();
        }
        self.pending_finished = None;
    }

    /// `Next`: abandona a atual e consome a próxima candidata.
    fn next_track(&mut self) {
        if self.status == Status::Idle {
            return;
        }
        self.abandon_current();
        self.advance_track();
    }

    /// Consome a próxima da fila — ou encerra quando acabou.
    fn advance_track(&mut self) {
        match self.queue.consume_candidate().map(|(index, _)| index) {
            Some(index) => self.begin_index(index, 0.0, true),
            None => self.end_queue(),
        }
    }

    /// `Prev`: recomeça a atual além de 3 s ouvidos; senão volta uma.
    fn prev_track(&mut self) {
        let position = self.position.position_secs().unwrap_or(0.0);
        let Some(index) = self.current.as_ref().map(|current| current.index) else {
            return;
        };
        if position > PREVIOUS_RESTART_SECS || index == 0 {
            self.seek(0.0);
            return;
        }
        self.queue.rewind();
        if let Some(target) = self.queue.current_index() {
            self.begin_index(target, 0.0, true);
        }
    }

    /// Fim da fila (natural ou por skip na última): drena e libera.
    fn end_queue(&mut self) {
        self.flush_pending_finished();
        self.abandon_current();
        self.close_stream();
        self.status = Status::Idle;
        self.position.clear();
        self.emit(Event::QueueEnded);
    }

    fn pause(&mut self) {
        if self.status != Status::Playing {
            return;
        }
        // estaciona o carregador (zero CPU) e drena/libera o dispositivo
        if let Some(current) = &self.current {
            current.shared.park();
        }
        if self.output_params.is_some()
            && let Some(output) = self.output.as_mut()
            && let Err(error) = output.pause()
        {
            self.output_failure(error);
            return;
        }
        self.status = Status::Paused;
        self.emit(Event::Paused);
    }

    fn resume(&mut self) {
        if self.status != Status::Paused {
            return;
        }
        self.status = Status::Playing;
        if let Some(current) = &self.current {
            current.shared.unpark();
        }
        if self.output_params.is_some()
            && let Some(output) = self.output.as_mut()
            && let Err(error) = output.resume()
        {
            self.output_failure(error);
            return;
        }
        self.emit(Event::Resumed);
    }

    fn stop(&mut self) {
        if self.status == Status::Idle {
            return;
        }
        self.abandon_current();
        self.close_stream();
        self.status = Status::Idle;
        self.position.clear();
        self.emit(Event::Stopped);
    }

    /// Seek: recarrega a MESMA faixa no alvo — HttpFile reabre e descarta
    /// na decodificação; Dash começa no segmento certo (via `tfdt`).
    fn seek(&mut self, secs: f64) {
        let Some(current) = self.current.as_ref() else {
            return;
        };
        let index = current.index;
        let request = current.request.clone();
        let ever_started = current.ever_started;
        let rate = current.params.map(|params| params.sample_rate);
        let mut target = secs.max(0.0);
        if request.duration_secs > 0 {
            target = target.min(f64::from(request.duration_secs));
        }
        self.abandon_current();
        self.position.clear();
        if let Some(rate) = rate {
            // mesma faixa: a posição já mostra o alvo
            self.position
                .set((target * f64::from(rate)).round() as u64, rate);
        }
        let parked = self.status == Status::Paused;
        let shared = spawn_load(&request, target, &self.fetch, parked);
        self.current = Some(Current {
            index,
            request,
            shared,
            params: None,
            origin: 0,
            base: 0,
            base_secs: target,
            written: 0,
            ended: false,
            announce_at_ready: !ever_started,
            ever_started,
        });
        // o status não muda: tocando segue tocando, pausado segue pausado
    }

    /// Uma volta da bomba: observa as cargas, avança o ouvido, escreve.
    fn pump(&mut self) {
        self.observe_loads();
        self.advance_heard();
        if self.status != Status::Playing {
            return;
        }
        let wrote = self.write_chunk();
        if !wrote {
            thread::sleep(STARVED_WAIT);
        }
    }

    /// Transições da carga corrente.
    fn observe_loads(&mut self) {
        let phase = match self.current.as_ref() {
            Some(current) => current.shared.phase(),
            None => return,
        };
        match phase {
            LoadPhase::Opening => {}
            LoadPhase::Streaming(params) => self.maybe_activate(params),
            LoadPhase::Ended => {
                // a carga pode ter acabado antes da primeira observação
                if let Some(params) = self
                    .current
                    .as_ref()
                    .and_then(|current| current.shared.params())
                {
                    self.maybe_activate(params);
                }
                if let Some(current) = self.current.as_mut() {
                    current.ended = true;
                }
            }
            LoadPhase::Failed(error) => self.on_load_failed(error),
        }
    }

    /// Ativa a corrente se for a primeira vez que os params aparecem.
    fn maybe_activate(&mut self, params: StreamParams) {
        if self
            .current
            .as_ref()
            .is_some_and(|current| current.params.is_none())
        {
            self.activate_current(params);
        }
    }

    /// O primeiro PCM chegou: params definitivos, saída e `Started`.
    fn activate_current(&mut self, params: StreamParams) {
        let Some(current) = self.current.as_ref() else {
            return;
        };
        if current.params.is_some() {
            return;
        }
        let id = current.request.id;
        let base = (current.base_secs.max(0.0) * f64::from(params.sample_rate)).round() as u64;
        let announce = current.announce_at_ready;
        if let Some(current) = self.current.as_mut() {
            current.params = Some(params);
            current.base = base;
            current.ever_started = true;
            current.announce_at_ready = false;
        }
        if !self.ensure_output(params) {
            return; // a saída falhou: o handler já recolheu o estado
        }
        if let Some(current) = self.current.as_mut() {
            current.origin = self.install_played + self.enqueued;
        }
        self.consecutive_skips = 0;
        self.position.set(base, params.sample_rate);
        if announce {
            // a fronteira da faixa anterior (Finished) vem antes do Started
            self.flush_pending_finished();
            match self.pending_finished.as_mut() {
                Some(pending) => pending.start_next = Some((id, params)),
                None => self.emit(Event::Started { id, params }),
            }
        }
    }

    /// O ouvido avançou: posição, `Finished`/`Started` na fronteira.
    fn advance_heard(&mut self) {
        let Some(output) = self.output.as_ref() else {
            return;
        };
        let played = output.played_frames();
        if let Some(pending) = self.pending_finished.as_ref()
            && played < pending.at_heard
        {
            // ainda ouvindo o fim da faixa anterior: a posição é dela
            let position = pending.prev_base + played.saturating_sub(pending.prev_origin);
            self.position.set(position, pending.prev_rate);
            return;
        }
        self.flush_pending_finished();
        let Some(current) = self.current.as_ref() else {
            return;
        };
        let Some(params) = current.params else {
            return;
        };
        let heard = played.saturating_sub(current.origin);
        self.position.set(current.base + heard, params.sample_rate);
    }

    /// Emite a fronteira pendente se o dispositivo já a alcançou.
    fn flush_pending_finished(&mut self) {
        let played = self
            .output
            .as_ref()
            .map(|output| output.played_frames())
            .unwrap_or(0);
        let Some(pending) = self.pending_finished.as_ref() else {
            return;
        };
        if played < pending.at_heard {
            return;
        }
        let Some(pending) = self.pending_finished.take() else {
            return;
        };
        self.emit(Event::Finished { id: pending.id });
        if let Some((id, params)) = pending.start_next {
            self.emit(Event::Started { id, params });
        }
        if pending.queue_ends {
            // fim da fila: drena e libera o dispositivo
            self.close_stream();
            self.status = Status::Idle;
            self.current = None;
            self.position.clear();
            self.emit(Event::QueueEnded);
        }
    }

    /// O anel da faixa corrente esvaziou e a carga acabou: avança.
    fn on_ring_drained(&mut self) {
        let Some(current) = self.current.as_ref() else {
            return;
        };
        let pending = PendingFinish {
            id: current.request.id,
            at_heard: current.origin + current.written,
            start_next: None,
            queue_ends: false,
            prev_origin: current.origin,
            prev_base: current.base,
            prev_rate: current.params.map(|params| params.sample_rate).unwrap_or(1),
        };
        match self.queue.consume_candidate().map(|(index, _)| index) {
            Some(index) => {
                // o Finished da atual dispara na fronteira ouvida
                self.begin_index(index, 0.0, true);
                self.pending_finished = Some(pending);
            }
            None => {
                // fim da fila: quando ouvir tudo, libera
                self.pending_finished = Some(PendingFinish {
                    queue_ends: true,
                    ..pending
                });
                self.current = None;
            }
        }
    }

    /// A carga corrente morreu: recusa, pula para a próxima.
    fn on_load_failed(&mut self, error: LoadError) {
        let Some(current) = self.current.take() else {
            return;
        };
        self.emit(Event::Skipped {
            id: current.request.id,
            reason: error.reason().to_string(),
        });
        self.consecutive_skips += 1;
        if self.consecutive_skips >= MAX_CONSECUTIVE_SKIPS {
            // recusas em série: para a reprodução (porta o MAX_FAILURES)
            self.close_stream();
            self.status = Status::Idle;
            self.position.clear();
            self.emit(Event::Stopped);
            return;
        }
        self.advance_track();
    }

    /// Escreve um bloco do anel na saída: volume em software, teto de
    /// avanço de 150 ms.
    fn write_chunk(&mut self) -> bool {
        let Some(current) = self.current.as_ref() else {
            return false;
        };
        let Some(params) = current.params else {
            return false;
        };
        let shared = Arc::clone(&current.shared);
        let ended = current.ended;
        let Some(output) = self.output.as_ref() else {
            return false;
        };
        let frame_size = params.frame_size();
        let lead_cap = u64::from(params.sample_rate) * LEAD_CAP_MS / 1000;
        let played = output.played_frames();
        let lead = self
            .enqueued
            .saturating_sub(played.saturating_sub(self.install_played));
        let room = lead_cap.saturating_sub(lead).min(WRITE_CHUNK_FRAMES) as usize;
        if room == 0 {
            return false;
        }
        self.scratch.resize(room * frame_size, 0);
        let took = shared.pop_into(&mut self.scratch);
        if took == 0 {
            if ended {
                // anel vazio e carga acabou: troca de faixa ou fim da fila
                self.on_ring_drained();
            }
            return false;
        }
        self.scratch.truncate(took);
        // volume no caminho anel→saída (1.0 é passthrough bit-perfect)
        if (self.volume - 1.0).abs() > f32::EPSILON {
            apply_volume(&mut self.scratch, params.format, self.volume);
        }
        let buffer = PcmBuffer {
            params,
            bytes: std::mem::take(&mut self.scratch),
        };
        let Some(output) = self.output.as_mut() else {
            return false;
        };
        match output.write(&buffer) {
            Ok(()) => {
                let frames = (took / frame_size) as u64;
                self.enqueued += frames;
                if let Some(current) = self.current.as_mut() {
                    current.written += frames;
                }
                true
            }
            Err(error) => {
                self.output_failure(error);
                false
            }
        }
    }

    /// Abre a saída (uma vez) e garante o fluxo no formato da faixa.
    fn ensure_output(&mut self, params: StreamParams) -> bool {
        if self.output.is_none() {
            let mut last = OutputError::Unavailable("saída de áudio indisponível".to_string());
            let mut opened = None;
            for attempt in 0..OPEN_ATTEMPTS {
                match self.factory.open() {
                    Ok(output) => {
                        opened = Some(output);
                        break;
                    }
                    Err(error) => {
                        last = error;
                        if attempt + 1 < OPEN_ATTEMPTS {
                            thread::sleep(OPEN_RETRY);
                        }
                    }
                }
            }
            let Some(output) = opened else {
                self.output_failure(last);
                return false;
            };
            self.output = Some(output);
        }
        if self.output_params != Some(params) {
            // formato novo: drena o antigo e abre com os params da faixa
            let Some(output) = self.output.as_mut() else {
                return false;
            };
            if let Err(error) = output.start(&params) {
                self.output_failure(error);
                return false;
            }
            self.output_params = Some(params);
            self.install_played = self
                .output
                .as_ref()
                .map(|output| output.played_frames())
                .unwrap_or(0);
            self.enqueued = 0;
        }
        true
    }

    /// Falha no dispositivo: para o motor (a interface de eventos não tem
    /// variante de erro de saída — o app vê `Stopped`).
    fn output_failure(&mut self, _error: OutputError) {
        self.abandon_current();
        self.close_stream();
        self.status = Status::Idle;
        self.position.clear();
        self.emit(Event::Stopped);
    }

    /// Drena e fecha o fluxo da saída (o dispositivo é liberado).
    fn close_stream(&mut self) {
        if let Some(output) = self.output.as_mut() {
            let _ = output.stop();
        }
        self.output_params = None;
    }

    fn emit(&self, event: Event) {
        (self.on_event)(event);
    }
}

/// Volume de software em PCM intercalado little-endian (porta do
/// `apply_volume` do Talune). `1.0` não toca nos bytes.
fn apply_volume(bytes: &mut [u8], format: PcmFormat, volume: f32) {
    match format {
        PcmFormat::S16Le => {
            for chunk in bytes.as_chunks_mut::<2>().0 {
                let sample = i16::from_le_bytes(*chunk);
                let scaled = (f32::from(sample) * volume)
                    .clamp(i16::MIN as f32, i16::MAX as f32)
                    .round() as i16;
                chunk.copy_from_slice(&scaled.to_le_bytes());
            }
        }
        PcmFormat::S32Le => {
            for chunk in bytes.as_chunks_mut::<4>().0 {
                let sample = i32::from_le_bytes(*chunk);
                let scaled = (f64::from(sample) * f64::from(volume))
                    .clamp(i32::MIN as f64, i32::MAX as f64)
                    .round() as i32;
                chunk.copy_from_slice(&scaled.to_le_bytes());
            }
        }
    }
}

#[cfg(test)]
#[path = "player_tests.rs"]
mod tests;
