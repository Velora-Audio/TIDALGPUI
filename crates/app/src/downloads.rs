//! Os downloads da conta: a fila e as coleções mantidas, uma entidade só
//! ([`shared`]), que costura o baixador do motor com a loja da biblioteca.
//!
//! **Fila**: uma faixa tem um trabalho, com todas as coleções que a pedem.
//! Até `download_concurrency` baixam juntas. Disco cheio para tudo; limite de
//! requisições segura a fila por um recuo que dobra (20 s a 5 min); falha de
//! rede tem mais duas tentativas; o resto espera um *Retry*. Tudo é gravado
//! na biblioteca e volta num reinício. Uma cópia guardada nunca é trocada
//! por uma igual ou pior.
//!
//! **Coleções mantidas** (álbum, playlist, mix): comparadas com o TIDAL a
//! cada [`SYNC_EVERY`] — faixas novas entram na fila, as que saíram são
//! soltas. Uma resposta vazia ou que falhou não solta nada.
//!
//! **Uma conta por vez**: sair ou trocar para os trabalhos no ar e esquece
//! tudo; a resposta atrasada de um trabalho parado não muda nada. O disco e
//! o banco só são tocados por uma thread, na ordem dos pedidos.
//!
//! A rede limitada (`download_metered`) tem efeito limitado: sem sinal da
//! plataforma, a flag vale como frugal manual — a sincronização das
//! coleções não pede faixa nova e a fila só parte o pedido da mão do
//! usuário.

use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use desktop_platform::diskspace::available_space;
use gpui_kit::{App, AppContext, Context, Entity, Global, Subscription, Task};
use tidalgpui_library::{
    CollectionKind, CollectionRef, CollectionSlot, DownloadEntry, DownloadJob, DownloadMeta,
    DownloadStore, JobError, JobState, KeptCollection, LibraryError, LibraryHandle, NewDownload,
    PauseReason,
};
use tidalgpui_model as model;
use tidalgpui_model::AudioQuality;
use tidalgpui_tidal::error::ApiError;

use crate::blocks::ContentFilter;
use crate::messages;
use crate::player::{PlayContext, fetch_whole};
use crate::session::{AuthState, Session};
use crate::settings::Settings;
use crate::shared_library::{self, SharedLibrary};
use crate::shell::toast;

mod job;
#[cfg(test)]
mod tests;

/// O espaço que fica livre no disco: abaixo dele a fila para.
pub(crate) const RESERVE: u64 = 256 << 20;
/// De quanto em quanto tempo as coleções mantidas são comparadas com o TIDAL.
pub(crate) const SYNC_EVERY: Duration = Duration::from_secs(600);
/// Uma leitura de coleção que não respondeu até aqui é largada.
const READ_GIVE_UP: Duration = Duration::from_secs(120);
/// De quanto em quanto tempo o avanço dos downloads é mostrado.
const PROGRESS_EVERY: Duration = Duration::from_millis(500);
/// Quantas vezes uma falha passageira parte de novo antes de esperar o
/// *Retry*, e a espera antes de cada uma (vezes o número dela).
const AUTO_RETRIES: u32 = 2;
const RETRY_STEP: Duration = Duration::from_secs(5);
/// O recuo quando o TIDAL pede calma, dobrando até o teto.
const COOL_FIRST: Duration = Duration::from_secs(20);
const COOL_LONGEST: Duration = Duration::from_secs(300);
/// A pasta das faixas guardadas, dentro do dir de state.
const OFFLINE_DIR: &str = "offline";

pub(crate) type FreeSpace = Arc<dyn Fn(&Path) -> Option<u64> + Send + Sync>;

/// O que a thread do disco devolve: roda na entidade.
type Reply = Box<dyn FnOnce(&mut Downloads, &mut Context<Downloads>) + Send>;
/// Um pedido à thread do disco, com a era de quem o fez.
type Op = (u64, Pin<Box<dyn Future<Output = Reply> + Send>>);

/// O que a abertura da loja leu.
struct Loaded {
    store: DownloadStore,
    jobs: Vec<DownloadJob>,
    kept: Vec<KeptCollection>,
    paused: Option<PauseReason>,
    copies: Vec<(u64, AudioQuality)>,
}

/// Uma tentativa no ar.
struct Running {
    track: u64,
    cancel: Arc<AtomicBool>,
    progress: Arc<job::Progress>,
}

/// O que a loja da conta guarda, para a página.
pub struct Stored {
    /// As faixas guardadas, a mais recente primeiro.
    pub entries: Vec<DownloadEntry>,
    /// Cada coleção mantida com as faixas dela que já estão no disco.
    pub kept: Vec<(KeptCollection, Vec<String>)>,
}

/// O que um pedido mudou, para gravar de uma vez.
#[derive(Default)]
struct Changes {
    jobs: HashSet<String>,
    keep: Vec<(String, CollectionSlot)>,
    added: usize,
}

pub struct Downloads {
    session: Entity<Session>,
    settings: Entity<Settings>,
    library: Option<Entity<SharedLibrary>>,
    /// A conta cuja loja está aberta (ou abrindo).
    account: Option<u64>,
    /// Cada troca de conta é outra era: respostas de outra são descartadas.
    era: u64,
    /// `Some` quando a loja da conta abriu.
    store: Option<DownloadStore>,
    /// A raiz das pastas offline (conhecida com o dir de state).
    root: Option<PathBuf>,
    queue: Vec<DownloadJob>,
    /// Quando cada trabalho em espera pode partir de novo.
    due: HashMap<String, Instant>,
    kept: Vec<KeptCollection>,
    /// As faixas guardadas e a qualidade de cada uma.
    copies: HashMap<u64, AudioQuality>,
    running: HashMap<u64, Running>,
    attempts: u64,
    paused: Option<PauseReason>,
    cool: Duration,
    cool_until: Option<Instant>,
    /// Avisos de 429 emitidos no episódio vigente (só em teste: prova um
    /// aviso por episódio).
    #[cfg(test)]
    warns_429: u64,
    /// As coleções à espera de leitura, e a que está sendo lida.
    to_read: VecDeque<CollectionRef>,
    reading: Option<CollectionRef>,
    /// O que a fila fez desde a última vez que esvaziou (para os avisos).
    done_run: usize,
    unavailable_run: usize,
    failed_run: usize,
    free_space: FreeSpace,
    ops: std::sync::mpsc::Sender<Op>,
    /// Pedidos ao disco ainda sem resposta.
    pending_ops: usize,
    /// Muda quando o que está guardado pode ter mudado (a página relê).
    revision: u64,
    /// Avisa o avanço dos downloads no ar.
    ticker: Option<Task<()>>,
    wake: Option<Task<()>>,
    sync_timer: Option<Task<()>>,
    _replies: Task<()>,
    _subscriptions: Vec<Subscription>,
}

struct Shared(Entity<Downloads>);

impl Global for Shared {}

/// Cria os downloads da sessão e os publica para [`shared`]. Vem depois do
/// [`shared_library::install`].
pub fn install(
    session: Entity<Session>,
    settings: Entity<Settings>,
    cx: &mut App,
) -> Entity<Downloads> {
    let downloads = cx.new(|cx| Downloads::new(session, settings, cx));
    cx.set_global(Shared(downloads.clone()));
    downloads
}

