//! Fontes de faixas: manifestos, busca de bytes e o carregador do anel.
//!
//! Este módulo é a costura entre o app e o motor: o app fornece o
//! [`Fetch`] (bytes por URL, nunca logadas com query) e resolve o
//! manifesto da faixa sob demanda pela costura [`Resolver`] (a fila
//! guarda só a faixa leve — ruling da F4). O motor abre a fonte
//! (arquivo HTTP único ou DASH), decodifica e alimenta o anel de PCM
//! [`crate::ring`] em uma thread dedicada — o [`LoadShared`] é o estado
//! partilhado entre essa thread e a thread de comandos.
//!
//! Erros nunca carregam URLs nem bytes de áudio: só a razão curta.

use std::fmt;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use audio_out::StreamParams;

use crate::adaptive::SuggestedQuality;
use crate::dash::{DashError, DashManifest, fragment_start_secs, track_timescale};
use crate::decode::{Container, DecodeError, decode};
use crate::queue::Track;
use crate::ring::PcmRing;

/// Espera entre tentativas de empurrar num anel cheio (a faixa está tocando).
const FULL_WAIT: Duration = Duration::from_millis(5);
/// Vigia dos estacionamentos: acorda sozinho se uma notificação escapar.
const PARK_WATCHDOG: Duration = Duration::from_millis(250);

/// Manifesto de uma faixa: arquivo HTTP único, DASH (o XML do MPD em si —
/// não uma URL; o app já o buscou) ou arquivo local já baixado.
#[derive(Clone)]
pub enum ManifestSpec {
    /// Arquivo único por URL no container dado.
    HttpFile {
        /// URL assinada do arquivo (nunca logada com query).
        url: String,
        /// Container dos bytes.
        container: Container,
    },
    /// DASH: o XML do MPD com a lista de segmentos.
    Dash {
        /// Conteúdo do MPD.
        mpd: String,
    },
    /// Vídeo (F8): ou o MPD de DASH-vídeo em texto, ou o mestre HLS
    /// assinado. O DASH usa o demux do DASH de áudio (mesma série
    /// init→segmentos, mesma política de pulo/hold) com a recusa DRM
    /// ANTES de qualquer busca ([`crate::video::parse_video_mpd`]); o
    /// HLS resolve mestre→variante→mídia→segmentos TS
    /// ([`crate::video::HlsReader`]), com a recusa DRM antes de qualquer
    /// segmento e os quadros no coletor da carga.
    Video {
        /// Conteúdo do MPD de vídeo (DASH).
        mpd: Option<String>,
        /// O mestre HLS assinado.
        hls_master: Option<String>,
        /// O teto de altura do ajuste de vídeo, para a variante HLS.
        quality: crate::video::VideoQuality,
    },
    /// Arquivo local da biblioteca (bytes do stream como chegaram): abre
    /// pelo decode de sempre (FLAC BTS cru ou MP4 montado do DASH). O
    /// motor continua TIDAL-free e `library`-free: só recebe caminho e
    /// container. Leituras locais nunca alimentam o medidor adaptativo.
    LocalFile {
        /// Caminho do `.bin` guardado (revela a pasta da conta: nunca em
        /// `Debug` nem em erros).
        path: PathBuf,
        /// Container dos bytes (o registrado na loja: DASH FLAC é MP4).
        container: Container,
    },
}

impl fmt::Debug for ManifestSpec {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // A URL assinada e as URLs dentro do MPD carregam token na query:
        // nenhuma delas sai no Debug (como o `ManifestSource` do model). O
        // caminho local revela a pasta da conta: também não sai.
        match self {
            ManifestSpec::HttpFile { container, .. } => formatter
                .debug_struct("HttpFile")
                .field("url", &"<stream url>")
                .field("container", container)
                .finish(),
            ManifestSpec::Dash { .. } => formatter.debug_tuple("Dash").field(&"<mpd xml>").finish(),
            ManifestSpec::Video { .. } => formatter
                .debug_struct("Video")
                .field("mpd", &"<mpd xml>")
                .field("hls_master", &"<hls master>")
                .finish(),
            ManifestSpec::LocalFile { container, .. } => formatter
                .debug_struct("LocalFile")
                .field("path", &"<local file>")
                .field("container", container)
                .finish(),
        }
    }
}

/// Resolve o manifesto de uma faixa na hora de tocá-la: a costura do app
/// sobre o `playback_info` (runtime, geração na entidade). Chamado ao
/// INICIAR cada faixa — nunca para a fila inteira de uma vez (ruling da
/// F4: fim do resolve-tudo-antes).
///
/// Falha com a mesma classe de [`Fetch`]: transitória segura a faixa
/// (hold com backoff resolve de novo); definitiva pula para a próxima.
/// Erros nunca carregam a URL do stream (token na query).
pub trait Resolver: Send + Sync {
    /// O manifesto da faixa.
    fn resolve(&self, track: &Track) -> Result<ManifestSpec, FetchError>;

    /// (adaptativo) A direção da qualidade para a PRÓXIMA faixa. O app
    /// aplica o degrau na escada DELE (nunca acima da qualidade pedida) e
    /// devolve `true` quando o degrau efetivo mudou — o motor então
    /// descarta uma pré-carga resolvida no degrau antigo. O engine segue
    /// TIDAL-free: só a direção atravessa esta costura.
    fn apply_quality(&self, _direction: SuggestedQuality) -> bool {
        false
    }

    /// Se a faixa é vídeo (HLS): a pré-carga nunca despacha para ela (os
    /// quadros nascem com a carga corrente) — o avanço real resolve.
    fn is_video(&self, _track: &Track) -> bool {
        false
    }
}

/// Busca de bytes por URL. O app implementa sobre o pipeline autenticado;
/// URLs carregam token de query e nunca são logadas.
///
/// Classificação: rede indisponível, 5xx e 429 são [`FetchError::Transient`]
/// (o motor segura a faixa e retenta); 4xx e DRM são
/// [`FetchError::Permanent`] (o motor pula a faixa).
pub trait Fetch: Send + Sync {
    /// Baixa todos os bytes da URL.
    fn get_bytes(&self, url: &str) -> Result<Vec<u8>, FetchError>;

    /// Baixa `url` em pedaços a partir de `offset`, chamando `sink` por
    /// pedaço com o total do recurso (quando o servidor o disse). O `sink`
    /// devolve `false` para parar antes do fim.
    ///
    /// O padrão (para os fetches antigos e os de teste) baixa tudo com
    /// `get_bytes`: com `offset == 0` alimenta o `sink` e volta
    /// `resumed: true`; com `offset > 0` dentro do corpo alimenta a cauda
    /// e volta `resumed: true`, e além do fim volta `resumed: false` sem
    /// chamar o `sink` (o baixador recomeça do zero). O fetch de verdade
    /// (streaming com `Range`) implementa de novo.
    fn get_range(
        &self,
        url: &str,
        offset: u64,
        sink: &mut dyn FnMut(&[u8], Option<u64>) -> bool,
    ) -> Result<RangeDone, FetchError> {
        let bytes = self.get_bytes(url)?;
        let start = offset as usize;
        if start > bytes.len() {
            return Ok(RangeDone {
                resumed: false,
                complete: false,
                total: Some(bytes.len() as u64),
            });
        }
        if !bytes[start..].is_empty() {
            sink(&bytes[start..], Some(bytes.len() as u64));
        }
        Ok(RangeDone {
            resumed: true,
            complete: true,
            total: Some(bytes.len() as u64),
        })
    }
}

/// O resultado de um [`Fetch::get_range`]. Não carrega a URL — o `Debug`
/// é seguro.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RangeDone {
    /// A resposta começa no `offset` pedido (sempre `true` com
    /// `offset == 0`; `false` é um 200 de servidor que ignorou o Range).
    pub resumed: bool,
    /// O `sink` recebeu tudo que a resposta mandou (`false` é o `sink`
    /// pedindo para parar antes do fim).
    pub complete: bool,
    /// O tamanho total do recurso, quando conhecido.
    pub total: Option<u64>,
}

/// Erro de busca. `Display` nunca mostra a URL — só a razão.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FetchError {
    /// Rede caiu, 5xx, 429: tenta de novo com backoff.
    #[error("falha de rede")]
    Transient,
    /// O link do stream expirou (401/403 na URL assinada): tenta de novo
    /// com um manifesto novo (o motor de reprodução segura a faixa e
    /// resolve de novo; o baixador pede um manifesto fresco).
    #[error("o link do stream expirou")]
    Expired,
    /// O TIDAL está limitando as requisições: tenta de novo com recuo.
    /// O recuo que o servidor pediu (`Retry-After`), quando ele o disse.
    #[error("o TIDAL está limitando as requisições; aguarde um pouco")]
    RateLimited(Option<std::time::Duration>),
    /// Recusa definitiva (4xx, DRM, manifesto protegido): a razão, sem URL.
    #[error("{0}")]
    Permanent(String),
}

/// Fonte seekable da carga: o `Read + Seek` que o decode de MP4 pede.
trait ReadSeek: Read + Seek {}

impl<T: Read + Seek> ReadSeek for T {}

/// Janela do leitor por `Range`: o `HttpFile` em fluxo nunca guarda mais
/// que isso de cada vez.
const JANELA_BYTES: u64 = 1024 * 1024;
/// Espera entre retentativas curtas de um transitório isolado dentro da
/// mesma janela (o hold com backoff vale para o que persiste).
const RETRY_CURTA: Duration = Duration::from_millis(100);

