//! Escutas: cada vez que uma faixa foi ouvida, com o que o histórico e as
//! estatísticas precisam (faixa, artistas, álbum, qualidade, tempo ouvido,
//! de onde veio o registro). Uma escuta é uma linha; o mesmo play visto
//! pelo relatório local e pelo TIDAL é uma linha só.

use std::path::{Path, PathBuf};

use jiff::tz::TimeZone;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Deserialize;

use crate::stats::{StatsQuery, StatsReport};
use crate::{LibraryError, LibraryHandle};

/// Um play conta como stream depois disso, ou na metade de uma faixa mais
/// curta (a regra do TIDAL, a mesma do play report).
pub const STREAM_AFTER_MS: u64 = 30_000;
/// Dois registros da mesma faixa de fontes diferentes, com início a essa
/// distância um do outro, são o mesmo play (`SAME_PLAY`).
pub const SAME_PLAY_MS: i64 = 60_000;

/// Teto do histórico (como o `HISTORY_LIMIT = 5000` do Talune): o banco
/// da conta não cresce para sempre; o que passa disso sai (o mais antigo).
pub const HISTORY_LIMIT: i64 = 5000;

/// Apaga o que passa do teto (as mais antigas primeiro), na transação
/// vigente.
fn prune_over_limit(tx: &Connection) -> rusqlite::Result<()> {
    tx.execute(
        "DELETE FROM listens WHERE id NOT IN \
         (SELECT id FROM listens ORDER BY started_ms DESC, id DESC LIMIT ?1)",
        [HISTORY_LIMIT],
    )?;
    Ok(())
}

/// A regra de stream: `listened_ms` de uma faixa de `duration_ms`.
pub fn is_stream(listened_ms: u64, duration_ms: u32) -> bool {
    listened_ms > 0
        && (listened_ms >= STREAM_AFTER_MS
            || (duration_ms > 0 && listened_ms * 2 >= u64::from(duration_ms)))
}

/// Quem está registrando a escuta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListenSource {
    /// O relatório de reprodução deste app.
    Local,
    /// O histórico do TIDAL (outros apps, ou este mesmo visto de lá).
    Remote,
}

/// De onde a linha veio: uma fonte, ou as duas já unidas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListenOrigin {
    Local,
    Remote,
    Both,
}

/// Uma escuta a registrar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewListen {
    pub track_id: String,
    /// Vazio quando desconhecido (linhas importadas do JSONL antigo).
    pub title: String,
    /// `(id, nome)`; o id é vazio quando desconhecido.
    pub artists: Vec<(String, String)>,
    pub album_id: String,
    pub album_title: String,
    /// `LOW`, `HIGH`, `LOSSLESS`, `HI_RES_LOSSLESS`…
    pub quality: Option<String>,
    pub duration_ms: u32,
    /// O que foi de fato ouvido. Uma fonte que não sabe (o histórico do
    /// TIDAL) manda a duração da faixa: para o TIDAL, estar lá é ter contado.
    pub listened_ms: u64,
    pub completed: bool,
    /// Unix ms.
    pub started_ms: i64,
    pub ended_ms: i64,
    pub source: ListenSource,
    /// `QueueView.context_uri` de onde tocou; vazio = desconhecido.
    pub context: String,
}

/// Uma escuta guardada.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listen {
    pub id: i64,
    pub account_id: String,
    pub track_id: String,
    pub title: String,
    pub artists: Vec<(String, String)>,
    pub album_id: String,
    pub album_title: String,
    pub quality: Option<String>,
    pub duration_ms: u32,
    pub listened_ms: u64,
    pub completed: bool,
    pub started_ms: i64,
    pub ended_ms: i64,
    pub origin: ListenOrigin,
    pub context: String,
}

impl Listen {
    pub fn is_stream(&self) -> bool {
        is_stream(self.listened_ms, self.duration_ms)
    }

    /// O dia em que a escuta começou, no fuso `tz` ("Nov 28, 2026").
    pub fn started_on(&self, tz: &TimeZone) -> String {
        jiff::Timestamp::from_millisecond(self.started_ms)
            .map(|at| {
                at.to_zoned_datetime(tz.clone())
                    .date()
                    .strftime("%b %-d, %Y")
                    .to_string()
            })
            .unwrap_or_default()
    }
}

