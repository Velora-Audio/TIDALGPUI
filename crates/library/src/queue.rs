//! A fila de downloads e as coleções mantidas, no banco da conta: o que
//! sobrevive a um reinício. Quem decide o que roda é o app; aqui só se
//! guarda.
//!
//! Uma faixa tem no máximo um trabalho, com todas as coleções que a pedem. A
//! ordem da fila é a da primeira entrada (regravar não a muda).

use rusqlite::{Connection, OptionalExtension, params};
use tidalgpui_model::AudioQuality;

use crate::{
    CollectionKind, CollectionRef, CollectionSlot, DownloadMeta, DownloadStore, LibraryError,
};

/// A marca em `meta` de que a fila inteira está parada, e por quê.
const PAUSED_KEY: &str = "downloads.paused";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobState {
    Waiting,
    Active,
    Paused,
    Failed,
}

impl JobState {
    fn tag(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Active => "active",
            Self::Paused => "paused",
            Self::Failed => "failed",
        }
    }

    fn from_tag(tag: &str) -> Option<Self> {
        Some(match tag {
            "waiting" => Self::Waiting,
            "active" => Self::Active,
            "paused" => Self::Paused,
            "failed" => Self::Failed,
            _ => return None,
        })
    }
}

/// A classe da última falha de um trabalho (nunca a mensagem: ela poderia
/// carregar uma URL).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobError {
    DiskFull,
    Unavailable,
    Protected,
    RateLimited,
    Network,
    Expired,
    SignedOut,
    /// Pedido sem perdas, resposta com perdas.
    Lossy,
}

impl JobError {
    fn tag(self) -> &'static str {
        match self {
            Self::DiskFull => "disk_full",
            Self::Unavailable => "unavailable",
            Self::Protected => "protected",
            Self::RateLimited => "rate_limited",
            Self::Network => "network",
            Self::Expired => "expired",
            Self::SignedOut => "signed_out",
            Self::Lossy => "lossy",
        }
    }

    fn from_tag(tag: &str) -> Option<Self> {
        Some(match tag {
            "disk_full" => Self::DiskFull,
            "unavailable" => Self::Unavailable,
            "protected" => Self::Protected,
            "rate_limited" => Self::RateLimited,
            "network" => Self::Network,
            "expired" => Self::Expired,
            "signed_out" => Self::SignedOut,
            "lossy" => Self::Lossy,
            _ => return None,
        })
    }
}

/// Por que a fila inteira está parada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PauseReason {
    User,
    DiskFull,
}

impl PauseReason {
    fn tag(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::DiskFull => "disk_full",
        }
    }

    fn from_tag(tag: &str) -> Option<Self> {
        Some(match tag {
            "user" => Self::User,
            "disk_full" => Self::DiskFull,
            _ => return None,
        })
    }
}

/// Uma faixa na fila.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadJob {
    pub track_id: String,
    /// A qualidade pedida.
    pub quality: AudioQuality,
    /// As coleções (ou a faixa avulsa) que a pedem, cada uma com a posição
    /// da faixa na lista dela.
    pub contexts: Vec<CollectionSlot>,
    pub state: JobState,
    pub attempts: u32,
    pub error: Option<JobError>,
    /// Antes deste instante (epoch ms) a próxima tentativa não parte.
    pub next_attempt_ms: i64,
    pub meta: DownloadMeta,
}

/// Uma coleção que o usuário mantém baixada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptCollection {
    pub collection: CollectionRef,
    pub title: String,
    /// A última comparação com o TIDAL que deu certo (epoch ms; 0 = nunca).
    pub synced_ms: i64,
}

fn contexts_json(contexts: &[CollectionSlot]) -> String {
    let triples: Vec<(&str, &str, i64)> = contexts
        .iter()
        .map(|slot| {
            (
                slot.collection.kind.tag(),
                slot.collection.id.as_str(),
                slot.position,
            )
        })
        .collect();
    serde_json::to_string(&triples).unwrap_or_else(|_| "[]".into())
}

fn slot_of(kind: &str, id: String, position: i64) -> Option<CollectionSlot> {
    Some(CollectionSlot::new(
        CollectionRef::new(CollectionKind::from_tag(kind)?, id),
        position,
    ))
}

fn contexts_of(json: &str) -> Vec<CollectionSlot> {
    if let Ok(triples) = serde_json::from_str::<Vec<(String, String, i64)>>(json) {
        return triples
            .into_iter()
            .filter_map(|(kind, id, position)| slot_of(&kind, id, position))
            .collect();
    }
    // Linhas de antes da posição: tudo na posição 0.
    serde_json::from_str::<Vec<(String, String)>>(json)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(kind, id)| slot_of(&kind, id, 0))
        .collect()
}

