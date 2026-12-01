//! Motor de reprodução: uma thread de comandos dirigida pela fila.
//!
//! Porta a estrutura do `talune-player` (mesmo autor): a thread do motor
//! empurra PCM do anel para a [`Output`] em blocos, processa comandos
//! entre um bloco e outro e — pausada ou parada — **estaciona** em
//! `recv()` do canal: nada de polling, nada de CPU. A pausa drena o
//! dispositivo ([`Output::pause`]; soltá-lo é política da saída); o
//! `Resume` retoma.
//!
//! Posição: um `Arc<AtomicU64>` de frames mantido pela thread do motor,
//! convertido pela taxa da faixa corrente (`None` quando nada toca).
//!
//! Volume: do próprio dispositivo quando a saída o assume
//! ([`Output::set_volume`], amostras intactas); senão software, aplicado no
//! caminho anel→saída, com teto de avanço de 150 ms sobre o que já foi
//! ouvido (porta do Talune) — `SetVolume(1.0)` é passthrough bit-perfect.
//!
//! Fila (F4): o modelo é o [`Queue`] (contexto + ordem + fila manual +
//! shuffle/repeat, as regras de `queue.md`); o manifesto de cada faixa
//! resolve SOB DEMANDA pela costura [`Resolver`] ao iniciar a faixa —
//! nunca a fila inteira de uma vez (ruling da F4).

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use audio_out::{Output, OutputError, OutputFactory, PcmBuffer, PcmFormat, StreamParams};

use crate::adaptive::{Meter, SuggestedQuality, Window};
use crate::crossfade::{MAX_CROSSFADE_MS, MIN_CROSSFADE_MS};
use crate::eq::{EqSettings, Processor};
use crate::limiter::Limiter;
use crate::queue::{Advance, BlockedSet, Origin, Queue, QueueView, RepeatMode, Start, Track};
use crate::source::{
    Fetch, FetchError, LoadError, LoadPhase, LoadShared, ManifestSpec, Resolver, spawn_load,
};
use crate::video::{TimedFrame, VideoGate, VideoSink, video_channel};
use serde::{Deserialize, Serialize};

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
/// `Prev` além disso recomeça a faixa atual.
const PREVIOUS_RESTART_SECS: f64 = 3.0;
/// Recusas definitivas em série param a reprodução (porta do MAX_FAILURES).
const MAX_CONSECUTIVE_SKIPS: u32 = 5;
/// Faltando isso para o fim, a próxima faixa é pré-carregada (gapless):
/// 30 s cobrem manifesto + início em rede lenta (como o Talune).
const PRELOAD_REMAINING_SECS: f64 = 30.0;
/// Backoff do hold: 2 s dobrando a cada tentativa…
const HOLD_BACKOFF_BASE: Duration = Duration::from_secs(2);
/// …com teto de 15 s.
const HOLD_BACKOFF_MAX: Duration = Duration::from_secs(15);
/// Teto de holds seguidos por link expirado ou limite de requisições:
/// depois dele a faixa é pulada com aviso em vez de segurar para sempre.
/// O transitório de rede segue sem teto.
const MAX_HOLD_RETRIES: u32 = 5;
/// Quantas linhas de *Next up* o retrato da fila carrega (o painel é a
/// Task 10; 100 casa com o máximo de History dele).
const QUEUE_VIEW_LIMIT: usize = 100;
/// O arquivo da memória de recentes, no dir de state (ids+ISRCs só —
/// queue.md §71-73).
const RECENT_PLAYS_FILE: &str = "recent_plays.json";

/// O limiter precisa rodar neste bloco pelo crossfade? Com o crossfade
/// configurado, há soma para corrigir enquanto o volume não é 1.0 OU
/// enquanto a faixa que sai continua misturando — mesmo com o volume de
/// volta em 1.0, a antiga carrega o fator do início do fade e a soma ainda
/// pode passar do fundo de escala (M3). O EQ ativo força o limiter por fora
/// (o boost também pode passar do fundo de escala).
fn limiter_needed(crossfade_ms: u32, volume: f32, fading: bool) -> bool {
    crossfade_ms > 0 && ((volume - 1.0).abs() > f32::EPSILON || fading)
}

/// Comando para o motor. A fila vem no `Load` (contexto + começo); o
/// resto dos comandos muda o modelo [`Queue`] de dentro.
#[derive(Debug, Clone)]
pub enum Command {
    /// Troca o contexto e começa em `start` — a fila manual FICA
    /// (regra 6 do queue.md).
    Load {
        /// De onde o contexto veio ("Playing from" nomeia).
        context_uri: String,
        /// As faixas do contexto, na ordem dele.
        tracks: Vec<Track>,
        /// Onde começar.
        start: Start,
    },
    /// (regra 2) Enfileira à mão: entra DEPOIS das que já estão, antes
    /// do contexto; duplicatas valem.
    AddToQueue(Track),
    /// (regra 2) "Play next": entra na cabeça da fila manual, antes das
    /// que já estão.
    InsertNext(Track),
    /// (regra 2) Um contexto inteiro de uma vez, na ordem dele: no fim da
    /// fila manual ou, com `front`, na cabeça dela.
    QueueMany {
        /// As faixas, na ordem de tocar.
        tracks: Vec<Track>,
        /// "Play next".
        front: bool,
    },
    /// (regra 7) Esvazia SÓ a fila manual.
    ClearQueue,
    /// (regra 11) Remove uma ocorrência futura do contexto (`Next up`).
    RemoveFromQueue {
        /// A faixa a tirar.
        id: u64,
        /// Qual ocorrência, na ordem do painel (de 0).
        occurrence: usize,
    },
    /// (regra 11) Remove uma ocorrência da fila manual (`Playing next`).
    RemoveQueued {
        /// A faixa a tirar.
        id: u64,
        /// Qual ocorrência, na ordem do painel (de 0).
        occurrence: usize,
    },
    /// (regra 10) Move uma linha de *Playing next*: `from`/`to` são os
    /// espaços do painel (só a fila manual; *Next up* usa
    /// `ReorderNextUp`).
    ReorderQueued {
        /// A linha que sai.
        from: usize,
        /// O espaço de entrada, antes da linha `to` depois da saída.
        to: usize,
    },
    /// (C5) Move uma linha de *Next up*: `from`/`to` são os espaços do
    /// painel nas linhas visíveis do contexto (a mesma semântica de
    /// `ReorderQueued`).
    ReorderNextUp {
        /// A linha que sai.
        from: usize,
        /// O espaço de entrada, antes da linha `to` depois da saída.
        to: usize,
    },
    /// (regra 5) Pula PARA uma linha de *Next up*: as de cima saem, a
    /// clicada toca agora e as de baixo ficam.
    SkipToNextUp {
        /// A faixa clicada.
        id: u64,
        /// Qual ocorrência visível no painel (de 0).
        occurrence: usize,
    },
    /// (regra 5 + History) Volta a uma faixa que já tocou neste
    /// contexto; `back` conta as cópias mais novas que a clicada.
    ReplayHistory {
        /// A faixa clicada no History.
        id: u64,
        /// Quantas ocorrências dela vieram depois da clicada (0 = a mais
        /// recente antes da atual).
        back: usize,
    },
    /// (regra 8) Shuffle on/off: a tocando lidera a ordem nova, na hora.
    Shuffle(bool),
    /// Modo de repetição.
    Repeat(RepeatMode),
    /// (regra 13) As listas de bloqueio: passadas na vez, nunca tocadas
    /// da fila — nada é removido.
    SetBlocked(BlockedSet),
    /// (autoplay, queue.md §76-77) A resposta ao `Event::NeedAutoplay`:
    /// as faixas da rádio da semente. `station_uri` (`tidal:station:…`)
    /// vira o contexto — "Playing from" passa a nomear a rádio; a fila
    /// manual continua na frente (r. 2). Se a faixa que exauriu ainda
    /// toca, a estação só entra na ordem: o próximo fim natural pega a
    /// primeira (a pré-carga mira nela — gapless).
    ContinueWith {
        /// As faixas da estação, na ordem que a rádio deu.
        tracks: Vec<Track>,
        /// A estação que virou o contexto; `None` mantém o que exauriu.
        station_uri: Option<String>,
    },
    /// Pula para a próxima faixa (a fila anda NA HORA — regra 4).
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
    /// Volume de 0.0 a 1.0 (do dispositivo, ou em software no caminho
    /// anel→saída).
    SetVolume(f32),
    /// Duração do crossfade em segundos (0 = desligado; passo de 0,5 s nos
    /// Ajustes); o motor segura o valor em `[0, MAX_CROSSFADE_MS/1000]` e
    /// guarda em milissegundos.
    SetCrossfade(f32),
    /// O gapless dos Ajustes: desligado, sem pré-carga da próxima faixa.
    SetGapless(bool),
    /// O normalizar volume dos Ajustes: ligado, o limitador segura o teto
    /// de pico em toda faixa.
    SetNormalize(bool),
    /// O streaming adaptável dos Ajustes: desligado, o medidor só observa
    /// (a qualidade pedida vale para toda faixa).
    SetAdaptive(bool),
    /// O ajuste do equalizador (F7/T2): preamp + 5 bandas antes do limiter.
    /// Flat/desligado é passthrough bit-exato (o motor nem decodifica).
    SetEq(EqSettings),
    /// (regra 9) Traz a sessão de volta: a barra espera PAUSADA na
    /// posição salva, com a fila manual (duplicatas mantidas) e os modos
    /// shuffle/repeat; o nome do contexto desde já ("Playing from"
    /// nomeia). A ordem EXATA completa quando o contexto chega com
    /// [`Command::Place`]. Rede fora segura a faixa: o resolve
    /// transitório holda na posição (inacessível NÃO pula). Um play que
    /// venha depois do Restore vence: o pendente da sessão cai fora.
    Restore(EngineSnapshot),
    /// (§21-44 + regra 9) O contexto chega: o resto de um load começado
    /// cedo (só a faixa nomeada) em volta dela — `at` é a linha clicada
    /// (a ocorrência certa de uma duplicata) — ou o contexto da sessão
    /// restaurada (`at` ignorado: a linha salva no snapshot vale). O
    /// que Next/Previous/Play pediram enquanto ele vinha aplica AGORA.
    Place {
        /// O contexto inteiro, na ordem dele.
        tracks: Vec<Track>,
        /// A linha clicada (load cedo); `None` na restauração.
        at: Option<usize>,
    },
    /// (§21-44) As páginas SEGUINTES de uma lista chegaram depois do
    /// contexto: juntam ao fim da ordem ([`Queue::extend_context`]) —
    /// sem trazer de volta o que já passou nem duplicar. Antes do `Place`
    /// (um load cedo), a página espera na janela e entra junto com o
    /// contexto completo.
    ExtendContext {
        /// As faixas novas, na ordem da lista.
        tracks: Vec<Track>,
    },
}

/// (regra 9 do queue.md) A sessão de reprodução: o retrato EXATO da
/// fila para trazer de volta pausada na barra. `order` é a ordem de
/// tocar inteira — as tocadas ANTES da que toca (`pos`), para não
/// replayarem; a fila manual com as duplicatas (regra 2); a faixa na
/// barra e de onde veio; os modos; onde a faixa espera (segundos).
///
/// O CONTEXTO não mora aqui: o app o busca de novo (Task 9) e o entrega
/// com [`Command::Place`] — [`Command::Restore`] primeiro põe a barra,
/// `Place` completa a ordem em volta. Serialize/Deserialize: o app
/// persiste (`queue.json`); Debug não vazaria nada (a faixa leve não
/// carrega URL).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineSnapshot {
    /// De onde o contexto veio ("Playing from" nomeia).
    pub context_uri: String,
    /// A ordem exata de tocar (índices no contexto): as tocadas antes
    /// da que toca, as por vir depois.
    pub order: Vec<usize>,
    /// Onde em `order` a faixa da barra está.
    pub pos: Option<usize>,
    /// A fila manual (*Playing next*), duplicatas mantidas (regra 2).
    pub queued: Vec<Track>,
    /// A faixa na barra e de onde veio.
    pub current: Option<(Track, Origin)>,
    /// O modo de shuffle.
    pub shuffle: bool,
    /// O modo de repetição.
    pub repeat: RepeatMode,
    /// Onde a faixa espera pausada (segundos).
    pub position_secs: Option<f64>,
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
    /// (autoplay, queue.md §76-77) O contexto exauriu: a semente para a
    /// rádio — o app busca as faixas da estação (`tracks/{id}/radio`) e
    /// responde com [`Command::ContinueWith`]. Emitido UMA vez por
    /// exaustão (a pré-carga pergunta ANTES do fim, para a estação
    /// entrar gapless; o fim de fato não repete o pedido).
    NeedAutoplay {
        /// A semente: a última faixa do contexto alcançada.
        seed: Track,
    },
    /// A fila mudou: o retrato dela para a UI (regra 8 — as mudanças
    /// aparecem na hora; o painel é a Task 10).
    QueueChanged(QueueView),
    /// (adaptativo) A faixa `track_id` terminou e o medidor de rede
    /// sugere a direção da qualidade da PRÓXIMA faixa. Emitido no FIM da
    /// faixa (nunca no meio: o manifesto de uma faixa é de uma qualidade
    /// só); `Keep` não vira evento. O app aplica um degrau na resolução
    /// do manifesto seguinte, nunca acima da qualidade pedida nem abaixo
    /// de `Low`.
    QualitySuggestion {
        /// A faixa que foi medida (a que terminou).
        track_id: u64,
        /// A direção para a próxima.
        direction: SuggestedQuality,
    },
}