/// O que `record_listen` fez.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListenOutcome {
    Inserted(i64),
    /// O mesmo play já estava lá, visto pela outra fonte: as duas viraram
    /// uma linha (`origin = Both`).
    Merged(i64),
}

/// Onde a próxima página do histórico recomeça.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryCursor {
    started_ms: i64,
    id: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryPage {
    /// Mais nova primeiro.
    pub items: Vec<Listen>,
    /// `None` na última página.
    pub next: Option<HistoryCursor>,
}

const COLUMNS: &str = "id, account_id, track_id, title, artists, album_id, album_title, quality, \
     duration_ms, listened_ms, completed, started_ms, ended_ms, origin, context";

impl ListenOrigin {
    fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Remote => "remote",
            Self::Both => "both",
        }
    }

    fn parse(text: &str) -> Self {
        match text {
            "remote" => Self::Remote,
            "both" => Self::Both,
            _ => Self::Local,
        }
    }
}

fn row_to_listen(row: &Row<'_>) -> rusqlite::Result<Listen> {
    let artists: String = row.get(4)?;
    let origin: String = row.get(13)?;
    Ok(Listen {
        id: row.get(0)?,
        account_id: row.get(1)?,
        track_id: row.get(2)?,
        title: row.get(3)?,
        artists: serde_json::from_str(&artists).unwrap_or_default(),
        album_id: row.get(5)?,
        album_title: row.get(6)?,
        quality: row.get(7)?,
        duration_ms: u32::try_from(row.get::<_, i64>(8)?).unwrap_or(0),
        listened_ms: u64::try_from(row.get::<_, i64>(9)?).unwrap_or(0),
        completed: row.get(10)?,
        started_ms: row.get(11)?,
        ended_ms: row.get(12)?,
        origin: ListenOrigin::parse(&origin),
        context: row.get(14)?,
    })
}

fn artists_json(artists: &[(String, String)]) -> String {
    serde_json::to_string(artists).unwrap_or_else(|_| "[]".into())
}

fn insert_row(
    tx: &Connection,
    account: &str,
    new: &NewListen,
    origin: ListenOrigin,
) -> rusqlite::Result<i64> {
    tx.execute(
        "INSERT INTO listens (account_id, track_id, title, artists, album_id, album_title, quality, \
         duration_ms, listened_ms, completed, streamed, started_ms, ended_ms, origin, context) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            account,
            new.track_id,
            new.title,
            artists_json(&new.artists),
            new.album_id,
            new.album_title,
            new.quality,
            i64::from(new.duration_ms),
            i64::try_from(new.listened_ms).unwrap_or(i64::MAX),
            new.completed,
            is_stream(new.listened_ms, new.duration_ms),
            new.started_ms,
            new.ended_ms,
            origin.as_str(),
            new.context,
        ],
    )?;
    Ok(tx.last_insert_rowid())
}

