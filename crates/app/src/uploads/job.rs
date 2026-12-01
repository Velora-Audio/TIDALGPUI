//! O que roda no runtime para um arquivo: o envio, passo a passo, e a
//! limpeza do que um cancelamento deixou no TIDAL.
//!
//! **Sem duplicar.** Cada passo grava até onde chegou antes de seguir, e um
//! trabalho retomado confere o TIDAL antes de criar: um lançamento pedido e
//! sem resposta é adotado (mesmo título, vazio, de nenhum outro trabalho);
//! um arquivo que o TIDAL já tem não vai de novo; e a faixa que ficou pela
//! metade é apagada antes de outra nascer. As criações nunca são
//! interrompidas no meio (a resposta se perderia): quem para o trabalho é
//! atendido entre um passo e o outro. Só a leitura do arquivo e o envio dos
//! bytes são largados na hora.

use std::future::Future;
use std::path::Path;
use std::sync::Arc;

use tidalgpui_library::{UploadFault, UploadJob, UploadRemote, UploadStore};
use tidalgpui_tidal::api::TidalApi;
use tidalgpui_tidal::error::ApiError;
use tidalgpui_tidal::upload::{UploadError, UploadFile, UploadTrack, inspect_upload_file};
use tokio::sync::watch;

/// Quantas páginas de lançamentos se leem à procura de um criado sem
/// resposta (os novos vêm primeiro).
const SEARCH_PAGES: usize = 3;

/// Como a tentativa acabou.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ending {
    Done,
    /// Pediram para parar.
    Stopped,
    Failed(UploadFault),
}

/// O fim de uma tentativa, com o que ficou no TIDAL.
pub(super) struct Report {
    pub(super) ending: Ending,
    pub(super) remote: UploadRemote,
}

enum Halt {
    Stopped,
    Failed(UploadFault),
}

impl From<ApiError> for Halt {
    fn from(error: ApiError) -> Self {
        // O `Display` do `ApiError` não carrega token nem o link assinado.
        log::debug!("o upload falhou: {error}");
        Self::Failed(match error {
            ApiError::Network(_) | ApiError::Offline => UploadFault::Network,
            ApiError::RateLimited(_) => UploadFault::RateLimited,
            ApiError::NotSignedIn | ApiError::SignInExpired => UploadFault::SignedOut,
            _ => UploadFault::Refused,
        })
    }
}

impl From<UploadError> for Halt {
    fn from(error: UploadError) -> Self {
        Self::Failed(match error {
            UploadError::Unsupported => UploadFault::Unsupported,
            UploadError::Empty => UploadFault::Empty,
            UploadError::TooLarge => UploadFault::TooLarge,
            UploadError::Unreadable => UploadFault::Unreadable,
            UploadError::Changed => UploadFault::Changed,
            UploadError::Api(error) => return error.into(),
        })
    }
}

/// Uma tentativa de um trabalho.
struct Attempt {
    api: Arc<TidalApi>,
    store: UploadStore,
    job: UploadJob,
    /// Os lançamentos que são de outros trabalhos.
    claimed: Vec<String>,
    remote: UploadRemote,
    stop: watch::Receiver<bool>,
}

/// Manda o arquivo de `job`. `progress` recebe cada ponto percentual.
pub(super) async fn run(
    api: Arc<TidalApi>,
    store: UploadStore,
    job: UploadJob,
    claimed: Vec<String>,
    stop: watch::Receiver<bool>,
    progress: async_channel::Sender<u8>,
) -> Report {
    let mut attempt = Attempt {
        api,
        store,
        remote: job.remote.clone(),
        job,
        claimed,
        stop,
    };
    let ending = match attempt.send(progress).await {
        Ok(()) => Ending::Done,
        Err(Halt::Stopped) => Ending::Stopped,
        Err(Halt::Failed(fault)) => Ending::Failed(fault),
    };
    Report {
        ending,
        remote: attempt.remote,
    }
}

impl Attempt {
    async fn send(&mut self, progress: async_channel::Sender<u8>) -> Result<(), Halt> {
        self.go_on()?;
        let resumed = self.remote.release_id.is_some() || self.remote.release_requested;
        if resumed && self.reconcile().await? {
            return Ok(());
        }
        let file = self.read().await?;
        let artist = self
            .api
            .upload_artist()
            .await?
            .ok_or(Halt::Failed(UploadFault::NoArtist))?;
        self.go_on()?;
        let release = match self.remote.release_id.clone() {
            Some(release) => release,
            None => {
                self.remote.release_requested = true;
                self.save().await?;
                let release = self
                    .api
                    .create_upload_release(&self.job.title, &artist.id)
                    .await?;
                self.remote.release_id = Some(release.clone());
                self.save().await?;
                release
            }
        };
        self.go_on()?;
        let track = self
            .api
            .create_upload_track(&self.job.title, &release, &artist.id)
            .await?;
        self.remote.track_id = Some(track.clone());
        self.save().await?;
        self.go_on()?;
        let link = self.api.create_track_source(&track, &file).await?;
        self.go_on()?;
        let api = self.api.clone();
        let sending = api.put_upload_file(&link, &file, move |percent| {
            let _ = progress.try_send(percent);
        });
        unless_stopped(&mut self.stop, sending).await??;
        Ok(())
    }

