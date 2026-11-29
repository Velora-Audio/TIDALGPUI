//! Os uploads da conta: a fila de envio e os lançamentos já no TIDAL, uma
//! entidade só ([`shared`]).
//!
//! **Fila**: um arquivo é um trabalho, que vira um single próprio. Um de
//! cada vez, na ordem de entrada. Pausar, cancelar, ficar sem rede e sair da
//! conta param o envio; o que falha espera um *Retry*. Tudo é gravado na
//! biblioteca da conta e volta num reinício, retomando de onde o TIDAL
//! parou sem criar nada duas vezes ([`job`]). O envio é um `PUT` só:
//! retomar manda o arquivo desde o começo.
//!
//! **Cancelar** tira o trabalho da vista na hora; o que ele já criou no
//! TIDAL é apagado em seguida, e a linha só sai do banco quando isso dá
//! certo (sem rede, fica para quando ela voltar).
//!
//! **Histórico**: os lançamentos do TIDAL. Um trabalho concluído fica na
//! fila gravada até o TIDAL listá-lo.
//!
//! **Uma conta por vez**: a resposta atrasada de outra era é descartada.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use desktop_platform::paths::AppDirs;
use gpui_kit::{App, AppContext, Context, Entity, Global, Subscription, Task};
use tidalgpui_library::{
    LibraryError, NewUpload, UploadFault, UploadJob, UploadState, UploadStore,
};
use tidalgpui_tidal::error::ApiError;
use tidalgpui_tidal::upload::{UploadRelease, upload_content_type};
use tokio::sync::watch;

use crate::error_text::api_error_text;
use crate::messages;
use crate::session::{AuthState, Session};
use crate::shared_library::{self, SharedLibrary};
use crate::shell::toast;

mod job;

/// O máximo de páginas de lançamentos lidas.
const PAGE_CAP: usize = 50;
/// O tamanho máximo do título de uma faixa no TIDAL.
const TITLE_LIMIT: usize = 255;

/// Em que pé está um trabalho, para a tela.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UploadStatus {
    Waiting,
    /// Conferindo o arquivo e avisando o TIDAL.
    Preparing,
    /// Mandando: quanto foi.
    Uploading(u8),
    Paused,
    Failed(Option<UploadFault>),
    Done,
}

/// O trabalho no ar.
struct Running {
    id: i64,
    stop: watch::Sender<bool>,
    percent: Option<u8>,
}

struct Shared(Entity<Uploads>);

impl Global for Shared {}

pub struct Uploads {
    session: Entity<Session>,
    library: Option<Entity<SharedLibrary>>,
    /// A conta cuja fila está aberta (ou abrindo).
    account: Option<u64>,
    /// Cada troca de conta é outra era: respostas de outra são descartadas.
    era: u64,
    store: Option<UploadStore>,
    jobs: Vec<UploadJob>,
    running: Option<Running>,
    /// Os cancelados cuja limpeza está no ar.
    cleaning: HashSet<i64>,
    /// Os arquivos que estão entrando no banco.
    adding: HashSet<String>,
    online: bool,
    visiting: bool,
    /// Os lançamentos do TIDAL; `None` enquanto não vieram.
    releases: Option<Vec<UploadRelease>>,
    failure: Option<String>,
    /// A leitura dos lançamentos que vale (as anteriores são descartadas).
    read: u64,
    /// Os diretórios do próprio app: nada daqui entra na fila (cópias
    /// baixadas e cache, mesmo com nome trocado).
    dirs: Option<AppDirs>,
    _subscriptions: Vec<Subscription>,
}

/// Cria os uploads da sessão e os publica para [`shared`]. Vem depois do
/// [`shared_library::install`].
pub fn install(session: Entity<Session>, cx: &mut App) -> Entity<Uploads> {
    let uploads = cx.new(|cx| Uploads::new(session, cx));
    cx.set_global(Shared(uploads.clone()));
    uploads
}

/// Os uploads publicados; `None` se nenhum foi instalado.
pub fn shared(cx: &App) -> Option<Entity<Uploads>> {
    cx.try_global::<Shared>().map(|shared| shared.0.clone())
}

/// O título de uma faixa pelo arquivo: o nome sem a extensão.
fn title_of(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().trim().to_string())
        .filter(|stem| !stem.is_empty())
        .unwrap_or_else(|| messages::UPLOAD_UNTITLED.text().into())
        .chars()
        .take(TITLE_LIMIT)
        .collect()
}