/// Registra `new`; se a outra fonte já viu o mesmo play (mesma faixa, início
/// a até [`SAME_PLAY_MS`], ainda sem par), as duas viram uma linha. O pareamento
/// é um a um: uma linha `Both` não casa de novo, e duas escutas da mesma
/// fonte nunca se unem.
fn record(
    conn: &mut Connection,
    account: &str,
    new: &NewListen,
) -> rusqlite::Result<ListenOutcome> {
    let tx = conn.transaction()?;
    let (own, other) = match new.source {
        ListenSource::Local => (ListenOrigin::Local, ListenOrigin::Remote),
        ListenSource::Remote => (ListenOrigin::Remote, ListenOrigin::Local),
    };
    let partner = tx
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM listens WHERE track_id = ?1 AND origin = ?2 \
                 AND abs(started_ms - ?3) <= ?4 ORDER BY abs(started_ms - ?3), id LIMIT 1"
            ),
            params![new.track_id, other.as_str(), new.started_ms, SAME_PLAY_MS],
            row_to_listen,
        )
        .optional()?;
    let outcome = match partner {
        None => {
            let id = insert_row(&tx, account, new, own)?;
            prune_over_limit(&tx)?;
            ListenOutcome::Inserted(id)
        }
        Some(existing) => {
            // O local é quem sabe o que foi ouvido de fato; o TIDAL, não.
            let local_wins = new.source == ListenSource::Local;
            let keep = |old: &str, new: &str| {
                if old.is_empty() {
                    new.to_owned()
                } else {
                    old.to_owned()
                }
            };
            let artists = if existing.artists.is_empty() {
                &new.artists
            } else {
                &existing.artists
            };
            let (listened, completed, started, ended, context) = if local_wins {
                (
                    new.listened_ms,
                    new.completed,
                    new.started_ms,
                    new.ended_ms,
                    new.context.clone(),
                )
            } else {
                (
                    existing.listened_ms,
                    existing.completed,
                    existing.started_ms,
                    existing.ended_ms,
                    existing.context.clone(),
                )
            };
            let duration = if existing.duration_ms == 0 {
                new.duration_ms
            } else {
                existing.duration_ms
            };
            tx.execute(
                "UPDATE listens SET title = ?1, artists = ?2, album_id = ?3, album_title = ?4, \
                 quality = ?5, duration_ms = ?6, listened_ms = ?7, completed = ?8, streamed = ?9, \
                 started_ms = ?10, ended_ms = ?11, origin = 'both', context = ?12 WHERE id = ?13",
                params![
                    keep(&existing.title, &new.title),
                    artists_json(artists),
                    keep(&existing.album_id, &new.album_id),
                    keep(&existing.album_title, &new.album_title),
                    existing.quality.clone().or_else(|| new.quality.clone()),
                    i64::from(duration),
                    i64::try_from(listened).unwrap_or(i64::MAX),
                    completed,
                    is_stream(listened, duration),
                    started,
                    ended,
                    context,
                    existing.id,
                ],
            )?;
            ListenOutcome::Merged(existing.id)
        }
    };
    tx.commit()?;
    Ok(outcome)
}

/// Uma linha do `listens.jsonl` antigo (campos curtos; só estes existiam).
#[derive(Deserialize)]
struct OldRecord {
    t: i64,
    l: u64,
    #[serde(default)]
    d: u32,
    #[serde(default)]
    c: bool,
    tr: String,
    #[serde(default)]
    cx: String,
}

const IMPORT_MARK: &str = "listens_jsonl_imported";

/// `Ok(Err(kind))` é falha de leitura do arquivo; `Ok(Ok(None))`, já importado.
fn import(
    conn: &mut Connection,
    account: &str,
    path: &Path,
) -> rusqlite::Result<Result<Option<usize>, std::io::ErrorKind>> {
    // O log antigo aposentou-se noutra conta (`<log>.imported` existe): um
    // `listens.jsonl` novo é resto dela, escrito sem biblioteca aberta, e
    // importá-lo aqui misturaria as contas (I4). A marca no banco é por
    // conta e não barra isso sozinha.
    if PathBuf::from(format!("{}.imported", path.display())).exists() {
        return Ok(Ok(None));
    }
    let tx = conn.transaction()?;
    let marked: Option<String> = tx
        .query_row(
            "SELECT value FROM meta WHERE key = ?1",
            [IMPORT_MARK],
            |r| r.get(0),
        )
        .optional()?;
    if marked.is_some() {
        return Ok(Ok(None));
    }
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Ok(Some(0))),
        Err(e) => return Ok(Err(e.kind())),
    };
    let mut count = 0;
    for line in bytes.split(|b| *b == b'\n') {
        let Ok(old) = serde_json::from_slice::<OldRecord>(line) else {
            continue; // linha rasgada, vazia ou de outra coisa
        };
        if old.tr.is_empty() {
            continue;
        }
        let new = NewListen {
            track_id: old.tr,
            title: String::new(),
            artists: Vec::new(),
            album_id: String::new(),
            album_title: String::new(),
            quality: None,
            duration_ms: old.d,
            listened_ms: old.l,
            completed: old.c,
            started_ms: old.t,
            ended_ms: old.t.saturating_add(i64::try_from(old.l).unwrap_or(0)),
            source: ListenSource::Local,
            context: old.cx,
        };
        insert_row(&tx, account, &new, ListenOrigin::Local)?;
        count += 1;
    }
    prune_over_limit(&tx)?;
    tx.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2)",
        params![IMPORT_MARK, count.to_string()],
    )?;
    tx.commit()?;
    Ok(Ok(Some(count)))
}

