//! Uma tentativa de baixar uma faixa: resolve o manifesto DO DOWNLOAD (na
//! qualidade pedida) e roda o baixador do motor no arquivo de preparo. Não
//! toca a entidade nem a biblioteca: devolve o que aconteceu, e quem decide
//! guardar é a [`super::Downloads`].
//!
//! Só o sucesso deixa um arquivo para trás.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use tidalgpui_engine::ManifestSpec;
use tidalgpui_engine::download::{DownloadError, DownloadHooks, download_track};
use tidalgpui_library::{Container, JobError};
use tidalgpui_model::{AudioQuality, ManifestSource, PlaybackManifest, TrackId};
use tidalgpui_tidal::api::TidalApi;
use tidalgpui_tidal::error::ApiError;

use crate::player::{TidalFetcher, container_of};

/// O que a tentativa precisa saber.
pub(super) struct Job {
    pub api: Arc<TidalApi>,
    pub track: u64,
    pub wanted: AudioQuality,
    /// A qualidade da cópia que já está guardada, se há.
    pub have: Option<AudioQuality>,
    /// O `.part` da tentativa; o arquivo pronto é ele sem o sufixo.
    pub staging: PathBuf,
    pub cancel: Arc<AtomicBool>,
    /// Quanto já chegou, para a página.
    pub progress: Arc<Progress>,
}

/// O avanço de uma tentativa, lido de fora da thread que baixa.
#[derive(Debug, Default)]
pub(super) struct Progress {
    written: AtomicU64,
    /// 0 = o servidor não disse.
    total: AtomicU64,
}

impl Progress {
    fn set(&self, written: u64, total: Option<u64>) {
        self.written.store(written, Ordering::Relaxed);
        self.total.store(total.unwrap_or(0), Ordering::Relaxed);
    }

    pub(super) fn read(&self) -> (u64, Option<u64>) {
        let total = self.total.load(Ordering::Relaxed);
        (
            self.written.load(Ordering::Relaxed),
            (total > 0).then_some(total),
        )
    }
}

/// Um arquivo inteiro, à espera de ser guardado.
pub(super) struct Fetched {
    pub file: PathBuf,
    pub container: Container,
    pub codec: String,
    pub quality: AudioQuality,
}

pub(super) enum Outcome {
    Ready(Fetched),
    /// A cópia guardada já é igual ou melhor do que o TIDAL entrega agora.
    Covered,
    Failed {
        error: JobError,
        /// O recuo que o servidor pediu (`Retry-After`), quando o erro o
        /// carrega: a fila o espera em vez da escada fixa.
        retry_after: Option<Duration>,
    },
    Cancelled,
}

impl Outcome {
    /// Joga fora o arquivo de uma resposta que não vale mais.
    pub(super) fn discard(self) {
        if let Self::Ready(fetched) = self {
            let _ = fs::remove_file(fetched.file);
        }
    }
}

pub(super) async fn run(job: Job) -> Outcome {
    let staging = job.staging.clone();
    let outcome = attempt(job).await;
    if !matches!(outcome, Outcome::Ready(_)) {
        let _ = fs::remove_file(&staging);
        let _ = fs::remove_file(staging.with_extension(""));
    }
    outcome
}

async fn attempt(job: Job) -> Outcome {
    let info = job.api.playback_info(TrackId(job.track), job.wanted).await;
    if job.cancel.load(Ordering::SeqCst) {
        return Outcome::Cancelled;
    }
    let info = match info {
        Ok(info) => info,
        Err(error) => {
            // O 429 é rotina com o recuo armado (um aviso por episódio
            // sai na fila): não avisa a cada tentativa.
            if matches!(error, ApiError::RateLimited(_)) {
                log::debug!("download da faixa {}: {error}", job.track);
            } else {
                log::warn!("download da faixa {}: {error}", job.track);
            }
            return Outcome::Failed {
                error: job_error(&error),
                retry_after: retry_after_of(&error),
            };
        }
    };
    let quality = info.actual_quality;
    if job.have.is_some_and(|have| have >= quality) {
        return Outcome::Covered;
    }
    if job.wanted >= AudioQuality::Lossless && quality < AudioQuality::Lossless {
        return Outcome::Failed {
            error: JobError::Lossy,
            retry_after: None,
        };
    }
    // O baixador é síncrono e fala com a rede por `block_on`: fora das
    // threads do runtime.
    tokio::task::spawn_blocking(move || fetch(job, info))
        .await
        .unwrap_or(Outcome::Failed {
            error: JobError::Network,
            retry_after: None,
        })
}

