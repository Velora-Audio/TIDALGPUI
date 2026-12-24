//! A ponte GPUI ↔ motor de reprodução: a entidade [`Player`].
//!
//! O player é o dono do motor: cria-o sobre a saída padrão da plataforma,
//! resolve os manifestos das faixas no runtime tokio da fase 1 e traduz os
//! eventos do motor para o estado que a UI observa. A rede nunca corre na
//! thread da UI: a resolução larga o trabalho no runtime tokio e a resposta
//! volta pela tarefa que a espera, aplicada via `WeakEntity::update`.
//!
//! A interface é otimista (padrão do GPUI-KIT): o play marca `Loading` na
//! hora e cada resolução carrega a geração do pedido — uma resposta de
//! geração velha é descartada, nunca desfazendo um play mais novo.
//! Segredos: as URLs de stream carregam token na query e nunca saem em
//! log nem em `Debug` (o `TidalApi` garante nos próprios erros e logs).

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui_kit::{App, AsyncApp, Context, Entity, Subscription, Task, WeakEntity};
use tidalgpui_engine::cache::{AudioCache, CacheMeta};
use tidalgpui_engine::decode::Container;
use tidalgpui_engine::player::EngineSnapshot;
use tidalgpui_engine::video::{TimedFrame, VideoGate, VideoQuality};
use tidalgpui_engine::{
    BlockedSet, Command, EngineHandle, EqSettings, Event, Fetch, FetchError, ManifestSpec, Origin,
    QueueView, RangeDone, RepeatMode, Resolver, Start, SuggestedQuality, Track as EngineTrack,
    start_engine,
};
use tidalgpui_model as model;
use tidalgpui_model::{ArtistId, AudioQuality, TrackId};
use tidalgpui_tidal::api::TidalApi;
use tidalgpui_tidal::download::IDLE_TIMEOUT;
use tidalgpui_tidal::error::ApiError;

#[cfg(target_os = "macos")]
use audio_out::CoreAudioFactory;
#[cfg(target_os = "windows")]
use audio_out::WasapiFactory;
#[cfg(target_os = "linux")]
use audio_out::{AlsaFactory, DeviceChoice};
use audio_out::{
    FallbackFactory, Output, OutputError, OutputFactory, OutputOptions, OutputReport, SharedReport,
    StreamParams,
};

use crate::blocks::{BLOCK_RETRY, BlockTarget, Blocks, ContentFilter};
use crate::error_text::api_error_text;
use crate::messages;
use crate::play_report::{LastFmConfig, ListenMeta, PlayReporter, Playback, Report, ReportTrack};
use crate::queue_session::{self, Saved};
use crate::router::Route;
use crate::session::{AuthState, Session};
use crate::settings::Settings;
use crate::shared_library::{self, SharedLibrary};
use tidalgpui_library::{DownloadEntry, DownloadStore};

/// Intervalo do tique que atualiza a posição ouvida da faixa em curso.
const POSITION_TICK: Duration = Duration::from_millis(250);

/// (regra 9) A janela do debounce da sessão de fila: a gravação espera
/// 3 s de silêncio — uma troca de faixa em cima da outra grava UMA vez.
pub(crate) const QUEUE_SAVE_DEBOUNCE: Duration = Duration::from_secs(3);

/// A pasta das faixas guardadas dentro do dir de state (a mesma dos
/// downloads: `state/offline`).
const LOCAL_OFFLINE_DIR: &str = "offline";

/// A janela do autoplay (`tracks/{id}/radio?limit=`): quantas faixas a
/// rádio da semente traz quando o contexto exaure (queue.md §76-77).
const AUTOPLAY_LIMIT: u32 = 50;

/// A escada de qualidade do app para o adaptativo: a pedida nas
/// configurações é o TETO; `next` é o degrau que a PRÓXIMA resolução de
/// `playback_info` usa. O engine (TIDAL-free) só manda a direção
/// [`SuggestedQuality`]; o mapeamento mora aqui, na ordem do
/// `AudioQuality` (`Low < High < Lossless < HiResLossless`).
#[derive(Debug, Clone, Copy)]
struct AdaptiveQuality {
    /// A qualidade escolhida pelo ouvinte: nunca acima dela.
    requested: AudioQuality,
    /// A qualidade da próxima faixa (nunca abaixo de `Low`).
    next: AudioQuality,
}

impl AdaptiveQuality {
    fn new(requested: AudioQuality) -> Self {
        Self {
            requested,
            next: requested,
        }
    }

    /// O que a próxima resolução de manifesto pede ao TIDAL.
    fn next(&self) -> AudioQuality {
        self.next
    }

    /// Aplica a direção de UMA faixa: um degrau, preso em `[Low,
    /// requested]`. `Keep` não move. Devolve `true` quando o degrau
    /// efetivo mudou (o motor descarta a pré-carga antiga).
    fn apply(&mut self, direction: SuggestedQuality) -> bool {
        let before = self.next;
        match direction {
            SuggestedQuality::Keep => {}
            SuggestedQuality::Down => self.next = step_down(self.next),
            SuggestedQuality::Up => self.next = step_up(self.next).min(self.requested),
        }
        self.next != before
    }

    /// A qualidade pedida nova (os Ajustes): o teto muda e a próxima
    /// resolução já parte dela (o adaptativo recomeça no pedido).
    fn set_requested(&mut self, requested: AudioQuality) {
        self.requested = requested;
        self.next = requested;
    }
}

/// Um degrau abaixo, com piso em `Low` (a escada documentada acima).
fn step_down(quality: AudioQuality) -> AudioQuality {
    match quality {
        AudioQuality::Low | AudioQuality::High => AudioQuality::Low,
        AudioQuality::Lossless => AudioQuality::High,
        AudioQuality::HiResLossless => AudioQuality::Lossless,
    }
}

/// Um degrau acima, com teto em `HiResLossless` (o `min(requested)` é de
/// quem chama).
fn step_up(quality: AudioQuality) -> AudioQuality {
    match quality {
        AudioQuality::Low => AudioQuality::High,
        AudioQuality::High => AudioQuality::Lossless,
        AudioQuality::Lossless | AudioQuality::HiResLossless => AudioQuality::HiResLossless,
    }
}

/// O uri das curtidas: a sessão salva as relê inteiras.
const LIKED_URI: &str = "tidal:collection";
/// O uri de tudo que está guardado: o contexto que toca sem rede.
const DOWNLOADS_URI: &str = "tidal:offline";

/// Quantas faixas cada leitura de um contexto pede ao catálogo.
const CONTEXT_PAGE: u32 = 100;

/// O teto de resoluções de fundo da fase 2: o resto do contexto resolve
/// com no máximo 4 em voo (a faixa corrente nunca espera atrás do resto).
pub(crate) const BG_RESOLVE_LIMIT: usize = 4;

/// De onde a fila toca — o contexto REAL que "Playing from" nomeia e o
/// play report mapeia. As páginas entregam a família certa (álbum,
/// playlist, artista, mix, curtidas); `List` cobre as listas sem página
/// (rádio, sugestões, busca, uma vista das curtidas) e continua sendo o
/// `list:<ids>` do play direto. `Downloads` é tudo que está guardado
/// (`tidal:offline`) — o que toca sem rede.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayContext {
    Album(model::AlbumId),
    Playlist(model::PlaylistId),
    Artist(model::ArtistId),
    Mix(model::MixId),
    Liked,
    Downloads,
    List,
}

impl PlayContext {
    /// O uri que o motor guarda como contexto e o play report lê
    /// (`tidal:album:<id>`, `tidal:playlist:<uuid>`, `tidal:artist:<id>`,
    /// `tidal:mix:<uuid>`, `tidal:collection`, `tidal:offline`, ou
    /// `list:<ids>`).
    pub fn uri(&self, ids: &[TrackId]) -> String {
        match self {
            Self::Album(id) => format!("tidal:album:{id}"),
            Self::Playlist(id) => format!("tidal:playlist:{id}"),
            Self::Artist(id) => format!("tidal:artist:{id}"),
            Self::Mix(id) => format!("tidal:mix:{id}"),
            Self::Liked => LIKED_URI.into(),
            Self::Downloads => DOWNLOADS_URI.into(),
            Self::List => format!(
                "list:{}",
                ids.iter()
                    .map(|id| id.0.to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            ),
        }
    }
}

/// Onde um play de página começa: no começo do contexto (o botão Play) ou
/// na linha clicada (o duplo clique — a ocorrência certa de uma duplicata).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartAt {
    Beginning,
    Index(usize),
}

/// Um play de página que chegou antes de a sessão ficar de pé (`--play`
/// não usa: só há página depois do login).
struct PendingPlay {
    context: PlayContext,
    name: Option<String>,
    ids: Vec<TrackId>,
    start: StartAt,
    rest: Option<u32>,
}

/// O formato real do fluxo em reprodução, como o motor o decodificou:
/// a profundidade em bits e a taxa de amostragem do PCM que chega à
/// saída. A pílula de qualidade o mostra no lugar do rótulo do tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamFormat {
    /// Bits válidos por amostra (16, 24…).
    pub bit_depth: u32,
    /// Taxa de amostragem em Hz (44_100, 96_000…).
    pub sample_rate: u32,
}

impl StreamFormat {
    /// Dos parâmetros do fluxo que o motor anunciou no `Started`.
    fn from_params(params: &StreamParams) -> Self {
        Self {
            bit_depth: u32::from(params.valid_bits),
            sample_rate: params.sample_rate,
        }
    }
}

/// O que o player está fazendo — o estado que a UI observa.
#[derive(Debug, Clone, PartialEq)]
pub enum PlayerState {
    /// Nada tocando.
    Idle,
    /// O manifesto da faixa `id` está a caminho.
    Loading { id: TrackId },
    /// Tocando (ou pausada), com a posição ouvida e a qualidade REAL que
    /// o TIDAL entregou — não a pedida.
    Playing {
        id: TrackId,
        paused: bool,
        position_secs: f64,
        duration_secs: u32,
        actual_quality: AudioQuality,
    },
    /// A última ação falhou com este aviso legível (sem segredos).
    Notice(String),
}

/// Metadados de uma faixa da fila corrente: o que o estado `Playing`
/// precisa quando o motor anuncia a faixa e o que a barra do player
/// mostra (título e artista, vindos do `PlayRequest`).
#[derive(Clone)]
struct TrackMeta {
    title: String,
    artist: String,
    /// Os artistas um a um (o MPRIS os quer como lista); sem o catálogo à
    /// mão, a linha `artist` inteira é o único item.
    artists: Vec<String>,
    /// O álbum e a capa vêm do catálogo; fila restaurada/enfileirada pelo
    /// motor não os carrega.
    album: Option<String>,
    cover: Option<model::Image>,
    duration_secs: u32,
    actual_quality: AudioQuality,
    /// A faixa do catálogo inteira (ids de álbum e artistas), quando o
    /// pedido a trouxe: o menu de contexto da barra a usa.
    catalog: Option<model::Track>,
}

impl TrackMeta {
    /// A faixa do catálogo, com álbum e capa.
    fn catalog(track: &model::Track, actual_quality: AudioQuality) -> Self {
        Self {
            title: track.title.clone(),
            artist: artist_names(track),
            artists: track
                .artists
                .iter()
                .map(|artist| artist.name.clone())
                .collect(),
            album: track.album.as_ref().map(|album| album.title.clone()),
            cover: track.album.as_ref().and_then(|album| album.cover.clone()),
            duration_secs: track.duration_secs,
            actual_quality,
            catalog: Some(track.clone()),
        }
    }

    /// O que a biblioteca guarda da faixa: nomes, e os ids do catálogo
    /// quando o pedido os trouxe.
    fn listen_meta(&self) -> ListenMeta {
        let artists = match &self.catalog {
            Some(track) => track
                .artists
                .iter()
                .map(|artist| (artist.id.0.to_string(), artist.name.clone()))
                .collect(),
            None => self
                .artists
                .iter()
                .map(|name| (String::new(), name.clone()))
                .collect(),
        };
        let album = self.catalog.as_ref().and_then(|track| track.album.as_ref());
        ListenMeta {
            title: self.title.clone(),
            artists,
            album_id: album.map(|a| a.id.0.to_string()).unwrap_or_default(),
            album_title: self.album.clone().unwrap_or_default(),
        }
    }

    /// A faixa leve do motor: só o que ele guarda.
    fn plain(title: &str, artist: &str, duration_secs: u32, actual_quality: AudioQuality) -> Self {
        Self {
            title: title.to_owned(),
            artist: artist.to_owned(),
            artists: vec![artist.to_owned()],
            album: None,
            cover: None,
            duration_secs,
            actual_quality,
            catalog: None,
        }
    }
}

/// A faixa corrente como o MPRIS a descreve.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CurrentTrack {
    pub(crate) id: TrackId,
    pub(crate) title: String,
    pub(crate) artists: Vec<String>,
    pub(crate) album: Option<String>,
    pub(crate) cover: Option<model::Image>,
    pub(crate) duration_secs: u32,
}

/// O que uma fila resolvida leva para o motor: as faixas LEVES que
/// resolveram (na ordem pedida), os metadados de cada uma e o que não
/// pôde ser tocada, com o aviso legível de cada recusa (id + razão, sem
/// URL).
///
/// F4: os manifestos não vêm mais aqui — o motor resolve cada faixa na
/// hora pela costura `Resolver`. A resolução antecipada que sobra
/// (catálogo + `playbackinfo`) mantém o `actual_quality` visível e a
/// política de pular-e-continuar; a ligação completa (só catálogo, um
/// `playbackinfo` por faixa) é tarefa posterior da fase.
struct Resolved {
    tracks: Vec<EngineTrack>,
    meta: HashMap<u64, TrackMeta>,
    skipped: Vec<(TrackId, String)>,
}

/// (regra 4/5 do queue.md) O History do painel da fila: as faixas que já
/// tocaram NESTE contexto, mais antigas primeiro, no máximo
/// [`HISTORY_MAX`]. Mora no app porque a fila do motor só entrega a
/// tocando e o que vem — o passado é do painel. A sessão persistida
/// (regra 9) o guarda junto.
#[derive(Clone, Debug, Default)]
pub(crate) struct QueueHistory {
    tracks: Vec<EngineTrack>,
    /// O próximo QueueChanged é um passo atrás (Previous/History): uma
    /// faixa que já está na lista não entra de novo — a lista corta nela.
    back: bool,
    /// O clique no History já cortou a lista; a tocando que saiu não
    /// entra.
    skip_push: bool,
    /// O primeiro QueueChanged de um contexto novo estabelece a base (a
    /// faixa anterior NÃO entra: ela é do contexto velho).
    ignore_next: bool,
}

/// Teto do History do painel (queue.md §46-48).
pub(crate) const HISTORY_MAX: usize = 100;

impl QueueHistory {
    /// As faixas, mais antiga primeiro (a última é a que tocou por
    /// último antes da atual).
    pub(crate) fn tracks(&self) -> &[EngineTrack] {
        &self.tracks
    }

    /// Um contexto novo começa com o History vazio (queue.md §45-49).
    pub(crate) fn start_context(&mut self) {
        self.tracks.clear();
        self.back = false;
        self.skip_push = false;
        self.ignore_next = true;
    }

    /// A sessão salva volta inteira (regra 9).
    pub(crate) fn restore(&mut self, tracks: Vec<EngineTrack>) {
        self.tracks = tracks;
        self.tracks.truncate(HISTORY_MAX);
        self.back = false;
        self.skip_push = false;
        self.ignore_next = false;
    }

    /// A conta saiu: nada de History de outra conta.
    pub(crate) fn clear(&mut self) {
        self.tracks.clear();
        self.back = false;
        self.skip_push = false;
        self.ignore_next = false;
    }

    /// O usuário voltou uma faixa (Previous): se a faixa que chega já
    /// está no History, a lista corta nela em vez de repetir.
    pub(crate) fn going_back(&mut self) {
        self.back = true;
    }

    /// O usuário clicou uma linha do History: a lista passa a ser só o
    /// que veio antes dela, e a faixa que estava tocando não entra.
    /// Devolve o id clicado e quantas cópias dele vieram DEPOIS dela
    /// (para o motor voltar à ocorrência certa de uma duplicata).
    pub(crate) fn click(&mut self, index: usize) -> Option<(u64, usize)> {
        let track = self.tracks.get(index)?.clone();
        let back = self.tracks[index + 1..]
            .iter()
            .filter(|later| later.id == track.id)
            .count();
        self.tracks.truncate(index);
        self.back = true;
        self.skip_push = true;
        Some((track.id, back))
    }

    /// A tocando mudou: a que saiu entra no fim (novo por último) —
    /// exceto num passo atrás que chegou a uma faixa do History, quando
    /// a lista corta nela (queue.md §48-51).
    pub(crate) fn note_change(
        &mut self,
        previous: Option<&EngineTrack>,
        current: Option<&EngineTrack>,
    ) {
        if std::mem::take(&mut self.ignore_next) {
            return;
        }
        let back = std::mem::take(&mut self.back);
        let skip_push = std::mem::take(&mut self.skip_push);
        let (Some(previous), Some(current)) = (previous, current) else {
            return;
        };
        if previous.id == current.id {
            return;
        }
        if skip_push {
            return;
        }
        if back && let Some(at) = self.tracks.iter().rposition(|track| track.id == current.id) {
            self.tracks.truncate(at);
            return;
        }
        self.tracks.push(previous.clone());
        let extra = self.tracks.len().saturating_sub(HISTORY_MAX);
        self.tracks.drain(..extra);
    }
}

/// O player do app: dono do motor e da fila corrente.
///
/// Sem `Debug` de propósito: o slot guarda a API com os tokens.
pub struct Player {
    session: Entity<Session>,
    /// O slot da API corrente da sessão; o fetch lê na thread do motor,
    /// que nunca toca GPUI.
    api: Arc<Mutex<Option<Arc<TidalApi>>>>,
    /// O motor de reprodução.
    handle: EngineHandle,
    /// Metadados da fila corrente, por id de faixa.
    meta: HashMap<u64, TrackMeta>,
    /// O que entrou à mão em *Playing next* desde o último Clear: um
    /// contexto novo não leva os metadados delas (o retrato do painel não
    /// mostra as bloqueadas e pode estar um comando atrás).
    hand_queued: HashSet<u64>,
    /// Numera as restaurações: só a mais nova fecha a janela do resolve.
    restore_era: u64,
    /// O estado que a UI observa.
    state: PlayerState,
    /// O formato do fluxo da faixa que o `Started` anunciou, com o id
    /// dela: um formato de outra faixa nunca aparece na barra.
    stream_format: Option<(u64, StreamFormat)>,
    /// O volume atual (0.0–1.0), para a barra do player mostrar.
    volume: f32,
    /// O volume que o mudo guardou para devolver.
    volume_before_mute: Option<f32>,
    /// A qualidade pedida ao TIDAL (das configurações).
    quality: AudioQuality,
    /// O teto adaptativo que o resolver lê (o mesmo `Arc` do
    /// `LibraryResolver`): os Ajustes o movem sem recriar o motor.
    adaptive: Arc<Mutex<AdaptiveQuality>>,
    /// A geração do último `play_ids`: uma resolução de geração velha é
    /// descartada — o play mais novo vence.
    generation: u64,
    /// Faixas pedidas antes de a sessão ficar de pé (`--play` na largada).
    pending: Option<Vec<TrackId>>,
    /// O play de página pedido antes de a sessão ficar de pé (o contexto
    /// real viaja junto — play_ids não o representa).
    pending_context: Option<PendingPlay>,
    /// O play report (fila em disco + flush a cada 30 s e no quit);
    /// `None` sem dir de state (testes sem persistência).
    reporter: Option<PlayReporter>,
    /// O scrobble do last.fm: a chave pública vigente (o ligado mora
    /// no reporter, que é quem enfileira e drena).
    lastfm_key: String,
    /// O retrato da conta no cofre que os Ajustes leem: quem logou, se o
    /// segredo está guardado, o login em curso e o último erro dele. A
    /// conta em si (cliente + sessão) mora no reporter.
    lastfm_user: Option<String>,
    lastfm_secret_set: bool,
    lastfm_busy: bool,
    lastfm_error: Option<String>,
    /// Geração do cofre last.fm: resposta atrasada é descartada.
    lastfm_era: u64,
    /// A geração do login em curso: só ele limpa o seu próprio `busy`
    /// (um login mais novo já pode ter tomado o lugar).
    lastfm_login_era: u64,
    /// Sequência do retrato de reprodução alimentado ao reporter: cada
    /// faixa nova que começa é outra sessão de listen.
    report_seq: u64,
    /// Numera os plays pedidos fora de uma página: só o último vale.
    page_play: u64,
    /// Muda quando a leitura do resto de um contexto deixa de valer sem um
    /// play novo (conta trocada, motor reiniciado).
    feed_era: u64,
    /// O play (geração, `feed_era`) cujo contexto ainda está chegando.
    context_pending: Option<(u64, u64)>,
    /// (regra 2) Muda no Clear e na troca de conta: um contexto que ainda
    /// vinha para a fila é largado.
    queue_era: u64,
    /// Os contextos a caminho da fila (uri e se é "Play next"): o segundo
    /// clique de um duplo não pede outra vez.
    queueing: HashSet<(String, bool)>,
    /// Sequência de seeks: o reporter deteta stop+start ao redor de cada um.
    report_seek: u64,
    /// O destino (segundos) do último seek: o `Seeked` do MPRIS o anuncia
    /// antes de o motor confirmar a posição nova.
    last_seek_secs: f64,
    /// O contexto de onde a faixa atual toca (vem do `QueueChanged`/`Load`).
    report_context: String,
    /// O nome humano do contexto, quando a página o carregou ("Abbey
    /// Road"): o painel mostra ele no lugar do "Album"/"Playlist" fixo.
    context_name: Option<String>,
    /// O uri a que o `context_name` pertence: um contexto que o motor
    /// troca sozinho (autoplay) limpa o nome velho.
    context_name_uri: String,
    /// (Task 10) O último retrato da fila vindo do motor: o painel mostra
    /// *Playing next* e *Next up* e nomeia "Playing from".
    queue_view: QueueView,
    /// (Task 10) O History do painel, app-side (a fila só dá a tocando e
    /// o que vem); a sessão persistida o guarda junto (regra 9).
    history: QueueHistory,
    /// (regra 13) Os bloqueios da conta: listas do TIDAL + desejos
    /// otimistas, uma leitura por sessão com retry de 30 s.
    blocks: Blocks,
    /// Sobe a cada troca de conta: a resposta de bloqueio da anterior morre.
    block_era: u64,
    /// O último `BlockedSet` enviado ao motor (não reenvia à toa).
    blocked_sent: BlockedSet,
    /// A conta dona das listas lidas: trocar de conta limpa e relê.
    blocked_user: Option<u64>,
    /// (regra 14) O que a conta permite tocar (explícito/IA).
    content: ContentFilter,
    /// (regra 14) O mesmo filtro, no slot que o resolver lê.
    resolver_content: Arc<Mutex<ContentFilter>>,
    /// Os manifestos que a fase 1 já buscou: o resolver do motor os
    /// consome sem refetch (uso único). Partilhado com o `LibraryResolver`.
    manifests: ManifestCache,
    /// As resoluções em voo por faixa: a fase 1, a fase 2 e a
    /// restauração partilham UMA resolução por id (sem enxurrada).
    inflight: ResolveInflight,
    /// O cache de áudio em disco (a 2.ª reprodução não paga rede);
    /// `None` sem cache (repasse puro). Partilhado com o resolver.
    audio_cache: Option<AudioCache>,
    /// Os streams em voo esperando os bytes: o resolver registra e
    /// o fetch guarda. Partilhado com os dois.
    pending_audio: PendingAudio,
    /// A bomba de eventos do motor e o relógio da posição.
    _tasks: Vec<Task<()>>,
    /// Observa a sessão: api nova e o logout que para a reprodução.
    _observe: Subscription,
    /// O flush do play report no quit da aplicação.
    _on_quit: Subscription,
    /// O dir de state do app (o arquivo da sessão de fila mora nele);
    /// `None` (testes) não grava nada.
    state_dir: Option<PathBuf>,
    /// Observa o dono da biblioteca ([`crate::shared_library`]): o banco
    /// novo (ou o seu fim) vai ao reporter das escutas.
    _library: Option<Subscription>,
    /// (regra 9) A janela da restauração, vista pelo resolve: aberta do
    /// `Restore` até o `Place` do contexto (ou a falha dele) — uma
    /// recusa definitiva do catálogo nesse intervalo segura a faixa em
    /// vez de pular para uma fila sem contexto.
    resolver_restoring: Arc<AtomicBool>,
    /// (regra 9) Se o painel de now playing estava aberto (a sessão de
    /// fila guarda; o painel é a Task 11 — por ora, o campo existe para
    /// o envelope).
    now_playing_open: bool,
    /// O vídeo corrente, marcado por um card de vídeo: streaming
    /// apenas, sem offline. A tela de vídeo lê daqui.
    video_now: Option<model::Video>,
    /// Os vídeos conhecidos pelo id (o que o avanço vídeo→vídeo da fila
    /// do motor usa para seguir o `video_now` no `Started`).
    video_meta: HashMap<u64, model::Video>,
    /// Os ids numéricos que são vídeos (não faixas): o resolver do
    /// motor os resolve pelo `video_playbackinfo`, nunca pela rota de
    /// faixas nem pela loja local. Partilhado com o `LibraryResolver`
    /// (que corre na thread do motor e só o lê por clone).
    video_ids: Arc<Mutex<HashSet<u64>>>,
    /// (regra 9) A conta dona da sessão de fila corrente; `None` sem
    /// conta (nada é gravado nem restaurado fora dela).
    queue_account: Option<String>,
    /// (regra 9) A gravação agendada da sessão de fila: uma por janela de
    /// 3 s sem mudança — uma troca de faixa reagenda a de antes.
    queue_save: Option<Task<()>>,
    /// Shuffle e repetição como o motor os tem: quem muda é o app (controle
    /// remoto) ou a restauração da sessão; guardá-los aqui evita um retrato
    /// bloqueante do motor a cada leitura.
    shuffle: bool,
    repeat: RepeatMode,
    /// O fetch e o resolver do motor: guardados para o restart limpo do
    /// motor na troca de dispositivo subir o novo com os mesmos.
    fetch: Arc<dyn Fetch>,
    resolver: Arc<dyn Resolver>,
    /// A loja de downloads da conta (para o resolver local): `None` sem
    /// banco aberto. Partilhada com o resolver (que corre na thread do
    /// motor e só a lê por clone).
    local: Arc<Mutex<Option<DownloadStore>>>,
    /// O que a loja local deve ser (era, conta): cada `refresh_local_store`
    /// é outra era — a abertura atrasada de uma conta que já saiu (ou de um
    /// pedido mais velho) nunca vira a loja atual. Partilhado com as
    /// tarefas destacadas, que não tocam a entidade.
    local_want: Arc<Mutex<(u64, Option<String>)>>,
    /// A bomba de eventos do motor corrente (trocada no restart; a antiga
    /// cai e leva os eventos que sobraram do motor velho).
    drain: Task<()>,
    /// Como se monta a fábrica de saída para um dispositivo.
    outputs: OutputMaker,
    /// O que a saída em uso conta à interface (exclusivo ativo, motivo do
    /// fallback, formato do último fluxo).
    output_report: SharedReport,
    /// O `hw:` exclusivo pedido (`None` = o compartilhado do sistema).
    audio_device: Option<String>,
    /// Buffer e política de pausa das configurações, para o restart do motor.
    output_options: OutputOptions,
    /// O crossfade das configurações (o status o conta como motivo de não
    /// ser bit-perfect, e o restart do motor o reenvia).
    crossfade_secs: f32,
    /// O streaming adaptável dos Ajustes (ligado, o motor sugere degraus
    /// de qualidade; desligado, a pedida vale sempre).
    adaptive_streaming: bool,
    /// O normalizar volume dos Ajustes (o limiter do motor segura o teto
    /// de pico em toda faixa).
    normalize_volume: bool,
    /// O autoplay dos Ajustes: a fila exausta pede rádio e continua.
    autoplay: bool,
    /// O gapless dos Ajustes (o motor pré-carrega a próxima faixa).
    gapless: bool,
    /// A qualidade de vídeo dos Ajustes (gravada; o teto do vídeo):
    /// partilhada com o resolver, que a lê ao resolver cada clipe.
    video_quality: Arc<Mutex<VideoQuality>>,
    /// O EQ da conta em vigor (a página do equalizador e a troca de conta
    /// o atualizam; o restart do motor o reenvia).
    eq: EqSettings,
    /// As configurações vivas (o EQ salvo por conta): o login tardio e a
    /// troca de conta reaplicam sem abrir a página. `None` nos testes que
    /// não ligam o seam.
    eq_settings: Option<Entity<Settings>>,
}

/// Monta a fábrica de saída de um dispositivo exclusivo (`Some`) ou do
/// compartilhado (`None`); o relatório recebe o motivo de um fallback.
pub(crate) type OutputMaker =
    Arc<dyn Fn(Option<&str>, OutputOptions, SharedReport) -> Box<dyn OutputFactory> + Send + Sync>;

/// A saída do player ao nascer: como montar fábricas, o relatório
/// compartilhado e o dispositivo exclusivo pedido.
struct OutputSetup {
    maker: OutputMaker,
    report: SharedReport,
    device: Option<String>,
    options: OutputOptions,
}