impl LibraryHandle {
    /// Registra uma escuta, unindo-a ao mesmo play da outra fonte se houver.
    pub async fn record_listen(&self, listen: NewListen) -> Result<ListenOutcome, LibraryError> {
        let account = self.account_id().to_owned();
        self.call(move |c| record(c, &account, &listen)).await
    }

    /// Como [`Self::record_listen`], sem esperar: entra na fila da thread do
    /// banco (a ordem é preservada) e uma falha vai para o log.
    pub fn record_listen_detached(&self, listen: NewListen) {
        let account = self.account_id().to_owned();
        self.enqueue(move |c| {
            if let Err(error) = record(c, &account, &listen) {
                log::warn!("não foi possível gravar a escuta na biblioteca: {error}");
            }
        });
    }

    /// O histórico: só streams, mais novos primeiro, `limit` por página.
    /// Escutas curtas ficam de fora (mas contam no tempo ouvido).
    pub async fn history(
        &self,
        after: Option<HistoryCursor>,
        limit: usize,
    ) -> Result<HistoryPage, LibraryError> {
        let fetch = i64::try_from(limit.saturating_add(1)).unwrap_or(i64::MAX);
        let mut items = self
            .call(move |c| {
                let mut statement = c.prepare(&format!(
                    "SELECT {COLUMNS} FROM listens WHERE streamed = 1 \
                     AND (?1 IS NULL OR started_ms < ?1 OR (started_ms = ?1 AND id < ?2)) \
                     ORDER BY started_ms DESC, id DESC LIMIT ?3"
                ))?;
                statement
                    .query_map(
                        params![after.map(|a| a.started_ms), after.map(|a| a.id), fetch],
                        row_to_listen,
                    )?
                    .collect::<rusqlite::Result<Vec<_>>>()
            })
            .await?;
        let next = if items.len() > limit {
            items.truncate(limit);
            items.last().map(|last| HistoryCursor {
                started_ms: last.started_ms,
                id: last.id,
            })
        } else {
            None
        };
        Ok(HistoryPage { items, next })
    }

    /// Apaga todas as escutas guardadas ("Clear history"). A marca da
    /// importação do log antigo fica: ele não volta.
    pub async fn clear_listens(&self) -> Result<(), LibraryError> {
        self.call(|c| c.execute("DELETE FROM listens", []).map(|_| ()))
            .await
    }

    /// Importa o `listens.jsonl` antigo, uma vez por conta: `None` se já foi
    /// importado antes — ou se outra conta já o aposentou (`<log>.imported`
    /// existe; importar aqui misturaria as contas) —, `Some(n)` com as
    /// linhas lidas. Linha rasgada ou ilegível é pulada. Arquivo ausente
    /// não deixa marca.
    pub async fn import_listens_jsonl(&self, path: &Path) -> Result<Option<usize>, LibraryError> {
        let account = self.account_id().to_owned();
        let path = path.to_owned();
        self.call(move |c| import(c, &account, &path))
            .await?
            .map_err(|kind| LibraryError::Io {
                file: "listens.jsonl".into(),
                reason: kind.to_string(),
            })
    }

    /// O relatório de estatísticas no fuso do computador.
    pub async fn stats(&self, query: StatsQuery) -> Result<StatsReport, LibraryError> {
        let now_ms = jiff::Timestamp::now().as_millisecond();
        self.stats_at(query, now_ms, TimeZone::system()).await
    }