fn fetch(job: Job, info: PlaybackManifest) -> Outcome {
    let codec = info.codec.clone();
    let quality = info.actual_quality;
    let manifest = manifest_of(info);
    let fetcher = TidalFetcher::fixed(job.api.clone());
    // A URL expirada pede um manifesto novo, do mesmo áudio: outro não
    // continua o arquivo começado.
    let mut refresh = || {
        let info = crate::runtime::runtime()
            .block_on(job.api.playback_info(TrackId(job.track), job.wanted))
            .map_err(|error| match error {
                ApiError::RateLimited(wait) => DownloadError::RateLimited(wait),
                error => match job_error(&error) {
                    JobError::RateLimited => DownloadError::RateLimited(None),
                    JobError::Protected => DownloadError::Protected,
                    JobError::Unavailable => DownloadError::Unavailable,
                    _ => DownloadError::Network,
                },
            })?;
        if info.actual_quality != quality || info.codec != codec {
            return Err(DownloadError::Network);
        }
        Ok(manifest_of(info))
    };
    let seen = job.progress.clone();
    let mut progress = move |at: tidalgpui_engine::download::Progress| {
        seen.set(at.written, at.total);
    };
    let mut hooks = DownloadHooks {
        cancel: Some(&job.cancel),
        progress: Some(&mut progress),
        refresh: Some(&mut refresh),
    };
    match download_track(&fetcher, &manifest, &codec, &job.staging, &mut hooks) {
        Ok(done) => Outcome::Ready(Fetched {
            file: job.staging.with_extension(""),
            container: match done.container {
                tidalgpui_engine::decode::Container::Flac => Container::Flac,
                _ => Container::Mp4,
            },
            codec: done.codec,
            quality,
        }),
        Err(DownloadError::Cancelled) => Outcome::Cancelled,
        Err(error) => {
            // O 429 é rotina com o recuo armado: não avisa a cada
            // tentativa (ver o `playbackinfo` acima e a fila).
            if matches!(error, DownloadError::RateLimited(_)) {
                log::debug!("download da faixa {}: {error}", job.track);
            } else {
                log::warn!("download da faixa {}: {error}", job.track);
            }
            let (error, retry_after) = match error {
                DownloadError::StorageFull => (JobError::DiskFull, None),
                DownloadError::Unavailable => (JobError::Unavailable, None),
                DownloadError::RateLimited(wait) => (JobError::RateLimited, wait),
                DownloadError::Protected => (JobError::Protected, None),
                DownloadError::Expired => (JobError::Expired, None),
                DownloadError::Network | DownloadError::Cancelled => (JobError::Network, None),
            };
            Outcome::Failed { error, retry_after }
        }
    }
}

fn manifest_of(info: PlaybackManifest) -> ManifestSpec {
    match info.source {
        ManifestSource::Bts { url } => ManifestSpec::HttpFile {
            url,
            container: container_of(&info.codec),
        },
        ManifestSource::Dash(mpd) => ManifestSpec::Dash { mpd },
    }
}

/// A classe de uma recusa da API para a política da fila.
pub(super) fn job_error(error: &ApiError) -> JobError {
    match error {
        ApiError::RateLimited(_) | ApiError::Status { status: 429, .. } => JobError::RateLimited,
        ApiError::NotSignedIn | ApiError::SignInExpired | ApiError::Status { status: 401, .. } => {
            JobError::SignedOut
        }
        ApiError::StreamProtected => JobError::Protected,
        ApiError::Status { status, .. } if (400..500).contains(status) => JobError::Unavailable,
        // Offline é transitório como a rede: a fila retenta depois.
        ApiError::Offline
        | ApiError::Status { .. }
        | ApiError::Network(_)
        | ApiError::Decode(_) => JobError::Network,
    }
}

/// O recuo que o servidor pediu (`Retry-After`), quando o erro o carrega:
/// a fila o espera em vez da escada fixa.
pub(super) fn retry_after_of(error: &ApiError) -> Option<Duration> {
    match error {
        ApiError::RateLimited(wait) => *wait,
        _ => None,
    }
}