/// O que o status da saída precisa do player (v. `shell::audio_output`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OutputState {
    /// Um `hw:` exclusivo foi pedido (bit-perfect pedido).
    pub requested_exclusive: bool,
    /// O que a saída em uso reportou.
    pub report: OutputReport,
    /// O volume do jogador (0.0–1.0), no dispositivo ou em software (v.
    /// `report.hardware_volume`).
    pub volume: f32,
    /// O crossfade em segundos (0 = desligado; passo de 0,5 s).
    pub crossfade_secs: f32,
    /// A qualidade pedida é com perda (AAC): não há bits a preservar.
    pub lossy: bool,
}

/// A saída do sistema: o `hw:` exclusivo primeiro (se pedido), o
/// compartilhado como reserva, com o motivo do fallback no relatório.
fn system_outputs(
    device: Option<&str>,
    options: OutputOptions,
    report: SharedReport,
) -> Box<dyn OutputFactory> {
    #[cfg(target_os = "linux")]
    {
        let primary = device.map(|name| {
            Box::new(AlsaFactory {
                device: DeviceChoice::Hw(name.to_string()),
                options,
            }) as Box<dyn OutputFactory>
        });
        Box::new(FallbackFactory::new(
            primary,
            Box::new(AlsaFactory {
                device: DeviceChoice::Default,
                options,
            }),
            report,
        ))
    }
    #[cfg(target_os = "macos")]
    {
        let _ = (device, options);
        Box::new(FallbackFactory::new(
            None,
            Box::new(CoreAudioFactory),
            report,
        ))
    }
    #[cfg(target_os = "windows")]
    {
        let _ = (device, options);
        Box::new(FallbackFactory::new(None, Box::new(WasapiFactory), report))
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = (device, options);
        Box::new(FallbackFactory::new(None, Box::new(NoAudio), report))
    }
}