/// Posição partilhada com o app: frames e taxa da faixa corrente em
/// UMA palavra atômica — trocar de faixa nunca emparelha taxa nova com
/// frames velhos.
///
/// Layout da palavra: bits 0..20 = taxa em Hz (todo rate real cabe;
/// satura), bits 20..64 = frames (satura em ~1,7 × 10¹³). Palavra 0 =
/// nada tocando.
#[derive(Default)]
struct PositionShared {
    word: AtomicU64,
}

/// Bits da taxa no fim baixo da palavra.
const POSITION_RATE_BITS: u32 = 20;
/// Máscara da taxa.
const POSITION_RATE_MASK: u64 = (1 << POSITION_RATE_BITS) - 1;
/// Teto de frames (44 bits — mais de 3 anos de áudio a 192 kHz).
const POSITION_MAX_FRAMES: u64 = u64::MAX >> POSITION_RATE_BITS;

impl PositionShared {
    /// Empacota (frames, taxa) numa palavra; taxa 0 vira "nada tocando".
    fn pack(frames: u64, rate_hz: u32) -> u64 {
        if rate_hz == 0 {
            return 0;
        }
        (frames.min(POSITION_MAX_FRAMES) << POSITION_RATE_BITS)
            | u64::from(rate_hz.min(POSITION_RATE_MASK as u32))
    }

    /// Desempacota (frames, taxa).
    fn unpack(word: u64) -> (u64, u32) {
        (
            word >> POSITION_RATE_BITS,
            (word & POSITION_RATE_MASK) as u32,
        )
    }

    fn set(&self, frames: u64, rate_hz: u32) {
        self.word
            .store(Self::pack(frames, rate_hz), Ordering::SeqCst);
    }

    fn clear(&self) {
        self.word.store(0, Ordering::SeqCst);
    }

    fn position_secs(&self) -> Option<f64> {
        let (frames, rate_hz) = Self::unpack(self.word.load(Ordering::SeqCst));
        (rate_hz > 0).then(|| frames as f64 / f64::from(rate_hz))
    }

    /// (regra 9) Uma posição sem som ainda — a barra de uma sessão
    /// restaurada, um começo pausado: a palavra carrega os segundos num
    /// relógio de milissegundos e `position_secs` lê de volta exato; o
    /// primeiro PCM da faixa troca pela taxa de verdade.
    fn set_secs(&self, secs: f64) {
        let frames = (secs.max(0.0) * 1000.0).round() as u64;
        self.word.store(Self::pack(frames, 1000), Ordering::SeqCst);
    }
}

/// Mensagem interna da thread do motor. O `Cmd` carrega o comando
/// inteiro (o `Load` traz as faixas do contexto): enfiar isso num `Box`
/// custaria uma alocação por comando no caminho quente — o enum fica
/// grande e a diferença é aceita de caso pensado.
#[allow(clippy::large_enum_variant)]
enum Msg {
    Cmd(Command),
    /// O app pediu o retrato da sessão ([`EngineHandle::snapshot`]).
    Snapshot(Sender<EngineSnapshot>),
    /// O app pediu a fila inteira ([`EngineHandle::full_view`]).
    FullView(Sender<QueueView>),
    /// O relógio acordou a thread (prazo do hold).
    Tick,
    /// Uma resolução de manifesto em voo terminou: o `id`
    /// casa com o pendente vigente; respostas de ids mortos — a faixa
    /// que um Next/Stop/Load já invalidou — são ignoradas.
    ResolveDone {
        /// O id único da resolução (o da pendência que a gerou).
        id: u64,
        /// A faixa resolvida.
        track: Track,
        /// O manifesto, ou a classe da falha (nunca com URL).
        result: Result<ManifestSpec, FetchError>,
    },
    Shutdown,
}

/// Handle do motor: envia comandos e lê a posição.
pub struct EngineHandle {
    tx: Sender<Msg>,
    position: Arc<PositionShared>,
    video_slot: Arc<Mutex<VideoSlot>>,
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

    /// O receptor dos quadros do clipe corrente (`None` fora do HLS):
    /// uso único — a página o toma quando o vídeo troca (o seek e a
    /// troca de clipe publicam um canal novo; o velho desconecta).
    pub fn video_frames(&self) -> Option<Receiver<TimedFrame>> {
        self.video_slot.lock().expect("quadros de vídeo").rx.take()
    }

    /// O canal de vídeo com a geração, num lock só: a página toma o
    /// canal novo quando a geração muda, sem esperar desconexão — a
    /// leitura única impede tomar o receptor de uma geração com a
    /// guarda de outra. Uso único por geração (o `take` esvazia o slot).
    pub fn video_stream(&self) -> (u64, Option<Receiver<TimedFrame>>, Option<Arc<VideoGate>>) {
        let mut slot = self.video_slot.lock().expect("quadros de vídeo");
        (slot.generation, slot.rx.take(), slot.gate.clone())
    }

    /// A guarda da vista do clipe corrente: a página a carimba enquanto
    /// drena e a carga só decodifica com carimbo recente.
    pub fn video_gate(&self) -> Option<Arc<VideoGate>> {
        self.video_slot
            .lock()
            .expect("quadros de vídeo")
            .gate
            .clone()
    }

    /// (regra 9) O retrato exato da sessão: a fila como está e a
    /// posição ouvida. Espera a thread do motor responder (ela sempre
    /// serve os comandos: pausada estaciona em `recv`, tocando drena
    /// entre blocos) — nunca a chame de dentro dela.
    pub fn snapshot(&self) -> EngineSnapshot {
        let (tx, rx) = mpsc::channel();
        if self.tx.send(Msg::Snapshot(tx)).is_err() {
            panic!("a thread do motor parou antes do retrato");
        }
        rx.recv().expect("a thread do motor parou antes do retrato")
    }

