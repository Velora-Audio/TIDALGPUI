//! Os favoritos da conta em cache: o que o coração mostra quando não há
//! rede. A sincronização com o TIDAL troca o conjunto inteiro de cada tipo
//! lido de uma vez, e só depois de uma leitura completa; uma sincronização
//! parcial ou falha não apaga nada. Antes da primeira sincronização
//! completa o estado é desconhecido, não "nenhum favorito".

use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension, params};
use tidalgpui_model::{AlbumId, ArtistId, FavoriteItem, MixId, PlaylistId, TrackId};

use crate::{LibraryError, LibraryHandle};

/// A marca em `meta` de que a conta já teve uma sincronização completa.
const SYNCED_KEY: &str = "favorites.synced";
/// A marca em `meta` de quando a última sincronização começou (Unix ms):
/// diz se o que está no banco é recente sem ler as linhas.
const LAST_SYNC_KEY: &str = "favorites.last_sync_ms";

/// Um favorito guardado, com o que serve para mostrá-lo sem rede. Sem o
/// que o TIDAL não mandou (um sync só de ids), os textos vêm vazios.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FavoriteRow {
    pub item: FavoriteItem,
    pub title: String,
    pub subtitle: String,
    pub cover: Option<String>,
    /// Quando foi favoritado (epoch ms); 0 quando o TIDAL não disse.
    pub added_ms: i64,
}

/// O que a biblioteca sabe dos favoritos da conta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FavoritesState {
    /// Nenhuma sincronização completa ainda.
    Unknown,
    /// Os favoritos da última sincronização completa (mais recentes primeiro).
    Known(Vec<FavoriteRow>),
}