impl Player {
    /// Cria o player sobre a saída padrão da plataforma (ALSA `default`
    /// no Linux) e a API da sessão. O `state_dir` é o dir de state do
    /// app: lá mora `recent_plays.json`, a memória de recentes do
    /// shuffle (queue.md §71-73). O `cache_dir` guarda o áudio: a 2.ª
    /// reprodução não paga rede.
    pub fn new(
        session: Entity<Session>,
        settings: &Settings,
        state_dir: Option<PathBuf>,
        cache_dir: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Self {
        let api = Arc::new(Mutex::new(None));
        let fetch: Arc<dyn Fetch> = Arc::new(TidalFetcher {
            slot: Arc::clone(&api),
        });
        // Sem dir (testes sem cache), repasse puro: o `start` só envolve
        // o fetch quando há cache. O teto é o das configurações (a
        // variável de ambiente o troca sem recompilar); desligado, o
        // objeto nasce inerte e o guardado volta ao religar.
        let audio_cache = cache_dir.map(|dir| {
            let max = AudioCache::max_bytes_override().unwrap_or(settings.audio_cache_max_bytes);
            let cache = AudioCache::new(dir, max);
            cache.set_enabled(settings.audio_cache_enabled);
            cache
        });
        Self::from_settings(
            Arc::new(system_outputs),
            fetch,
            api,
            session,
            settings,
            state_dir,
            audio_cache,
            cx,
        )
    }

    /// O player que as configurações descrevem, sobre as fábricas que
    /// `outputs` montar.
    #[allow(clippy::too_many_arguments)] // a montagem do player: saída, rede, conta e dirs
    fn from_settings(
        outputs: OutputMaker,
        fetch: Arc<dyn Fetch>,
        api: Arc<Mutex<Option<Arc<TidalApi>>>>,
        session: Entity<Session>,
        settings: &Settings,
        state_dir: Option<PathBuf>,
        audio_cache: Option<AudioCache>,
        cx: &mut Context<Self>,
    ) -> Self {
        let audio_device = settings.exclusive_device().map(str::to_owned);
        let options = settings.output_options();
        let output_report = SharedReport::default();
        let factory = outputs(audio_device.as_deref(), options, Arc::clone(&output_report));
        let eq = settings.eq_of(
            signed_in_user(session.read(cx))
                .map(|id| id.to_string())
                .as_deref(),
        );
        let mut player = Self::start(
            factory,
            fetch,
            api,
            session,
            settings.tidal_quality,
            ContentFilter::from_settings(settings),
            settings.report_plays,
            settings.lastfm_enabled,
            settings.lastfm_key.clone(),
            settings.crossfade_secs,
            eq,
            state_dir,
            audio_cache,
            OutputSetup {
                maker: outputs,
                report: output_report,
                device: audio_device,
                options,
            },
            cx,
        );
        // Fechou mutado: volta mutado (volume 0 + o de antes guardado) em
        // vez de cair no padrão de 50% do primeiro unmute.
        if let Some(before) = settings.volume_before_mute {
            player.volume = 0.0;
            player.volume_before_mute = Some(before);
        }
        // Os interruptores de reprodução que o motor não liga sozinho vão
        // AGORA (o motor nasce com o padrão: adaptável e gapless ligados,
        // normalizar desligado).
        player.adaptive_streaming = settings.adaptive_streaming;
        player.normalize_volume = settings.normalize_volume;
        player.autoplay = settings.autoplay;
        player.gapless = settings.gapless;
        *player.video_quality.lock().expect("qualidade de vídeo") = settings.video_quality;
        if !settings.adaptive_streaming {
            player.handle.send(Command::SetAdaptive(false));
        }
        if settings.normalize_volume {
            player.handle.send(Command::SetNormalize(true));
        }
        if !settings.gapless {
            player.handle.send(Command::SetGapless(false));
        }
        player
    }

    /// Monta o player com a saída e o fetch injetados — o seam dos
    /// testes, que precisam de saída falsa e de stream sem rede. Fora
    /// dos testes, use [`Self::new`].
    #[cfg(test)]
    pub(crate) fn with_parts(
        factory: Box<dyn OutputFactory>,
        fetch: Arc<dyn Fetch>,
        session: Entity<Session>,
        quality: AudioQuality,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::with_parts_in(factory, fetch, session, quality, None, cx)
    }

    /// O mesmo [`Self::with_parts`] com o dir de state — o seam dos
    /// testes da sessão de fila (regra 9), que precisam do arquivo em
    /// disco temporário.
    #[cfg(test)]
    pub(crate) fn with_parts_in(
        factory: Box<dyn OutputFactory>,
        fetch: Arc<dyn Fetch>,
        session: Entity<Session>,
        quality: AudioQuality,
        state_dir: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::start(
            factory,
            fetch,
            Arc::new(Mutex::new(None)),
            session,
            quality,
            ContentFilter::default(),
            true,
            false,
            String::new(),
            0.0,
            EqSettings::default(),
            state_dir,
            None,
            OutputSetup {
                maker: Arc::new(system_outputs),
                report: SharedReport::default(),
                device: None,
                options: OutputOptions::default(),
            },
            cx,
        )
    }

    /// O mesmo [`Self::with_parts`] com o cache de áudio num dir dado —
    /// o seam dos testes do cache de áudio (a 2.ª reprodução sai do disco,
    /// sem rede).
    #[cfg(test)]
    pub(crate) fn with_cached_parts(
        factory: Box<dyn OutputFactory>,
        fetch: Arc<dyn Fetch>,
        session: Entity<Session>,
        quality: AudioQuality,
        cache: AudioCache,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::start(
            factory,
            fetch,
            Arc::new(Mutex::new(None)),
            session,
            quality,
            ContentFilter::default(),
            true,
            false,
            String::new(),
            0.0,
            EqSettings::default(),
            None,
            Some(cache),
            OutputSetup {
                maker: Arc::new(system_outputs),
                report: SharedReport::default(),
                device: None,
                options: OutputOptions::default(),
            },
            cx,
        )
    }

    /// A sessão do player (as telas perguntam se está sem rede).
    pub(crate) fn session_for_view(&self) -> &Entity<Session> {
        &self.session
    }

    #[cfg(test)]
    pub(crate) fn session_for_test(&self) -> Entity<Session> {
        self.session.clone()
    }

    /// Troca a fábrica que o restart do motor usa (só testes: a saída de
    /// teste não é o ALSA do sistema).
    #[cfg(test)]
    pub(crate) fn with_output_maker(&mut self, maker: OutputMaker) {
        self.outputs = maker;
    }

    /// Liga o play report num dir de state (só testes: fora deles o
    /// reporter nasce no [`Self::new`] com o `state_dir` do app).
    #[cfg(test)]
    pub(crate) fn with_reporter(&mut self, state_dir: PathBuf, report_plays: bool) {
        self.reporter = Some(PlayReporter::spawn(state_dir, report_plays, self.api()));
    }

    /// Toca as faixas `ids`, resolvendo o manifesto de cada uma no
    /// runtime tokio. A geração guarda o play otimista: uma resolução
    /// atrasada de um play mais velho nunca sobrescreve o mais novo.
    pub fn play_ids(&mut self, ids: &[TrackId], cx: &mut Context<Self>) {
        if ids.is_empty() {
            return;
        }
        // Abrir uma faixa limpa o vídeo (tela + PiP).
        self.clear_video();
        self.pending_context = None;
        self.generation += 1;
        let era = self.generation;
        self.state = PlayerState::Loading { id: ids[0] };
        let Some(api) = self.api() else {
            // Sessão ainda fora do ar: toca quando SignedIn chegar.
            self.pending = Some(ids.to_vec());
            return;
        };
        // O clique ancora o relógio da latência.
        tidalgpui_engine::latency::click(ids[0].0);
        self.resolve_and_play(api, era, ids.to_vec(), cx);
    }

    /// Marca o vídeo corrente: o card de vídeo toca por aqui —
    /// streaming apenas, sem guardar para offline. A tela
    /// de vídeo (`Route::Video`) lê daqui; o som do vídeo segue a trilha
    /// do engine ([`tidalgpui_engine::video`]).
    ///
    /// Resolve o manifesto na hora, com guarda de geração como o áudio:
    /// um play mais novo descarta esta resolução. DASH limpo e HLS limpo
    /// carregam a trilha de vídeo do motor; protegido avisa sem baixar
    /// nada. Uma recusa com algo tocando para o motor antes do aviso.
    pub fn play_video(&mut self, video: &model::Video, cx: &mut Context<Self>) {
        self.video_now = Some(video.clone());
        self.pending = None;
        self.pending_context = None;
        self.generation += 1;
        let era = self.generation;
        // O que tocava quando o vídeo foi pedido: a recusa (HLS,
        // protegido, erro) o para em vez de soar sob o aviso.
        let was_playing = matches!(self.state, PlayerState::Playing { .. });
        self.state = PlayerState::Loading {
            id: TrackId(video.id.0),
        };
        let Some(api) = self.api() else {
            self.state = PlayerState::Notice(messages::ERROR_NOT_SIGNED_IN.text().into());
            cx.notify();
            return;
        };
        let video = video.clone();
        let task = cx.spawn(async move |this, cx| {
            let resolved = crate::runtime::spawn(async move {
                api.video_playbackinfo(model::VideoId(video.id.0)).await
            })
            .await;
            let _ = this.update(cx, |player, cx| {
                player.apply_video_resolved(era, video, was_playing, resolved, cx)
            });
        });
        self._tasks.push(task);
        cx.notify();
    }

    /// A resolução do vídeo chegou: SE a geração ainda é a atual, carrega
    /// a trilha de vídeo do motor. Uma geração velha é descartada — o
    /// play mais novo já tomou o estado.
    ///
    /// `was_playing` é o que tocava no clique: nas recusas o motor
    /// para antes do aviso, espelhando o `apply_resolved` quando tudo
    /// falha — o pedido do usuário vence o que estava em curso.
    fn apply_video_resolved(
        &mut self,
        era: u64,
        video: model::Video,
        was_playing: bool,
        resolved: Result<Result<model::VideoStream, ApiError>, tokio::task::JoinError>,
        cx: &mut Context<Self>,
    ) {
        if self.generation != era {
            return;
        }
        let stream = match resolved {
            Ok(Ok(stream)) => stream,
            Ok(Err(error)) => {
                if was_playing {
                    self.handle.send(Command::Stop);
                }
                self.state = PlayerState::Notice(api_error_text(&error));
                cx.notify();
                return;
            }
            Err(_) => {
                if was_playing {
                    self.handle.send(Command::Stop);
                }
                self.state = PlayerState::Notice(messages::SOMETHING_WRONG.text().into());
                cx.notify();
                return;
            }
        };
        if stream.mpd.is_none() && stream.hls_master.is_none() {
            // Sem manifesto (nem MPD nem mestre HLS): com algo tocando, o
            // motor para antes do aviso.
            if was_playing {
                self.handle.send(Command::Stop);
            }
            self.state = PlayerState::Notice(messages::VIDEO_NOT_SUPPORTED.text().into());
            cx.notify();
            return;
        }
        // O id é vídeo: o resolver do motor o resolve pela rota de vídeo
        // (também nas retentativas do hold), nunca pela de faixas.
        self.video_ids
            .lock()
            .expect("ids de vídeo")
            .insert(video.id.0);
        let artists: Vec<String> = video
            .artists
            .iter()
            .map(|artist| artist.name.clone())
            .collect();
        let track = EngineTrack {
            id: video.id.0,
            title: video.title.clone(),
            artist: artists.join(", "),
            duration_secs: video.duration_secs,
            isrc: None,
            artist_ids: Vec::new(),
        };
        let mut meta = TrackMeta::plain(
            &video.title,
            &artists.join(", "),
            video.duration_secs,
            // Nominal: vídeo não tem tier de áudio; espelha a referência.
            AudioQuality::High,
        );
        meta.cover = video.cover.clone();
        self.meta.insert(track.id, meta);
        self.video_meta.insert(video.id.0, video.clone());
        if was_playing {
            // O vídeo interrompe o que toca sem apagar a fila: entra
            // como play-next (a fila manual toca antes do contexto, regra
            // 2) e o play pula para ele — o contexto do usuário segue
            // intacto em volta e retoma no fim. É o mais próximo de
            // "video + followers" sem uma fila própria de vídeos.
            // Com o motor parado o `Next` não sai do `Idle`, então o vídeo
            // carrega sozinho como um contexto de uma faixa.
            self.handle.send(Command::InsertNext(track));
            self.handle.send(Command::Next);
        } else {
            let context_uri = format!("tidal:video:{}", video.id.0);
            self.report_context = context_uri.clone();
            self.context_name = None;
            self.context_name_uri = context_uri.clone();
            self.history.start_context();
            self.handle.send(Command::Load {
                context_uri,
                tracks: vec![track],
                start: Start::Beginning,
            });
        }
        self.state = PlayerState::Loading {
            id: TrackId(video.id.0),
        };
        // O play report ignora URIs de vídeo (`is_video_uri`): a listen
        // não sobe e a biblioteca não a guarda como faixa.
        self.report_seq += 1;
        self.report_state(Playback::Loading, 0);
        cx.notify();
    }

    /// O vídeo corrente, se um card de vídeo tocou.
    pub fn current_video(&self) -> Option<model::VideoId> {
        self.video_now.as_ref().map(|video| video.id)
    }

    /// Um play de áudio: o vídeo corrente cai (a tela de
    /// vídeo esvazia e o PiP aberto fecha pela guarda de geração do
    /// `sync_player`) e o id sai do conjunto de vídeos — com ele fora,
    /// o `current_track` volta a nomear faixas. Os metadados do vídeo
    /// saem junto para um `Started` atrasado do motor não o assumir como
    /// faixa (o `apply` ignora eventos sem metadados).
    fn clear_video(&mut self) {
        let Some(video) = self.video_now.take() else {
            return;
        };
        self.video_ids
            .lock()
            .expect("ids de vídeo")
            .remove(&video.id.0);
        self.meta.remove(&video.id.0);
        self.video_meta.remove(&video.id.0);
    }

    /// Os dados do vídeo corrente, para a tela de vídeo.
    pub fn current_video_full(&self) -> Option<model::Video> {
        self.video_now.clone()
    }

    /// O canal de vídeo com a geração, num lock só: a página toma o
    /// canal novo quando a geração muda, sem esperar desconexão.
    pub fn video_stream(
        &self,
    ) -> (
        u64,
        Option<std::sync::mpsc::Receiver<TimedFrame>>,
        Option<std::sync::Arc<VideoGate>>,
    ) {
        self.handle.video_stream()
    }

    /// O [`Self::play_context_from`] de um contexto que já vai inteiro.
    #[cfg(test)]
    pub(crate) fn play_context(
        &mut self,
        context: PlayContext,
        name: Option<String>,
        ids: &[TrackId],
        start: StartAt,
        cx: &mut Context<Self>,
    ) {
        self.play_context_from(context, name, ids, start, None, cx);
    }

    /// Toca uma página com o contexto REAL (queue.md §12-16, §21-44): o
    /// uri que "Playing from" nomeia e o play report mapeia
    /// (`tidal:album/playlist/artist/mix`, ou `list:` para as listas sem
    /// página). `StartAt::Index` é a linha clicada: o motor começa SÓ nela
    /// (`Load` cedo, `Start::Index(0)` + janela `partial`), o resto
    /// do contexto chega por `Place` quando a resolução dos outros ids
    /// volta — o som não espera a playlist inteira (§21-44). A resolução
    /// é a mesma de sempre (catálogo + `playbackinfo`), agora fora do
    /// caminho do som.
    ///
    /// Com `rest`, o contexto continua no catálogo: a partir dessa posição
    /// as páginas são lidas aqui, depois de o contexto pedido assumir, e
    /// juntam à fila uma a uma — sair da página não corta o que falta.
    pub(crate) fn play_context_from(
        &mut self,
        context: PlayContext,
        name: Option<String>,
        ids: &[TrackId],
        start: StartAt,
        rest: Option<u32>,
        cx: &mut Context<Self>,
    ) {
        if ids.is_empty() {
            return;
        }
        // Abrir um contexto limpa o vídeo (tela + PiP).
        self.clear_video();
        self.pending = None;
        self.generation += 1;
        let era = self.generation;
        let start_index = match start {
            StartAt::Beginning => 0,
            StartAt::Index(index) => index.min(ids.len() - 1),
        };
        let clicked = ids[start_index];
        // O clique ancora o relógio da latência.
        tidalgpui_engine::latency::click(clicked.0);
        // O id latido viaja para a fase 2 (o `phase2_total` o usa).
        let clicked_lat = clicked.0;
        let context_uri = context.uri(ids);
        // O contexto já nomeia o report; a barra só assume a linha clicada
        // quando o catálogo confirma que ela existe (a fase 1 abaixo). Um
        // id morto vira aviso sem pôr uma faixa fantasma no now playing.
        self.report_context = context_uri.clone();
        self.context_name = name.clone();
        self.context_name_uri = context_uri.clone();
        self.history.start_context();
        let Some(api) = self.api() else {
            self.pending_context = Some(PendingPlay {
                context,
                name,
                ids: ids.to_vec(),
                start,
                rest,
            });
            cx.notify();
            return;
        };
        let quality = self.quality;
        let content = self.content;
        let ids = ids.to_vec();
        let feed = self.feed_era;
        self.context_pending = Some((era, feed));
        let local = self.local_store();
        // O cache de áudio e os streams em voo viajam para as
        // fases por valor (baratos de clonar, como a loja local).
        let audio_cache = self.audio_cache.clone();
        let pending_audio = self.pending_audio.clone();
        // O manifesto da fase 1 segue para o motor sem refetch.
        let manifests = self.manifests.clone();
        // A fase 1 e a fase 2 partilham as resoluções em voo.
        let inflight = self.inflight.clone();
        // A fase 1 saiu para o runtime.
        tidalgpui_engine::latency::span(clicked.0, "f1_spawn");
        let task = cx.spawn(async move |this, cx| {
            // Fase 1: SÓ a linha pedida — o som começa sem esperar as
            // outras faixas do contexto chegarem.
            let early = match crate::runtime::spawn({
                let api = api.clone();
                let local = local.clone();
                let manifests = manifests.clone();
                let audio_cache = audio_cache.clone();
                let pending_audio = pending_audio.clone();
                let inflight = inflight.clone();
                async move {
                    resolve_one(
                        &api,
                        quality,
                        content,
                        clicked,
                        local,
                        &manifests,
                        audio_cache,
                        pending_audio,
                        inflight,
                    )
                    .await
                }
            })
            .await
            {
                Ok(result) => result,
                Err(_) => Err(messages::SOMETHING_WRONG.text().to_string()),
            };
            let early_ok = early.is_ok();
            let current = this
                .update(cx, |player, cx| {
                    if player.generation != era {
                        return false;
                    }
                    if let Ok((track, meta)) = &early {
                        player.meta.insert(track.id, meta.clone());
                        player.sync_blocked();
                        player.state = PlayerState::Loading { id: clicked };
                        // A fase 1 resolveu, o Load saiu.
                        tidalgpui_engine::latency::span(track.id, "f1_load_send");
                        player.handle.send(Command::Load {
                            context_uri: context_uri.clone(),
                            tracks: vec![track.clone()],
                            start: Start::Index(0),
                        });
                        player.report_seq += 1;
                        player.report_state(Playback::Loading, 0);
                    } else if let Err(reason) = &early {
                        // Política da fase: a linha morta avisa e o resto
                        // do contexto ainda pode tocar (o play_ids antigo).
                        player.state =
                            PlayerState::Notice(skip_notice(&[(clicked, reason.clone())]));
                    }
                    cx.notify();
                    true
                })
                .unwrap_or(false);
            if !current {
                return;
            }
            // Fase 2: o resto do contexto, na ordem dele, com no máximo 4
            // resoluções de fundo em voo; cada resposta ancora no índice
            // de origem. Os ids que falharam ficam fora (o motor os
            // pularia de qualquer jeito).
            let phase2 = crate::runtime::spawn({
                let api = api.clone();
                let ids = ids.clone();
                let local = local.clone();
                let manifests = manifests.clone();
                let audio_cache = audio_cache.clone();
                let pending_audio = pending_audio.clone();
                let inflight = inflight.clone();
                async move {
                    resolve_in_order(ids, start_index, BG_RESOLVE_LIMIT, move |id| {
                        let api = Arc::clone(&api);
                        let local = local.clone();
                        let manifests = manifests.clone();
                        let audio_cache = audio_cache.clone();
                        let pending_audio = pending_audio.clone();
                        let inflight = inflight.clone();
                        async move {
                            resolve_one(
                                &api,
                                quality,
                                content,
                                id,
                                local,
                                &manifests,
                                audio_cache,
                                pending_audio,
                                inflight,
                            )
                            .await
                        }
                    })
                    .await
                }
            })
            .await;
            let (mut slots, skipped) = match phase2 {
                Ok(result) => result,
                Err(_) => (
                    std::iter::repeat_with(|| None).take(ids.len()).collect(),
                    Vec::new(),
                ),
            };
            let placed = this.update(cx, |player, cx| {
                if player.generation != era {
                    return false;
                }
                if let Ok(item) = &early {
                    slots[start_index] = Some(item.clone());
                }
                // O contexto filtrado, na ordem: o índice clicado vira a
                // ocorrência certa depois das faixas barradas saírem.
                let mut tracks = Vec::with_capacity(ids.len());
                let mut at = None;
                let mut meta = HashMap::with_capacity(ids.len());
                for (index, slot) in slots.into_iter().enumerate() {
                    let Some((track, track_meta)) = slot else {
                        continue;
                    };
                    if index == start_index {
                        at = Some(tracks.len());
                    }
                    meta.insert(track.id, track_meta);
                    tracks.push(track);
                }
                if tracks.is_empty() {
                    player.state = PlayerState::Notice(skip_notice(&skipped));
                    cx.notify();
                    return false;
                }
                player.adopt_meta(meta);
                // O filtro pode ter mudado enquanto o resto resolvia.
                player.sync_blocked();
                if early_ok {
                    // A clicada já está tocando: o contexto assume em
                    // volta dela (a janela `partial` do motor fecha).
                    player.handle.send(Command::Place { tracks, at });
                    // Um morto mais adiante na lista não pode apagar a
                    // faixa que já está tocando: o aviso só aparece
                    // enquanto a clicada ainda carrega (o `Started` o
                    // substitui), como no play_ids antigo.
                    if !skipped.is_empty() && matches!(player.state, PlayerState::Loading { .. }) {
                        player.state = PlayerState::Notice(skip_notice(&skipped));
                    }
                } else {
                    // A linha pedida não existe mais: o resto do contexto
                    // toca do começo, como o play_ids sempre fez.
                    player.state = if skipped.is_empty() {
                        PlayerState::Loading {
                            id: TrackId(tracks[0].id),
                        }
                    } else {
                        PlayerState::Notice(skip_notice(&skipped))
                    };
                    // A fase 2 resolveu, o Load saiu.
                    tidalgpui_engine::latency::span(tracks[0].id, "f1_load_send");
                    player.handle.send(Command::Load {
                        context_uri: context_uri.clone(),
                        tracks,
                        start: Start::Beginning,
                    });
                    player.report_seq += 1;
                    player.report_state(Playback::Loading, 0);
                }
                cx.notify();
                true
            });
            // A fase 2 terminou (o resto do
            // contexto resolveu, com ou sem Place).
            tidalgpui_engine::latency::span(clicked_lat, "phase2_total");
            // Fase 3: as páginas que o pedido não trazia.
            if let Some(offset) = rest.filter(|_| placed.unwrap_or(false)) {
                let name = name.as_deref().unwrap_or(messages::THIS_LIST.text());
                Self::feed_pages(&this, cx, api, context, name, offset, (era, feed)).await;
            }
            let _ = this.update(cx, |player, _| {
                if player.context_pending == Some((era, feed)) {
                    player.context_pending = None;
                }
            });
        });
        self._tasks.push(task);
        cx.notify();
    }

    /// Um contexto novo assume: os metadados dele substituem os antigos,
    /// mas o que ainda está na fila guarda os seus — a fila manual, a
    /// faixa da barra e o History.
    fn adopt_meta(&mut self, mut meta: HashMap<u64, TrackMeta>) {
        let view = &self.queue_view;
        let queued = view
            .current
            .iter()
            .chain(&view.queued)
            .chain(self.history.tracks())
            .map(|track| track.id);
        for id in self.hand_queued.iter().copied().chain(queued) {
            if let Some(old) = self.meta.get(&id) {
                meta.entry(id).or_insert_with(|| old.clone());
            }
        }
        self.meta = meta;
    }

    /// As páginas de um contexto a partir de `offset`, lidas uma a uma e
    /// juntadas à fila; a que falha avisa. Um play mais novo (ou outro
    /// motor) encerra a leitura.
    async fn feed_pages(
        this: &WeakEntity<Self>,
        cx: &mut AsyncApp,
        api: Arc<TidalApi>,
        context: PlayContext,
        name: &str,
        mut offset: u32,
        era: (u64, u64),
    ) {
        loop {
            let read = crate::runtime::spawn({
                let api = api.clone();
                let context = context.clone();
                async move { context_page(&api, &context, offset).await }
            })
            .await;
            let next = this.update(cx, |player, cx| {
                if (player.generation, player.feed_era) != era {
                    return None;
                }
                match read {
                    Ok(Ok(page)) => {
                        let next = next_offset(offset, &page);
                        player.extend_context(page.items);
                        next
                    }
                    Ok(Err(error @ (ApiError::Network(_) | ApiError::Offline))) => {
                        player.note_network_error(cx);
                        log::debug!("página do contexto sem rede ({error})");
                        report_cut_context(name, cx);
                        None
                    }
                    _ => {
                        report_cut_context(name, cx);
                        None
                    }
                }
            });
            match next {
                Ok(Some(next)) => offset = next,
                _ => break,
            }
        }
    }

    /// (§21-44) Uma página seguinte do contexto chegou: as faixas juntam ao
    /// fim da ordem pelo `Command::ExtendContext` do motor, sem tocar de
    /// novo o que já passou. Entram como o catálogo as deu — o manifesto e
    /// a qualidade saem na vez de cada uma, sem um pedido por faixa agora.
    /// O que o TIDAL não toca ou o filtro de conteúdo barra fica fora.
    pub(crate) fn extend_context(&mut self, tracks: Vec<model::Track>) {
        let tracks: Vec<model::Track> = tracks
            .into_iter()
            .filter(|track| track.streamable && self.content.allows(track))
            .collect();
        if tracks.is_empty() {
            return;
        }
        let mut engine_tracks = Vec::with_capacity(tracks.len());
        for track in &tracks {
            engine_tracks.push(engine_track(track));
            self.meta
                .entry(track.id.0)
                .or_insert_with(|| TrackMeta::catalog(track, self.quality));
        }
        self.handle.send(Command::ExtendContext {
            tracks: engine_tracks,
        });
    }

    /// O contexto que toca ainda está chegando (a fila não está inteira).
    pub fn context_loading(&self) -> bool {
        self.context_pending == Some((self.generation, self.feed_era))
    }

    /// Monta o motor, a bomba de eventos, o relógio da posição e o play
    /// report (fila em disco no `state_dir`, flush a cada 30 s e no quit).
    ///
    /// O `crossfade_secs` vem das configurações (`Settings::crossfade_secs`,
    /// 0 = desligado): o motor o recebe UMA vez,
    /// no começo, com `Command::SetCrossfade` (ele mesmo segura o valor no
    /// teto de 12 s); os Ajustes o trocam depois com `set_crossfade_secs`.
    #[allow(clippy::too_many_arguments)]
    fn start(
        factory: Box<dyn OutputFactory>,
        fetch: Arc<dyn Fetch>,
        api: Arc<Mutex<Option<Arc<TidalApi>>>>,
        session: Entity<Session>,
        quality: AudioQuality,
        content: ContentFilter,
        report_plays: bool,
        lastfm_enabled: bool,
        lastfm_key: String,
        crossfade_secs: f32,
        eq: EqSettings,
        state_dir: Option<PathBuf>,
        audio_cache: Option<AudioCache>,
        output: OutputSetup,
        cx: &mut Context<Self>,
    ) -> Self {
        // A API da sessão, se já houver; o observe mantém o slot a par.
        *api.lock().expect("slot da api") = session.read(cx).api();
        // A costura da F4: o motor resolve o manifesto de cada faixa NA
        // HORA de tocá-la, sobre o `playback_info` da sessão.
        // (adaptativo) a qualidade da PRÓXIMA resolução vem deste estado:
        // o motor manda a direção pela costura `Resolver::apply_quality`
        // no FIM de cada faixa, ANTES de resolver a seguinte.
        let adaptive = Arc::new(Mutex::new(AdaptiveQuality::new(quality)));
        let resolver_restoring = Arc::new(AtomicBool::new(false));
        // A loja local da conta: o resolver prefere o arquivo
        // baixado (sem rede) e só então cai no online.
        let local: Arc<Mutex<Option<DownloadStore>>> = Arc::new(Mutex::new(None));
        // A era/conta esperada da loja: a abertura atrasada de outra
        // conta nunca assume (v. `refresh_local_store`).
        let local_want: Arc<Mutex<(u64, Option<String>)>> = Arc::new(Mutex::new((0, None)));
        // (regra 14) O resolver lê o filtro vigente deste slot.
        let resolver_content = Arc::new(Mutex::new(content));
        // Os ids de vídeo que o resolver resolve pela rota de vídeo.
        let video_ids: Arc<Mutex<HashSet<u64>>> = Arc::new(Mutex::new(HashSet::new()));
        // Os manifestos que a fase 1 já buscou (o resolver consome
        // sem refetch; o retry de um expirado resolve de novo).
        let manifests: ManifestCache = Arc::new(Mutex::new(HashMap::new()));
        // Os streams em voo do cache: o resolver registra, o fetch
        // que alimenta o motor guarda. O restart reaproveita os dois
        // (vão no `fetch` e no `resolver` guardados).
        let pending_audio: PendingAudio = Arc::new(Mutex::new(HashMap::new()));
        let fetch: Arc<dyn Fetch> = match &audio_cache {
            Some(cache) => Arc::new(CachingFetch::new(
                fetch,
                Some(cache.clone()),
                Arc::clone(&pending_audio),
            )),
            None => fetch,
        };
        // O teto de altura do HLS, lido do ajuste a cada clipe.
        let video_quality: Arc<Mutex<VideoQuality>> = Arc::new(Mutex::new(VideoQuality::default()));
        let resolver: Arc<dyn Resolver> = Arc::new(LibraryResolver {
            slot: Arc::clone(&api),
            adaptive: Arc::clone(&adaptive),
            restoring: Arc::clone(&resolver_restoring),
            local: Arc::clone(&local),
            content: Arc::clone(&resolver_content),
            videos: Arc::clone(&video_ids),
            manifests: Arc::clone(&manifests),
            audio_cache: audio_cache.clone(),
            pending: Arc::clone(&pending_audio),
            video_quality: Arc::clone(&video_quality),
        });
        let (events_tx, events) = async_channel::unbounded();
        // O dir de state alimenta também o play report (fila em disco); o
        // motor pega a memória de recentes dele.
        let reporter_dir = state_dir.clone();
        let handle = start_engine(
            factory,
            Arc::clone(&fetch),
            Arc::clone(&resolver),
            Box::new(move |event| {
                // O canal é sem limites: o motor nunca bloqueia.
                let _ = events_tx.send_blocking(event);
            }),
            reporter_dir.clone(),
        );
        // O crossfade das configurações vai para o motor AGORA (antes de
        // qualquer faixa: o motor nasce com ele desligado).
        if crossfade_secs > 0.0 {
            handle.send(Command::SetCrossfade(crossfade_secs));
        }
        // O EQ da conta vai junto (flat/desligado é o padrão do motor, e
        // o `is_active` falso nem entra no caminho do áudio).
        if eq.is_active() {
            handle.send(Command::SetEq(eq.clone()));
        }
        // A bomba de eventos: cada evento do motor vira estado da entidade,
        // aplicado na thread da UI pelo `WeakEntity::update` + `notify`.
        let drain = Self::spawn_drain(events, cx);
        // O relógio da posição: um tique de 250 ms enquanto houver faixa
        // tocando; fora de `Playing` o tique não muda nada.
        let position = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(POSITION_TICK).await;
                if this
                    .update(cx, |player, cx| player.tick_position(cx))
                    .is_err()
                {
                    return; // a entidade sumiu
                }
            }
        });
        // A sessão manda a API corrente e avisa o logout (que para a
        // reprodução, decisão registrada no ledger da fase).
        let observe = cx.observe(&session, |player, _session, cx| {
            player.session_changed(cx);
        });
        let library_observe = shared_library::shared(cx).map(|library| {
            cx.observe(&library, |player, library, cx| {
                player.library_changed(library, cx);
            })
        });
        // O play report: fila em disco no dir de state (sem dir — testes —
        // fica só em RAM, sem arquivo); o flush do quit manda o que espera.
        let reporter =
            reporter_dir.map(|dir| PlayReporter::spawn(dir, report_plays, session.read(cx).api()));
        if let Some(reporter) = &reporter {
            reporter.set_lastfm_enabled(lastfm_enabled);
            reporter.set_lastfm_offline(session.read(cx).is_offline());
        }
        let on_quit = cx.on_app_quit(|player, _cx| player.prepare_quit());
        let mut player = Self {
            session,
            api,
            handle,
            meta: HashMap::new(),
            hand_queued: HashSet::new(),
            restore_era: 0,
            state: PlayerState::Idle,
            stream_format: None,
            volume: 1.0,
            volume_before_mute: None,
            quality,
            adaptive: Arc::clone(&adaptive),
            generation: 0,
            last_seek_secs: 0.0,
            pending: None,
            pending_context: None,
            reporter,
            lastfm_key,
            lastfm_user: None,
            lastfm_secret_set: false,
            lastfm_busy: false,
            lastfm_error: None,
            lastfm_era: 0,
            lastfm_login_era: 0,
            report_seq: 0,
            report_seek: 0,
            page_play: 0,
            feed_era: 0,
            context_pending: None,
            queue_era: 0,
            queueing: HashSet::new(),
            report_context: String::new(),
            context_name: None,
            context_name_uri: String::new(),
            queue_view: QueueView::default(),
            history: QueueHistory::default(),
            blocks: Blocks::default(),
            block_era: 0,
            blocked_sent: BlockedSet::default(),
            blocked_user: None,
            content,
            resolver_content,
            manifests,
            audio_cache,
            pending_audio,
            inflight: ResolveInflight::default(),
            _tasks: vec![position],
            _observe: observe,
            _on_quit: on_quit,
            state_dir,
            _library: library_observe,
            resolver_restoring,
            now_playing_open: false,
            video_now: None,
            video_meta: HashMap::new(),
            video_ids,
            queue_account: None,
            queue_save: None,
            shuffle: false,
            repeat: RepeatMode::Off,
            fetch,
            resolver,
            local,
            local_want,
            drain,
            outputs: output.maker,
            output_report: output.report,
            audio_device: output.device,
            output_options: output.options,
            crossfade_secs,
            // O motor nasce no padrão (adaptável e gapless ligados,
            // normalizar desligado); o `from_settings` ajusta o que fugir
            // dele logo acima.
            adaptive_streaming: true,
            normalize_volume: false,
            autoplay: true,
            gapless: true,
            video_quality: Arc::clone(&video_quality),
            eq,
            eq_settings: None,
        };
        // (regra 13) Sessão já de pé ao abrir: as listas de bloqueio são
        // lidas UMA vez agora; fora do `SignedIn`, o `session_changed` as
        // pede quando o login chegar.
        let user = signed_in_user(player.session.read(cx));
        if let Some(user) = user {
            player.blocked_user = Some(user);
            player.start_block_read(cx);
        }
        // (regra 9) Sessão já de pé ao abrir: a conta é a dona da sessão
        // de fila — a que ela mesma salvou por última volta PAUSADA na
        // posição salva (o `SignedIn` que chegar depois restaura pelo
        // `session_changed`).
        player.queue_account = user.map(|id| id.to_string());
        player.restore_queue_session(cx);
        // Biblioteca já aberta ao nascer: a loja local abre agora;
        // senão o observe (`library_changed`) a abre quando chegar.
        if let Some(library) = shared_library::shared(cx) {
            let handle = library.read(cx).handle();
            if handle.is_some() {
                player.refresh_local_store(handle, cx);
            }
        }
        // A conta last.fm que já dormia no cofre vale desde o início; o
        // cofre lê fora da thread da UI e a config cai no reporter.
        if player.reporter.is_some() {
            player.refresh_lastfm(cx);
        }
        player
    }

    /// A bomba de eventos: cada evento do motor vira estado da entidade,
    /// aplicado na thread da UI pelo `WeakEntity::update`.
    fn spawn_drain(events: async_channel::Receiver<Event>, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                if this
                    .update(cx, |player, cx| player.apply(event, cx))
                    .is_err()
                {
                    return; // a entidade sumiu
                }
            }
        })
    }

    /// A API corrente da sessão, lida do slot.
    fn api(&self) -> Option<Arc<TidalApi>> {
        self.api.lock().expect("slot da api").clone()
    }

    /// A sessão está logada sem rede (manual ou automático): o play resolve
    /// do que está guardado.
    fn offline(&self, cx: &App) -> bool {
        self.session.read(cx).is_offline()
    }

    /// Uma resposta de rede chegou: zera as falhas seguidas da sessão.
    fn note_network_ok(&self, cx: &mut Context<Self>) {
        self.session
            .update(cx, |session, _| session.note_network_ok());
    }

    /// A rede falhou: conta para o offline automático (na terceira seguida
    /// a sessão cai no guardado, e a fila segue).
    fn note_network_error(&self, cx: &mut Context<Self>) {
        let tripped = self.session.update(cx, |session, cx| {
            let tripped = session.note_network_error();
            if tripped {
                cx.notify();
            }
            tripped
        });
        if tripped {
            cx.notify();
        }
    }

    /// A resolução do play corre no runtime tokio e volta pela tarefa
    /// que a espera; [`Self::apply_resolved`] confere a geração.
    fn resolve_and_play(
        &mut self,
        api: Arc<TidalApi>,
        era: u64,
        ids: Vec<TrackId>,
        cx: &mut Context<Self>,
    ) {
        let quality = self.quality;
        let content = self.content;
        let local = self.local_store();
        // O manifesto da fase 1 segue para o motor sem refetch.
        let manifests = self.manifests.clone();
        // O cache e os streams em voo viajam por valor.
        let audio_cache = self.audio_cache.clone();
        let pending_audio = self.pending_audio.clone();
        // A restauração partilha as resoluções em voo como o play.
        let inflight = self.inflight.clone();
        // A fase 1 saiu para o runtime.
        tidalgpui_engine::latency::span(ids[0].0, "f1_spawn");
        let task = cx.spawn(async move |this, cx| {
            let resolved: Result<Resolved, String> = crate::runtime::spawn(async move {
                resolve(
                    &api,
                    quality,
                    content,
                    &ids,
                    local,
                    &manifests,
                    audio_cache,
                    pending_audio,
                    inflight,
                )
                .await
            })
            .await
            .map_err(|_| messages::SOMETHING_WRONG.text().to_string());
            // A entidade pode ter sumido; a resolução morre com ela.
            let _ = this.update(cx, |player, cx| player.apply_resolved(era, resolved, cx));
        });
        self._tasks.push(task);
    }

    /// A resolução chegou: SE a geração ainda é a atual, guarda os
    /// metadados e manda o motor tocar. Uma geração velha é descartada —
    /// o play mais novo já tomou o estado.
    ///
    /// Política da fase (pular e continuar): o id que falhou não aborta a
    /// fila — o que resolveu toca e a recusa vira aviso. Se TUDO falhou,
    /// o motor não recebe `Play` nenhum (nunca fila vazia) e o estado
    /// fica no aviso com a razão da primeira recusa.
    fn apply_resolved(
        &mut self,
        era: u64,
        resolved: Result<Resolved, String>,
        cx: &mut Context<Self>,
    ) {
        if self.generation != era {
            return;
        }
        match resolved {
            Ok(Resolved {
                tracks,
                meta,
                skipped,
            }) => {
                if tracks.is_empty() {
                    // Tudo falhou: nada entra no motor — e, se a fila
                    // velha ainda toca, o play novo a manda parar: o
                    // pedido do usuário vence o que estava em curso.
                    if matches!(self.state, PlayerState::Playing { .. }) {
                        self.handle.send(Command::Stop);
                    }
                    self.state = PlayerState::Notice(skip_notice(&skipped));
                } else {
                    self.adopt_meta(meta);
                    self.sync_blocked();
                    // Com recusas na resolução, o aviso delas é o estado
                    // até a faixa que tocou anunciar o `Started`.
                    self.state = if skipped.is_empty() {
                        PlayerState::Loading {
                            id: TrackId(tracks[0].id),
                        }
                    } else {
                        PlayerState::Notice(skip_notice(&skipped))
                    };
                    // O contexto nomeia a lista pedida ("list:<ids>"):
                    // a costura completa do contexto (playlist/álbum de
                    // verdade) é tarefa posterior da fase.
                    let context_uri = format!(
                        "list:{}",
                        tracks
                            .iter()
                            .map(|track| track.id.to_string())
                            .collect::<Vec<_>>()
                            .join(",")
                    );
                    self.report_context = context_uri.clone();
                    // O play direto do app é uma lista sem página: não há
                    // nome humano a mostrar (o painel usa o rótulo
                    // genérico).
                    self.context_name = None;
                    self.context_name_uri = context_uri.clone();
                    // (regra 4) um contexto novo começa com o History
                    // vazio; a faixa que ainda toca é do contexto velho e
                    // não entra nele
                    self.history.start_context();
                    // A fase 1 resolveu, o Load saiu.
                    tidalgpui_engine::latency::span(tracks[0].id, "f1_load_send");
                    self.handle.send(Command::Load {
                        context_uri,
                        tracks,
                        start: Start::Beginning,
                    });
                    // A faixa nova é outra sessão de listen (carregando,
                    // ainda sem som: sem PLAYBACK_START até o `Started`).
                    self.report_seq += 1;
                    self.report_state(Playback::Loading, 0);
                }
            }
            Err(notice) => self.state = PlayerState::Notice(notice),
        }
        cx.notify();
    }

    /// Um evento do motor virou estado da entidade.
    ///
    /// Eventos de uma fila que já não existe (o id saiu dos metadados)
    /// são ignorados — nunca desfazem o estado atual. Cada um agenda a
    /// gravação da sessão de fila (o debounce cobre a rajada — regra 9).
    fn apply(&mut self, event: Event, cx: &mut Context<Self>) {
        self.schedule_queue_save(cx);
        match event {
            Event::Started { id, params } => {
                let Some(meta) = self.meta.get(&id) else {
                    return;
                };
                self.stream_format = Some((id, StreamFormat::from_params(&params)));
                // Avanço vídeo→vídeo pela fila do motor: o `Started` do
                // id que está em `video_ids` atualiza o vídeo corrente
                // com os metadados do vídeo (só `play_video` gravava).
                let is_video = self.video_ids.lock().expect("ids de vídeo").contains(&id);
                if is_video {
                    self.video_now = self.video_meta.get(&id).cloned();
                }
                self.state = PlayerState::Playing {
                    id: TrackId(id),
                    paused: false,
                    position_secs: 0.0,
                    duration_secs: meta.duration_secs,
                    actual_quality: meta.actual_quality,
                };
                // last.fm: o retrato do que começou sai antes do
                // `report_state` (&mut self) encerrar o empréstimo do meta.
                let now_playing = (!is_video).then(|| tidalgpui_lastfm::TrackMeta {
                    artist: meta.artist.clone(),
                    title: meta.title.clone(),
                    album: meta.album.clone(),
                });
                // O som começou: outra sessão de listen com PLAYBACK_START.
                self.report_seq += 1;
                self.report_state(Playback::Playing, 0);
                // A guarda (ligado, conectado, online) mora no reporter.
                if let (Some(meta), Some(reporter)) = (now_playing, &self.reporter) {
                    reporter.update_now_playing(meta);
                }
                // A UI assumiu o som (Playing).
                tidalgpui_engine::latency::span(id, "started_ui");
            }
            Event::Paused => {
                let mut position_secs = 0.0;
                if let PlayerState::Playing {
                    paused,
                    position_secs: at,
                    ..
                } = &mut self.state
                {
                    *paused = true;
                    position_secs = *at;
                }
                self.report_state(Playback::Paused, (position_secs * 1000.0) as u32);
            }
            Event::Resumed => {
                let mut position_secs = 0.0;
                if let PlayerState::Playing {
                    paused,
                    position_secs: at,
                    ..
                } = &mut self.state
                {
                    *paused = false;
                    position_secs = *at;
                }
                self.report_state(Playback::Playing, (position_secs * 1000.0) as u32);
            }
            // A faixa foi recusada (4xx/DRM): o aviso fica visível até a
            // próxima faixa começar (ou o usuário pedir outra).
            Event::Skipped { id, reason } => {
                self.video_ids.lock().expect("ids de vídeo").remove(&id);
                self.state = PlayerState::Notice(reason);
                self.report_state(Playback::Stopped, 0);
            }
            // Fim da fila: nada tocando — mas um aviso pendente (a razão
            // da última recusa) permanece visível.
            Event::QueueEnded => {
                if !matches!(self.state, PlayerState::Notice(_)) {
                    self.state = PlayerState::Idle;
                }
                self.report_state(Playback::Stopped, 0);
            }
            // (autoplay, queue.md §76-77) O contexto exauriu e o motor pede
            // a rádio da semente: a resposta (`ContinueWith`) continua a
            // fila sozinha — inclusive a estação da página de rádio, que
            // toca como contexto e emenda a próxima mistura no fim.
            Event::NeedAutoplay { seed } => self.answer_autoplay(seed, cx),
            // O fim natural encerra a listen (o fim é interpolado pelo
            // reporter); o hold segura a faixa sem contar o trecho.
            Event::Finished { id } => {
                self.video_ids.lock().expect("ids de vídeo").remove(&id);
                self.report_state(Playback::Stopped, 0)
            }
            Event::Held { .. } => {
                let position_ms = match &self.state {
                    PlayerState::Playing { position_secs, .. } => (*position_secs * 1000.0) as u32,
                    _ => 0,
                };
                self.report_state(Playback::Paused, position_ms);
            }
            // O retrato da fila (painel da Task 10) nomeia o contexto de
            // onde a faixa atual toca — é o sourceType/sourceId do report —
            // e move a faixa que saiu para o History (regra 4).
            Event::QueueChanged(view) => {
                self.report_context = view.context_uri.clone();
                // Um contexto que o motor trocou sozinho (autoplay) não é
                // o da página que nomeou o play: o nome velho cai.
                if view.context_uri != self.context_name_uri {
                    self.context_name = None;
                    self.context_name_uri = view.context_uri.clone();
                }
                self.history
                    .note_change(self.queue_view.current.as_ref(), view.current.as_ref());
                self.queue_view = view;
            }
            // (adaptativo) a direção já foi aplicada pela costura
            // `Resolver::apply_quality`, antes da resolução da próxima
            // faixa: aqui não há nada a mudar — a faixa corrente NUNCA
            // troca de qualidade no meio; o próximo manifesto já pede o
            // degrau novo.
            Event::QualitySuggestion { .. } => {}
            // Parou (comando ou motor): nada tocando — e o aviso
            // pendente, que explica a parada, permanece visível.
            Event::Stopped => {
                if !matches!(self.state, PlayerState::Notice(_)) {
                    self.state = PlayerState::Idle;
                }
                self.report_state(Playback::Stopped, 0);
            }
        }
        cx.notify();
    }

    /// (autoplay, queue.md §76-77) O contexto exauriu e o motor pede a
    /// rádio da semente: as faixas de `track_radio` voltam como
    /// `ContinueWith`, com a estação como contexto — a fila continua
    /// sozinha (a estação da página de rádio inclusive). Sem API ou sem
    /// faixas, a fila encerra como antes. A geração guarda: um play novo
    /// durante a busca descarta a resposta (nunca desfaz o play mais novo
    /// — a política otimista da ponte).
    fn answer_autoplay(&mut self, seed: EngineTrack, cx: &mut Context<Self>) {
        // Autoplay desligado: a fila exausta para no fim (o motor
        // emite `QueueEnded` sozinho, sem estação).
        if !self.autoplay {
            return;
        }
        let Some(api) = self.api() else {
            return;
        };
        let era = self.generation;
        let quality = self.quality;
        let task = cx.spawn(async move |this, cx| {
            let result = crate::runtime::spawn(async move {
                api.track_radio(TrackId(seed.id), AUTOPLAY_LIMIT).await
            })
            .await;
            let _ = this.update(cx, |player, cx| {
                if player.generation != era {
                    return; // um play novo venceu: a rádio velha morre aqui
                }
                let tracks = match result {
                    Ok(Ok(tracks)) => tracks,
                    _ => return,
                };
                let mut engine_tracks = Vec::with_capacity(tracks.len());
                for track in &tracks {
                    // (regra 14) O filtro de conteúdo vale no autoplay como
                    // no resto; bloqueadas o motor passa na vez (regra 13).
                    if !player.content.allows(track) {
                        continue;
                    }
                    engine_tracks.push(engine_track(track));
                    player
                        .meta
                        .insert(track.id.0, TrackMeta::catalog(track, quality));
                }
                if engine_tracks.is_empty() {
                    return;
                }
                // A continuação automática também é áudio: o vídeo sai.
                player.clear_video();
                player.handle.send(Command::ContinueWith {
                    tracks: engine_tracks,
                    station_uri: Some(format!("tidal:station:track:{}", seed.id)),
                });
                cx.notify();
            });
        });
        self._tasks.push(task);
    }

    /// Alimenta o play report com um retrato do que o motor está fazendo
    /// (sem reporter — testes sem dir de state — não faz nada).
    fn report_state(&mut self, playback: Playback, position_ms: u32) {
        let Some(reporter) = &self.reporter else {
            return;
        };
        let track = match &self.state {
            PlayerState::Playing { id, .. } | PlayerState::Loading { id } => {
                let video = self.video_ids.lock().expect("ids de vídeo").contains(&id.0);
                self.meta.get(&id.0).map(|meta| ReportTrack {
                    id: id.0,
                    // Vídeo usa a URI de vídeo: o guarda `is_video_uri`
                    // do report a trata (sem upload, sem biblioteca).
                    uri: if video {
                        format!("tidal:video:{}", id.0)
                    } else {
                        format!("tidal:track:{}", id.0)
                    },
                    duration_ms: meta.duration_secs.saturating_mul(1000),
                    quality: Some(meta.actual_quality),
                    meta: meta.listen_meta(),
                })
            }
            PlayerState::Idle | PlayerState::Notice(_) => None,
        };
        reporter.observe(&Report {
            sequence: self.report_seq,
            track,
            playback,
            position_ms,
            seek_sequence: self.report_seek,
            context_uri: self.report_context.clone(),
        });
    }

    /// O tique do relógio: lê a posição ouvida do motor e, se mudou,
    /// marca a entidade para re-renderizar — e alimenta o play report
    /// (a amostragem é o que deteta os seeks por salto > 3 s).
    fn tick_position(&mut self, cx: &mut Context<Self>) {
        let PlayerState::Playing {
            paused,
            position_secs,
            ..
        } = &mut self.state
        else {
            return;
        };
        if let Some(secs) = self.handle.position_secs()
            && (*position_secs - secs).abs() > f64::EPSILON
        {
            *position_secs = secs;
            let (paused, secs) = (*paused, secs);
            self.report_state(
                if paused {
                    Playback::Paused
                } else {
                    Playback::Playing
                },
                (secs * 1000.0) as u32,
            );
            cx.notify();
        }
    }

    /// O dono da biblioteca trocou o banco. Soltá-lo (logout ou troca de
    /// conta) encerra a listen em curso antes: o canal do reporter é FIFO,
    /// então a escuta entra no banco da conta de antes.
    fn library_changed(&mut self, library: Entity<SharedLibrary>, cx: &mut Context<Self>) {
        let handle = library.read(cx).handle();
        if let Some(reporter) = &self.reporter {
            if handle.is_none() {
                reporter.finish_listen();
            }
            reporter.set_library(handle.clone());
        }
        self.refresh_local_store(handle, cx);
    }

    /// A loja local da conta para o resolver: aberta do banco da conta +
    /// `state/offline`. Sem banco ou sem dir, o resolver é só online.
    ///
    /// Cada pedido é outra era: a tarefa só assume a loja se a era e a
    /// conta ainda forem as do pedido — o logout no meio da abertura (ou a
    /// abertura de outra conta que chegou depois) não restaura nem troca a
    /// loja atual.
    fn refresh_local_store(
        &mut self,
        handle: Option<tidalgpui_library::LibraryHandle>,
        cx: &mut Context<Self>,
    ) {
        let Some(handle) = handle else {
            let mut want = self.local_want.lock().expect("loja local");
            want.0 = want.0.wrapping_add(1);
            want.1 = None;
            *self.local.lock().expect("loja local") = None;
            return;
        };
        let Some(state_dir) = self.state_dir.clone() else {
            return;
        };
        let account = handle.account_id().to_owned();
        let era = {
            let mut want = self.local_want.lock().expect("loja local");
            want.0 = want.0.wrapping_add(1);
            want.1 = Some(account.clone());
            want.0
        };
        let local = Arc::clone(&self.local);
        let want = Arc::clone(&self.local_want);
        cx.spawn(async move |_, _| {
            let root = state_dir.join(LOCAL_OFFLINE_DIR);
            let opened =
                crate::runtime::spawn(async move { DownloadStore::open(&handle, &root).await })
                    .await;
            let Ok(Ok(store)) = opened else {
                return;
            };
            let assign = {
                let current = want.lock().expect("loja local");
                current.0 == era && current.1.as_deref() == Some(account.as_str())
            };
            if assign {
                *local.lock().expect("loja local") = Some(store);
            }
        })
        .detach();
    }

    /// A loja local corrente (clone barato), se a conta a abriu.
    fn local_store(&self) -> Option<DownloadStore> {
        self.local.lock().expect("loja local").clone()
    }

    /// A loja local da conta já abriu.
    #[cfg(test)]
    pub(crate) fn has_local_store(&self) -> bool {
        self.local_store().is_some()
    }

    /// Fixa a loja local (só testes: fora deles ela abre do banco da conta).
    #[cfg(test)]
    pub(crate) fn set_local_store(&mut self, store: Option<DownloadStore>) {
        *self.local.lock().expect("loja local") = store;
    }

    /// A sessão mudou: sincroniza a API do slot, desata o play pendente
    /// no `SignedIn` e, fora dele, para a reprodução — a faixa em curso
    /// não sobrevive ao logout (decisão no ledger da fase). O play report
    /// segue a conta: os eventos só saem com o token da conta deles.
    fn session_changed(&mut self, cx: &mut Context<Self>) {
        *self.api.lock().expect("slot da api") = self.session.read(cx).api();
        let signed_in = matches!(
            self.session.read(cx).state(),
            crate::session::AuthState::SignedIn { .. }
        );
        // (regra 13) Outra conta (ou logout): as listas de bloqueio não
        // são dela. Limpa, manda o vazio ao motor e relê quando entrar.
        let user = signed_in_user(self.session.read(cx));
        if user != self.blocked_user {
            // O que uma conta pediu e ainda vinha não vale na outra.
            if self.blocked_user.is_some() {
                self.generation += 1;
                self.feed_era += 1;
                self.cancel_queueing();
            }
            self.blocked_user = user;
            self.block_era += 1;
            self.blocks.clear();
            self.sync_blocked();
            if user.is_some() {
                self.start_block_read(cx);
            }
        }
        if let Some(reporter) = &self.reporter {
            let offline = self.session.read(cx).is_offline()
                || self.api().is_some_and(|api| api.is_offline());
            reporter.set_lastfm_offline(offline);
            if signed_in {
                reporter.set_account(self.api());
            } else {
                // Logout encerra a listen em curso e troca de conta.
                reporter.finish_listen();
                reporter.set_account(None);
            }
        }
        if signed_in {
            if let Some(pending) = self.pending_context.take() {
                self.play_context_from(
                    pending.context,
                    pending.name,
                    &pending.ids,
                    pending.start,
                    pending.rest,
                    cx,
                );
            } else if let Some(ids) = self.pending.take() {
                self.play_ids(&ids, cx);
            }
        }
        if !signed_in && matches!(self.state, PlayerState::Playing { .. }) {
            self.handle.send(Command::Stop);
        }
        // O EQ é por conta: o login tardio (e a troca de
        // conta) reaplica o salvo dela sem abrir a página; sem conta,
        // volta ao padrão. Sem mudança, nada vai ao motor.
        if let Some(settings) = self.eq_settings.clone() {
            let saved = settings
                .read(cx)
                .eq_of(user.map(|id| id.to_string()).as_deref());
            self.apply_eq(saved, cx);
        }
        // (regra 9) A sessão de fila é por conta: a que entra restaura o
        // que ela mesma salvou por última (o logout apaga o arquivo —
        // o que entra começa da fila que a CONTA deixou, nunca da fila
        // de outra conta).
        let queue_account = user.map(|id| id.to_string());
        if self.queue_account != queue_account {
            if let (Some(state_dir), Some(previous)) =
                (self.state_dir.as_deref(), self.queue_account.take())
            {
                queue_session::purge(state_dir, &previous);
            }
            self.queue_account = queue_account;
            // o painel é da conta: a fila e o History de outra não ficam
            self.queue_view = QueueView::default();
            self.history.clear();
            self.restore_queue_session(cx);
        }
        cx.notify();
    }

    /// (regra 9) A sessão de fila da conta voltou: o motor põe a barra
    /// pausada na posição salva e o contexto (a ordem exata em volta)
    /// chega com `Place` quando o catálogo responde. Rede fora segura a
    /// faixa na posição (a política do motor — nada a fazer aqui).
    fn restore_queue_session(&mut self, cx: &mut Context<Self>) {
        let Some(account) = self.queue_account.clone() else {
            return;
        };
        let Some(state_dir) = self.state_dir.as_deref() else {
            return;
        };
        let Some(saved) = queue_session::read(state_dir, &account) else {
            return;
        };
        // (regra 4) o History do painel volta com a sessão
        self.history.restore(saved.history.clone());
        // O now playing volta aberto como estava (regra 9).
        self.now_playing_open = saved.now_playing_open;
        // O volume salvo volta antes do retrato: o primeiro bloco já sai
        // nele.
        if (self.volume - saved.volume).abs() > f32::EPSILON {
            self.volume = saved.volume;
            self.handle.send(Command::SetVolume(saved.volume));
        }
        self.restore_snapshot(saved.snapshot, cx);
    }

    /// (regra 9) Põe a barra pausada na posição do retrato e completa a
    /// ordem com o contexto buscado no catálogo. É o miolo da restauração
    /// da sessão e do restart do motor na troca de dispositivo.
    fn restore_snapshot(&mut self, snapshot: EngineSnapshot, cx: &mut Context<Self>) {
        // A sessão restaurada é áudio: um vídeo à mostra é velho.
        self.clear_video();
        // A fila manual e o History também se anunciam na vez deles.
        for track in snapshot
            .current
            .iter()
            .map(|(track, _)| track)
            .chain(&snapshot.queued)
            .chain(self.history.tracks())
        {
            self.meta.entry(track.id).or_insert_with(|| {
                TrackMeta::plain(
                    &track.title,
                    &track.artist,
                    track.duration_secs,
                    self.quality,
                )
            });
        }
        self.hand_queued
            .extend(snapshot.queued.iter().map(|track| track.id));
        // A barra mostra a faixa salva pausada na posição (regra 9:
        // começar o app NÃO toca nada — o Play retoma daqui).
        if let Some((track, _)) = &snapshot.current {
            self.state = PlayerState::Playing {
                id: TrackId(track.id),
                paused: true,
                position_secs: snapshot.position_secs.unwrap_or(0.0),
                duration_secs: track.duration_secs,
                actual_quality: self.quality,
            };
        }
        // (regra 9) A janela da restauração: enquanto o contexto da
        // sessão está a caminho, uma recusa DEFINITIVA do resolve segura
        // a faixa (a fila vazia pularia para fora dela).
        self.context_name = None;
        self.context_name_uri = snapshot.context_uri.clone();
        self.resolver_restoring.store(true, Ordering::SeqCst);
        self.shuffle = snapshot.shuffle;
        self.repeat = snapshot.repeat;
        self.handle.send(Command::Restore(snapshot.clone()));
        // O contexto REAL (`tidal:album/playlist/artist/mix/collection`
        // ou `list:<ids>`) volta do catálogo e completa a ordem exata em
        // volta da faixa da barra (`Place`); as páginas além do que o
        // retrato conhecia juntam depois (`ExtendContext`). A faixa que o
        // TIDAL não tem mais fica fora e o retrato remapeia — a barra cede
        // à próxima do contexto (r. 9). O filtro de conteúdo (r. 14) vale
        // no restore: uma faixa barrada depois de salva não toca.
        self.restore_era += 1;
        let restore = self.restore_era;
        let Some(api) = self.api() else {
            self.resolver_restoring.store(false, Ordering::SeqCst);
            return;
        };
        let content = self.content;
        let era = (self.generation, self.feed_era);
        self.context_pending = Some(era);
        // Sem rede (ou para o contexto dos guardados), o contexto volta da
        // loja local: as faixas baixadas, na ordem salva, com os metadados
        // dela — a sessão de fila restaura offline com as faixas locais.
        let offline = self.offline(cx);
        let local = self.local_store();
        let from_store = offline
            || matches!(
                context_source(&snapshot.context_uri),
                ContextSource::Pages(PlayContext::Downloads)
            );
        let loaded = if offline {
            match context_source(&snapshot.context_uri) {
                ContextSource::Pages(ref context) => loaded_context(context, cx),
                _ => None,
            }
        } else {
            None
        };
        let task = cx.spawn(async move |this, cx| {
            let context_uri = snapshot.context_uri.clone();
            let needed = Needed::of(&snapshot);
            let read = if from_store {
                crate::runtime::spawn(async move {
                    fetch_context_offline(local.as_ref(), content, &context_uri, loaded, needed)
                        .await
                })
                .await
                .unwrap_or_default()
            } else {
                crate::runtime::spawn({
                    let api = api.clone();
                    async move { fetch_context(&api, content, &context_uri, needed).await }
                })
                .await
                .unwrap_or_else(|_| Fetched {
                    failed: true,
                    ..Fetched::default()
                })
            };
            let source = context_source(&snapshot.context_uri);
            let name = match source {
                ContextSource::Pages(PlayContext::Liked) => messages::LIKED_SONGS.text(),
                _ => messages::THIS_LIST.text(),
            };
            let rest = this.update(cx, |player, cx| {
                if player.restore_era == restore {
                    player.resolver_restoring.store(false, Ordering::SeqCst);
                }
                // um play mais novo venceu: o contexto salvo não é o dele
                if (player.generation, player.feed_era) != era {
                    return None;
                }
                if read.failed {
                    report_cut_context(name, cx);
                }
                let rest = read.rest;
                player.place_restored(snapshot, read, cx);
                rest
            });
            if let (Ok(Some(offset)), ContextSource::Pages(context)) = (rest, source) {
                Self::feed_pages(&this, cx, api, context, name, offset, era).await;
            }
            let _ = this.update(cx, |player, _| {
                if player.context_pending == Some(era) {
                    player.context_pending = None;
                }
            });
        });
        self._tasks.push(task);
    }

    /// (regra 9) O contexto salvo voltou do catálogo: o motor completa a
    /// ordem em volta da faixa da barra.
    fn place_restored(
        &mut self,
        snapshot: EngineSnapshot,
        mut read: Fetched,
        cx: &mut Context<Self>,
    ) {
        // O filtro pode ter mudado durante a leitura.
        read.tracks.retain(|track| self.content.allows(track));
        // Sem contexto vivo nenhum (rede fora, tudo removido): o retrato
        // segue como o Restore o pôs — o motor segura a faixa na posição.
        if read.tracks.is_empty() {
            return;
        }
        for track in &read.tracks {
            let quality = self
                .meta
                .get(&track.id.0)
                .map_or(self.quality, |meta| meta.actual_quality);
            let mut meta = TrackMeta::catalog(track, quality);
            // Sem catálogo (restore offline), a linha leve não traz
            // artistas: a barra segue com os nomes que o retrato já tinha.
            if track.artists.is_empty()
                && let Some(old) = self.meta.get(&track.id.0)
                && !old.artist.is_empty()
            {
                meta.artist.clone_from(&old.artist);
                meta.artists.clone_from(&old.artists);
            }
            self.meta.insert(track.id.0, meta);
        }
        let tracks: Vec<EngineTrack> = read.tracks.iter().map(engine_track).collect();
        let source = context_source(&snapshot.context_uri);
        let followed = match source {
            ContextSource::Pages(PlayContext::Liked) => follow_current(&snapshot, &tracks),
            _ => None,
        };
        let moved = followed.is_some();
        let saved = followed.unwrap_or_else(|| snapshot.clone());
        // `list:<ids>` guarda as linhas que o motor viu: é com elas que o
        // retrato deteta a faixa que morreu. Numa lista de página o
        // contexto vivo é a única ordem disponível (o índice salvo
        // degrada).
        let ids: Vec<u64> = match source {
            ContextSource::List(ids) => ids,
            _ => tracks.iter().map(|track| track.id).collect(),
        };
        // Sem linha salva, ou numa linha que a leitura cortada não
        // alcançou, não há faixa morta a detetar.
        let unknown = saved
            .pos
            .and_then(|pos| saved.order.get(pos))
            .is_none_or(|line| read.failed && *line >= ids.len());
        let remapped = if unknown {
            saved
        } else {
            remap_snapshot(&saved, &ids, &tracks)
        };
        let replaced = remapped.current != snapshot.current;
        if replaced && let Some((track, _)) = &remapped.current {
            // A faixa da barra morreu (ou o contexto mudou): a barra já
            // mostra a faixa certa.
            self.state = PlayerState::Playing {
                id: TrackId(track.id),
                paused: true,
                position_secs: remapped.position_secs.unwrap_or(0.0),
                duration_secs: track.duration_secs,
                actual_quality: self.quality,
            };
        }
        // o retrato remapeado volta como Restore antes do Place
        if replaced || moved {
            self.handle.send(Command::Restore(remapped));
        }
        self.handle.send(Command::Place { tracks, at: None });
        cx.notify();
    }

    /// O dispositivo exclusivo pedido (`None` = o compartilhado).
    pub fn audio_device(&self) -> Option<&str> {
        self.audio_device.as_deref()
    }

    /// O estado da saída para o status do seletor.
    pub fn output_state(&self) -> OutputState {
        OutputState {
            requested_exclusive: self.audio_device.is_some(),
            report: *self.output_report.lock().expect("relatório da saída"),
            volume: self.volume,
            crossfade_secs: self.crossfade_secs,
            lossy: matches!(self.quality, AudioQuality::Low | AudioQuality::High),
        }
    }

    /// Troca o dispositivo de saída (`Some(hw:…)` exclusivo, `None` o
    /// compartilhado) com um restart LIMPO do motor, mantendo a fila:
    /// retrato → o motor velho cai (drena, solta a placa e a reserva,
    /// grava os recentes) → o novo sobe com a fábrica do dispositivo →
    /// volume, crossfade e bloqueios voltam → o retrato é restaurado
    /// PAUSADO na posição (o `restore_snapshot` da sessão de fila; o
    /// contexto volta do catálogo). Quem tocava fica pausado: o Play
    /// retoma já no dispositivo novo. Mesmo dispositivo = nada a fazer.
    pub fn set_output_device(&mut self, device: Option<String>, cx: &mut Context<Self>) {
        if device == self.audio_device {
            return;
        }
        let options = self.output_options;
        self.restart_output(device, options, cx);
    }

    /// (regra 9) O retrato do motor vai para o arquivo da conta, 3 s
    /// depois da última mudança (o debounce); o quit e a suspensão do
    /// sistema (a energia, `power.rs`) gravam SEM esperar a janela. O
    /// arquivo é o envelope do cache de conta.
    pub(crate) fn save_queue_session(&mut self) {
        let Some(account) = self.queue_account.clone() else {
            return;
        };
        let Some(state_dir) = self.state_dir.as_deref() else {
            return;
        };
        let mut saved = Saved {
            snapshot: self.handle.snapshot(),
            volume: self.volume,
            now_playing_open: self.now_playing_open,
            history: self.history.tracks().to_vec(),
        };
        // Contexto de vídeo nunca vai para o disco — e nada
        // com o vídeo na barra ou na fila: depois do restart o id se
        // resolveria pela rota de faixas. O que já estava salvo (o áudio
        // de antes) segue valendo.
        if saved.snapshot.context_uri.starts_with("tidal:video:") {
            return;
        }
        let video = self.video_ids.lock().expect("ids de vídeo");
        if saved
            .snapshot
            .current
            .as_ref()
            .is_some_and(|(track, _)| video.contains(&track.id))
        {
            return;
        }
        saved
            .snapshot
            .queued
            .retain(|track| !video.contains(&track.id));
        saved.history.retain(|track| !video.contains(&track.id));
        if let Err(error) = queue_session::write(state_dir, &account, saved) {
            log::warn!("a sessão de fila não gravou: {error}");
        }
    }

    /// (regra 9) O que fecha com o app: o retrato da fila como ficou vai ao
    /// disco já e o motor pausa — a saída drena e a placa exclusiva devolve
    /// o mixer antes de o processo acabar; o future devolvido encerra a
    /// listen em curso e manda o que o play report tem na fila. Roda no quit
    /// e, antes dele, na saída pedida pelo sistema (`power.rs`).
    pub(crate) fn prepare_quit(&mut self) -> impl Future<Output = ()> + use<> {
        self.save_queue_session();
        self.handle.send(Command::Pause);
        // O retrato é respondido depois da pausa: é a espera por ela.
        let _ = self.handle.snapshot();
        let reporter = self.reporter.clone();
        async move {
            // O executor do GPUI não tem contexto tokio: o timer do
            // `shutdown` vive no runtime do app e quem chama só espera o
            // `JoinHandle` (que não precisa de contexto).
            if let Some(reporter) = reporter {
                let _ = crate::runtime::spawn(async move { reporter.shutdown().await }).await;
            }
        }
    }

    /// As faixas que esperam o login para tocar.
    #[cfg(test)]
    pub(crate) fn pending_for_test(&self) -> Option<Vec<TrackId>> {
        self.pending.clone()
    }

    /// O EQ em vigor (só testes: a página o aplica por conta).
    #[cfg(test)]
    pub(crate) fn eq_for_test(&self) -> &EqSettings {
        &self.eq
    }

    /// A qualidade pedida (só testes: os Ajustes a trocam em vivo).
    #[cfg(test)]
    pub(crate) fn quality_for_test(&self) -> AudioQuality {
        self.quality
    }

    /// Alimenta o play report com um retrato (o que o motor mandaria).
    #[cfg(test)]
    pub(crate) fn report_for_test(&self, report: &Report) {
        self.reporter
            .as_ref()
            .expect("player com play report")
            .observe(report);
    }

    /// (regra 9) Agenda a gravação: 3 s depois da ÚLTIMA mudança da fila
    /// o retrato vai para o arquivo — uma gravação por janela de
    /// silêncio, nunca por evento (o tique do debounce reinicia a janela).
    fn schedule_queue_save(&mut self, cx: &mut Context<Self>) {
        if self.state_dir.is_none() {
            return;
        }
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(QUEUE_SAVE_DEBOUNCE).await;
            let _ = this.update(cx, |player, _cx| player.save_queue_session());
        });
        self.queue_save = Some(task);
    }
}