    /// A fila como o painel a vê, mas SEM o teto de linhas de *Next up*
    /// (salvar a fila leva tudo). Bloqueia como o [`Self::snapshot`].
    pub fn full_view(&self) -> QueueView {
        let (tx, rx) = mpsc::channel();
        if self.tx.send(Msg::FullView(tx)).is_err() {
            panic!("a thread do motor parou antes do retrato");
        }
        rx.recv().expect("a thread do motor parou antes do retrato")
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
/// O `resolver` é a costura da F4: resolve o manifesto de uma faixa NA
/// HORA de tocá-la (o app implementa sobre `playback_info`). O
/// `on_event` é chamado NA thread do motor; o app decide para onde vai
/// (a ponte do F2 usa um canal).
///
/// O `state_dir` (a costura da memória de recentes, queue.md §71-73)
/// é o diretório de state do app: nele vive `recent_plays.json`
/// (ids+ISRCs, gravado com debounce de 3 s numa thread própria, lido
/// uma vez, danificado → memória nova). `None` (testes) → memória só
/// em RAM, sem arquivo nem thread. Escolha de costura documentada: um
/// `Option<PathBuf>` em vez de um trait `RecentStore` — a memória é um
/// detalhe do engine, o app só diz ONDE ela mora, e nada de I/O no
/// caminho do áudio (o `Recent` cuida do debounce e da gravação
/// atômica sozinho).
pub fn start_engine(
    factory: Box<dyn OutputFactory>,
    fetch: Arc<dyn Fetch>,
    resolver: Arc<dyn Resolver>,
    on_event: Box<dyn Fn(Event) + Send>,
    state_dir: Option<PathBuf>,
) -> EngineHandle {
    start_with(
        factory,
        fetch,
        resolver,
        on_event,
        state_dir,
        Arc::new(RealClock),
    )
}

/// `start_engine` com relógio injetado — os testes avançam o tempo em vez
/// de dormir o backoff de verdade.
#[cfg(test)]
pub(crate) fn start_engine_with_clock(
    factory: Box<dyn OutputFactory>,
    fetch: Arc<dyn Fetch>,
    resolver: Arc<dyn Resolver>,
    on_event: Box<dyn Fn(Event) + Send>,
    state_dir: Option<PathBuf>,
    clock: Arc<dyn Clock>,
) -> EngineHandle {
    start_with(factory, fetch, resolver, on_event, state_dir, clock)
}

fn start_with(
    factory: Box<dyn OutputFactory>,
    fetch: Arc<dyn Fetch>,
    resolver: Arc<dyn Resolver>,
    on_event: Box<dyn Fn(Event) + Send>,
    state_dir: Option<PathBuf>,
    clock: Arc<dyn Clock>,
) -> EngineHandle {
    let (tx, rx) = mpsc::channel();
    let position = Arc::new(PositionShared::default());
    let video_slot = Arc::new(Mutex::new(VideoSlot::default()));
    let engine = Engine::new(
        factory,
        fetch,
        resolver,
        on_event,
        clock,
        state_dir,
        tx.clone(),
        Arc::clone(&position),
        Arc::clone(&video_slot),
    );
    let join = thread::Builder::new()
        .name("tidalgpui-engine".to_string())
        .spawn(move || engine.run(rx))
        .expect("thread do motor");
    EngineHandle {
        tx,
        position,
        video_slot,
        join: Some(join),
    }
}

/// Relógio do motor: agora e um despertar agendado (o hold espera o prazo
/// do backoff sem polling).
pub(crate) trait Clock: Send + Sync {
    /// Agora.
    fn now(&self) -> Instant;
    /// Arranja que a thread do motor acorde em `at` (ou antes).
    fn schedule_wake(&self, at: Instant, wake: Box<dyn Fn() + Send>);
}

/// Relógio de parede: o despertar é uma thread curta que dorme até `at`.
struct RealClock;

impl Clock for RealClock {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn schedule_wake(&self, at: Instant, wake: Box<dyn Fn() + Send>) {
        thread::Builder::new()
            .name("tidalgpui-engine-wake".to_string())
            .spawn(move || {
                let now = Instant::now();
                if at > now {
                    thread::sleep(at - now);
                }
                wake();
            })
            .expect("thread do despertador");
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
    /// A faixa tocando (o modelo leve da fila).
    track: Track,
    /// O manifesto resolvido NA HORA de começar (costura `Resolver`).
    manifest: ManifestSpec,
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
    /// Tentativas de hold já gastas nesta faixa/posição.
    attempts: u32,
    /// O anel secou no meio da faixa com a carga ainda devendo (stall
    /// para o medidor adaptativo).
    starved: bool,
}

/// Faixa transitória segurada: o motor espera o backoff e recarrega a
/// MESMA faixa na posição ouvida.
struct Hold {
    track: Track,
    /// O manifesto, quando já resolveu (o retry do hold resolve de novo
    /// quando nem isso tinha chegado).
    manifest: Option<ManifestSpec>,
    /// Posição (segundos) onde retomar.
    base_secs: f64,
    /// Tentativa que vai rodar (conta os `Held` já emitidos).
    attempt: u32,
    /// Quando tentar de novo.
    retry_at: Instant,
    ever_started: bool,
}

/// Pré-carga da próxima faixa (gapless): um segundo anel enchendo enquanto
/// a corrente toca.
enum NextSlot {
    /// Carregando (params ainda desconhecidos).
    Loading {
        track: Track,
        manifest: ManifestSpec,
        shared: Arc<LoadShared>,
    },
    /// Pronto: anel enchendo com esses params.
    Ready {
        track: Track,
        manifest: ManifestSpec,
        shared: Arc<LoadShared>,
        params: StreamParams,
    },
}

/// O que uma resolução de manifesto em voo vai virar quando
/// voltar: a corrente (vira `Current`) ou a pré-carga (vira `NextSlot`).
#[derive(Clone)]
enum ResolveKind {
    /// A faixa corrente (começo novo ou retry do hold).
    Current {
        /// Posição inicial (o hold retoma do ouvido).
        base_secs: f64,
        /// `Started` ainda não saiu para esta faixa.
        ever_started: bool,
        /// Tentativas de hold já gastas (conta os `Held` emitidos).
        attempts: u32,
    },
    /// A pré-carga da próxima faixa (gapless).
    Preload,
}

/// Uma resolução de manifesto em voo, FORA da thread de comandos
/// (como o Talune resolve no runtime e consome por `loads_rx`): a thread
/// do motor segue drenando comandos — Next/Stop respondem antes de uma
/// resolução lenta terminar — e a resposta volta por
/// [`Msg::ResolveDone`], casada pelo `id`.
struct PendingResolve {
    /// O id único da resolução (respostas de ids mortos são ignoradas).
    id: u64,
    /// A faixa que vai tocar (ou pré-carregar).
    track: Track,
    /// O que a resposta vira ao chegar.
    kind: ResolveKind,
}

impl NextSlot {
    fn track_id(&self) -> u64 {
        match self {
            NextSlot::Loading { track, .. } | NextSlot::Ready { track, .. } => track.id,
        }
    }

    fn shared(&self) -> &Arc<LoadShared> {
        match self {
            NextSlot::Loading { shared, .. } | NextSlot::Ready { shared, .. } => shared,
        }
    }

    fn cancel(&self) {
        self.shared().cancel();
    }

    fn park(&self) {
        self.shared().park();
    }

    fn unpark(&self) {
        self.shared().unpark();
    }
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

/// (§21-44) O que o ouvinte pediu da fila enquanto o contexto de um
/// load começado cedo (só a faixa nomeada) ainda vinha: os passos se
/// aplicam quando o contexto chega.
struct LoadingWindow {
    /// Passos pendentes: +1 por Next, −1 por Previous (o fim natural ou
    /// a falha da faixa carregando também contam +1, com nada depois
    /// dela ainda).
    steps: i32,
    /// Os passos pararam o som da faixa carregando: o alvo (a própria
    /// faixa de novo, quando se cancelam) começa quando o contexto
    /// chega — a faixa que tocava antes NUNCA volta enquanto isso.
    waiting: bool,
    /// As páginas que chegaram ANTES do `Place` (o contexto ainda é só a
    /// faixa clicada): entram junto com o contexto completo, na ordem.
    pages: Vec<Track>,
}

/// O canal de vídeo da carga corrente: o receptor (a página o toma a
/// cada geração) e a guarda da vista (a página a carimba a cada
/// pintura). Só carga HLS de vídeo preenche; o resto limpa. A geração
/// sobe a cada carga nova: a página troca de canal sem esperar a thread
/// velha morrer (o receptor velho desconecta quando o `rx` cai aqui).
#[derive(Default)]
struct VideoSlot {
    rx: Option<Receiver<TimedFrame>>,
    gate: Option<Arc<VideoGate>>,
    generation: u64,
}

/// Quem aquece a capa da próxima faixa quando o prefetch despacha. O
/// motor só conhece o id (a capa mora no app); a implementação de verdade
/// chega com o cache de capas e não bloqueia: só agenda o aquece.
pub trait CoverWarmer: Send + Sync {
    /// A próxima faixa (`track_id`) vai tocar em seguida: aquece a capa
    /// dela sem pintar nada.
    fn warm(&self, track_id: u64);
}

/// Sem cache de capas, o aquecimento é nada: o despacho do prefetch
/// segue igual, só sem aquecer.
struct NoWarm;

impl CoverWarmer for NoWarm {
    fn warm(&self, _track_id: u64) {}
}

/// O motor: mora na thread de comandos.
struct Engine {
    factory: Box<dyn OutputFactory>,
    fetch: Arc<dyn Fetch>,
    resolver: Arc<dyn Resolver>,
    on_event: Box<dyn Fn(Event) + Send>,
    clock: Arc<dyn Clock>,
    tx: Sender<Msg>,
    queue: Queue,
    /// As listas de bloqueio vigentes (regra 13): passadas ao modelo nas
    /// decisões — nada é removido.
    blocked: BlockedSet,
    status: Status,
    volume: f32,
    /// A saída aberta assumiu o volume no controle do dispositivo.
    hardware_volume: bool,
    output: Option<Box<dyn Output>>,
    /// Formato do fluxo aberto na saída (`None` = fechado).
    output_params: Option<StreamParams>,
    /// `played_frames` da saída no último `start`.
    install_played: u64,
    /// Frames escritos desde o último `start`.
    enqueued: u64,
    current: Option<Current>,
    /// Pré-carga da próxima faixa (gapless).
    next: Option<NextSlot>,
    /// Resoluções de manifesto em voo, fora da thread de comandos:
    /// a corrente que vai começar (ou o retry do hold) e a pré-carga.
    pending_current: Option<PendingResolve>,
    pending_preload: Option<PendingResolve>,
    /// A pré-carga já tentada para o id: a resposta chegou (sucesso
    /// recusado por ser HLS, falha, ou id que não é mais o próximo) e
    /// repetir o `resolve` seria a enxurrada de 429. Limpa quando o
    /// próximo muda (a pré-carga é consumida, cancelada ou a fila anda).
    preload_done: Option<u64>,
    /// O próximo id único de resolução (respostas de ids que já
    /// saíram das pendências acima são ignoradas).
    next_resolve_id: u64,
    pending_finished: Option<PendingFinish>,
    /// Faixa segurada esperando o backoff.
    hold: Option<Hold>,
    consecutive_skips: u32,
    position: Arc<PositionShared>,
    /// O canal de vídeo da carga corrente, partilhado com o handle.
    video_slot: Arc<Mutex<VideoSlot>>,
    /// Bloco de trabalho reutilizado entre writes.
    scratch: Vec<u8>,
    /// O autoplay desta exaustão já foi pedido (o `NeedAutoplay` não se
    /// repete: a pré-carga pergunta, o fim de fato não pergunta de novo).
    need_autoplay_asked: bool,
    /// (§21-44) A janela do load cedo: o contexto da faixa nomeada (que
    /// já toca sozinha) ainda vem por [`Command::Place`].
    loading: Option<LoadingWindow>,
    /// (regra 9) A sessão restaurada esperando o contexto: o
    /// [`Command::Restore`] pôs a barra; o `Place` completa a ordem
    /// exata em volta.
    restoring: Option<EngineSnapshot>,
    /// Duração do crossfade em milissegundos (0 = desligado; teto
    /// [`MAX_CROSSFADE_MS`]).
    crossfade_ms: u32,
    /// O gapless dos Ajustes (padrão ligado): desligado, a próxima faixa
    /// não é pré-carregada — só resolve quando a atual termina.
    gapless: bool,
    /// O normalizar volume dos Ajustes (padrão desligado): ligado, o
    /// limitador `catch_overs` segura o teto de pico em toda faixa (sem
    /// metadados de loudness no pipeline, faixa baixa segue como está).
    normalize: bool,
    /// A faixa que sai, ainda esvaziando o anel por baixo da que entra
    /// (crossfade de potência igual).
    outgoing: Option<crate::crossfade::Crossfade>,
    /// O limitador `catch_overs` da cadeia, vivo enquanto o crossfade
    /// está configurado ou o EQ está ativo (os dois caminhos que podem
    /// passar do fundo de escala). O estado do look-ahead atravessa os
    /// blocos — criar um por bloco cortaria os 8 ms dele em cada um.
    limiter: Option<Limiter>,
    /// Os params do fluxo a que o limitador pertence (troca de taxa =
    /// limitador novo).
    limiter_params: Option<StreamParams>,
    /// O ajuste do equalizador (F7/T2): preamp + 5 bandas ANTES do
    /// limiter (cadeia anel → volume → EQ → limiter → saída). Flat ou
    /// desligado nem entra no caminho do áudio.
    eq: EqSettings,
    /// O processador do EQ, com os coeficientes da taxa corrente.
    eq_proc: Processor,
    /// (adaptativo) Mede a busca de cada faixa e sugere a direção da
    /// qualidade da próxima; a contagem de folga atravessa faixas.
    meter: Meter,
    /// Quem aquece a capa da próxima quando o prefetch despacha (o cache
    /// de capas põe a implementação de verdade aqui).
    cover_warmer: Arc<dyn CoverWarmer>,
}

impl Engine {
    #[allow(clippy::too_many_arguments)] // a montagem do motor: saída, rede, fila e state
    fn new(
        factory: Box<dyn OutputFactory>,
        fetch: Arc<dyn Fetch>,
        resolver: Arc<dyn Resolver>,
        on_event: Box<dyn Fn(Event) + Send>,
        clock: Arc<dyn Clock>,
        state_dir: Option<PathBuf>,
        tx: Sender<Msg>,
        position: Arc<PositionShared>,
        video_slot: Arc<Mutex<VideoSlot>>,
    ) -> Self {
        let mut queue = Queue::new();
        // a memória de recentes mora no dir de state (queue.md §71-73)
        if let Some(dir) = state_dir {
            queue.remember_in(dir.join(RECENT_PLAYS_FILE));
        }
        Self {
            factory,
            fetch,
            resolver,
            on_event,
            clock,
            tx,
            queue,
            blocked: BlockedSet::default(),
            status: Status::Idle,
            volume: 1.0,
            hardware_volume: false,
            output: None,
            output_params: None,
            install_played: 0,
            enqueued: 0,
            current: None,
            next: None,
            pending_current: None,
            pending_preload: None,
            preload_done: None,
            next_resolve_id: 0,
            pending_finished: None,
            hold: None,
            consecutive_skips: 0,
            position,
            video_slot,
            scratch: Vec::new(),
            need_autoplay_asked: false,
            loading: None,
            restoring: None,
            crossfade_ms: 0,
            gapless: true,
            normalize: false,
            outgoing: None,
            limiter: None,
            limiter_params: None,
            eq_proc: Processor::new(EqSettings::new(), 44_100.0),
            eq: EqSettings::new(),
            meter: Meter::new(),
            cover_warmer: Arc::new(NoWarm),
        }
    }

    fn run(mut self, rx: Receiver<Msg>) {
        loop {
            if self.hold.is_some() {
                // esperando o backoff: acorda em comando, no prazo do
                // relógio — nada de polling
                let wait = self
                    .hold
                    .as_ref()
                    .expect("hold")
                    .retry_at
                    .saturating_duration_since(self.clock.now());
                match rx.recv_timeout(wait) {
                    Ok(Msg::Shutdown) => return self.shutdown(),
                    Ok(msg) => self.handle(msg),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return self.shutdown(),
                }
                // fronteira ouvida pode cruzar durante a espera
                self.advance_heard();
                if let Some(hold) = &self.hold
                    && self.clock.now() >= hold.retry_at
                {
                    self.retry_hold();
                }
                continue;
            }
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
        // a memória de recentes não espera o debounce no fim da sessão
        self.queue.flush_recent();
        self.abandon_current();
        self.cancel_next_slot();
        self.close_stream();
        self.status = Status::Idle;
        self.position.clear();
        self.meter.reset();
    }

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Cmd(command) => self.command(command),
            Msg::Snapshot(reply) => {
                let _ = reply.send(self.session_snapshot());
            }
            Msg::FullView(reply) => {
                let _ = reply.send(self.queue.view(usize::MAX, &self.blocked));
            }
            Msg::Tick => {} // o hold reavalia o prazo no seu ramo do run()
            // Uma resolução em voo terminou: vira corrente ou
            // pré-carga — ou morre, se um comando já a invalidou.
            Msg::ResolveDone { id, track, result } => self.on_resolve_done(id, track, result),
            Msg::Shutdown => {}
        }
    }

    /// (regra 9) O retrato exato da sessão: a fila como está, a posição
    /// ouvida.
    fn session_snapshot(&self) -> EngineSnapshot {
        EngineSnapshot {
            context_uri: self.queue.context_uri().unwrap_or_default().to_string(),
            order: self.queue.order().to_vec(),
            pos: self.queue.pos(),
            queued: self.queue.queued(),
            current: self
                .queue
                .current()
                .cloned()
                .map(|track| (track, self.queue.origin().unwrap_or(Origin::Context))),
            shuffle: self.queue.shuffle(),
            repeat: self.queue.repeat(),
            position_secs: self.position.position_secs(),
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Load {
                context_uri,
                tracks,
                start,
            } => self.load(context_uri, tracks, start),
            Command::AddToQueue(track) => {
                // (regra 2)
                self.queue.add(track);
                self.queue_changed();
            }
            Command::InsertNext(track) => {
                // (regra 2 — a cabeça de Playing next)
                self.queue.insert_next(track);
                self.queue_changed();
            }
            Command::QueueMany { tracks, front } => {
                if front {
                    for track in tracks.into_iter().rev() {
                        self.queue.insert_next(track);
                    }
                } else {
                    for track in tracks {
                        self.queue.add(track);
                    }
                }
                self.queue_changed();
            }
            Command::ClearQueue => {
                // (regra 7)
                self.queue.clear_queued();
                self.queue_changed();
            }
            Command::RemoveFromQueue { id, occurrence } => {
                // (regra 11 — a linha de Next up; a ocorrência conta só o
                // que o painel mostra, sem as bloqueadas)
                self.queue.remove_next_up(id, occurrence, &self.blocked);
                self.queue_changed();
            }
            Command::RemoveQueued { id, occurrence } => {
                // (regra 11 — a linha de Playing next)
                self.queue.remove_queued(id, occurrence, &self.blocked);
                self.queue_changed();
            }
            Command::ReorderQueued { from, to } => {
                // (regra 10 — só a fila manual)
                self.queue.reorder_queued(from, to, &self.blocked);
                self.queue_changed();
            }
            Command::ReorderNextUp { from, to } => {
                // (C5 — as linhas visíveis do contexto)
                self.queue.reorder_upcoming(from, to, &self.blocked);
                self.queue_changed();
            }
            Command::SkipToNextUp { id, occurrence } => {
                // (regra 5 — tocar a linha do painel pula até ela)
                self.skip_to_next_up(id, occurrence);
            }
            Command::ReplayHistory { id, back } => {
                // (regra 5 + History — voltar a uma faixa já tocada)
                self.replay_history(id, back);
            }
            Command::Shuffle(on) => {
                // (regra 8)
                self.queue.set_shuffle(on);
                self.queue_changed();
            }
            Command::Repeat(repeat) => {
                self.queue.set_repeat(repeat);
                self.queue_changed();
            }
            Command::SetBlocked(blocked) => {
                // (regra 13) nada é removido: as decisões passam a ver
                // o conjunto novo
                self.blocked = blocked;
                self.queue_changed();
            }
            Command::ContinueWith {
                tracks,
                station_uri,
            } => {
                // (autoplay) a resposta à rádio pedida; uma resposta de
                // rádio encerra qualquer janela de load cedo que houvesse
                self.loading = None;
                if self.queue.continue_with(tracks, station_uri, &self.blocked) {
                    if self.current.is_none() && self.hold.is_none() {
                        // a fila já tinha parado antes da resposta: a
                        // primeira da estação toca AGORA
                        self.advance_play(false);
                    } else {
                        // ainda toca: a estação entra na ordem, o fim
                        // natural pega a primeira (pré-carga mira nela)
                        self.queue_changed();
                    }
                }
            }
            Command::Next => self.next_track(),
            Command::Prev => self.prev_track(),
            Command::Pause => self.pause(),
            Command::Resume => self.resume(),
            Command::Stop => self.stop(),
            Command::Seek(secs) => self.seek(secs),
            Command::SetVolume(volume) => {
                self.volume = volume.clamp(0.0, 1.0);
                self.offer_volume();
            }
            Command::SetCrossfade(secs) => {
                self.crossfade_ms = (secs.max(0.0) * 1000.0).round() as u32;
                self.crossfade_ms = self.crossfade_ms.min(MAX_CROSSFADE_MS);
                // desligado no meio de uma sobreposição: a antiga cai
                if self.crossfade_ms == 0 {
                    self.outgoing = None;
                }
            }
            Command::SetGapless(gapless) => {
                self.gapless = gapless;
                // sem pré-carga daqui em diante: uma já engatada cai fora
                if !gapless {
                    self.next = None;
                }
            }
            Command::SetNormalize(normalize) => {
                self.normalize = normalize;
            }
            Command::SetAdaptive(enabled) => {
                self.meter.set_enabled(enabled);
            }
            Command::SetEq(eq) => {
                // ajuste novo: o estado dos filtros zera (sem estalo) e os
                // coeficientes seguem a taxa corrente na próxima passada
                self.eq = eq.clone();
                self.eq_proc.apply(eq);
                self.eq_proc.reset();
            }
            Command::Restore(snapshot) => self.restore_session(snapshot),
            Command::Place { tracks, at } => self.context_arrived(tracks, at),
            Command::ExtendContext { tracks } => {
                if let Some(window) = self.loading.as_mut() {
                    // O contexto completo ainda não veio: a página entra
                    // junto com ele no `Place` (nada se perde).
                    window.pages.extend(tracks);
                } else if self.restoring.is_none() && self.queue.extend_context(tracks) {
                    self.queue_changed();
                }
            }
        }
    }

    /// O retrato da fila para a UI, em toda mudança (regra 8).
    fn queue_changed(&mut self) {
        let view = self.queue.view(QUEUE_VIEW_LIMIT, &self.blocked);
        self.emit(Event::QueueChanged(view));
    }

    /// (regra 9) A sessão de volta: a barra (a faixa salva na posição,
    /// PAUSADA — começar o app não toca nada), a fila manual com as
    /// duplicatas, os modos shuffle/repeat, o nome do contexto desde já
    /// ("Playing from" nomeia). A ordem EXATA espera o contexto:
    /// [`Command::Place`] a completa em volta. Rede fora segura a faixa:
    /// o resolve transitório holda na posição (inacessível NÃO pula —
    /// fica no item tocando, na posição dele). A sessão de uma RÁDIO
    /// (uri `tidal:station:`) volta como estação: o autoplay vai junto.
    fn restore_session(&mut self, snapshot: EngineSnapshot) {
        // um play que venha depois vence; e a restauração não é um load
        // cedo — as pendências antigas caem fora
        self.restoring = None;
        self.loading = None;
        self.abandon_current();
        self.cancel_next_slot();
        self.close_stream();
        self.position.clear();
        // (adaptativo) sessão restaurada: medida nova
        self.meter.reset();
        // os modos primeiro (um `set_shuffle` sem contexto é um não-ato),
        // depois a fila manual e a barra — sem contá-la como tocada de
        // novo: ela RETOMA de onde estava
        self.queue.set_shuffle(snapshot.shuffle);
        self.queue.set_repeat(snapshot.repeat);
        let context_uri = if snapshot.context_uri.is_empty() {
            None
        } else {
            Some(snapshot.context_uri.clone())
        };
        self.queue.set_context_uri(context_uri);
        self.queue.clear_queued();
        for track in &snapshot.queued {
            self.queue.add(track.clone());
        }
        match snapshot.current.clone() {
            Some((track, origin)) => {
                self.queue.resume_current(track.clone(), origin);
                let position = snapshot.position_secs.unwrap_or(0.0).max(0.0);
                self.restoring = Some(snapshot);
                self.begin_track_at(&track, position, /*play=*/ false);
            }
            None => self.status = Status::Idle,
        }
        self.queue_changed();
    }

    /// (§21-44 + regra 9) O contexto chega: da sessão restaurada (a ordem
    /// exata completa em volta da faixa da barra — as tocadas ANTES,
    /// para não replayarem) ou do load cedo (a faixa nomeada assume o
    /// lugar clicado e os passos pedidos enquanto ele vinha aplicam
    /// AGORA — quem decidiu Play/Space junto).
    fn context_arrived(&mut self, tracks: Vec<Track>, at: Option<usize>) {
        // (regra 9) a sessão esperando o contexto
        if let Some(snapshot) = self.restoring.take() {
            self.restored_context(snapshot, tracks);
            return;
        }
        let Some(mut window) = self.loading.take() else {
            // sem janela nem sessão: um contexto que não faltava não
            // muda nada (um resto atrasado de um load que já veio)
            return;
        };
        // as páginas que chegaram enquanto o contexto completo vinha
        // entram depois dele, na ordem em que a lista as deu
        let mut tracks = tracks;
        tracks.append(&mut window.pages);
        if let Some(current) = self.queue.current() {
            let id = current.id;
            self.queue.place(tracks, id, at);
        }
        if !window.waiting {
            // a faixa seguiu tocando: o contexto só completou em volta
            self.queue_changed();
            return;
        }
        // os passos aplicam da faixa carregando — com a decisão de
        // tocar que Play/Space deixou
        let from = self.queue.current().cloned();
        let play = self.status != Status::Paused;
        match from.and_then(|from| step_from(&mut self.queue, &self.blocked, &from, window.steps)) {
            Some(track) => {
                self.begin_track_at(&track, 0.0, play);
                self.queue_changed();
            }
            // andou para fora do fim: a rádio, como qualquer exaustão
            None => {
                self.ask_autoplay();
                self.end_queue();
            }
        }
    }

    /// (regra 9) O contexto da sessão: carrega na LINHA salva (a
    /// ocorrência certa da faixa da barra — `order[pos]`), a ordem
    /// embaralhada salva reconstitui em volta ([`Queue::follow_order`])
    /// e a faixa da barra reassume — nem um contexto que mudou a troca.
    /// O uri de estação leva o autoplay (a sessão de rádio volta como
    /// rádio); contexto vazio (a playlist sumiu) deixa a barra e a fila
    /// manual como o `Restore` pôs.
    fn restored_context(&mut self, snapshot: EngineSnapshot, tracks: Vec<Track>) {
        let station = snapshot.context_uri.starts_with("tidal:station:");
        if tracks.is_empty() {
            self.queue.set_autoplay(station);
            self.queue_changed();
            return;
        }
        // o autoplay ANTES do load: a faixa que ele come não suja a
        // memória por contexto de uma estação (é o que o flag diz)
        self.queue.set_autoplay(station);
        // a linha salva: onde a faixa da barra estava no contexto
        let at = snapshot
            .pos
            .and_then(|pos| snapshot.order.get(pos).copied());
        let start = match at {
            Some(at) => Start::Index(at),
            None => Start::Beginning,
        };
        self.queue
            .load(snapshot.context_uri.clone(), tracks, start, &self.blocked);
        // a ordem salva: as tocadas antes da que toca (não replayam), as
        // por vir depois — `follow_order` guarda a ordem em que tocaram
        let (hint, played): (&[usize], &[usize]) = match snapshot.pos {
            Some(pos) if pos < snapshot.order.len() => {
                (&snapshot.order[pos + 1..], &snapshot.order[..pos])
            }
            _ => (&[], &[]),
        };
        self.queue.follow_order(hint, played);
        // o load desliga o autoplay: a estação da sessão reativa
        self.queue.set_autoplay(station);
        // a faixa da barra é a salva (a origem junto — a fila manual na
        // barra volta como fila manual)
        if let Some((track, origin)) = snapshot.current {
            self.queue.resume_current(track, origin);
        }
        self.queue_changed();
    }

    /// Troca o contexto e começa em `start` (regra 6: a fila manual
    /// fica e toca antes de o contexto seguir; regra 13: sem começo
    /// nomeado, a primeira desbloqueada). Um load é um PLAY NOVO: vence
    /// os pendentes da sessão restaurada e da janela de carga (regra 9 +
    /// §21-44). O contexto de UMA faixa com começo nomeado abre a janela
    /// (§21-44): o resto vem por [`Command::Place`].
    fn load(&mut self, context_uri: String, tracks: Vec<Track>, start: Start) {
        if tracks.is_empty() {
            return; // contexto vazio: nada muda (a fila manual segue)
        }
        self.restoring = None;
        self.loading = None;
        // um load novo não é continuação de estação (o contexto de uma
        // sessão de rádio restaurada é o que traz o autoplay de volta)
        self.queue.set_autoplay(false);
        // (adaptativo) fila nova: nenhuma medida da anterior vale
        self.meter.reset();
        let Some(track) = self.queue.load(context_uri, tracks, start, &self.blocked) else {
            return;
        };
        // r7 §1 etapa 7: o Load chegou à thread do motor.
        crate::latency::span(track.id, "engine_begin");
        // (§21-44) o contexto é só a faixa nomeada: a janela abre —
        // Repeat all não dá a volta nela sozinha (§38-39) e os passos
        // esperam o resto
        if self.queue.is_partial() {
            self.loading = Some(LoadingWindow {
                steps: 0,
                waiting: false,
                pages: Vec::new(),
            });
        }
        self.begin_track(&track);
        self.queue_changed();
    }

    /// Começa a faixa: resolve o manifesto NA HORA (costura `Resolver`)
    /// e abre o anel dela. A resolução falhou? Transitória segura a
    /// faixa (hold resolve de novo); definitiva pula para a próxima.
    fn begin_track(&mut self, track: &Track) {
        self.begin_track_at(track, 0.0, true);
    }

    /// Começa a faixa em `base_secs`, tocando ou PARCADA: uma sessão
    /// restaurada (regra 9) e um alvo decidido durante a carga (§34-44)
    /// nascem pausados — o anel estaciona e a barra mostra a posição; o
    /// `Resume` abre o som. Transitória segura (o hold mantém o pausar:
    /// inacessível NÃO pula — regra 9); definitiva pula.
    ///
    /// O manifesto resolve FORA da thread de comandos (como o
    /// Talune resolve no runtime e consome por `loads_rx`): este método
    /// só ancora o estado e despacha a resolução — Next/Stop/Load que
    /// chegarem antes da resposta invalidam o pendente pelo id, sem
    /// esperar a rede. A resposta volta por [`Msg::ResolveDone`] e vira
    /// corrente em [`Self::adopt_resolved`] (ou segura/pula em
    /// [`Self::on_resolve_failed`]).
    fn begin_track_at(&mut self, track: &Track, base_secs: f64, play: bool) {
        // A pré-carga em voo da MESMA faixa vira a corrente: o trabalho
        // já feito não se perde (gapless); a de outra faixa morre aqui
        // (o `cancel_next_slot` abaixo a enterraria de todo jeito).
        let transferred = match self.pending_preload.take() {
            Some(pending) if pending.track.id == track.id => Some(pending),
            _ => None,
        };
        self.abandon_current();
        self.cancel_next_slot();
        self.position.clear();
        // uma faixa nova: uma exaustão futura pode pedir a rádio de novo
        self.need_autoplay_asked = false;
        // os filtros não carregam a cauda da faixa anterior (sem estalo)
        self.eq_proc.reset();
        self.status = if play {
            Status::Playing
        } else {
            Status::Paused
        };
        if let Some(pending) = transferred {
            // O voo continua valendo, agora como corrente.
            self.pending_current = Some(PendingResolve {
                id: pending.id,
                track: pending.track,
                kind: ResolveKind::Current {
                    base_secs,
                    ever_started: false,
                    attempts: 0,
                },
            });
        } else {
            self.start_current_resolve(track.clone(), base_secs, false, 0);
        }
        if !play {
            // a barra mostra onde a faixa espera (o primeiro PCM troca
            // pela taxa de verdade)
            self.position.set_secs(base_secs);
        }
    }

    /// Despacha a resolução do manifesto da faixa corrente numa thread
    /// própria e ancora a pendência: a thread de comandos segue livre.
    fn start_current_resolve(
        &mut self,
        track: Track,
        base_secs: f64,
        ever_started: bool,
        attempts: u32,
    ) {
        self.next_resolve_id += 1;
        let id = self.next_resolve_id;
        let kind = ResolveKind::Current {
            base_secs,
            ever_started,
            attempts,
        };
        let resolver = Arc::clone(&self.resolver);
        let tx = self.tx.clone();
        let send_track = track.clone();
        thread::spawn(move || {
            let result = resolver.resolve(&send_track);
            // O motor pode ter morrido: a resposta morre com ele.
            let _ = tx.send(Msg::ResolveDone {
                id,
                track: send_track,
                result,
            });
        });
        self.pending_current = Some(PendingResolve { id, track, kind });
    }

    /// Uma resolução em voo terminou: vira corrente ou pré-carga — ou é
    /// ignorada, se um comando (Next/Stop/Load) já invalidou o pendente.
    fn on_resolve_done(&mut self, id: u64, track: Track, result: Result<ManifestSpec, FetchError>) {
        if self
            .pending_current
            .as_ref()
            .is_some_and(|pending| pending.id == id)
        {
            let pending = self.pending_current.take().expect("pendente vigente");
            // r7 §1 etapa 8: o manifesto voltou (fora da thread do motor).
            crate::latency::span(track.id, "engine_resolve");
            let ResolveKind::Current {
                base_secs,
                ever_started,
                attempts,
            } = pending.kind
            else {
                return;
            };
            match result {
                Ok(manifest) => {
                    self.adopt_resolved(track, manifest, base_secs, ever_started, attempts)
                }
                Err(error) => {
                    self.on_resolve_failed(&track, error, base_secs, ever_started, attempts)
                }
            }
            return;
        }
        if self
            .pending_preload
            .as_ref()
            .is_some_and(|pending| pending.id == id)
        {
            self.pending_preload = None;
            // Tentada para este id: repetir o `resolve` a cada bomba
            // seria a enxurrada de 429 — o avanço real resolve de novo.
            self.preload_done = Some(track.id);
            // Sem pré-carga: o avanço real resolve de novo e trata a
            // falha (a mesma política do caminho síncrono antigo).
            let Ok(manifest) = result else {
                return;
            };
            self.adopt_preloaded(track, manifest);
        }
        // Id morto: um comando mais novo já tomou a fila — ignora.
    }

    /// Publica o canal de vídeo da carga que vai nascer: derruba o canal
    /// velho e sobe a geração antes de publicar o novo — a página toma o
    /// canal da geração nova sem esperar a thread velha morrer. HLS cria
    /// receptor + guarda novos (a página toma); o resto limpa o slot (a
    /// página volta para a capa). Devolve o coletor da carga.
    fn begin_video_stream(&mut self, manifest: &ManifestSpec) -> Option<VideoSink> {
        let mut slot = self.video_slot.lock().expect("quadros de vídeo");
        slot.rx = None;
        slot.gate = None;
        slot.generation += 1;
        match manifest {
            ManifestSpec::Video {
                hls_master: Some(_),
                ..
            } => {
                let (sink, rx) = video_channel();
                slot.rx = Some(rx);
                slot.gate = Some(Arc::clone(&sink.gate));
                Some(sink)
            }
            _ => None,
        }
    }

    /// O manifesto da corrente voltou: abre o anel dela. Pausada, a carga
    /// nasce estacionada (só corre no `Resume`); o `play` vale do estado
    /// VIVO — um Pause/Resume no meio da resolução é respeitado.
    fn adopt_resolved(
        &mut self,
        track: Track,
        manifest: ManifestSpec,
        base_secs: f64,
        ever_started: bool,
        attempts: u32,
    ) {
        if self.status == Status::Idle {
            return; // um Stop passou no meio do voo: nada a adotar
        }
        let play = self.status == Status::Playing;
        let sink = self.begin_video_stream(&manifest);
        let shared = spawn_load(&manifest, base_secs, &self.fetch, !play, track.id, sink);
        self.current = Some(Current {
            track,
            manifest,
            shared,
            params: None,
            origin: 0,
            base: 0,
            base_secs,
            written: 0,
            ended: false,
            announce_at_ready: !ever_started,
            ever_started,
            attempts,
            starved: false,
        });
        self.queue_changed();
    }

    /// O manifesto da pré-carga voltou: vira o segundo anel (gapless) se
    /// a mesma faixa ainda for a próxima — senão é descartado.
    fn adopt_preloaded(&mut self, track: Track, manifest: ManifestSpec) {
        if !self.gapless || self.next.is_some() {
            return;
        }
        let current_ok = self
            .current
            .as_ref()
            .is_some_and(|current| current.params.is_some());
        if !current_ok {
            return;
        }
        let wanted = match self.queue.peek(&self.blocked) {
            Advance::Track(track, _) => track,
            Advance::NeedAutoplay => return,
        };
        if wanted.id != track.id {
            return;
        }
        if matches!(
            manifest,
            ManifestSpec::Video {
                hls_master: Some(_),
                ..
            }
        ) {
            return; // o vídeo HLS não pré-carrega: os quadros nascem com
            // a carga corrente (canal único) e a troca resolve de novo
        }
        let shared = spawn_load(&manifest, 0.0, &self.fetch, false, track.id, None);
        self.next = Some(NextSlot::Loading {
            track,
            manifest,
            shared,
        });
    }

    /// A resolução do manifesto falhou: transitória ou expirada segura a
    /// MESMA faixa (o hold resolve de novo no prazo, com manifesto NOVO
    /// quando o link expirou); definitiva pula.
    fn on_resolve_failed(
        &mut self,
        track: &Track,
        error: FetchError,
        base_secs: f64,
        ever_started: bool,
        attempts: u32,
    ) {
        match error {
            // Rede, link expirado e limite de requisições seguram: o hold
            // resolve de novo (a URL nova vem no manifesto novo).
            FetchError::Transient | FetchError::Expired | FetchError::RateLimited(_) => {
                let attempt = attempts + 1;
                // Expirado ou limitado repetidos desistem após o teto:
                // segurar para sempre é a enxurrada de 429 repetidos.
                if attempt > MAX_HOLD_RETRIES
                    && matches!(error, FetchError::Expired | FetchError::RateLimited(_))
                {
                    let reason = match error {
                        FetchError::Expired => "o link do stream segue expirado".to_string(),
                        _ => "o TIDAL segue limitando as requisições".to_string(),
                    };
                    self.give_up_hold(track.id, reason);
                    return;
                }
                // O pedido do servidor vale quando maior que o recuo.
                let espera = match error {
                    FetchError::RateLimited(Some(prazo)) => hold_backoff(attempt).max(prazo),
                    _ => hold_backoff(attempt),
                };
                self.hold = Some(Hold {
                    track: track.clone(),
                    manifest: None,
                    base_secs,
                    attempt,
                    retry_at: self.clock.now() + espera,
                    ever_started,
                });
                // o despertar ANTES do evento: quem vê o `Held` pode
                // adiantar o relógio com a garantia de que o prazo já
                // está registrado
                self.schedule_retry();
                self.emit(Event::Held {
                    id: track.id,
                    attempt,
                });
                // A resposta é assíncrona: o retrato do despacho já
                // saiu sem a corrente — publica o de depois do hold, como
                // o caminho síncrono antigo fazia no fim do `begin`.
                self.queue_changed();
                // o status não muda: a thread espera o prazo no run()
            }
            FetchError::Permanent(reason) => {
                if self.register_skip(track.id, reason) {
                    self.stop_after_skips();
                    return;
                }
                self.advance_play(false);
            }
        }
    }
    /// Cancela a carga corrente, a fronteira pendente e o hold (a saída
    /// fica; a pré-carga é decisão de quem chama). Uma resolução em voo
    /// morre junto: a resposta que chegar depois tem id morto e é
    /// ignorada.
    fn abandon_current(&mut self) {
        if let Some(current) = self.current.take() {
            current.shared.cancel();
        }
        // Sem limpar o canal aqui: o seek publica o novo na mesma tacada
        // e a página retoma pelo disconnect — limpar no meio criaria uma
        // janela onde a bomba da página pararia sem motivo.
        self.pending_current = None;
        self.pending_finished = None;
        self.hold = None;
        // skip manual (Next/Prev), load novo, seek, fim da fila: a faixa
        // que saía cai NA HORA — sem crossfade sobre um salto
        self.outgoing = None;
    }

    /// Cancela a pré-carga (o slot e a resolução em voo, T43): o próximo
    /// mudou — a marca de "já tentada" cai junto.
    fn cancel_next_slot(&mut self) {
        if let Some(slot) = self.next.take() {
            slot.cancel();
        }
        self.pending_preload = None;
        self.preload_done = None;
    }

    /// `Next`: abandona a atual e anda a fila (a linha de cima sai NA
    /// HORA — regra 4; Repeat track não replaya no salto manual — regra
    /// 3). Com o contexto de um load cedo ainda vindo (§21-44), o passo
    /// empilha: quem anda é o contexto, quando chegar — a faixa que
    /// tocava antes NUNCA volta enquanto isso.
    fn next_track(&mut self) {
        if self.status == Status::Idle {
            return;
        }
        if self.step_while_loading(1) {
            return;
        }
        self.abandon_current();
        self.advance_play(false);
    }

    /// (regra 5) O clique numa linha de *Next up*: a fila recua as linhas
    /// acima e a clicada começa AGORA (a intenção de tocar viaja, como
    /// no Next). Pausado, a linha nova nasce pausada — o TIDAL pula em
    /// silêncio. Com o contexto de um load cedo ainda vindo, o clique
    /// espera como um Next (§21-44): o alvo só existe quando o contexto
    /// chega.
    fn skip_to_next_up(&mut self, id: u64, occurrence: usize) {
        if self.status == Status::Idle {
            return;
        }
        // o alvo de uma linha do painel só existe com o contexto já
        // cheio: durante o load cedo (§21-44) o clique espera
        if self.loading.is_some() {
            return;
        }
        let play = self.status != Status::Paused;
        let Some(track) = self.queue.skip_to_next_up(id, occurrence, &self.blocked) else {
            return;
        };
        self.begin_track_at(&track, 0.0, play);
        self.queue_changed();
    }

    /// (regra 5 + History) O clique numa linha do History: a posição do
    /// contexto recua até a faixa e o que vem depois segue no *Next up*.
    /// Como um Prev, de um motor pausado o alvo nasce pausado.
    fn replay_history(&mut self, id: u64, back: usize) {
        if self.status == Status::Idle {
            return;
        }
        if self.loading.is_some() {
            return; // o contexto ainda está vindo (§21-44)
        }
        let play = self.status != Status::Paused;
        let Some(track) = self.queue.replay_history(id, back) else {
            return;
        };
        self.begin_track_at(&track, 0.0, play);
        self.queue_changed();
    }

    /// (§21-44) Next/Previous com o passo JÁ pendente (a faixa carregando
    /// saiu): empilha mais um — quem anda é o contexto, quando chegar.
    fn step_while_loading(&mut self, step: i32) -> bool {
        let Some(window) = self.loading.as_mut() else {
            return false;
        };
        if !window.waiting {
            return false;
        }
        window.steps += step;
        true
    }

    /// (§21-44) A fila não pôde andar (nada depois/antes conhecido) com o
    /// contexto do load cedo ainda vindo: o passo espera por ele — a
    /// faixa carregando sai (silêncio; a anterior NUNCA volta) e quem
    /// toca é o alvo dos passos, quando o contexto chegar.
    fn wait_for_context(&mut self, step: i32) -> bool {
        if self.loading.is_none() {
            return false;
        }
        if let Some(window) = self.loading.as_mut() {
            window.steps += step;
            window.waiting = true;
        }
        self.abandon_current();
        self.close_stream();
        true
    }

    /// Anda a fila e troca para o que vem (Next, fim natural, recusa):
    /// `ended` distingue o fim natural, onde Repeat track replaya. A
    /// intenção de tocar viaja: de um motor PAUSADO o próximo também
    /// nasce pausado (como o TIDAL pula em silêncio). A pré-carga é
    /// adotada quando é a mesma faixa (gapless). Com o contexto do load
    /// cedo ainda vindo, a exaustão vira passo pendente (§21-44), não
    /// rádio.
    fn advance_play(&mut self, ended: bool) {
        let play = self.status != Status::Paused;
        match self.queue.advance(ended, &self.blocked) {
            Advance::Track(track, _origin) => {
                if let Some(slot) = self.take_slot_for(&track) {
                    self.adopt_slot(slot, play);
                } else {
                    self.begin_track_at(&track, 0.0, play);
                }
                self.queue_changed();
            }
            // a exaustão pede a rádio (a resposta pode religar a
            // reprodução) e encerra: a saída é drenada e liberada — a
            // menos que o contexto de um load cedo ainda venha (§21-44)
            Advance::NeedAutoplay => {
                if self.wait_for_context(1) {
                    return;
                }
                self.ask_autoplay();
                self.end_queue();
            }
        }
    }

    /// Pede a rádio do autoplay para a semente — UMA vez por exaustão
    /// (queue.md §76-77): a pré-carga pergunta ANTES do fim para a
    /// estação entrar gapless; sem semente (nada tocou), só encerra.
    fn ask_autoplay(&mut self) {
        if self.need_autoplay_asked {
            return;
        }
        let Some(seed) = self.queue.seed().cloned() else {
            return;
        };
        self.need_autoplay_asked = true;
        self.emit(Event::NeedAutoplay { seed });
    }

    /// Tira a pré-carga quando ela é a faixa que vem; senão a cancela. O
    /// próximo mudou — a marca de "já tentada" cai junto.
    fn take_slot_for(&mut self, track: &Track) -> Option<NextSlot> {
        self.preload_done = None;
        match self.next.take() {
            Some(slot) if slot.track_id() == track.id => Some(slot),
            Some(slot) => {
                slot.cancel();
                None
            }
            None => None,
        }
    }

    /// Adota a pré-carga como faixa corrente (comando manual ou avanço):
    /// sem buscar de novo — pronto toca na hora, carregando segue. De um
    /// motor PAUSADO o anel adotado estaciona: nada soa até o `Resume`.
    fn adopt_slot(&mut self, slot: NextSlot, play: bool) {
        match slot {
            NextSlot::Loading {
                track,
                manifest,
                shared,
            } => {
                if !play {
                    shared.park();
                }
                self.current = Some(Current {
                    track,
                    manifest,
                    shared,
                    params: None,
                    origin: 0,
                    base: 0,
                    base_secs: 0.0,
                    written: 0,
                    ended: false,
                    announce_at_ready: true,
                    ever_started: false,
                    attempts: 0,
                    starved: false,
                });
            }
            NextSlot::Ready {
                track,
                manifest,
                shared,
                params,
            } => {
                if !play {
                    // pausado: o anel adotado espera — o `Started` vem
                    // no Resume, com o primeiro PCM
                    shared.park();
                }
                self.current = Some(Current {
                    track,
                    manifest,
                    shared,
                    params: None,
                    origin: 0,
                    base: 0,
                    base_secs: 0.0,
                    written: 0,
                    ended: false,
                    announce_at_ready: true,
                    ever_started: false,
                    attempts: 0,
                    starved: false,
                });
                if play {
                    self.activate_current(params);
                }
            }
        }
        self.status = if play {
            Status::Playing
        } else {
            Status::Paused
        };
    }

    /// `Prev`: recomeça a atual além de 3 s ouvidos; senão volta uma
    /// (nada antes = recomeça a atual também). Com o contexto do load
    /// cedo ainda vindo (§21-44), o passo empilha — e a intenção de
    /// tocar viaja: de um motor pausado, o alvo nasce pausado.
    fn prev_track(&mut self) {
        if self.step_while_loading(-1) {
            return;
        }
        let position = self.position.position_secs().unwrap_or(0.0);
        if position > PREVIOUS_RESTART_SECS {
            self.seek(0.0);
            return;
        }
        let play = self.status != Status::Paused;
        match self.queue.previous() {
            Some((track, _origin)) => {
                self.begin_track_at(&track, 0.0, play);
                self.queue_changed();
            }
            // nada antes conhecido: Previous espera o contexto (§21-44)
            None if self.wait_for_context(-1) => {}
            None => self.seek(0.0),
        }
    }

    /// Fim da fila (natural ou por skip na última): drena e libera.
    fn end_queue(&mut self) {
        self.flush_pending_finished();
        self.abandon_current();
        self.cancel_next_slot();
        self.close_stream();
        self.status = Status::Idle;
        self.position.clear();
        self.meter.reset();
        self.emit(Event::QueueEnded);
    }

    fn pause(&mut self) {
        if self.status != Status::Playing {
            return;
        }
        // estaciona os carregadores (zero CPU) e drena/libera o dispositivo
        if let Some(current) = &self.current {
            current.shared.park();
        }
        if let Some(slot) = &self.next {
            slot.park();
        }
        if let Some(fade) = &self.outgoing {
            fade.park();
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
        if let Some(slot) = &self.next {
            slot.unpark();
        }
        if let Some(fade) = &self.outgoing {
            fade.unpark();
        }
        if self.output_params.is_some()
            && let Some(output) = self.output.as_mut()
            && let Err(error) = output.resume()
        {
            self.output_failure(error);
            return;
        }
        // a saída pode ter mudado na pausa (placa tomada, reaberta)
        self.offer_volume();
        self.emit(Event::Resumed);
    }

    fn stop(&mut self) {
        if self.status == Status::Idle {
            return;
        }
        self.abandon_current();
        self.cancel_next_slot();
        self.close_stream();
        self.status = Status::Idle;
        self.position.clear();
        // nada pendente sobrevive a um Stop: nem a janela do load cedo,
        // nem a sessão esperando o contexto
        self.loading = None;
        self.restoring = None;
        self.meter.reset();
        self.emit(Event::Stopped);
    }

    /// Seek: recarrega a MESMA faixa no alvo — HttpFile reabre e descarta
    /// na decodificação; Dash começa no segmento certo (via `tfdt`).
    /// Vale para a faixa corrente e para a que está segurada em hold.
    fn seek(&mut self, secs: f64) {
        // A faixa ainda resolve: o alvo entra na pendência e vale
        // quando a resposta chegar (antes o seek corria na hora porque o
        // resolve bloqueava junto).
        if let Some(pending) = self.pending_current.as_mut()
            && let ResolveKind::Current { base_secs, .. } = &mut pending.kind
        {
            let mut target = secs.max(0.0);
            if pending.track.duration_secs > 0 {
                target = target.min(f64::from(pending.track.duration_secs));
            }
            *base_secs = target;
            self.position.clear();
            self.position.set_secs(target);
            return;
        }
        let info = self.current.as_ref().map(|current| {
            (
                current.track.clone(),
                current.manifest.clone(),
                current.ever_started,
                current.params.map(|params| params.sample_rate),
            )
        });
        // Uma faixa segurada cujo manifesto nem resolveu não tem o que
        // recarregar: o retry do hold resolve de novo.
        let info = info.or_else(|| {
            self.hold.as_ref().and_then(|hold| {
                hold.manifest
                    .clone()
                    .map(|manifest| (hold.track.clone(), manifest, hold.ever_started, None))
            })
        });
        let Some((track, manifest, ever_started, rate)) = info else {
            return;
        };
        let mut target = secs.max(0.0);
        if track.duration_secs > 0 {
            target = target.min(f64::from(track.duration_secs));
        }
        self.abandon_current();
        self.position.clear();
        match rate {
            Some(rate) => {
                // mesma faixa: a posição já mostra o alvo
                self.position
                    .set((target * f64::from(rate)).round() as u64, rate);
            }
            // sem taxa ainda (a carga nasce parada de uma sessão
            // restaurada, ou ainda abre): a barra mostra o alvo
            None => self.position.set_secs(target),
        }
        let parked = self.status == Status::Paused;
        let sink = self.begin_video_stream(&manifest);
        let shared = spawn_load(&manifest, target, &self.fetch, parked, track.id, sink);
        self.current = Some(Current {
            track,
            manifest,
            shared,
            params: None,
            origin: 0,
            base: 0,
            base_secs: target,
            written: 0,
            ended: false,
            announce_at_ready: !ever_started,
            ever_started,
            attempts: 0,
            starved: false,
        });
        // o status não muda: tocando segue tocando, pausado segue pausado
    }

    /// Uma volta da bomba: observa as cargas, avança o ouvido, escreve.
    fn pump(&mut self) {
        self.observe_loads();
        self.observe_next();
        self.advance_heard();
        if self.status != Status::Playing {
            return;
        }
        self.maybe_crossfade();
        let wrote = self.write_chunk();
        if !wrote {
            thread::sleep(STARVED_WAIT);
        }
        self.maybe_preload();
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

    /// Transições da pré-carga.
    fn observe_next(&mut self) {
        let phase = match self.next.as_ref() {
            Some(slot) => slot.shared().phase(),
            None => return,
        };
        match phase {
            LoadPhase::Opening => {}
            LoadPhase::Streaming(params) => self.promote_next(params),
            LoadPhase::Ended => {
                if let Some(params) = self.next.as_ref().and_then(|slot| slot.shared().params()) {
                    self.promote_next(params);
                }
            }
            LoadPhase::Failed(error) => self.on_next_failed(error),
        }
    }

    /// Pré-carga com o primeiro PCM: vira `Ready`.
    fn promote_next(&mut self, params: StreamParams) {
        // Um slot já pronto FICA como está: o `Streaming` continua
        // chegando a cada pump, e um `take` cego o derrubaria — a
        // pré-carga recomeçaria a cada volta (e a prontidão piscaria).
        if let Some(NextSlot::Loading {
            track,
            manifest,
            shared,
        }) = self.next.as_mut()
        {
            let ready = NextSlot::Ready {
                track: track.clone(),
                manifest: manifest.clone(),
                shared: Arc::clone(shared),
                params,
            };
            self.next = Some(ready);
        }
    }

    /// A pré-carga morreu: transitória, expirada ou limitada é solta na
    /// hora (o avanço real trata, com teto); definitiva consome a linha
    /// dela (regra 3) e a seguinte é pré-carregada no lugar.
    fn on_next_failed(&mut self, error: LoadError) {
        let Some(slot) = self.next.take() else {
            return;
        };
        match error {
            // Solta sem evento: o avanço real resolve de novo (o expirado
            // busca manifesto novo; o transitório e o limitado retentam).
            LoadError::Transient(_) | LoadError::Expired(_) | LoadError::RateLimited(..) => {}
            LoadError::Permanent(reason) => {
                let id = slot.track_id();
                if self.register_skip(id, reason) {
                    self.stop_after_skips();
                    return;
                }
                self.queue.skip_upcoming(id);
                self.queue_changed();
                self.maybe_preload();
            }
        }
    }

    /// Faltando ≤ 30 s para o fim, pré-carrega o que a fila diz que vem
    /// num segundo anel (gapless). O despacho sai num ponto só, uma vez
    /// por faixa, e chama o aquecedor da capa da próxima junto.
    ///
    /// O manifesto da pré-carga também resolve fora da thread de
    /// comandos: despacha numa thread própria e instala o anel em
    /// [`Self::adopt_preloaded`] quando a resposta volta — a bomba nunca
    /// bloqueia na rede no meio da faixa.
    fn maybe_preload(&mut self) {
        // gapless desligado: nada de segundo anel (a próxima faixa só
        // resolve quando a atual termina, com uma pausa entre elas).
        if !self.gapless {
            return;
        }
        if self.next.is_some() || self.pending_preload.is_some() {
            return;
        }
        let Some(current) = self.current.as_ref() else {
            return;
        };
        let Some(params) = current.params else {
            return;
        };
        let duration = f64::from(current.track.duration_secs);
        if duration <= 0.0 {
            return;
        }
        let position = current.base
            + self
                .output
                .as_ref()
                .map(|output| output.played_frames())
                .unwrap_or(0)
                .saturating_sub(current.origin);
        let position_secs = position as f64 / f64::from(params.sample_rate);
        if duration - position_secs > PRELOAD_REMAINING_SECS {
            return;
        }
        let track = match self.queue.peek(&self.blocked) {
            Advance::Track(track, _) => track,
            Advance::NeedAutoplay => {
                // (§21-44) o contexto de um load cedo ainda vem: a
                // exaustão não pede rádio — o `Place` resolve
                if self.loading.is_some() {
                    return;
                }
                // a exaustão pede a rádio ANTES do fim: a resposta
                // (ContinueWith) entra na ordem e o fim natural pega a
                // primeira da estação — gapless (queue.md §76-77)
                self.ask_autoplay();
                return;
            }
        };
        // Já tentada para este id (HLS recusado, falha, ou id que não
        // era mais o próximo): não despacha de novo — o avanço real
        // resolve quando chegar a vez.
        if self.preload_done == Some(track.id) {
            return;
        }
        // Vídeo HLS nunca pré-carrega (os quadros nascem com a carga
        // corrente): marca como tentada e deixa o avanço real resolver.
        if self.resolver.is_video(&track) {
            self.preload_done = Some(track.id);
            return;
        }
        // Despacha a resolução e instala o anel na volta: sem
        // pré-carga agora, o avanço real resolve e trata a falha.
        self.next_resolve_id += 1;
        let id = self.next_resolve_id;
        let resolver = Arc::clone(&self.resolver);
        let tx = self.tx.clone();
        let send_track = track.clone();
        thread::spawn(move || {
            let result = resolver.resolve(&send_track);
            // O motor pode ter morrido: a resposta morre com ele.
            let _ = tx.send(Msg::ResolveDone {
                id,
                track: send_track,
                result,
            });
        });
        let warmed = track.id;
        self.pending_preload = Some(PendingResolve {
            id,
            track,
            kind: ResolveKind::Preload,
        });
        // O gatilho do prefetch também aquece a capa da próxima (sem o
        // cache, não faz nada).
        self.cover_warmer.warm(warmed);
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
        let id = current.track.id;
        let base = (current.base_secs.max(0.0) * f64::from(params.sample_rate)).round() as u64;
        let announce = current.announce_at_ready;
        if let Some(current) = self.current.as_mut() {
            current.params = Some(params);
            current.base = base;
            current.ever_started = true;
            current.announce_at_ready = false;
            // A recarga voltou a produzir PCM: os soluços antigos não
            // contam para o teto do próximo hold.
            current.attempts = 0;
        }
        if !self.ensure_output(params) {
            return; // a saída falhou: o handler já recolheu o estado
        }
        // r7 §1 etapas 12-13: a saída abriu e o fluxo começou.
        crate::latency::span(id, "output_open_start");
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
                None => {
                    self.emit(Event::Started { id, params });
                    // r7 §1 etapa 15: o Started saiu para a UI.
                    crate::latency::span(id, "started");
                }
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

    /// (adaptativo) A direção para a PRÓXIMA faixa a partir da saúde da
    /// corrente: a busca inteira (bytes/tempo), o que a faixa precisa
    /// (bytes codificados ÷ duração) e o stall do anel. `None` = nada a
    /// mudar (ou amostra pequena/curta demais).
    fn measure_quality(&mut self) -> Option<(u64, SuggestedQuality)> {
        let current = self.current.as_ref()?;
        let duration = u64::from(current.track.duration_secs);
        let stat = current.shared.fetch_stat();
        let required = if duration > 0 && stat.bytes > 0 {
            stat.bytes.saturating_mul(8) / duration
        } else {
            0
        };
        let window = Window {
            bytes: stat.bytes,
            micros: stat.micros,
            // o arquivo inteiro veio: a taxa da faixa é a amostra
            finished: stat.complete,
            stalled: current.starved,
        };
        self.meter.begin(required);
        self.meter
            .observe(window)
            .map(|direction| (current.track.id, direction))
    }

    /// O anel da faixa corrente esvaziou e a carga acabou: troca de faixa
    /// (gapless quando a pré-carga da MESMA faixa está pronta), avança
    /// ou encerra a fila. Fim natural: `advance(true)` — Repeat track
    /// replaya a mesma (regra 3).
    fn on_ring_drained(&mut self) {
        // (adaptativo) a faixa terminou: a sugestão vale para a PRÓXIMA,
        // nunca para esta. Uma pré-carga já resolvida no degrau antigo é
        // descartada — a resolução nova (o `begin_track` do avanço) usa a
        // direção que o app acabou de aplicar.
        if let Some((track_id, direction)) = self.measure_quality() {
            // o app move o degrau da PRÓXIMA resolução; se ele mudou de
            // verdade, uma pré-carga no degrau antigo não serve.
            if self.resolver.apply_quality(direction) {
                self.cancel_next_slot();
            }
            self.emit(Event::QualitySuggestion {
                track_id,
                direction,
            });
        }
        let Some(current) = self.current.as_ref() else {
            return;
        };
        // a corrente acabou (a que entrou num crossfade também): a antiga
        // que ainda estivesse por baixo não pertence mais a esta junção
        self.outgoing = None;
        let (cur_id, cur_params) = (current.track.id, current.params);
        let at_heard = current.origin + current.written;
        let pending = PendingFinish {
            id: cur_id,
            at_heard,
            start_next: None,
            queue_ends: false,
            prev_origin: current.origin,
            prev_base: current.base,
            prev_rate: current.params.map(|params| params.sample_rate).unwrap_or(1),
        };

        match self.queue.advance(true, &self.blocked) {
            Advance::Track(track, _) => match self.take_slot_for(&track) {
                Some(NextSlot::Ready {
                    track,
                    manifest,
                    shared,
                    params,
                }) => {
                    if cur_params == Some(params) {
                        // gapless: a mesma saída segue noutro anel;
                        // Finished e Started disparam na fronteira ouvida
                        self.pending_finished = Some(PendingFinish {
                            start_next: Some((track.id, params)),
                            ..pending
                        });
                        self.install_ready(track, manifest, shared, params, at_heard);
                    } else {
                        // params diferentes: drena (a atual é ouvida até
                        // o fim), reabre no formato novo e recomeça a contagem
                        self.close_stream();
                        self.emit(Event::Finished { id: cur_id });
                        if !self.ensure_output(params) {
                            return;
                        }
                        let origin = self.install_played + self.enqueued;
                        let id = track.id;
                        self.install_ready(track, manifest, shared, params, origin);
                        self.emit(Event::Started { id, params });
                    }
                    self.queue_changed();
                }
                Some(slot) => {
                    // pré-carga ainda carregando: adota como corrente (o
                    // anel dela já está enchendo); o Started vem na
                    // fronteira ou depois dela
                    self.pending_finished = Some(pending);
                    self.adopt_slot(slot, true);
                    self.queue_changed();
                }
                None => {
                    self.begin_track(&track);
                    self.pending_finished = Some(pending);
                    self.queue_changed();
                }
            },
            Advance::NeedAutoplay => {
                self.cancel_next_slot();
                if self.loading.is_some() {
                    // (§21-44) o resto do contexto ainda vem: o fim da
                    // faixa carregando espera por ele — o +1 aplica como
                    // passo quando chegar; sem rádio, sem encerrar, e o
                    // `Finished` dela dispara na fronteira ouvida
                    if let Some(window) = self.loading.as_mut() {
                        window.steps += 1;
                        window.waiting = true;
                    }
                    self.pending_finished = Some(pending);
                    self.current = None;
                    return;
                }
                // o pedido da rádio vem ANTES de largar a faixa: a
                // semente ainda é a última alcançada
                self.ask_autoplay();
                // fim da fila: quando ouvir tudo, libera
                self.pending_finished = Some(PendingFinish {
                    queue_ends: true,
                    ..pending
                });
                self.current = None;
            }
        }
    }

    /// (crossfade) A faixa corrente está a ≤ crossfade
    /// do fim natural dela: a PRÓXIMA pré-carga (pronta, nos MESMOS
    /// params) vira a tocando AGORA e a antiga fica no `outgoing`, no anel
    /// DELA — o decodificador da antiga continua enchendo esse anel até o
    /// fim natural, e o fade o puxa no ritmo do som. O fade dura o que
    /// resta da antiga (≤ crossfade; ≥ 50 ms). Bit-perfect (volume 1.0)
    /// não mistura: misturar duas faixas altera as duas. Com volume de
    /// hardware o `software_volume` é 1.0 e o fade é pulado de propósito
    /// (amostras intactas) — o app conta "crossfade indisponível no volume
    /// de hardware" no status em vez de sugerir uma mistura.
    fn maybe_crossfade(&mut self) {
        if self.outgoing.is_some() || self.crossfade_ms == 0 {
            return;
        }
        if self.pending_finished.is_some() {
            // a fronteira de uma troca anterior ainda não foi ouvida: os
            // eventos daquela junção vêm primeiro (e ela cai em ≤ 150 ms)
            return;
        }
        if (self.software_volume() - 1.0).abs() <= f32::EPSILON {
            return; // bit-perfect
        }
        let Some(NextSlot::Ready {
            track: next_track,
            params: next_params,
            ..
        }) = self.next.as_ref()
        else {
            return; // sem a próxima PRONTA: gapless seco
        };
        let (next_track, next_params) = (next_track.clone(), *next_params);
        let Some(current) = self.current.as_ref() else {
            return;
        };
        let Some(params) = current.params else {
            return;
        };
        if params != next_params {
            return; // outra taxa: o fim natural junta gapless seco
        }
        if next_track.id == current.track.id {
            // a mesma faixa de novo (Repeat track/contexto repetido): o
            // anel dela ainda guarda o começo — misturar repetiria o início
            return;
        }
        let Advance::Track(peeked, _) = self.queue.peek(&self.blocked) else {
            return;
        };
        if peeked.id != next_track.id {
            return; // a pré-carga não é mais a que a fila dá
        }
        let rate = u64::from(params.sample_rate);
        let position = current.base + current.written;
        let remaining = match current.shared.total_frames() {
            // a faixa inteira decodificada: o que resta dela é exato
            Some(total) => total.saturating_sub(position),
            // ainda decodificando: a duração do manifesto
            None => u64::from(current.track.duration_secs)
                .saturating_mul(rate)
                .saturating_sub(position),
        };
        let cap = u64::from(self.crossfade_ms) * rate / 1000;
        let floor = (MIN_CROSSFADE_MS / 1000.0 * rate as f64).round() as u64;
        if remaining > cap || remaining < floor {
            return;
        }
        // A troca: a nova é a tocando; a antiga continua no anel dela.
        let (old_id, old_shared, origin) = {
            let current = self.current.as_ref().expect("a corrente");
            (
                current.track.id,
                Arc::clone(&current.shared),
                current.origin + current.written,
            )
        };
        // (adaptativo) a antiga termina aqui no fade: mede para a faixa
        // depois desta (a pré-carga já engatada mantém o degrau dela — o
        // crossfade é a exceção documentada de "só entre faixas").
        if let Some((track_id, direction)) = self.measure_quality() {
            self.resolver.apply_quality(direction);
            self.emit(Event::QualitySuggestion {
                track_id,
                direction,
            });
        }
        let Advance::Track(track, _) = self.queue.advance(true, &self.blocked) else {
            return;
        };
        let Some(NextSlot::Ready {
            track: loaded,
            manifest,
            shared,
            params: loaded_params,
        }) = self.take_slot_for(&track)
        else {
            return;
        };
        self.outgoing = Some(crate::crossfade::Crossfade::new(
            old_shared,
            params,
            self.software_volume(),
            remaining as usize,
        ));
        self.install_ready(loaded, manifest, shared, loaded_params, origin);
        self.emit(Event::Finished { id: old_id });
        self.emit(Event::Started {
            id: next_track.id,
            params,
        });
        self.queue_changed();
    }

    /// Instala um anel já pronto como faixa corrente (troca gapless).
    fn install_ready(
        &mut self,
        track: Track,
        manifest: ManifestSpec,
        shared: Arc<LoadShared>,
        params: StreamParams,
        origin: u64,
    ) {
        // A pré-carga nunca é HLS (o `adopt_preloaded` pula): o canal
        // que vale é o publicado no `begin_video_stream` de cada carga.
        self.current = Some(Current {
            track,
            manifest,
            shared,
            params: Some(params),
            origin,
            base: 0,
            base_secs: 0.0,
            written: 0,
            ended: false,
            announce_at_ready: false,
            ever_started: true,
            attempts: 0,
            starved: false,
        });
    }

    /// A carga corrente morreu: transitória segura a MESMA faixa com
    /// backoff (o manifesto guardado vale de novo); expirada segura SEM
    /// o manifesto (o retry resolve de novo — a URL velha não vale mais);
    /// definitiva pula para a próxima.
    fn on_load_failed(&mut self, error: LoadError) {
        let Some(current) = self.current.take() else {
            return;
        };
        let Current {
            track,
            manifest,
            ever_started,
            base_secs,
            attempts,
            written,
            ..
        } = current;
        // A recarga voltou a produzir PCM audível: os soluços antigos
        // não contam para o teto do próximo hold (vale o que chegou à
        // saída, não a abertura — observar a fase tem corrida com a
        // falha rápida).
        let attempts = if written > 0 { 0 } else { attempts };
        match error {
            LoadError::Transient(_) => {
                // segura: retenta de onde foi ouvido, 2 s dobrando (teto 15 s)
                let attempt = attempts + 1;
                let heard = self.position.position_secs().unwrap_or(base_secs.max(0.0));
                let id = track.id;
                self.hold = Some(Hold {
                    track,
                    manifest: Some(manifest),
                    base_secs: heard,
                    attempt,
                    retry_at: self.clock.now() + hold_backoff(attempt),
                    ever_started,
                });
                // o despertar antes do evento (ver on_resolve_failed)
                self.schedule_retry();
                self.emit(Event::Held { id, attempt });
                // o status não muda: a thread espera o prazo no run()
            }
            // O link do stream expirou: o manifesto guardado não
            // vale mais — o hold volta SEM ele para o retry resolver de
            // novo (manifesto novo, URL nova).
            LoadError::Expired(_) => {
                let attempt = attempts + 1;
                // Expirado repetido desiste após o teto, como na
                // resolução (ver `on_resolve_failed`).
                if attempt > MAX_HOLD_RETRIES {
                    self.give_up_hold(track.id, "o link do stream segue expirado".to_string());
                    return;
                }
                let heard = self.position.position_secs().unwrap_or(base_secs.max(0.0));
                let id = track.id;
                self.hold = Some(Hold {
                    track,
                    manifest: None,
                    base_secs: heard,
                    attempt,
                    retry_at: self.clock.now() + hold_backoff(attempt),
                    ever_started,
                });
                // o despertar antes do evento (ver on_resolve_failed)
                self.schedule_retry();
                self.emit(Event::Held { id, attempt });
                // o status não muda: a thread espera o prazo no run()
            }
            // O TIDAL está limitando: o manifesto vale (só o ritmo
            // aperta), então o hold volta COM ele — com o mesmo teto
            // do expirado e honrando o `Retry-After` do servidor.
            LoadError::RateLimited(prazo, _) => {
                let attempt = attempts + 1;
                if attempt > MAX_HOLD_RETRIES {
                    self.give_up_hold(
                        track.id,
                        "o TIDAL segue limitando as requisições".to_string(),
                    );
                    return;
                }
                let espera = hold_backoff(attempt).max(prazo.unwrap_or(Duration::ZERO));
                let heard = self.position.position_secs().unwrap_or(base_secs.max(0.0));
                let id = track.id;
                self.hold = Some(Hold {
                    track,
                    manifest: Some(manifest),
                    base_secs: heard,
                    attempt,
                    retry_at: self.clock.now() + espera,
                    ever_started,
                });
                // o despertar antes do evento (ver on_resolve_failed)
                self.schedule_retry();
                self.emit(Event::Held { id, attempt });
                // o status não muda: a thread espera o prazo no run()
            }
            LoadError::Permanent(reason) => {
                if self.register_skip(track.id, reason) {
                    self.stop_after_skips();
                    return;
                }
                self.advance_play(false);
            }
        }
    }

    /// O prazo do hold chegou: recarrega a mesma faixa na posição ouvida.
    /// Com manifesto guardado, reabre direto; sem ele (nem resolveu, ou
    /// expirou), resolve de novo — fora da thread de comandos, com
    /// a resposta voltando por [`Msg::ResolveDone`].
    fn retry_hold(&mut self) {
        let Some(hold) = self.hold.take() else {
            return;
        };
        let Hold {
            track,
            manifest: held,
            base_secs,
            attempt,
            retry_at: _,
            ever_started,
        } = hold;
        let Some(manifest) = held else {
            self.start_current_resolve(track, base_secs, ever_started, attempt);
            return;
        };
        let hold_id = track.id;
        let parked = self.status == Status::Paused;
        let sink = self.begin_video_stream(&manifest);
        let shared = spawn_load(&manifest, base_secs, &self.fetch, parked, hold_id, sink);
        self.current = Some(Current {
            track,
            manifest,
            shared,
            params: None,
            origin: 0,
            base: 0,
            base_secs,
            written: 0,
            ended: false,
            announce_at_ready: !ever_started,
            ever_started,
            attempts: attempt,
            starved: false,
        });
        // o status permanece: tocando segue tocando, pausado espera o Resume
    }

    /// Pede ao relógio um despertar no prazo do hold.
    fn schedule_retry(&mut self) {
        let Some(hold) = &self.hold else {
            return;
        };
        let at = hold.retry_at;
        let tx = self.tx.clone();
        self.clock.schedule_wake(
            at,
            Box::new(move || {
                let _ = tx.send(Msg::Tick);
            }),
        );
    }

    /// O hold esgotou o teto para a faixa: o aviso (`Skipped` com o
    /// motivo) pula para a próxima — e a política de recusas em série
    /// vale (5 pulos seguidos param a reprodução).
    fn give_up_hold(&mut self, id: u64, reason: String) {
        if self.register_skip(id, reason) {
            self.stop_after_skips();
        } else {
            self.advance_play(false);
        }
    }

    /// Registra uma recusa definitiva; `true` quando a série manda parar.
    fn register_skip(&mut self, id: u64, reason: String) -> bool {
        self.emit(Event::Skipped { id, reason });
        self.consecutive_skips += 1;
        self.consecutive_skips >= MAX_CONSECUTIVE_SKIPS
    }

    /// Recusas em série: para a reprodução (porta o MAX_FAILURES).
    fn stop_after_skips(&mut self) {
        self.abandon_current();
        self.cancel_next_slot();
        self.close_stream();
        self.status = Status::Idle;
        self.position.clear();
        self.emit(Event::Stopped);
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
            } else if self
                .current
                .as_ref()
                .is_some_and(|current| current.written > 0)
            {
                // o anel secou NO MEIO da faixa com a carga devendo: stall
                // para o medidor (baixar a próxima, nunca esta)
                if let Some(current) = self.current.as_mut() {
                    current.starved = true;
                }
            }
            return false;
        }
        self.scratch.truncate(took);
        // volume no caminho anel→saída (1.0 é passthrough bit-perfect)
        let volume = self.software_volume();
        if (volume - 1.0).abs() > f32::EPSILON {
            apply_volume(&mut self.scratch, params.format, volume);
        }
        // crossfade: a faixa que saía por baixo, em potência igual (o
        // `outgoing` só existe depois do fim natural dela começar)
        if let Some(fade) = self.outgoing.as_mut() {
            fade.mix(&mut self.scratch);
            if fade.finished() {
                self.outgoing = None; // o Drop cancela a decodificação dela
            }
        }
        // EQ (F7/T2) + limiter (`catch_overs`): anel → volume → crossfade →
        // EQ → limiter → saída. O EQ só entra ATIVO (flat ou desligado nem
        // decodifica: passthrough bit-exato, sem math nem cópia); ativo, o
        // limiter sempre roda junto — qualquer boost que passe do fundo de
        // escala é segurado, o teto continua valendo. O normalizar volume
        // dos Ajustes prende o limiter em toda faixa (sem metadados de
        // loudness no pipeline, só o teto de pico é segurado). O estado do
        // look-ahead (e o dos filtros) atravessa os blocos: um por bloco
        // cortaria 8 ms em cada um.
        let eq_on = self.eq.is_active();
        if eq_on {
            self.eq_proc.set_sample_rate(f64::from(params.sample_rate));
        }
        if self.normalize
            || eq_on
            || limiter_needed(self.crossfade_ms, volume, self.outgoing.is_some())
        {
            let limiter = match self.limiter.as_mut() {
                Some(limiter) if self.limiter_params == Some(params) => limiter,
                _ => {
                    self.limiter_params = Some(params);
                    self.limiter
                        .insert(Limiter::new(f64::from(params.sample_rate)))
                }
            };
            let mut samples = decode_samples(&self.scratch, params.format);
            if eq_on {
                self.eq_proc.process_in_place(&mut samples);
            }
            limiter.catch_overs(&mut samples, 1.0);
            encode_samples(&mut self.scratch, params.format, &samples);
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
                    // r7 §1 etapa 14: o primeiro bloco chegou à saída.
                    if current.written == 0 {
                        crate::latency::span(current.track.id, "first_write");
                    }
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
            // antes do primeiro bloco: ele já sai no ganho certo
            self.offer_volume();
        }
        true
    }

    /// Oferece o volume ao dispositivo do fluxo aberto; sem fluxo, nada muda
    /// (a abertura seguinte oferece de novo).
    fn offer_volume(&mut self) {
        if self.output_params.is_some()
            && let Some(output) = self.output.as_mut()
        {
            self.hardware_volume = output.set_volume(f64::from(self.volume));
        }
    }

    /// O ganho que cabe às amostras: nenhum quando o dispositivo cuida dele.
    fn software_volume(&self) -> f32 {
        if self.hardware_volume {
            1.0
        } else {
            self.volume
        }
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
        // o look-ahead ainda segura os últimos ~8 ms da faixa: vão para a
        // saída ANTES de fechar (nada se perde na troca de taxa nem no fim)
        self.drain_limiter();
        if let Some(output) = self.output.as_mut() {
            let _ = output.stop();
        }
        self.output_params = None;
        self.hardware_volume = false;
        self.limiter = None;
        self.limiter_params = None;
    }

    /// Escreve na saída os frames que o look-ahead do limitador ainda
    /// segurava (no ganho corrente), para o fechamento não cortar o fim.
    fn drain_limiter(&mut self) {
        let (Some(limiter), Some(params), Some(output)) = (
            self.limiter.as_mut(),
            self.limiter_params,
            self.output.as_mut(),
        ) else {
            return;
        };
        let samples = limiter.drain();
        if samples.is_empty() {
            return;
        }
        let mut bytes = vec![0u8; samples.len() * params.format.bytes_per_sample()];
        encode_samples(&mut bytes, params.format, &samples);
        // `encode_samples` escreve em chunks do formato; o buffer tem o
        // tamanho certinho (2 canais)
        let buffer = PcmBuffer {
            params,
            bytes: std::mem::take(&mut bytes),
        };
        if output.write(&buffer).is_ok() {
            let frames = (buffer.bytes.len() / params.frame_size()) as u64;
            self.enqueued += frames;
            if let Some(current) = self.current.as_mut() {
                current.written += frames;
            }
        }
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

/// Fundo de escala do formato (o divisor que normaliza para ±1): a
/// entrada do limitador, que trabalha como a referência, em [-1, 1].
fn full_scale(format: PcmFormat) -> f64 {
    match format {
        PcmFormat::S16Le => 32_768.0,
        PcmFormat::S32Le => 2_147_483_648.0,
    }
}

/// Amostras PCM little-endian normalizadas para [-1, 1] (a escala do
/// limitador da referência) — divisão por potência de dois, exata.
fn decode_samples(bytes: &[u8], format: PcmFormat) -> Vec<f64> {
    let scale = full_scale(format);
    match format {
        PcmFormat::S16Le => bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|chunk| f64::from(i16::from_le_bytes(*chunk)) / scale)
            .collect(),
        PcmFormat::S32Le => bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|chunk| f64::from(i32::from_le_bytes(*chunk)) / scale)
            .collect(),
    }
}

/// De volta ao PCM, arredondando e segurando no fundo de escala do formato
/// (a volta é exata para o que não foi limitado).
fn encode_samples(bytes: &mut [u8], format: PcmFormat, samples: &[f64]) {
    let scale = full_scale(format);
    match format {
        PcmFormat::S16Le => {
            for (chunk, sample) in bytes.as_chunks_mut::<2>().0.iter_mut().zip(samples) {
                let value = (sample * scale)
                    .round()
                    .clamp(f64::from(i16::MIN), f64::from(i16::MAX))
                    as i16;
                chunk.copy_from_slice(&value.to_le_bytes());
            }
        }
        PcmFormat::S32Le => {
            for (chunk, sample) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(samples) {
                let value = (sample * scale)
                    .round()
                    .clamp(f64::from(i32::MIN), f64::from(i32::MAX))
                    as i32;
                chunk.copy_from_slice(&value.to_le_bytes());
            }
        }
    }
}

/// (§21-44) Onde `steps` a partir de `from` cai, agora que o contexto é
/// conhecido: um para frente por Next (a fila manual primeiro — regra
/// 3), um para trás por Previous (o que não há fica: para na borda).
/// `None` quando os passos saem pelo fim (a fila pede autoplay).
fn step_from(queue: &mut Queue, blocked: &BlockedSet, from: &Track, steps: i32) -> Option<Track> {
    let mut track = from.clone();
    for _ in 0..steps.max(0) {
        match queue.advance(false, blocked) {
            Advance::Track(next, _) => track = next,
            Advance::NeedAutoplay => return None,
        }
    }
    for _ in 0..(-steps).max(0) {
        match queue.previous() {
            Some((previous, _)) => track = previous,
            None => break,
        }
    }
    Some(track)
}

/// Backoff do hold: 2 s dobrando a cada tentativa, teto 15 s.
fn hold_backoff(attempt: u32) -> Duration {
    let shift = attempt.saturating_sub(1).min(3);
    HOLD_BACKOFF_BASE
        .saturating_mul(1_u32 << shift)
        .min(HOLD_BACKOFF_MAX)
}

#[cfg(test)]
#[path = "player_tests.rs"]
mod tests;