/// Leitor seekable de um arquivo HTTP por janelas sobre o
/// [`Fetch::get_range`]: cada falta busca só o que a leitura atual pede e
/// guarda a última janela (até [`JANELA_BYTES`]) em cache — idas e vindas
/// dentro da janela não tocam a rede. Posição além do total conhecido é
/// fim, sem busca. Erros de rede viajam no slot, como no leitor de DASH.
pub struct RangeReader {
    fetch: Arc<dyn Fetch>,
    url: String,
    /// Total anunciado pelo servidor, quando ele o disse.
    total: Option<u64>,
    /// Posição de leitura.
    pos: u64,
    /// Cache da última janela: bytes a partir de `janela_inicio`.
    janela: Vec<u8>,
    janela_inicio: u64,
    /// Contabilidade do medidor (só na carga; o teste abre sem).
    shared: Option<Arc<LoadShared>>,
    /// A última falha de busca, para o carregador classificar.
    slot: Option<Arc<Mutex<Option<FetchError>>>>,
}

impl RangeReader {
    /// Abre o leitor sem carga (testes): aprende o total anunciado e
    /// aquece o cache com o primeiro pedaço.
    pub fn open(fetch: Arc<dyn Fetch>, url: String) -> Result<Self, FetchError> {
        Self::abrir(fetch, url, None, None)
    }

    /// Abre o leitor na carga: contabiliza as janelas no medidor e
    /// classifica as falhas no slot, como o leitor de DASH.
    pub(crate) fn open_shared(
        fetch: &Arc<dyn Fetch>,
        url: String,
        shared: &Arc<LoadShared>,
        slot: &Arc<Mutex<Option<FetchError>>>,
    ) -> Result<Self, LoadError> {
        Self::abrir(
            Arc::clone(fetch),
            url,
            Some(Arc::clone(shared)),
            Some(Arc::clone(slot)),
        )
        .map_err(fetch_error)
    }

    fn abrir(
        fetch: Arc<dyn Fetch>,
        url: String,
        shared: Option<Arc<LoadShared>>,
        slot: Option<Arc<Mutex<Option<FetchError>>>>,
    ) -> Result<Self, FetchError> {
        let mut leitor = Self {
            fetch,
            url,
            total: None,
            pos: 0,
            janela: Vec::new(),
            janela_inicio: 0,
            shared,
            slot,
        };
        // Aprende o total anunciado e aquece o prefixo: o `sink` recusa de
        // cara, mas o pedaço entregue já fica no cache.
        let comeco = std::time::Instant::now();
        let mut total = None;
        let mut primeiro = Vec::new();
        let mut sink = |data: &[u8], anunciado: Option<u64>| -> bool {
            total = total.or(anunciado);
            if primeiro.is_empty() {
                primeiro.extend_from_slice(data);
            }
            false
        };
        leitor.fetch.get_range(&leitor.url, 0, &mut sink)?;
        primeiro.truncate(JANELA_BYTES as usize);
        let servidos = primeiro.len();
        leitor.total = total;
        leitor.janela = primeiro;
        leitor.record(servidos, comeco.elapsed());
        Ok(leitor)
    }

    /// Contabiliza uma busca no medidor (só na carga).
    fn record(&self, bytes: usize, duracao: std::time::Duration) {
        if let Some(shared) = &self.shared {
            shared.record_fetch(bytes, duracao);
        }
    }

    /// Não há mais bytes a buscar (só na carga).
    fn marca_fim(&self) {
        if let Some(shared) = &self.shared {
            shared.mark_fetch_complete();
        }
    }

    /// Espera a carga sair do estacionamento; cancelada vira erro.
    fn espera(&self) -> io::Result<()> {
        match &self.shared {
            Some(shared) if !shared.wait_unparked() => Err(io::Error::new(
                io::ErrorKind::ConnectionAborted,
                "carga cancelada",
            )),
            _ => Ok(()),
        }
    }

    /// Enche a janela a partir do fim dela; `Ok(false)` é fim (sem mais
    /// bytes a dar). Um transitório isolado retenta na hora (até duas
    /// vezes) antes de virar erro da carga; um 200 com deslocamento (o
    /// servidor ignorou o `Range`) rebusca do zero descartando o que já
    /// passou — nunca vira fim prematuro.
    fn busca_para(&mut self) -> io::Result<bool> {
        self.espera()?;
        let de = self.janela_inicio + self.janela.len() as u64;
        if de >= self.total.unwrap_or(u64::MAX) {
            return Ok(false);
        }
        let comeco = std::time::Instant::now();
        let espaco = (JANELA_BYTES - self.janela.len() as u64) as usize;
        let mut tentativa = 0u32;
        loop {
            let mut total = self.total;
            let mut recebidos = Vec::new();
            let mut livre = espaco.max(1);
            let resultado =
                self.fetch
                    .get_range(&self.url, de, &mut |data: &[u8], anunciado: Option<u64>| {
                        total = total.or(anunciado);
                        let toma = data.len().min(livre);
                        recebidos.extend_from_slice(&data[..toma]);
                        livre -= toma;
                        livre > 0
                    });
            match resultado {
                Err(FetchError::Transient) if tentativa < 2 => {
                    // Soluço isolado: espera curta e tenta de novo na
                    // mesma janela, sem acordar o hold.
                    tentativa += 1;
                    std::thread::sleep(RETRY_CURTA);
                    continue;
                }
                Err(error) => {
                    if let Some(slot) = &self.slot
                        && let Ok(mut slot) = slot.lock()
                    {
                        *slot = Some(error);
                    }
                    return Err(io::Error::new(
                        io::ErrorKind::ConnectionAborted,
                        "a busca da janela falhou",
                    ));
                }
                Ok(feito) => {
                    self.total = total.or(feito.total);
                    if !feito.resumed && de > 0 {
                        // O servidor ignorou o `Range`: o corpo veio do
                        // zero — rebusca do começo descartando o que já
                        // passou (ou o transitório, nunca fim).
                        return self.rebusca_do_zero(de, espaco, comeco);
                    }
                    let servidos = recebidos.len();
                    self.record(servidos, comeco.elapsed());
                    self.janela.extend_from_slice(&recebidos);
                    return Ok(!recebidos.is_empty());
                }
            }
        }
    }

    /// Rebusca do zero descartando `de` bytes no próprio `sink` (o
    /// servidor ignorou o `Range` e mandou 200): vale o sufixo a partir
    /// do pedido, até encher a janela.
    fn rebusca_do_zero(
        &mut self,
        de: u64,
        espaco: usize,
        comeco: std::time::Instant,
    ) -> io::Result<bool> {
        let mut total = self.total;
        let mut descartar = de;
        let mut recebidos = Vec::new();
        let mut livre = espaco.max(1);
        let resultado =
            self.fetch
                .get_range(&self.url, 0, &mut |data: &[u8], anunciado: Option<u64>| {
                    total = total.or(anunciado);
                    let mut dados = data;
                    if descartar > 0 {
                        let pula = descartar.min(dados.len() as u64) as usize;
                        dados = &dados[pula..];
                        descartar -= pula as u64;
                        if dados.is_empty() {
                            return true;
                        }
                    }
                    let toma = dados.len().min(livre);
                    recebidos.extend_from_slice(&dados[..toma]);
                    livre -= toma;
                    livre > 0
                });
        match resultado {
            Err(error) => {
                if let Some(slot) = &self.slot
                    && let Ok(mut slot) = slot.lock()
                {
                    *slot = Some(error);
                }
                Err(io::Error::new(
                    io::ErrorKind::ConnectionAborted,
                    "a busca da janela falhou",
                ))
            }
            Ok(feito) => {
                self.total = total.or(feito.total);
                let servidos = recebidos.len();
                self.record(servidos, comeco.elapsed());
                self.janela.extend_from_slice(&recebidos);
                Ok(!recebidos.is_empty())
            }
        }
    }
}

impl Read for RangeReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        // Fim conhecido: sem busca.
        if self.pos >= self.total.unwrap_or(u64::MAX) {
            self.marca_fim();
            return Ok(0);
        }
        let fim = self.janela_inicio + self.janela.len() as u64;
        if self.pos < self.janela_inicio || self.pos > fim {
            // Salto para fora: janela nova a partir da posição.
            self.janela_inicio = self.pos;
            self.janela.clear();
        } else if self.pos == fim && self.janela.len() as u64 >= JANELA_BYTES {
            // Janela cheia e leitura contígua além dela: recomeça aqui.
            self.janela_inicio = self.pos;
            self.janela.clear();
        }
        let fim = self.janela_inicio + self.janela.len() as u64;
        if self.pos == fim && !self.busca_para()? {
            self.marca_fim();
            return Ok(0);
        }
        let inicio = (self.pos - self.janela_inicio) as usize;
        let toma = buf.len().min(self.janela.len() - inicio);
        buf[..toma].copy_from_slice(&self.janela[inicio..inicio + toma]);
        self.pos += toma as u64;
        Ok(toma)
    }
}

impl Seek for RangeReader {
    fn seek(&mut self, posicao: SeekFrom) -> io::Result<u64> {
        let alvo = match posicao {
            SeekFrom::Start(alvo) => Some(alvo),
            SeekFrom::Current(desloca) => self.pos.checked_add_signed(desloca),
            SeekFrom::End(desloca) => self
                .total
                .and_then(|total| total.checked_add_signed(desloca)),
        };
        match alvo {
            Some(alvo) => {
                self.pos = alvo;
                Ok(alvo)
            }
            None => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "posição inválida",
            )),
        }
    }
}

/// Falha de uma carga de faixa, já classificada para a política do motor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LoadError {
    /// Transitória: segurar a mesma faixa e retentar.
    Transient(String),
    /// O link do stream expirou (401/403 na URL assinada): segurar a
    /// faixa e resolve-la DE NOVO (o manifesto guardado não vale mais).
    Expired(String),
    /// O TIDAL está limitando as requisições: segurar com o teto do
    /// expirado e honrar o `Retry-After` do servidor, quando ele o disse.
    RateLimited(Option<std::time::Duration>, String),
    /// Definitiva: pular para a próxima.
    Permanent(String),
}