/// A superfície que a barra do player (Task 7) chama e observa.
impl Player {
    /// O estado corrente, para a UI observar.
    pub fn state(&self) -> &PlayerState {
        &self.state
    }

    /// O formato real do fluxo da faixa em reprodução, quando o motor
    /// já o anunciou (`Started` dela); `None` fora de reprodução ou
    /// antes do anúncio — a pílula cai no rótulo do tier.
    pub fn stream_format(&self) -> Option<StreamFormat> {
        let PlayerState::Playing { id, .. } = &self.state else {
            return None;
        };
        self.stream_format
            .filter(|(started, _)| *started == id.0)
            .map(|(_, format)| format)
    }

    /// A posição ouvida da faixa em curso (segundos); 0 fora de `Playing`.
    ///
    /// Adicionado na Task 12: as letras sincronizadas seguem por aqui
    /// (`heard = position_secs * 1000`, atraso de saída 0 — a posição do
    /// motor já é a ouvida).
    pub fn position_secs(&self) -> f64 {
        match &self.state {
            PlayerState::Playing { position_secs, .. } => *position_secs,
            _ => 0.0,
        }
    }

    /// Se há faixa tocando (não pausada): o seguidor das letras só corre
    /// com som saindo.
    pub fn is_playing(&self) -> bool {
        matches!(&self.state, PlayerState::Playing { paused: false, .. })
    }

    /// Toca a estação como contexto (`Command::Load` com o uri da estação):
    /// a fila passa a nomear a rádio ("Playing from" conta a estação) e o
    /// fim natural continua nela (o motor já emenda estações). As faixas
    /// são as que a página mostra — sem re-resolver (a resolução do
    /// manifesto é na vez de cada faixa, pela costura `Resolver`).
    ///
    /// Adicionado na Task 12 (a página de rádio): o `context_uri` é o
    /// `station` (`tidal:station:<seed>`), não o `list:<ids>` do play
    /// comum. O filtro de conteúdo vale aqui como no resto (regra 14).
    pub fn play_station(
        &mut self,
        context_uri: String,
        tracks: &[model::Track],
        cx: &mut Context<Self>,
    ) {
        if tracks.is_empty() {
            return;
        }
        // Abrir a estação limpa o vídeo (tela + PiP).
        self.clear_video();
        self.generation += 1;
        let mut engine_tracks = Vec::with_capacity(tracks.len());
        let mut meta = HashMap::with_capacity(tracks.len());
        for track in tracks {
            if !self.content.allows(track) {
                continue;
            }
            engine_tracks.push(EngineTrack {
                id: track.id.0,
                title: track.title.clone(),
                artist: artist_names(track),
                duration_secs: track.duration_secs,
                isrc: track.isrc.clone(),
                artist_ids: track.artists.iter().map(|artist| artist.id.0).collect(),
            });
            meta.insert(track.id.0, TrackMeta::catalog(track, self.quality));
        }
        if engine_tracks.is_empty() {
            self.state = PlayerState::Notice(messages::STATION_EMPTY.text().into());
            cx.notify();
            return;
        }
        self.adopt_meta(meta);
        self.state = PlayerState::Loading {
            id: TrackId(engine_tracks[0].id),
        };
        self.report_context = context_uri.clone();
        // A página de rádio tem nome próprio ("Track Radio"); o painel
        // já rotula o contexto de estação, então não há título de página
        // a carregar aqui.
        self.context_name = None;
        self.context_name_uri = context_uri.clone();
        // (regra 4) um contexto novo começa com o History vazio.
        self.history.start_context();
        self.handle.send(Command::Load {
            context_uri,
            tracks: engine_tracks,
            start: Start::Beginning,
        });
        self.report_seq += 1;
        self.report_state(Playback::Loading, 0);
        cx.notify();
    }

    /// Título e artista da faixa em curso — ou da que está a caminho no
    /// `Loading` (os metadados chegam com a resolução). A barra do player
    /// mostra isso; `None` no `Idle`/`Notice`.
    ///
    /// Adicionado na Task 7: a barra precisa dos nomes da faixa, que o
    /// `PlayRequest` carrega e o estado não.
    pub fn now_playing(&self) -> Option<(&str, &str)> {
        let id = match &self.state {
            PlayerState::Playing { id, .. } | PlayerState::Loading { id } => id.0,
            PlayerState::Idle | PlayerState::Notice(_) => return None,
        };
        self.meta
            .get(&id)
            .map(|meta| (meta.title.as_str(), meta.artist.as_str()))
    }

    /// A faixa corrente (tocando, pausada ou carregando) com o que o MPRIS
    /// publica; `None` sem faixa.
    pub(crate) fn mpris_track(&self) -> Option<CurrentTrack> {
        let id = match &self.state {
            PlayerState::Playing { id, .. } | PlayerState::Loading { id } => *id,
            PlayerState::Idle | PlayerState::Notice(_) => return None,
        };
        let meta = self.meta.get(&id.0)?;
        Some(CurrentTrack {
            id,
            title: meta.title.clone(),
            artists: meta.artists.clone(),
            album: meta.album.clone(),
            cover: meta.cover.clone(),
            duration_secs: meta.duration_secs,
        })
    }

    /// Dá ao player a conta dona da sessão de fila, sem passar pelo login.
    #[cfg(test)]
    pub(crate) fn set_queue_account_for_test(&mut self, account: &str) {
        self.queue_account = Some(account.to_owned());
    }

    /// Põe o player num estado e faixa conhecidos, sem motor nem rede.
    #[cfg(test)]
    pub(crate) fn seed_for_test(&mut self, state: PlayerState, track: Option<&model::Track>) {
        if let Some(track) = track {
            self.meta
                .insert(track.id.0, TrackMeta::catalog(track, self.quality));
        }
        self.state = state;
    }

    /// A sequência de seeks e o destino do último (segundos): cada seek
    /// muda a sequência.
    pub(crate) fn seek_mark(&self) -> (u64, f64) {
        (self.report_seek, self.last_seek_secs)
    }

    /// O que o mudo guardou (`None` = não mutado): a barra e os atalhos
    /// gravam no settings para reabrir mutado depois de fechar assim.
    pub fn volume_before_mute(&self) -> Option<f32> {
        self.volume_before_mute
    }

    /// O volume atual, de 0.0 a 1.0 — o que a barra do player mostra no
    /// slider de volume.
    ///
    /// Adicionado na Task 7: o `volume` guarda o valor para a UI.
    pub fn volume_level(&self) -> f32 {
        self.volume
    }

    /// A tela cheia do now playing está aberta (o botão da capa da barra a
    /// alterna; a sessão de fila persiste — regra 9).
    pub fn now_playing_open(&self) -> bool {
        self.now_playing_open
    }