/// Uma sincronização em montagem. Só o [`FavoritesSync::commit_detached`]
/// escreve; se ela cair antes (uma leitura falhou e a sincronização foi
/// abandonada), o banco fica como estava.
pub struct FavoritesSync {
    handle: LibraryHandle,
    reads: Vec<(&'static str, Vec<FavoriteRow>)>,
    /// Quando a sincronização começou (Unix ms): o carimbo das linhas que
    /// ela traz e o corte do que ela apaga.
    started_ms: i64,
}

/// Tipo e id de um item como ficam na tabela.
fn key(item: &FavoriteItem) -> (&'static str, String) {
    match item {
        FavoriteItem::Track(id) => ("track", id.0.to_string()),
        FavoriteItem::Album(id) => ("album", id.0.to_string()),
        FavoriteItem::Artist(id) => ("artist", id.0.to_string()),
        FavoriteItem::Playlist(id) => ("playlist", id.0.clone()),
        FavoriteItem::Mix(id) => ("mix", id.0.clone()),
    }
}

/// Uma linha do `SELECT` de favoritos vira [`FavoriteRow`]; `None` para
/// linha que não lê (um id que não é número, por exemplo).
fn favorite_row(
    kind: String,
    id: String,
    added_ms: i64,
    title: String,
    subtitle: String,
    cover: Option<String>,
) -> Option<FavoriteRow> {
    Some(FavoriteRow {
        item: item_of(&kind, &id)?,
        title,
        subtitle,
        cover,
        added_ms,
    })
}

/// Escapa os curingas do `LIKE` (`%`, `_` e o próprio `\`): o que foi
/// digitado casa literal.
fn escape_like(query: &str) -> String {
    let mut escaped = String::with_capacity(query.len());
    for c in query.chars() {
        if matches!(c, '%' | '_' | '\\') {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

/// O inverso de [`key`]; `None` para linha que não lê (um id que não é
/// número, por exemplo).
fn item_of(kind: &str, id: &str) -> Option<FavoriteItem> {
    Some(match kind {
        "track" => FavoriteItem::Track(TrackId(id.parse().ok()?)),
        "album" => FavoriteItem::Album(AlbumId(id.parse().ok()?)),
        "artist" => FavoriteItem::Artist(ArtistId(id.parse().ok()?)),
        "playlist" => FavoriteItem::Playlist(PlaylistId(id.into())),
        "mix" => FavoriteItem::Mix(MixId(id.into())),
        _ => return None,
    })
}

/// Unix ms agora.
fn now_ms() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

/// Grava ou atualiza uma linha, carimbando `synced_at`. Um texto vazio ou
/// uma capa ausente não apagam o que já estava guardado.
fn upsert(conn: &Connection, row: &FavoriteRow, synced_at: i64) -> rusqlite::Result<usize> {
    let (kind, id) = key(&row.item);
    conn.execute(
        "INSERT INTO favorites (kind, id, added_ms, title, subtitle, cover, synced_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(kind, id) DO UPDATE SET
            title = CASE WHEN excluded.title <> '' THEN excluded.title ELSE favorites.title END,
            subtitle = CASE WHEN excluded.subtitle <> '' THEN excluded.subtitle ELSE favorites.subtitle END,
            cover = COALESCE(excluded.cover, favorites.cover),
            synced_at = excluded.synced_at",
        params![
            kind,
            id,
            row.added_ms,
            row.title,
            row.subtitle,
            row.cover,
            synced_at
        ],
    )
}

/// As leituras de uma sincronização, numa transação só: o que cada tipo
/// lido trouxe é carimbado com o início da sincronização, e só sai o que
/// é mais velho que ela. Assim uma escrita confirmada entre o início e o
/// commit (carimbada com depois) sobrevive em vez de ser apagada.
fn write_reads(
    conn: &mut Connection,
    reads: &[(&'static str, Vec<FavoriteRow>)],
    started_ms: i64,
) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    for (kind, read) in reads {
        let rows: Vec<&FavoriteRow> = read
            .iter()
            .filter(|row| key(&row.item).0 == *kind)
            .collect();
        let wanted: HashSet<String> = rows.iter().map(|row| key(&row.item).1).collect();
        let stored = tx
            .prepare("SELECT id FROM favorites WHERE kind = ?1")?
            .query_map([kind], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        for id in stored.iter().filter(|id| !wanted.contains(*id)) {
            tx.execute(
                "DELETE FROM favorites WHERE kind = ?1 AND id = ?2 AND synced_at < ?3",
                params![kind, id, started_ms],
            )?;
        }
        for row in rows {
            upsert(&tx, row, started_ms)?;
        }
    }
    tx.execute(
        "INSERT INTO meta (key, value) VALUES (?1, '1')
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [SYNCED_KEY],
    )?;
    tx.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![LAST_SYNC_KEY, started_ms.to_string()],
    )?;
    tx.commit()
}

impl LibraryHandle {
    /// Os favoritos guardados, ou `Unknown` antes da primeira sincronização.
    pub async fn favorites(&self) -> Result<FavoritesState, LibraryError> {
        self.call(|conn| {
            let synced: Option<String> = conn
                .query_row("SELECT value FROM meta WHERE key = ?1", [SYNCED_KEY], |r| {
                    r.get(0)
                })
                .optional()?;
            if synced.is_none() {
                return Ok(FavoritesState::Unknown);
            }
            let mut stmt = conn.prepare(
                "SELECT kind, id, added_ms, title, subtitle, cover FROM favorites
                 ORDER BY added_ms DESC, kind, id",
            )?;
            let stored = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, Option<String>>(5)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            let rows = stored
                .into_iter()
                .filter_map(|(kind, id, added_ms, title, subtitle, cover)| {
                    favorite_row(kind, id, added_ms, title, subtitle, cover)
                })
                .collect();
            Ok(FavoritesState::Known(rows))
        })
        .await
    }

    /// Guarda (ou atualiza) um favorito, depois de o TIDAL confirmar a
    /// escrita. Entra na fila do banco sem esperar: a ordem com as chamadas
    /// seguintes é preservada. O carimbo é o de agora: uma sincronização
    /// em voo não apaga o que foi confirmado depois que ela começou.
    pub fn put_favorite_detached(&self, row: FavoriteRow) {
        self.enqueue(move |conn| {
            if let Err(error) = upsert(conn, &row, now_ms()) {
                log::warn!("a biblioteca não guardou um favorito: {error}");
            }
        });
    }

    /// Tira um favorito, depois de o TIDAL confirmar a remoção (também sem
    /// esperar, na ordem da fila).
    pub fn drop_favorite_detached(&self, item: &FavoriteItem) {
        let (kind, id) = key(item);
        self.enqueue(move |conn| {
            if let Err(error) = conn.execute(
                "DELETE FROM favorites WHERE kind = ?1 AND id = ?2",
                params![kind, id],
            ) {
                log::warn!("a biblioteca não tirou um favorito: {error}");
            }
        });
    }

    /// Busca local nos favoritos (sem rede): casa `query` no título ou
    /// no subtítulo (`LIKE`; o que foi digitado casa literal), mais
    /// recentes primeiro. `kinds` filtra os tipos (`"track"`, `"album"`…);
    /// vazio casa todos. Vazia não despeja a coleção.
    pub async fn search_local(
        &self,
        query: &str,
        kinds: &[&str],
        limit: usize,
    ) -> Result<Vec<FavoriteRow>, LibraryError> {
        let trimmed = query.trim();
        if trimmed.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let pattern = format!("%{}%", escape_like(trimmed));
        let kinds: Vec<String> = kinds.iter().map(|kind| kind.to_string()).collect();
        let fetch = i64::try_from(limit).unwrap_or(i64::MAX);
        self.call(move |conn| {
            let mut sql = String::from(
                "SELECT kind, id, added_ms, title, subtitle, cover FROM favorites \
                 WHERE (title LIKE ? ESCAPE '\\' OR subtitle LIKE ? ESCAPE '\\')",
            );
            if !kinds.is_empty() {
                sql.push_str(&format!(
                    " AND kind IN ({})",
                    kinds.iter().map(|_| "?").collect::<Vec<_>>().join(", ")
                ));
            }
            sql.push_str(" ORDER BY added_ms DESC, kind, id LIMIT ?");
            let mut values: Vec<rusqlite::types::Value> =
                vec![rusqlite::types::Value::Text(pattern.clone())];
            values.push(rusqlite::types::Value::Text(pattern));
            values.extend(kinds.into_iter().map(rusqlite::types::Value::Text));
            values.push(rusqlite::types::Value::Integer(fetch));
            let mut stmt = conn.prepare(&sql)?;
            let stored = stmt
                .query_map(rusqlite::params_from_iter(values), |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, Option<String>>(5)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(stored
                .into_iter()
                .filter_map(|(kind, id, added_ms, title, subtitle, cover)| {
                    favorite_row(kind, id, added_ms, title, subtitle, cover)
                })
                .collect())
        })
        .await
    }

    /// Começa uma sincronização (sem tocar no banco ainda), carimbada com
    /// o agora.
    pub fn favorites_sync(&self) -> FavoritesSync {
        self.favorites_sync_at(now_ms())
    }

    /// Começa uma sincronização carimbada com `started_ms` (relógio
    /// explícito, para testes): o que as leituras trouxerem leva esse
    /// carimbo, e o commit só apaga o mais velho que ele.
    pub fn favorites_sync_at(&self, started_ms: i64) -> FavoritesSync {
        FavoritesSync {
            handle: self.clone(),
            reads: Vec::new(),
            started_ms,
        }
    }
}

impl FavoritesSync {
    /// Uma leitura COMPLETA de um tipo (`"track"`, `"album"`, `"artist"`…):
    /// o conjunto inteiro desse tipo. Chamar de novo para o mesmo tipo troca
    /// a leitura anterior. Tem que vir completa: no commit, o que o tipo
    /// lido não trouxe sai do banco (é assim que o desfavoritado some);
    /// uma leitura truncada no meio apagaria os irmãos não vistos. Quem lê
    /// da rede pagina até o total e abandona sem commit se uma página falhar.
    pub fn read(&mut self, kind: &'static str, rows: Vec<FavoriteRow>) {
        self.reads.retain(|(known, _)| *known != kind);
        self.reads.push((kind, rows));
    }

    /// Grava as leituras na fila do banco (uma transação: carimba o que
    /// veio, apaga de cada tipo lido só o mais velho que o início e marca
    /// a conta como sincronizada). Sem leitura nenhuma, não faz nada.
    pub fn commit_detached(self) {
        if self.reads.is_empty() {
            return;
        }
        let reads = self.reads;
        let started_ms = self.started_ms;
        self.handle.enqueue(move |conn| {
            if let Err(error) = write_reads(conn, &reads, started_ms) {
                log::warn!("a biblioteca não guardou a sincronização dos favoritos: {error}");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Library;
    use crate::testing::block_on;

    fn track(id: u64) -> FavoriteItem {
        FavoriteItem::Track(TrackId(id))
    }

    fn row(item: FavoriteItem) -> FavoriteRow {
        FavoriteRow {
            item,
            title: "Faixa".into(),
            subtitle: "Artista".into(),
            cover: None,
            added_ms: 1_791_763_200_000,
        }
    }

    fn known(lib: &LibraryHandle) -> HashSet<FavoriteItem> {
        match block_on(lib.favorites()).unwrap() {
            FavoritesState::Known(rows) => rows.into_iter().map(|row| row.item).collect(),
            FavoritesState::Unknown => panic!("a conta já foi sincronizada"),
        }
    }

    #[test]
    fn saved_state_is_unknown_before_the_first_sync() {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open(dir.path(), "42").unwrap();
        assert_eq!(block_on(lib.favorites()).unwrap(), FavoritesState::Unknown);

        // Um favorito escrito antes da primeira sincronização não a faz existir.
        lib.put_favorite_detached(row(track(7)));
        assert_eq!(block_on(lib.favorites()).unwrap(), FavoritesState::Unknown);

        let mut sync = lib.favorites_sync();
        sync.read("track", vec![row(track(7)), row(track(8))]);
        sync.commit_detached();
        assert_eq!(known(&lib), HashSet::from([track(7), track(8)]));
    }

    /// R7-1: a sincronização parcial não apaga a coleção: o que foi
    /// abandonado antes do commit não toca o banco, e gravar um tipo não
    /// encosta nos outros.
    #[test]
    fn sync_parcial_nao_apaga_colecao() {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open(dir.path(), "42").unwrap();
        let album = FavoriteItem::Album(AlbumId(9));
        let mut first = lib.favorites_sync();
        first.read("track", vec![row(track(1)), row(track(2))]);
        first.read("album", vec![row(album.clone())]);
        first.commit_detached();
        assert_eq!(known(&lib).len(), 3);

        // A leitura parcial é abandonada antes do commit: nada muda.
        let mut partial = lib.favorites_sync();
        partial.read("track", vec![row(track(1))]);
        drop(partial);
        assert_eq!(
            known(&lib),
            HashSet::from([track(1), track(2), album.clone()])
        );

        // Gravar só um tipo não encosta nos outros.
        let mut only_tracks = lib.favorites_sync();
        only_tracks.read("track", vec![row(track(1)), row(track(2))]);
        only_tracks.commit_detached();
        assert_eq!(known(&lib), HashSet::from([track(1), track(2), album]));
    }

    /// R7-1: a sincronização completa remove o que saiu — o delete por
    /// ausência vale para leitura inteira, não truncada: o que foi
    /// desfavoritado some, o resto fica, e os outros tipos não mudam.
    #[test]
    fn a_complete_sync_removes_what_left() {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open(dir.path(), "42").unwrap();
        let album = FavoriteItem::Album(AlbumId(9));
        let mut first = lib.favorites_sync_at(1000);
        first.read("track", vec![row(track(1)), row(track(2))]);
        first.read("album", vec![row(album.clone())]);
        first.commit_detached();
        assert_eq!(known(&lib).len(), 3);
        assert_eq!(
            block_on(lib.meta("favorites.last_sync_ms"))
                .unwrap()
                .as_deref(),
            Some("1000")
        );

        // Leitura inteira de novo, sem a faixa 2 (saiu da conta): só ela sai.
        let mut second = lib.favorites_sync_at(2000);
        second.read("track", vec![row(track(1))]);
        second.read("album", vec![row(album.clone())]);
        second.commit_detached();
        assert_eq!(known(&lib), HashSet::from([track(1), album]));
    }

    /// R7-1: a escrita confirmada no meio do voo sobrevive ao commit — o
    /// carimbo dela é depois do início da sincronização, e o delete só
    /// leva o mais velho.
    #[test]
    fn a_put_during_sync_survives_commit() {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open(dir.path(), "42").unwrap();
        let mut first = lib.favorites_sync_at(1000);
        first.read("track", vec![row(track(1))]);
        first.commit_detached();
        assert_eq!(known(&lib), HashSet::from([track(1)]));

        // A sincronização começa (carimbo 2000) e, antes do commit, o
        // TIDAL confirma a faixa 2: ela entra com o agora (bem depois).
        let mut sync = lib.favorites_sync_at(2000);
        sync.read("track", vec![row(track(1))]);
        lib.put_favorite_detached(row(track(2)));
        sync.commit_detached();
        assert_eq!(known(&lib), HashSet::from([track(1), track(2)]));
    }

    #[test]
    fn a_partial_or_failed_sync_deletes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open(dir.path(), "42").unwrap();
        let album = FavoriteItem::Album(AlbumId(9));
        let mut first = lib.favorites_sync();
        first.read("track", vec![row(track(1)), row(track(2))]);
        first.read("album", vec![row(album.clone())]);
        first.commit_detached();
        assert_eq!(known(&lib).len(), 3);

        // A leitura de faixas veio pela metade e a de álbuns falhou: a
        // sincronização é abandonada antes do commit.
        let mut partial = lib.favorites_sync();
        partial.read("track", vec![row(track(1))]);
        drop(partial);
        // Uma falha total também não apaga nada.
        drop(lib.favorites_sync());

        assert_eq!(known(&lib), HashSet::from([track(1), track(2), album]));
    }

    /// R7-6: a busca local acha favoritado sem rede: casa pedaço do
    /// título ou do subtítulo e ignora o resto.
    #[test]
    fn busca_local_nos_favoritos_offline() {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open(dir.path(), "42").unwrap();
        let mut sync = lib.favorites_sync();
        sync.read(
            "track",
            vec![
                FavoriteRow {
                    item: track(1),
                    title: "Abbey Road Blues".into(),
                    subtitle: "Os Trovões".into(),
                    cover: None,
                    added_ms: 1,
                },
                FavoriteRow {
                    item: track(2),
                    title: "Outra Coisa".into(),
                    subtitle: "Os Trovões Ao Vivo".into(),
                    cover: None,
                    added_ms: 2,
                },
                FavoriteRow {
                    item: track(3),
                    title: "Nada a Ver".into(),
                    subtitle: "Desconhecidos".into(),
                    cover: None,
                    added_ms: 3,
                },
                FavoriteRow {
                    item: track(4),
                    title: "Cem_Porcento".into(),
                    subtitle: "Nada".into(),
                    cover: None,
                    added_ms: 4,
                },
            ],
        );
        sync.commit_detached();

        // Sem rede nenhuma (só o sqlite): o pedaço casa título e subtítulo.
        let found = block_on(lib.search_local("trov", &[], 10)).unwrap();
        let ids: HashSet<FavoriteItem> = found.into_iter().map(|row| row.item).collect();
        assert_eq!(ids, HashSet::from([track(1), track(2)]));
        // Maiúscula também casa.
        let found = block_on(lib.search_local("ABBEY", &[], 10)).unwrap();
        assert_eq!(
            found.into_iter().map(|row| row.item).collect::<Vec<_>>(),
            vec![track(1)]
        );
        // Vazia não despeja a coleção; sem casa, volta vazio.
        assert!(block_on(lib.search_local("", &[], 10)).unwrap().is_empty());
        assert!(
            block_on(lib.search_local("zzz-ninguém", &[], 10))
                .unwrap()
                .is_empty()
        );
        // Ordem: mais recentes primeiro; o filtro por tipo e o teto valem.
        let found = block_on(lib.search_local("trov", &[], 10)).unwrap();
        assert_eq!(
            found.into_iter().map(|row| row.item).collect::<Vec<_>>(),
            vec![track(2), track(1)]
        );
        assert!(
            block_on(lib.search_local("trov", &["album"], 10))
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            block_on(lib.search_local("trov", &["track"], 10))
                .unwrap()
                .len(),
            2
        );
        let found = block_on(lib.search_local("trov", &[], 1)).unwrap();
        assert_eq!(
            found.into_iter().map(|row| row.item).collect::<Vec<_>>(),
            vec![track(2)]
        );
        // Curinga digitado casa literal: `_` não vira "qualquer letra".
        let found = block_on(lib.search_local("_", &[], 10)).unwrap();
        assert_eq!(
            found.into_iter().map(|row| row.item).collect::<Vec<_>>(),
            vec![track(4)]
        );
        assert!(block_on(lib.search_local("%", &[], 10)).unwrap().is_empty());
    }

    #[test]
    fn written_favorites_survive_a_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open(dir.path(), "42").unwrap();
        let mut sync = lib.favorites_sync();
        sync.read("track", vec![row(track(1))]);
        sync.commit_detached();
        lib.put_favorite_detached(row(FavoriteItem::Artist(ArtistId(5))));
        lib.drop_favorite_detached(&track(1));
        // A leitura espera a fila do banco andar: sem isso, o reabrir pode
        // ganhar das escritas ainda na fila.
        assert!(matches!(
            block_on(lib.favorites()).unwrap(),
            FavoritesState::Known(_)
        ));
        drop(lib);

        let again = Library::open(dir.path(), "42").unwrap();
        assert_eq!(
            known(&again),
            HashSet::from([FavoriteItem::Artist(ArtistId(5))])
        );
    }
}
