//! A loja de downloads: um arquivo por faixa em `<offline>/<hex(conta)>/<sha1>.bin`
//! (os bytes do stream como chegaram, nada protegido é guardado) e uma linha
//! em `downloads` que o descreve. A pasta é da conta e só o dono entra (0700).
//!
//! Protocolo de gravação: `.part` → fsync → rename → linha. Ao abrir, a loja
//! reconcilia: linha só fica se o arquivo existe com o tamanho registrado;
//! `.part` e arquivos sem linha são varridos — menos o staging em voo de
//! outra abertura e o `.bin` recém-renomeado, que ficam na graça.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, params};
use sha1::{Digest, Sha1};
use tidalgpui_model::AudioQuality;

use crate::db::hex_account_id;
use crate::{LibraryError, LibraryHandle};

/// O contêiner dos bytes guardados. Um FLAC baixado por DASH é FLAC dentro
/// de MP4: o codec sozinho não diz como abrir o arquivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Container {
    /// FLAC puro (fluxo `.flac`).
    Flac,
    /// ISO BMFF (MP4/fMP4), com qualquer codec dentro.
    Mp4,
}

impl Container {
    fn tag(self) -> &'static str {
        match self {
            Self::Flac => "flac",
            Self::Mp4 => "mp4",
        }
    }

    fn from_tag(tag: &str) -> Option<Self> {
        Some(match tag {
            "flac" => Self::Flac,
            "mp4" => Self::Mp4,
            _ => return None,
        })
    }
}

/// A coleção que o usuário mantém baixada (ou a faixa avulsa).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollectionKind {
    Album,
    Playlist,
    Mix,
    /// A faixa baixada sozinha, sem coleção.
    Track,
}

impl CollectionKind {
    pub(crate) fn tag(self) -> &'static str {
        match self {
            Self::Album => "album",
            Self::Playlist => "playlist",
            Self::Mix => "mix",
            Self::Track => "track",
        }
    }

    pub(crate) fn from_tag(tag: &str) -> Option<Self> {
        Some(match tag {
            "album" => Self::Album,
            "playlist" => Self::Playlist,
            "mix" => Self::Mix,
            "track" => Self::Track,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectionRef {
    pub kind: CollectionKind,
    pub id: String,
}

impl CollectionRef {
    pub fn new(kind: CollectionKind, id: impl Into<String>) -> Self {
        Self {
            kind,
            id: id.into(),
        }
    }
}

/// Uma coleção que mantém a faixa, e a posição dela na lista da coleção
/// (0 = primeira). Os downloads terminam fora de ordem (dois de cada vez, e
/// as novas tentativas por último): sem a posição, uma retomada sem rede
/// tocaria na ordem de conclusão, não na da coleção.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectionSlot {
    pub collection: CollectionRef,
    pub position: i64,
}

impl CollectionSlot {
    pub fn new(collection: CollectionRef, position: i64) -> Self {
        Self {
            collection,
            position,
        }
    }
}

/// O que a tela precisa para mostrar a faixa sem rede.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DownloadMeta {
    pub title: String,
    pub artists: Vec<String>,
    /// Os ids dos artistas na mesma ordem dos nomes (vazio nas linhas de
    /// antes da migração 9): o bloqueio de artista do motor é por id, e a
    /// listen e o menu da barra precisam deles.
    pub artist_ids: Vec<String>,
    pub album_id: String,
    pub album_title: String,
    pub cover: Option<String>,
    pub duration_ms: u64,
    /// A faixa é explícita (regra 14): o filtro de conteúdo a barra sem rede.
    pub explicit: bool,
    /// O TIDAL a rotula como feita com IA (regra 14).
    pub ai: bool,
}

/// Uma faixa que acabou de ser gravada (o tamanho vem do arquivo).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewDownload {
    pub track_id: String,
    pub container: Container,
    pub codec: String,
    pub quality: AudioQuality,
    pub meta: DownloadMeta,
    /// As coleções que pedem esta faixa, cada uma com a posição da faixa na
    /// lista dela (a ordem que uma retomada sem rede toca).
    pub contexts: Vec<CollectionSlot>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadEntry {
    pub track_id: String,
    pub container: Container,
    pub codec: String,
    pub quality: AudioQuality,
    pub size: u64,
    /// Nome do arquivo dentro da pasta da conta.
    pub file: String,
    pub meta: DownloadMeta,
    pub created_ms: i64,
}

/// Arquivo em gravação (`<sha1>.part`). Largado sem `commit`, some.
pub struct PartFile {
    file: Option<File>,
    part: PathBuf,
    dest: PathBuf,
    done: bool,
}

impl PartFile {
    pub fn path(&self) -> &Path {
        &self.part
    }
}

impl Write for PartFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match &mut self.file {
            Some(f) => f.write(buf),
            None => Err(io::Error::other("arquivo já finalizado")),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match &mut self.file {
            Some(f) => f.flush(),
            None => Ok(()),
        }
    }
}

impl Drop for PartFile {
    fn drop(&mut self) {
        if !self.done {
            self.file.take();
            let _ = fs::remove_file(&self.part);
        }
    }
}

/// A loja de uma conta. Só se abre com o banco da conta aberta (o dono
/// compartilhado do app a solta ao deslogar).
#[derive(Clone)]
pub struct DownloadStore {
    pub(crate) lib: LibraryHandle,
    dir: PathBuf,
}