    /// Abre/fecha o now playing; grava a sessão de fila (debounce) para o
    /// estado voltar na próxima largada.
    pub fn set_now_playing_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.now_playing_open != open {
            self.now_playing_open = open;
            self.schedule_queue_save(cx);
            cx.notify();
        }
    }

    /// Alterna o now playing (o clique na capa da barra).
    pub fn toggle_now_playing(&mut self, cx: &mut Context<Self>) {
        self.set_now_playing_open(!self.now_playing_open, cx);
    }

    /// Pausa: drena e libera o dispositivo, sem gastar CPU.
    pub fn pause(&mut self, cx: &mut Context<Self>) {
        self.handle.send(Command::Pause);
        cx.notify();
    }

    /// Retoma de onde pausou.
    pub fn resume(&mut self, cx: &mut Context<Self>) {
        self.handle.send(Command::Resume);
        cx.notify();
    }

    /// Pausa se estiver tocando; retoma se estiver pausada.
    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        match &self.state {
            PlayerState::Playing { paused: false, .. } => self.pause(cx),
            _ => self.resume(cx),
        }
    }

    /// Salta para a posição `secs` da faixa em curso.
    pub fn seek(&mut self, secs: f64, cx: &mut Context<Self>) {
        self.handle.send(Command::Seek(secs));
        // O seek vira stop+start no play report (a sequência de seeks muda).
        self.report_seek += 1;
        self.last_seek_secs = secs;
        let playback = match &self.state {
            PlayerState::Playing { paused, .. } => {
                if *paused {
                    Playback::Paused
                } else {
                    Playback::Playing
                }
            }
            _ => Playback::Stopped,
        };
        self.report_state(playback, (secs * 1000.0) as u32);
        cx.notify();
    }

    /// Volume de 0.0 a 1.0: no controle do dispositivo quando a saída o
    /// tem, senão em software.
    pub fn volume(&mut self, value: f32, cx: &mut Context<Self>) {
        let value = value.clamp(0.0, 1.0);
        self.volume = value;
        self.volume_before_mute = None;
        self.handle.send(Command::SetVolume(value));
        cx.notify();
    }

    /// Liga as configurações vivas (o EQ salvo por conta): o login tardio
    /// e a troca de conta reaplicam sem abrir a página. O app chama ao
    /// montar o player; os testes do login tardio também.
    pub fn watch_eq_settings(&mut self, settings: Entity<Settings>, _cx: &mut Context<Self>) {
        self.eq_settings = Some(settings);
    }

    /// Aplica o ajuste do EQ da conta (a página do equalizador e a troca
    /// de conta chamam): sem mudança, nada é mandado ao motor.
    pub fn apply_eq(&mut self, eq: EqSettings, cx: &mut Context<Self>) {
        if self.eq == eq {
            return;
        }
        self.eq = eq.clone();
        self.handle.send(Command::SetEq(eq));
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn quality(&self) -> AudioQuality {
        self.quality
    }

    /// A qualidade pedida nova (os Ajustes): o teto adaptativo muda e a
    /// próxima resolução já parte dela. Sem mudança, nada acontece.
    pub fn set_quality(&mut self, quality: AudioQuality, cx: &mut Context<Self>) {
        if self.quality == quality {
            return;
        }
        self.quality = quality;
        self.adaptive
            .lock()
            .expect("qualidade adaptativa")
            .set_requested(quality);
        cx.notify();
    }

    /// Liga/desliga o play report (os Ajustes): desligar não reenvia a
    /// fila que espera — o reporter a descarta.
    pub fn set_report_plays(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if let Some(reporter) = &self.reporter {
            reporter.set_enabled(enabled);
        }
        cx.notify();
    }

    /// Liga/desliga o scrobble do last.fm (os Ajustes): o reporter
    /// para de enfileirar e de drenar na hora.
    pub fn set_lastfm_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if let Some(reporter) = &self.reporter {
            reporter.set_lastfm_enabled(enabled);
        }
        cx.notify();
    }

    /// Quem logou no last.fm, se houver (os Ajustes leem).
    pub(crate) fn lastfm_user(&self) -> Option<&str> {
        self.lastfm_user.as_deref()
    }

    /// O cofre tem o segredo da API guardado (os Ajustes leem).
    pub(crate) fn lastfm_secret_set(&self) -> bool {
        self.lastfm_secret_set
    }

    /// O login do last.fm corre agora (os Ajustes leem).
    pub(crate) fn lastfm_busy(&self) -> bool {
        self.lastfm_busy
    }

    /// O último erro legível do login do last.fm (os Ajustes leem).
    pub(crate) fn lastfm_error(&self) -> Option<&str> {
        self.lastfm_error.as_deref()
    }

    /// Relê sessão e segredo do cofre (fora da UI) e refaz a conta do
    /// reporter: sem os dois, ou sem chave, a conta cai para `None`.
    pub fn refresh_lastfm(&mut self, cx: &mut Context<Self>) {
        self.lastfm_era += 1;
        let era = self.lastfm_era;
        let store = self.session.read(cx).secret_store();
        cx.spawn(async move |this, cx| {
            let loaded = crate::runtime::spawn(async move {
                let session = crate::lastfm_auth::load_session(store.clone()).await;
                let secret = crate::lastfm_auth::load_secret(store).await;
                (session, secret)
            })
            .await;
            let _ = this.update(cx, |player, cx| {
                if player.lastfm_era != era {
                    return; // um gesto mais novo venceu o cofre
                }
                let (session, secret) = loaded.unwrap_or_default();
                player.lastfm_secret_set = secret.is_some();
                player.lastfm_user = session.as_ref().map(|data| data.name.clone());
                let config = session.and_then(|data| {
                    crate::lastfm_auth::client_from_parts_with_secret(&player.lastfm_key, secret)
                        .map(|client| LastFmConfig::new(client, data))
                });
                if let Some(reporter) = &player.reporter {
                    reporter.set_lastfm_config(config);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// A chave pública colada nos Ajustes vale na hora: relê o cofre
    /// com ela (o segredo e a sessão não mudam).
    pub fn set_lastfm_key(&mut self, key: String, cx: &mut Context<Self>) {
        self.lastfm_key = key;
        self.refresh_lastfm(cx);
        cx.notify();
    }

    /// Guarda o segredo colado no cofre (fora da UI) e relê a conta.
    pub fn save_lastfm_secret(&mut self, secret: String, cx: &mut Context<Self>) {
        let store = self.session.read(cx).secret_store();
        cx.spawn(async move |this, cx| {
            let saved = crate::runtime::spawn(async move {
                crate::lastfm_auth::save_secret(store, secret).await
            })
            .await;
            let _ = this.update(cx, |player, cx| {
                if matches!(saved, Ok(true)) {
                    player.lastfm_error = None;
                    player.refresh_lastfm(cx);
                } else {
                    player.lastfm_error = Some(messages::LASTFM_FAILED.text().to_string());
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Apaga o segredo do cofre (fora da UI) e relê a conta: sem
    /// segredo, o reporter fica sem conta e nada sai.
    pub fn clear_lastfm_secret(&mut self, cx: &mut Context<Self>) {
        // Limpar invalida qualquer login/leitura em curso (a era manda).
        self.lastfm_era += 1;
        let era = self.lastfm_era;
        let store = self.session.read(cx).secret_store();
        cx.spawn(async move |this, cx| {
            let _ =
                crate::runtime::spawn(async move { crate::lastfm_auth::clear_secret(store).await })
                    .await;
            let _ = this.update(cx, |player, cx| {
                if player.lastfm_era != era {
                    return; // um gesto mais novo venceu o cofre
                }
                player.lastfm_secret_set = false;
                if let Some(reporter) = &player.reporter {
                    reporter.set_lastfm_config(None);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Começa o login last.fm: pede o token, abre a página de
    /// autorização no navegador (`open::that`) e sonda a sessão a cada
    /// 5 s por até 300 s. Sem chave ou segredo, o erro diz o que falta
    /// antes de qualquer rede.
    pub fn lastfm_login(&mut self, cx: &mut Context<Self>) {
        if self.lastfm_busy {
            return;
        }
        let store = self.session.read(cx).secret_store();
        let key = self.lastfm_key.clone();
        self.lastfm_era += 1;
        let era = self.lastfm_era;
        self.lastfm_login_era = era;
        self.lastfm_busy = true;
        self.lastfm_error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let envio = crate::runtime::spawn(async move {
                let secret = crate::lastfm_auth::load_secret(store.clone()).await;
                let Some(client) = crate::lastfm_auth::client_from_parts_with_secret(&key, secret)
                else {
                    log::warn!("last.fm: login sem chave ou segredo no cofre");
                    return Err(tidalgpui_lastfm::LastFmError::Network);
                };
                let (token, url) = crate::lastfm_auth::begin_login(&client).await?;
                // Sem navegador aberto não há autorização para sondar:
                // falhar já em vez de esperar os 300 s em vão. O erro
                // do `open` não carrega a URL (vai a chave nela) — só
                // a classe vai ao log.
                if let Err(error) = open::that(&url) {
                    log::warn!(
                        "last.fm: o navegador não abriu para autorizar ({})",
                        error.kind()
                    );
                    return Err(tidalgpui_lastfm::LastFmError::Unexpected);
                }
                let session = match tokio::time::timeout(
                    Duration::from_secs(300),
                    crate::lastfm_auth::wait_session(&client, &token),
                )
                .await
                {
                    Ok(dentro) => dentro?,
                    Err(_) => {
                        log::warn!("last.fm: 300 s sem autorização no navegador");
                        return Err(tidalgpui_lastfm::LastFmError::Network);
                    }
                };
                // A sessão nova dorme no cofre antes de valer: se a
                // escrita falhar, o login NÃO conta como conectado
                // (senão o restart perde a sessão em silêncio).
                if !crate::lastfm_auth::save_session(store, session.clone()).await {
                    log::warn!("last.fm: sessão não guardada no cofre");
                    return Err(tidalgpui_lastfm::LastFmError::Unexpected);
                }
                Ok((client, session))
            })
            .await;
            let _ = this.update(cx, |player, cx| {
                // Quem limpa o `busy` é o dono dele (este login): um
                // gesto no meio (trocar a chave, salvar o segredo)
                // bumpe a era e descartaria o resto — mas o botão
                // Conectar não pode ficar preso até reiniciar o app.
                if player.lastfm_login_era == era {
                    player.lastfm_busy = false;
                }
                if player.lastfm_era != era {
                    cx.notify();
                    return; // desconectou ou mudou a conta no meio
                }
                match envio {
                    Ok(Ok((client, session))) => {
                        player.lastfm_user = Some(session.name.clone());
                        player.lastfm_secret_set = true;
                        if let Some(reporter) = &player.reporter {
                            reporter.set_lastfm_config(Some(LastFmConfig::new(client, session)));
                        }
                    }
                    Ok(Err(error)) => {
                        player.lastfm_error = Some(messages::LASTFM_FAILED.text().to_string());
                        log::warn!("last.fm: login falhou ({error})");
                    }
                    Err(_) => {
                        player.lastfm_error = Some(messages::LASTFM_FAILED.text().to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Desconecta o last.fm: apaga a sessão do cofre (fora da UI),
    /// derruba a conta do reporter e joga fora a fila pendente. A
    /// chave e o segredo ficam.
    pub fn lastfm_logout(&mut self, cx: &mut Context<Self>) {
        self.lastfm_era += 1;
        self.lastfm_busy = false;
        self.lastfm_error = None;
        self.lastfm_user = None;
        if let Some(reporter) = &self.reporter {
            reporter.set_lastfm_config(None);
        }
        let store = self.session.read(cx).secret_store();
        let queue = self
            .state_dir
            .as_ref()
            .map(|dir| dir.join(crate::play_report::LASTFM_QUEUE_FILE));
        cx.spawn(async move |_, _| {
            let _ = crate::runtime::spawn(async move {
                crate::lastfm_auth::clear_session(store).await;
                if let Some(queue) = queue {
                    let _ = tokio::task::spawn_blocking(move || {
                        let _ = std::fs::remove_file(queue);
                    })
                    .await;
                }
            })
            .await;
        })
        .detach();
        cx.notify();
    }

    /// O crossfade novo em segundos (0 = desligado, passo de 0,5 s),
    /// segurado no teto do motor: vai ao motor na hora e o status o conta.
    pub fn set_crossfade_secs(&mut self, secs: f32, cx: &mut Context<Self>) {
        let secs = secs.clamp(0.0, crate::settings::MAX_CROSSFADE_SECS);
        if self.crossfade_secs == secs {
            return;
        }
        self.crossfade_secs = secs;
        self.handle.send(Command::SetCrossfade(secs));
        cx.notify();
    }

    /// O streaming adaptável novo (os Ajustes): vai ao motor na hora.
    pub fn set_adaptive_streaming(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.adaptive_streaming == enabled {
            return;
        }
        self.adaptive_streaming = enabled;
        self.handle.send(Command::SetAdaptive(enabled));
        cx.notify();
    }

    /// O normalizar volume novo (os Ajustes): o limiter do motor segura o
    /// teto de pico a partir da próxima passada.
    pub fn set_normalize_volume(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.normalize_volume == enabled {
            return;
        }
        self.normalize_volume = enabled;
        self.handle.send(Command::SetNormalize(enabled));
        cx.notify();
    }

    /// O autoplay novo (os Ajustes): desligado, a fila exausta para no fim
    /// em vez de pedir rádio.
    pub fn set_autoplay(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.autoplay == enabled {
            return;
        }
        self.autoplay = enabled;
        cx.notify();
    }

    /// O gapless novo (os Ajustes): desligado, o motor para de pré-carregar
    /// (uma pré-carga engatada cai fora).
    pub fn set_gapless(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.gapless == enabled {
            return;
        }
        self.gapless = enabled;
        self.handle.send(Command::SetGapless(enabled));
        cx.notify();
    }

    /// O cache de áudio novo (os Ajustes): vale na hora para o app, o
    /// resolver e o fetch — os três guardam clones do mesmo objeto. Sem
    /// cache (testes sem dir), não há o que mover.
    pub fn set_audio_cache_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if let Some(cache) = &self.audio_cache {
            cache.set_enabled(enabled);
        }
        cx.notify();
    }

    /// O teto novo do cache de áudio (os Ajustes): vale na hora para os
    /// clones e o excedente sai do disco em seguida.
    pub fn set_audio_cache_max_bytes(&mut self, max: u64, cx: &mut Context<Self>) {
        if let Some(cache) = &self.audio_cache {
            cache.set_max_bytes(max);
            cache.prune();
        }
        cx.notify();
    }

    /// O cache de áudio, para os testes dos Ajustes lerem o que cada
    /// controle levou ao player (só testes).
    #[cfg(test)]
    pub(crate) fn audio_cache_for_test(&self) -> Option<AudioCache> {
        self.audio_cache.clone()
    }

    /// A qualidade de vídeo nova (os Ajustes): só guardada (o teto que a
    /// escolha de variante do vídeo lê).
    pub fn set_video_quality(&mut self, quality: VideoQuality, cx: &mut Context<Self>) {
        {
            let mut vigente = self.video_quality.lock().expect("qualidade de vídeo");
            if *vigente == quality {
                return;
            }
            *vigente = quality;
        }
        cx.notify();
    }

    /// Os interruptores de reprodução, para os testes dos Ajustes lerem o
    /// que cada controle levou ao player.
    #[cfg(test)]
    pub(crate) fn adaptive_streaming(&self) -> bool {
        self.adaptive_streaming
    }

    /// Se o normalizar volume vale (só testes: o limiter segura o teto).
    #[cfg(test)]
    pub(crate) fn normalize_volume(&self) -> bool {
        self.normalize_volume
    }

    /// Se a fila exausta pede rádio (só testes).
    #[cfg(test)]
    pub(crate) fn autoplay(&self) -> bool {
        self.autoplay
    }

    /// Se o motor pré-carrega a próxima faixa (só testes).
    #[cfg(test)]
    pub(crate) fn gapless(&self) -> bool {
        self.gapless
    }

    /// A qualidade de vídeo dos Ajustes (só testes).
    #[cfg(test)]
    pub(crate) fn video_quality(&self) -> VideoQuality {
        *self.video_quality.lock().expect("qualidade de vídeo")
    }

    /// O crossfade em segundos, para os Ajustes mostrarem (só testes).
    #[cfg(test)]
    pub(crate) fn crossfade_secs(&self) -> f32 {
        self.crossfade_secs
    }

    /// Buffer e política de pausa novos (os Ajustes): reinicia o motor com
    /// a fila preservada, como na troca de dispositivo. Sem mudança, nada
    /// a fazer.
    pub fn set_output_options(&mut self, options: OutputOptions, cx: &mut Context<Self>) {
        if self.output_options == options {
            return;
        }
        self.restart_output(self.audio_device.clone(), options, cx);
    }

    /// Reinicia o motor com outro dispositivo e/ou outras opções de saída,
    /// preservando a fila (pausado na posição): o retrato volta do
    /// catálogo, como na sessão de fila.
    fn restart_output(
        &mut self,
        device: Option<String>,
        options: OutputOptions,
        cx: &mut Context<Self>,
    ) {
        let snapshot = self.handle.snapshot();
        self.feed_era += 1;
        self.audio_device = device;
        self.output_options = options;
        *self.output_report.lock().expect("relatório da saída") = OutputReport::default();
        let factory = (self.outputs)(
            self.audio_device.as_deref(),
            self.output_options,
            Arc::clone(&self.output_report),
        );
        let interim = start_engine(
            Box::new(NoAudio),
            Arc::clone(&self.fetch),
            Arc::clone(&self.resolver),
            Box::new(|_| {}),
            None,
        );
        drop(std::mem::replace(&mut self.handle, interim));
        let (events_tx, events) = async_channel::unbounded();
        self.handle = start_engine(
            factory,
            Arc::clone(&self.fetch),
            Arc::clone(&self.resolver),
            Box::new(move |event| {
                let _ = events_tx.send_blocking(event);
            }),
            self.state_dir.clone(),
        );
        self.drain = Self::spawn_drain(events, cx);
        if self.crossfade_secs > 0.0 {
            self.handle.send(Command::SetCrossfade(self.crossfade_secs));
        }
        // O motor novo nasce no padrão: os interruptores que fugirem dele
        // vão de novo (a fila é preservada pelo retrato, como o resto).
        if !self.adaptive_streaming {
            self.handle.send(Command::SetAdaptive(false));
        }
        if self.normalize_volume {
            self.handle.send(Command::SetNormalize(true));
        }
        if !self.gapless {
            self.handle.send(Command::SetGapless(false));
        }
        if self.eq.is_active() {
            self.handle.send(Command::SetEq(self.eq.clone()));
        }
        self.handle.send(Command::SetVolume(self.volume));
        if self.blocked_sent != BlockedSet::default() {
            self.handle
                .send(Command::SetBlocked(self.blocked_sent.clone()));
        }
        self.restore_snapshot(snapshot, cx);
        cx.notify();
    }

    /// Sobe ou desce o volume em pontos percentuais.
    pub fn volume_by(&mut self, delta: i8, cx: &mut Context<Self>) {
        let percent = (self.volume * 100.0).round() + f32::from(delta);
        self.volume(percent / 100.0, cx);
    }

    /// Zera o volume ou devolve o de antes do mudo (50% quando o zero não
    /// veio do mudo; nunca menos que 5%).
    pub fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        if self.volume > 0.0 {
            let before = self.volume;
            self.volume(0.0, cx);
            self.volume_before_mute = Some(before);
        } else {
            let restore = self.volume_before_mute.unwrap_or(0.5).max(0.05);
            self.volume(restore, cx);
        }
    }

    /// Anda `delta` segundos na faixa em curso, sem sair dela. A posição vale
    /// na hora, para toques seguidos somarem antes de o motor responder.
    pub fn seek_by(&mut self, delta: f64, cx: &mut Context<Self>) {
        let PlayerState::Playing {
            position_secs,
            duration_secs,
            ..
        } = &mut self.state
        else {
            return;
        };
        let end = match *duration_secs {
            0 => f64::MAX,
            secs => f64::from(secs),
        };
        let target = (*position_secs + delta).clamp(0.0, end);
        *position_secs = target;
        self.seek(target, cx);
    }

    /// Salta para a próxima faixa da fila.
    pub fn next(&mut self, cx: &mut Context<Self>) {
        self.handle.send(Command::Next);
        cx.notify();
    }

    /// Volta uma faixa (recomeça a atual, como no TIDAL).
    pub fn prev(&mut self, cx: &mut Context<Self>) {
        // (regra 5) um Previous que chega numa faixa do History corta a
        // lista nela em vez de duplicar
        self.history.going_back();
        self.handle.send(Command::Prev);
        cx.notify();
    }

    /// Toca o contexto inteiro de uma página (álbum, playlist, artista ou mix)
    /// que só se conhece pelo id — o link `tidal:` que chega de fora.
    pub fn play_page_context(&mut self, context: PlayContext, cx: &mut Context<Self>) {
        self.play_from_catalog(context, None, cx);
    }

    /// "Play" de fora da página (a capa na sidebar e nos cards): toca o
    /// contexto inteiro do começo.
    pub fn play_whole_context(
        &mut self,
        context: PlayContext,
        name: String,
        cx: &mut Context<Self>,
    ) {
        self.play_from_catalog(context, Some(name), cx);
    }

    /// O som começa com a primeira página que tem o que tocar; as seguintes
    /// entram atrás. A resposta que chega depois de um play mais novo é
    /// descartada. Sem rede (ou com a rede morta no meio), toca o que está
    /// guardado do contexto, na ordem dele.
    fn play_from_catalog(
        &mut self,
        context: PlayContext,
        name: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.offline(cx) {
            self.play_from_local(context, name, cx);
            return;
        }
        let Some(api) = self.api() else {
            log::warn!("sem sessão: o contexto pedido não toca");
            return;
        };
        let content = self.content;
        let asked = self.next_page_play();
        let task = cx.spawn(async move |this, cx| {
            let wanted = context.clone();
            let read = crate::runtime::spawn(async move {
                let mut offset = 0;
                loop {
                    let page = context_page(&api, &wanted, offset).await?;
                    let next = next_offset(offset, &page);
                    let ids: Vec<TrackId> = page
                        .items
                        .iter()
                        .filter(|track| content.allows(track))
                        .map(|track| track.id)
                        .collect();
                    match next {
                        Some(next) if ids.is_empty() => offset = next,
                        _ => return Ok::<_, ApiError>((ids, next)),
                    }
                }
            })
            .await;
            let _ = this.update(cx, |player, cx| {
                if !player.is_latest_play(asked) {
                    return;
                }
                match read {
                    Ok(Ok((ids, rest))) if !ids.is_empty() => {
                        player.note_network_ok(cx);
                        player.play_context_from(context, name, &ids, StartAt::Beginning, rest, cx);
                    }
                    Ok(Err(error @ (ApiError::Network(_) | ApiError::Offline))) => {
                        log::debug!("contexto sem rede ({error}); cai no guardado");
                        player.note_network_error(cx);
                        player.play_from_local(context, name, cx);
                    }
                    _ => {
                        let name = name.as_deref().unwrap_or(messages::THIS_LIST.text());
                        crate::shell::toast::error(
                            messages::COULDNT_PLAY.fill(&[("name", &name)]),
                            cx,
                        );
                    }
                }
            });
        });
        self._tasks.push(task);
    }

    /// Toca o que está guardado do contexto, na ordem dele: as faixas da
    /// página aberta que têm cópia, ou tudo que está guardado. Sem nada,
    /// avisa em vez de segurar.
    fn play_from_local(
        &mut self,
        context: PlayContext,
        name: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let local = self.local_store();
        let content = self.content;
        let loaded = loaded_context(&context, cx);
        let asked = self.next_page_play();
        let offline_context = context.clone();
        let task = cx.spawn(async move |this, cx| {
            let ids = crate::runtime::spawn(async move {
                let Some(store) = local else {
                    return Vec::new();
                };
                match offline_context {
                    PlayContext::Downloads => downloaded_all(&store, content)
                        .await
                        .into_iter()
                        .map(|track| track.id)
                        .collect(),
                    _ => {
                        let tracks = loaded.unwrap_or_default();
                        if tracks.is_empty() {
                            // Sem a página aberta, a ordem é a da lista: a
                            // sincronização anota a posição de cada faixa.
                            match download_collection(&offline_context) {
                                Some(collection) => match store.tracks_of(&collection).await {
                                    Ok(ids) => ids
                                        .into_iter()
                                        .filter_map(|id| id.parse::<u64>().ok().map(TrackId))
                                        .collect(),
                                    Err(_) => Vec::new(),
                                },
                                None => Vec::new(),
                            }
                        } else {
                            downloaded_only(&store, content, tracks)
                                .await
                                .into_iter()
                                .map(|track| track.id)
                                .collect()
                        }
                    }
                }
            })
            .await
            .unwrap_or_default();
            let _ = this.update(cx, |player, cx| {
                if !player.is_latest_play(asked) {
                    return;
                }
                if ids.is_empty() {
                    let name = name.as_deref().unwrap_or(messages::THIS_LIST.text());
                    crate::shell::toast::error(messages::COULDNT_PLAY.fill(&[("name", &name)]), cx);
                } else {
                    player.play_context_from(context, name, &ids, StartAt::Beginning, None, cx);
                }
            });
        });
        self._tasks.push(task);
    }

    /// Toca tudo que está guardado (o contexto `tidal:offline`): com ou sem
    /// rede, a fila é a loja local.
    #[cfg(test)]
    pub fn play_downloads(&mut self, cx: &mut Context<Self>) {
        self.play_from_local(PlayContext::Downloads, Some("Downloads".to_string()), cx);
    }

    /// As faixas de um álbum, playlist ou mix INTEIRO (já sem o que o filtro
    /// de conteúdo barra): as da página, se ela as tem todas, senão lidas do
    /// catálogo fora do thread da UI. A leitura que falha numa página dá
    /// `None`, nunca uma lista pela metade. O menu de item a usa para o "Add
    /// to playlist"; `None` de fora sem sessão.
    pub(crate) fn read_context(
        &self,
        context: PlayContext,
        cx: &App,
    ) -> Option<impl Future<Output = Option<Vec<model::Track>>> + use<>> {
        let api = self.api()?;
        let content = self.content;
        let loaded = loaded_context(&context, cx);
        let offline = self.offline(cx);
        let local = self.local_store();
        let read = crate::runtime::spawn(async move {
            let tracks = match loaded {
                Some(tracks) => tracks,
                None => fetch_whole(&api, &context).await?,
            };
            let tracks: Vec<model::Track> = tracks
                .into_iter()
                .filter(|track| content.allows(track))
                .collect();
            if !offline {
                return Ok::<_, ApiError>(tracks);
            }
            let Some(store) = local else {
                return Ok(Vec::new());
            };
            Ok(downloaded_only(&store, content, tracks).await)
        });
        Some(async move { read.await.ok()?.ok() })
    }

    /// (regra 2) "Play next" / "Add to queue" de um contexto inteiro: as
    /// faixas tocáveis entram JUNTAS, na ordem dele e com as repetidas. Com a
    /// página inteira carregada é na hora; senão um aviso de carga fica até a
    /// última página chegar. Uma página que falha não deixa nada entrar, e o
    /// Clear ou a saída da conta largam o pedido.
    pub fn queue_context(
        &mut self,
        context: PlayContext,
        name: String,
        front: bool,
        cx: &mut Context<Self>,
    ) {
        let key = (context.uri(&[]), front);
        if self.queueing.contains(&key) {
            return;
        }
        // Sem rede, a página carregada decide — só entra o que está
        // guardado, na ordem dela.
        if self.offline(cx)
            && let Some(tracks) = loaded_context(&context, cx)
        {
            self.queue_downloaded(name, tracks, front, cx);
            return;
        }
        if let Some(tracks) = loaded_context(&context, cx) {
            self.queue_many(&name, tracks, front, cx);
            return;
        }
        let Some(api) = self.api() else {
            return;
        };
        self.queueing.insert(key.clone());
        crate::shell::toast::info(messages::LOADING_TO_QUEUE.fill(&[("name", &name)]), cx);
        let era = self.queue_era;
        let loaded = loaded_context(&context, cx);
        let read = crate::runtime::spawn(async move { fetch_whole(&api, &context).await });
        let task = cx.spawn(async move |this, cx| {
            let read = read.await;
            match read {
                // Rede morta no meio: o que a página aberta tem guardado
                // ainda entra (e conta para o offline automático).
                Ok(Err(ApiError::Network(_) | ApiError::Offline)) => {
                    let _ = this.update(cx, |player, cx| {
                        if player.queue_era != era {
                            return;
                        }
                        player.queueing.remove(&key);
                        player.note_network_error(cx);
                        match loaded {
                            Some(tracks) => player.queue_downloaded(name, tracks, front, cx),
                            None => crate::shell::toast::error(
                                messages::QUEUE_FAILED.fill(&[("name", &name)]),
                                cx,
                            ),
                        }
                    });
                }
                read => {
                    let _ = this.update(cx, |player, cx| {
                        if player.queue_era != era {
                            return;
                        }
                        player.queueing.remove(&key);
                        match read {
                            Ok(Ok(tracks)) => {
                                player.note_network_ok(cx);
                                player.queue_many(&name, tracks, front, cx);
                            }
                            _ => crate::shell::toast::error(
                                messages::QUEUE_FAILED.fill(&[("name", &name)]),
                                cx,
                            ),
                        }
                    });
                }
            }
        });
        self._tasks.push(task);
    }

    /// Só o guardado da página aberta entra na fila manual, na ordem dela
    /// (o caminho sem rede do [`Self::queue_context`]).
    fn queue_downloaded(
        &mut self,
        name: String,
        tracks: Vec<model::Track>,
        front: bool,
        cx: &mut Context<Self>,
    ) {
        let local = self.local_store();
        let content = self.content;
        let task = cx.spawn(async move |this, cx| {
            let kept = crate::runtime::spawn(async move {
                match local {
                    Some(store) => downloaded_only(&store, content, tracks).await,
                    None => Vec::new(),
                }
            })
            .await
            .unwrap_or_default();
            let _ = this.update(cx, |player, cx| {
                if kept.is_empty() {
                    crate::shell::toast::error(messages::QUEUE_FAILED.fill(&[("name", &name)]), cx);
                } else {
                    player.queue_many(&name, kept, front, cx);
                }
            });
        });
        self._tasks.push(task);
    }

    /// As faixas tocáveis entram na fila manual num comando só.
    fn queue_many(
        &mut self,
        name: &str,
        tracks: Vec<model::Track>,
        front: bool,
        cx: &mut Context<Self>,
    ) {
        let tracks: Vec<model::Track> = tracks
            .into_iter()
            .filter(|track| {
                track.streamable && self.content.allows(track) && !self.is_blocked(track)
            })
            .collect();
        if tracks.is_empty() {
            crate::shell::toast::error(messages::NOTHING_TO_QUEUE.fill(&[("name", &name)]), cx);
            return;
        }
        for track in &tracks {
            let quality = self
                .meta
                .get(&track.id.0)
                .map_or(self.quality, |meta| meta.actual_quality);
            self.meta
                .insert(track.id.0, TrackMeta::catalog(track, quality));
        }
        let count = tracks.len();
        self.hand_queued
            .extend(tracks.iter().map(|track| track.id.0));
        self.handle.send(Command::QueueMany {
            tracks: tracks.iter().map(engine_track).collect(),
            front,
        });
        let notice = messages::QUEUED_FROM.fill(count as u64, &[("name", &name)]);
        crate::shell::toast::info(notice, cx);
        cx.notify();
    }

    /// Larga os contextos que ainda vinham para a fila.
    fn cancel_queueing(&mut self) {
        self.queue_era += 1;
        self.queueing.clear();
    }

    /// Numera um play que ainda vai buscar as faixas; guarda também a
    /// geração do play corrente.
    fn next_page_play(&mut self) -> (u64, u64) {
        self.page_play += 1;
        (self.page_play, self.generation)
    }

    /// Nada mais novo foi pedido desde `asked`.
    fn is_latest_play(&self, asked: (u64, u64)) -> bool {
        asked == (self.page_play, self.generation)
    }

    /// O uri do contexto que a barra toca (`tidal:playlist:<uuid>`,
    /// `list:<ids>`, …); vazio sem contexto.
    pub fn context_uri(&self) -> &str {
        &self.report_context
    }

    /// Shuffle ligado? (o que o motor tem; a restauração da sessão o traz).
    pub fn shuffle(&self) -> bool {
        self.shuffle
    }

    /// O modo de repetição corrente.
    pub fn repeat(&self) -> RepeatMode {
        self.repeat
    }

    /// Liga/desliga o shuffle (regra 8: a tocando lidera a ordem nova).
    pub fn set_shuffle(&mut self, on: bool, cx: &mut Context<Self>) {
        self.shuffle = on;
        self.handle.send(Command::Shuffle(on));
        cx.notify();
    }

    /// Troca o modo de repetição.
    pub fn set_repeat(&mut self, repeat: RepeatMode, cx: &mut Context<Self>) {
        self.repeat = repeat;
        self.handle.send(Command::Repeat(repeat));
        cx.notify();
    }

    /// Passa ao próximo modo de repetição: desligada, o contexto, a faixa.
    pub fn cycle_repeat(&mut self, cx: &mut Context<Self>) {
        let next = match self.repeat {
            RepeatMode::Off => RepeatMode::Context,
            RepeatMode::Context => RepeatMode::Track,
            RepeatMode::Track => RepeatMode::Off,
        };
        self.set_repeat(next, cx);
    }

    /// (regra 14) O filtro de conteúdo vigente.
    #[cfg(test)]
    pub fn content_filter(&self) -> ContentFilter {
        self.content
    }

    /// (regra 14) Troca o filtro de conteúdo, valendo na hora: o motor
    /// passa as barradas que já estão na fila (e a que toca), e o resolver
    /// recusa o que chegar a ele sem rótulo. Levantar o filtro as devolve.
    pub fn set_content_filter(&mut self, content: ContentFilter, cx: &mut Context<Self>) {
        if self.content == content {
            return;
        }
        self.content = content;
        *self.resolver_content.lock().expect("filtro do resolver") = content;
        self.sync_blocked();
        if self.current_track().is_some_and(|id| self.filtered(id)) {
            self.next(cx);
        }
        cx.notify();
    }

    /// O filtro barra a faixa conhecida por este id.
    fn filtered(&self, id: TrackId) -> bool {
        self.meta
            .get(&id.0)
            .and_then(|meta| meta.catalog.as_ref())
            .is_some_and(|track| !self.content.allows(track))
    }

    /// A linha fica cinza e não toca? Pelo filtro de conteúdo (regra 14) ou,
    /// sem rede, por não estar baixada. As linhas de bloqueio continuam
    /// normais nas páginas (regra 13).
    pub fn row_greyed(&self, track: &model::Track, cx: &App) -> bool {
        !self.content.allows(track) || self.unplayable_offline(track.id, cx)
    }

    /// Sem rede e sem cópia guardada: não há de onde tocar.
    pub fn unplayable_offline(&self, id: TrackId, cx: &App) -> bool {
        self.offline(cx)
            && crate::downloads::shared(cx)
                .is_some_and(|downloads| !downloads.read(cx).has_copy(id.0))
    }

    /// (regra 13) A faixa é bloqueada para a conta (id ou artista).
    pub fn is_blocked(&self, track: &model::Track) -> bool {
        self.blocks.blocks_track(track)
    }

    /// (regra 13) O id está na lista de faixas bloqueadas (o rótulo do
    /// menu "Don't play this"/"Allow this track").
    pub fn track_blocked(&self, id: TrackId) -> bool {
        self.blocks.is_blocked(BlockTarget::Track(id))
    }

    /// (regra 13) O artista está bloqueado (o rótulo "Block"/"Unblock" do
    /// menu do artista).
    pub fn artist_blocked(&self, id: ArtistId) -> bool {
        self.blocks.is_blocked(BlockTarget::Artist(id))
    }

    /// (regras 13 e 14) O último `BlockedSet` sincronizado no motor: os
    /// bloqueios e as faixas conhecidas que o filtro barra.
    #[cfg(test)]
    pub fn blocked(&self) -> &BlockedSet {
        &self.blocked_sent
    }

    /// A faixa da barra como o catálogo a descreve (o menu de contexto da
    /// barra precisa dos ids de álbum e artistas). Sem o catálogo à mão
    /// (fila restaurada ou enfileirada pelo motor), uma faixa leve com o
    /// que se sabe; sem faixa, `None`.
    pub fn current_catalog_track(&self) -> Option<model::Track> {
        let id = self.current_track()?;
        let meta = self.meta.get(&id.0)?;
        if let Some(track) = &meta.catalog {
            return Some(track.clone());
        }
        let ids: Vec<u64> = self
            .queue_view
            .current
            .as_ref()
            .filter(|current| current.id == id.0)
            .map(|current| current.artist_ids.clone())
            .unwrap_or_default();
        Some(light_track(
            id,
            &meta.title,
            &meta.artists,
            &ids,
            meta.duration_secs,
        ))
    }

    /// A faixa de uma linha da fila como o catálogo a descreve; sem ele, o
    /// que a faixa leve do motor sabe (sem álbum).
    pub fn queue_row_track(&self, row: &EngineTrack) -> model::Track {
        if let Some(track) = self
            .meta
            .get(&row.id)
            .and_then(|meta| meta.catalog.as_ref())
        {
            return track.clone();
        }
        // A linha de artistas só se divide quando há um nome por id.
        let mut names: Vec<String> = row.artist.split(", ").map(str::to_owned).collect();
        if names.len() != row.artist_ids.len() {
            names = vec![row.artist.clone()];
        }
        let mut track = light_track(
            TrackId(row.id),
            &row.title,
            &names,
            &row.artist_ids,
            row.duration_secs,
        );
        track.isrc = row.isrc.clone();
        track
    }

    /// A faixa da barra (tocando ou carregando).
    ///
    /// Um id de vídeo nunca é faixa: enquanto o estado
    /// carrega um id do conjunto de vídeos, ninguém vê faixa nenhuma — é
    /// por aqui que o coração da barra, o atalho de like, as letras e o
    /// menu de faixa decidem. O vídeo segue visível na barra pelo
    /// `now_playing` (título/artista) e no MPRIS.
    pub fn current_track(&self) -> Option<TrackId> {
        let id = match &self.state {
            PlayerState::Playing { id, .. } | PlayerState::Loading { id } => *id,
            PlayerState::Idle | PlayerState::Notice(_) => return None,
        };
        if self.video_ids.lock().expect("ids de vídeo").contains(&id.0) {
            return None;
        }
        Some(id)
    }

    /// (regra 13) Bloqueia uma faixa: o estado local vale na hora (o motor
    /// recebe `SetBlocked` e a fila a passa), "Don't play this" na faixa
    /// que toca pula JÁ, e a escrita vai ao TIDAL; uma recusa restaura o
    /// estado anterior e o rótulo.
    pub fn block_track(&mut self, id: TrackId, cx: &mut Context<Self>) {
        self.set_blocked(BlockTarget::Track(id), true, cx);
    }

    /// (regra 13) Levanta o bloqueio de uma faixa (otimista).
    pub fn unblock_track(&mut self, id: TrackId, cx: &mut Context<Self>) {
        self.set_blocked(BlockTarget::Track(id), false, cx);
    }

    /// (regra 13) Bloqueia um artista; uma escrita por artista viaja de
    /// cada vez e um desejo mais novo espera a resposta.
    pub fn block_artist(&mut self, id: ArtistId, cx: &mut Context<Self>) {
        self.set_blocked(BlockTarget::Artist(id), true, cx);
    }

    /// (regra 13) Levanta o bloqueio de um artista (otimista).
    pub fn unblock_artist(&mut self, id: ArtistId, cx: &mut Context<Self>) {
        self.set_blocked(BlockTarget::Artist(id), false, cx);
    }

    /// (regra 13) "Don't play this": bloqueia a faixa que toca e a passa
    /// na hora (`Next`) — o mesmo que o menu da barra do player faz.
    pub fn dont_play_this(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.current_track() else {
            return;
        };
        self.block_track(id, cx);
    }

    /// (regra 14) Enfileira uma faixa à mão (*Playing next*). O filtro de
    /// conteúdo vale no caminho — explícita/IA desligadas não entram; o
    /// bloqueio NÃO tira a faixa da fila (ela é passada na vez, regra 13).
    pub fn queue_track(&mut self, track: &model::Track, cx: &mut Context<Self>) {
        self.enqueue_track(track, false, cx);
    }

    /// "Play next": a faixa entra na CABEÇA de *Playing next* (regra 2),
    /// pelo mesmo portão do filtro de conteúdo.
    pub fn play_next(&mut self, track: &model::Track, cx: &mut Context<Self>) {
        self.enqueue_track(track, true, cx);
    }

    fn enqueue_track(&mut self, track: &model::Track, front: bool, cx: &mut Context<Self>) {
        let allowed = self.content.allows(track);
        self.enqueue_engine_track(
            EngineTrack {
                id: track.id.0,
                title: track.title.clone(),
                artist: artist_names(track),
                duration_secs: track.duration_secs,
                isrc: track.isrc.clone(),
                artist_ids: track.artists.iter().map(|artist| artist.id.0).collect(),
            },
            allowed,
            front,
            cx,
        );
        // A faixa leve do motor não leva álbum nem capa: o catálogo os dá.
        if allowed && let Some(meta) = self.meta.get_mut(&track.id.0) {
            *meta = TrackMeta::catalog(track, meta.actual_quality);
        }
    }

    /// A mesma fila manual, com a faixa leve do motor já pronta (o drop
    /// no botão Queue da barra, Task 10). O filtro de conteúdo (regra 14)
    /// é aplicado AQUI — `allowed` é o veredito do [`ContentFilter`] sobre
    /// a faixa do catálogo que originou o arraste; `false` não entra na
    /// fila. O drop da barra e o `queue_track` passam pelo mesmo portão.
    pub(crate) fn queue_engine_track(
        &mut self,
        track: EngineTrack,
        allowed: bool,
        cx: &mut Context<Self>,
    ) {
        self.enqueue_engine_track(track, allowed, false, cx);
    }

    fn enqueue_engine_track(
        &mut self,
        track: EngineTrack,
        allowed: bool,
        front: bool,
        cx: &mut Context<Self>,
    ) {
        if !allowed {
            return;
        }
        self.hand_queued.insert(track.id);
        // A qualidade real só é conhecida quando o motor resolve o
        // manifesto; a pedida é o retrato até lá.
        self.meta.insert(
            track.id,
            TrackMeta::plain(
                &track.title,
                &track.artist,
                track.duration_secs,
                self.quality,
            ),
        );
        self.handle.send(if front {
            Command::InsertNext(track)
        } else {
            Command::AddToQueue(track)
        });
        cx.notify();
    }

    /// (Task 10) O último retrato da fila, para o painel.
    pub fn queue_view(&self) -> &QueueView {
        &self.queue_view
    }

    /// A fila inteira, sem o teto de linhas do painel.
    pub fn whole_queue(&self) -> QueueView {
        self.handle.full_view()
    }

    /// O nome humano do contexto carregado pela página ("Abbey Road"),
    /// quando houver: o painel o mostra no "Playing from" no lugar do
    /// rótulo genérico. O motor só guarda o uri; o nome é do app.
    pub fn playing_from_name(&self) -> Option<&str> {
        self.context_name.as_deref()
    }

    /// (Task 10) O History do painel: o que já tocou neste contexto,
    /// mais antigo primeiro.
    pub fn queue_history(&self) -> &[EngineTrack] {
        self.history.tracks()
    }

    /// (regra 5) Clica uma linha de *Next up*: o motor pula até ela.
    pub fn skip_to_next_up(&mut self, id: u64, occurrence: usize, cx: &mut Context<Self>) {
        self.handle.send(Command::SkipToNextUp { id, occurrence });
        cx.notify();
    }

    /// (regra 11) O X de uma linha de *Next up*.
    pub fn remove_from_queue(&mut self, id: u64, occurrence: usize, cx: &mut Context<Self>) {
        self.handle
            .send(Command::RemoveFromQueue { id, occurrence });
        cx.notify();
    }

    /// (regra 11) O X de uma linha de *Playing next*.
    pub fn remove_queued(&mut self, id: u64, occurrence: usize, cx: &mut Context<Self>) {
        self.handle.send(Command::RemoveQueued { id, occurrence });
        cx.notify();
    }

    /// (regra 10) Reordena *Playing next* (só ele; *Next up* usa
    /// [`Player::reorder_upcoming`]).
    pub fn reorder_queued(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        self.handle.send(Command::ReorderQueued { from, to });
        cx.notify();
    }

    /// Reordena *Next up* (só ele), na mesma semântica de espaços de
    /// [`Player::reorder_queued`], nas linhas visíveis do contexto.
    pub fn reorder_upcoming(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        self.handle.send(Command::ReorderNextUp { from, to });
        cx.notify();
    }

    /// (regra 7) O Clear esvazia SÓ a fila manual — e o que ainda vinha
    /// para ela (regra 2).
    pub fn clear_queue(&mut self, cx: &mut Context<Self>) {
        self.cancel_queueing();
        self.hand_queued.clear();
        self.handle.send(Command::ClearQueue);
        cx.notify();
    }

    /// (regra 5 + History) Clica uma linha do History: volta àquela faixa
    /// no MESMO contexto — o que vem depois dela volta a ser *Next up*.
    pub fn replay_history(&mut self, history_index: usize, cx: &mut Context<Self>) {
        // sem faixa tocando o motor não volta a lugar nenhum: não corte a
        // lista do History à toa
        if self.queue_view.current.is_none() {
            return;
        }
        let Some((id, back)) = self.history.click(history_index) else {
            return;
        };
        self.handle.send(Command::ReplayHistory { id, back });
        cx.notify();
    }

    /// (regra 9) O retrato exato da fila do motor (a sessão persistida da
    /// Task 9 o lê no quit). Não chame de dentro do motor.
    #[allow(dead_code)] // a sessão de fila (Task 9) chama
    pub fn snapshot(&self) -> tidalgpui_engine::player::EngineSnapshot {
        self.handle.snapshot()
    }

    /// (regra 13) Os bloqueados que a UI lista (otimista).
    pub fn block_lists(&self) -> model::BlockLists {
        self.blocks.listed()
    }

    /// As listas do TIDAL já chegaram nesta sessão.
    pub fn block_lists_loaded(&self) -> bool {
        self.blocks.list_loaded()
    }

    /// Uma leitura das listas está em voo.
    pub fn block_lists_loading(&self) -> bool {
        self.blocks.is_loading()
    }

    /// Relê as listas agora (a página dos bloqueados).
    pub fn refresh_block_lists(&mut self, cx: &mut Context<Self>) {
        if self.blocks.start_refresh() {
            self.read_block_lists(cx);
            cx.notify();
        }
    }

    /// Aplica um desejo de bloqueio: otimista no estado e no motor; a
    /// escrita vai uma por alvo (uma nova espera a resposta da primeira).
    fn set_blocked(&mut self, target: BlockTarget, blocked: bool, cx: &mut Context<Self>) {
        let send = self.blocks.want(target, blocked);
        self.sync_blocked();
        // "Don't play this" na faixa que toca: ela sai JÁ — o motor a
        // passaria na vez, mas o pedido é agora.
        if blocked
            && let BlockTarget::Track(id) = target
            && self.current_track() == Some(id)
        {
            self.next(cx);
        }
        if send {
            self.send_block_write(target, blocked, cx);
        }
        cx.notify();
    }

    /// Manda ao motor o conjunto de bloqueios quando ele mudou (nada de um
    /// `SetBlocked` por quadro).
    fn sync_blocked(&mut self) {
        let mut blocked = self.blocks.for_queue();
        if !self.content.allows_all() {
            let barred = self.meta.keys().copied();
            blocked
                .tracks
                .extend(barred.filter(|id| self.filtered(TrackId(*id))));
        }
        if self.blocked_sent != blocked {
            self.handle.send(Command::SetBlocked(blocked.clone()));
            self.blocked_sent = blocked;
        }
    }

    /// (regra 13) Lê as listas de bloqueio UMA vez por sessão; uma falha
    /// agenda o retry de 30 s.
    fn start_block_read(&mut self, cx: &mut Context<Self>) {
        if self.blocks.start_loading(Instant::now()) {
            self.read_block_lists(cx);
        }
    }

    /// A leitura já marcada em [`Blocks`], no runtime.
    fn read_block_lists(&mut self, cx: &mut Context<Self>) {
        let Some(api) = self.api() else {
            self.blocks.loaded(None, Instant::now());
            self.schedule_block_retry(cx);
            return;
        };
        let era = self.block_era;
        let task = cx.spawn(async move |this, cx| {
            let result = crate::runtime::spawn(async move { api.blocked_lists().await }).await;
            let retry = this
                .update(cx, |player, cx| {
                    if player.block_era != era {
                        return false;
                    }
                    let lists = result.ok().and_then(|lists| lists.ok());
                    player.apply_block_lists(lists, cx)
                })
                .unwrap_or(false);
            if retry {
                cx.background_executor().timer(BLOCK_RETRY).await;
                let _ = this.update(cx, |player, cx| player.start_block_read(cx));
            }
        });
        self._tasks.push(task);
    }

    /// Espera o retry de 30 s quando não há API (o login que chegar
    /// dispara a leitura pelo `session_changed`, e o timer tenta de novo).
    fn schedule_block_retry(&mut self, cx: &mut Context<Self>) {
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(BLOCK_RETRY).await;
            let _ = this.update(cx, |player, cx| player.start_block_read(cx));
        });
        self._tasks.push(task);
    }

    /// A resposta das listas: guarda (se nenhuma escrita nossa é mais
    /// nova), sincroniza o motor e diz se o retry deve ser agendado.
    fn apply_block_lists(
        &mut self,
        lists: Option<model::BlockLists>,
        cx: &mut Context<Self>,
    ) -> bool {
        if lists.is_none() {
            log::warn!("não foi possível ler as listas de bloqueio; tentando de novo em 30 s");
        }
        self.blocks.loaded(lists, Instant::now());
        self.sync_blocked();
        cx.notify();
        !self.blocks.list_loaded()
    }

    /// Uma escrita de bloqueio no runtime; a resposta volta pela entidade.
    fn send_block_write(&mut self, target: BlockTarget, blocked: bool, cx: &mut Context<Self>) {
        let Some(api) = self.api() else {
            self.block_write_finished(target, blocked, false, cx);
            return;
        };
        let era = self.block_era;
        let task = cx.spawn(async move |this, cx| {
            let result = crate::runtime::spawn(async move {
                match target {
                    BlockTarget::Artist(id) => {
                        if blocked {
                            api.block_artist(id).await
                        } else {
                            api.unblock_artist(id).await
                        }
                    }
                    BlockTarget::Track(id) => {
                        if blocked {
                            api.block_track(id).await
                        } else {
                            api.unblock_track(id).await
                        }
                    }
                }
            })
            .await;
            let ok = matches!(result, Ok(Ok(())));
            let _ = this.update(cx, |player, cx| {
                if player.block_era == era {
                    player.block_write_finished(target, blocked, ok, cx)
                }
            });
        });
        self._tasks.push(task);
    }

    /// A escrita respondeu: confirma (ou restaura na recusa), sincroniza
    /// o motor e envia o desejo mais novo que chegou durante a viagem.
    fn block_write_finished(
        &mut self,
        target: BlockTarget,
        blocked: bool,
        ok: bool,
        cx: &mut Context<Self>,
    ) {
        if !ok {
            log::warn!("o TIDAL recusou a mudança de bloqueio; o estado anterior voltou");
            let message = match (target, blocked) {
                (BlockTarget::Artist(_), true) => messages::BLOCK_ARTIST_FAILED,
                (BlockTarget::Artist(_), false) => messages::UNBLOCK_ARTIST_FAILED,
                (BlockTarget::Track(_), true) => messages::BLOCK_TRACK_FAILED,
                (BlockTarget::Track(_), false) => messages::UNBLOCK_TRACK_FAILED,
            };
            crate::shell::toast::error(message.text(), cx);
        }
        let next = self.blocks.written(target, blocked, ok);
        self.sync_blocked();
        if let Some(next) = next {
            self.send_block_write(target, next, cx);
        }
        // Sem lista lida (a sessão abriu antes de o login chegar, ou uma
        // escrita correu antes da leitura), tenta a leitura de novo — o
        // retry de 30 s continua valendo na falha.
        if !self.blocks.list_loaded()
            && self.blocks.retry_at().is_none_or(|at| Instant::now() >= at)
        {
            self.start_block_read(cx);
        }
        cx.notify();
    }
}

/// A conta logada (o dono das listas de bloqueio), quando há.
fn signed_in_user(session: &Session) -> Option<u64> {
    match session.state() {
        AuthState::SignedIn { user, .. } => Some(user.id.0),
        _ => None,
    }
}

/// A faixa leve do motor e os metadados da UI a partir de uma cópia
/// guardada: com os ids de artista e álbum da linha (ZERO rede, a
/// qualidade é a guardada). O bloqueio de artista do motor é por id —
/// sem os ids, a cópia de um bloqueado tocava — e a listen sai deles.
fn engine_track_of_entry(id: TrackId, entry: &DownloadEntry) -> EngineTrack {
    engine_track(&catalog_of_entry(id, entry))
}

/// Os metadados da barra/MPRIS a partir da cópia guardada (título,
/// artistas, álbum, capa, duração e a qualidade guardada). O catálogo é a
/// cópia em forma de faixa: o menu da barra e a listen têm os ids.
fn meta_of_entry(id: TrackId, entry: &DownloadEntry) -> TrackMeta {
    TrackMeta {
        title: entry.meta.title.clone(),
        artist: entry.meta.artists.join(", "),
        artists: entry.meta.artists.clone(),
        album: (!entry.meta.album_title.is_empty()).then(|| entry.meta.album_title.clone()),
        cover: entry.meta.cover.clone().map(model::Image),
        duration_secs: u32::try_from(entry.meta.duration_ms / 1000).unwrap_or(u32::MAX),
        actual_quality: entry.quality,
        catalog: Some(catalog_of_entry(id, entry)),
    }
}

/// A cópia guardada em forma de faixa do catálogo: nomes com os ids de
/// artista e álbum da linha (a migração 9 em diante). Linhas antigas, sem
/// ids, viram nomes sem id — como antes.
fn catalog_of_entry(id: TrackId, entry: &DownloadEntry) -> model::Track {
    model::Track {
        id,
        title: entry.meta.title.clone(),
        version: None,
        duration_secs: u32::try_from(entry.meta.duration_ms / 1000).unwrap_or(u32::MAX),
        track_number: 0,
        volume_number: 0,
        explicit: entry.meta.explicit,
        ai: entry.meta.ai,
        artists: paired_artists(&entry.meta.artists, &entry.meta.artist_ids),
        album: entry
            .meta
            .album_id
            .parse::<u64>()
            .ok()
            .map(|album| model::AlbumRef {
                id: model::AlbumId(album),
                title: entry.meta.album_title.clone(),
                cover: entry.meta.cover.clone().map(model::Image),
            }),
        quality: Some(entry.quality),
        streamable: true,
        isrc: None,
        date_added: None,
        added_by: None,
    }
}

/// Os nomes com os ids na ordem, quando cada nome tem o seu (é assim que
/// a loja grava desde a migração 9). Sem o par completo, nada — como o
/// `light_track` sem id para cada nome.
fn paired_artists(names: &[String], ids: &[String]) -> Vec<model::ArtistRef> {
    if names.len() != ids.len() {
        return Vec::new();
    }
    names
        .iter()
        .zip(ids.iter())
        .map(|(name, raw)| {
            raw.parse::<u64>().ok().map(|id| model::ArtistRef {
                id: ArtistId(id),
                name: name.clone(),
                picture: None,
            })
        })
        .collect::<Option<Vec<_>>>()
        .unwrap_or_default()
}

/// A cópia guardada que atende `wanted` (com perdas nunca vale sem
/// perdas — a regra mora no `best_for`): sem ela, `None` e o chamador
/// cai no online. O filtro de conteúdo (regra 14) vale aqui como no
/// online: E/IA desligados recusam a cópia sem rede (os rótulos viajam na
/// linha desde a migração 7; linha antiga, sem rótulo, é tratada como
/// limpa).
async fn resolve_local(
    store: &DownloadStore,
    id: TrackId,
    wanted: AudioQuality,
    content: ContentFilter,
) -> Result<Option<(EngineTrack, TrackMeta)>, String> {
    let entry = match store.best_for(&id.0.to_string(), wanted).await {
        Ok(Some(entry)) => entry,
        Ok(None) => return Ok(None),
        Err(_) => return Ok(None),
    };
    if let Some(reason) = content.refusal_of(entry.meta.explicit, entry.meta.ai) {
        return Err(reason.into());
    }
    Ok(Some((
        engine_track_of_entry(id, &entry),
        meta_of_entry(id, &entry),
    )))
}

/// As faixas guardadas (em qualquer qualidade: é a lista de quando não há
/// rede) que o filtro deixa tocar, na ordem dada: sem cópia ou barrada pelo
/// conteúdo ficam fora. A ordem é a de `tracks` (a do
/// contexto) — o que está baixado toca, o resto pula.
async fn downloaded_only(
    store: &DownloadStore,
    content: ContentFilter,
    tracks: Vec<model::Track>,
) -> Vec<model::Track> {
    let mut kept = Vec::with_capacity(tracks.len());
    for track in tracks {
        if !track.streamable || content.refusal(&track).is_some() {
            continue;
        }
        if let Ok(Some(_)) = store.best_for(&track.id.0.to_string(), ANY_COPY).await {
            kept.push(track);
        }
    }
    kept
}

/// Tudo que está guardado e o filtro deixa tocar, na ordem da loja (a mais
/// recente primeiro): o contexto `tidal:offline`.
async fn downloaded_all(store: &DownloadStore, content: ContentFilter) -> Vec<model::Track> {
    let entries = store.list().await.unwrap_or_default();
    entries
        .into_iter()
        .filter(|entry| {
            (content.explicit || !entry.meta.explicit) && (content.ai || !entry.meta.ai)
        })
        .filter_map(|entry| {
            entry
                .track_id
                .parse::<u64>()
                .ok()
                .map(|id| light_track_of_entry(id, &entry))
        })
        .collect()
}

/// Uma faixa leve a partir da cópia guardada: título, duração, álbum e os
/// rótulos de conteúdo da linha — o filtro e o restore valem sem rede. Os
/// artistas levam os ids da linha (o bloqueio e a fila do motor são por
/// id); sem o par completo, ficam sem — como antes.
fn light_track_of_entry(id: u64, entry: &DownloadEntry) -> model::Track {
    model::Track {
        id: TrackId(id),
        title: entry.meta.title.clone(),
        version: None,
        duration_secs: u32::try_from(entry.meta.duration_ms / 1000).unwrap_or(u32::MAX),
        track_number: 0,
        volume_number: 0,
        explicit: entry.meta.explicit,
        ai: entry.meta.ai,
        artists: paired_artists(&entry.meta.artists, &entry.meta.artist_ids),
        album: entry
            .meta
            .album_id
            .parse::<u64>()
            .ok()
            .map(|album| model::AlbumRef {
                id: model::AlbumId(album),
                title: entry.meta.album_title.clone(),
                cover: entry.meta.cover.clone().map(model::Image),
            }),
        quality: Some(entry.quality),
        streamable: true,
        isrc: None,
        date_added: None,
        added_by: None,
    }
}

/// A qualidade que qualquer cópia atende: o pedido de quando não há rede.
const ANY_COPY: AudioQuality = AudioQuality::Low;

/// A faixa leve e os metadados a partir do catálogo e do `playbackinfo`
/// que a fase 1 já trouxe — mais o manifesto guardado para o motor
/// consumir SEM refetch (uso único).
fn finish_online_resolve(
    id: TrackId,
    track: model::Track,
    info: model::PlaybackManifest,
    quality: AudioQuality,
    manifests: &ManifestCache,
) -> (EngineTrack, TrackMeta) {
    manifests
        .lock()
        .expect("manifestos da fase 1")
        .insert(id.0, (quality, manifest_spec_of(&info)));
    let engine = EngineTrack {
        id: id.0,
        title: track.title.clone(),
        artist: artist_names(&track),
        duration_secs: track.duration_secs,
        // O catálogo traz ISRC; a dedupe por gravação usa.
        isrc: track.isrc.clone(),
        artist_ids: track.artists.iter().map(|artist| artist.id.0).collect(),
    };
    let meta = TrackMeta::catalog(&track, info.actual_quality);
    (engine, meta)
}

/// Resolve `ids` com no máximo `limit` futuros em voo e devolve um
/// slot por id, NA ORDEM de entrada: cada resposta ancora no índice de
/// origem, então respostas fora de ordem não trocam a fila. `skip` é o
/// índice já resolvido (a faixa clicada, que a fase 1 trouxe). A tarefa
/// cancelada vira recusa legível, como o resto da fase.
pub(crate) async fn resolve_in_order<F, Fut, T>(
    ids: Vec<TrackId>,
    skip: usize,
    limit: usize,
    resolve: F,
) -> (Vec<Option<T>>, Vec<(TrackId, String)>)
where
    F: Fn(TrackId) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = Result<T, String>> + Send + 'static,
    T: Send + 'static,
{
    let semaphore = Arc::new(tokio::sync::Semaphore::new(limit.max(1)));
    let resolve = Arc::new(resolve);
    let mut handles = Vec::with_capacity(ids.len());
    for (index, &id) in ids.iter().enumerate() {
        if index == skip {
            continue;
        }
        let semaphore = Arc::clone(&semaphore);
        let resolve = Arc::clone(&resolve);
        handles.push((
            index,
            tokio::spawn(async move {
                let _permit = semaphore
                    .acquire_owned()
                    .await
                    .map_err(|_| messages::SOMETHING_WRONG.text().to_string())?;
                resolve(id).await
            }),
        ));
    }
    let mut slots: Vec<Option<T>> = std::iter::repeat_with(|| None).take(ids.len()).collect();
    let mut skipped = Vec::new();
    for (index, handle) in handles {
        match handle.await {
            Ok(Ok(item)) => slots[index] = Some(item),
            Ok(Err(reason)) => skipped.push((ids[index], reason)),
            Err(_) => skipped.push((ids[index], messages::SOMETHING_WRONG.text().to_string())),
        }
    }
    (slots, skipped)
}

/// Um stream em voo esperando os bytes: URL → entrada. A URL
/// assinada carrega token: nunca sai em log nem em erro — só ancora o
/// registro.
pub(crate) enum PendingAudioEntry {
    /// BTS: a URL é o arquivo inteiro (faixa, qualidade REAL, container).
    Bts {
        track: u64,
        quality: String,
        container: Container,
    },
    /// DASH: a URL é um pedaço (init ou segmento) da montagem partilhada
    /// — os bytes de cada URL entram no índice dela.
    Dash {
        assembly: Arc<Mutex<DashAssembly>>,
        index: usize,
    },
}

/// A montagem de um DASH em voo: as URLs (init + segmentos, em
/// ordem) e os bytes já chegados por índice. Só o stream INTEIRO a partir
/// do zero entra no cache — só a descarga completa é guardada: seek
/// (que pula os primeiros segmentos) ou pulo no meio deixa
/// a montagem incompleta e ela é descartada; parcial nunca é servido.
pub(crate) struct DashAssembly {
    track: u64,
    quality: String,
    urls: Vec<String>,
    parts: Vec<Option<Vec<u8>>>,
}

/// Os streams em voo do cache de áudio, partilhados entre o
/// resolver (que registra) e o fetch (que guarda).
pub(crate) type PendingAudio = Arc<Mutex<HashMap<String, PendingAudioEntry>>>;

/// Fluxos em voo do cache: quantos stagings incompletos por janelas de
/// `Range` ficam por vez. Quem passa disso é abandono (pulo no meio de
/// outra faixa) e o mais velho sem append cai — só a guarda no disco é
/// afetada, nunca a reprodução.
const FLUXOS_EM_VOO: usize = 8;

/// O fluxo BTS em voo por URL: só a contabilidade mora aqui — os bytes
/// vão direto ao staging em disco (append por janela), nunca ficam em
/// RAM. A ordem de inserção é o LRU da expulsão.
struct Fluxo {
    track: u64,
    quality: String,
    container: Container,
    /// O total anunciado, quando o servidor o disse.
    total: Option<u64>,
    /// Bytes já em staging.
    escrito: u64,
}

/// O fetch que alimenta o cache de áudio: envolve o fetch real e,
/// quando os bytes de um stream registrado chegam INTEIROS, os guarda
/// por (faixa, qualidade). O BTS em fluxo grava as janelas do
/// `get_range` num staging `.part` conforme chegam (append) — só o
/// arquivo completo (tudo que o total anunciado diz) é promovido; seek
/// (furo no deslocamento) ou pulo no meio abandona sem guardar. Sem
/// lado dos metadados não há guarda: sem eles o filtro não pode ser
/// conferido. O DASH monta por segmentos: cada `get_bytes` (init +
/// segmentos, na ordem em que a decodificação os puxa) preenche o seu
/// índice — quando todos chegam, o arquivo montado (init + segmentos,
/// sempre MP4) entra no cache.
pub(crate) struct CachingFetch {
    inner: Arc<dyn Fetch>,
    cache: Option<AudioCache>,
    pending: PendingAudio,
    /// BTS em voo por URL: contabilidade do staging (os bytes estão em
    /// disco, não aqui).
    fluxos: Mutex<HashMap<String, Fluxo>>,
    /// A ordem de inserção dos fluxos (frente = mais velho): o LRU da
    /// expulsão — um append move para o fim.
    ordem: Mutex<VecDeque<String>>,
}

impl CachingFetch {
    /// Envolve o `inner`: com `None`, só repassa (sem cache).
    pub(crate) fn new(
        inner: Arc<dyn Fetch>,
        cache: Option<AudioCache>,
        pending: PendingAudio,
    ) -> Self {
        Self {
            inner,
            cache,
            pending,
            fluxos: Mutex::new(HashMap::new()),
            ordem: Mutex::new(VecDeque::new()),
        }
    }

    /// Bytes retidos em memória pelos fluxos em voo (só teste): o staging
    /// é em disco, então nada é retido — o teto vale para o que ainda
    /// não foi para o disco.
    #[cfg(test)]
    pub(crate) fn bytes_em_memoria(&self) -> usize {
        0
    }

    /// Junta a janela entregue nesta chamada ao fluxo da URL: sobreposição
    /// (o leitor toma só um prefixo por chamada) anexa só o sufixo novo;
    /// furo real (deslocamento além do fim) abandona o fluxo; o completo
    /// promove o staging. A entrada do `pending` e o fluxo saem dos mapas
    /// em instruções próprias, com os locks soltos ANTES de promover (o
    /// rename não segura a próxima faixa).
    fn junta_janela(&self, url: &str, deslocamento: u64, colhido: &[u8], total: Option<u64>) {
        let Some(cache) = self.cache.as_ref() else {
            return;
        };
        if colhido.is_empty() && total.is_none() {
            return;
        }
        // O lado do fluxo (faixa, qualidade, container): sem registro não
        // há o que guardar.
        let lado = self
            .pending
            .lock()
            .expect("áudio pendente")
            .get(url)
            .and_then(|entrada| match entrada {
                PendingAudioEntry::Bts {
                    track,
                    quality,
                    container,
                } => Some((*track, quality.clone(), *container)),
                PendingAudioEntry::Dash { .. } => None,
            });
        let Some((track, quality, container)) = lado else {
            return;
        };
        let mut fluxos = self.fluxos.lock().expect("fluxos do cache");
        let mut ordem = self.ordem.lock().expect("ordem dos fluxos");
        // A mesma faixa com outra URL (link renovado no hold): o fluxo
        // velho morreu — o staging dele cai aqui (preguicoso, sem mexer
        // no `register_stream`).
        let orfaos: Vec<String> = fluxos
            .iter()
            .filter(|(outra, fluxo)| *outra != url && fluxo.track == track)
            .map(|(outra, _)| outra.clone())
            .collect();
        for orfao in orfaos {
            if let Some(velho) = fluxos.remove(&orfao) {
                cache.stage_discard(velho.track, &velho.quality, velho.container);
            }
            ordem.retain(|aguardada| *aguardada != orfao);
            self.pending.lock().expect("áudio pendente").remove(&orfao);
        }
        fluxos.entry(url.to_string()).or_insert(Fluxo {
            track,
            quality: quality.clone(),
            container,
            total: None,
            escrito: 0,
        });
        // Toca o LRU: o fluxo com append vai para o fim.
        if let Some(posicao) = ordem.iter().position(|aguardada| *aguardada == url) {
            ordem.remove(posicao);
        }
        ordem.push_back(url.to_string());
        // Teto dos incompletos: o mais velho sem append cai (só a guarda
        // é afetada, nunca a reprodução).
        while ordem.len() > FLUXOS_EM_VOO {
            let Some(velha) = ordem.pop_front() else {
                break;
            };
            if velha == url {
                ordem.push_back(velha);
                break;
            }
            if let Some(velho) = fluxos.remove(&velha) {
                cache.stage_discard(velho.track, &velho.quality, velho.container);
                self.pending.lock().expect("áudio pendente").remove(&velha);
            }
        }
        let Some(entrada) = fluxos.get_mut(url) else {
            return;
        };
        if let Some(anunciado) = total {
            entrada.total = Some(anunciado);
        }
        if deslocamento > entrada.escrito {
            // Furo real no deslocamento (seek): este play não guarda.
            let velho = fluxos.remove(url).expect("fluxo em junta");
            ordem.retain(|aguardada| *aguardada != url);
            cache.stage_discard(velho.track, &velho.quality, velho.container);
            self.pending.lock().expect("áudio pendente").remove(url);
            return;
        }
        // Sobreposição (o leitor toma só um prefixo por chamada e pede o
        // resto em seguida): anexa só o sufixo ainda não gravado.
        let pula = entrada.escrito.saturating_sub(deslocamento) as usize;
        let novo = colhido.get(pula..).unwrap_or(&[]);
        if novo.is_empty() {
            return;
        }
        let cabe = entrada.total.map_or(usize::MAX, |anunciado| {
            anunciado
                .saturating_sub(entrada.escrito)
                .min(usize::MAX as u64) as usize
        });
        let novo = &novo[..novo.len().min(cabe)];
        if novo.is_empty() {
            return;
        }
        let escrito =
            match cache.stage_append(entrada.track, &entrada.quality, entrada.container, novo) {
                Ok(escrito) => escrito,
                Err(_) => {
                    let velho = fluxos.remove(url).expect("fluxo em junta");
                    ordem.retain(|aguardada| *aguardada != url);
                    cache.stage_discard(velho.track, &velho.quality, velho.container);
                    return;
                }
            };
        entrada.escrito = escrito;
        let completo = entrada.total.is_some_and(|anunciado| anunciado == escrito);
        let (track, quality, container) =
            (entrada.track, entrada.quality.clone(), entrada.container);
        if !completo {
            return;
        }
        // Completo: tira dos mapas em instruções próprias e solta os
        // locks ANTES de promover (o rename não segura a próxima faixa).
        fluxos.remove(url);
        drop(fluxos);
        drop(ordem);
        let registrada = self.pending.lock().expect("áudio pendente").remove(url);
        if !matches!(registrada, Some(PendingAudioEntry::Bts { .. })) {
            cache.stage_discard(track, &quality, container);
            return;
        }
        if cache
            .stage_promote(track, &quality, container, escrito)
            .is_err()
        {
            cache.stage_discard(track, &quality, container);
        }
    }
}

impl Fetch for CachingFetch {
    fn get_bytes(&self, url: &str) -> Result<Vec<u8>, FetchError> {
        let bytes = self.inner.get_bytes(url)?;
        if let Some(cache) = self.cache.as_ref() {
            let entry = self.pending.lock().expect("áudio pendente").remove(url);
            match entry {
                Some(PendingAudioEntry::Bts {
                    track,
                    quality,
                    container,
                }) => {
                    // Só o arquivo completo entra — e só com o lado: sem
                    // ele o filtro não pode ser conferido e os bytes são
                    // descartados.
                    let _ = cache.store(track, &quality, container, &bytes);
                }
                Some(PendingAudioEntry::Dash { assembly, index }) => {
                    // O pedaço entra no seu índice; completo (todos os
                    // índices preenchidos), o montado entra no cache e o
                    // resto das URLs sai do mapa. Incompleto fica — e cai
                    // no próximo registro DASH (carga nova ou outra
                    // faixa), nunca no disco.
                    let complete = {
                        let mut mounted = assembly.lock().expect("montagem DASH");
                        if index < mounted.parts.len() && mounted.parts[index].is_none() {
                            mounted.parts[index] = Some(bytes.clone());
                        }
                        mounted.parts.iter().all(|part| part.is_some())
                    };
                    if complete {
                        let mounted = assembly.lock().expect("montagem DASH");
                        let mut whole = Vec::new();
                        for part in mounted.parts.iter().flatten() {
                            whole.extend_from_slice(part);
                        }
                        // DASH é FLAC-em-MP4: o guardado é sempre Mp4.
                        let _ =
                            cache.store(mounted.track, &mounted.quality, Container::Mp4, &whole);
                        let urls = mounted.urls.clone();
                        drop(mounted);
                        let mut pending = self.pending.lock().expect("áudio pendente");
                        for url in &urls {
                            pending.remove(url);
                        }
                    }
                }
                None => {}
            }
        }
        Ok(bytes)
    }

    fn get_range(
        &self,
        url: &str,
        offset: u64,
        sink: &mut dyn FnMut(&[u8], Option<u64>) -> bool,
    ) -> Result<RangeDone, FetchError> {
        // Só o BTS em fluxo acumula: sem registro, ou sem cache, o
        // `get_range` é o caminho do baixador da biblioteca, que não passa
        // por este fetch — repassa sem guardar.
        let acumula = self.cache.is_some()
            && matches!(
                self.pending.lock().expect("áudio pendente").get(url),
                Some(PendingAudioEntry::Bts { .. })
            );
        if !acumula {
            return self.inner.get_range(url, offset, sink);
        }
        // Colhe o entregue nesta chamada e junta: o `sink` original
        // decide quando parar, como antes.
        let mut colhido = Vec::new();
        let mut total_visto = None;
        let feito = self.inner.get_range(url, offset, &mut |data: &[u8],
                                                             anunciado: Option<u64>|
         -> bool {
            total_visto = total_visto.or(anunciado);
            colhido.extend_from_slice(data);
            sink(data, anunciado)
        })?;
        if !feito.resumed && offset > 0 {
            // 200 com deslocamento é Range ignorado: o corpo veio do zero
            // (ou nem veio, no fetch real — o `sink` nem foi chamado).
            // Vazio não junta nem abandona: o leitor do motor rebusca do
            // zero; cheio recomeça a junção do zero.
            if colhido.is_empty() {
                return Ok(feito);
            }
            self.junta_janela(url, 0, &colhido, feito.total.or(total_visto));
            return Ok(feito);
        }
        self.junta_janela(url, offset, &colhido, feito.total.or(total_visto));
        Ok(feito)
    }
}

/// O lado do cache + o registro do stream: a fase 1 já tem o
/// catálogo (o filtro passou) e o manifesto REAL — o lado ancora a fila
/// sem rede e o registro ancora os bytes quando a carga concluir.
fn note_online_cached(
    cache: Option<&AudioCache>,
    pending: &PendingAudio,
    id: u64,
    track: &model::Track,
    info: &model::PlaybackManifest,
) {
    let Some(cache) = cache else {
        return;
    };
    if !cache.is_enabled() {
        return;
    }
    let _ = cache.store_meta(
        id,
        &CacheMeta {
            title: track.title.clone(),
            artist: artist_names(track),
            duration_secs: track.duration_secs,
            explicit: track.explicit,
            ai: track.ai,
        },
    );
    // O BTS registra a URL única; o DASH registra init + segmentos para
    // a montagem (v. `register_stream`).
    register_stream(
        pending,
        id,
        info.actual_quality.as_api(),
        &manifest_spec_of(info),
    );
}

/// Registra o stream em voo para o fetch guardar os bytes: o
/// BTS ancora a URL única, o DASH ancora init + segmentos na montagem
/// partilhada. Montagem malformada ou protegida não registra (o MPD
/// protegido é recusado antes de qualquer busca) — a reprodução segue
/// sem cache. O registro de um DASH novo derruba as montagens
/// incompletas anteriores: as cargas buscam em série (uma de cada vez) e
/// a completa já se removeu ao guardar — o que resta é abandono (pulo no
/// meio) ou URLs renovadas que ninguém mais busca.
fn register_stream(pending: &PendingAudio, track: u64, quality: &str, spec: &ManifestSpec) {
    match spec {
        ManifestSpec::HttpFile { url, container } => {
            pending.lock().expect("áudio pendente").insert(
                url.clone(),
                PendingAudioEntry::Bts {
                    track,
                    quality: quality.to_string(),
                    container: *container,
                },
            );
        }
        ManifestSpec::Dash { mpd } => {
            let parsed = match tidalgpui_engine::dash::DashManifest::parse(mpd) {
                Ok(parsed) => parsed,
                Err(_) => return,
            };
            let mut urls = Vec::with_capacity(parsed.timeline.len() + 1);
            urls.push(parsed.init_url.clone());
            urls.extend(parsed.segment_urls());
            if urls.len() < 2 {
                return;
            }
            let assembly = Arc::new(Mutex::new(DashAssembly {
                track,
                quality: quality.to_string(),
                urls: urls.clone(),
                parts: vec![None; urls.len()],
            }));
            let mut pending = pending.lock().expect("áudio pendente");
            pending.retain(|_, entry| !matches!(entry, PendingAudioEntry::Dash { .. }));
            for (index, url) in urls.into_iter().enumerate() {
                pending.insert(
                    url,
                    PendingAudioEntry::Dash {
                        assembly: Arc::clone(&assembly),
                        index,
                    },
                );
            }
        }
        ManifestSpec::LocalFile { .. } | ManifestSpec::Video { .. } => {}
    }
}

/// A 2.ª reprodução sem rede: o cache de áudio serve a faixa com
/// os metadados do lado — o filtro de conteúdo (regra 14) vale aqui
/// também, e sem o lado não há fila (nunca sem metadados). `None` é
/// "sem cache para esta faixa" (a rede decide); `Err` é a recusa do
/// filtro, como no online.
fn resolve_cached(
    cache: Option<&AudioCache>,
    id: TrackId,
    quality: AudioQuality,
    content: ContentFilter,
    manifests: &ManifestCache,
) -> Result<Option<(EngineTrack, TrackMeta)>, String> {
    let Some(cache) = cache else {
        return Ok(None);
    };
    let Some(hit) = cache.find_best(id.0, quality.as_api()) else {
        return Ok(None);
    };
    let Some(meta) = cache.read_meta(id.0) else {
        return Ok(None);
    };
    if let Some(reason) = content.refusal_of(meta.explicit, meta.ai) {
        return Err(reason.to_string());
    }
    let actual = AudioQuality::from_api(&hit.quality).unwrap_or(quality);
    manifests.lock().expect("manifestos da fase 1").insert(
        id.0,
        (
            quality,
            ManifestSpec::LocalFile {
                path: hit.path,
                container: hit.container,
            },
        ),
    );
    // A fila leve sem o catálogo: sem ISRC/ids de artista, a dedupe por
    // gravação cai no título+artista±2 s (como a fila restaurada).
    let engine = EngineTrack {
        id: id.0,
        title: meta.title.clone(),
        artist: meta.artist.clone(),
        duration_secs: meta.duration_secs,
        isrc: None,
        artist_ids: Vec::new(),
    };
    Ok(Some((
        engine,
        TrackMeta::plain(&meta.title, &meta.artist, meta.duration_secs, actual),
    )))
}

/// Resolve UMA faixa: primeiro a cópia guardada (sem rede, metadados da
/// loja), senão catálogo (metadados) + `playbackinfo` (o manifesto e a
/// qualidade REAL) — o manifesto segue para o motor SEM refetch
/// (uso único). O filtro de conteúdo (regra 14) é aplicado aqui: E/IA
/// desligados não entram na fila nem tocam. A recusa é a razão legível.
/// Sem rede, o cache de áudio serve (metadados do lado, filtro
/// valendo); o lado da fase 1 ancora a próxima reprodução.
/// Uma resolução com dedupe por id: concorrentes do mesmo `(id,
/// qualidade)` partilham a resolução em voo (ver [`ResolveInflight`]).
#[allow(clippy::too_many_arguments)] // a resolução: rede, filtro, lojas e cache por valor
async fn resolve_one(
    api: &TidalApi,
    quality: AudioQuality,
    content: ContentFilter,
    id: TrackId,
    local: Option<DownloadStore>,
    manifests: &ManifestCache,
    audio_cache: Option<AudioCache>,
    pending_audio: PendingAudio,
    inflight: ResolveInflight,
) -> Result<(EngineTrack, TrackMeta), String> {
    let key = (id.0, quality);
    let slot = {
        inflight
            .0
            .lock()
            .expect("resoluções em voo")
            .entry(key)
            .or_insert_with(|| Arc::new(tokio::sync::OnceCell::new()))
            .clone()
    };
    // A falha não fica guardada: a entrada sai do mapa logo abaixo, e a
    // próxima tentativa resolve de novo.
    let shared = slot
        .get_or_init(|| {
            resolve_one_uncached(
                api,
                quality,
                content,
                id,
                local,
                manifests,
                audio_cache,
                pending_audio,
            )
        })
        .await
        .clone();
    // Saiu do voo: quem chega agora resolve de novo (fresco).
    let mut guard = inflight.0.lock().expect("resoluções em voo");
    if guard
        .get(&key)
        .is_some_and(|current| Arc::ptr_eq(current, &slot))
    {
        guard.remove(&key);
    }
    shared
}

#[allow(clippy::too_many_arguments)] // a resolução: rede, filtro, lojas e cache por valor
async fn resolve_one_uncached(
    api: &TidalApi,
    quality: AudioQuality,
    content: ContentFilter,
    id: TrackId,
    local: Option<DownloadStore>,
    manifests: &ManifestCache,
    audio_cache: Option<AudioCache>,
    pending_audio: PendingAudio,
) -> Result<(EngineTrack, TrackMeta), String> {
    // A loja local foi consultada (acerto ou não).
    tidalgpui_engine::latency::span(id.0, "f1_local_store");
    if let Some(store) = &local {
        match resolve_local(store, id, quality, content).await {
            Ok(Some(found)) => return Ok(found),
            Ok(None) => {}
            Err(refused) => return Err(refused),
        }
    }
    // Sem filtro ativo o catálogo não barra nada: ele e o manifesto
    // vêm EM PARALELO em vez de seriais.
    if content.allows_all() {
        let (track, info) = tokio::join!(api.track(id), api.playback_info(id, quality));
        match (track, info) {
            (Ok(track), Ok(info)) => {
                // O catálogo voltou (GET 1).
                tidalgpui_engine::latency::span(id.0, "f1_track_get");
                // O filtro de conteúdo passou.
                tidalgpui_engine::latency::span(id.0, "f1_filter");
                // O playbackinfo voltou (GET 2).
                tidalgpui_engine::latency::span(id.0, "f1_playbackinfo");
                // O lado + o registro do cache saem com a fase 1.
                note_online_cached(audio_cache.as_ref(), &pending_audio, id.0, &track, &info);
                return Ok(finish_online_resolve(id, track, info, quality, manifests));
            }
            // Sem rede, a cópia que houver toca, qualquer que seja a
            // qualidade (a loja local primeiro, o cache de áudio depois),
            // como no caminho com filtro abaixo.
            (Err(error), _) | (_, Err(error))
                if matches!(error, ApiError::Network(_) | ApiError::Offline) =>
            {
                if let Some(store) = &local
                    && let Some(found) = resolve_local(store, id, ANY_COPY, content).await?
                {
                    return Ok(found);
                }
                if let Some(found) =
                    resolve_cached(audio_cache.as_ref(), id, quality, content, manifests)?
                {
                    return Ok(found);
                }
                return Err(api_error_text(&error));
            }
            (Err(error), _) | (_, Err(error)) => return Err(api_error_text(&error)),
        }
    }
    // Com filtro ligado, o catálogo e o manifesto vêm EM PARALELO (o
    // mesmo `join!` do caminho sem filtro): o filtro é aplicado depois,
    // sobre a faixa já buscada — o manifesto de uma faixa barrada é
    // descartado sem entrar na fila.
    let (track, info) = match tokio::join!(api.track(id), api.playback_info(id, quality)) {
        (Ok(track), Ok(info)) => {
            // O catálogo voltou (GET 1).
            tidalgpui_engine::latency::span(id.0, "f1_track_get");
            if let Some(reason) = content.refusal(&track) {
                return Err(reason.to_string());
            }
            // O filtro de conteúdo passou.
            tidalgpui_engine::latency::span(id.0, "f1_filter");
            // O playbackinfo voltou (GET 2).
            tidalgpui_engine::latency::span(id.0, "f1_playbackinfo");
            (track, info)
        }
        // Sem rede, a cópia que houver toca, qualquer que seja a qualidade:
        // a loja local primeiro, o cache de áudio depois.
        (Err(error), _) | (_, Err(error))
            if matches!(error, ApiError::Network(_) | ApiError::Offline) =>
        {
            if let Some(store) = &local
                && let Some(found) = resolve_local(store, id, ANY_COPY, content).await?
            {
                return Ok(found);
            }
            if let Some(found) =
                resolve_cached(audio_cache.as_ref(), id, quality, content, manifests)?
            {
                return Ok(found);
            }
            return Err(api_error_text(&error));
        }
        (Err(error), _) | (_, Err(error)) => return Err(api_error_text(&error)),
    };
    // O lado + o registro do cache saem com a fase 1.
    note_online_cached(audio_cache.as_ref(), &pending_audio, id.0, &track, &info);
    Ok(finish_online_resolve(id, track, info, quality, manifests))
}

/// Resolve os metadados de cada id (a fila leve para o motor) e o que a
/// UI precisa: título/artista/duração do catálogo e a qualidade REAL do
/// `playbackinfo` — ou, quando baixada, tudo da loja sem rede.
/// Política da fase (pular e continuar): o id que falhou
/// é pulado com o aviso legível dele — o resto da fila toca.
#[allow(clippy::too_many_arguments)] // a mesma resolução, para a fila inteira
async fn resolve(
    api: &TidalApi,
    quality: AudioQuality,
    content: ContentFilter,
    ids: &[TrackId],
    local: Option<DownloadStore>,
    manifests: &ManifestCache,
    audio_cache: Option<AudioCache>,
    pending_audio: PendingAudio,
    inflight: ResolveInflight,
) -> Resolved {
    let mut tracks = Vec::with_capacity(ids.len());
    let mut meta = HashMap::with_capacity(ids.len());
    let mut skipped = Vec::new();
    for &id in ids {
        match resolve_one(
            api,
            quality,
            content,
            id,
            local.clone(),
            manifests,
            audio_cache.clone(),
            pending_audio.clone(),
            inflight.clone(),
        )
        .await
        {
            Ok((track, track_meta)) => {
                meta.insert(id.0, track_meta);
                tracks.push(track);
            }
            Err(reason) => skipped.push((id, reason)),
        }
    }
    Resolved {
        tracks,
        meta,
        skipped,
    }
}

/// O aviso das faixas que não puderam ser tocadas: a contagem e a razão
/// da primeira (legível — o `Display` do erro nunca carrega URL/token).
/// Uma linha só, mesmo com várias recusas.
fn skip_notice(skipped: &[(TrackId, String)]) -> String {
    let Some((_, reason)) = skipped.first() else {
        return messages::NOTHING_TO_PLAY.text().into();
    };
    messages::SKIPPED.fill(skipped.len() as u64, &[("reason", reason)])
}

/// O container dos bytes de um stream BTS: FLAC vem cru (`.flac`) e o
/// AAC (LC e HE) vem em MP4 (`.m4a`) — é assim que o TIDAL serve.
/// O `Container::Adts` fica para streams `.aac` crus, que o BTS não serve.
pub(crate) fn container_of(codec: &str) -> Container {
    if codec.eq_ignore_ascii_case("flac") {
        Container::Flac
    } else {
        Container::Mp4
    }
}

/// O manifesto do motor para um stream de vídeo resolvido: o MPD DASH
/// ou o mestre HLS alimenta a trilha de vídeo, com o teto de altura do
/// ajuste; sem nenhum dos dois, o aviso de catálogo (sem URL).
fn video_manifest_spec(
    stream: &model::VideoStream,
    quality: VideoQuality,
) -> Result<ManifestSpec, String> {
    if let Some(mpd) = &stream.mpd {
        return Ok(ManifestSpec::Video {
            mpd: Some(mpd.clone()),
            hls_master: None,
            quality,
        });
    }
    if let Some(master) = &stream.hls_master {
        return Ok(ManifestSpec::Video {
            mpd: None,
            hls_master: Some(master.clone()),
            quality,
        });
    }
    Err(messages::VIDEO_NOT_SUPPORTED.text().into())
}

/// O manifesto que a fase 1 (`resolve_one`) já buscou, por faixa:
/// o resolver do motor o consome SEM refetch (uso único — o retry de um
/// manifesto expirado resolve de novo na rede). Guarda a qualidade pedida
/// junto: se o adaptativo desceu o degrau, o guardado não serve.
type ManifestCache = Arc<Mutex<HashMap<u64, (AudioQuality, ManifestSpec)>>>;

/// As resoluções em voo por faixa: duas `resolve_one` concorrentes do
/// mesmo id (fase 1 + fase 2, restauração...) partilham UMA resolução em
/// vez de enxurradar o TIDAL com `playbackinfo` repetidos. A entrada
/// sai do mapa quando a líder conclui; quem chega depois resolve de novo
/// (fresco — nada é guardado). Chave só `(id, qualidade)`: quem partilha
/// assume o mesmo filtro e a mesma loja do despacho — vale dentro de um
/// play. A falha não fica: a próxima tentativa resolve de novo.
#[derive(Clone, Default)]
pub(crate) struct ResolveInflight(Arc<Mutex<InflightMap>>);

/// As resoluções em voo, por `(id, qualidade)`.
type InflightMap = HashMap<(u64, AudioQuality), InflightSlot>;

/// Uma resolução em voo partilhada: a líder resolve, as outras esperam.
type InflightSlot = Arc<tokio::sync::OnceCell<ResolveShared>>;

/// O que uma resolução em voo entrega (o erro é legível, sem segredos).
type ResolveShared = Result<(EngineTrack, TrackMeta), String>;

/// O manifesto do motor a partir do `playback_info` que a fase 1 já
/// trouxe: a mesma tradução que o resolver fazia sozinho (BTS vira
/// arquivo HTTP, DASH vira o XML).
fn manifest_spec_of(info: &model::PlaybackManifest) -> ManifestSpec {
    match &info.source {
        model::ManifestSource::Bts { url } => ManifestSpec::HttpFile {
            url: url.clone(),
            container: container_of(&info.codec),
        },
        model::ManifestSource::Dash(xml) => ManifestSpec::Dash { mpd: xml.clone() },
    }
}

/// A costura `Resolver` do motor: primeiro a cópia guardada da biblioteca
/// (sem rede nenhuma), depois o manifesto que a fase 1 já buscou (sem
/// refetch), senão o manifesto na hora de tocá-la, que sai do
/// `playback_info` no runtime tokio da fase 1 — a thread do motor só bloqueia
/// até a resposta. A URL assinada carrega token: nunca logada (o
/// `TidalApi` garante). O engine segue TIDAL-free e `library`-free: só
/// recebe caminho + container.
struct LibraryResolver {
    /// O slot da API corrente; o login/logout o troca.
    slot: Arc<Mutex<Option<Arc<TidalApi>>>>,
    /// O degrau escolhido para a PRÓXIMA resolução (o callback do motor
    /// o move no fim de cada faixa); o teto é a qualidade pedida.
    adaptive: Arc<Mutex<AdaptiveQuality>>,
    /// (regra 9) A janela da restauração: do `Restore` até o `Place` do
    /// contexto. Aberta, uma recusa definitiva segura a faixa em vez de
    /// pular para uma fila sem contexto — o retry decide com o contexto
    /// no lugar (a faixa morta vai para a próxima do contexto dela).
    restoring: Arc<AtomicBool>,
    /// A loja local da conta; `None` sem banco aberto (só online).
    local: Arc<Mutex<Option<DownloadStore>>>,
    /// (regra 14) O filtro de conteúdo vigente.
    content: Arc<Mutex<ContentFilter>>,
    /// Os ids numéricos que são vídeos: resolvem pelo
    /// `video_playbackinfo`, nunca pela rota de faixas nem pela loja.
    videos: Arc<Mutex<HashSet<u64>>>,
    /// Os manifestos que a fase 1 já buscou (uso único).
    manifests: ManifestCache,
    /// O cache de áudio em disco (a 2.ª reprodução não paga rede).
    audio_cache: Option<AudioCache>,
    /// Os streams em voo esperando os bytes (o fetch os guarda).
    pending: PendingAudio,
    /// O teto de altura do HLS (partilhado com o player): lido do
    /// ajuste a cada clipe.
    video_quality: Arc<Mutex<VideoQuality>>,
}

impl LibraryResolver {
    /// O arquivo guardado da faixa que atende `wanted`, se há; `Err` com a
    /// razão quando o filtro de conteúdo barra a cópia.
    fn local_file(
        &self,
        track: &EngineTrack,
        wanted: AudioQuality,
        content: ContentFilter,
    ) -> Option<Result<ManifestSpec, &'static str>> {
        let store = self.local.lock().expect("loja local").clone()?;
        let entry = crate::runtime::runtime()
            .block_on(store.best_for(&track.id.to_string(), wanted))
            .ok()??;
        if let Some(reason) = content.refusal_of(entry.meta.explicit, entry.meta.ai) {
            return Some(Err(reason));
        }
        let container = match entry.container {
            tidalgpui_library::Container::Flac => Container::Flac,
            tidalgpui_library::Container::Mp4 => Container::Mp4,
        };
        Some(Ok(ManifestSpec::LocalFile {
            path: store.path_of(&entry),
            container,
        }))
    }

    /// O áudio guardado da faixa, se COMPLETO e com o lado: o filtro
    /// vale aqui também (regra 14). Com `exact`, só a qualidade pedida (o
    /// online não troca); sem ela, a melhor que há (o offline toca).
    fn cached_file(
        &self,
        track: &EngineTrack,
        wanted: AudioQuality,
        exact: bool,
        content: ContentFilter,
    ) -> Option<Result<ManifestSpec, &'static str>> {
        let cache = self.audio_cache.as_ref()?;
        let hit = if exact {
            cache.find(track.id, wanted.as_api())
        } else {
            cache.find_best(track.id, wanted.as_api())
        }?;
        let meta = cache.read_meta(track.id)?;
        if let Some(reason) = content.refusal_of(meta.explicit, meta.ai) {
            return Some(Err(reason));
        }
        Some(Ok(ManifestSpec::LocalFile {
            path: hit.path,
            container: hit.container,
        }))
    }

    /// O lado do cache a partir do catálogo (o caminho da
    /// restauração, que não passou pela fase 1), no melhor esforço.
    fn note_catalog(&self, track: u64, catalog: &model::Track) {
        if let Some(cache) = self.audio_cache.as_ref() {
            let _ = cache.store_meta(
                track,
                &CacheMeta {
                    title: catalog.title.clone(),
                    artist: artist_names(catalog),
                    duration_secs: catalog.duration_secs,
                    explicit: catalog.explicit,
                    ai: catalog.ai,
                },
            );
        }
    }

    /// Registra o stream em voo para o fetch guardar os bytes
    /// quando a carga concluir (BTS e DASH — v. `register_stream`).
    fn note_stream(&self, track: u64, quality: AudioQuality, spec: &ManifestSpec) {
        if self.audio_cache.is_none() {
            return;
        }
        register_stream(&self.pending, track, quality.as_api(), spec);
    }

    /// A recusa do filtro: definitiva (o motor pula), salvo na janela da
    /// restauração, que segura a faixa até o contexto chegar (regra 9).
    fn refused(&self, reason: &str) -> FetchError {
        if self.restoring.load(Ordering::SeqCst) {
            FetchError::Transient
        } else {
            FetchError::Permanent(reason.into())
        }
    }
}

impl Resolver for LibraryResolver {
    fn apply_quality(&self, direction: SuggestedQuality) -> bool {
        self.adaptive
            .lock()
            .expect("qualidade adaptativa")
            .apply(direction)
    }

    fn resolve(&self, track: &EngineTrack) -> Result<ManifestSpec, FetchError> {
        // Vídeo: resolve pelo playbackinfo de vídeo (HLS mestre ou
        // MPD) — nunca pela rota de faixas nem pela loja local (sem
        // download offline de vídeo).
        if self
            .videos
            .lock()
            .expect("ids de vídeo")
            .contains(&track.id)
        {
            let Some(api) = self.slot.lock().expect("slot da api").clone() else {
                return Err(FetchError::Permanent(api_error_text(
                    &ApiError::NotSignedIn,
                )));
            };
            let manifest = crate::runtime::runtime()
                .block_on(async { api.video_playbackinfo(model::VideoId(track.id)).await });
            let answer = manifest.map_err(|error: ApiError| match error {
                // O 429 do vídeo limita com recuo: o motor segura com o
                // teto do expirado e honra o `Retry-After`.
                ApiError::RateLimited(prazo) => FetchError::RateLimited(prazo),
                ApiError::Status { status: 429, .. } => FetchError::RateLimited(None),
                ApiError::Status { status, .. } if (500..600).contains(&status) => {
                    FetchError::Transient
                }
                ApiError::Network(_) => FetchError::Transient,
                _error if self.restoring.load(Ordering::SeqCst) => FetchError::Transient,
                error => FetchError::Permanent(api_error_text(&error)),
            })?;
            let quality = *self.video_quality.lock().expect("qualidade de vídeo");
            return video_manifest_spec(&answer, quality).map_err(|reason| self.refused(&reason));
        }
        // (adaptativo) uma resolução = uma faixa: o degrau vale para ela
        // e NUNCA acima da qualidade pedida (o estado já segura o teto).
        let quality = self.adaptive.lock().expect("qualidade adaptativa").next();
        // (regra 14) O filtro vale ANTES de qualquer manifesto: o que entrou
        // na fila sem rótulo (restauração, arraste) é conferido aqui.
        let content = *self.content.lock().expect("filtro do resolver");
        // Cópia guardada primeiro: ZERO rede quando há arquivo
        // válido para a qualidade pedida (com perdas nunca vale sem
        // perdas — a regra mora no `best_for`).
        if let Some(file) = self.local_file(track, quality, content) {
            return file.map_err(|reason| self.refused(reason));
        }
        // O cache de áudio: a 2.ª reprodução não paga rede. Exato
        // aqui — o online não troca a qualidade pedida.
        if let Some(cached) = self.cached_file(track, quality, true, content) {
            return cached.map_err(|reason| self.refused(reason));
        }
        // A fase 1 já buscou o manifesto e aplicou o filtro: consome SEM
        // refetch e sem reconferir o catálogo (uso único — o retry de um
        // expirado resolve de novo na rede).
        if let Some((cached_quality, spec)) = self
            .manifests
            .lock()
            .expect("manifestos da fase 1")
            .remove(&track.id)
            && cached_quality == quality
        {
            // O manifesto voltou (da fase 1, sem rede).
            tidalgpui_engine::latency::span(track.id, "resolver_playbackinfo");
            return Ok(spec);
        }
        // Clone curto dentro do lock; a resolução corre fora dele.
        let Some(api) = self.slot.lock().expect("slot da api").clone() else {
            return Err(FetchError::Permanent(api_error_text(
                &ApiError::NotSignedIn,
            )));
        };
        let manifest = crate::runtime::runtime().block_on(async {
            if !content.allows_all() {
                let catalog = api.track(TrackId(track.id)).await?;
                if let Some(reason) = content.refusal(&catalog) {
                    return Ok(Err(reason));
                }
                // O lado do cache: a restauração também ancora a fila.
                self.note_catalog(track.id, &catalog);
            }
            let info = api.playback_info(TrackId(track.id), quality).await?;
            let spec = manifest_spec_of(&info);
            // O registro do stream: a carga guarda os bytes (BTS).
            self.note_stream(track.id, info.actual_quality, &spec);
            // A mesma tradução da fase 1 (`manifest_spec_of`).
            Ok(Ok(spec))
        });
        // O manifesto voltou na thread do motor.
        tidalgpui_engine::latency::span(track.id, "resolver_playbackinfo");
        // Sem rede, a cópia que houver toca, mesmo abaixo do pedido.
        if matches!(manifest, Err(ApiError::Network(_) | ApiError::Offline)) {
            if let Some(file) = self.local_file(track, ANY_COPY, content) {
                return file.map_err(|reason| self.refused(reason));
            }
            // Sem rede, o cache de áudio serve (o filtro vale).
            if let Some(cached) = self.cached_file(track, quality, false, content) {
                return cached.map_err(|reason| self.refused(reason));
            }
        }
        let answer = manifest.map_err(|error: ApiError| match error {
            // 5xx é transitório e 429 limita com recuo: o motor segura a
            // faixa e retenta (o 429 com o teto do expirado e o
            // `Retry-After` do servidor).
            ApiError::RateLimited(prazo) => FetchError::RateLimited(prazo),
            ApiError::Status { status: 429, .. } => FetchError::RateLimited(None),
            ApiError::Status { status, .. } if (500..600).contains(&status) => {
                FetchError::Transient
            }
            ApiError::Network(_) => FetchError::Transient,
            // (regra 9) Na janela da restauração a recusa definitiva
            // segura: o contexto da sessão ainda não chegou e o pulo
            // sairia para fora dele — o retry (2 s) decide com o
            // contexto no lugar.
            _error if self.restoring.load(Ordering::SeqCst) => FetchError::Transient,
            // 4xx (URL vencida, remoção) e o resto são definitivos: pula.
            error => FetchError::Permanent(api_error_text(&error)),
        })?;
        answer.map_err(|reason| self.refused(reason))
    }
}

/// Uma faixa do `model` com o pouco que se sabe fora do catálogo; os
/// artistas só entram quando há um id para cada nome.
fn light_track(
    id: TrackId,
    title: &str,
    names: &[String],
    artist_ids: &[u64],
    duration_secs: u32,
) -> model::Track {
    let artists = if artist_ids.len() == names.len() {
        artist_ids
            .iter()
            .zip(names)
            .map(|(id, name)| model::ArtistRef {
                id: ArtistId(*id),
                name: name.clone(),
                picture: None,
            })
            .collect()
    } else {
        Vec::new()
    };
    model::Track {
        id,
        title: title.to_owned(),
        version: None,
        duration_secs,
        track_number: 0,
        volume_number: 0,
        explicit: false,
        ai: false,
        artists,
        album: None,
        quality: None,
        streamable: true,
        isrc: None,
        date_added: None,
        added_by: None,
    }
}

/// Os nomes dos artistas, como a UI mostra.
fn artist_names(track: &model::Track) -> String {
    track
        .artists
        .iter()
        .map(|artist| artist.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// O contexto que um uri do motor nomeia (o que o restore busca no
/// catálogo). `Other` é o que não tem como ser refeito (estação de rádio,
/// listas antigas sem ids): a sessão volta parcial.
enum ContextSource {
    List(Vec<u64>),
    Pages(PlayContext),
    Other,
}

fn context_source(context_uri: &str) -> ContextSource {
    if let Some(list) = context_uri.strip_prefix("list:") {
        return ContextSource::List(list.split(',').filter_map(|id| id.parse().ok()).collect());
    }
    if context_uri == LIKED_URI {
        return ContextSource::Pages(PlayContext::Liked);
    }
    if context_uri == DOWNLOADS_URI {
        return ContextSource::Pages(PlayContext::Downloads);
    }
    let Some(rest) = context_uri.strip_prefix("tidal:") else {
        return ContextSource::Other;
    };
    let Some((kind, id)) = rest.split_once(':') else {
        return ContextSource::Other;
    };
    let context = match kind {
        "album" => id
            .parse()
            .ok()
            .map(|id| PlayContext::Album(model::AlbumId(id))),
        "playlist" => Some(PlayContext::Playlist(model::PlaylistId(id.to_owned()))),
        "artist" => id
            .parse()
            .ok()
            .map(|id| PlayContext::Artist(model::ArtistId(id))),
        "mix" => Some(PlayContext::Mix(model::MixId(id.to_owned()))),
        _ => None,
    };
    context.map_or(ContextSource::Other, ContextSource::Pages)
}

/// O que o retrato salvo precisa ver antes do `Place`: as linhas que a
/// ordem nomeia e a faixa da barra que veio do contexto.
#[derive(Default)]
struct Needed {
    lines: usize,
    current: Option<u64>,
}

impl Needed {
    fn of(snapshot: &EngineSnapshot) -> Self {
        Self {
            lines: snapshot.order.iter().max().map_or(0, |line| line + 1),
            current: snapshot
                .current
                .as_ref()
                .filter(|(_, origin)| *origin == Origin::Context)
                .map(|(track, _)| track.id),
        }
    }

    fn met(&self, tracks: &[model::Track]) -> bool {
        !tracks.is_empty()
            && tracks.len() >= self.lines
            && self
                .current
                .is_none_or(|id| tracks.iter().any(|track| track.id.0 == id))
    }
}

/// O que a restauração leu antes do `Place`.
#[derive(Default)]
struct Fetched {
    tracks: Vec<model::Track>,
    /// Onde as páginas que faltam começam.
    rest: Option<u32>,
    /// Uma leitura falhou: falta contexto.
    failed: bool,
}

/// A página de um contexto que começa em `offset`.
async fn context_page(
    api: &TidalApi,
    context: &PlayContext,
    offset: u32,
) -> Result<model::Page<model::Track>, ApiError> {
    match context {
        PlayContext::Playlist(id) => api.playlist_items(id, offset, CONTEXT_PAGE).await,
        PlayContext::Album(id) => api.album_tracks(*id, offset, CONTEXT_PAGE).await,
        PlayContext::Artist(id) => api.artist_top_tracks(*id, offset, CONTEXT_PAGE).await,
        PlayContext::Mix(id) => api.mix_items(id, offset, CONTEXT_PAGE).await,
        PlayContext::Liked => api.favorite_tracks(offset, CONTEXT_PAGE).await,
        // Os guardados saem da loja local (o restore e o play offline
        // desviam antes); aqui nunca chega uma leitura de página.
        PlayContext::Downloads => Err(ApiError::Decode(
            "os downloads saem da loja local, não do catálogo".into(),
        )),
        // Uma lista sem página já nomeia as faixas dela no uri.
        PlayContext::List => Ok(model::Page::empty()),
    }
}

/// Onde a página seguinte à lida em `offset` começa. Conta pelo `limit` da
/// resposta, não pelos itens: um vídeo pulado ocupa a posição dele.
fn next_offset(offset: u32, page: &model::Page<model::Track>) -> Option<u32> {
    let next = offset.saturating_add(page.limit.max(1));
    (next < page.total).then_some(next)
}

/// Onde a página seguinte à lida em `offset` começa, na leitura inteira. Sem
/// `totalNumberOfItems` (o total chega zerado) só uma página vazia ou mais
/// curta que a janela, em itens brutos (vídeos contam), prova o fim.
fn whole_next_offset(offset: u32, page: &model::Page<model::Track>) -> Option<u32> {
    if page.total > 0 {
        return next_offset(offset, page);
    }
    let window = page.limit.max(1);
    if page.scanned == 0 || u64::from(page.scanned) < u64::from(window) {
        return None;
    }
    Some(offset.saturating_add(window))
}

/// O teto de itens brutos de uma leitura sem total: acima dele é erro.
pub(crate) const WHOLE_CEILING: usize = 20_000;

/// A guarda de uma página lida sem total: `read` são os itens brutos já
/// lidos. Estourar o teto, ou repetir a primeira faixa da página anterior
/// (o TIDAL ignorou o offset), é erro — nunca fim de lista.
pub(crate) fn unbounded_read_check(
    read: usize,
    page: &model::Page<model::Track>,
    previous_first: Option<u64>,
) -> Result<(), ApiError> {
    if read + page.scanned as usize > WHOLE_CEILING {
        return Err(ApiError::Decode(format!(
            "lista sem total passou de {WHOLE_CEILING} itens"
        )));
    }
    if previous_first.is_some() && previous_first == page.items.first().map(|track| track.id.0) {
        return Err(ApiError::Decode(
            "a página repetiu a anterior; o offset foi ignorado".into(),
        ));
    }
    Ok(())
}

/// Todas as páginas de um contexto, na ordem dele; qualquer falha derruba a
/// leitura inteira.
pub(crate) async fn fetch_whole(
    api: &TidalApi,
    context: &PlayContext,
) -> Result<Vec<model::Track>, ApiError> {
    let mut tracks = Vec::new();
    let mut offset = 0;
    let mut read = 0;
    let mut previous_first = None;
    loop {
        let page = context_page(api, context, offset).await?;
        if page.total == 0 {
            unbounded_read_check(read, &page, previous_first)?;
        }
        read += page.scanned as usize;
        previous_first = page.items.first().map(|track| track.id.0);
        let next = whole_next_offset(offset, &page);
        tracks.extend(page.items);
        match next {
            Some(next) => offset = next,
            None => return Ok(tracks),
        }
    }
}

/// As faixas do contexto que uma página aberta já tem inteiro.
fn loaded_context(context: &PlayContext, cx: &App) -> Option<Vec<model::Track>> {
    let route = match context {
        PlayContext::Album(id) => Route::Album(*id),
        PlayContext::Playlist(id) => Route::Playlist(id.clone()),
        PlayContext::Mix(id) => Route::Mix(id.clone()),
        PlayContext::Artist(_)
        | PlayContext::Liked
        | PlayContext::Downloads
        | PlayContext::List => {
            return None;
        }
    };
    crate::playlists::loaded_tracks(&route, cx)
}

/// As faixas do contexto, do catálogo, na ordem do uri — a sessão
/// restaurada as entrega ao motor com `Place` para reconstituir a ordem
/// exata em volta da faixa da barra. Uma lista de página é lida até cobrir
/// o que o retrato precisa. As faixas que o TIDAL não tem mais ficam fora
/// (a fila anda por cima delas na vez delas — regra 9) e o filtro de
/// conteúdo (r. 14) é reaplicado: uma faixa salva antes de o ouvinte
/// desligar E/IA não toca no restore.
async fn fetch_context(
    api: &TidalApi,
    content: ContentFilter,
    context_uri: &str,
    needed: Needed,
) -> Fetched {
    let mut fetched = Fetched::default();
    match context_source(context_uri) {
        ContextSource::List(ids) => {
            for id in ids {
                match api.track(TrackId(id)).await {
                    Ok(track) if content.allows(&track) => fetched.tracks.push(track),
                    Ok(_) => {}
                    // Sem a faixa (404/removida) ou sem rede: segue com
                    // as que vieram — o motor segura a que toca se o
                    // contexto esvaziar.
                    Err(error) => {
                        log::debug!("faixa {id} fora do contexto restaurado: {error}");
                        fetched.failed |= !matches!(error, ApiError::Status { status: 404, .. });
                    }
                }
            }
        }
        ContextSource::Pages(context) => {
            let mut offset = 0;
            loop {
                let page = match context_page(api, &context, offset).await {
                    Ok(page) => page,
                    Err(error) => {
                        log::warn!("contexto restaurado parou na página {offset}: {error}");
                        fetched.failed = true;
                        break;
                    }
                };
                let next = next_offset(offset, &page);
                fetched.tracks.extend(
                    page.items
                        .into_iter()
                        .filter(|track| track.streamable && content.allows(track)),
                );
                match next {
                    Some(next) if !needed.met(&fetched.tracks) => offset = next,
                    _ => {
                        fetched.rest = next;
                        break;
                    }
                }
            }
        }
        ContextSource::Other => {}
    }
    fetched
}

/// O contexto para o restore sem rede (ou o dos guardados): as faixas
/// baixadas na ordem salva — `list:` na ordem dos ids; páginas, na ordem
/// da página aberta, e sem ela na ordem da lista guardada; curtidas, na
/// ordem dos favoritos. `loaded` é a página aberta, quando há. Sem loja,
/// volta vazio sem falhar (o retrato segura a faixa na posição).
async fn fetch_context_offline(
    local: Option<&DownloadStore>,
    content: ContentFilter,
    context_uri: &str,
    loaded: Option<Vec<model::Track>>,
    _needed: Needed,
) -> Fetched {
    let mut fetched = Fetched::default();
    let Some(store) = local else {
        return fetched;
    };
    match context_source(context_uri) {
        ContextSource::List(ids) => {
            for id in ids {
                if let Ok(Some(entry)) = store.best_for(&id.to_string(), ANY_COPY).await {
                    let track = light_track_of_entry(id, &entry);
                    if content.allows(&track) {
                        fetched.tracks.push(track);
                    }
                }
            }
        }
        ContextSource::Pages(PlayContext::Downloads) => {
            fetched.tracks = downloaded_all(store, content).await;
        }
        ContextSource::Pages(PlayContext::Liked) => {
            let rows = match store.handle().favorites().await {
                Ok(tidalgpui_library::FavoritesState::Known(rows)) => rows,
                _ => Vec::new(),
            };
            for row in rows {
                let model::FavoriteItem::Track(id) = row.item else {
                    continue;
                };
                if let Ok(Some(entry)) = store.best_for(&id.0.to_string(), ANY_COPY).await {
                    let track = light_track_of_entry(id.0, &entry);
                    if content.allows(&track) {
                        fetched.tracks.push(track);
                    }
                }
            }
            if fetched.tracks.is_empty() {
                fetched.tracks = downloaded_only(store, content, loaded.unwrap_or_default()).await;
            }
        }
        ContextSource::Pages(context) => {
            if let Some(tracks) = loaded {
                fetched.tracks = downloaded_only(store, content, tracks).await;
            } else if let Some(collection) = download_collection(&context) {
                let ids = store.tracks_of(&collection).await.unwrap_or_default();
                for id in ids {
                    let Ok(numeric) = id.parse::<u64>() else {
                        continue;
                    };
                    if let Ok(Some(entry)) = store.best_for(&id, ANY_COPY).await {
                        let track = light_track_of_entry(numeric, &entry);
                        if content.allows(&track) {
                            fetched.tracks.push(track);
                        }
                    }
                }
            }
        }
        ContextSource::Other => {}
    }
    fetched
}

/// A coleção que a loja local conhece para este contexto (`None` para o
/// que a fila de downloads não mantém, como artista e lista).
fn download_collection(context: &PlayContext) -> Option<tidalgpui_library::CollectionRef> {
    use tidalgpui_library::{CollectionKind, CollectionRef};
    match context {
        PlayContext::Album(id) => Some(CollectionRef::new(CollectionKind::Album, id.0.to_string())),
        PlayContext::Playlist(id) => {
            Some(CollectionRef::new(CollectionKind::Playlist, id.0.clone()))
        }
        PlayContext::Mix(id) => Some(CollectionRef::new(CollectionKind::Mix, id.0.clone())),
        _ => None,
    }
}

/// O aviso de um contexto que não chegou inteiro.
fn report_cut_context(name: &str, cx: &mut App) {
    crate::shell::toast::error(messages::COULDNT_LOAD_REST.fill(&[("name", &name)]), cx);
}

/// As curtidas vêm da mais nova à mais antiga: um like (ou unlike) depois
/// da gravação desloca as linhas. A ordem salva acompanha a faixa da barra
/// até onde ela está agora; `None` quando não há o que mover.
fn follow_current(snapshot: &EngineSnapshot, tracks: &[EngineTrack]) -> Option<EngineSnapshot> {
    let (current, Origin::Context) = snapshot.current.as_ref()? else {
        return None;
    };
    let line = *snapshot.order.get(snapshot.pos?)?;
    if tracks.get(line).is_some_and(|track| track.id == current.id) {
        return None;
    }
    let found = tracks
        .iter()
        .enumerate()
        .filter(|(_, track)| track.id == current.id)
        .map(|(index, _)| index)
        .min_by_key(|index| index.abs_diff(line))?;
    let order: Vec<usize> = snapshot
        .order
        .iter()
        .filter_map(|saved| (saved + found).checked_sub(line))
        .collect();
    Some(EngineSnapshot {
        pos: order.iter().position(|moved| *moved == found),
        order,
        ..snapshot.clone()
    })
}

/// A faixa leve do motor a partir do catálogo (título, artista, duração,
/// ISRC — o resolve do manifesto é à parte, na vez da faixa).
fn engine_track(track: &model::Track) -> EngineTrack {
    EngineTrack {
        id: track.id.0,
        title: track.title.clone(),
        artist: artist_names(track),
        duration_secs: track.duration_secs,
        isrc: track.isrc.clone(),
        artist_ids: track.artists.iter().map(|artist| artist.id.0).collect(),
    }
}

/// (regra 9) O contexto VIVO da sessão voltou do catálogo e as faixas
/// mortas saíram dele: o retrato salvo remapeia para o contexto novo —
/// os índices da ordem apontam para as linhas do contexto COMO O MOTOR
/// O VIU; no contexto vivo, cada linha viva ocupa a posição do número de
/// vivas antes dela. A faixa da barra morta cede à PRÓXIMA viva da ordem
/// salva (pausada no começo — a posição da morta não a acompanha); a
/// viva fica onde estava, com a posição salva.
fn remap_snapshot(
    snapshot: &EngineSnapshot,
    context_ids: &[u64],
    live: &[EngineTrack],
) -> EngineSnapshot {
    // A linha antiga -> o índice no contexto vivo (a ordem do uri é a
    // ordem do contexto; as mortas saem e as vivas mantêm a ordem).
    let live_ids: std::collections::HashSet<u64> = live.iter().map(|track| track.id).collect();
    let mut line_to_new: Vec<Option<usize>> = Vec::with_capacity(context_ids.len());
    let mut next_new = 0;
    for id in context_ids {
        if live_ids.contains(id) {
            line_to_new.push(Some(next_new));
            next_new += 1;
        } else {
            line_to_new.push(None);
        }
    }
    // A ordem salva: as linhas vivas, na ordem salva, com os índices
    // novos; as mortas caem fora (como no follow_order do motor).
    let order: Vec<usize> = snapshot
        .order
        .iter()
        .filter_map(|line| line_to_new.get(*line).copied().flatten())
        .collect();
    // A faixa da barra: a linha salva (order[pos]) é viva? Fica, com a
    // posição; morta, cede à próxima viva da ordem salva (pausada no
    // começo) — e sem viva nenhuma, a barra volta vazia.
    let saved_line = snapshot
        .pos
        .and_then(|pos| snapshot.order.get(pos).copied());
    let saved_alive = saved_line
        .and_then(|line| line_to_new.get(line).copied().flatten())
        .is_some();
    let current = if saved_alive {
        snapshot.current.clone()
    } else {
        let after = snapshot
            .pos
            .and_then(|pos| snapshot.order.get(pos + 1..))
            .unwrap_or(&[]);
        after
            .iter()
            .filter_map(|line| line_to_new.get(*line).copied().flatten())
            .next()
            .map(|new_pos| (live[new_pos].clone(), Origin::Context))
    };
    // A posição salva acompanha a faixa salva; a que cedeu começa em
    // zero (a posição da morta não é a dela).
    let position_secs = if saved_alive {
        snapshot.position_secs
    } else {
        Some(0.0)
    };
    EngineSnapshot {
        context_uri: snapshot.context_uri.clone(),
        pos: current
            .as_ref()
            .and_then(|(track, _)| order.iter().position(|new| live[*new].id == track.id)),
        order,
        queued: snapshot.queued.clone(),
        current,
        shuffle: snapshot.shuffle,
        repeat: snapshot.repeat,
        position_secs,
    }
}

/// O fetch do app: os bytes do stream saem pela API da sessão, no runtime
/// tokio da fase 1 — a thread do motor só bloqueia até a resposta. A URL
/// assinada carrega token: nunca logada (o `TidalApi` garante).
pub(crate) struct TidalFetcher {
    /// O slot da API corrente; o login/logout o troca.
    slot: Arc<Mutex<Option<Arc<TidalApi>>>>,
}

impl TidalFetcher {
    /// O fetch de uma API só: o de um download, que é de uma conta.
    pub(crate) fn fixed(api: Arc<TidalApi>) -> Self {
        Self {
            slot: Arc::new(Mutex::new(Some(api))),
        }
    }

    fn api(&self) -> Result<Arc<TidalApi>, FetchError> {
        // Clone curto dentro do lock; o download corre fora dele.
        self.slot
            .lock()
            .expect("slot da api")
            .clone()
            .ok_or_else(|| FetchError::Permanent(api_error_text(&ApiError::NotSignedIn)))
    }
}

impl Fetch for TidalFetcher {
    fn get_bytes(&self, url: &str) -> Result<Vec<u8>, FetchError> {
        let api = self.api()?;
        match crate::runtime::runtime().block_on(api.get_bytes(url)) {
            Ok(bytes) => Ok(bytes),
            // 5xx é transitório e 429 limita com recuo: o motor segura a
            // faixa (o 429 com o teto do expirado e o `Retry-After`). O
            // 429 do stream chega como `Status` (a busca é crua) e como
            // `RateLimited` pelo pipeline — os dois seguram com recuo.
            Err(ApiError::RateLimited(prazo)) => Err(FetchError::RateLimited(prazo)),
            Err(ApiError::Status { status: 429, .. }) => Err(FetchError::RateLimited(None)),
            Err(ApiError::Status { status, .. }) if (500..600).contains(&status) => {
                Err(FetchError::Transient)
            }
            Err(ApiError::Network(_)) => Err(FetchError::Transient),
            // 4xx (URL vencida, remoção) e o resto são definitivos: pula.
            Err(error) => Err(FetchError::Permanent(api_error_text(&error))),
        }
    }

    /// A busca dos downloads: em streaming, com `Range`, sem prazo total
    /// (só de ociosidade) e sem o corpo inteiro na memória.
    fn get_range(
        &self,
        url: &str,
        offset: u64,
        sink: &mut dyn FnMut(&[u8], Option<u64>) -> bool,
    ) -> Result<RangeDone, FetchError> {
        let api = self.api()?;
        let mut chunks = |data: &[u8], total: Option<u64>| sink(data, total);
        let done = crate::runtime::runtime().block_on(api.download_range(
            url,
            offset,
            IDLE_TIMEOUT,
            &mut chunks,
        ));
        match done {
            Ok(done) => Ok(RangeDone {
                resumed: done.resumed,
                complete: done.complete,
                total: done.total,
            }),
            Err(ApiError::Status {
                status: 401 | 403, ..
            }) => Err(FetchError::Expired),
            Err(ApiError::RateLimited(wait)) => Err(FetchError::RateLimited(wait)),
            Err(ApiError::Status { status: 429, .. }) => Err(FetchError::RateLimited(None)),
            Err(ApiError::Status { status, .. }) if (500..600).contains(&status) => {
                Err(FetchError::Transient)
            }
            Err(ApiError::Network(_)) => Err(FetchError::Transient),
            Err(error) => Err(FetchError::Permanent(api_error_text(&error))),
        }
    }
}

/// A fábrica sem backend: toda abertura falha e o motor fica parado. É a
/// saída das plataformas sem backend nesta fase (a F5 traz os demais) e o
/// motor de passagem do restart (ele nunca toca).
struct NoAudio;

impl OutputFactory for NoAudio {
    fn open(&self) -> Result<Box<dyn Output>, OutputError> {
        Err(OutputError::Unavailable(
            messages::NO_AUDIO_OUTPUT.text().into(),
        ))
    }

    fn name(&self) -> &'static str {
        "no-audio"
    }
}

#[cfg(test)]
mod tests;