    /// Acerta o que uma tentativa anterior deixou no TIDAL. `true` quando o
    /// arquivo já está lá.
    async fn reconcile(&mut self) -> Result<bool, Halt> {
        if self.remote.release_id.is_none() {
            self.remote.release_id = leftover(&self.api, &self.job.title, &self.claimed).await?;
        }
        let Some(release) = self.remote.release_id.clone() else {
            return Ok(false);
        };
        let tracks = match self.api.upload_tracks(&release).await {
            Ok(tracks) => tracks,
            // Apagado por fora: outro nasce.
            Err(ApiError::Status { status: 404, .. }) => {
                self.remote.release_id = None;
                self.remote.track_id = None;
                self.save().await?;
                return Ok(false);
            }
            Err(error) => return Err(error.into()),
        };
        let recorded = self.remote.track_id.clone();
        if tracks
            .iter()
            .any(|track| Some(&track.id) == recorded.as_ref() && track.file.received())
        {
            return Ok(true);
        }
        for track in half_sent(&tracks, &self.job.title, recorded.as_deref()) {
            self.go_on()?;
            self.api.delete_upload_track(&track).await?;
        }
        self.remote.track_id = None;
        self.save().await?;
        Ok(false)
    }

    async fn read(&mut self) -> Result<UploadFile, Halt> {
        let path = self.job.path.clone();
        let reading = inspect_upload_file(Path::new(&path));
        Ok(unless_stopped(&mut self.stop, reading).await??)
    }

    fn go_on(&self) -> Result<(), Halt> {
        if *self.stop.borrow() || self.stop.has_changed().is_err() {
            return Err(Halt::Stopped);
        }
        Ok(())
    }

    /// Grava até onde chegou; sem gravar, não se segue em frente.
    async fn save(&self) -> Result<(), Halt> {
        self.store
            .checkpoint(self.job.id, self.remote.clone())
            .await
            .map_err(|error| {
                log::warn!("a fila de uploads não foi gravada: {error}");
                Halt::Failed(UploadFault::Storage)
            })
    }
}

/// O future, largado assim que pedirem para parar.
async fn unless_stopped<F: Future>(
    stop: &mut watch::Receiver<bool>,
    work: F,
) -> Result<F::Output, Halt> {
    tokio::select! {
        biased;
        _ = stop.wait_for(|stop| *stop) => Err(Halt::Stopped),
        output = work => Ok(output),
    }
}

/// O lançamento que um pedido sem resposta deixou: o mais novo com o título,
/// de nenhum outro trabalho e **conferido** vazio (a contagem da lista não
/// basta: o que se adota pode ter faixas apagadas).
async fn leftover(
    api: &TidalApi,
    title: &str,
    claimed: &[String],
) -> Result<Option<String>, ApiError> {
    let mut cursor: Option<String> = None;
    for _ in 0..SEARCH_PAGES {
        let page = api.upload_releases(cursor.as_deref()).await?;
        let candidates = page.items.into_iter().filter(|release| {
            release.title == title && release.tracks == 0 && !claimed.contains(&release.id)
        });
        for candidate in candidates {
            if api.upload_tracks(&candidate.id).await?.is_empty() {
                return Ok(Some(candidate.id));
            }
        }
        match page.next {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    Ok(None)
}

/// As faixas deste trabalho num lançamento dele: a anotada (mesmo que a
/// lista ainda não a mostre) e as de mesmo título.
fn half_sent(tracks: &[UploadTrack], title: &str, recorded: Option<&str>) -> Vec<String> {
    let mut ids: Vec<String> = recorded.map(str::to_string).into_iter().collect();
    for track in tracks {
        if track.title == title && !ids.contains(&track.id) {
            ids.push(track.id.clone());
        }
    }
    ids
}

/// Apaga o que um trabalho cancelado criou no TIDAL. O lançamento fica se
/// tiver faixas que não são do trabalho.
pub(super) async fn discard(
    api: Arc<TidalApi>,
    job: UploadJob,
    claimed: Vec<String>,
) -> Result<(), ApiError> {
    let release = match job.remote.release_id {
        Some(release) => Some(release),
        None if job.remote.release_requested => leftover(&api, &job.title, &claimed).await?,
        None => None,
    };
    let recorded = job.remote.track_id.as_deref();
    let Some(release) = release else {
        return Ok(());
    };
    let tracks = match api.upload_tracks(&release).await {
        Ok(tracks) => tracks,
        Err(ApiError::Status { status: 404, .. }) => return Ok(()),
        Err(error) => return Err(error),
    };
    let ours = half_sent(&tracks, &job.title, recorded);
    for track in &ours {
        api.delete_upload_track(track).await?;
    }
    if tracks.iter().all(|track| ours.contains(&track.id)) {
        api.delete_upload_release(&release).await?;
    }
    Ok(())
}
