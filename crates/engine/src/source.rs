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

/// Janela do leitor por `Range` (BTS): cada bloco buscado à frente tem no
/// máximo isso — 8 MiB custam 9 requisições.
const JANELA_BYTES: u64 = 1024 * 1024;
/// Espera entre retentativas curtas de um transitório isolado dentro da
/// mesma janela (o hold com backoff vale para o que persiste).
const RETRY_CURTA: Duration = Duration::from_millis(100);
/// Teto por bloco do canal (o `MAX_SEGMENT_BYTES` do Talune): um segmento
/// DASH além disso nunca entra no canal — vira recusa definitiva.
const TETO_BLOCO_BYTES: u64 = 64 * 1024 * 1024;
/// Largura do canal entre a busca e a leitura (o `mpsc(3)` do Talune): a
/// thread de busca pede blocos à frente e o decoder nunca espera a rede a
/// cada leitura — só nos saltos para o ainda não buscado.
const LARGURA_CANAL: usize = 3;
/// Espera por um bloco no canal antes de rechecar o cancelamento.
const ESPERA_BLOCO: Duration = Duration::from_millis(20);

/// O que a thread de busca pede à frente: janelas de `Range` (BTS, acesso
/// aleatório barato) ou segmentos do MPD em série (DASH).
#[derive(Clone)]
enum PlanoBusca {
    /// Arquivo único por URL: blocos `[cursor, cursor + JANELA)`.
    Janelas { url: String },
    /// DASH: `urls[k]` na ordem, concatenados após o prefixo.
    Segmentos { urls: Vec<String> },
}

/// O próximo bloco que a thread de busca pede.
enum Proximo {
    /// BTS: deslocamento absoluto do bloco.
    Deslocamento(u64),
    /// DASH: índice do segmento na lista.
    Segmento(usize),
}

/// O que a thread de busca entrega no canal, sempre na ordem.
enum MsgBusca {
    /// Bloco com o `inicio` absoluto e o total anunciado até aqui (`seg`
    /// é o índice do segmento; `None` no BTS).
    Bloco {
        inicio: u64,
        total: Option<u64>,
        seg: Option<usize>,
        bytes: Vec<u8>,
    },
    /// Não há mais blocos (fim do manifesto ou do arquivo).
    Fim,
    /// A busca falhou (a classe já está no slot do leitor).
    Erro,
}

/// Leitor seekable progressivo sobre o [`Fetch`]: uma thread de busca pede
/// blocos à frente (janelas de `Range` no BTS, segmentos do MPD no DASH) e
/// entrega num canal limitado ([`LARGURA_CANAL`], como o `mpsc(3)` do
/// Talune) — o decoder consome do canal e nunca espera a rede a cada
/// leitura. O mesmo leitor serve os dois manifestos, sem `read_to_end` do
/// arquivo todo: o BTS lê janelas, o DASH concatena segmentos.
///
/// A memória fica limitada ao canal: o começo retido ([`prefixo`], a 1.ª
/// janela no BTS e o init (+ o segmento do seek) no DASH, onde o `moov`
/// mora e para onde o demuxer volta) mais o bloco em consumo. O resto é
/// descartado ao consumir — um seek para trás no já descartado reinicia a
/// busca no alvo (BTS pula o furo com `Range`; DASH recomeça no segmento
/// do alvo pelo [`mapa`]).
pub struct RangeReader {
    fetch: Arc<dyn Fetch>,
    plano: PlanoBusca,
    /// O começo retido (nunca descartado).
    prefixo: Vec<u8>,
    /// O bloco em consumo: bytes a partir de `bloco_base`.
    bloco: Vec<u8>,
    bloco_base: u64,
    /// DASH: onde cada segmento buscado começa (`(inicio, índice)`), para
    /// o seek reiniciar a busca no segmento do alvo.
    mapa: Vec<(u64, usize)>,
    /// DASH: o índice do primeiro segmento buscado (o prefixo de um seek
    /// já contém o segmento do alvo).
    seg_inicial: usize,
    /// Posição de leitura.
    pos: u64,
    /// Um-passado-do-último byte buscado (prefixo + blocos do canal).
    fim: u64,
    /// O manifesto esgotou (não há mais blocos a buscar).
    eof: bool,
    /// Total anunciado pelo servidor, quando ele o disse.
    total: Option<u64>,
    /// O canal da busca (trocado a cada reinício: a thread velha morre no
    /// envio para o canal abandonado). O `Mutex` é só para o `Sync` do
    /// `Opened`: o leitor anda numa thread só.
    rx: Mutex<Option<std::sync::mpsc::Receiver<MsgBusca>>>,
    /// A busca ainda não disparada: o fio só nasce na primeira falta
    /// (`puxar`) ou no primeiro reinício — um seek antes de qualquer
    /// leitura além do prefixo nunca busca o começo.
    pendente: Option<(Proximo, u64)>,
    /// Para a thread de busca no `Drop` sem cancelar a carga.
    busca_cancelada: Arc<AtomicBool>,
    /// Contabilidade do medidor (só na carga; o teste abre sem).
    shared: Arc<LoadShared>,
    /// A última falha de busca, para o carregador classificar.
    slot: Arc<Mutex<Option<FetchError>>>,
}

