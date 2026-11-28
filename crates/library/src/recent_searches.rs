//! As buscas recentes: os resultados que o usuário abriu pela busca, não o
//! texto digitado (como o TidalFast guarda). Ficam os últimos
//! [`RECENT_SEARCHES_CAP`]; abrir de novo um item o leva ao topo, sem
//! duplicar.

use rusqlite::{Connection, params};

use crate::{LibraryError, LibraryHandle};

/// Quantas buscas recentes ficam guardadas.
pub const RECENT_SEARCHES_CAP: usize = 12;

/// O tipo do resultado aberto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecentKind {
    Track,
    Album,
    Artist,
    Playlist,
    Video,
}

/// Um resultado aberto pela busca, com o que serve para mostrá-lo de novo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentSearch {
    pub kind: RecentKind,
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub cover: Option<String>,
}

impl RecentKind {
    fn tag(self) -> &'static str {
        match self {
            Self::Track => "track",
            Self::Album => "album",
            Self::Artist => "artist",
            Self::Playlist => "playlist",
            Self::Video => "video",
        }
    }

    fn from_tag(tag: &str) -> Option<Self> {
        Some(match tag {
            "track" => Self::Track,
            "album" => Self::Album,
            "artist" => Self::Artist,
            "playlist" => Self::Playlist,
            "video" => Self::Video,
            _ => return None,
        })
    }
}

/// Apaga a entrada antiga do mesmo item e põe a nova no fim (a linha de
/// maior `rowid` é a mais recente), depois corta o que passou do teto.
fn remember(conn: &mut Connection, item: &RecentSearch, opened_ms: i64) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    tx.execute(
        "DELETE FROM recent_searches WHERE kind = ?1 AND id = ?2",
        params![item.kind.tag(), item.id],
    )?;
    tx.execute(
        "INSERT INTO recent_searches (kind, id, title, subtitle, cover, opened_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            item.kind.tag(),
            item.id,
            item.title,
            item.subtitle,
            item.cover,
            opened_ms
        ],
    )?;
    tx.execute(
        "DELETE FROM recent_searches WHERE rowid NOT IN (
            SELECT rowid FROM recent_searches ORDER BY rowid DESC LIMIT ?1
        )",
        [RECENT_SEARCHES_CAP as i64],
    )?;
    tx.commit()
}

fn recent(conn: &Connection) -> rusqlite::Result<Vec<RecentSearch>> {
    let mut stmt = conn.prepare(
        "SELECT kind, id, title, subtitle, cover FROM recent_searches
         ORDER BY rowid DESC LIMIT ?1",
    )?;
    let rows = stmt.query_map([RECENT_SEARCHES_CAP as i64], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, Option<String>>(4)?,
        ))
    })?;
    let mut list = Vec::new();
    for row in rows {
        let (kind, id, title, subtitle, cover) = row?;
        if let Some(kind) = RecentKind::from_tag(&kind) {
            list.push(RecentSearch {
                kind,
                id,
                title,
                subtitle,
                cover,
            });
        }
    }
    Ok(list)
}

impl LibraryHandle {
    /// Registra um resultado aberto: vai ao topo da lista, sem repetir.
    pub async fn remember_recent_search(
        &self,
        item: RecentSearch,
        opened_ms: i64,
    ) -> Result<(), LibraryError> {
        self.call(move |conn| remember(conn, &item, opened_ms))
            .await
    }

    /// As buscas recentes, a mais recente primeiro.
    pub async fn recent_searches(&self) -> Result<Vec<RecentSearch>, LibraryError> {
        self.call(|conn| recent(conn)).await
    }

    /// Apaga as buscas recentes.
    pub async fn clear_recent_searches(&self) -> Result<(), LibraryError> {
        self.call(|conn| conn.execute("DELETE FROM recent_searches", []).map(|_| ()))
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Library;
    use crate::testing::block_on;

    fn album(id: u64) -> RecentSearch {
        RecentSearch {
            kind: RecentKind::Album,
            id: id.to_string(),
            title: format!("Álbum {id}"),
            subtitle: "Artista".into(),
            cover: None,
        }
    }

    fn ids(list: &[RecentSearch]) -> Vec<String> {
        list.iter().map(|item| item.id.clone()).collect()
    }

    #[test]
    fn opening_a_search_result_again_moves_it_to_the_top() {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open(dir.path(), "42").unwrap();
        for (ms, id) in [(1, 1), (2, 2), (3, 3)] {
            block_on(lib.remember_recent_search(album(id), ms)).unwrap();
        }
        assert_eq!(
            ids(&block_on(lib.recent_searches()).unwrap()),
            ["3", "2", "1"]
        );

        block_on(lib.remember_recent_search(album(1), 4)).unwrap();

        let list = block_on(lib.recent_searches()).unwrap();
        assert_eq!(ids(&list), ["1", "3", "2"]);
        assert_eq!(list[0], album(1));
    }

    #[test]
    fn only_twelve_recent_searches_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open(dir.path(), "42").unwrap();
        for id in 1..=15 {
            block_on(lib.remember_recent_search(album(id), id as i64)).unwrap();
        }

        let list = block_on(lib.recent_searches()).unwrap();
        assert_eq!(list.len(), RECENT_SEARCHES_CAP);
        assert_eq!(list.len(), 12);
        let expected: Vec<String> = (4..=15).rev().map(|id| id.to_string()).collect();
        assert_eq!(ids(&list), expected);
    }
}