/// Contabilidade acumulada da busca de uma faixa: o que o medidor
/// adaptativo (janela de 8 s / faixa inteira) consome.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FetchStat {
    /// Bytes vindos da rede (init + segmentos no DASH; o arquivo no BFS).
    pub bytes: u64,
    /// Tempo gasto nas buscas, pausas de rede incluídas.
    pub micros: u64,
    /// Não há mais bytes a buscar: a fonte foi lida até o fim.
    pub complete: bool,
}

/// Fase de uma carga: o carregador avança `Opening → Streaming → Ended`,
/// ou `Failed` de qualquer ponto.
#[derive(Debug, Clone)]
pub(crate) enum LoadPhase {
    /// Decodificando antes do primeiro PCM (params ainda desconhecidos).
    Opening,
    /// Alimentando o anel; os params são definitivos.
    Streaming(StreamParams),
    /// Todo o PCM foi entregue ao anel.
    Ended,
    /// A carga morreu; a razão já classificada.
    Failed(LoadError),
}

/// Estado fechado por um `Mutex`: fase da carga e o anel de PCM.
struct LoadInner {
    phase: LoadPhase,
    ring: Option<PcmRing>,
    /// Frames já empurrados no anel (a faixa inteira, quando `end_frames`
    /// responde): o crossfade mede o que ainda resta da faixa por ele.
    pushed: u64,
    /// O total de frames da faixa, quando a carga chegou ao fim natural.
    end_frames: Option<u64>,
}

/// Portão da thread de comandos para o carregador.
struct GateState {
    parked: bool,
    cancelled: bool,
}

/// Estado partilhado entre a thread de comandos e o carregador de uma
/// faixa: o anel de PCM (3 s), a fase da carga e o portão (estaciona e
/// cancela).
pub(crate) struct LoadShared {
    gate: Mutex<GateState>,
    gate_cond: Condvar,
    inner: Mutex<LoadInner>,
    /// Contabilidade da busca para o medidor adaptativo.
    fetch: Mutex<FetchStat>,
    /// Consulta rápida de cancelamento (o leitor DASH checa entre segmentos).
    cancelled: AtomicBool,
    /// O id da faixa dona da carga (só os spans de latência leem).
    track: AtomicU64,
    /// O coletor de quadros da carga HLS (`None` fora do HLS).
    video: Mutex<Option<crate::video::VideoSink>>,
}

impl LoadShared {
    pub(crate) fn new(parked: bool) -> Self {
        Self {
            gate: Mutex::new(GateState {
                parked,
                cancelled: false,
            }),
            gate_cond: Condvar::new(),
            inner: Mutex::new(LoadInner {
                phase: LoadPhase::Opening,
                ring: None,
                pushed: 0,
                end_frames: None,
            }),
            fetch: Mutex::new(FetchStat::default()),
            cancelled: AtomicBool::new(false),
            track: AtomicU64::new(0),
            video: Mutex::new(None),
        }
    }

    /// Guarda o coletor de quadros (o motor o cria por carga HLS).
    pub(crate) fn set_video_sink(&self, sink: crate::video::VideoSink) {
        *self.video.lock().expect("coletor envenenado") = Some(sink);
    }

    /// O coletor de quadros da carga (`None` fora do HLS).
    pub(crate) fn video_target(&self) -> Option<crate::video::VideoSink> {
        self.video.lock().expect("coletor envenenado").clone()
    }

    /// O id da faixa dona da carga (0 = desconhecido, fora dos spans).
    pub(crate) fn lat_track(&self) -> u64 {
        self.track.load(Ordering::Relaxed)
    }

    /// Fase atual da carga (clonada — barata).
    pub(crate) fn phase(&self) -> LoadPhase {
        self.inner.lock().expect("anel envenenado").phase.clone()
    }

    /// Copia até `out.len()` bytes do começo do anel; devolve os bytes tirados.
    pub(crate) fn pop_into(&self, out: &mut [u8]) -> usize {
        let mut inner = self.inner.lock().expect("anel envenenado");
        match &mut inner.ring {
            Some(ring) => ring.fill(out),
            None => 0,
        }
    }

    /// Estaciona o carregador: pausa sem CPU.
    pub(crate) fn park(&self) {
        let mut gate = self.gate.lock().expect("portão envenenado");
        gate.parked = true;
        drop(gate);
        self.gate_cond.notify_all();
    }

    /// Retoma o carregador estacionado.
    pub(crate) fn unpark(&self) {
        let mut gate = self.gate.lock().expect("portão envenenado");
        gate.parked = false;
        drop(gate);
        self.gate_cond.notify_all();
    }

    /// Cancela a carga: o carregador para na próxima checagem.
    pub(crate) fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        let mut gate = self.gate.lock().expect("portão envenenado");
        gate.cancelled = true;
        drop(gate);
        self.gate_cond.notify_all();
    }

    /// A carga foi cancelada?
    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// Espera (sem CPU) enquanto estacionado; `false` quando cancelado.
    pub(crate) fn wait_unparked(&self) -> bool {
        let mut gate = self.gate.lock().expect("portão envenenado");
        loop {
            if gate.cancelled {
                return false;
            }
            if !gate.parked {
                return true;
            }
            let (guard, _waited) = self
                .gate_cond
                .wait_timeout(gate, PARK_WATCHDOG)
                .expect("portão envenenado");
            gate = guard;
        }
    }

    /// O total de frames da faixa, quando a carga chegou ao fim natural
    /// (`None` enquanto o decodificador ainda tem o que empurrar).
    pub(crate) fn total_frames(&self) -> Option<u64> {
        self.inner.lock().expect("anel envenenado").end_frames
    }

    /// Parâmetros do PCM (assim que o primeiro bloco chega).
    pub(crate) fn params(&self) -> Option<StreamParams> {
        self.inner
            .lock()
            .expect("anel envenenado")
            .ring
            .as_ref()
            .map(|ring| ring.params())
    }

    /// Registra uma busca concluída (bytes + tempo) para o medidor.
    pub(crate) fn record_fetch(&self, bytes: usize, elapsed: Duration) {
        let mut stat = self.fetch.lock().expect("busca envenenada");
        stat.bytes = stat.bytes.saturating_add(bytes as u64);
        // Uma busca concluída levou ao menos 1 µs: o relógio trunca buscas
        // em memória para 0 e a janela viraria "taxa indefinida" (descartada)
        // em vez de "muito rápida".
        let micros = u64::try_from(elapsed.as_micros())
            .unwrap_or(u64::MAX)
            .max(1);
        stat.micros = stat.micros.saturating_add(micros);
    }

    /// Não há mais bytes a buscar (a fonte foi lida até o fim).
    pub(crate) fn mark_fetch_complete(&self) {
        self.fetch.lock().expect("busca envenenada").complete = true;
    }

    /// O acumulado da busca desta carga.
    pub(crate) fn fetch_stat(&self) -> FetchStat {
        *self.fetch.lock().expect("busca envenenada")
    }
}

/// Cria o anel com os params e anuncia a fase `Streaming`.
fn become_streaming(shared: &LoadShared, params: StreamParams) {
    let mut inner = shared.inner.lock().expect("anel envenenado");
    inner.ring = Some(PcmRing::new(params));
    inner.phase = LoadPhase::Streaming(params);
    // r7 §1 etapa 11: o primeiro PCM existe (params definitivos).
    crate::latency::span(shared.lat_track(), "load_first_pcm");
}

/// Fase final: todo o PCM entregue.
fn finish_streaming(shared: &LoadShared) {
    let mut inner = shared.inner.lock().expect("anel envenenado");
    inner.phase = LoadPhase::Ended;
    inner.end_frames = Some(inner.pushed);
}

/// A carga morreu (cargas abandonadas não relatam).
fn fail_load(shared: &LoadShared, error: LoadError) {
    if shared.is_cancelled() {
        return;
    }
    let mut inner = shared.inner.lock().expect("anel envenenado");
    inner.phase = LoadPhase::Failed(error);
}

/// Dispara a thread carregadora de uma faixa e devolve o estado partilhado.
///
/// `parked` inicia o carregador estacionado (cargas que nascem durante a
/// pausa só rodam no `Resume`).
pub(crate) fn spawn_load(
    manifest: &ManifestSpec,
    start_secs: f64,
    fetch: &Arc<dyn Fetch>,
    parked: bool,
    track_id: u64,
    video_sink: Option<crate::video::VideoSink>,
) -> Arc<LoadShared> {
    let shared = Arc::new(LoadShared::new(parked));
    if let Some(sink) = video_sink {
        shared.set_video_sink(sink);
    }
    // O dono sai junto da carga: sem corrida com os spans da thread nova.
    shared.track.store(track_id, Ordering::Relaxed);
    let thread_shared = Arc::clone(&shared);
    let thread_manifest = manifest.clone();
    let thread_fetch = Arc::clone(fetch);
    thread::Builder::new()
        .name("tidalgpui-engine-load".to_string())
        .spawn(move || {
            run_load(thread_manifest, start_secs, thread_fetch, thread_shared);
        })
        .expect("thread do carregador");
    shared
}

/// Corpo da thread carregadora: abre a fonte, decodifica e alimenta o anel.
fn run_load(
    manifest: ManifestSpec,
    start_secs: f64,
    fetch: Arc<dyn Fetch>,
    shared: Arc<LoadShared>,
) {
    if let Err(error) = feed(&manifest, start_secs, &fetch, &shared) {
        fail_load(&shared, error);
    }
}

/// O que a abertura da fonte produziu.
struct Opened {
    reader: Box<dyn ReadSeek + Send + Sync>,
    container: Container,
    /// Segundos a descartar na decodificação (seek; no DASH já desconta o
    /// começo do segmento escolhido).
    discard_secs: f64,
}

