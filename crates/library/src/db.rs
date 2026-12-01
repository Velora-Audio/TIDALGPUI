use crate::LibraryError;
use rusqlite::Connection;
use rusqlite_migration::{M, Migrations};
use std::path::Path;
use std::time::Duration;

type Job = Box<dyn FnOnce(&mut Connection) + Send>;

/// Migrações em ordem; o `user_version` do banco é quantas já rodaram.
/// Cada tarefa seguinte acrescenta a sua ao fim (nunca edita as antigas).
fn migrations() -> Migrations<'static> {
    Migrations::new(vec![
        M::up("CREATE TABLE meta (key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL) STRICT;"),
        M::up(
            "CREATE TABLE listens (
                id INTEGER PRIMARY KEY,
                account_id TEXT NOT NULL,
                track_id TEXT NOT NULL,
                title TEXT NOT NULL DEFAULT '',
                artists TEXT NOT NULL DEFAULT '[]',
                album_id TEXT NOT NULL DEFAULT '',
                album_title TEXT NOT NULL DEFAULT '',
                quality TEXT,
                duration_ms INTEGER NOT NULL,
                listened_ms INTEGER NOT NULL,
                completed INTEGER NOT NULL,
                streamed INTEGER NOT NULL,
                started_ms INTEGER NOT NULL,
                ended_ms INTEGER NOT NULL,
                origin TEXT NOT NULL CHECK (origin IN ('local', 'remote', 'both')),
                context TEXT NOT NULL DEFAULT ''
            ) STRICT;
            CREATE INDEX listens_history ON listens (streamed, started_ms DESC, id DESC);
            CREATE INDEX listens_track ON listens (track_id, started_ms);",
        ),
        M::up(
            "CREATE TABLE favorites (
                kind TEXT NOT NULL CHECK (kind IN ('track', 'album', 'artist', 'playlist', 'mix')),
                id TEXT NOT NULL,
                added_ms INTEGER NOT NULL DEFAULT 0,
                title TEXT NOT NULL DEFAULT '',
                subtitle TEXT NOT NULL DEFAULT '',
                cover TEXT,
                PRIMARY KEY (kind, id)
            ) STRICT;",
        ),
        M::up(
            "CREATE TABLE recent_searches (
                kind TEXT NOT NULL CHECK (kind IN ('track', 'album', 'artist', 'playlist', 'video')),
                id TEXT NOT NULL,
                title TEXT NOT NULL DEFAULT '',
                subtitle TEXT NOT NULL DEFAULT '',
                cover TEXT,
                opened_ms INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (kind, id)
            ) STRICT;",
        ),
        M::up(
            "CREATE TABLE downloads (
                track_id TEXT PRIMARY KEY NOT NULL,
                container TEXT NOT NULL CHECK (container IN ('flac', 'mp4')),
                codec TEXT NOT NULL,
                quality TEXT NOT NULL,
                size INTEGER NOT NULL,
                file TEXT NOT NULL,
                title TEXT NOT NULL DEFAULT '',
                artists TEXT NOT NULL DEFAULT '[]',
                album_id TEXT NOT NULL DEFAULT '',
                album_title TEXT NOT NULL DEFAULT '',
                cover TEXT,
                duration_ms INTEGER NOT NULL DEFAULT 0,
                created_ms INTEGER NOT NULL
            ) STRICT;
            CREATE TABLE download_contexts (
                kind TEXT NOT NULL CHECK (kind IN ('album', 'playlist', 'mix', 'track')),
                id TEXT NOT NULL,
                track_id TEXT NOT NULL REFERENCES downloads (track_id) ON DELETE CASCADE,
                PRIMARY KEY (kind, id, track_id)
            ) STRICT;
            CREATE INDEX download_contexts_track ON download_contexts (track_id);",
        ),
        M::up(
            "CREATE TABLE download_jobs (
                seq INTEGER PRIMARY KEY,
                track_id TEXT NOT NULL UNIQUE,
                quality TEXT NOT NULL,
                contexts TEXT NOT NULL DEFAULT '[]',
                state TEXT NOT NULL CHECK (state IN ('waiting', 'active', 'paused', 'failed')),
                attempts INTEGER NOT NULL DEFAULT 0,
                error TEXT,
                next_attempt_ms INTEGER NOT NULL DEFAULT 0,
                title TEXT NOT NULL DEFAULT '',
                artists TEXT NOT NULL DEFAULT '[]',
                album_id TEXT NOT NULL DEFAULT '',
                album_title TEXT NOT NULL DEFAULT '',
                cover TEXT,
                duration_ms INTEGER NOT NULL DEFAULT 0
            ) STRICT;
            CREATE TABLE kept_collections (
                kind TEXT NOT NULL CHECK (kind IN ('album', 'playlist', 'mix')),
                id TEXT NOT NULL,
                title TEXT NOT NULL DEFAULT '',
                synced_ms INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (kind, id)
            ) STRICT;",
        ),
        M::up(
            "ALTER TABLE downloads ADD COLUMN explicit INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE downloads ADD COLUMN ai INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE download_jobs ADD COLUMN explicit INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE download_jobs ADD COLUMN ai INTEGER NOT NULL DEFAULT 0;",
        ),
        M::up(
            "ALTER TABLE download_contexts ADD COLUMN position INTEGER NOT NULL DEFAULT 0;",
        ),
        // (I3) Os ids dos artistas da cópia guardada: sem eles, a faixa
        // baixada perdia o bloqueio de artista (o motor bloqueia por id),
        // o menu da barra perdia o catálogo e a listen saía sem os ids.
        // Linhas antigas leem `'[]'` (o comportamento de antes).
        M::up(
            "ALTER TABLE downloads ADD COLUMN artist_ids TEXT NOT NULL DEFAULT '[]';
             ALTER TABLE download_jobs ADD COLUMN artist_ids TEXT NOT NULL DEFAULT '[]';",
        ),
        // A fila de uploads. `AUTOINCREMENT`: um id que saiu não volta, e a
        // resposta atrasada de um trabalho apagado não cai em outro.
        M::up(
            "CREATE TABLE upload_jobs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                path TEXT NOT NULL,
                title TEXT NOT NULL DEFAULT '',
                state TEXT NOT NULL CHECK (state IN
                    ('waiting', 'paused', 'failed', 'done', 'cancelled')),
                error TEXT,
                release_requested INTEGER NOT NULL DEFAULT 0,
                release_id TEXT,
                track_id TEXT
            ) STRICT;",
        ),
        // O carimbo de cada linha de favoritos: a sincronização só apaga o
        // mais velho que o seu início — uma escrita confirmada no meio do
        // voo sobrevive. Linha antiga lê `0` (o comportamento de antes:
        // sai no primeiro commit).
        M::up("ALTER TABLE favorites ADD COLUMN synced_at INTEGER NOT NULL DEFAULT 0;"),
    ])
}