    /// O relatório como em `now_ms` no fuso `tz` (relógio explícito, para testes).
    /// Lê toda a tabela: tempo ouvido conta toda escuta, stream ou não.
    pub async fn stats_at(
        &self,
        query: StatsQuery,
        now_ms: i64,
        tz: TimeZone,
    ) -> Result<StatsReport, LibraryError> {
        let rows = self
            .call(|c| {
                let mut statement = c.prepare(&format!("SELECT {COLUMNS} FROM listens"))?;
                statement
                    .query_map([], row_to_listen)?
                    .collect::<rusqlite::Result<Vec<_>>>()
            })
            .await?;
        Ok(crate::stats::report(&rows, &query, now_ms, &tz))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Library;
    use crate::stats::{Granularity, StatsRange};
    use crate::testing::block_on;

    const T0: i64 = 1_791_763_200_000;

    fn new_listen(
        track: &str,
        started_ms: i64,
        listened_s: u64,
        source: ListenSource,
    ) -> NewListen {
        NewListen {
            track_id: track.into(),
            title: format!("Song {track}"),
            artists: vec![
                ("10".into(), "Artist A".into()),
                ("11".into(), "Artist B".into()),
            ],
            album_id: "90".into(),
            album_title: "The Album".into(),
            quality: Some("LOSSLESS".into()),
            duration_ms: 200_000,
            listened_ms: listened_s * 1000,
            completed: listened_s >= 190,
            started_ms,
            ended_ms: started_ms + (listened_s * 1000) as i64,
            source,
            context: "tidal:album:90".into(),
        }
    }

    fn open(dir: &std::path::Path) -> LibraryHandle {
        Library::open(dir, "42").unwrap()
    }

    fn all(lib: &LibraryHandle) -> Vec<Listen> {
        block_on(lib.history(None, 100)).unwrap().items
    }

    #[test]
    fn a_listen_is_stored_with_track_artists_album_and_account() {
        let dir = tempfile::tempdir().unwrap();
        let lib = open(dir.path());
        let outcome =
            block_on(lib.record_listen(new_listen("7", T0, 200, ListenSource::Local))).unwrap();
        assert!(matches!(outcome, ListenOutcome::Inserted(_)));

        let rows = all(&lib);
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row.account_id, "42");
        assert_eq!(row.track_id, "7");
        assert_eq!(row.title, "Song 7");
        assert_eq!(
            row.artists,
            vec![
                ("10".to_string(), "Artist A".to_string()),
                ("11".to_string(), "Artist B".to_string())
            ]
        );
        assert_eq!(
            (row.album_id.as_str(), row.album_title.as_str()),
            ("90", "The Album")
        );
        assert_eq!(row.quality.as_deref(), Some("LOSSLESS"));
        assert_eq!((row.duration_ms, row.listened_ms), (200_000, 200_000));
        assert!(row.completed);
        assert_eq!((row.started_ms, row.ended_ms), (T0, T0 + 200_000));
        assert_eq!(row.origin, ListenOrigin::Local);
        assert_eq!(row.context, "tidal:album:90");
        // Sobrevive a reabrir o banco.
        drop(lib);
        assert_eq!(all(&open(dir.path())), rows);
    }

    #[test]
    fn the_jsonl_log_is_imported_once_and_torn_lines_are_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("listens.jsonl");
        let good_a = format!(
            r#"{{"t":{T0},"l":200000,"d":200000,"c":true,"s":true,"tr":"7","cx":"tidal:album:1"}}"#
        );
        let good_b = format!(
            r#"{{"t":{},"l":45000,"d":300000,"c":false,"s":true,"tr":"8"}}"#,
            T0 + 1000
        );
        let short = format!(
            r#"{{"t":{},"l":5000,"d":300000,"c":false,"s":false,"tr":"9"}}"#,
            T0 + 2000
        );
        // Uma linha de lixo no meio e uma rasgada (queda no meio da escrita) no fim.
        let text = format!("{good_a}\nnot json at all\n{good_b}\n{short}\n{{\"t\":5,\"l\"");
        std::fs::write(&log, text).unwrap();

        let lib = open(dir.path());
        assert_eq!(block_on(lib.import_listens_jsonl(&log)).unwrap(), Some(3));
        let rows = all(&lib);
        // O play curto entra na tabela mas não no histórico.
        assert_eq!(
            rows.iter().map(|r| r.track_id.as_str()).collect::<Vec<_>>(),
            ["8", "7"]
        );
        assert_eq!(rows[1].account_id, "42");
        assert_eq!(rows[1].context, "tidal:album:1");
        assert_eq!(rows[1].title, "");
        assert_eq!(rows[1].origin, ListenOrigin::Local);