/// Os downloads publicados; `None` se nenhum foi instalado.
pub fn shared(cx: &App) -> Option<Entity<Downloads>> {
    cx.try_global::<Shared>().map(|shared| shared.0.clone())
}

/// A thread que fala com o disco e o banco: um pedido de cada vez, na ordem
/// em que chegaram. Termina quando a entidade some.
fn disk_thread() -> (
    std::sync::mpsc::Sender<Op>,
    async_channel::Receiver<(u64, Reply)>,
) {
    let (ops, requests) = std::sync::mpsc::channel::<Op>();
    let (answer, replies) = async_channel::unbounded();
    let spawned = std::thread::Builder::new()
        .name("downloads-disk".into())
        .spawn(move || {
            while let Ok((era, op)) = requests.recv() {
                let reply = crate::runtime::runtime().block_on(op);
                // Sem quem ouça (o app fechando), o pedido já foi feito.
                let _ = answer.send_blocking((era, reply));
            }
        });
    if let Err(error) = spawned {
        log::error!("sem a thread dos downloads: {error}");
    }
    (ops, replies)
}

async fn load(library: LibraryHandle, root: PathBuf) -> Result<Loaded, LibraryError> {
    let store = DownloadStore::open(&library, &root).await?;
    Ok(Loaded {
        jobs: store.jobs().await?,
        kept: store.kept_collections().await?,
        paused: store.paused().await?,
        copies: store
            .list()
            .await?
            .into_iter()
            .filter_map(|entry| Some((entry.track_id.parse().ok()?, entry.quality)))
            .collect(),
        store,
    })
}

fn reply(apply: impl FnOnce(&mut Downloads, &mut Context<Downloads>) + Send + 'static) -> Reply {
    Box::new(apply)
}

/// Uma resposta que não muda nada na entidade.
fn nothing() -> Reply {
    reply(|_, _| {})
}

fn warn_on_error(result: Result<(), LibraryError>) {
    if let Err(error) = result {
        log::warn!("a biblioteca não gravou os downloads: {error}");
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_millis()).ok())
        .unwrap_or(0)
}

/// Quanto uma faixa costuma ocupar em cada qualidade.
fn song_estimate(quality: AudioQuality) -> u64 {
    let mib = match quality {
        AudioQuality::Low => 5,
        AudioQuality::High => 10,
        AudioQuality::Lossless => 35,
        AudioQuality::HiResLossless => 90,
    };
    mib << 20
}

pub(crate) fn format_bytes(bytes: u64) -> String {
    const GIB: u64 = 1 << 30;
    if bytes >= GIB {
        format!("{:.1} GB", bytes as f64 / GIB as f64)
    } else {
        format!("{} MB", bytes >> 20)
    }
}

/// Por que uma coleção não pôde ser lida, em palavras de aviso.
fn read_failure(error: Option<&ApiError>) -> &'static str {
    match error.map(job::job_error) {
        Some(JobError::SignedOut) => messages::READ_SIGNED_OUT.text(),
        Some(JobError::RateLimited) => messages::READ_RATE_LIMITED.text(),
        Some(JobError::Unavailable) => messages::READ_UNAVAILABLE.text(),
        _ => messages::READ_NETWORK.text(),
    }
}

fn play_context(collection: &CollectionRef) -> Option<PlayContext> {
    let id = &collection.id;
    Some(match collection.kind {
        CollectionKind::Album => PlayContext::Album(model::AlbumId(id.parse().ok()?)),
        CollectionKind::Playlist => PlayContext::Playlist(model::PlaylistId(id.clone())),
        CollectionKind::Mix => PlayContext::Mix(model::MixId(id.clone())),
        CollectionKind::Track => return None,
    })
}

/// O pedido veio da mão do usuário (faixa avulsa): a sincronização das
/// coleções mantidas nunca cria esse contexto — só `download_tracks`.
fn manual_job(job: &DownloadJob) -> bool {
    job.contexts
        .iter()
        .any(|slot| slot.collection.kind == CollectionKind::Track)
}

fn meta_of(track: &model::Track) -> DownloadMeta {
    let album = track.album.as_ref();
    DownloadMeta {
        title: track.title.clone(),
        artists: track
            .artists
            .iter()
            .map(|artist| artist.name.clone())
            .collect(),
        artist_ids: track
            .artists
            .iter()
            .map(|artist| artist.id.to_string())
            .collect(),
        album_id: album.map(|album| album.id.to_string()).unwrap_or_default(),
        album_title: album.map(|album| album.title.clone()).unwrap_or_default(),
        cover: album.and_then(|album| album.cover.as_ref().map(|cover| cover.0.clone())),
        duration_ms: u64::from(track.duration_secs) * 1000,
        explicit: track.explicit,
        ai: track.ai,
    }
}