fn supported_version() -> u32 {
    // `Migrations` não expõe a contagem; o teste de idempotência confere que bate.
    MIGRATION_COUNT
}
const MIGRATION_COUNT: u32 = 11;

/// Ponto de entrada: abre (e migra) o banco de uma conta.
pub struct Library;

/// Cópia barata e `Send + Sync` do acesso ao banco da conta; a thread do
/// banco termina quando a última cópia é descartada.
#[derive(Clone)]
pub struct LibraryHandle {
    jobs: std::sync::mpsc::Sender<Job>,
    account: std::sync::Arc<str>,
}

/// Mesmo critério do cache de snapshots do app: id numérico em hex, outro
/// formato em hex dos bytes (sempre seguro para o sistema de arquivos).
pub(crate) fn hex_account_id(account_id: &str) -> String {
    match account_id.parse::<u64>() {
        Ok(id) => format!("{id:x}"),
        Err(_) => account_id.bytes().map(|b| format!("{b:02x}")).collect(),
    }
}

impl Library {
    /// Abre `<dir>/<hex(conta)>.sqlite`, migra e sobe a thread do banco.
    /// Bloqueia só o tempo de abrir/migrar: chame de uma thread de fundo.
    pub fn open(dir: &Path, account_id: &str) -> Result<LibraryHandle, LibraryError> {
        let file = format!("{}.sqlite", hex_account_id(account_id));
        let sqlite = |e: rusqlite::Error| LibraryError::Sqlite {
            file: file.clone(),
            reason: e.to_string(),
        };
        std::fs::create_dir_all(dir).map_err(|e| LibraryError::Io {
            file: file.clone(),
            reason: e.kind().to_string(),
        })?;
        let mut conn = Connection::open(dir.join(&file)).map_err(sqlite)?;
        conn.busy_timeout(Duration::from_secs(5)).map_err(sqlite)?;

        // Antes de qualquer escrita (WAL inclusive): banco mais novo fica intacto.
        let found: u32 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(sqlite)?;
        if found > supported_version() {
            return Err(LibraryError::NewerSchema {
                file,
                found,
                supported: supported_version(),
            });
        }

        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(sqlite)?;
        conn.pragma_update(None, "synchronous", "NORMAL")
            .map_err(sqlite)?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(sqlite)?;
        migrations()
            .to_latest(&mut conn)
            .map_err(|e| LibraryError::Sqlite {
                file: file.clone(),
                reason: e.to_string(),
            })?;

        let (jobs, rx) = std::sync::mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("library-db".into())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    job(&mut conn);
                }
            })
            .map_err(|e| LibraryError::Io {
                file: file.clone(),
                reason: e.kind().to_string(),
            })?;
        Ok(LibraryHandle {
            jobs,
            account: account_id.into(),
        })
    }
}

impl LibraryHandle {
    /// A conta dona deste banco.
    pub fn account_id(&self) -> &str {
        &self.account
    }

    /// Entra na fila da thread do banco sem esperar resposta (a ordem com as
    /// chamadas seguintes é preservada).
    pub(crate) fn enqueue(&self, job: impl FnOnce(&mut Connection) + Send + 'static) {
        let _ = self.jobs.send(Box::new(job));
    }

