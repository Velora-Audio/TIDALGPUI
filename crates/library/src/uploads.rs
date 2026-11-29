//! A fila de uploads no banco da conta: o que sobrevive a um reinício. Quem
//! decide o que roda é o app; aqui só se guarda.
//!
//! Cada trabalho guarda **até onde chegou no TIDAL** (o lançamento e a faixa
//! já criados), gravado antes do passo seguinte: é o que deixa retomar sem
//! criar duas vezes. O link assinado nunca é guardado.

use rusqlite::params;

use crate::{LibraryError, LibraryHandle};

/// Em que ponto da fila está um trabalho. O que roda agora é guardado como
/// em espera: um reinício o recomeça.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UploadState {
    Waiting,
    Paused,
    Failed,
    Done,
    /// Cancelado, com sobras no TIDAL ainda por apagar.
    Cancelled,
}

impl UploadState {
    fn tag(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Paused => "paused",
            Self::Failed => "failed",
            Self::Done => "done",
            Self::Cancelled => "cancelled",
        }
    }

    fn from_tag(tag: &str) -> Option<Self> {
        Some(match tag {
            "waiting" => Self::Waiting,
            "paused" => Self::Paused,
            "failed" => Self::Failed,
            "done" => Self::Done,
            "cancelled" => Self::Cancelled,
            _ => return None,
        })
    }
}

/// A classe da última falha (nunca a mensagem: ela poderia carregar uma URL
/// ou um caminho).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UploadFault {
    Unsupported,
    Empty,
    TooLarge,
    Unreadable,
    Changed,
    /// A conta não tem artista sob o qual publicar.
    NoArtist,
    Network,
    RateLimited,
    SignedOut,
    Refused,
    /// A própria fila não pôde ser gravada.
    Storage,
}

impl UploadFault {
    const ALL: [Self; 11] = [
        Self::Unsupported,
        Self::Empty,
        Self::TooLarge,
        Self::Unreadable,
        Self::Changed,
        Self::NoArtist,
        Self::Network,
        Self::RateLimited,
        Self::SignedOut,
        Self::Refused,
        Self::Storage,
    ];

    fn tag(self) -> &'static str {
        match self {
            Self::Unsupported => "unsupported",
            Self::Empty => "empty",
            Self::TooLarge => "too_large",
            Self::Unreadable => "unreadable",
            Self::Changed => "changed",
            Self::NoArtist => "no_artist",
            Self::Network => "network",
            Self::RateLimited => "rate_limited",
            Self::SignedOut => "signed_out",
            Self::Refused => "refused",
            Self::Storage => "storage",
        }
    }

    fn from_tag(tag: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|fault| fault.tag() == tag)
    }
}

/// Até onde um trabalho chegou no TIDAL.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UploadRemote {
    /// A criação do lançamento já foi pedida (a resposta pode ter se
    /// perdido).
    pub release_requested: bool,
    pub release_id: Option<String>,
    pub track_id: Option<String>,
}

/// Um arquivo na fila (ou no histórico).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadJob {
    pub id: i64,
    pub path: String,
    pub title: String,
    pub state: UploadState,
    pub fault: Option<UploadFault>,
    pub remote: UploadRemote,
}

/// Um arquivo que entra na fila.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewUpload {
    pub path: String,
    pub title: String,
}

/// A fila de uploads de uma conta.
#[derive(Clone)]
pub struct UploadStore {
    lib: LibraryHandle,
}

impl UploadStore {
    pub fn new(lib: &LibraryHandle) -> Self {
        Self { lib: lib.clone() }
    }

    /// A fila gravada, na ordem de entrada.
    pub async fn jobs(&self) -> Result<Vec<UploadJob>, LibraryError> {
        self.lib
            .call(|c| {
                let mut stmt = c.prepare(
                    "SELECT id, path, title, state, error, release_requested, release_id, \
                     track_id FROM upload_jobs ORDER BY id",
                )?;
                let rows = stmt.query_map([], job_of)?;
                rows.filter_map(Result::transpose).collect()
            })
            .await
    }

    /// Põe arquivos no fim da fila, em espera.
    pub async fn add(&self, new: Vec<NewUpload>) -> Result<Vec<UploadJob>, LibraryError> {
        self.lib
            .call(move |c| {
                let tx = c.transaction()?;
                let mut added = Vec::with_capacity(new.len());
                for upload in new {
                    tx.execute(
                        "INSERT INTO upload_jobs (path, title, state) VALUES (?1, ?2, ?3)",
                        params![upload.path, upload.title, UploadState::Waiting.tag()],
                    )?;
                    added.push(UploadJob {
                        id: tx.last_insert_rowid(),
                        path: upload.path,
                        title: upload.title,
                        state: UploadState::Waiting,
                        fault: None,
                        remote: UploadRemote::default(),
                    });
                }
                tx.commit()?;
                Ok(added)
            })
            .await
    }