impl Downloads {
    fn new(session: Entity<Session>, settings: Entity<Settings>, cx: &mut Context<Self>) -> Self {
        let library = shared_library::shared(cx);
        let mut subscriptions = vec![
            cx.observe(&session, |this, _, cx| {
                this.account_changed(cx);
                // A volta do offline libera a fila (o `pump` decide).
                this.pump(cx);
            }),
            // Mais (ou menos) downloads de cada vez vale na hora.
            cx.observe(&settings, |this, _, cx| this.pump(cx)),
        ];
        if let Some(library) = &library {
            subscriptions.push(cx.observe(library, |this, _, cx| this.account_changed(cx)));
        }
        let (ops, replies) = disk_thread();
        let _replies = cx.spawn(async move |this, cx| {
            while let Ok((era, reply)) = replies.recv().await {
                let alive = this.update(cx, |this, cx| {
                    this.pending_ops = this.pending_ops.saturating_sub(1);
                    if this.era == era {
                        reply(this, cx);
                        this.revision += 1;
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        });
        let mut this = Self {
            session,
            settings,
            library,
            account: None,
            era: 0,
            store: None,
            root: None,
            queue: Vec::new(),
            due: HashMap::new(),
            kept: Vec::new(),
            copies: HashMap::new(),
            running: HashMap::new(),
            attempts: 0,
            paused: None,
            cool: Duration::ZERO,
            cool_until: None,
            #[cfg(test)]
            warns_429: 0,
            to_read: VecDeque::new(),
            reading: None,
            done_run: 0,
            unavailable_run: 0,
            failed_run: 0,
            free_space: Arc::new(available_space),
            ops,
            pending_ops: 0,
            revision: 0,
            ticker: None,
            wake: None,
            sync_timer: None,
            _replies,
            _subscriptions: subscriptions,
        };
        this.account_changed(cx);
        this
    }

    // ------------------------------------------------------------ a conta --

    /// A sessão ou a biblioteca mudaram: larga a conta que saiu e abre a
    /// loja da que está dentro, quando o banco dela está aberto.
    fn account_changed(&mut self, cx: &mut Context<Self>) {
        let user = match self.session.read(cx).state() {
            AuthState::SignedIn { user, .. } => Some(user.id.0),
            _ => None,
        };
        if self.account.is_some() && self.account != user {
            self.stop(cx);
        }
        let (Some(user), None, Some(shared)) = (user, self.account, &self.library) else {
            return;
        };
        let shared = shared.read(cx);
        let Some(library) = shared
            .handle()
            .filter(|handle| handle.account_id() == user.to_string())
        else {
            return;
        };
        let Some(root) = shared.state_dir().map(|dir| dir.join(OFFLINE_DIR)) else {
            return;
        };
        self.account = Some(user);
        self.root = Some(root.clone());
        self.op(async move {
            let loaded = load(library, root).await;
            reply(move |this, cx| match loaded {
                Ok(loaded) => this.opened(loaded, cx),
                Err(error) => log::warn!("não foi possível abrir os downloads: {error}"),
            })
        });
    }

    /// Para tudo da conta: os trabalhos no ar são cancelados e nada dela
    /// fica na entidade.
    fn stop(&mut self, cx: &mut Context<Self>) {
        for running in self.running.values() {
            running.cancel.store(true, Ordering::SeqCst);
        }
        self.running.clear();
        self.era = self.era.wrapping_add(1);
        self.account = None;
        self.store = None;
        self.root = None;
        self.queue.clear();
        self.due.clear();
        self.kept.clear();
        self.copies.clear();
        self.paused = None;
        self.cool = Duration::ZERO;
        self.cool_until = None;
        self.to_read.clear();
        self.reading = None;
        self.done_run = 0;
        self.unavailable_run = 0;
        self.failed_run = 0;
        self.wake = None;
        self.sync_timer = None;
        self.ticker = None;
        self.revision += 1;
        cx.notify();
    }

    /// O app fechando (o reinício dos testes): para e deixa de observar.
    #[cfg(test)]
    pub(crate) fn shut_down(&mut self, cx: &mut Context<Self>) {
        self._subscriptions.clear();
        self.stop(cx);
    }

    fn opened(&mut self, loaded: Loaded, cx: &mut Context<Self>) {
        self.store = Some(loaded.store);
        self.queue = loaded.jobs;
        self.kept = loaded.kept;
        self.paused = loaded.paused;
        self.copies = loaded.copies.into_iter().collect();
        let now = cx.background_executor().now();
        let wall = now_ms();
        // O que estava no ar volta a esperar.
        for job in &mut self.queue {
            if job.state == JobState::Active {
                job.state = JobState::Waiting;
            }
            if let Ok(left) = u64::try_from(job.next_attempt_ms - wall) {
                self.due.insert(
                    job.track_id.clone(),
                    now + Duration::from_millis(left).min(COOL_LONGEST),
                );
            }
        }
        self.sync_timer = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(SYNC_EVERY).await;
                if this.update(cx, |this, cx| this.sync_kept(cx)).is_err() {
                    break;
                }
            }
        }));
        self.sync_kept(cx);
        self.pump(cx);
        cx.notify();
    }

    fn op(&mut self, future: impl Future<Output = Reply> + Send + 'static) {
        if self.ops.send((self.era, Box::pin(future))).is_ok() {
            self.pending_ops += 1;
        }
    }

    /// Um pedido à loja da conta, se ela está aberta.
    fn with_store<F>(&mut self, request: impl FnOnce(DownloadStore) -> F)
    where
        F: Future<Output = Reply> + Send + 'static,
    {
        if let Some(store) = self.store.clone() {
            self.op(request(store));
        }
    }

    // ------------------------------------------------------------ leitura --

    /// A fila, na ordem em que as faixas entraram.
    pub fn queue(&self) -> &[DownloadJob] {
        &self.queue
    }

    /// As coleções mantidas baixadas.
    #[cfg(test)]
    pub(crate) fn kept(&self) -> &[KeptCollection] {
        &self.kept
    }

    /// Por que a fila inteira está parada.
    pub fn paused(&self) -> Option<PauseReason> {
        self.paused
    }

    /// O recuo em curso, quando o TIDAL pediu calma.
    pub fn cooldown(&self) -> Option<Duration> {
        self.cool_until.map(|_| self.cool)
    }

    /// Avisos de 429 do episódio vigente (só em teste).
    #[cfg(test)]
    pub fn warns_429(&self) -> u64 {
        self.warns_429
    }

    /// Há uma cópia da faixa no disco (em qualquer qualidade).
    pub fn has_copy(&self, track: u64) -> bool {
        self.copies.contains_key(&track)
    }

    /// Muda quando o que está guardado pode ter mudado.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Quanto já chegou da tentativa no ar da faixa e o total, quando o
    /// TIDAL o disse.
    pub fn progress(&self, track: u64) -> Option<(u64, Option<u64>)> {
        self.running
            .values()
            .find(|running| running.track == track && !running.cancel.load(Ordering::SeqCst))
            .map(|running| running.progress.read())
    }

    /// O espaço livre no disco das faixas guardadas.
    pub fn free_space(&self) -> Option<u64> {
        self.free()
    }