    /// Roda `job` na thread do banco e espera o resultado sem bloquear.
    pub async fn call<T, F>(&self, job: F) -> Result<T, LibraryError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T, rusqlite::Error> + Send + 'static,
    {
        let (reply, answer) = async_channel::bounded(1);
        self.jobs
            .send(Box::new(move |conn| {
                let _ = reply.send_blocking(job(conn));
            }))
            .map_err(|_| LibraryError::Closed)?;
        answer
            .recv()
            .await
            .map_err(|_| LibraryError::Closed)?
            .map_err(|e| LibraryError::Sqlite {
                file: "biblioteca".into(),
                reason: e.to_string(),
            })
    }

    pub async fn schema_version(&self) -> Result<u32, LibraryError> {
        self.call(|c| c.query_row("PRAGMA user_version", [], |r| r.get(0)))
            .await
    }

    pub async fn set_meta(&self, key: &str, value: &str) -> Result<(), LibraryError> {
        let (key, value) = (key.to_owned(), value.to_owned());
        self.call(move |c| {
            c.execute(
                "INSERT INTO meta (key, value) VALUES (?1, ?2) \
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [key, value],
            )
            .map(|_| ())
        })
        .await
    }

    pub async fn meta(&self, key: &str) -> Result<Option<String>, LibraryError> {
        let key = key.to_owned();
        self.call(move |c| {
            use rusqlite::OptionalExtension;
            c.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
                .optional()
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use std::sync::Arc;
    use std::task::{Context, Poll, Wake, Waker};
    use std::time::{Duration, Instant};

    struct Unpark(std::thread::Thread);
    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }

    fn block_on<F: Future>(fut: F) -> F::Output {
        let mut fut = Box::pin(fut);
        let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
        let mut cx = Context::from_waker(&waker);
        loop {
            if let Poll::Ready(v) = fut.as_mut().poll(&mut cx) {
                return v;
            }
            std::thread::park();
        }
    }

    #[test]
    fn migrations_apply_from_empty_and_are_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let first = Library::open(dir.path(), "42").unwrap();
        let v1 = block_on(first.schema_version()).unwrap();
        assert_eq!(v1, MIGRATION_COUNT);
        block_on(first.set_meta("k", "v")).unwrap();
        let mode = block_on(
            first.call(|c| c.query_row("PRAGMA journal_mode", [], |r| r.get::<_, String>(0))),
        )
        .unwrap();
        assert_eq!(mode, "wal");
        let fk = block_on(
            first.call(|c| c.query_row("PRAGMA foreign_keys", [], |r| r.get::<_, i64>(0))),
        )
        .unwrap();
        assert_eq!(fk, 1);
        drop(first);

        let second = Library::open(dir.path(), "42").unwrap();
        assert_eq!(block_on(second.schema_version()).unwrap(), v1);
        assert_eq!(block_on(second.meta("k")).unwrap().as_deref(), Some("v"));
        assert!(dir.path().join("2a.sqlite").exists());
    }

    #[test]
    fn a_database_from_a_newer_version_is_refused_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("2a.sqlite");
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch("CREATE TABLE futuro(x); PRAGMA user_version = 9999;")
                .unwrap();
        }
        let before = std::fs::read(&path).unwrap();
        let err = match Library::open(dir.path(), "42") {
            Ok(_) => panic!("deveria recusar"),
            Err(e) => e,
        };
        assert!(
            matches!(err, LibraryError::NewerSchema { found: 9999, .. }),
            "{err:?}"
        );
        assert!(!err.to_string().contains(dir.path().to_str().unwrap()));
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert!(!dir.path().join("2a.sqlite-wal").exists());
    }

    #[test]
    fn two_accounts_never_see_each_others_rows() {
        let dir = tempfile::tempdir().unwrap();
        let a = Library::open(dir.path(), "1").unwrap();
        let b = Library::open(dir.path(), "2").unwrap();
        block_on(a.set_meta("dono", "a")).unwrap();
        assert_eq!(block_on(b.meta("dono")).unwrap(), None);
        block_on(b.set_meta("dono", "b")).unwrap();
        assert_eq!(block_on(a.meta("dono")).unwrap().as_deref(), Some("a"));
        assert_eq!(block_on(b.meta("dono")).unwrap().as_deref(), Some("b"));
    }

    #[test]
    fn calls_never_block_the_caller_thread() {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open(dir.path(), "1").unwrap();
        let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
        let mut cx = Context::from_waker(&waker);
        let started = Instant::now();
        let mut slow = Box::pin(lib.call(|_| {
            std::thread::sleep(Duration::from_millis(400));
            Ok(7)
        }));
        assert!(slow.as_mut().poll(&mut cx).is_pending());
        assert!(started.elapsed() < Duration::from_millis(150));
        assert_eq!(block_on(slow).unwrap(), 7);
        assert!(started.elapsed() >= Duration::from_millis(400));
    }
}