impl RangeReader {
    /// Abre o leitor sem carga (testes): aprende o total anunciado e
    /// aquece o prefixo com o primeiro pedaço; a thread de busca pede o
    /// resto à frente num canal limitado.
    pub fn open(fetch: Arc<dyn Fetch>, url: String) -> Result<Self, FetchError> {
        let shared = Arc::new(LoadShared::new(false));
        let slot = Arc::new(Mutex::new(None));
        Self::abrir_janelas(fetch, url, &shared, &slot)
    }

    /// Abre o leitor na carga: contabiliza os blocos no medidor e
    /// classifica as falhas no slot, como o leitor de DASH.
    pub(crate) fn open_shared(
        fetch: &Arc<dyn Fetch>,
        url: String,
        shared: &Arc<LoadShared>,
        slot: &Arc<Mutex<Option<FetchError>>>,
    ) -> Result<Self, LoadError> {
        Self::abrir_janelas(Arc::clone(fetch), url, shared, slot).map_err(fetch_error)
    }

    /// Abre o BTS: aprende o total anunciado e aquece o prefixo com o
    /// primeiro pedaço (o `sink` recusa de cara, mas o entregue já fica
    /// retido); a thread pede o resto à frente.
    fn abrir_janelas(
        fetch: Arc<dyn Fetch>,
        url: String,
        shared: &Arc<LoadShared>,
        slot: &Arc<Mutex<Option<FetchError>>>,
    ) -> Result<Self, FetchError> {
        // Aprende o total anunciado e aquece o prefixo: o `sink` recusa de
        // cara, mas o pedaço entregue já fica no cache.
        let comeco = std::time::Instant::now();
        let mut total = None;
        let mut prefixo = Vec::new();
        let mut sink = |data: &[u8], anunciado: Option<u64>| -> bool {
            total = total.or(anunciado);
            if prefixo.is_empty() {
                prefixo.extend_from_slice(data);
            }
            false
        };
        fetch.get_range(&url, 0, &mut sink)?;
        prefixo.truncate(JANELA_BYTES as usize);
        let servidos = prefixo.len();
        shared.record_fetch(servidos, comeco.elapsed());
        Ok(Self::montar(
            fetch,
            PlanoBusca::Janelas { url },
            prefixo,
            Proximo::Deslocamento(servidos as u64),
            total,
            Vec::new(),
            0,
            shared,
            slot,
        ))
    }

    /// Monta o leitor DASH: o prefixo (init + segmento do seek, se há) já
    /// veio na abertura; a thread pede os segmentos seguintes à frente.
    /// Não faz I/O: o chamador buscou o prefixo.
    fn abrir_segmentos(
        fetch: &Arc<dyn Fetch>,
        prefixo: Vec<u8>,
        urls: Vec<String>,
        proximo: usize,
        mapa: Vec<(u64, usize)>,
        shared: &Arc<LoadShared>,
        slot: &Arc<Mutex<Option<FetchError>>>,
    ) -> Self {
        Self::montar(
            Arc::clone(fetch),
            PlanoBusca::Segmentos { urls },
            prefixo,
            Proximo::Segmento(proximo),
            None,
            mapa,
            proximo,
            shared,
            slot,
        )
    }

    /// Monta o leitor e dispara a thread de busca do `proximo` bloco.
    #[allow(clippy::too_many_arguments)]
    fn montar(
        fetch: Arc<dyn Fetch>,
        plano: PlanoBusca,
        prefixo: Vec<u8>,
        proximo: Proximo,
        total: Option<u64>,
        mapa: Vec<(u64, usize)>,
        seg_inicial: usize,
        shared: &Arc<LoadShared>,
        slot: &Arc<Mutex<Option<FetchError>>>,
    ) -> Self {
        let fim = prefixo.len() as u64;
        Self {
            fetch,
            plano,
            prefixo,
            bloco: Vec::new(),
            bloco_base: fim,
            mapa,
            seg_inicial,
            pos: 0,
            fim,
            eof: false,
            total,
            rx: Mutex::new(None),
            // O fio nasce na primeira falta: um seek antes disso nunca
            // busca o começo (o seek do `decode` para o alvo, por exemplo).
            pendente: Some((proximo, fim)),
            busca_cancelada: Arc::new(AtomicBool::new(false)),
            shared: Arc::clone(shared),
            slot: Arc::clone(slot),
        }
    }