const BIN: &str = "bin";
const PART: &str = "part";
/// Quanto tempo um `.bin` órfão com nome válido espera antes de sair: cobre
/// o `rename` → linha de um `adopt` concorrente de outra abertura (a linha
/// chega em seguida; sem a graça, a varredura levaria o arquivo novo).
const ORPHAN_BIN_GRACE: Duration = Duration::from_secs(60);
/// Quanto tempo um staging (`<stem>.<tag>[.part]`) de outra abertura espera:
/// é o voo de um download no ar; órfãos de quedas saem na abertura seguinte.
const STAGING_GRACE: Duration = Duration::from_secs(24 * 3600);
const COLUMNS: &str = "track_id, container, codec, quality, size, file, title, artists, \
                       album_id, album_title, cover, duration_ms, created_ms, explicit, ai, artist_ids";

fn io_error(e: io::Error) -> LibraryError {
    LibraryError::Io {
        file: "downloads".into(),
        reason: e.kind().to_string(),
    }
}

/// Um nome de `sha1` em hex (o radical dos arquivos da loja).
fn is_hex40(name: &str) -> bool {
    name.len() == 40 && name.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Há quanto tempo o arquivo foi modificado, se o sistema o disser.
fn age(path: &Path) -> Option<Duration> {
    fs::metadata(path).ok()?.modified().ok()?.elapsed().ok()
}

/// Se a varredura da abertura leva o arquivo: o staging em voo de outra
/// abertura da mesma pasta (`<stem>.<tag>[.part]`) e o `.bin`
/// recém-renomeado (com a linha a caminho) ficam na graça; o resto
/// (`<stem>.part`, `.bin` sem linha, tamanho errado) sai como antes.
fn sweepable(name: &str, path: &Path) -> bool {
    if let Some(stripped) = name.strip_suffix(".part") {
        match stripped.split_once('.') {
            // Staging em voo: só sai velho (órfão de queda).
            Some((stem, _)) if is_hex40(stem) => age(path).is_some_and(|age| age >= STAGING_GRACE),
            _ => true,
        }
    } else if let Some((stem, ext)) = name.rsplit_once('.') {
        if is_hex40(stem) && ext == BIN {
            // Recém-renomeado pelo `adopt` de outra abertura.
            return age(path).is_some_and(|age| age >= ORPHAN_BIN_GRACE);
        }
        if is_hex40(stem) {
            // Finalizado do staging aguardando o `adopt`.
            return age(path).is_some_and(|age| age >= STAGING_GRACE);
        }
        true
    } else {
        true
    }
}

/// `sha1("tidal-offline\0" + faixa)` em hex: o nome do arquivo não revela a
/// faixa, e a mesma faixa cai sempre no mesmo nome (uma cópia por faixa).
fn file_stem(track_id: &str) -> String {
    let mut h = Sha1::new();
    h.update(b"tidal-offline\0");
    h.update(track_id.as_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn conversion(idx: usize, what: &str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        idx,
        rusqlite::types::Type::Text,
        what.to_owned().into(),
    )
}

fn entry_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<DownloadEntry> {
    let container: String = row.get(1)?;
    let quality: String = row.get(3)?;
    let artists: String = row.get(7)?;
    let artist_ids: String = row.get(15)?;
    Ok(DownloadEntry {
        track_id: row.get(0)?,
        container: Container::from_tag(&container).ok_or_else(|| conversion(1, "container"))?,
        codec: row.get(2)?,
        quality: AudioQuality::from_api(&quality).ok_or_else(|| conversion(3, "quality"))?,
        size: row.get::<_, i64>(4)?.max(0) as u64,
        file: row.get(5)?,
        meta: DownloadMeta {
            title: row.get(6)?,
            artists: serde_json::from_str(&artists).unwrap_or_default(),
            artist_ids: serde_json::from_str(&artist_ids).unwrap_or_default(),
            album_id: row.get(8)?,
            album_title: row.get(9)?,
            cover: row.get(10)?,
            duration_ms: row.get::<_, i64>(11)?.max(0) as u64,
            explicit: row.get::<_, i64>(13)? != 0,
            ai: row.get::<_, i64>(14)? != 0,
        },
        created_ms: row.get(12)?,
    })
}

fn all_entries(conn: &Connection) -> rusqlite::Result<Vec<DownloadEntry>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM downloads ORDER BY created_ms DESC, track_id"
    ))?;
    stmt.query_map([], entry_of)?.collect()
}

/// Apaga a linha da faixa; devolve o nome do arquivo dela, se havia.
fn delete_row(conn: &Connection, track_id: &str) -> rusqlite::Result<Option<String>> {
    let file = conn
        .query_row(
            "SELECT file FROM downloads WHERE track_id = ?1",
            [track_id],
            |r| r.get(0),
        )
        .optional()?;
    conn.execute("DELETE FROM downloads WHERE track_id = ?1", [track_id])?;
    Ok(file)
}