    /// Lê o que a loja guarda; `None` sem loja aberta.
    pub fn stored(&self) -> Option<impl Future<Output = Option<Stored>> + Send + 'static> {
        let store = self.store.clone()?;
        let kept = self.kept.clone();
        Some(async move {
            let entries = store.list().await.ok()?;
            let mut held = Vec::with_capacity(kept.len());
            for kept in kept {
                let tracks = store.tracks_of(&kept.collection).await.ok()?;
                held.push((kept, tracks));
            }
            Some(Stored {
                entries,
                kept: held,
            })
        })
    }

    /// A faixa está guardada ou na fila (o menu oferece *Remove download*).
    pub fn requested(&self, track: u64) -> bool {
        let id = track.to_string();
        self.copies.contains_key(&track) || self.queue.iter().any(|job| job.track_id == id)
    }

    /// A coleção é mantida baixada.
    pub fn keeps(&self, collection: &CollectionRef) -> bool {
        self.kept.iter().any(|kept| kept.collection == *collection)
    }

    /// A coleção está pronta offline: mantida E sem pedido dela na fila
    /// (em fila, falho ou esperando conexão não limitada — nada pendente).
    /// Só ela vale para o chip "Offline" e o filtro da Coleção.
    pub fn offline_ready(&self, collection: &CollectionRef) -> bool {
        self.keeps(collection)
            && !self.queue.iter().any(|job| {
                job.contexts
                    .iter()
                    .any(|slot| slot.collection == *collection)
            })
    }

    #[cfg(test)]
    pub(crate) fn ready(&self) -> bool {
        self.store.is_some()
    }

    #[cfg(test)]
    pub(crate) fn downloaded(&self) -> Vec<u64> {
        self.copies.keys().copied().collect()
    }

    /// Marca faixas como baixadas sem rede (o chip "Offline" da Coleção lê
    /// por `has_copy`; o fluxo de baixar de verdade é o de `tests`).
    #[cfg(test)]
    pub(crate) fn seed_downloaded(&mut self, track_ids: &[u64], cx: &mut Context<Self>) {
        for id in track_ids {
            self.copies.insert(*id, AudioQuality::Lossless);
        }
        self.revision += 1;
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn quality_of(&self, track: u64) -> Option<AudioQuality> {
        self.copies.get(&track).copied()
    }

    /// Nada do que foi pedido ao disco está sem resposta.
    #[cfg(test)]
    pub(crate) fn saved(&self) -> bool {
        self.pending_ops == 0
    }

    /// Nenhuma tentativa no ar e nada a gravar.
    #[cfg(test)]
    pub(crate) fn quiet(&self) -> bool {
        self.running.is_empty() && self.saved()
    }

    /// Nada acontece mais sem um pedido novo (ou o relógio da
    /// sincronização).
    #[cfg(test)]
    pub(crate) fn idle(&self) -> bool {
        self.ready()
            && self.quiet()
            && self.reading.is_none()
            && self.to_read.is_empty()
            && (self.paused.is_some()
                || self.queue.iter().all(|job| job.state != JobState::Waiting))
    }

    #[cfg(test)]
    pub(crate) fn set_free_space(&mut self, free_space: FreeSpace) {
        self.free_space = free_space;
    }

    fn free(&self) -> Option<u64> {
        (self.free_space)(self.root.as_deref()?)
    }

    // ------------------------------------------------------------ pedidos --

    /// *Download* de faixas soltas.
    pub fn download_tracks(&mut self, tracks: Vec<model::Track>, cx: &mut Context<Self>) {
        if !self.accepting(cx) {
            return;
        }
        let settings = self.settings.read(cx);
        let content = ContentFilter::from_settings(settings);
        let wanted = settings.effective_download_quality();
        let mut changes = Changes::default();
        let mut index = self.index();
        let mut unavailable = 0;
        for track in &tracks {
            if !track.streamable || !content.allows(track) {
                unavailable += 1;
                continue;
            }
            let context = CollectionRef::new(CollectionKind::Track, track.id.to_string());
            let slot = CollectionSlot::new(context, 0);
            self.request(track, &slot, wanted, true, &mut index, &mut changes);
        }
        if changes.added > 0 {
            toast::info(messages::DOWNLOAD_STARTED.text(), cx);
        }
        if unavailable > 0 {
            toast::info(
                messages::SONGS_UNAVAILABLE.fill(&[("count", &unavailable)]),
                cx,
            );
        }
        self.record(changes);
        self.pump(cx);
        cx.notify();
    }

    /// *Download* de um álbum, playlist ou mix: passa a ser mantido, e as
    /// faixas entram na fila quando a lista inteira chega.
    pub fn download_collection(
        &mut self,
        collection: CollectionRef,
        title: String,
        cx: &mut Context<Self>,
    ) {
        if !self.accepting(cx) || self.keeps(&collection) || play_context(&collection).is_none() {
            return;
        }
        let kept = KeptCollection {
            collection: collection.clone(),
            title,
            synced_ms: 0,
        };
        self.kept.push(kept.clone());
        self.with_store(|store| async move {
            warn_on_error(store.save_kept_collection(kept).await);
            nothing()
        });
        // Na frente: foi pedida agora.
        self.to_read.push_front(collection);
        self.read_next(cx);
        cx.notify();
    }

    /// *Remove download* de faixas: saem da fila e do disco, mantidas por
    /// quem for.
    pub fn remove_tracks(&mut self, tracks: Vec<u64>, cx: &mut Context<Self>) {
        if !self.accepting(cx) {
            return;
        }
        let ids: Vec<String> = tracks.iter().map(u64::to_string).collect();
        let gone: HashSet<&String> = ids.iter().collect();
        self.drop_jobs(|job| gone.contains(&job.track_id));
        for track in &tracks {
            self.copies.remove(track);
        }
        self.with_store(|store| async move {
            warn_on_error(store.remove(ids).await);
            forget_copies(tracks)
        });
        toast::info(messages::DOWNLOAD_REMOVED.text(), cx);
        self.settle(cx);
        self.pump(cx);
        cx.notify();
    }

    /// *Remove download* de uma coleção: o que só ela mantinha sai.
    pub fn remove_collection(&mut self, collection: CollectionRef, cx: &mut Context<Self>) {
        if !self.accepting(cx) || !self.keeps(&collection) {
            return;
        }
        self.kept.retain(|kept| kept.collection != collection);
        self.to_read.retain(|queued| *queued != collection);
        let all: HashSet<String> = self.queue.iter().map(|job| job.track_id.clone()).collect();
        self.leave(&collection, &all);
        self.with_store(|store| async move {
            warn_on_error(store.forget_kept_collection(&collection).await);
            match store.release(&collection).await {
                Ok(gone) => forget_copies(parsed(&gone)),
                Err(error) => {
                    log::warn!("a coleção não foi solta: {error}");
                    nothing()
                }
            }
        });
        toast::info(messages::DOWNLOAD_REMOVED.text(), cx);
        self.settle(cx);
        self.pump(cx);
        cx.notify();
    }

    /// *Remove all downloads*: a fila, as coleções mantidas e todas as
    /// faixas guardadas saem.
    pub fn remove_all(&mut self, cx: &mut Context<Self>) {
        if !self.accepting(cx) {
            return;
        }
        self.drop_jobs(|_| true);
        self.kept.clear();
        self.to_read.clear();
        self.paused = None;
        self.cool = Duration::ZERO;
        self.cool_until = None;
        self.done_run = 0;
        self.unavailable_run = 0;
        self.failed_run = 0;
        // Na thread do disco, depois do que já ia ser guardado: a lista é a
        // do que estiver lá na vez deste pedido.
        self.with_store(|store| async move {
            warn_on_error(store.set_paused(None).await);
            match store.kept_collections().await {
                Ok(kept) => {
                    for kept in kept {
                        warn_on_error(store.forget_kept_collection(&kept.collection).await);
                    }
                }
                Err(error) => log::warn!("as coleções mantidas não foram lidas: {error}"),
            }
            let ids: Vec<String> = match store.list().await {
                Ok(entries) => entries.into_iter().map(|entry| entry.track_id).collect(),
                Err(error) => {
                    log::warn!("as faixas guardadas não foram lidas: {error}");
                    return nothing();
                }
            };
            let gone = parsed(&ids);
            match store.remove(ids).await {
                Ok(()) => forget_copies(gone),
                Err(error) => {
                    log::warn!("as faixas guardadas não saíram: {error}");
                    nothing()
                }
            }
        });
        toast::info(messages::DOWNLOAD_REMOVED.text(), cx);
        cx.notify();
    }

    /// Para uma faixa da fila; ela espera o *Resume*.
    pub fn pause(&mut self, track: u64, cx: &mut Context<Self>) {
        let id = track.to_string();
        let Some(job) = self.queue.iter_mut().find(|job| {
            job.track_id == id && matches!(job.state, JobState::Waiting | JobState::Active)
        }) else {
            return;
        };
        job.state = JobState::Paused;
        let job = job.clone();
        self.cancel_running(track);
        self.save(vec![job]);
        self.pump(cx);
        cx.notify();
    }

    /// Retoma uma faixa parada ou tenta de novo uma que falhou.
    pub fn resume(&mut self, track: u64, cx: &mut Context<Self>) {
        let id = track.to_string();
        self.wake_jobs(|job| job.track_id == id, cx);
    }

    /// Tira uma faixa da fila.
    pub fn cancel(&mut self, track: u64, cx: &mut Context<Self>) {
        let id = track.to_string();
        self.drop_jobs(|job| job.track_id == id);
        self.settle(cx);
        self.pump(cx);
        cx.notify();
    }

    /// Esvazia a fila. As coleções continuam mantidas: a sincronização
    /// delas volta a pedir o que falta.
    pub fn cancel_all(&mut self, cx: &mut Context<Self>) {
        if self.store.is_none() {
            return;
        }
        self.to_read.clear();
        self.drop_jobs(|_| true);
        self.settle(cx);
        cx.notify();
    }

    pub fn pause_all(&mut self, cx: &mut Context<Self>) {
        if self.store.is_some() {
            self.halt(PauseReason::User);
            cx.notify();
        }
    }

    pub fn resume_all(&mut self, cx: &mut Context<Self>) {
        if self.store.is_none() {
            return;
        }
        self.paused = None;
        self.with_store(|store| async move {
            warn_on_error(store.set_paused(None).await);
            nothing()
        });
        self.wake_jobs(|_| true, cx);
    }

    pub fn retry_failed(&mut self, cx: &mut Context<Self>) {
        self.wake_jobs(|job| job.state == JobState::Failed, cx);
    }

    /// A loja está aberta; senão avisa.
    fn accepting(&self, cx: &mut Context<Self>) -> bool {
        let open = self.store.is_some();
        if !open {
            toast::error(messages::DOWNLOADS_NOT_READY.text(), cx);
        }
        open
    }

    // ------------------------------------------------------------- a fila --

    /// Onde cada faixa está na fila.
    fn index(&self) -> HashMap<String, usize> {
        self.queue
            .iter()
            .enumerate()
            .map(|(at, job)| (job.track_id.clone(), at))
            .collect()
    }

    /// Pede a faixa para o `slot` (a coleção e a posição dela na lista; 0 =
    /// primeira, a ordem que uma retomada sem rede toca). `asked` é um clique
    /// do usuário: ele quer a qualidade escolhida e tenta de novo o que
    /// parou; a sincronização só busca o que falta (ou o que é com perdas
    /// num pedido sem perdas).
    fn request(
        &mut self,
        track: &model::Track,
        slot: &CollectionSlot,
        wanted: AudioQuality,
        asked: bool,
        index: &mut HashMap<String, usize>,
        changes: &mut Changes,
    ) {
        let id = track.id.to_string();
        let slot = slot.clone();
        let satisfied = self
            .copies
            .get(&track.id.0)
            .is_some_and(|have| *have >= wanted || (!asked && *have >= AudioQuality::Lossless));
        if satisfied {
            changes.keep.push((id, slot));
            return;
        }
        // A cópia que já há fica também para quem pede agora.
        if self.copies.contains_key(&track.id.0) {
            changes.keep.push((id.clone(), slot.clone()));
        }
        match index.get(&id) {
            Some(&at) => {
                let job = &mut self.queue[at];
                match job
                    .contexts
                    .iter_mut()
                    .find(|held| held.collection == slot.collection)
                {
                    Some(existing) => {
                        // A lista mudou desde o pedido: a posição acompanha.
                        if existing.position != slot.position {
                            existing.position = slot.position;
                            changes.jobs.insert(id.clone());
                        }
                    }
                    None => {
                        job.contexts.push(slot);
                        changes.jobs.insert(id.clone());
                    }
                }
                if asked && matches!(job.state, JobState::Paused | JobState::Failed) {
                    job.state = JobState::Waiting;
                    job.quality = wanted;
                    job.attempts = 0;
                    job.error = None;
                    job.next_attempt_ms = 0;
                    self.due.remove(&id);
                    changes.jobs.insert(id);
                }
            }
            None => {
                index.insert(id.clone(), self.queue.len());
                self.queue.push(DownloadJob {
                    track_id: id.clone(),
                    quality: wanted,
                    contexts: vec![slot],
                    state: JobState::Waiting,
                    attempts: 0,
                    error: None,
                    next_attempt_ms: 0,
                    meta: meta_of(track),
                });
                changes.jobs.insert(id);
                changes.added += 1;
            }
        }
    }

    /// Grava o que os pedidos mudaram.
    fn record(&mut self, changes: Changes) {
        let jobs: Vec<DownloadJob> = self
            .queue
            .iter()
            .filter(|job| changes.jobs.contains(&job.track_id))
            .cloned()
            .collect();
        if !jobs.is_empty() {
            self.save(jobs);
        }
        self.keep(changes.keep);
    }

    fn save(&mut self, jobs: Vec<DownloadJob>) {
        self.with_store(|store| async move {
            warn_on_error(store.save_jobs(jobs).await);
            nothing()
        });
    }

    fn save_one(&mut self, track: &str) {
        if let Some(job) = self.queue.iter().find(|job| job.track_id == track) {
            let job = job.clone();
            self.save(vec![job]);
        }
    }

    /// Anota as coleções que também mantêm faixas já guardadas (com a posição
    /// de cada uma na lista dela).
    fn keep(&mut self, keep: Vec<(String, CollectionSlot)>) {
        if keep.is_empty() {
            return;
        }
        self.with_store(|store| async move {
            for (track, slot) in keep {
                if let Err(error) = store.keep(&track, &slot.collection, slot.position).await {
                    log::warn!("a coleção não foi anotada na faixa: {error}");
                }
            }
            nothing()
        });
    }

    fn cancel_running(&mut self, track: u64) {
        for running in self.running.values() {
            if running.track == track {
                running.cancel.store(true, Ordering::SeqCst);
            }
        }
    }

    /// Tira trabalhos da fila, parando os que estão no ar.
    fn drop_jobs(&mut self, mut leaving: impl FnMut(&DownloadJob) -> bool) {
        let mut gone = Vec::new();
        self.queue.retain(|job| {
            let leaves = leaving(job);
            if leaves {
                gone.push(job.track_id.clone());
            }
            !leaves
        });
        if gone.is_empty() {
            return;
        }
        for id in &gone {
            self.due.remove(id);
            if let Ok(track) = id.parse() {
                self.cancel_running(track);
            }
        }
        self.with_store(|store| async move {
            warn_on_error(store.remove_jobs(gone).await);
            nothing()
        });
    }

    /// A coleção deixa de pedir estas faixas na fila; as que ninguém mais
    /// pede saem.
    fn leave(&mut self, collection: &CollectionRef, tracks: &HashSet<String>) {
        let mut changed = Vec::new();
        let mut orphaned = HashSet::new();
        for job in &mut self.queue {
            if !tracks.contains(&job.track_id)
                || !job
                    .contexts
                    .iter()
                    .any(|slot| slot.collection == *collection)
            {
                continue;
            }
            job.contexts.retain(|slot| slot.collection != *collection);
            if job.contexts.is_empty() {
                orphaned.insert(job.track_id.clone());
            } else {
                changed.push(job.clone());
            }
        }
        if !changed.is_empty() {
            self.save(changed);
        }
        self.drop_jobs(|job| orphaned.contains(&job.track_id));
    }

    /// Para a fila inteira: o que ia no ar volta a esperar.
    fn halt(&mut self, reason: PauseReason) {
        for running in self.running.values() {
            running.cancel.store(true, Ordering::SeqCst);
        }
        let mut stopped = Vec::new();
        for job in &mut self.queue {
            if job.state == JobState::Active {
                job.state = JobState::Waiting;
                stopped.push(job.clone());
            }
        }
        if !stopped.is_empty() {
            self.save(stopped);
        }
        self.paused = Some(reason);
        self.with_store(|store| async move {
            warn_on_error(store.set_paused(Some(reason)).await);
            nothing()
        });
    }

    fn disk_full(&mut self, cx: &mut Context<Self>) {
        let told = self.paused == Some(PauseReason::DiskFull);
        self.halt(PauseReason::DiskFull);
        if !told {
            toast::error(messages::DISK_FULL_HELP.text(), cx);
        }
    }

    /// Põe de volta a esperar os trabalhos parados ou falhos escolhidos.
    fn wake_jobs(&mut self, chosen: impl Fn(&DownloadJob) -> bool, cx: &mut Context<Self>) {
        let mut woken = Vec::new();
        for job in &mut self.queue {
            if matches!(job.state, JobState::Active) || !chosen(job) {
                continue;
            }
            job.state = JobState::Waiting;
            job.attempts = 0;
            job.error = None;
            job.next_attempt_ms = 0;
            self.due.remove(&job.track_id);
            woken.push(job.clone());
        }
        if !woken.is_empty() {
            self.save(woken);
        }
        self.cool_until = None;
        self.pump(cx);
        cx.notify();
    }

    /// Começa os trabalhos em espera, até o número permitido de cada vez, e
    /// marca o despertar dos que esperam o relógio.
    fn pump(&mut self, cx: &mut Context<Self>) {
        self.wake = None;
        // Sem rede não parte nada: a fila espera a volta (a guarda da API
        // recusaria de todo jeito, e o recuo não precisa crescer à toa).
        if self.store.is_none() || self.paused.is_some() || self.session.read(cx).is_offline() {
            return;
        }
        let now = cx.background_executor().now();
        if let Some(until) = self.cool_until {
            if now < until {
                self.wake_in(until - now, cx);
                return;
            }
            self.cool_until = None;
        }
        let settings = self.settings.read(cx);
        let limit = settings.downloads_at_once();
        // (limitada) Na conexão limitada o fundo espera: só o pedido da
        // mão do usuário parte — a sincronização das coleções não.
        let metered = settings.download_metered;
        let mut active = self
            .queue
            .iter()
            .filter(|job| job.state == JobState::Active)
            .count();
        while active < limit {
            let due = &self.due;
            let Some(at) = self.queue.iter().position(|job| {
                job.state == JobState::Waiting
                    && (!metered || manual_job(job))
                    && due.get(&job.track_id).is_none_or(|due| *due <= now)
            }) else {
                break;
            };
            if self.free().is_some_and(|free| free < RESERVE) {
                self.disk_full(cx);
                return;
            }
            if !self.start(at, cx) {
                break;
            }
            active += 1;
        }
        let next = self
            .queue
            .iter()
            .filter(|job| job.state == JobState::Waiting)
            .filter_map(|job| self.due.get(&job.track_id))
            .filter(|due| **due > now)
            .min()
            .copied();
        if let Some(next) = next {
            self.wake_in(next - now, cx);
        }
    }

    fn wake_in(&mut self, wait: Duration, cx: &mut Context<Self>) {
        self.wake = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| {
                this.pump(cx);
                cx.notify();
            });
        }));
    }

    /// Manda ao ar o trabalho da posição `at`. `false` se nada pôde partir.
    fn start(&mut self, at: usize, cx: &mut Context<Self>) -> bool {
        let (Some(api), Some(store)) = (self.session.read(cx).api(), self.store.clone()) else {
            return false;
        };
        let job = &self.queue[at];
        let (id, wanted) = (job.track_id.clone(), job.quality);
        let Ok(track) = id.parse::<u64>() else {
            self.drop_jobs(|job| job.track_id == id);
            return false;
        };
        self.attempts += 1;
        let attempt = self.attempts;
        // Um arquivo por tentativa: a parada nunca mexe no da seguinte.
        let tag = format!("{:x}-{attempt}", now_ms());
        let staging = match store.staging(&id, &tag) {
            Ok(staging) => staging,
            Err(error) => {
                log::warn!("não foi possível criar o arquivo do download: {error}");
                if error.kind() == std::io::ErrorKind::StorageFull {
                    self.disk_full(cx);
                } else {
                    self.queue[at].state = JobState::Active;
                    self.failed(&id, JobError::Network, None, cx);
                }
                return false;
            }
        };
        self.queue[at].state = JobState::Active;
        self.save_one(&id);
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(job::Progress::default());
        self.running.insert(
            attempt,
            Running {
                track,
                cancel: cancel.clone(),
                progress: progress.clone(),
            },
        );
        self.watch_progress(cx);
        let run = crate::runtime::spawn(job::run(job::Job {
            api,
            track,
            wanted,
            have: self.copies.get(&track).copied(),
            staging,
            cancel,
            progress,
        }));
        let era = self.era;
        cx.spawn(async move |this, cx| {
            let outcome = run.await.unwrap_or(job::Outcome::Failed {
                error: JobError::Network,
                retry_after: None,
            });
            let mut outcome = Some(outcome);
            let _ = this.update(cx, |this, cx| {
                if this.era == era
                    && let Some(outcome) = outcome.take()
                {
                    this.answered(attempt, outcome, cx);
                    cx.notify();
                }
            });
            // De outra conta (ou sem entidade): nada fica.
            if let Some(outcome) = outcome {
                outcome.discard();
            }
        })
        .detach();
        true
    }

    /// Enquanto há download no ar, avisa a cada passo em que chegou algo.
    fn watch_progress(&mut self, cx: &mut Context<Self>) {
        if self.ticker.is_some() {
            return;
        }
        self.ticker = Some(cx.spawn(async move |this, cx| {
            let mut seen = 0;
            loop {
                cx.background_executor().timer(PROGRESS_EVERY).await;
                let going = this.update(cx, |this, cx| {
                    let arrived: u64 = this
                        .running
                        .values()
                        .map(|running| running.progress.read().0)
                        .sum();
                    if arrived != seen {
                        seen = arrived;
                        cx.notify();
                    }
                    if this.running.is_empty() {
                        this.ticker = None;
                    }
                    !this.running.is_empty()
                });
                if !matches!(going, Ok(true)) {
                    break;
                }
            }
        }));
    }

    /// A resposta de uma tentativa. A de uma parada não muda nada.
    fn answered(&mut self, attempt: u64, outcome: job::Outcome, cx: &mut Context<Self>) {
        let Some(running) = self.running.remove(&attempt) else {
            outcome.discard();
            return;
        };
        if running.cancel.load(Ordering::SeqCst) {
            outcome.discard();
            return;
        }
        let id = running.track.to_string();
        match outcome {
            job::Outcome::Ready(fetched) => self.commit(&id, fetched),
            job::Outcome::Covered => self.finished(&id, cx),
            job::Outcome::Failed { error, retry_after } => self.failed(&id, error, retry_after, cx),
            // Só uma parada cancela, e ela saiu acima.
            job::Outcome::Cancelled => self.failed(&id, JobError::Network, None, cx),
        }
        self.pump(cx);
    }

    /// Guarda o arquivo pronto, sem nunca trocar uma cópia igual ou melhor.
    fn commit(&mut self, id: &str, fetched: job::Fetched) {
        let Some(job) = self.queue.iter().find(|job| job.track_id == id) else {
            let _ = std::fs::remove_file(fetched.file);
            return;
        };
        let new = NewDownload {
            track_id: job.track_id.clone(),
            container: fetched.container,
            codec: fetched.codec,
            quality: fetched.quality,
            meta: job.meta.clone(),
            contexts: job.contexts.clone(),
        };
        let file = fetched.file;
        self.with_store(|store| async move {
            let id = new.track_id.clone();
            let kept = keep_best(&store, &file, new).await;
            let _ = std::fs::remove_file(&file);
            reply(move |this, cx| {
                match kept {
                    Ok(quality) => {
                        if let Ok(track) = id.parse() {
                            this.copies.insert(track, quality);
                        }
                        this.finished(&id, cx);
                    }
                    Err(error) => {
                        log::warn!("a faixa {id} não foi guardada: {error}");
                        this.failed(&id, JobError::Network, None, cx);
                    }
                }
                this.pump(cx);
            })
        });
    }

    /// A faixa está guardada: sai da fila.
    fn finished(&mut self, id: &str, cx: &mut Context<Self>) {
        // TIDAL deixou passar: o próximo recuo começa menor.
        self.cool /= 2;
        let Some(at) = self.queue.iter().position(|job| job.track_id == id) else {
            return;
        };
        let job = self.queue.remove(at);
        self.due.remove(id);
        // Uma tentativa nova da mesma faixa não tem mais o que fazer.
        if let Ok(track) = id.parse() {
            self.cancel_running(track);
        }
        // As coleções que a pediram enquanto ela era guardada também ficam.
        self.keep(
            job.contexts
                .into_iter()
                .map(|context| (job.track_id.clone(), context))
                .collect(),
        );
        let gone = vec![job.track_id];
        self.with_store(|store| async move {
            warn_on_error(store.remove_jobs(gone).await);
            nothing()
        });
        self.done_run += 1;
        self.settle(cx);
    }

    /// O que fazer com uma tentativa que falhou. `retry_after` é o recuo
    /// que o servidor pediu (`None` é a escada fixa).
    fn failed(
        &mut self,
        id: &str,
        error: JobError,
        retry_after: Option<Duration>,
        cx: &mut Context<Self>,
    ) {
        let now = cx.background_executor().now();
        let Some(job) = self
            .queue
            .iter_mut()
            .find(|job| job.track_id == id && job.state == JobState::Active)
        else {
            return;
        };
        job.error = Some(error);
        job.next_attempt_ms = 0;
        let mut wait = None;
        match error {
            JobError::DiskFull => job.state = JobState::Waiting,
            JobError::RateLimited => {
                job.state = JobState::Waiting;
                // Um aviso por episódio de 429 (o zero do sucesso marca o
                // fim dele): repetir o aviso a cada tentativa é a
                // enxurrada de 429 repetidos.
                if self.cool.is_zero() {
                    log::warn!("o TIDAL está limitando as requisições; downloads em espera");
                    #[cfg(test)]
                    {
                        self.warns_429 += 1;
                    }
                }
                match retry_after {
                    // O pedido do servidor nunca encolhe o recuo vigente
                    // e tem piso: sem escala, o retry imediato repete a
                    // cada segundo para sempre.
                    Some(asked) => {
                        let piso = asked.max(COOL_FIRST);
                        let dobrado = if self.cool.is_zero() {
                            piso
                        } else {
                            piso.max(self.cool.saturating_mul(2))
                        };
                        self.cool = dobrado.min(COOL_LONGEST);
                        let vigente = self
                            .cool_until
                            .map(|ate| ate.saturating_duration_since(now));
                        self.cool_until = Some(now + vigente.unwrap_or_default().max(self.cool));
                        wait = Some(self.cool);
                    }
                    None => {
                        self.cool =
                            (self.cool.max(COOL_FIRST / 2) * 2).clamp(COOL_FIRST, COOL_LONGEST);
                        let vigente = self
                            .cool_until
                            .map(|ate| ate.saturating_duration_since(now));
                        self.cool_until = Some(now + vigente.unwrap_or_default().max(self.cool));
                        wait = Some(self.cool);
                    }
                }
            }
            JobError::Network | JobError::Expired if job.attempts < AUTO_RETRIES => {
                job.state = JobState::Waiting;
                job.attempts += 1;
                wait = Some(RETRY_STEP * job.attempts);
            }
            JobError::Unavailable | JobError::Protected => {
                job.state = JobState::Failed;
                self.unavailable_run += 1;
            }
            JobError::Network | JobError::Expired | JobError::SignedOut | JobError::Lossy => {
                job.state = JobState::Failed;
                self.failed_run += 1;
                // Um aviso por leva de falhas, não um por faixa.
                if self.failed_run == 1 {
                    toast::error(messages::DOWNLOAD_FAILED.text(), cx);
                }
            }
        }
        if let Some(wait) = wait {
            job.next_attempt_ms = now_ms() + wait.as_millis() as i64;
            self.due.insert(job.track_id.clone(), now + wait);
        }
        self.save_one(id);
        if error == JobError::DiskFull {
            self.disk_full(cx);
        }
        self.settle(cx);
    }

    /// Quando nada mais está para baixar, conta o que houve.
    fn settle(&mut self, cx: &mut Context<Self>) {
        if self
            .queue
            .iter()
            .any(|job| matches!(job.state, JobState::Waiting | JobState::Active))
        {
            return;
        }
        let done = std::mem::take(&mut self.done_run);
        let unavailable = std::mem::take(&mut self.unavailable_run);
        self.failed_run = 0;
        if unavailable > 0 {
            toast::info(
                messages::SONGS_UNAVAILABLE.fill(&[("count", &unavailable)]),
                cx,
            );
        }
        if done > 0 {
            toast::info(messages::DOWNLOAD_DONE.text(), cx);
        }
    }

    // ------------------------------------------------- coleções mantidas --

    /// Compara as coleções mantidas com o TIDAL, uma de cada vez. Um álbum
    /// não muda: só é relido enquanto falta faixa dele.
    pub fn sync_kept(&mut self, cx: &mut Context<Self>) {
        if self.store.is_none()
            || self.reading.is_some()
            || !self.to_read.is_empty()
            || self.session.read(cx).is_offline()
        {
            return;
        }
        let changing: Vec<CollectionRef> = self
            .kept
            .iter()
            .filter(|kept| {
                kept.collection.kind != CollectionKind::Album
                    || kept.synced_ms == 0
                    || self.queue.iter().any(|job| {
                        job.contexts
                            .iter()
                            .any(|slot| slot.collection == kept.collection)
                    })
            })
            .map(|kept| kept.collection.clone())
            .collect();
        self.to_read.extend(changing);
        self.read_next(cx);
    }

    /// Lê a próxima coleção à espera (todas as páginas).
    fn read_next(&mut self, cx: &mut Context<Self>) {
        if self.reading.is_some() {
            return;
        }
        let Some(api) = self.session.read(cx).api() else {
            self.to_read.clear();
            return;
        };
        let Some((collection, context)) =
            std::iter::from_fn(|| self.to_read.pop_front()).find_map(|collection| {
                let context = play_context(&collection)?;
                Some((collection, context))
            })
        else {
            return;
        };
        self.reading = Some(collection.clone());
        let read = crate::runtime::spawn(async move {
            tokio::time::timeout(READ_GIVE_UP, fetch_whole(&api, &context)).await
        });
        let era = self.era;
        cx.spawn(async move |this, cx| {
            let answer = match read.await {
                Ok(Ok(Ok(tracks))) => Ok(tracks),
                Ok(Ok(Err(error))) => {
                    log::warn!("uma coleção mantida não foi lida: {error}");
                    Err(Some(error))
                }
                _ => Err(None),
            };
            let _ = this.update(cx, |this, cx| {
                if this.era != era {
                    return;
                }
                // O que a coleção mantém no disco decide o que saiu.
                this.with_store(|store| async move {
                    let held = store.tracks_of(&collection).await;
                    reply(move |this, cx| {
                        match held {
                            Ok(held) => this.apply_read(collection, answer, held, cx),
                            Err(error) => log::warn!("a coleção não foi conferida: {error}"),
                        }
                        this.reading = None;
                        this.read_next(cx);
                    })
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_read(
        &mut self,
        collection: CollectionRef,
        answer: Result<Vec<model::Track>, Option<ApiError>>,
        held: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(kept) = self
            .kept
            .iter()
            .find(|kept| kept.collection == collection)
            .cloned()
        else {
            return;
        };
        let mut held: HashSet<String> = held.into_iter().collect();
        held.extend(
            self.queue
                .iter()
                .filter(|job| {
                    job.contexts
                        .iter()
                        .any(|slot| slot.collection == collection)
                })
                .map(|job| job.track_id.clone()),
        );
        let fresh = kept.synced_ms == 0 && held.is_empty();
        let tracks = match answer {
            Ok(tracks) => tracks,
            Err(error) => {
                if fresh {
                    // Sem casca vazia: ela impediria pedir de novo.
                    self.forget(&collection);
                    toast::error(
                        messages::COULDNT_DOWNLOAD.fill(&[
                            ("name", &kept.title),
                            ("reason", &read_failure(error.as_ref())),
                        ]),
                        cx,
                    );
                }
                return;
            }
        };
        if tracks.is_empty() && !held.is_empty() {
            // Mais provável um tropeço do que a lista esvaziada.
            log::warn!("uma coleção mantida veio vazia; nada foi solto");
            return;
        }
        let members: HashSet<String> = tracks.iter().map(|track| track.id.to_string()).collect();
        let gone: HashSet<String> = held.difference(&members).cloned().collect();
        if !gone.is_empty() {
            self.leave(&collection, &gone);
            let (from, ids) = (collection.clone(), gone.into_iter().collect());
            self.with_store(|store| async move {
                match store.release_tracks(&from, ids).await {
                    Ok(gone) => forget_copies(parsed(&gone)),
                    Err(error) => {
                        log::warn!("faixas da coleção não foram soltas: {error}");
                        nothing()
                    }
                }
            });
        }
        let settings = self.settings.read(cx);
        let content = ContentFilter::from_settings(settings);
        let wanted = settings.effective_download_quality();
        let mut seen = HashSet::new();
        let playable: Vec<model::Track> = tracks
            .into_iter()
            .filter(|track| track.streamable && content.allows(track) && seen.insert(track.id.0))
            .collect();
        let mut index = self.index();
        let missing = playable
            .iter()
            .filter(|track| {
                !self.copies.contains_key(&track.id.0) && !index.contains_key(&track.id.to_string())
            })
            .count() as u64;
        let needed = missing.saturating_mul(song_estimate(wanted));
        let free = self.free();
        if missing > 0 && free.is_some_and(|free| needed.saturating_add(RESERVE) > free) {
            toast::error(
                messages::NOT_ENOUGH_SPACE.fill(&[
                    ("name", &kept.title),
                    ("needed", &format_bytes(needed)),
                    ("free", &format_bytes(free.unwrap_or_default())),
                ]),
                cx,
            );
            if fresh {
                self.forget(&collection);
            }
            return;
        }
        // (limitada) Na conexão limitada o fundo não pede faixa nova: a
        // leitura confere as saídas, mas nada entra na fila — o pedido da
        // mão do usuário (`download_tracks`) segue valendo.
        let metered = self.settings.read(cx).download_metered;
        let mut changes = Changes::default();
        if !metered {
            for (position, track) in playable.iter().enumerate() {
                let slot = CollectionSlot::new(collection.clone(), position as i64);
                self.request(track, &slot, wanted, false, &mut index, &mut changes);
            }
        }
        if kept.synced_ms == 0 && changes.added > 0 {
            toast::info(messages::DOWNLOAD_STARTED.text(), cx);
        }
        self.record(changes);
        if metered {
            // Sem marcar a leitura: a próxima sincronização tenta de novo
            // (a volta ao ilimitado recupera sem reiniciar).
            self.settle(cx);
            self.pump(cx);
            return;
        }
        let synced = KeptCollection {
            synced_ms: now_ms(),
            ..kept
        };
        if let Some(kept) = self
            .kept
            .iter_mut()
            .find(|kept| kept.collection == collection)
        {
            *kept = synced.clone();
        }
        self.with_store(|store| async move {
            warn_on_error(store.save_kept_collection(synced).await);
            nothing()
        });
        self.settle(cx);
        self.pump(cx);
    }

    fn forget(&mut self, collection: &CollectionRef) {
        self.kept.retain(|kept| kept.collection != *collection);
        let collection = collection.clone();
        self.with_store(|store| async move {
            warn_on_error(store.forget_kept_collection(&collection).await);
            nothing()
        });
    }
}

/// Guarda o arquivo, a menos que já haja uma cópia igual ou melhor (que
/// então fica, para as coleções de quem pediu). Devolve a qualidade que
/// ficou.
async fn keep_best(
    store: &DownloadStore,
    file: &Path,
    new: NewDownload,
) -> Result<AudioQuality, LibraryError> {
    if let Some(best) = store.best_for(&new.track_id, new.quality).await? {
        return Ok(best.quality);
    }
    Ok(store.adopt(file, new).await?.quality)
}

fn parsed(ids: &[String]) -> Vec<u64> {
    ids.iter().filter_map(|id| id.parse().ok()).collect()
}

/// As faixas saíram do disco.
fn forget_copies(tracks: Vec<u64>) -> Reply {
    reply(move |this, _| {
        for track in tracks {
            this.copies.remove(&track);
        }
    })
}