    /// Nasce a thread de busca do `proximo` bloco com um canal novo (a
    /// thread velha, se há, morre no envio para o canal trocado).
    fn garantir_fio(&mut self, proximo: Proximo, cursor: u64) {
        let (tx, rx) = std::sync::mpsc::sync_channel(LARGURA_CANAL);
        *self.rx.lock().expect("canal envenenado") = Some(rx);
        self.pendente = None;
        gerar_busca(
            &self.fetch,
            self.plano.clone(),
            proximo,
            cursor,
            self.total,
            &self.shared,
            &self.slot,
            &self.busca_cancelada,
            tx,
        );
    }

    /// Reinicia a busca num novo alvo (o seek): dispara outra thread do
    /// alvo com um canal novo — o BTS pula o furo com `Range`, o DASH
    /// recomeça no segmento do alvo.
    fn reiniciar(&mut self, proximo: Proximo, cursor: u64) {
        self.bloco.clear();
        self.bloco_base = cursor;
        self.fim = cursor;
        self.eof = false;
        self.garantir_fio(proximo, cursor);
    }

    /// DASH: recomeça a busca no segmento que contém a posição (o alvo de
    /// um seek para trás no já descartado): os blocos até ele são
    /// descartados na chegada.
    fn reiniciar_no_segmento(&mut self) {
        let alvo = self.pos;
        let (inicio, seg) = self
            .mapa
            .iter()
            .rev()
            .find(|(comeco, _)| *comeco <= alvo)
            .copied()
            .unwrap_or((self.prefixo.len() as u64, self.seg_inicial));
        self.reiniciar(Proximo::Segmento(seg), inicio);
    }

    /// Não há mais bytes a buscar (só na carga).
    fn marca_fim(&self) {
        self.shared.mark_fetch_complete();
    }

    /// Bytes vivos em RAM neste leitor, fora o que já foi ao canal (só
    /// teste): o começo retido mais o bloco em consumo.
    #[cfg(test)]
    fn bytes_em_ram(&self) -> usize {
        self.prefixo.len() + self.bloco.len()
    }