    /// Grava o estado, sem esperar (a ordem das chamadas é preservada).
    pub fn set_state(&self, id: i64, state: UploadState, fault: Option<UploadFault>) {
        self.lib.enqueue(move |c| {
            warn_on_error(c.execute(
                "UPDATE upload_jobs SET state = ?2, error = ?3 WHERE id = ?1",
                params![id, state.tag(), fault.map(UploadFault::tag)],
            ));
        });
    }

    /// Grava até onde o trabalho chegou; volta só depois de gravado.
    pub async fn checkpoint(&self, id: i64, remote: UploadRemote) -> Result<(), LibraryError> {
        self.lib
            .call(move |c| {
                c.execute(
                    "UPDATE upload_jobs SET release_requested = ?2, release_id = ?3, \
                     track_id = ?4 WHERE id = ?1",
                    params![
                        id,
                        i64::from(remote.release_requested),
                        remote.release_id,
                        remote.track_id
                    ],
                )
                .map(|_| ())
            })
            .await
    }

    /// Tira o trabalho, sem esperar.
    pub fn remove(&self, id: i64) {
        self.lib.enqueue(move |c| {
            warn_on_error(c.execute("DELETE FROM upload_jobs WHERE id = ?1", [id]));
        });
    }
}

fn warn_on_error(result: rusqlite::Result<usize>) {
    if let Err(error) = result {
        log::warn!("a biblioteca não gravou a fila de uploads: {error}");
    }
}

/// `None` para a linha que esta versão não lê.
fn job_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<Option<UploadJob>> {
    let state: String = row.get(3)?;
    let fault: Option<String> = row.get(4)?;
    let Some(state) = UploadState::from_tag(&state) else {
        return Ok(None);
    };
    Ok(Some(UploadJob {
        id: row.get(0)?,
        path: row.get(1)?,
        title: row.get(2)?,
        state,
        fault: fault.as_deref().and_then(UploadFault::from_tag),
        remote: UploadRemote {
            release_requested: row.get::<_, i64>(5)? != 0,
            release_id: row.get(6)?,
            track_id: row.get(7)?,
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Library;
    use crate::testing::block_on;

    fn open(dir: &std::path::Path) -> UploadStore {
        UploadStore::new(&Library::open(dir, "42").unwrap())
    }

    fn new(name: &str) -> NewUpload {
        NewUpload {
            path: format!("/music/{name}.flac"),
            title: name.into(),
        }
    }

    #[test]
    fn the_upload_queue_comes_back_with_its_checkpoints() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(dir.path());
        let added = block_on(store.add(vec![new("a"), new("b"), new("c")])).unwrap();
        assert_eq!(added.len(), 3);
        assert_eq!(added[0].title, "a");
        assert_eq!(added[0].path, "/music/a.flac");
        assert_eq!(added[0].state, UploadState::Waiting);
        assert_eq!(added[0].remote, UploadRemote::default());
        assert!(added[0].id < added[1].id && added[1].id < added[2].id);

        let remote = UploadRemote {
            release_requested: true,
            release_id: Some("500".into()),
            track_id: Some("900".into()),
        };
        block_on(store.checkpoint(added[0].id, remote.clone())).unwrap();
        // O estado não apaga o que o checkpoint gravou, e vice-versa.
        store.set_state(added[0].id, UploadState::Failed, Some(UploadFault::Network));
        store.set_state(added[1].id, UploadState::Paused, None);
        store.remove(added[2].id);
        // A leitura vem depois das escritas, na thread do banco.
        assert_eq!(block_on(store.jobs()).unwrap().len(), 2);
        drop(store);

        let store = open(dir.path());
        let jobs = block_on(store.jobs()).unwrap();
        assert_eq!(
            jobs,
            vec![
                UploadJob {
                    state: UploadState::Failed,
                    fault: Some(UploadFault::Network),
                    remote,
                    ..added[0].clone()
                },
                UploadJob {
                    state: UploadState::Paused,
                    ..added[1].clone()
                },
            ]
        );
        // Um id que saiu não volta a ser usado.
        let again = block_on(store.add(vec![new("d")])).unwrap();
        assert!(again[0].id > added[2].id);
        for fault in UploadFault::ALL {
            assert_eq!(UploadFault::from_tag(fault.tag()), Some(fault));
        }
    }
}