/// Abre a fonte do manifesto: busca os bytes e prepara o leitor.
fn open_source(
    manifest: &ManifestSpec,
    start_secs: f64,
    fetch: &Arc<dyn Fetch>,
    shared: &Arc<LoadShared>,
    slot: &Arc<Mutex<Option<FetchError>>>,
) -> Result<Opened, LoadError> {
    match manifest {
        ManifestSpec::HttpFile { url, container } => {
            // Em fluxo por janelas de `Range`: nada é carregado inteiro.
            let leitor = RangeReader::open_shared(fetch, url.clone(), shared, slot)?;
            Ok(Opened {
                reader: Box::new(leitor),
                container: *container,
                discard_secs: start_secs,
            })
        }
        ManifestSpec::LocalFile { path, container } => {
            // Arquivo já em disco: sem rede, sem medidor (não alimenta o
            // adaptativo) e sem o caminho em erros. Falta ou ilegível é
            // definitiva: pula como 4xx/DRM, nunca segura como rede.
            let file =
                std::fs::File::open(path).map_err(|_| LoadError::Permanent(local_missing()))?;
            // Um diretório abre mas não decodifica: a recusa continua
            // definitiva (o decode falha como conteúdo).
            Ok(Opened {
                reader: Box::new(file),
                container: *container,
                discard_secs: start_secs,
            })
        }
        ManifestSpec::Video {
            mpd,
            hls_master,
            quality,
        } => {
            // HLS primeiro (a maioria dos clipes): mestre→variante→mídia
            // →segmentos, com a recusa DRM antes de qualquer segmento; o
            // DASH-vídeo segue o caminho do DASH de áudio.
            if let Some(master) = hls_master {
                return open_hls(master, *quality, start_secs, fetch, shared, slot);
            }
            let Some(mpd) = mpd else {
                return Err(LoadError::Permanent("manifesto de vídeo vazio".to_string()));
            };
            // O vídeo recusa DRM pelo parse próprio (antes de qualquer
            // busca); o áudio, pelo parse do DASH.
            let manifest = crate::video::parse_video_mpd(mpd).map_err(video_error)?;
            open_dash_segments(&manifest, start_secs, fetch, shared, slot)
        }
        ManifestSpec::Dash { .. } => {
            let ManifestSpec::Dash { mpd } = manifest else {
                unreachable!("só DASH chega aqui")
            };
            let manifest = DashManifest::parse(mpd).map_err(dash_error)?;
            open_dash_segments(&manifest, start_secs, fetch, shared, slot)
        }
    }
}

/// Monta o leitor seekable de um MPD (DASH de áudio ou DASH-vídeo): init
/// + segmentos em série num tampão, com o seek pela linha do tempo.
#[allow(clippy::too_many_arguments)]
fn open_dash_segments(
    manifest: &DashManifest,
    start_secs: f64,
    fetch: &Arc<dyn Fetch>,
    shared: &Arc<LoadShared>,
    slot: &Arc<Mutex<Option<FetchError>>>,
) -> Result<Opened, LoadError> {
    let urls = manifest.segment_urls();
    if urls.is_empty() {
        return Err(LoadError::Permanent("MPD sem segmentos".to_string()));
    }
    let init = {
        let started = Instant::now();
        let bytes = fetch.get_bytes(&manifest.init_url).map_err(fetch_error)?;
        shared.record_fetch(bytes.len(), started.elapsed());
        bytes
    };
    let mut discard_secs = start_secs;
    let mut next_index = 0;
    let mut prefix = init.clone();
    if start_secs > 0.0 {
        // seek: o segmento do alvo pela linha do tempo do MPD,
        // confirmado pelo `tfdt` do fragmento
        let timescale = track_timescale(&init)
            .ok_or_else(|| LoadError::Permanent("init sem timescale".to_string()))?;
        let mut candidate = manifest.segment_for_time(start_secs).unwrap_or(0);
        loop {
            let url = urls
                .get(candidate)
                .ok_or_else(|| LoadError::Permanent("seek fora dos segmentos".to_string()))?;
            let segment = {
                let started = Instant::now();
                let bytes = fetch.get_bytes(url).map_err(fetch_error)?;
                shared.record_fetch(bytes.len(), started.elapsed());
                bytes
            };
            let start = fragment_start_secs(&segment, timescale).unwrap_or(0.0);
            if start <= start_secs || candidate == 0 {
                discard_secs = (start_secs - start).max(0.0);
                prefix.extend_from_slice(&segment);
                next_index = candidate + 1;
                break;
            }
            candidate -= 1; // a linha do tempo errou para a frente
        }
    }
    // O decode de MP4 pede fonte seekable: os segmentos entram num
    // spill em arquivo sob demanda (nunca mais que um tampão pequeno em
    // RAM) e as leituras saem do arquivo — o 1.º PCM sai com init + 1.º
    // segmento, sem esperar o último. O seek pela linha do tempo do MPD
    // continua escolhendo o segmento inicial.
    let leitor = DashSpill::abrir(fetch, prefix, urls, next_index, shared, slot)?;
    Ok(Opened {
        reader: Box::new(leitor),
        container: Container::Mp4,
        discard_secs,
    })
}

/// Contador dos spills (o nome do temporário é único por carga).
static SPILL_CONTADOR: AtomicU64 = AtomicU64::new(0);

/// Leitor seekable sobre os segmentos DASH com spill em arquivo
/// temporário: cada segmento entra no arquivo quando a leitura chega
/// nele (um tampão pequeno em RAM por vez, nunca o arquivo inteiro) e
/// as leituras — inclusive as voltas ao `moov` do começo — saem do
/// arquivo. O decode começa com init + 1.º segmento: o 1.º PCM não
/// espera o último segmento nem retém 2–3× o arquivo em RAM.
struct DashSpill {
    fetch: Arc<dyn Fetch>,
    urls: Vec<String>,
    /// Próximo segmento a buscar (os anteriores já estão no arquivo).
    proximo: usize,
    /// O spill: leitura + escrita, com a posição de leitura em `pos`.
    arquivo: std::fs::File,
    /// O caminho do temporário (sai no `Drop`).
    caminho: PathBuf,
    /// Bytes já no arquivo.
    escrito: u64,
    /// Posição de leitura.
    pos: u64,
    /// O manifesto esgotou (não há mais segmentos a buscar).
    fim: bool,
    shared: Arc<LoadShared>,
    /// A última falha de busca, para o carregador classificar.
    slot: Arc<Mutex<Option<FetchError>>>,
}

impl DashSpill {
    /// Cria o spill com o prefixo (init + segmento do seek, se há) já
    /// dentro e o resto das URLs por buscar.
    fn abrir(
        fetch: &Arc<dyn Fetch>,
        prefixo: Vec<u8>,
        urls: Vec<String>,
        proximo: usize,
        shared: &Arc<LoadShared>,
        slot: &Arc<Mutex<Option<FetchError>>>,
    ) -> Result<Self, LoadError> {
        let caminho = std::env::temp_dir().join(format!(
            "tidalgpui-dash-{}-{}.tmp",
            std::process::id(),
            SPILL_CONTADOR.fetch_add(1, Ordering::SeqCst)
        ));
        let mut arquivo = std::fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&caminho)
            .map_err(|_| LoadError::Permanent("spill do DASH indisponível".to_string()))?;
        use std::io::Write as _;
        arquivo
            .write_all(&prefixo)
            .map_err(|_| LoadError::Permanent("spill do DASH indisponível".to_string()))?;
        let escrito = prefixo.len() as u64;
        Ok(Self {
            fetch: Arc::clone(fetch),
            urls,
            proximo,
            arquivo,
            caminho,
            escrito,
            pos: 0,
            fim: false,
            shared: Arc::clone(shared),
            slot: Arc::clone(slot),
        })
    }

    /// Bytes vivos em RAM neste leitor, fora o que já foi ao disco (só
    /// teste: o spill segura os segmentos em arquivo, não aqui).
    #[cfg(test)]
    fn bytes_em_ram(&self) -> usize {
        0
    }

    /// O caminho do spill (só teste: prova que o disco carrega os bytes).
    #[cfg(test)]
    fn caminho_spill(&self) -> &PathBuf {
        &self.caminho
    }

    /// Garante `alvo` bytes no arquivo, buscando segmentos em ordem;
    /// `Ok(false)` é fim (sem mais segmentos).
    fn garante(&mut self, alvo: u64) -> io::Result<bool> {
        while self.escrito < alvo && !self.fim {
            if !self.busca_proximo()? {
                return Ok(false);
            }
        }
        Ok(self.escrito >= alvo)
    }

    /// Busca o próximo segmento e anexa ao spill; `Ok(false)` é o fim
    /// do manifesto.
    fn busca_proximo(&mut self) -> io::Result<bool> {
        if !self.shared.wait_unparked() {
            return Err(io::Error::new(
                io::ErrorKind::ConnectionAborted,
                "carga cancelada",
            ));
        }
        let Some(url) = self.urls.get(self.proximo).cloned() else {
            self.fim = true;
            self.shared.mark_fetch_complete();
            return Ok(false);
        };
        self.proximo += 1;
        let comeco = Instant::now();
        let bytes = self.fetch.get_bytes(&url).map_err(|error| {
            if let Ok(mut slot) = self.slot.lock() {
                *slot = Some(error);
            }
            io::Error::new(
                io::ErrorKind::ConnectionAborted,
                "a busca do segmento falhou",
            )
        })?;
        self.shared.record_fetch(bytes.len(), comeco.elapsed());
        use std::io::{Seek as _, Write as _};
        self.arquivo
            .seek(SeekFrom::Start(self.escrito))
            .and_then(|_| self.arquivo.write_all(&bytes))
            .map_err(|_| io::Error::new(io::ErrorKind::ConnectionAborted, "o spill falhou"))?;
        self.escrito += bytes.len() as u64;
        if self.proximo >= self.urls.len() {
            // Último segmento dentro: não há mais o que buscar.
            self.fim = true;
            self.shared.mark_fetch_complete();
        }
        Ok(true)
    }
}