    /// Espera o próximo bloco do canal: `Ok(true)` entregou, `Ok(false)`
    /// é o fim do manifesto. Blocos que terminam antes da posição (o
    /// resto de um reinício DASH) são descartados sem guardar. Na
    /// primeira falta, nasce aqui a thread de busca.
    fn puxar(&mut self) -> io::Result<bool> {
        if let Some((proximo, cursor)) = self.pendente.take() {
            self.garantir_fio(proximo, cursor);
        }
        loop {
            if self.shared.is_cancelled() {
                return Err(io::Error::new(
                    io::ErrorKind::ConnectionAborted,
                    "carga cancelada",
                ));
            }
            let guarda = self.rx.lock().expect("canal envenenado");
            let rx = guarda.as_ref().expect("o fio nasce antes de puxar");
            match rx.recv_timeout(ESPERA_BLOCO) {
                Ok(MsgBusca::Bloco {
                    inicio,
                    total,
                    seg,
                    bytes,
                }) => {
                    self.total = self.total.or(total);
                    let tamanho = bytes.len() as u64;
                    if inicio + tamanho <= self.pos {
                        // Resto do reinício: já passou.
                        self.fim = inicio + tamanho;
                        if let Some(seg) = seg {
                            self.mapa.push((inicio, seg));
                        }
                        continue;
                    }
                    self.bloco = bytes;
                    self.bloco_base = inicio;
                    self.fim = inicio + tamanho;
                    if let Some(seg) = seg {
                        self.mapa.push((inicio, seg));
                    }
                    return Ok(true);
                }
                Ok(MsgBusca::Fim) => {
                    self.eof = true;
                    return Ok(false);
                }
                Ok(MsgBusca::Erro) => {
                    return Err(io::Error::new(
                        io::ErrorKind::ConnectionAborted,
                        "a busca do bloco falhou",
                    ));
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    if self.shared.is_cancelled() {
                        return Err(io::Error::new(
                            io::ErrorKind::ConnectionAborted,
                            "carga cancelada",
                        ));
                    }
                    return Err(io::Error::new(
                        io::ErrorKind::ConnectionAborted,
                        "a busca terminou sem entregar o bloco",
                    ));
                }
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
        if let Some(total) = self.total
            && self.pos >= total
        {
            self.marca_fim();
            return Ok(0);
        }
        loop {
            // O começo retido e o bloco em consumo servem sem rede.
            if (self.pos as usize) < self.prefixo.len() {
                let toma = buf.len().min(self.prefixo.len() - self.pos as usize);
                buf[..toma]
                    .copy_from_slice(&self.prefixo[self.pos as usize..self.pos as usize + toma]);
                self.pos += toma as u64;
                return Ok(toma);
            }
            if !self.bloco.is_empty()
                && self.pos >= self.bloco_base
                && self.pos < self.bloco_base + self.bloco.len() as u64
            {
                let inicio = (self.pos - self.bloco_base) as usize;
                let toma = buf.len().min(self.bloco.len() - inicio);
                buf[..toma].copy_from_slice(&self.bloco[inicio..inicio + toma]);
                self.pos += toma as u64;
                return Ok(toma);
            }
            // Fim do manifesto: sem mais blocos.
            if self.pos == self.fim && self.eof {
                self.marca_fim();
                return Ok(0);
            }
            // Salto além do buscado ou furo no já descartado: o BTS pula
            // o furo com `Range` (acesso aleatório); o DASH para a frente
            // espera a série chegar, e para trás recomeça no segmento do
            // alvo.
            if self.pos != self.fim {
                match &self.plano {
                    PlanoBusca::Janelas { .. } => {
                        self.reiniciar(Proximo::Deslocamento(self.pos), self.pos);
                        continue;
                    }
                    PlanoBusca::Segmentos { .. } if self.pos < self.fim => {
                        self.reiniciar_no_segmento();
                        continue;
                    }
                    PlanoBusca::Segmentos { .. } => {}
                }
            }
            // O próximo bloco (a thread busca à frente; aqui só espera).
            if !self.puxar()? {
                self.marca_fim();
                return Ok(0);
            }
        }
    }
}

impl Seek for RangeReader {
    fn seek(&mut self, posicao: SeekFrom) -> io::Result<u64> {
        let alvo = match posicao {
            SeekFrom::Start(alvo) => Some(alvo),
            SeekFrom::Current(desloca) => self.pos.checked_add_signed(desloca),
            SeekFrom::End(desloca) => match &self.plano {
                // Total desconhecido (DASH): o demuxer usa o teto para
                // podar a varredura de caixas; as leituras além do fim
                // real dão EOF quando o manifesto esgota.
                PlanoBusca::Segmentos { .. } => self
                    .total
                    .and_then(|total| total.checked_add_signed(desloca))
                    .or_else(|| u64::MAX.checked_add_signed(desloca)),
                PlanoBusca::Janelas { .. } => self
                    .total
                    .and_then(|total| total.checked_add_signed(desloca)),
            },
        };
        match alvo {
            Some(alvo) => {
                // O reinício é preguiçoso, na próxima leitura: a dança do
                // `decode` (`End` para o total e volta ao zero) não
                // rebusca nada.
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

impl Drop for RangeReader {
    fn drop(&mut self) {
        // Para a thread de busca sem envenenar a carga: acorda a
        // estacionada e marca o flag próprio — a falha real da carga
        // segue para o `fail_load` (o `cancel` aqui a esconderia).
        self.busca_cancelada.store(true, Ordering::SeqCst);
        self.shared.despertar();
    }
}

/// Dispara a thread que pede blocos à frente e alimenta o canal: ela morre
/// no canal trocado (seek), no cancelamento da carga ou no fim do
/// manifesto. A leitura nunca toca a rede — só espera o canal.
#[allow(clippy::too_many_arguments)]
fn gerar_busca(
    fetch: &Arc<dyn Fetch>,
    plano: PlanoBusca,
    proximo: Proximo,
    cursor: u64,
    total: Option<u64>,
    shared: &Arc<LoadShared>,
    slot: &Arc<Mutex<Option<FetchError>>>,
    cancelada: &Arc<AtomicBool>,
    tx: std::sync::mpsc::SyncSender<MsgBusca>,
) {
    let fetch = Arc::clone(fetch);
    let shared = Arc::clone(shared);
    let slot = Arc::clone(slot);
    let cancelada = Arc::clone(cancelada);
    thread::Builder::new()
        .name("tidalgpui-engine-busca".to_string())
        .spawn(move || {
            fio_busca(
                fetch, plano, proximo, cursor, total, shared, slot, cancelada, tx,
            );
        })
        .expect("thread da busca");
}

/// Corpo da thread de busca: pede blocos em série (janelas contíguas no
/// BTS — o cache grava por janelas contíguas —, segmentos na ordem no
/// DASH) e empurra no canal limitado. Erros classificam no slot e viajam
/// como [`MsgBusca::Erro`].
#[allow(clippy::too_many_arguments)]
fn fio_busca(
    fetch: Arc<dyn Fetch>,
    plano: PlanoBusca,
    mut proximo: Proximo,
    mut cursor: u64,
    mut total: Option<u64>,
    shared: Arc<LoadShared>,
    slot: Arc<Mutex<Option<FetchError>>>,
    cancelada: Arc<AtomicBool>,
    tx: std::sync::mpsc::SyncSender<MsgBusca>,
) {
    let encerra = |shared: &Arc<LoadShared>, tx: &std::sync::mpsc::SyncSender<MsgBusca>| {
        shared.mark_fetch_complete();
        let _ = tx.send(MsgBusca::Fim);
    };
    let falha = |slot: &Arc<Mutex<Option<FetchError>>>,
                 tx: &std::sync::mpsc::SyncSender<MsgBusca>,
                 error: FetchError| {
        if let Ok(mut slot) = slot.lock() {
            *slot = Some(error);
        }
        let _ = tx.send(MsgBusca::Erro);
    };
    loop {
        if cancelada.load(Ordering::SeqCst) || shared.is_cancelled() {
            break;
        }
        // Estacionado (pausado antes de começar): espera sem CPU nem rede.
        if !shared.wait_unparked() || cancelada.load(Ordering::SeqCst) {
            break;
        }
        match proximo {
            Proximo::Deslocamento(desloc) => {
                let PlanoBusca::Janelas { url } = &plano else {
                    break;
                };
                if desloc >= total.unwrap_or(u64::MAX) {
                    encerra(&shared, &tx);
                    break;
                }
                let comeco = Instant::now();
                match busca_janela(&fetch, url, desloc, JANELA_BYTES) {
                    Err(error) => {
                        falha(&slot, &tx, error);
                        break;
                    }
                    Ok((bytes, anunciado)) => {
                        total = total.or(anunciado);
                        if bytes.is_empty() {
                            // Além do fim real (o total mentiu): fim.
                            encerra(&shared, &tx);
                            break;
                        }
                        let tamanho = bytes.len();
                        shared.record_fetch(tamanho, comeco.elapsed());
                        let inicio = desloc;
                        cursor = desloc + tamanho as u64;
                        if tx
                            .send(MsgBusca::Bloco {
                                inicio,
                                total,
                                seg: None,
                                bytes,
                            })
                            .is_err()
                        {
                            break;
                        }
                        proximo = Proximo::Deslocamento(cursor);
                    }
                }
            }
            Proximo::Segmento(indice) => {
                let PlanoBusca::Segmentos { urls } = &plano else {
                    break;
                };
                let Some(url) = urls.get(indice).cloned() else {
                    encerra(&shared, &tx);
                    break;
                };
                let comeco = Instant::now();
                match fetch.get_bytes(&url) {
                    Err(error) => {
                        falha(&slot, &tx, error);
                        break;
                    }
                    Ok(bytes) => {
                        if bytes.len() as u64 > TETO_BLOCO_BYTES {
                            falha(
                                &slot,
                                &tx,
                                FetchError::Permanent(
                                    "segmento grande demais para o fluxo".to_string(),
                                ),
                            );
                            break;
                        }
                        if bytes.is_empty() {
                            proximo = Proximo::Segmento(indice + 1);
                            continue;
                        }
                        let tamanho = bytes.len();
                        shared.record_fetch(tamanho, comeco.elapsed());
                        let inicio = cursor;
                        cursor += tamanho as u64;
                        if tx
                            .send(MsgBusca::Bloco {
                                inicio,
                                total,
                                seg: Some(indice),
                                bytes,
                            })
                            .is_err()
                        {
                            break;
                        }
                        proximo = Proximo::Segmento(indice + 1);
                    }
                }
            }
        }
    }
}

/// Busca `[desloc, desloc + tamanho)` por [`Fetch::get_range`]: um
/// transitório isolado retenta na hora (até duas vezes) antes de virar
/// erro da carga; um 200 com deslocamento (o servidor ignorou o `Range`)
/// rebusca do zero descartando o que já passou — nunca vira fim
/// prematuro. Devolve os bytes e o total anunciado — vazio é EOF.
fn busca_janela(
    fetch: &Arc<dyn Fetch>,
    url: &str,
    desloc: u64,
    tamanho: u64,
) -> Result<(Vec<u8>, Option<u64>), FetchError> {
    let mut tentativa = 0u32;
    loop {
        let mut total = None;
        let mut recebidos = Vec::new();
        let mut livre = tamanho.max(1) as usize;
        let resultado = fetch.get_range(url, desloc, &mut |data: &[u8], anunciado: Option<u64>| {
            total = total.or(anunciado);
            let toma = data.len().min(livre);
            recebidos.extend_from_slice(&data[..toma]);
            livre -= toma;
            livre > 0
        });
        match resultado {
            Err(FetchError::Transient) if tentativa < 2 => {
                // Soluço isolado: espera curta e tenta de novo no mesmo
                // bloco, sem acordar o hold.
                tentativa += 1;
                std::thread::sleep(RETRY_CURTA);
                continue;
            }
            Err(error) => return Err(error),
            Ok(feito) => {
                let anunciado = total.or(feito.total);
                if !feito.resumed && desloc > 0 {
                    // O servidor ignorou o `Range`: o corpo veio do zero
                    // — rebusca do começo descartando o que já passou (ou
                    // o transitório, nunca fim).
                    return rebusca_do_zero(fetch, url, desloc, tamanho, anunciado);
                }
                return Ok((recebidos, anunciado));
            }
        }
    }
}

/// Rebusca do zero descartando `desloc` bytes no próprio `sink` (o
/// servidor ignorou o `Range` e mandou 200): vale o sufixo a partir do
/// pedido, até encher a janela.
fn rebusca_do_zero(
    fetch: &Arc<dyn Fetch>,
    url: &str,
    desloc: u64,
    tamanho: u64,
    mut total: Option<u64>,
) -> Result<(Vec<u8>, Option<u64>), FetchError> {
    let mut descartar = desloc;
    let mut recebidos = Vec::new();
    let mut livre = tamanho.max(1) as usize;
    let resultado = fetch.get_range(url, 0, &mut |data: &[u8], anunciado: Option<u64>| {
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
        Err(error) => Err(error),
        Ok(feito) => Ok((recebidos, total.or(feito.total))),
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

    /// Acorda quem espera no portão sem mudar nada (o leitor largado usa
    /// para soltar a thread de busca estacionada sem cancelar a carga).
    pub(crate) fn despertar(&self) {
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
    // O decode de MP4 pede fonte seekable: o leitor progressivo serve o
    // prefixo (init + segmento do seek) retido e os segmentos seguintes
    // pelo canal da thread de busca — o 1.º PCM sai com init + 1.º
    // segmento, sem montar o arquivo todo (achado F1.8) nem reter mais que
    // o canal em RAM. O seek pela linha do tempo do MPD continua
    // escolhendo o segmento inicial.
    let mapa = if next_index > 0 {
        vec![(init.len() as u64, next_index - 1)]
    } else {
        Vec::new()
    };
    let leitor = RangeReader::abrir_segmentos(fetch, prefix, urls, next_index, mapa, shared, slot);
    Ok(Opened {
        reader: Box::new(leitor),
        container: Container::Mp4,
        discard_secs,
    })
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
        deslocamentos: Mutex<Vec<u64>>,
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
                deslocamentos: Mutex::new(Vec::new()),
            }
        }

        fn chamadas(&self) -> u32 {
            *self.chamadas.lock().expect("chamadas")
        }

        fn entregues(&self) -> u64 {
            *self.entregues.lock().expect("entregues")
        }

        fn deslocamentos(&self) -> Vec<u64> {
            self.deslocamentos.lock().expect("deslocamentos").clone()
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
            self.deslocamentos
                .lock()
                .expect("deslocamentos")
                .push(offset);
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

    /// O leitor progressivo alimenta o `decode`: MP4 sobre o canal
    /// decodifica o PCM inteiro igual à referência montada de uma vez.
    #[test]
    fn dash_leitor_decodifica_igual_ao_integral() {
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
        let manifesto = DashManifest::parse(&dash_mpd_tres()).expect("MPD");
        let aberto =
            open_dash_segments(&manifesto, 0.0, &rede, &compartilhado, &slot).expect("o DASH abre");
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
            crate::decode::decode(aberto.reader, Container::Mp4).expect("o fluxo abre no decode");
        let mut pcm = Vec::new();
        while let Some(pedaco) = fluxo.next_pcm().expect("decodifica do fluxo") {
            pcm.extend_from_slice(&pedaco.bytes);
            if pcm.len() > pcm_esperado.len() + 1024 * 1024 {
                panic!("o fluxo decodifica além da referência");
            }
        }
        assert_eq!(pcm, pcm_esperado, "o fluxo decodifica igual ao tampão");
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

    /// O leitor DASH retém no máximo migalhas: os segmentos viajam pelo
    /// canal limitado, não pela RAM — mesmo com os 3 segmentos, os bytes
    /// vivos ficam abaixo de 2 segmentos.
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
        let mut leitor = RangeReader::abrir_segmentos(
            &rede,
            init,
            urls.iter().map(|url| url.to_string()).collect(),
            0,
            Vec::new(),
            &compartilhado,
            &slot,
        );
        let mut lido = Vec::new();
        leitor.read_to_end(&mut lido).expect("o fluxo lê até o fim");
        if lido != esperado {
            let primeiro = lido.iter().zip(esperado.iter()).position(|(a, b)| a != b);
            panic!(
                "fluxo diverge: lido={} esperado={} primeira_diferenca={:?}",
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
    }

    /// O DASH toca sem montar tudo: MPD com 20 segmentos, o 1.º PCM sai
    /// com no máximo 3 segmentos buscados e a memória do leitor fica
    /// limitada ao canal; largar o leitor para a thread de busca (como a
    /// troca de faixa faz com a carga).
    #[test]
    fn dash_toca_sem_montar_tudo() {
        use std::collections::HashMap;

        /// Serve os segmentos com 50 ms por pedido e conta os pedidos.
        struct Lento {
            arquivos: HashMap<String, Vec<u8>>,
            pedidos: Mutex<Vec<String>>,
        }

        impl Fetch for Lento {
            fn get_bytes(&self, url: &str) -> Result<Vec<u8>, FetchError> {
                self.pedidos.lock().expect("pedidos").push(url.to_string());
                thread::sleep(Duration::from_millis(50));
                self.arquivos
                    .get(url)
                    .cloned()
                    .ok_or_else(|| FetchError::Permanent("HTTP 404".into()))
            }
        }

        const SEGMENTOS: usize = 20;
        let (init, partes) = dash_partes();
        assert_eq!(partes.len(), 3, "o fixture tem 3 fragmentos");
        let mpd = r#"<MPD mediaPresentationDuration="PT60.6S"><Period><AdaptationSet>
<Representation id="audio" codecs="mp4a.40.2" audioSamplingRate="44100" bandwidth="128000">
<SegmentTemplate initialization="https://dash.test/init.mp4" media="https://dash.test/$Number$.m4s" startNumber="1" timescale="44100">
<SegmentTimeline><S t="0" d="89088" r="19"/></SegmentTimeline>
</SegmentTemplate></Representation></AdaptationSet></Period></MPD>"#
            .to_string();
        let manifesto = DashManifest::parse(&mpd).expect("MPD com 20 segmentos");
        let urls = manifesto.segment_urls();
        assert_eq!(urls.len(), SEGMENTOS, "o MPD tem 20 segmentos");
        let mut arquivos = HashMap::new();
        arquivos.insert("https://dash.test/init.mp4".to_string(), init);
        for (indice, url) in urls.iter().enumerate() {
            arquivos.insert(url.clone(), partes[indice % partes.len()].clone());
        }
        let fetch = Arc::new(Lento {
            arquivos,
            pedidos: Mutex::new(Vec::new()),
        });
        let rede: Arc<dyn Fetch> = Arc::clone(&fetch) as Arc<dyn Fetch>;
        let compartilhado = Arc::new(LoadShared::new(false));
        let slot = Arc::new(Mutex::new(None));
        // O prefixo como o `open_dash_segments` monta: init + 1.º
        // segmento (contados como buscados), com o resto na fila da
        // thread.
        let init = rede.get_bytes("https://dash.test/init.mp4").expect("init");
        let mut prefixo = init.clone();
        prefixo.extend_from_slice(&rede.get_bytes(&urls[0]).expect("1.º segmento"));
        let leitor = RangeReader::abrir_segmentos(
            &rede,
            prefixo,
            urls.clone(),
            1,
            vec![(init.len() as u64, 0)],
            &compartilhado,
            &slot,
        );
        assert!(
            leitor.bytes_em_ram() <= 256 * 1024,
            "o leitor retém no máximo o prefixo: {}",
            leitor.bytes_em_ram()
        );
        let mut fluxo = crate::decode::decode(leitor, Container::Mp4).expect("decodifica em fluxo");
        fluxo
            .next_pcm()
            .expect("next_pcm")
            .expect("primeiro chunk não vazio");
        let pedidos = fetch.pedidos.lock().expect("pedidos").len();
        assert!(
            pedidos <= 3,
            "o 1.º PCM precisou de {pedidos} segmentos (teto 3)"
        );
        assert!(slot.lock().expect("slot").is_none(), "sem falha de busca");
        drop(fluxo);
        // A thread morre no canal largado: depois de uma folga para a
        // busca em voo pousar, nada mais é pedido.
        thread::sleep(Duration::from_millis(150));
        let parados = fetch.pedidos.lock().expect("pedidos").clone();
        thread::sleep(Duration::from_millis(300));
        let depois = fetch.pedidos.lock().expect("pedidos").clone();
        assert_eq!(
            parados, depois,
            "a thread largada seguiu buscando: {depois:?}"
        );
        for pedido in &parados {
            let vale =
                pedido == "https://dash.test/init.mp4" || urls[..4].iter().any(|url| url == pedido);
            assert!(vale, "a busca foi longe demais antes de largar: {pedido}");
        }
    }

    /// O seek reinicia a busca no alvo: com a carga estacionada (a thread
    /// não busca nada), o salto para 6 MiB pede exatamente a janela do
    /// alvo — nada entre o prefixo e ele — e a leitura dali entrega os
    /// bytes certos até o fim.
    #[test]
    fn seek_reinicia_a_busca_no_alvo() {
        let corpo: Vec<u8> = (0..8 * 1024 * 1024u32)
            .map(|valor| (valor.wrapping_mul(2_654_435_761) >> 8) as u8)
            .collect();
        let fatiado = Arc::new(Fatiado::novo(corpo.clone(), 8 * 1024));
        let fetch: Arc<dyn Fetch> = Arc::clone(&fatiado) as Arc<dyn Fetch>;
        let compartilhado = Arc::new(LoadShared::new(true));
        let slot = Arc::new(Mutex::new(None));
        let mut leitor = RangeReader::open_shared(
            &fetch,
            "https://cdn-teste/grande.flac".to_string(),
            &compartilhado,
            &slot,
        )
        .expect("o leitor abre");
        assert_eq!(
            fatiado.deslocamentos(),
            vec![0],
            "só a abertura buscou: {:?}",
            fatiado.deslocamentos()
        );
        let mut cabeca = [0u8; 1024];
        leitor
            .read_exact(&mut cabeca)
            .expect("o começo sai do prefixo");
        assert_eq!(&cabeca, &corpo[..1024], "o começo é o do arquivo");
        leitor
            .seek(SeekFrom::Start(6 * 1024 * 1024))
            .expect("o seek posiciona");
        // A thread segue estacionada: nada foi buscado a mais.
        assert_eq!(
            fatiado.deslocamentos(),
            vec![0],
            "o seek sozinho não busca: {:?}",
            fatiado.deslocamentos()
        );
        compartilhado.unpark();
        let alvo = 6 * 1024 * 1024;
        let mut pedaco = vec![0u8; 4096];
        leitor
            .read_exact(&mut pedaco)
            .expect("o alvo chega na busca reiniciada");
        assert_eq!(
            &pedaco,
            &corpo[alvo..alvo + 4096],
            "os bytes do alvo são os do arquivo"
        );
        // A busca recomeçou no alvo (o resto da série — a janela
        // seguinte — pode já ter vindo junto: é a busca à frente).
        let desloc = fatiado.deslocamentos();
        assert!(
            desloc.len() >= 2 && desloc[0] == 0 && desloc[1] == alvo as u64,
            "a busca recomeçou no alvo: {desloc:?}"
        );
        assert!(
            desloc[2..].iter().all(|desloc| *desloc >= alvo as u64),
            "nada antes do alvo depois do salto: {desloc:?}"
        );
        let mut resto = Vec::new();
        leitor
            .read_to_end(&mut resto)
            .expect("o fim chega na série");
        assert_eq!(resto, corpo[alvo + 4096..], "o resto é o fim do arquivo");
        assert_eq!(
            fatiado.chamadas(),
            3,
            "abertura + alvo + resto: {}",
            fatiado.chamadas()
        );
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