/// `None` para a linha que esta versão não lê.
fn job_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<Option<DownloadJob>> {
    let quality: String = row.get(1)?;
    let contexts: String = row.get(2)?;
    let state: String = row.get(3)?;
    let error: Option<String> = row.get(5)?;
    let artists: String = row.get(8)?;
    let artist_ids: String = row.get(15)?;
    let (Some(quality), Some(state)) =
        (AudioQuality::from_api(&quality), JobState::from_tag(&state))
    else {
        return Ok(None);
    };
    Ok(Some(DownloadJob {
        track_id: row.get(0)?,
        quality,
        contexts: contexts_of(&contexts),
        state,
        attempts: row.get::<_, i64>(4)?.clamp(0, i64::from(u32::MAX)) as u32,
        error: error.as_deref().and_then(JobError::from_tag),
        next_attempt_ms: row.get(6)?,
        meta: DownloadMeta {
            title: row.get(7)?,
            artists: serde_json::from_str(&artists).unwrap_or_default(),
            artist_ids: serde_json::from_str(&artist_ids).unwrap_or_default(),
            album_id: row.get(9)?,
            album_title: row.get(10)?,
            cover: row.get(11)?,
            duration_ms: row.get::<_, i64>(12)?.max(0) as u64,
            explicit: row.get::<_, i64>(13)? != 0,
            ai: row.get::<_, i64>(14)? != 0,
        },
    }))
}

fn upsert_job(conn: &Connection, job: &DownloadJob) -> rusqlite::Result<usize> {
    conn.execute(
        "INSERT INTO download_jobs (track_id, quality, contexts, state, attempts, error, \
         next_attempt_ms, title, artists, album_id, album_title, cover, duration_ms, explicit, ai, artist_ids) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16) \
         ON CONFLICT(track_id) DO UPDATE SET quality = excluded.quality, \
         contexts = excluded.contexts, state = excluded.state, attempts = excluded.attempts, \
         error = excluded.error, next_attempt_ms = excluded.next_attempt_ms, \
         title = excluded.title, artists = excluded.artists, album_id = excluded.album_id, \
         album_title = excluded.album_title, cover = excluded.cover, \
         duration_ms = excluded.duration_ms, explicit = excluded.explicit, ai = excluded.ai, \
         artist_ids = excluded.artist_ids",
        params![
            job.track_id,
            job.quality.as_api(),
            contexts_json(&job.contexts),
            job.state.tag(),
            job.attempts,
            job.error.map(JobError::tag),
            job.next_attempt_ms,
            job.meta.title,
            serde_json::to_string(&job.meta.artists).unwrap_or_else(|_| "[]".into()),
            job.meta.album_id,
            job.meta.album_title,
            job.meta.cover,
            job.meta.duration_ms as i64,
            i64::from(job.meta.explicit),
            i64::from(job.meta.ai),
            serde_json::to_string(&job.meta.artist_ids).unwrap_or_else(|_| "[]".into()),
        ],
    )
}

impl DownloadStore {
    /// A fila gravada, na ordem de entrada.
    pub async fn jobs(&self) -> Result<Vec<DownloadJob>, LibraryError> {
        self.lib
            .call(|c| {
                let mut stmt = c.prepare(
                    "SELECT track_id, quality, contexts, state, attempts, error, \
                     next_attempt_ms, title, artists, album_id, album_title, cover, \
                     duration_ms, explicit, ai, artist_ids FROM download_jobs ORDER BY seq",
                )?;
                let rows = stmt.query_map([], job_of)?;
                rows.filter_map(Result::transpose).collect()
            })
            .await
    }

    /// Grava (ou regrava) trabalhos da fila; os novos entram no fim.
    pub async fn save_jobs(&self, jobs: Vec<DownloadJob>) -> Result<(), LibraryError> {
        self.lib
            .call(move |c| {
                let tx = c.transaction()?;
                for job in &jobs {
                    upsert_job(&tx, job)?;
                }
                tx.commit()
            })
            .await
    }

    pub async fn remove_jobs(&self, track_ids: Vec<String>) -> Result<(), LibraryError> {
        self.lib
            .call(move |c| {
                let tx = c.transaction()?;
                for id in &track_ids {
                    tx.execute("DELETE FROM download_jobs WHERE track_id = ?1", [id])?;
                }
                tx.commit()
            })
            .await
    }

    pub async fn paused(&self) -> Result<Option<PauseReason>, LibraryError> {
        let value: Option<String> = self
            .lib
            .call(|c| {
                c.query_row("SELECT value FROM meta WHERE key = ?1", [PAUSED_KEY], |r| {
                    r.get(0)
                })
                .optional()
            })
            .await?;
        Ok(value.as_deref().and_then(PauseReason::from_tag))
    }

    pub async fn set_paused(&self, reason: Option<PauseReason>) -> Result<(), LibraryError> {
        self.lib
            .call(move |c| match reason {
                Some(reason) => c.execute(
                    "INSERT INTO meta (key, value) VALUES (?1, ?2) \
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                    params![PAUSED_KEY, reason.tag()],
                ),
                None => c.execute("DELETE FROM meta WHERE key = ?1", [PAUSED_KEY]),
            })
            .await
            .map(|_| ())
    }