/// Um arquivo é aceito quando o TIDAL tem o formato e ele NÃO mora
/// nos diretórios de dados/cache do app. A checagem é pelo DIRETÓRIO
/// (canônico, sem `..`), não pela extensão: um `<sha>.bin` baixado e
/// renomeado para `.flac` continua recusado.
fn acceptable_upload(path: &Path, dirs: Option<&AppDirs>) -> bool {
    if upload_content_type(path).is_err() {
        return false;
    }
    let Some(dirs) = dirs else {
        return true;
    };
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    let absolute = normalize_path(&absolute.canonicalize().unwrap_or(absolute));
    [&dirs.state, &dirs.cache].iter().all(|root| {
        let root = normalize_path(&root.canonicalize().unwrap_or_else(|_| (*root).clone()));
        !absolute.starts_with(root)
    })
}

/// `..` e `.` resolvidos sem tocar no disco (para caminhos que ainda não
/// existem); `canonicalize` resolve symlinks quando o arquivo existe.
fn normalize_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

impl Uploads {
    fn new(session: Entity<Session>, cx: &mut Context<Self>) -> Self {
        let library = shared_library::shared(cx);
        let mut subscriptions = vec![cx.observe(&session, |this, _, cx| this.sync(cx))];
        if let Some(library) = &library {
            subscriptions.push(cx.observe(library, |this, _, cx| this.sync(cx)));
        }
        let mut this = Self {
            session,
            library,
            account: None,
            era: 0,
            store: None,
            jobs: Vec::new(),
            running: None,
            cleaning: HashSet::new(),
            adding: HashSet::new(),
            online: false,
            visiting: false,
            releases: None,
            failure: None,
            read: 0,
            dirs: AppDirs::for_app("com", "tidalgpui", "TidalGPUI"),
            _subscriptions: subscriptions,
        };
        this.sync(cx);
        this
    }

    // ------------------------------------------------------------ leituras --

    /// A fila da conta está aberta.
    pub fn ready(&self) -> bool {
        self.store.is_some()
    }

    /// Os trabalhos que se mostram (os cancelados não), na ordem de entrada.
    pub fn jobs(&self) -> impl Iterator<Item = &UploadJob> {
        self.jobs
            .iter()
            .filter(|job| job.state != UploadState::Cancelled)
    }

    pub fn status(&self, job: &UploadJob) -> UploadStatus {
        match job.state {
            UploadState::Waiting => match &self.running {
                Some(running) if running.id == job.id && !*running.stop.borrow() => running
                    .percent
                    .map_or(UploadStatus::Preparing, UploadStatus::Uploading),
                _ => UploadStatus::Waiting,
            },
            UploadState::Paused => UploadStatus::Paused,
            UploadState::Failed => UploadStatus::Failed(job.fault),
            UploadState::Done | UploadState::Cancelled => UploadStatus::Done,
        }
    }

    /// Os lançamentos da conta no TIDAL, menos os de trabalhos cancelados.
    pub fn releases(&self) -> Option<Vec<UploadRelease>> {
        let releases = self.releases.as_ref()?;
        Some(
            releases
                .iter()
                .filter(|release| {
                    !self.jobs.iter().any(|job| {
                        job.state == UploadState::Cancelled
                            && job.remote.release_id.as_ref() == Some(&release.id)
                    })
                })
                .cloned()
                .collect(),
        )
    }

    /// Por que os lançamentos não vieram.
    pub fn failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    // ------------------------------------------------------------- pedidos --