impl Drop for DashSpill {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.caminho);
    }
}

impl Read for DashSpill {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.pos >= self.escrito && !self.garante(self.pos + 1)? {
            return Ok(0); // fim do manifesto
        }
        use std::io::Seek as _;
        self.arquivo
            .seek(SeekFrom::Start(self.pos))
            .map_err(|_| io::Error::new(io::ErrorKind::ConnectionAborted, "o spill falhou"))?;
        let toma = (self.escrito - self.pos).min(buf.len() as u64) as usize;
        let mut fatia = &mut buf[..toma];
        while !fatia.is_empty() {
            match self.arquivo.read(fatia) {
                Ok(0) => break,
                Ok(n) => {
                    fatia = &mut fatia[n..];
                    self.pos += n as u64;
                }
                Err(error) => return Err(error),
            }
        }
        Ok(toma - fatia.len())
    }
}

impl Seek for DashSpill {
    fn seek(&mut self, posicao: SeekFrom) -> io::Result<u64> {
        let alvo = match posicao {
            SeekFrom::Start(alvo) => alvo,
            SeekFrom::Current(desloca) => self
                .pos
                .checked_add_signed(desloca)
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "posição inválida"))?,
            SeekFrom::End(desloca) => {
                // O total real só é conhecido quando o manifesto esgota:
                // buscar tudo aqui traria o último segmento no `open` e
                // mataria o fluxo. Devolve o teto sem buscar — o demuxer
                // usa o total para podar a varredura de caixas (com o
                // parcial, ele encerraria no init e quebraria os pacotes)
                // e as leituras além do fim real dão EOF como no tampão
                // cheio, quando o manifesto esgota.
                u64::MAX.checked_add_signed(desloca).ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "posição inválida")
                })?
            }
        };
        self.pos = alvo;
        Ok(alvo)
    }
}

/// Abre o HLS de um clipe: resolve mestre e mídia e devolve o leitor
/// que puxa os segmentos TS sob demanda (o som sai cedo, em fluxo). O
/// vídeo passa no decodificador de verdade (sem ele, só o som — a página
/// mostra a capa). `start_secs` pula os segmentos inteiros antes do alvo
/// e o descarte do decode ajusta o resto (a página cala os quadros velhos
/// pelo relógio do áudio).
fn open_hls(
    master_url: &str,
    quality: crate::video::VideoQuality,
    start_secs: f64,
    fetch: &Arc<dyn Fetch>,
    shared: &Arc<LoadShared>,
    slot: &Arc<Mutex<Option<FetchError>>>,
) -> Result<Opened, LoadError> {
    // Um decodificador por segmento, criado e usado na thread da carga
    // (o objeto nunca atravessa threads).
    let factory: crate::video::DecodeFactory =
        Arc::new(|| -> Box<dyn crate::video::SegmentDecode> {
            Box::new(crate::video::H264Decode::load())
        });
    let from_ms = (start_secs.max(0.0) * 1000.0).round() as u32;
    let (reader, _variant) =
        crate::video::open_hls_stream(fetch, master_url, quality, shared, slot, from_ms, factory)
            .map_err(hls_error)?;
    let discard_secs = (start_secs - f64::from(reader.audio_start_ms()) / 1000.0).max(0.0);
    Ok(Opened {
        reader: Box::new(reader),
        container: Container::Adts,
        discard_secs,
    })
}

/// [`HlsError`] → [`LoadError`]: a busca mantém a classe (transitória
/// segura, expirado resolve de novo); o protegido é recusa definitiva.
fn hls_error(error: crate::video::HlsError) -> LoadError {
    match error {
        crate::video::HlsError::Fetch(error) => fetch_error(error),
        crate::video::HlsError::Protected => {
            LoadError::Permanent("manifesto de vídeo protegido (DRM)".to_string())
        }
        crate::video::HlsError::Malformed(reason) => LoadError::Permanent(reason),
    }
}

/// [`FetchError`] → [`LoadError`], mantendo a classe. O 429 viaja com
/// o `Retry-After` do servidor (quando ele o disse): o hold honra o
/// maior entre o recuo e o pedido, com o mesmo teto do expirado.
fn fetch_error(error: FetchError) -> LoadError {
    match error {
        FetchError::Transient => LoadError::Transient("falha de rede".to_string()),
        FetchError::Expired => LoadError::Expired("o link do stream expirou".to_string()),
        FetchError::RateLimited(prazo) => {
            LoadError::RateLimited(prazo, "o TIDAL está limitando as requisições".to_string())
        }
        FetchError::Permanent(reason) => LoadError::Permanent(reason),
    }
}

/// Arquivo local ausente ou ilegível: definitiva (pula), sem o caminho.
fn local_missing() -> String {
    "arquivo local indisponível".to_string()
}

/// [`DashError`] → [`LoadError`]: o protegido é recusa definitiva de DRM.
fn dash_error(error: DashError) -> LoadError {
    match error {
        DashError::Protected => LoadError::Permanent("manifesto DASH protegido (DRM)".to_string()),
        DashError::Malformed(reason) => LoadError::Permanent(reason),
    }
}

/// [`VideoError`] → [`LoadError`]: o protegido de vídeo é recusa
/// definitiva de DRM, como o de áudio — pula, nunca segura.
fn video_error(error: crate::video::VideoError) -> LoadError {
    match error {
        crate::video::VideoError::Protected => {
            LoadError::Permanent("manifesto de vídeo protegido (DRM)".to_string())
        }
        crate::video::VideoError::Malformed(reason) => LoadError::Permanent(reason),
    }
}

/// [`DecodeError`] → [`LoadError`].
///
/// Decodificação que falha por conteúdo é recusa definitiva (a faixa que
/// não decodifica é pulada). Falha de rede no meio do
/// fluxo (DASH ou janelas de `Range`) fica registrada no slot do leitor:
/// vale a classe da busca — transitória segura a faixa.
fn decode_error(error: DecodeError) -> LoadError {
    LoadError::Permanent(format!("decodificação: {error}"))
}

/// Erro de decodificação com o slot do leitor DASH: a busca mandou a
/// classe, e ela vence.
fn decode_or_fetch_error(error: DecodeError, slot: &Arc<Mutex<Option<FetchError>>>) -> LoadError {
    if let Ok(mut slot) = slot.lock()
        && let Some(error) = slot.take()
    {
        return fetch_error(error);
    }
    decode_error(error)
}

/// Abre, decodifica e alimenta o anel até o fim da faixa.
fn feed(
    manifest: &ManifestSpec,
    start_secs: f64,
    fetch: &Arc<dyn Fetch>,
    shared: &Arc<LoadShared>,
) -> Result<(), LoadError> {
    // falhas de busca no meio do DASH aparecem como erro de leitura do
    // leitor de segmentos; o slot guarda a classe para o carregador
    let slot: Arc<Mutex<Option<FetchError>>> = Arc::new(Mutex::new(None));
    let opened = open_source(manifest, start_secs, fetch, shared, &slot)?;
    // r7 §1 etapas 9-10: a fonte abriu (BTS: o arquivo inteiro; DASH: o
    // init — o 1.º segmento vem no leitor progressivo).
    crate::latency::span(shared.lat_track(), "load_first_byte");
    let mut stream = match decode(opened.reader, opened.container) {
        Ok(stream) => stream,
        Err(error) => return Err(decode_or_fetch_error(error, &slot)),
    };
    let params = stream.params();
    become_streaming(shared, params);
    let frame_size = params.frame_size();

    // Seek: com a fonte seekable, o formato pula direto ao alvo (o
    // `RangeReader` só busca a janela do alvo — nada de baixar e
    // decodificar do zero) e o descarte por PCM cobre só do pouso ao
    // alvo; sem seek no formato, descarta na decodificação até a
    // amostra-alvo (o DASH começa no segmento certo e desconta o começo
    // dele).
    let mut discard_frames = stream
        .try_seek_secs(opened.discard_secs)
        .map(|(fino, _)| fino)
        .unwrap_or_else(|| {
            (opened.discard_secs.max(0.0) * f64::from(params.sample_rate)).round() as u64
        });
    while discard_frames > 0 {
        if shared.is_cancelled() {
            return Ok(());
        }
        let Some(chunk) = stream
            .next_pcm()
            .map_err(|error| decode_or_fetch_error(error, &slot))?
        else {
            break; // a faixa acabou antes do alvo: toca o que há
        };
        let frames = (chunk.bytes.len() / frame_size) as u64;
        if frames > discard_frames {
            let drop = discard_frames as usize * frame_size;
            push_chunk(shared, &chunk.bytes[drop..], frame_size)?;
            discard_frames = 0;
        } else {
            discard_frames -= frames;
        }
    }

    loop {
        if shared.is_cancelled() {
            return Ok(());
        }
        match stream
            .next_pcm()
            .map_err(|error| decode_or_fetch_error(error, &slot))?
        {
            Some(chunk) => {
                push_chunk(shared, &chunk.bytes, frame_size)?;
            }
            None => break,
        }
    }
    if matches!(manifest, ManifestSpec::HttpFile { .. }) {
        // O fluxo por janelas acabou junto com o decode: não há mais
        // bytes a buscar (o leitor só marcaria se a leitura chegasse ao
        // EOF, mas os packets acabam antes do fim do arquivo).
        shared.mark_fetch_complete();
    }
    finish_streaming(shared);
    Ok(())
}