    pub async fn kept_collections(&self) -> Result<Vec<KeptCollection>, LibraryError> {
        self.lib
            .call(|c| {
                let mut stmt = c.prepare(
                    "SELECT kind, id, title, synced_ms FROM kept_collections ORDER BY rowid",
                )?;
                let rows = stmt.query_map([], |r| {
                    let kind: String = r.get(0)?;
                    Ok(match CollectionKind::from_tag(&kind) {
                        Some(kind) => Some(KeptCollection {
                            collection: CollectionRef::new(kind, r.get::<_, String>(1)?),
                            title: r.get(2)?,
                            synced_ms: r.get(3)?,
                        }),
                        None => None,
                    })
                })?;
                rows.filter_map(Result::transpose).collect()
            })
            .await
    }

    pub async fn save_kept_collection(&self, kept: KeptCollection) -> Result<(), LibraryError> {
        self.lib
            .call(move |c| {
                c.execute(
                    "INSERT INTO kept_collections (kind, id, title, synced_ms) \
                     VALUES (?1, ?2, ?3, ?4) ON CONFLICT(kind, id) DO UPDATE SET \
                     title = excluded.title, synced_ms = excluded.synced_ms",
                    params![
                        kept.collection.kind.tag(),
                        kept.collection.id,
                        kept.title,
                        kept.synced_ms
                    ],
                )
            })
            .await
            .map(|_| ())
    }

    /// Tira a coleção das mantidas (as faixas saem por [`DownloadStore::release`]).
    pub async fn forget_kept_collection(
        &self,
        collection: &CollectionRef,
    ) -> Result<(), LibraryError> {
        let (kind, id) = (collection.kind.tag(), collection.id.clone());
        self.lib
            .call(move |c| {
                c.execute(
                    "DELETE FROM kept_collections WHERE kind = ?1 AND id = ?2",
                    params![kind, id],
                )
            })
            .await
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Library;
    use crate::testing::block_on;

    fn open(root: &std::path::Path) -> DownloadStore {
        let lib = Library::open(&root.join("library"), "42").unwrap();
        block_on(DownloadStore::open(&lib, &root.join("offline"))).unwrap()
    }

    fn job(track: &str) -> DownloadJob {
        DownloadJob {
            track_id: track.into(),
            quality: AudioQuality::Lossless,
            contexts: vec![
                CollectionSlot::new(CollectionRef::new(CollectionKind::Album, "9"), 0),
                CollectionSlot::new(CollectionRef::new(CollectionKind::Playlist, "p"), 1),
            ],
            state: JobState::Waiting,
            attempts: 0,
            error: None,
            next_attempt_ms: 0,
            meta: DownloadMeta {
                title: format!("faixa {track}"),
                artists: vec!["Artista".into()],
                artist_ids: vec!["8847".into()],
                album_id: "9".into(),
                album_title: "Álbum".into(),
                cover: None,
                duration_ms: 1000,
                explicit: false,
                ai: false,
            },
        }
    }

    #[test]
    fn the_job_queue_comes_back_in_order_with_every_field() {
        let root = tempfile::tempdir().unwrap();
        let store = open(root.path());
        block_on(store.save_jobs(vec![job("3"), job("1"), job("2")])).unwrap();
        let mut changed = job("3");
        changed.state = JobState::Failed;
        changed.attempts = 2;
        changed.error = Some(JobError::RateLimited);
        changed.next_attempt_ms = 123;
        block_on(store.save_jobs(vec![changed.clone()])).unwrap();
        block_on(store.remove_jobs(vec!["1".into()])).unwrap();
        block_on(store.set_paused(Some(PauseReason::DiskFull))).unwrap();
        drop(store);

        let store = open(root.path());
        assert_eq!(block_on(store.jobs()).unwrap(), vec![changed, job("2")]);
        assert_eq!(
            block_on(store.paused()).unwrap(),
            Some(PauseReason::DiskFull)
        );
        block_on(store.set_paused(None)).unwrap();
        assert_eq!(block_on(store.paused()).unwrap(), None);
    }

    #[test]
    fn kept_collections_are_listed_until_forgotten() {
        let root = tempfile::tempdir().unwrap();
        let store = open(root.path());
        let kept = KeptCollection {
            collection: CollectionRef::new(CollectionKind::Playlist, "p"),
            title: "Road trip".into(),
            synced_ms: 0,
        };
        block_on(store.save_kept_collection(kept.clone())).unwrap();
        let synced = KeptCollection {
            synced_ms: 5,
            ..kept.clone()
        };
        block_on(store.save_kept_collection(synced.clone())).unwrap();
        assert_eq!(block_on(store.kept_collections()).unwrap(), vec![synced]);
        block_on(store.forget_kept_collection(&kept.collection)).unwrap();
        assert!(block_on(store.kept_collections()).unwrap().is_empty());
    }
}