/// Tira a coleção destas faixas; as que ficam sem nenhuma perdem a linha.
/// Devolve (faixa, arquivo) das que saíram.
fn release_in(
    conn: &Connection,
    kind: &str,
    collection: &str,
    track_ids: &[String],
) -> rusqlite::Result<Vec<(String, String)>> {
    let mut gone = Vec::new();
    for id in track_ids {
        let held = conn.execute(
            "DELETE FROM download_contexts WHERE kind = ?1 AND id = ?2 AND track_id = ?3",
            params![kind, collection, id],
        )?;
        if held == 0 {
            continue;
        }
        let still: bool = conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM download_contexts WHERE track_id = ?1)",
            [id],
            |r| r.get(0),
        )?;
        if !still && let Some(file) = delete_row(conn, id)? {
            gone.push((id.clone(), file));
        }
    }
    Ok(gone)
}

/// Cria a pasta com 0700 (e conserta a permissão de uma pasta já existente).
fn private_dir(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    if let Ok(f) = File::open(dir) {
        let _ = f.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dir;
}

impl DownloadStore {
    /// Abre a loja da conta de `lib` em `<offline_root>/<hex(conta)>`, cria a
    /// pasta (0700) e reconcilia. Bloqueia em disco: chame de fundo.
    pub async fn open(lib: &LibraryHandle, offline_root: &Path) -> Result<Self, LibraryError> {
        let dir = offline_root.join(hex_account_id(lib.account_id()));
        private_dir(offline_root).map_err(io_error)?;
        private_dir(&dir).map_err(io_error)?;
        let store = Self {
            lib: lib.clone(),
            dir,
        };
        store.reconcile().await?;
        Ok(store)
    }

    async fn reconcile(&self) -> Result<(), LibraryError> {
        let rows = self.lib.call(|c| all_entries(c)).await?;
        let mut broken = Vec::new();
        // Os arquivos das linhas que caem por tamanho errado: varridos já
        // (têm linha, então não são o `.bin` recém-renomeado de outra
        // abertura, que ainda não tem linha nenhuma).
        let mut broken_files = std::collections::HashSet::new();
        let mut kept = std::collections::HashSet::new();
        for e in &rows {
            let ok = fs::metadata(self.dir.join(&e.file))
                .map(|m| m.is_file() && m.len() == e.size)
                .unwrap_or(false);
            if ok {
                kept.insert(e.file.clone());
            } else {
                broken.push(e.track_id.clone());
                broken_files.insert(e.file.clone());
            }
        }
        if !broken.is_empty() {
            self.lib
                .call(move |c| {
                    let tx = c.transaction()?;
                    for id in &broken {
                        tx.execute("DELETE FROM downloads WHERE track_id = ?1", [id])?;
                    }
                    tx.commit()
                })
                .await?;
        }
        let listing = fs::read_dir(&self.dir).map_err(io_error)?;
        for item in listing.flatten() {
            let path = item.path();
            if !item.file_type().map(|t| t.is_file()).unwrap_or(false) {
                continue;
            }
            let name = item.file_name().to_string_lossy().into_owned();
            if kept.contains(&name) {
                continue;
            }
            if broken_files.contains(&name) {
                // A linha com tamanho errado caiu agora: o arquivo sai já —
                // tinha linha até aqui, então não é o `.bin`
                // recém-renomeado de outra abertura (que ainda não tem linha).
                let _ = fs::remove_file(path);
            } else if sweepable(&name, &path) {
                // `.part`, staging em voo de outra abertura ou `.bin` sem
                // linha: o voo e o recém-renomeado ficam na graça.
                let _ = fs::remove_file(path);
            }
        }
        Ok(())
    }

    /// Onde mora o arquivo da entrada.
    pub fn path_of(&self, entry: &DownloadEntry) -> PathBuf {
        self.dir.join(&entry.file)
    }

    /// O banco da conta dona (para ler favoritos e buscas sem rede).
    pub fn handle(&self) -> LibraryHandle {
        self.lib.clone()
    }

    /// Começa a gravar a faixa em `<sha1>.part` (recomeça do zero se sobrou um).
    pub fn begin(&self, track_id: &str) -> io::Result<PartFile> {
        let stem = file_stem(track_id);
        let part = self.dir.join(format!("{stem}.{PART}"));
        let dest = self.dir.join(format!("{stem}.{BIN}"));
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options.open(&part)?;
        Ok(PartFile {
            file: Some(file),
            part,
            dest,
            done: false,
        })
    }

    /// Fecha o arquivo (fsync), renomeia para `.bin` e só então grava a linha.
    /// Se a linha falhar, o arquivo é removido.
    pub async fn commit(
        &self,
        mut part: PartFile,
        new: NewDownload,
    ) -> Result<DownloadEntry, LibraryError> {
        let mut file = part
            .file
            .take()
            .ok_or_else(|| io_error(io::Error::other("arquivo já finalizado")))?;
        file.flush().map_err(io_error)?;
        file.sync_all().map_err(io_error)?;
        let size = file.metadata().map_err(io_error)?.len();
        drop(file);
        fs::rename(&part.part, &part.dest).map_err(io_error)?;
        part.done = true;
        sync_dir(&self.dir);
        self.record(new, size, &part.dest).await
    }

    /// Grava a linha do arquivo já no lugar; se ela falhar, o arquivo sai.
    async fn record(
        &self,
        new: NewDownload,
        size: u64,
        dest: &Path,
    ) -> Result<DownloadEntry, LibraryError> {
        let name = format!("{}.{BIN}", file_stem(&new.track_id));
        let entry = DownloadEntry {
            track_id: new.track_id,
            container: new.container,
            codec: new.codec,
            quality: new.quality,
            size,
            file: name,
            meta: new.meta,
            created_ms: jiff::Timestamp::now().as_millisecond(),
        };
        let row = entry.clone();
        let contexts = new.contexts;
        let written = self
            .lib
            .call(move |c| {
                let tx = c.transaction()?;
                tx.execute(
                    &format!(
                        "INSERT INTO downloads ({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16) \
                         ON CONFLICT(track_id) DO UPDATE SET container = excluded.container, \
                         codec = excluded.codec, quality = excluded.quality, size = excluded.size, \
                         file = excluded.file, title = excluded.title, artists = excluded.artists, \
                         album_id = excluded.album_id, album_title = excluded.album_title, \
                         cover = excluded.cover, duration_ms = excluded.duration_ms, \
                         created_ms = excluded.created_ms, explicit = excluded.explicit, \
                         ai = excluded.ai, artist_ids = excluded.artist_ids"
                    ),
                    params![
                        row.track_id,
                        row.container.tag(),
                        row.codec,
                        row.quality.as_api(),
                        row.size as i64,
                        row.file,
                        row.meta.title,
                        serde_json::to_string(&row.meta.artists).unwrap_or_else(|_| "[]".into()),
                        row.meta.album_id,
                        row.meta.album_title,
                        row.meta.cover,
                        row.meta.duration_ms as i64,
                        row.created_ms,
                        i64::from(row.meta.explicit),
                        i64::from(row.meta.ai),
                        serde_json::to_string(&row.meta.artist_ids)
                            .unwrap_or_else(|_| "[]".into()),
                    ],
                )?;
                for slot in &contexts {
                    tx.execute(
                        "INSERT INTO download_contexts (kind, id, track_id, position) \
                         VALUES (?1, ?2, ?3, ?4) \
                         ON CONFLICT(kind, id, track_id) DO UPDATE SET position = excluded.position",
                        params![
                            slot.collection.kind.tag(),
                            slot.collection.id,
                            row.track_id,
                            slot.position
                        ],
                    )?;
                }
                tx.commit()
            })
            .await;
        if let Err(e) = written {
            let _ = fs::remove_file(dest);
            return Err(e);
        }
        Ok(entry)
    }

    /// A melhor cópia que atende `wanted`: qualidade igual ou maior. Uma cópia
    /// com perdas nunca atende um pedido sem perdas.
    pub async fn best_for(
        &self,
        track_id: &str,
        wanted: AudioQuality,
    ) -> Result<Option<DownloadEntry>, LibraryError> {
        let id = track_id.to_owned();
        let entry = self
            .lib
            .call(move |c| {
                c.query_row(
                    &format!("SELECT {COLUMNS} FROM downloads WHERE track_id = ?1"),
                    [id],
                    entry_of,
                )
                .optional()
            })
            .await?;
        Ok(entry.filter(|e| e.quality >= wanted))
    }

    pub async fn list(&self) -> Result<Vec<DownloadEntry>, LibraryError> {
        self.lib.call(|c| all_entries(c)).await
    }

    /// Bytes ocupados por todas as faixas guardadas.
    pub async fn total_size(&self) -> Result<u64, LibraryError> {
        let total: i64 = self
            .lib
            .call(|c| {
                c.query_row("SELECT COALESCE(SUM(size), 0) FROM downloads", [], |r| {
                    r.get(0)
                })
            })
            .await?;
        Ok(total.max(0) as u64)
    }

    /// Onde o baixador grava a faixa (`<sha1>.<tag>.part`, 0600). `tag`
    /// separa tentativas que não podem continuar o arquivo uma da outra.
    pub fn staging(&self, track_id: &str, tag: &str) -> io::Result<PathBuf> {
        let path = self
            .dir
            .join(format!("{}.{tag}.{PART}", file_stem(track_id)));
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options.open(&path)?;
        Ok(path)
    }

    /// Guarda um arquivo já inteiro (o `staging` sem o `.part`): fsync,
    /// rename para `.bin` e só então a linha. Se a linha falhar, o arquivo é
    /// removido.
    pub async fn adopt(
        &self,
        finished: &Path,
        new: NewDownload,
    ) -> Result<DownloadEntry, LibraryError> {
        let file = File::open(finished).map_err(io_error)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(0o600))
                .map_err(io_error)?;
        }
        file.sync_all().map_err(io_error)?;
        let size = file.metadata().map_err(io_error)?.len();
        drop(file);
        let dest = self.dir.join(format!("{}.{BIN}", file_stem(&new.track_id)));
        fs::rename(finished, &dest).map_err(io_error)?;
        sync_dir(&self.dir);
        self.record(new, size, &dest).await
    }

    /// As faixas guardadas que a coleção mantém, na ordem da lista dela (a
    /// posição que a sincronização anotou; a de entrada desempatava antes da
    /// posição existir).
    pub async fn tracks_of(&self, collection: &CollectionRef) -> Result<Vec<String>, LibraryError> {
        let (kind, cid) = (collection.kind.tag(), collection.id.clone());
        self.lib
            .call(move |c| {
                let mut stmt = c.prepare(
                    "SELECT track_id FROM download_contexts WHERE kind = ?1 AND id = ?2 ORDER BY position, rowid",
                )?;
                stmt.query_map(params![kind, cid], |r| r.get(0))?.collect()
            })
            .await
    }

    /// A coleção deixa de manter ESTAS faixas; as que ficam sem nenhuma
    /// coleção saem (linha e arquivo). Devolve os ids dessas.
    pub async fn release_tracks(
        &self,
        collection: &CollectionRef,
        track_ids: Vec<String>,
    ) -> Result<Vec<String>, LibraryError> {
        let (kind, cid) = (collection.kind.tag(), collection.id.clone());
        let gone = self
            .lib
            .call(move |c| {
                let tx = c.transaction()?;
                let gone = release_in(&tx, kind, &cid, &track_ids)?;
                tx.commit()?;
                Ok(gone)
            })
            .await?;
        Ok(self.remove_files(gone))
    }

    /// Apaga as faixas, mantidas por quem for (linha e arquivo).
    pub async fn remove(&self, track_ids: Vec<String>) -> Result<(), LibraryError> {
        let gone = self
            .lib
            .call(move |c| {
                let tx = c.transaction()?;
                let mut gone = Vec::new();
                for id in track_ids {
                    if let Some(file) = delete_row(&tx, &id)? {
                        gone.push((id, file));
                    }
                }
                tx.commit()?;
                Ok(gone)
            })
            .await?;
        self.remove_files(gone);
        Ok(())
    }

    /// Apaga os arquivos das linhas que saíram e devolve os ids delas.
    fn remove_files(&self, gone: Vec<(String, String)>) -> Vec<String> {
        let mut ids = Vec::new();
        for (id, file) in gone {
            // Se falhar, a varredura da próxima abertura leva o arquivo.
            let _ = fs::remove_file(self.dir.join(file));
            ids.push(id);
        }
        ids
    }

    /// Anota que `collection` também mantém a faixa, na `position` dela na
    /// lista (a sincronização repete a chamada e move a faixa se a lista
    /// mudou). `false` se a faixa não está baixada.
    pub async fn keep(
        &self,
        track_id: &str,
        collection: &CollectionRef,
        position: i64,
    ) -> Result<bool, LibraryError> {
        let (id, kind, cid) = (
            track_id.to_owned(),
            collection.kind.tag(),
            collection.id.clone(),
        );
        self.lib
            .call(move |c| {
                c.execute(
                    "INSERT INTO download_contexts (kind, id, track_id, position) \
                     SELECT ?1, ?2, track_id, ?4 FROM downloads WHERE track_id = ?3 \
                     ON CONFLICT(kind, id, track_id) DO UPDATE SET position = excluded.position",
                    params![kind, cid, id, position],
                )?;
                c.query_row(
                    "SELECT EXISTS (SELECT 1 FROM download_contexts \
                     WHERE kind = ?1 AND id = ?2 AND track_id = ?3)",
                    params![kind, cid, id],
                    |r| r.get(0),
                )
            })
            .await
    }

    /// A coleção deixa de manter as suas faixas. As que nenhuma outra coleção
    /// mantém saem (linha e arquivo); devolve os ids dessas.
    pub async fn release(&self, collection: &CollectionRef) -> Result<Vec<String>, LibraryError> {
        let (kind, cid) = (collection.kind.tag(), collection.id.clone());
        let gone = self
            .lib
            .call(move |c| {
                let tx = c.transaction()?;
                let all: Vec<String> = {
                    let mut stmt = tx.prepare(
                        "SELECT track_id FROM download_contexts WHERE kind = ?1 AND id = ?2",
                    )?;
                    stmt.query_map(params![kind, cid], |r| r.get(0))?
                        .collect::<Result<_, _>>()?
                };
                let gone = release_in(&tx, kind, &cid, &all)?;
                tx.commit()?;
                Ok(gone)
            })
            .await?;
        Ok(self.remove_files(gone))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Library;
    use crate::testing::block_on;

    fn open(root: &Path, account: &str) -> (LibraryHandle, DownloadStore) {
        let lib = Library::open(&root.join("library"), account).unwrap();
        let store = block_on(DownloadStore::open(&lib, &root.join("offline"))).unwrap();
        (lib, store)
    }

    fn new(track: &str, quality: AudioQuality, ctx: &[CollectionSlot]) -> NewDownload {
        NewDownload {
            track_id: track.into(),
            container: Container::Mp4,
            codec: "flac".into(),
            quality,
            meta: DownloadMeta {
                title: format!("faixa {track}"),
                artists: vec!["Artista".into()],
                artist_ids: vec!["8847".into()],
                album_id: "9".into(),
                album_title: "Álbum".into(),
                cover: Some("capa".into()),
                duration_ms: 1000,
                explicit: false,
                ai: false,
            },
            contexts: ctx.to_vec(),
        }
    }

    fn at(collection: CollectionRef, position: i64) -> CollectionSlot {
        CollectionSlot::new(collection, position)
    }

    fn put(
        store: &DownloadStore,
        track: &str,
        bytes: &[u8],
        quality: AudioQuality,
        ctx: &[CollectionSlot],
    ) -> DownloadEntry {
        let mut part = store.begin(track).unwrap();
        part.write_all(bytes).unwrap();
        block_on(store.commit(part, new(track, quality, ctx))).unwrap()
    }

    fn album(id: &str) -> CollectionRef {
        CollectionRef::new(CollectionKind::Album, id)
    }

    /// O caminho da produção: o baixador escreve no `staging`, renomeia sem
    /// o `.part` e a loja adota o arquivo pronto.
    fn adopt(
        store: &DownloadStore,
        track: &str,
        bytes: &[u8],
        quality: AudioQuality,
        ctx: &[CollectionSlot],
    ) -> DownloadEntry {
        let staging = store.staging(track, "t").unwrap();
        fs::write(&staging, bytes).unwrap();
        let finished = staging.with_extension("");
        fs::rename(&staging, &finished).unwrap();
        block_on(store.adopt(&finished, new(track, quality, ctx))).unwrap()
    }

    #[test]
    fn tracks_of_follow_collection_order_not_commit_order() {
        let root = tempfile::tempdir().unwrap();
        let (_lib, store) = open(root.path(), "42");
        let collection = album("a");
        // A faixa 2 termina (e é adotada) antes da 1; na lista, a 1 vem antes.
        adopt(
            &store,
            "2",
            b"audio",
            AudioQuality::High,
            &[at(collection.clone(), 1)],
        );
        adopt(
            &store,
            "1",
            b"audio",
            AudioQuality::High,
            &[at(collection.clone(), 0)],
        );
        assert_eq!(
            block_on(store.tracks_of(&collection)).unwrap(),
            vec!["1".to_string(), "2".to_string()],
        );
    }

    #[test]
    fn a_sync_refresh_moves_a_kept_track_to_its_new_position() {
        let root = tempfile::tempdir().unwrap();
        let (_lib, store) = open(root.path(), "42");
        let collection = album("a");
        adopt(
            &store,
            "1",
            b"a",
            AudioQuality::High,
            &[at(collection.clone(), 0)],
        );
        adopt(
            &store,
            "2",
            b"b",
            AudioQuality::High,
            &[at(collection.clone(), 1)],
        );
        // A lista mudou: a 1 passou para o fim (a sincronização repete o
        // `keep` com a posição nova).
        assert!(block_on(store.keep("1", &collection, 2)).unwrap());
        assert_eq!(
            block_on(store.tracks_of(&collection)).unwrap(),
            vec!["2".to_string(), "1".to_string()],
        );
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn an_entry_is_kept_only_when_the_file_matches_its_size() {
        let root = tempfile::tempdir().unwrap();
        let (lib, store) = open(root.path(), "42");
        let a = put(
            &store,
            "1",
            b"hello",
            AudioQuality::Lossless,
            &[at(album("a"), 0)],
        );
        let b = put(
            &store,
            "2",
            b"hello",
            AudioQuality::Lossless,
            &[at(album("a"), 1)],
        );
        let c = put(
            &store,
            "3",
            b"hello",
            AudioQuality::Lossless,
            &[at(album("a"), 2)],
        );
        assert_eq!(block_on(store.total_size()).unwrap(), 15);
        let (pa, pb) = (store.path_of(&a), store.path_of(&b));
        drop((lib, store));

        let f = OpenOptions::new().write(true).open(&pa).unwrap();
        f.set_len(3).unwrap();
        fs::remove_file(&pb).unwrap();

        let (_lib, store) = open(root.path(), "42");
        let left = block_on(store.list()).unwrap();
        assert_eq!(left.len(), 1, "{left:?}");
        assert_eq!(left[0].track_id, c.track_id);
        assert_eq!(left[0].size, 5);
        assert_eq!(block_on(store.total_size()).unwrap(), 5);
        assert!(!pa.exists(), "o arquivo truncado devia ter sido varrido");
    }

    #[test]
    fn partial_and_orphan_files_are_swept_on_open() {
        let root = tempfile::tempdir().unwrap();
        let (lib, store) = open(root.path(), "42");
        let kept = put(
            &store,
            "1",
            b"audio",
            AudioQuality::High,
            &[at(album("a"), 0)],
        );
        let dir = store.path_of(&kept).parent().unwrap().to_path_buf();
        let mut writing = store.begin("2").unwrap();
        writing.write_all(b"meio").unwrap();
        let part = writing.path().to_path_buf();
        assert!(part.exists());
        std::mem::forget(writing); // simula o processo morrendo no meio
        fs::write(dir.join("deadbeef.bin"), b"orfao").unwrap();
        drop((lib, store));

        let (_lib, store) = open(root.path(), "42");
        assert_eq!(names(&dir), vec![kept.file.clone()]);
        assert!(!part.exists());
        let left = block_on(store.list()).unwrap();
        assert_eq!(left, vec![kept]);
    }

    #[test]
    fn a_released_track_stays_while_another_collection_keeps_it() {
        let root = tempfile::tempdir().unwrap();
        let (_lib, store) = open(root.path(), "42");
        let playlist = CollectionRef::new(CollectionKind::Playlist, "p");
        let shared = put(
            &store,
            "1",
            b"abc",
            AudioQuality::High,
            &[at(album("a"), 0)],
        );
        let only = put(
            &store,
            "2",
            b"abcd",
            AudioQuality::High,
            &[at(album("a"), 1)],
        );
        assert!(block_on(store.keep("1", &playlist, 0)).unwrap());
        assert!(!block_on(store.keep("404", &playlist, 0)).unwrap());

        let gone = block_on(store.release(&album("a"))).unwrap();
        assert_eq!(gone, vec!["2".to_string()]);
        assert!(!store.path_of(&only).exists());
        assert!(store.path_of(&shared).exists());
        let left = block_on(store.list()).unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].track_id, "1");
        assert_eq!(block_on(store.total_size()).unwrap(), 3);

        let gone = block_on(store.release(&playlist)).unwrap();
        assert_eq!(gone, vec!["1".to_string()]);
        assert!(!store.path_of(&shared).exists());
        assert!(block_on(store.list()).unwrap().is_empty());
    }

    #[test]
    fn a_lossy_copy_never_satisfies_a_lossless_request() {
        let root = tempfile::tempdir().unwrap();
        let (_lib, store) = open(root.path(), "42");
        put(
            &store,
            "1",
            b"aac",
            AudioQuality::High,
            &[at(album("a"), 0)],
        );
        let best = |q| block_on(store.best_for("1", q)).unwrap();
        assert!(best(AudioQuality::Lossless).is_none());
        assert!(best(AudioQuality::HiResLossless).is_none());
        assert_eq!(
            best(AudioQuality::High).unwrap().quality,
            AudioQuality::High
        );
        assert!(best(AudioQuality::Low).is_some());

        let mut flac = store.begin("1").unwrap();
        flac.write_all(b"flac-in-mp4").unwrap();
        let mut n = new("1", AudioQuality::Lossless, &[at(album("a"), 0)]);
        n.container = Container::Mp4;
        block_on(store.commit(flac, n)).unwrap();
        let got = best(AudioQuality::Lossless).unwrap();
        assert_eq!(
            (got.container, got.codec.as_str()),
            (Container::Mp4, "flac")
        );
        assert!(best(AudioQuality::HiResLossless).is_none());
        assert!(best(AudioQuality::High).is_some());
        assert_eq!(block_on(store.list()).unwrap().len(), 1);
        assert!(
            block_on(store.best_for("2", AudioQuality::Low))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn signed_out_account_files_are_not_readable() {
        let root = tempfile::tempdir().unwrap();
        let (lib_a, store_a) = open(root.path(), "42");
        let entry = put(
            &store_a,
            "1",
            b"audio",
            AudioQuality::Lossless,
            &[at(album("a"), 0)],
        );
        let a_dir = store_a.path_of(&entry).parent().unwrap().to_path_buf();
        drop((lib_a, store_a)); // sair: o dono compartilhado solta a loja

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for dir in [&a_dir, a_dir.parent().unwrap()] {
                let mode = fs::metadata(dir).unwrap().permissions().mode();
                assert_eq!(mode & 0o777, 0o700, "{dir:?}");
            }
            let mode = fs::metadata(a_dir.join(&entry.file))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o077, 0, "o arquivo não pode ser legível por outros");
        }

        // Outra conta entra no mesmo aparelho: não vê nada da primeira.
        let (_lib_b, store_b) = open(root.path(), "43");
        assert!(block_on(store_b.list()).unwrap().is_empty());
        assert!(
            block_on(store_b.best_for("1", AudioQuality::Low))
                .unwrap()
                .is_none()
        );
        assert!(!store_b.path_of(&entry).exists());
        assert_ne!(store_b.path_of(&entry).parent().unwrap(), a_dir);
        // E abrir a pasta da primeira não mexe nas faixas da segunda nem o contrário.
        assert!(a_dir.join(&entry.file).exists());

        // De volta ao login, a conta recupera as suas faixas.
        drop(store_b);
        let (_lib_a, store_a) = open(root.path(), "42");
        let back = block_on(store_a.best_for("1", AudioQuality::Lossless)).unwrap();
        assert_eq!(back.unwrap().meta.title, "faixa 1");
    }

    #[test]
    fn a_finished_staging_file_is_adopted_as_the_kept_copy() {
        let root = tempfile::tempdir().unwrap();
        let (_lib, store) = open(root.path(), "42");
        let staging = store.staging("1", "a").unwrap();
        assert!(staging.to_string_lossy().ends_with(".part"));
        assert_ne!(staging, store.staging("1", "b").unwrap());
        // O baixador recria o arquivo (DASH) e o renomeia sem o `.part`.
        fs::remove_file(&staging).unwrap();
        fs::write(&staging, b"bytes").unwrap();
        let finished = staging.with_extension("");
        fs::rename(&staging, &finished).unwrap();

        let entry = block_on(store.adopt(
            &finished,
            new("1", AudioQuality::Lossless, &[at(album("a"), 0)]),
        ))
        .unwrap();
        assert_eq!(entry.size, 5);
        assert!(!finished.exists());
        assert_eq!(fs::read(store.path_of(&entry)).unwrap(), b"bytes");
        assert_eq!(block_on(store.list()).unwrap(), vec![entry.clone()]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(store.path_of(&entry))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o077, 0);
        }
        let missing = block_on(store.adopt(&finished, new("2", AudioQuality::High, &[])));
        assert!(missing.is_err());
        assert_eq!(block_on(store.list()).unwrap().len(), 1);
    }

    #[test]
    fn releasing_some_tracks_leaves_the_rest_of_the_collection() {
        let root = tempfile::tempdir().unwrap();
        let (_lib, store) = open(root.path(), "42");
        let playlist = CollectionRef::new(CollectionKind::Playlist, "p");
        let one = put(
            &store,
            "1",
            b"a",
            AudioQuality::High,
            &[at(playlist.clone(), 0)],
        );
        let two = put(
            &store,
            "2",
            b"b",
            AudioQuality::High,
            &[at(playlist.clone(), 1), at(album("a"), 0)],
        );
        put(
            &store,
            "3",
            b"c",
            AudioQuality::High,
            &[at(playlist.clone(), 2)],
        );
        let mut kept = block_on(store.tracks_of(&playlist)).unwrap();
        kept.sort();
        assert_eq!(kept, ["1", "2", "3"]);

        let gone = block_on(store.release_tracks(&playlist, vec!["1".into(), "2".into()])).unwrap();
        assert_eq!(gone, vec!["1".to_string()]);
        assert!(!store.path_of(&one).exists());
        assert!(store.path_of(&two).exists());
        assert_eq!(block_on(store.tracks_of(&playlist)).unwrap(), ["3"]);
        assert_eq!(block_on(store.tracks_of(&album("a"))).unwrap(), ["2"]);

        block_on(store.remove(vec!["2".into(), "404".into()])).unwrap();
        assert!(!store.path_of(&two).exists());
        assert!(block_on(store.tracks_of(&album("a"))).unwrap().is_empty());
        assert_eq!(block_on(store.list()).unwrap().len(), 1);
    }

    /// (I2) Uma abertura concorrente da mesma pasta não varre o staging em
    /// voo da outra: nem o `.part` parcial, nem o finalizado aguardando o
    /// `adopt`, nem o `.bin` recém-renomeado (na graça).
    #[test]
    fn a_concurrent_open_keeps_in_flight_staging() {
        let root = tempfile::tempdir().unwrap();
        let (lib, store) = open(root.path(), "42");
        let dir = store.dir.clone();
        // Staging em voo do baixador: o parcial e o finalizado sem o `.part`.
        let staging = store.staging("1", "tagvoo").unwrap();
        fs::write(&staging, b"metade").unwrap();
        let finished = staging.with_extension("");
        fs::write(&finished, b"inteiro").unwrap();
        // `.bin` recém-renomeado de outra abertura (linha ainda a caminho).
        let fresh = dir.join(format!("{}.bin", file_stem("9")));
        fs::write(&fresh, b"novo").unwrap();
        // Outra abertura da mesma pasta, com a mesma conta.
        let store2 = block_on(DownloadStore::open(&lib, &root.path().join("offline"))).unwrap();
        assert!(staging.exists(), "o parcial em voo foi varrido");
        assert!(finished.exists(), "o finalizado em voo foi varrido");
        assert!(fresh.exists(), "o .bin recém-renomeado foi varrido");
        drop((lib, store, store2));
    }

    /// R7-4: a abertura reconcilia com o disco: linha sem arquivo sai,
    /// a que tem arquivo fica.
    #[test]
    fn downloads_reconciliam_com_o_disco() {
        let root = tempfile::tempdir().unwrap();
        let (lib, store) = open(root.path(), "42");
        put(&store, "viva", b"bytes-vivos", AudioQuality::Lossless, &[]);
        // Linha fantasma: o arquivo sumiu do disco (apagado por fora).
        block_on(lib.call(|conn| {
            conn.execute(
                "INSERT INTO downloads (track_id, container, codec, quality, size, file, \
                     title, artists, album_id, album_title, cover, duration_ms, created_ms, \
                     explicit, ai, artist_ids) VALUES \
                     ('fantasma', 'mp4', 'flac', 'LOSSLESS', 5, 'fantasma.bin', '', '[]', \
                     '', '', NULL, 0, 1, 0, 0, '[]')",
                [],
            )
            .map(|_| ())
        }))
        .unwrap();
        drop((lib, store));

        // Reabrir reconcilia: a fantasma some, a viva fica.
        let (_lib, again) = open(root.path(), "42");
        let ids: Vec<String> = block_on(again.list())
            .unwrap()
            .into_iter()
            .map(|entry| entry.track_id)
            .collect();
        assert!(ids.contains(&"viva".to_string()), "a com arquivo fica");
        assert!(!ids.contains(&"fantasma".to_string()), "a sem arquivo sai");
    }

    /// (I3) Os ids de artista da cópia guardada sobrevivem à reabertura: é
    /// com eles que o motor bloqueia sem rede e a listen leva os ids.
    #[test]
    fn artist_ids_survive_a_reopen() {
        let root = tempfile::tempdir().unwrap();
        let (lib, store) = open(root.path(), "42");
        let mut added = new("1", AudioQuality::High, &[at(album("a"), 0)]);
        added.meta.artist_ids = vec!["8847".into(), "555".into()];
        let mut part = store.begin("1").unwrap();
        part.write_all(b"audio").unwrap();
        block_on(store.commit(part, added)).unwrap();
        drop((lib, store));

        let (_lib, store) = open(root.path(), "42");
        let back = block_on(store.best_for("1", AudioQuality::Low))
            .unwrap()
            .expect("cópia guardada");
        assert_eq!(
            back.meta.artist_ids,
            vec!["8847".to_string(), "555".to_string()]
        );
        assert_eq!(back.meta.artists, vec!["Artista".to_string()]);
        assert_eq!(back.meta.album_id, "9");
    }
}