        // Nunca importa duas vezes: nem de novo, nem com linhas novas, nem reaberto.
        assert_eq!(block_on(lib.import_listens_jsonl(&log)).unwrap(), None);
        let more = format!("{}\n{good_a}\n", std::fs::read_to_string(&log).unwrap());
        std::fs::write(&log, more).unwrap();
        assert_eq!(block_on(lib.import_listens_jsonl(&log)).unwrap(), None);
        drop(lib);
        let again = open(dir.path());
        assert_eq!(block_on(again.import_listens_jsonl(&log)).unwrap(), None);
        assert_eq!(all(&again).len(), 2);
        let all_time = block_on(again.stats_at(StatsQuery::default(), T0, TimeZone::UTC)).unwrap();
        assert_eq!(all_time.totals.listens, 3);

        // Sem arquivo não há o que importar, e nada fica marcado.
        let other = tempfile::tempdir().unwrap();
        let fresh = Library::open(other.path(), "7").unwrap();
        let missing = other.path().join("listens.jsonl");
        assert_eq!(
            block_on(fresh.import_listens_jsonl(&missing)).unwrap(),
            Some(0)
        );
        std::fs::write(&missing, format!("{good_a}\n")).unwrap();
        assert_eq!(
            block_on(fresh.import_listens_jsonl(&missing)).unwrap(),
            Some(1)
        );
    }

    #[test]
    fn import_skips_a_log_retired_by_another_account() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("listens.jsonl");
        let line = format!(r#"{{"t":{T0},"l":120000,"d":200000,"c":false,"s":true,"tr":"9"}}"#);
        std::fs::write(&log, format!("{line}\n")).unwrap();
        // Outra conta já aposentou o log antigo: o arquivo novo é resto
        // dela, escrito sem biblioteca aberta, e não entra nesta conta.
        std::fs::write(dir.path().join("listens.jsonl.imported"), "").unwrap();

        let lib = open(dir.path());
        assert_eq!(block_on(lib.import_listens_jsonl(&log)).unwrap(), None);
        assert!(all(&lib).is_empty());
    }

    #[test]
    fn short_listens_stay_out_of_history_but_count_listening_time() {
        let dir = tempfile::tempdir().unwrap();
        let lib = open(dir.path());
        // 10 s de uma faixa de 200 s: curta. 45 s: stream. 10 s de uma faixa
        // de 18 s: mais da metade, stream.
        let skipped = new_listen("1", T0, 10, ListenSource::Local);
        let played = new_listen("2", T0 + 60_000, 45, ListenSource::Local);
        let mut jingle = new_listen("3", T0 + 120_000, 10, ListenSource::Local);
        jingle.duration_ms = 18_000;
        for listen in [skipped, played, jingle] {
            block_on(lib.record_listen(listen)).unwrap();
        }

        let history = all(&lib);
        assert_eq!(
            history
                .iter()
                .map(|r| r.track_id.as_str())
                .collect::<Vec<_>>(),
            ["3", "2"]
        );
        let stats = block_on(lib.stats_at(
            StatsQuery {
                range: StatsRange::AllTime,
                granularity: Granularity::Day,
                top: 10,
            },
            T0 + 200_000,
            TimeZone::UTC,
        ))
        .unwrap();
        assert_eq!(stats.totals.listens, 3);
        assert_eq!(stats.totals.streams, 2);
        assert_eq!(stats.totals.listened_ms, 65_000);
    }

    #[test]
    fn a_play_reported_by_both_sources_within_a_minute_is_one_row() {
        let dir = tempfile::tempdir().unwrap();
        let lib = open(dir.path());
        // Local primeiro, o TIDAL 45 s depois (o relógio dele não é o nosso).
        let local = new_listen("7", T0, 120, ListenSource::Local);
        let id = match block_on(lib.record_listen(local)).unwrap() {
            ListenOutcome::Inserted(id) => id,
            other => panic!("{other:?}"),
        };
        let mut remote = new_listen("7", T0 + 45_000, 200, ListenSource::Remote);
        remote.title = String::new();
        assert_eq!(
            block_on(lib.record_listen(remote)).unwrap(),
            ListenOutcome::Merged(id)
        );
        let rows = all(&lib);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].origin, ListenOrigin::Both);
        // O que só o local sabe (tempo ouvido de verdade) prevalece.
        assert_eq!((rows[0].started_ms, rows[0].listened_ms), (T0, 120_000));
        assert_eq!(rows[0].title, "Song 7");

        // A ordem inversa dá o mesmo: remoto primeiro, local depois.
        let remote_first = new_listen("8", T0 + 500_000, 200, ListenSource::Remote);
        block_on(lib.record_listen(remote_first)).unwrap();
        let mut local_later = new_listen("8", T0 + 530_000, 90, ListenSource::Local);
        local_later.artists = vec![("10".into(), "Artist A".into())];
        assert!(matches!(
            block_on(lib.record_listen(local_later)).unwrap(),
            ListenOutcome::Merged(_)
        ));
        let rows = all(&lib);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].origin, ListenOrigin::Both);
        assert_eq!(rows[0].listened_ms, 90_000);
        assert_eq!(rows[0].started_ms, T0 + 530_000);

        // Outra faixa, ou mais de um minuto de distância, é outro play.
        block_on(lib.record_listen(new_listen("9", T0 + 1_000_000, 200, ListenSource::Local)))
            .unwrap();
        block_on(lib.record_listen(new_listen("9", T0 + 1_030_000, 200, ListenSource::Remote)))
            .unwrap();
        block_on(lib.record_listen(new_listen("5", T0 + 2_000_000, 200, ListenSource::Local)))
            .unwrap();
        block_on(lib.record_listen(new_listen("6", T0 + 2_010_000, 200, ListenSource::Remote)))
            .unwrap();
        block_on(lib.record_listen(new_listen("4", T0 + 3_000_000, 200, ListenSource::Local)))
            .unwrap();
        block_on(lib.record_listen(new_listen("4", T0 + 3_061_000, 200, ListenSource::Remote)))
            .unwrap();
        assert_eq!(all(&lib).len(), 2 + 1 + 2 + 2);
    }

    #[test]
    fn one_source_playing_twice_is_two_rows() {
        let dir = tempfile::tempdir().unwrap();
        let lib = open(dir.path());
        // O mesmo som duas vezes seguidas, vindo da mesma fonte: dois plays.
        block_on(lib.record_listen(new_listen("7", T0, 100, ListenSource::Local))).unwrap();
        block_on(lib.record_listen(new_listen("7", T0 + 20_000, 100, ListenSource::Local)))
            .unwrap();
        assert_eq!(all(&lib).len(), 2);
        block_on(lib.record_listen(new_listen("8", T0 + 400_000, 100, ListenSource::Remote)))
            .unwrap();
        block_on(lib.record_listen(new_listen("8", T0 + 420_000, 100, ListenSource::Remote)))
            .unwrap();
        assert_eq!(all(&lib).len(), 4);

        // Dois locais e dois remotos próximos: casam um a um, sem sobra.
        block_on(lib.record_listen(new_listen("9", T0 + 900_000, 100, ListenSource::Local)))
            .unwrap();
        block_on(lib.record_listen(new_listen("9", T0 + 910_000, 100, ListenSource::Local)))
            .unwrap();
        for at in [905_000, 915_000] {
            assert!(matches!(
                block_on(lib.record_listen(new_listen("9", T0 + at, 100, ListenSource::Remote)))
                    .unwrap(),
                ListenOutcome::Merged(_)
            ));
        }
        assert_eq!(all(&lib).len(), 6);
        // Um terceiro remoto já não tem com quem casar: é uma linha nova.
        assert!(matches!(
            block_on(lib.record_listen(new_listen("9", T0 + 920_000, 100, ListenSource::Remote)))
                .unwrap(),
            ListenOutcome::Inserted(_)
        ));
        assert_eq!(all(&lib).len(), 7);
    }

    /// R7-2: o histórico tem teto (como o `HISTORY_LIMIT = 5000` do
    /// Talune): passou disso, os mais antigos saem e os mais novos ficam.
    #[test]
    fn listens_podados_no_teto() {
        let dir = tempfile::tempdir().unwrap();
        let lib = open(dir.path());
        for i in 0..5_002 {
            let track = format!("faixa-{i:05}");
            block_on(lib.record_listen(new_listen(&track, T0 + i * 1000, 60, ListenSource::Local)))
                .unwrap();
        }
        let page = block_on(lib.history(None, 6_000)).unwrap();
        assert_eq!(page.items.len(), 5_000, "o histórico respeita o teto");
        assert_eq!(page.items[0].track_id, "faixa-05001", "a mais nova fica");
        assert_eq!(
            page.items[4_999].track_id, "faixa-00002",
            "as duas mais antigas saíram"
        );
    }
}