    /// Põe os arquivos na fila. Formato que o TIDAL não aceita é avisado; um
    /// arquivo que já está na fila não entra de novo.
    pub fn add_files(&mut self, files: Vec<PathBuf>, cx: &mut Context<Self>) {
        let Some(store) = self.store.clone() else {
            return;
        };
        let mut new = Vec::new();
        let mut refused = false;
        for file in files {
            // O banco guarda o caminho como texto.
            let Some(path) = file
                .to_str()
                .filter(|_| acceptable_upload(&file, self.dirs.as_ref()))
                .map(str::to_string)
            else {
                refused = true;
                continue;
            };
            let queued = self.jobs.iter().any(|job| {
                job.path == path && !matches!(job.state, UploadState::Done | UploadState::Cancelled)
            });
            if queued || !self.adding.insert(path.clone()) {
                continue;
            }
            new.push(NewUpload {
                path,
                title: title_of(&file),
            });
        }
        if refused {
            toast::error(messages::UPLOAD_UNSUPPORTED.text(), cx);
        }
        if new.is_empty() {
            return;
        }
        let paths: Vec<String> = new.iter().map(|upload| upload.path.clone()).collect();
        let era = self.era;
        let added = crate::runtime::spawn(async move { store.add(new).await });
        cx.spawn(async move |this, cx| {
            let added = added.await;
            let _ = this.update(cx, |this, cx| {
                if this.era != era {
                    return;
                }
                for path in &paths {
                    this.adding.remove(path);
                }
                match added {
                    Ok(Ok(added)) => this.jobs.extend(added),
                    Ok(Err(error)) => log::warn!("a fila de uploads não foi gravada: {error}"),
                    Err(error) => log::warn!("a gravação da fila de uploads caiu: {error}"),
                }
                this.pump(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn pause(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.change(id, &[UploadState::Waiting], UploadState::Paused) {
            self.halt(id);
            self.pump(cx);
            cx.notify();
        }
    }

    pub fn resume(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.change(id, &[UploadState::Paused], UploadState::Waiting) {
            self.pump(cx);
            cx.notify();
        }
    }

    pub fn retry(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.change(id, &[UploadState::Failed], UploadState::Waiting) {
            self.pump(cx);
            cx.notify();
        }
    }

    /// Desiste de um trabalho que não terminou: sai da fila e o que ele criou
    /// no TIDAL é apagado.
    pub fn cancel(&mut self, id: i64, cx: &mut Context<Self>) {
        let unfinished = [
            UploadState::Waiting,
            UploadState::Paused,
            UploadState::Failed,
        ];
        if self.change(id, &unfinished, UploadState::Cancelled) {
            self.halt(id);
            self.clean(cx);
            self.pump(cx);
            cx.notify();
        }
    }

    /// A página abriu ou fechou. Abrir relê os lançamentos.
    pub fn set_visiting(&mut self, visiting: bool, cx: &mut Context<Self>) {
        if self.visiting == visiting {
            return;
        }
        self.visiting = visiting;
        if visiting {
            self.load(cx);
        }
    }

    /// Lê os lançamentos da conta.
    pub fn load(&mut self, cx: &mut Context<Self>) {
        if self.store.is_none() {
            return;
        }
        let Some(api) = self.session.read(cx).api() else {
            return;
        };
        self.read += 1;
        self.failure = None;
        cx.notify();
        if !self.online {
            self.failure = Some(api_error_text(&ApiError::Offline));
            return;
        }
        let (era, read) = (self.era, self.read);
        let releases = crate::runtime::spawn(async move {
            let mut all = Vec::new();
            let mut cursor: Option<String> = None;
            for _ in 0..PAGE_CAP {
                let page = api.upload_releases(cursor.as_deref()).await?;
                let empty = page.items.is_empty();
                all.extend(page.items);
                match page.next {
                    Some(next) if !empty && Some(&next) != cursor.as_ref() => cursor = Some(next),
                    _ => break,
                }
            }
            Ok::<_, ApiError>(all)
        });
        cx.spawn(async move |this, cx| {
            let releases = releases.await;
            let _ = this.update(cx, |this, cx| {
                if this.era != era || this.read != read {
                    return;
                }
                match releases {
                    Ok(Ok(releases)) => this.listed(releases),
                    Ok(Err(error)) => {
                        log::debug!("os uploads não foram lidos: {error}");
                        this.failure = Some(api_error_text(&error));
                    }
                    Err(error) => {
                        log::warn!("a leitura dos uploads caiu: {error}");
                        this.failure = Some(messages::SOMETHING_WRONG.text().into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // -------------------------------------------------------------- por dentro --

    /// Os lançamentos vieram: o concluído que o TIDAL já lista sai da fila.
    fn listed(&mut self, releases: Vec<UploadRelease>) {
        if let Some(store) = &self.store {
            self.jobs.retain(|job| {
                let listed = job.state == UploadState::Done
                    && releases.iter().any(|release| {
                        Some(&release.id) == job.remote.release_id.as_ref() && release.tracks > 0
                    });
                if listed {
                    store.remove(job.id);
                }
                !listed
            });
        }
        self.releases = Some(releases);
    }

    /// Muda o estado do trabalho, se ele está num dos `from`, e grava.
    fn change(&mut self, id: i64, from: &[UploadState], to: UploadState) -> bool {
        let Some(job) = self
            .jobs
            .iter_mut()
            .find(|job| job.id == id && from.contains(&job.state))
        else {
            return false;
        };
        job.state = to;
        job.fault = None;
        if let Some(store) = &self.store {
            store.set_state(id, to, None);
        }
        true
    }

    /// Pede para o trabalho no ar parar; ele responde quando parar.
    fn halt(&self, id: i64) {
        if let Some(running) = &self.running
            && running.id == id
        {
            let _ = running.stop.send(true);
        }
    }

    /// A sessão ou a biblioteca mudaram.
    fn sync(&mut self, cx: &mut Context<Self>) {
        let (user, online) = match self.session.read(cx).state() {
            AuthState::SignedIn { user, offline } => (Some(user.id.0), !offline),
            _ => (None, false),
        };
        let back = online && !self.online;
        self.online = online;
        if self.account.is_some() && self.account != user {
            self.forget(cx);
        }
        if !online && let Some(running) = &self.running {
            let _ = running.stop.send(true);
        }
        self.open(user, cx);
        if back {
            self.clean(cx);
            self.pump(cx);
            if self.visiting {
                self.load(cx);
            }
        }
    }

    /// Larga a conta que saiu: o envio para e nada dela fica na entidade.
    fn forget(&mut self, cx: &mut Context<Self>) {
        if let Some(running) = self.running.take() {
            let _ = running.stop.send(true);
        }
        self.era = self.era.wrapping_add(1);
        self.account = None;
        self.store = None;
        self.jobs.clear();
        self.cleaning.clear();
        self.adding.clear();
        self.releases = None;
        self.failure = None;
        cx.notify();
    }

    /// Abre a fila da conta, quando o banco dela está aberto.
    fn open(&mut self, user: Option<u64>, cx: &mut Context<Self>) {
        let (Some(user), None, Some(shared)) = (user, self.account, &self.library) else {
            return;
        };
        let Some(library) = shared
            .read(cx)
            .handle()
            .filter(|handle| handle.account_id() == user.to_string())
        else {
            return;
        };
        self.account = Some(user);
        let era = self.era;
        let store = UploadStore::new(&library);
        let read = {
            let store = store.clone();
            crate::runtime::spawn(async move { store.jobs().await })
        };
        cx.spawn(async move |this, cx| {
            let jobs: Result<Vec<UploadJob>, LibraryError> = match read.await {
                Ok(jobs) => jobs,
                Err(_) => return,
            };
            let _ = this.update(cx, |this, cx| {
                if this.era != era {
                    return;
                }
                match jobs {
                    Ok(jobs) => {
                        this.jobs = jobs;
                        this.store = Some(store);
                        this.clean(cx);
                        this.pump(cx);
                        if this.visiting {
                            this.load(cx);
                        }
                    }
                    Err(error) => log::warn!("não foi possível abrir os uploads: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Os lançamentos que são de outros trabalhos.
    fn claimed(&self, id: i64) -> Vec<String> {
        self.jobs
            .iter()
            .filter(|job| job.id != id)
            .filter_map(|job| job.remote.release_id.clone())
            .collect()
    }

    /// Começa o próximo da fila, se nada está no ar.
    fn pump(&mut self, cx: &mut Context<Self>) {
        if self.running.is_some() || !self.online {
            return;
        }
        let Some(store) = self.store.clone() else {
            return;
        };
        let Some(api) = self.session.read(cx).api() else {
            return;
        };
        let Some(job) = self
            .jobs
            .iter()
            .find(|job| job.state == UploadState::Waiting)
            .cloned()
        else {
            return;
        };
        let (stop, stopped) = watch::channel(false);
        let (progress, percents) = async_channel::unbounded();
        let (id, era) = (job.id, self.era);
        self.running = Some(Running {
            id,
            stop,
            percent: None,
        });
        let attempt = crate::runtime::spawn(job::run(
            api,
            store,
            job,
            self.claimed(id),
            stopped,
            progress,
        ));
        let progress: Task<()> = cx.spawn(async move |this, cx| {
            while let Ok(percent) = percents.recv().await {
                let alive = this.update(cx, |this, cx| {
                    if this.era == era
                        && let Some(running) = &mut this.running
                        && running.id == id
                    {
                        running.percent = Some(percent);
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        });
        cx.spawn(async move |this, cx| {
            let report = attempt.await;
            // O avanço atrasado não passa por cima do fim.
            drop(progress);
            let _ = this.update(cx, |this, cx| {
                if this.era == era {
                    this.finished(id, report.ok(), cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// A tentativa respondeu: o que vale é a vontade de agora.
    fn finished(&mut self, id: i64, report: Option<job::Report>, cx: &mut Context<Self>) {
        self.running = None;
        let ending = report
            .as_ref()
            .map_or(job::Ending::Failed(UploadFault::Refused), |report| {
                report.ending
            });
        let online = self.online;
        let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) else {
            return;
        };
        if let Some(report) = report {
            job.remote = report.remote;
        }
        let next = match (job.state, ending) {
            (UploadState::Cancelled, _) => None,
            (_, job::Ending::Done) => Some((UploadState::Done, None)),
            // Sem rede, espera a volta dela.
            (UploadState::Waiting, job::Ending::Failed(fault)) if online => {
                Some((UploadState::Failed, Some(fault)))
            }
            _ => None,
        };
        let done = matches!(next, Some((UploadState::Done, _)));
        if let Some((state, fault)) = next {
            job.state = state;
            job.fault = fault;
            if let Some(store) = &self.store {
                store.set_state(id, state, fault);
            }
        }
        self.clean(cx);
        self.pump(cx);
        if done && self.visiting {
            self.load(cx);
        }
        cx.notify();
    }

    /// Apaga do TIDAL o que os cancelados deixaram. O que está no ar espera
    /// parar, e quem ficou sem o id do lançamento espera o envio de mesmo
    /// título acabar: o que ele está criando ainda não é de ninguém na fila.
    fn clean(&mut self, cx: &mut Context<Self>) {
        let Some(store) = self.store.clone() else {
            return;
        };
        let busy = self.running.as_ref().map(|running| running.id);
        let being_made = busy.and_then(|id| {
            let job = self.jobs.iter().find(|job| job.id == id)?;
            Some(job.title.clone())
        });
        let pending: Vec<UploadJob> = self
            .jobs
            .iter()
            .filter(|job| {
                job.state == UploadState::Cancelled
                    && Some(job.id) != busy
                    && !self.cleaning.contains(&job.id)
                    && !(job.remote.release_id.is_none()
                        && job.remote.release_requested
                        && being_made.as_ref() == Some(&job.title))
            })
            .cloned()
            .collect();
        for job in pending {
            let id = job.id;
            let untouched = job.remote.release_id.is_none() && !job.remote.release_requested;
            if untouched {
                store.remove(id);
                self.jobs.retain(|job| job.id != id);
                continue;
            }
            let Some(api) = self.session.read(cx).api().filter(|_| self.online) else {
                continue;
            };
            self.cleaning.insert(id);
            let era = self.era;
            let discard = crate::runtime::spawn(job::discard(api, job, self.claimed(id)));
            cx.spawn(async move |this, cx| {
                let result = discard.await;
                let _ = this.update(cx, |this, cx| {
                    if this.era != era {
                        return;
                    }
                    this.cleaning.remove(&id);
                    match result {
                        Ok(Ok(())) => {
                            if let Some(store) = &this.store {
                                store.remove(id);
                            }
                            this.jobs.retain(|job| job.id != id);
                            if this.visiting {
                                this.load(cx);
                            }
                        }
                        // Fica para a volta da rede ou o próximo início.
                        Ok(Err(error)) => {
                            log::warn!("as sobras de um upload não foram apagadas: {error}")
                        }
                        Err(error) => log::warn!("a limpeza de um upload caiu: {error}"),
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use desktop_platform::paths::AppDirs;

    use super::*;

    /// Um arquivo renomeado dentro da própria pasta de dados/cache do app
    /// não entra na fila: é onde vivem as cópias baixadas (`<sha>.bin`).
    #[test]
    fn uploads_refuse_app_dirs() {
        let root = tempfile::tempdir().expect("diretório temporário");
        let dirs = AppDirs::under(root.path());
        let state_file = dirs.state.join("12345678").join("copia-renomeada.flac");
        let cache_file = dirs.cache.join("capas").join("copia-renomeada.flac");
        let outside = root.path().join("minha-faixa.flac");
        for path in [&state_file, &cache_file, &outside] {
            fs::create_dir_all(path.parent().expect("pai")).expect("pasta");
            fs::write(path, b"conteudo").expect("arquivo");
        }
        assert!(!acceptable_upload(&state_file, Some(&dirs)));
        assert!(!acceptable_upload(&cache_file, Some(&dirs)));
        assert!(acceptable_upload(&outside, Some(&dirs)));
        assert!(acceptable_upload(&outside, None));
    }
}