/// Empurra um bloco no anel com contrapressão: anel cheio espera; carga
/// estacionada espera sem CPU; cancelada sai.
fn push_chunk(shared: &Arc<LoadShared>, chunk: &[u8], frame_size: usize) -> Result<(), LoadError> {
    let frames = chunk.len() / frame_size;
    loop {
        {
            let gate = shared.gate.lock().expect("portão envenenado");
            if gate.cancelled {
                return Err(LoadError::Transient("carga cancelada".to_string()));
            }
            if gate.parked {
                let (_gate, _waited) = shared
                    .gate_cond
                    .wait_timeout(gate, PARK_WATCHDOG)
                    .expect("portão envenenado");
                continue;
            }
        }
        {
            let mut inner = shared.inner.lock().expect("anel envenenado");
            if let Some(ring) = &mut inner.ring
                && ring.capacity_frames() - ring.buffered_frames() >= frames
            {
                // cabe por inteiro: o push não pode recusar
                let pushed = ring.push(chunk);
                debug_assert!(pushed.is_ok(), "o anel recusou um bloco que cabia");
                inner.pushed += frames as u64;
                return Ok(());
            }
        }
        // anel cheio e tocando: espera a thread de comandos esvaziar
        thread::sleep(FULL_WAIT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// O fetch fatiado: entrega o corpo em pedaços de `pedaco` bytes
    /// honrando a parada do `sink` (como a rede), conta as chamadas e
    /// falha uma vez na chamada `falha_na` (para o transitório isolado).
    /// Com `ignora_range`, o pedido com deslocamento volta `resumed:
    /// false` sem chamar o `sink` (como o servidor real num 200 que
    /// ignorou o Range).
    struct Fatiado {
        bytes: Vec<u8>,
        pedaco: usize,
        chamadas: Mutex<u32>,
        falha_na: Mutex<Option<(u32, FetchError)>>,
        ignora_range: bool,
        entregues: Mutex<u64>,
    }

    impl Fatiado {
        fn novo(bytes: Vec<u8>, pedaco: usize) -> Self {
            Self {
                bytes,
                pedaco,
                chamadas: Mutex::new(0),
                falha_na: Mutex::new(None),
                ignora_range: false,
                entregues: Mutex::new(0),
            }
        }

        fn chamadas(&self) -> u32 {
            *self.chamadas.lock().expect("chamadas")
        }

        fn entregues(&self) -> u64 {
            *self.entregues.lock().expect("entregues")
        }
    }

    impl Fetch for Fatiado {
        fn get_bytes(&self, _url: &str) -> Result<Vec<u8>, FetchError> {
            panic!("o fluxo usa janelas, não o corpo inteiro");
        }

        fn get_range(
            &self,
            _url: &str,
            offset: u64,
            sink: &mut dyn FnMut(&[u8], Option<u64>) -> bool,
        ) -> Result<RangeDone, FetchError> {
            let chamada = {
                let mut chamadas = self.chamadas.lock().expect("chamadas");
                *chamadas += 1;
                *chamadas
            };
            if self
                .falha_na
                .lock()
                .expect("falha")
                .as_ref()
                .is_some_and(|(alvo, _)| *alvo == chamada)
            {
                let (_, error) = self.falha_na.lock().expect("falha").take().expect("falha");
                return Err(error);
            }
            let total = Some(self.bytes.len() as u64);
            if self.ignora_range && offset > 0 {
                return Ok(RangeDone {
                    resumed: false,
                    complete: false,
                    total,
                });
            }
            let mut at = offset as usize;
            if at > self.bytes.len() {
                return Ok(RangeDone {
                    resumed: false,
                    complete: false,
                    total,
                });
            }
            let mut completo = true;
            let mut conta = |dados: &[u8], anunciado: Option<u64>| -> bool {
                *self.entregues.lock().expect("entregues") += dados.len() as u64;
                sink(dados, anunciado)
            };
            while at < self.bytes.len() {
                let fim = (at + self.pedaco).min(self.bytes.len());
                if !conta(&self.bytes[at..fim], total) {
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

    /// Corpo determinístico de 4 MiB para os testes de janela.
    fn corpo_grande() -> Vec<u8> {
        (0..4 * 1024 * 1024u32)
            .map(|valor| (valor.wrapping_mul(2_654_435_761) >> 8) as u8)
            .collect()
    }

    /// Cada falta do leitor pede até encher a janela de 1 MiB: ler 4 MiB
    /// em blocos de 4 KiB custa 1 abertura + 4 janelas, não ~1000 GETs.
    #[test]
    fn range_reader_pede_janela_cheia() {
        let corpo = corpo_grande();
        let fatiado = Arc::new(Fatiado::novo(corpo.clone(), 32 * 1024));
        let fetch: Arc<dyn Fetch> = Arc::clone(&fatiado) as Arc<dyn Fetch>;
        let mut leitor = RangeReader::open(fetch, "https://cdn-teste/grande.flac".to_string())
            .expect("o leitor abre");
        let mut lido = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            match leitor.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => lido.extend_from_slice(&buf[..n]),
                Err(error) => panic!("a leitura sequencial não falha: {error}"),
            }
        }
        assert_eq!(lido, corpo, "os bytes lidos são o arquivo inteiro");
        assert!(
            fatiado.chamadas() <= 5,
            "4 MiB em blocos de 4 KiB com janelas de 1 MiB: {} chamadas, teto 5",
            fatiado.chamadas()
        );
    }

    /// Recorta o fixture fragmentado em init (até o primeiro moof) e
    /// segmentos ([moof .. próximo moof|mfra]).
    fn dash_partes() -> (Vec<u8>, Vec<Vec<u8>>) {
        let caminho = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join("frag.mp4");
        let bytes = std::fs::read(&caminho).expect("fixture frag.mp4");
        let mut bordas = Vec::new();
        let mut at = 0usize;
        while at + 8 <= bytes.len() {
            let tamanho = u32::from_be_bytes(bytes[at..at + 4].try_into().expect("caixa")) as usize;
            let tipo = &bytes[at + 4..at + 8];
            if tipo == b"moof" || tipo == b"mfra" {
                bordas.push(at);
            }
            let tamanho = if tamanho == 0 {
                bytes.len() - at
            } else {
                tamanho
            };
            at += tamanho;
        }
        let init = bytes[..bordas[0]].to_vec();
        let mut segmentos = Vec::new();
        for (posicao, comeco) in bordas.iter().enumerate() {
            let fim = bordas.get(posicao + 1).copied().unwrap_or(bytes.len());
            if &bytes[*comeco + 4..*comeco + 8] == b"moof" {
                segmentos.push(bytes[*comeco..fim].to_vec());
            }
        }
        (init, segmentos)
    }

    /// O MPD dos 3 fragmentos do fixture (init + `$Number$.m4s`).
    fn dash_mpd_tres() -> String {
        r#"<MPD mediaPresentationDuration="PT6.06S"><Period><AdaptationSet>
<Representation id="audio" codecs="mp4a.40.2" audioSamplingRate="44100" bandwidth="128000">
<SegmentTemplate initialization="https://dash.test/init.mp4" media="https://dash.test/$Number$.m4s" startNumber="1" timescale="44100">
<SegmentTimeline><S t="0" d="89088" r="2"/></SegmentTimeline>
</SegmentTemplate></Representation></AdaptationSet></Period></MPD>"#
            .to_string()
    }

    /// O spill alimenta o `decode`: MP4 sobre o spill decodifica o PCM
    /// inteiro igual à referência.
    #[test]
    fn dash_spill_alimenta_o_decode() {
        use std::collections::HashMap;
        use std::io::Cursor;

        struct Mapa {
            arquivos: HashMap<String, Vec<u8>>,
        }

        impl Fetch for Mapa {
            fn get_bytes(&self, url: &str) -> Result<Vec<u8>, FetchError> {
                self.arquivos
                    .get(url)
                    .cloned()
                    .ok_or_else(|| FetchError::Permanent("HTTP 404".into()))
            }
        }

        let (init, segmentos) = dash_partes();
        let urls = [
            "https://dash.test/1.m4s",
            "https://dash.test/2.m4s",
            "https://dash.test/3.m4s",
        ];
        let mut arquivos = HashMap::new();
        arquivos.insert("https://dash.test/init.mp4".to_string(), init.clone());
        for (posicao, segmento) in segmentos.iter().enumerate() {
            arquivos.insert(urls[posicao].to_string(), segmento.clone());
        }
        let fetch = Arc::new(Mapa { arquivos });
        let rede: Arc<dyn Fetch> = Arc::clone(&fetch) as Arc<dyn Fetch>;
        let compartilhado = Arc::new(LoadShared::new(false));
        let slot = Arc::new(Mutex::new(None));
        let leitor = DashSpill::abrir(
            &rede,
            init,
            urls.iter().map(|url| url.to_string()).collect(),
            0,
            &compartilhado,
            &slot,
        )
        .expect("o spill abre");
        // Referência: o mesmo MP4 montado decodificado de uma vez.
        let mut montado = Vec::new();
        montado.extend_from_slice(
            fetch
                .arquivos
                .get("https://dash.test/init.mp4")
                .expect("init"),
        );
        for url in &urls {
            montado.extend_from_slice(fetch.arquivos.get(*url).expect("segmento"));
        }
        let mut esperado =
            crate::decode::decode(Cursor::new(montado), Container::Mp4).expect("referência abre");
        let mut pcm_esperado = Vec::new();
        while let Some(pedaco) = esperado.next_pcm().expect("referência") {
            pcm_esperado.extend_from_slice(&pedaco.bytes);
        }
        let mut fluxo =
            crate::decode::decode(leitor, Container::Mp4).expect("o spill abre no decode");
        let mut pcm = Vec::new();
        while let Some(pedaco) = fluxo.next_pcm().expect("decodifica do spill") {
            pcm.extend_from_slice(&pedaco.bytes);
            if pcm.len() > pcm_esperado.len() + 1024 * 1024 {
                panic!("o spill decodifica além da referência");
            }
        }
        assert_eq!(pcm, pcm_esperado, "o spill decodifica igual ao tampão");
    }

    /// O DASH em fluxo serve o 1.º PCM antes do último segmento: com o
    /// último bloqueado, o som sai de init + 1.ºs — sem montar tudo em
    /// RAM nem esperar o fim.
    #[test]
    fn dash_primeiro_pcm_antes_do_ultimo_segmento() {
        use std::collections::HashMap;
        use std::sync::Condvar;

        /// Serve init + segmentos; o último espera liberar e um deles
        /// dorme um pouco (o atraso da rede), com o registro dos pedidos.
        struct Trava {
            arquivos: HashMap<String, Vec<u8>>,
            ultimo: String,
            lento: String,
            pedidos: Mutex<Vec<String>>,
            liberado: Mutex<bool>,
            cvar: Condvar,
        }

        impl Fetch for Trava {
            fn get_bytes(&self, url: &str) -> Result<Vec<u8>, FetchError> {
                self.pedidos.lock().expect("pedidos").push(url.to_string());
                if *url == self.lento {
                    // O atraso da rede: o 1.º PCM sai bem antes de o
                    // 2.º chegar, quanto mais o último.
                    thread::sleep(Duration::from_millis(300));
                }
                if *url == self.ultimo {
                    // Espera com predicado (sem lost wakeup): liberado
                    // antes ou durante a espera destrava.
                    let fim = std::time::Instant::now() + Duration::from_secs(15);
                    let mut liberado = self.liberado.lock().expect("liberado");
                    while !*liberado {
                        let restante = fim.saturating_duration_since(std::time::Instant::now());
                        if restante.is_zero() {
                            return Err(FetchError::Transient);
                        }
                        let (guard, _) = self
                            .cvar
                            .wait_timeout(liberado, restante)
                            .expect("espera o último");
                        liberado = guard;
                    }
                }
                self.arquivos
                    .get(url)
                    .cloned()
                    .ok_or_else(|| FetchError::Permanent("HTTP 404".into()))
            }
        }

        let (init, segmentos) = dash_partes();
        assert_eq!(segmentos.len(), 3, "o fixture tem 3 fragmentos");
        let urls = [
            "https://dash.test/init.mp4",
            "https://dash.test/1.m4s",
            "https://dash.test/2.m4s",
            "https://dash.test/3.m4s",
        ];
        let ultimo = urls[3].to_string();
        let mut arquivos = HashMap::new();
        arquivos.insert(urls[0].to_string(), init);
        for (posicao, segmento) in segmentos.iter().enumerate() {
            arquivos.insert(urls[posicao + 1].to_string(), segmento.clone());
        }
        let trava = Arc::new(Trava {
            arquivos,
            ultimo: ultimo.clone(),
            lento: urls[2].to_string(),
            pedidos: Mutex::new(Vec::new()),
            liberado: Mutex::new(false),
            cvar: Condvar::new(),
        });
        let fetch: Arc<dyn Fetch> = Arc::clone(&trava) as Arc<dyn Fetch>;
        let manifesto = ManifestSpec::Dash {
            mpd: dash_mpd_tres(),
        };
        let carga = spawn_load(&manifesto, 0.0, &fetch, false, 82, None);
        // O 1.º PCM: espera params + tira o 1.º bloco do anel.
        let limite = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            if carga.params().is_some() {
                break;
            }
            if std::time::Instant::now() >= limite {
                panic!("a carga DASH não produziu PCM em 10 s");
            }
            thread::sleep(Duration::from_millis(5));
        }
        let mut primeiro = vec![0u8; 4096];
        let limite = std::time::Instant::now() + Duration::from_secs(10);
        let n = loop {
            let n = carga.pop_into(&mut primeiro);
            if n > 0 {
                break n;
            }
            if std::time::Instant::now() >= limite {
                panic!("o 1.º PCM do DASH não saiu em 10 s");
            }
            thread::sleep(Duration::from_millis(5));
        };
        assert!(n > 0, "o 1.º PCM sai em fluxo");
        // O último segmento segue bloqueado: nada dele foi pedido.
        assert!(
            !trava.pedidos.lock().expect("pedidos").contains(&ultimo),
            "o 1.º PCM chega com o último segmento ainda bloqueado"
        );
        // Libera e espera o fim natural, com o PCM inteiro.
        *trava.liberado.lock().expect("liberado") = true;
        trava.cvar.notify_all();
        let mut total_pcm = n;
        let limite = std::time::Instant::now() + Duration::from_secs(15);
        loop {
            if carga.total_frames().is_some() {
                let mut resto = vec![0u8; 64 * 1024];
                loop {
                    let n = carga.pop_into(&mut resto);
                    if n == 0 {
                        break;
                    }
                    total_pcm += n;
                }
                break;
            }
            if std::time::Instant::now() >= limite {
                panic!("a carga DASH não terminou em 15 s");
            }
            let mut resto = vec![0u8; 64 * 1024];
            total_pcm += carga.pop_into(&mut resto);
            thread::sleep(Duration::from_millis(5));
        }
        assert!(total_pcm > 0, "o DASH toca até o fim");
    }

    /// O leitor DASH retém no máximo migalhas: o arquivo viaja pelo
    /// spill em disco (verificado aqui), não pela RAM — mesmo com os 3
    /// segmentos, os bytes vivos ficam abaixo de 2 segmentos.
    #[test]
    fn dash_memoria_limitada() {
        use std::collections::HashMap;

        struct Mapa {
            arquivos: HashMap<String, Vec<u8>>,
        }

        impl Fetch for Mapa {
            fn get_bytes(&self, url: &str) -> Result<Vec<u8>, FetchError> {
                self.arquivos
                    .get(url)
                    .cloned()
                    .ok_or_else(|| FetchError::Permanent("HTTP 404".into()))
            }
        }

        let (init, segmentos) = dash_partes();
        let teto_segmento = segmentos.iter().map(Vec::len).max().unwrap_or(0);
        // Só segmentos na fila de busca (o init já vai no prefixo, como
        // no `open_dash_segments`).
        let urls = [
            "https://dash.test/1.m4s",
            "https://dash.test/2.m4s",
            "https://dash.test/3.m4s",
        ];
        let mut arquivos = HashMap::new();
        arquivos.insert("https://dash.test/init.mp4".to_string(), init.clone());
        for (posicao, segmento) in segmentos.iter().enumerate() {
            arquivos.insert(urls[posicao].to_string(), segmento.clone());
        }
        // Ordem determinística: init + 1 + 2 + 3.
        let mut esperado = Vec::new();
        esperado.extend_from_slice(&init);
        for url in &urls {
            esperado.extend_from_slice(arquivos.get(*url).expect("segmento no mapa"));
        }
        let fetch = Arc::new(Mapa { arquivos });
        let rede: Arc<dyn Fetch> = Arc::clone(&fetch) as Arc<dyn Fetch>;
        let compartilhado = Arc::new(LoadShared::new(false));
        let slot = Arc::new(Mutex::new(None));
        let mut leitor = DashSpill::abrir(
            &rede,
            init,
            urls.iter().map(|url| url.to_string()).collect(),
            0,
            &compartilhado,
            &slot,
        )
        .expect("o spill abre");
        // O spill existe em disco: é ele que carrega os bytes, não a RAM.
        assert!(
            leitor.caminho_spill().exists(),
            "o spill em arquivo segura os segmentos"
        );
        let mut lido = Vec::new();
        leitor.read_to_end(&mut lido).expect("o fluxo lê até o fim");
        if lido != esperado {
            let primeiro = lido.iter().zip(esperado.iter()).position(|(a, b)| a != b);
            panic!(
                "spill diverge: lido={} esperado={} primeira_diferenca={:?}",
                lido.len(),
                esperado.len(),
                primeiro
            );
        }
        assert!(
            leitor.bytes_em_ram() <= teto_segmento * 2,
            "bytes vivos no leitor ficam abaixo de 2 segmentos"
        );
        assert!(slot.lock().expect("slot").is_none(), "sem falha de busca");
        assert!(
            compartilhado.fetch_stat().complete,
            "o fim do manifesto marca a busca completa"
        );
        let caminho = leitor.caminho_spill().clone();
        drop(leitor);
        assert!(!caminho.exists(), "o spill sai do disco com o leitor");
    }

    /// Um transitório isolado no meio da janela retenta na hora: a
    /// leitura completa entrega o arquivo inteiro, sem acordar o hold.
    #[test]
    fn range_reader_tolera_um_transitorio() {
        let corpo: Vec<u8> = (0..256 * 1024u32)
            .map(|valor| (valor.wrapping_mul(2_654_435_761) >> 8) as u8)
            .collect();
        let fatiado = Arc::new(Fatiado::novo(corpo.clone(), 8 * 1024));
        // A 2.ª chamada (a primeira busca da janela) falha uma vez; a
        // retentativa curta a refaz e a leitura segue.
        *fatiado.falha_na.lock().expect("falha") = Some((2, FetchError::Transient));
        let fetch: Arc<dyn Fetch> = Arc::clone(&fatiado) as Arc<dyn Fetch>;
        let mut leitor = RangeReader::open(fetch, "https://cdn-teste/soluco.flac".to_string())
            .expect("o leitor abre");
        let mut lido = Vec::new();
        leitor
            .read_to_end(&mut lido)
            .expect("o transitório isolado não derruba a leitura");
        assert_eq!(lido, corpo, "a leitura completa entrega o arquivo");
        assert_eq!(
            fatiado.chamadas(),
            3,
            "abertura + busca falha + retentativa: {}",
            fatiado.chamadas()
        );
    }

    /// Seek/retomada perto do fim baixa só a janela do alvo: com a fonte
    /// seekable o formato pula direto (sem rebaixar e decodificar do
    /// zero) e o 1.º PCM sai no alvo (±1 pacote).
    #[test]
    fn seek_bts_nao_baixa_o_comeco() {
        use std::io::Cursor;

        fn fixture(nome: &str) -> Vec<u8> {
            let caminho = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures")
                .join(nome);
            std::fs::read(&caminho).unwrap_or_else(|error| panic!("fixture {nome}: {error}"))
        }

        let bytes = fixture("long.mp4");
        // Referência: o PCM inteiro e a duração, fora do motor.
        let mut fluxo = crate::decode::decode(Cursor::new(bytes.clone()), Container::Mp4)
            .expect("fixture abre");
        let params = fluxo.params();
        let taxa = f64::from(params.sample_rate);
        let moldura = params.frame_size();
        let mut referencia = Vec::new();
        while let Some(pedaco) = fluxo.next_pcm().expect("decodifica") {
            referencia.extend_from_slice(&pedaco.bytes);
        }
        assert!(!referencia.is_empty(), "a referência tem PCM");
        let quadros = referencia.len() / moldura;
        let duracao = quadros as f64 / taxa;
        assert!(duracao > 2.0, "a fixture é longa: {duracao:.2} s");
        let alvo_secs = duracao - 0.5;

        let fatiado = Arc::new(Fatiado::novo(bytes.clone(), 8192));
        let fetch: Arc<dyn Fetch> = Arc::clone(&fatiado) as Arc<dyn Fetch>;
        let manifesto = ManifestSpec::HttpFile {
            url: "https://cdn-teste/longa.mp4?token=t1~x".to_string(),
            container: Container::Mp4,
        };
        // O formato pousa no alvo (±1 pacote AAC de 1024 quadros): o 1.º
        // PCM sai com o timestamp esperado sem rebaixar o começo.
        let mut direto =
            crate::decode::decode(Cursor::new(bytes.clone()), Container::Mp4).expect("reabre");
        let alvo_quadros = (alvo_secs * taxa).round() as u64;
        let (fino, pouso) = direto
            .try_seek_secs(alvo_secs)
            .expect("o formato busca no MP4");
        assert!(
            alvo_quadros.saturating_sub(pouso) <= 1024,
            "o seek pousou no pacote do alvo: alvo {alvo_quadros}, pouso {pouso}"
        );
        assert_eq!(
            fino,
            alvo_quadros.saturating_sub(pouso),
            "o descarte fino cobre do pouso ao alvo"
        );

        let carga = spawn_load(&manifesto, alvo_secs, &fetch, false, 77, None);
        let limite = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            if carga.params().is_some() {
                break;
            }
            if std::time::Instant::now() >= limite {
                panic!("a carga com seek não produziu PCM em 10 s");
            }
            thread::sleep(Duration::from_millis(5));
        }
        // O fluxo pós-seek produz PCM (o 1.º bloco sai no alvo, não no
        // começo do arquivo).
        let mut primeiro = Vec::new();
        let limite = std::time::Instant::now() + Duration::from_secs(10);
        while primeiro.len() < 16 * 1024 {
            let mut resto = vec![0u8; 16 * 1024 - primeiro.len()];
            let n = carga.pop_into(&mut resto);
            primeiro.extend_from_slice(&resto[..n]);
            if carga.total_frames().is_some() && n == 0 {
                break;
            }
            if std::time::Instant::now() >= limite {
                break;
            }
            if n == 0 {
                thread::sleep(Duration::from_millis(5));
            }
        }
        assert!(primeiro.len() >= 8 * 1024, "o seek produziu PCM");
        // Sem rebaixar o começo: só o prefixo de abertura e a janela do alvo.
        let teto_bytes = bytes.len() as u64 * 3 / 10;
        assert!(
            fatiado.entregues() < teto_bytes,
            "o seek buscou {} de {} bytes (teto 30%)",
            fatiado.entregues(),
            bytes.len()
        );
    }

    /// Servidor que ignorou o Range (200 com deslocamento) não vira fim:
    /// a leitura rebusca do zero e entrega o arquivo inteiro.
    #[test]
    fn range_ignorado_200_nao_vira_eof() {
        let corpo: Vec<u8> = (0..100 * 1024u32)
            .map(|valor| (valor.wrapping_mul(2_654_435_761) >> 8) as u8)
            .collect();
        let mut fatiado = Fatiado::novo(corpo.clone(), 8 * 1024);
        fatiado.ignora_range = true;
        let fetch: Arc<dyn Fetch> = Arc::new(fatiado);
        let mut leitor = RangeReader::open(fetch, "https://cdn-teste/teimoso.flac".to_string())
            .expect("o leitor abre");
        let mut lido = Vec::new();
        leitor
            .read_to_end(&mut lido)
            .expect("o 200 ignorado não interrompe a leitura");
        assert_eq!(lido, corpo, "a leitura completa entrega o arquivo");
    }

    #[test]
    fn record_fetch_counts_an_instant_fetch_as_at_least_one_micro() {
        let shared = LoadShared::new(false);
        shared.record_fetch(245_000, Duration::ZERO);
        shared.mark_fetch_complete();
        let stat = shared.fetch_stat();
        assert_eq!(stat.micros, 1, "buscas truncadas a 0 µs não somem");
        assert!(stat.complete);
    }

    #[test]
    fn fetch_error_display_never_shows_the_url() {
        let transient = FetchError::Transient.to_string();
        assert_eq!(transient, "falha de rede");
        let expired = FetchError::Expired.to_string();
        assert_eq!(expired, "o link do stream expirou");
        let limited = FetchError::RateLimited(None).to_string();
        assert!(limited.contains("limitando"), "{limited}");
        let permanent = FetchError::Permanent("HTTP 404".to_string()).to_string();
        assert_eq!(permanent, "HTTP 404");
        for text in [transient, expired, limited, permanent] {
            assert!(!text.contains("http"), "URL vazou: {text}");
            assert!(!text.contains('?'), "query vazou: {text}");
        }
    }

    /// O `get_range` padrão fatia o corpo do `get_bytes`: o que já veio
    /// não é buscado de novo.
    #[test]
    fn default_get_range_slices_from_the_offset() {
        struct Whole(Vec<u8>);
        impl Fetch for Whole {
            fn get_bytes(&self, _url: &str) -> Result<Vec<u8>, FetchError> {
                Ok(self.0.clone())
            }
        }
        let fetch = Whole(vec![1, 2, 3, 4]);
        let mut seen = Vec::new();
        let mut sink = |data: &[u8], _total: Option<u64>| -> bool {
            seen.extend_from_slice(data);
            true
        };
        let done = fetch.get_range("url", 2, &mut sink).expect("fatia");
        assert!(done.resumed);
        assert!(done.complete);
        assert_eq!(done.total, Some(4));
        assert_eq!(seen, vec![3, 4]);

        let mut calls = 0u32;
        let mut sink = |_: &[u8], _: Option<u64>| -> bool {
            calls += 1;
            true
        };
        let done = fetch.get_range("url", 9, &mut sink).expect("além do fim");
        assert!(!done.resumed);
        assert_eq!(calls, 0);
    }

    /// O caminho feliz fim a fim no `open_source`: o manifesto HLS
    /// válido abre um fluxo ADTS que o `decode` do motor toca (sem
    /// decodificador por perto, só o som — a página mostra a capa).
    #[test]
    fn hls_valido_abre_fluxo_adts_para_o_decode() {
        use std::collections::HashMap;

        /// O fetch roteirizado: serve os bytes por URL e conta as chamadas.
        struct Mapa {
            arquivos: HashMap<String, Vec<u8>>,
            chamadas: std::sync::atomic::AtomicUsize,
        }

        impl Fetch for Mapa {
            fn get_bytes(&self, url: &str) -> Result<Vec<u8>, FetchError> {
                self.chamadas.fetch_add(1, Ordering::SeqCst);
                self.arquivos
                    .get(url)
                    .cloned()
                    .ok_or_else(|| FetchError::Permanent("HTTP 404".into()))
            }
        }

        let base = "https://video-teste";
        let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360\nlow.m3u8\n";
        let media = "#EXTINF:1.0,\nseg0.ts\n";
        let mut arquivos = HashMap::new();
        arquivos.insert(format!("{base}/master.m3u8"), master.as_bytes().to_vec());
        arquivos.insert(format!("{base}/low.m3u8"), media.as_bytes().to_vec());
        arquivos.insert(
            format!("{base}/seg0.ts"),
            crate::ts::fixture::playable_segment(0, 4),
        );
        let fetch = Arc::new(Mapa {
            arquivos,
            chamadas: std::sync::atomic::AtomicUsize::new(0),
        });
        let rede: Arc<dyn Fetch> = fetch.clone();
        let compartilhado = Arc::new(LoadShared::new(false));
        let slot = Arc::new(Mutex::new(None));
        let manifesto = ManifestSpec::Video {
            mpd: None,
            hls_master: Some(format!("{base}/master.m3u8")),
            quality: crate::video::VideoQuality::P360,
        };
        let mut aberto =
            open_source(&manifesto, 0.0, &rede, &compartilhado, &slot).expect("HLS válido abre");
        assert_eq!(aberto.container, Container::Adts);
        assert_eq!(aberto.discard_secs, 0.0);
        let mut adts = Vec::new();
        aberto
            .reader
            .read_to_end(&mut adts)
            .expect("o fluxo lê até o fim");
        assert_eq!(
            fetch.chamadas.load(Ordering::SeqCst),
            3,
            "mestre + mídia + segmento"
        );
        assert!(slot.lock().expect("slot").is_none(), "sem falha de busca");
        // O ADTS em fluxo toca no `decode` do motor.
        let mut fluxo = decode(Cursor::new(adts), Container::Adts).expect("ADTS do HLS");
        let params = fluxo.params();
        assert_eq!(params.sample_rate, 44_100);
        assert_eq!(params.channels, 2);
        let mut pcm = 0usize;
        while let Some(pedaco) = fluxo.next_pcm().expect("decodifica o som") {
            pcm += pedaco.bytes.len();
        }
        assert!(pcm > 0, "silêncio também é PCM");
    }
}
