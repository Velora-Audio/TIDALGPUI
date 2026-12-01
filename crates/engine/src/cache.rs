//! Cache de áudio em disco por (faixa, qualidade): a 2.ª reprodução da
//! mesma faixa não paga rede (r7 §3 C3, T45).
//!
//! A chave é o id da faixa + o rótulo da qualidade + a extensão do
//! container: `{id}-{QUALIDADE}.{ext}`, com o lado `{id}.json` dos
//! metadados (título, artista, duração e os rótulos do filtro de
//! conteúdo). Só arquivo COMPLETO vale: a gravação passa por um `.part`
//! e é renomeada no fim — `.part`, vazio ou ausente nunca é servido
//! (parcial nunca é usado). O teto é LRU por mtime: cada acerto encosta
//! no arquivo e cada gravação expulsa os mais velhos até caber — o
//! recém-gravado nunca sai na própria gravação.
//!
//! O motor continua sem saber de TIDAL: a qualidade aqui é só um rótulo
//! (`"HIGH"`, `"HI_RES_LOSSLESS"`…), higienizado para o nome do arquivo.
//! Sem o lado dos metadados o áudio nem é guardado nem servido: sem eles
//! o filtro de conteúdo (regra 14) não pode ser conferido — o filtro
//! continua valendo no cache.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::SystemTime;

use crate::decode::Container;

/// Teto padrão do cache em disco (2 GiB: as faixas servidas ficam em
/// poucos MB cada; o do Talune é 8 GiB).
pub const DEFAULT_MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// A variável que troca o teto sem recompilar (bytes, com sufixo K/M/G/T).
pub const MAX_BYTES_ENV: &str = "TIDALGPUI_AUDIO_CACHE_BYTES";

/// As extensões guardadas, uma por container.
const KNOWN_EXTS: [&str; 3] = ["flac", "m4a", "adts"];

/// Os metadados que a fase 1 já tem quando o áudio ainda baixa: título e
/// artista montam a fila sem rede, a duração alimenta a barra, e os
/// rótulos do filtro decidem se o cache pode servir.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CacheMeta {
    /// O título da faixa no catálogo.
    pub title: String,
    /// Os artistas, como a fila mostra.
    pub artist: String,
    /// A duração declarada, em segundos.
    pub duration_secs: u32,
    /// O TIDAL marca a faixa como explícita.
    pub explicit: bool,
    /// O TIDAL rotula a faixa como feita com IA.
    pub ai: bool,
}

/// Um áudio guardado e pronto para tocar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheHit {
    /// O rótulo da qualidade dos bytes (o da gravação).
    pub quality: String,
    /// O caminho do arquivo completo.
    pub path: PathBuf,
    /// O container dos bytes (pela extensão).
    pub container: Container,
}

/// O estado móvel do cache: o liga/desliga e o teto que os
/// Ajustes movem. Vive num `Arc` para que o app, o resolver e o fetch —
/// que guardam cada um o seu clone — passem a respeitar o novo valor na
/// hora, sem recriar o motor.
#[derive(Debug)]
struct CacheState {
    enabled: AtomicBool,
    max_bytes: AtomicU64,
}

/// O cache de áudio: um dir + o estado móvel partilhado. Barato de
/// clonar — e os clones PARTILHAM o liga/desliga e o teto: `set_enabled`
/// e `set_max_bytes` num clone valem em todos. As resoluções o carregam
/// por valor, como a loja local.
#[derive(Debug, Clone)]
pub struct AudioCache {
    dir: PathBuf,
    state: Arc<CacheState>,
}

impl AudioCache {
    /// Um cache no `dir` com o teto dado em bytes, LIGADO.
    pub fn new(dir: PathBuf, max_bytes: u64) -> Self {
        Self {
            dir,
            state: Arc::new(CacheState {
                enabled: AtomicBool::new(true),
                max_bytes: AtomicU64::new(max_bytes),
            }),
        }
    }

    /// Um cache no `dir` com o teto da variável de ambiente (ou o padrão),
    /// LIGADO.
    pub fn with_defaults(dir: PathBuf) -> Self {
        Self::new(dir, Self::max_bytes_from_env())
    }

    /// O teto em vigor: a variável, ou o padrão quando ausente ou zerada.
    pub fn max_bytes_from_env() -> u64 {
        Self::max_bytes_override().unwrap_or(DEFAULT_MAX_BYTES)
    }

    /// O teto da variável, quando definida e válida (`None` = ausente ou
    /// zerada — aí vale o das configurações).
    pub fn max_bytes_override() -> Option<u64> {
        let raw = std::env::var(MAX_BYTES_ENV).unwrap_or_default();
        parse_bytes(&raw).filter(|bytes| *bytes > 0)
    }

    /// O dir do cache (para os testes o observarem).
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// O teto em bytes (para os testes o conferirem).
    pub fn max_bytes(&self) -> u64 {
        self.state.max_bytes.load(Ordering::Relaxed)
    }

    /// O teto novo, na hora e para todos os clones (T46: os Ajustes movem
    /// sem recriar o motor). Não poda sozinho: quem baixa o teto chama
    /// [`Self::prune`] em seguida para o excedente sair do disco.
    pub fn set_max_bytes(&self, max_bytes: u64) {
        self.state.max_bytes.store(max_bytes, Ordering::Relaxed);
    }

    /// Se o cache serve e guarda (o liga/desliga dos Ajustes).
    pub fn is_enabled(&self) -> bool {
        self.state.enabled.load(Ordering::Relaxed)
    }

    /// Liga/desliga o cache, na hora e para todos os clones: desligado,
    /// `find`/`find_best` não servem e `store`/`store_meta` recusam — o
    /// guardado fica no disco e volta a valer ao religar.
    pub fn set_enabled(&self, enabled: bool) {
        self.state.enabled.store(enabled, Ordering::Relaxed);
    }

    /// O áudio guardado de `(faixa, qualidade)`, se COMPLETO: `.part`,
    /// vazio e ausente dão `None` (parcial nunca é servido), e desligado
    /// também dá `None`. O acerto encosta no arquivo (vale como uso
    /// recente no LRU).
    pub fn find(&self, track: u64, quality: &str) -> Option<CacheHit> {
        if !self.is_enabled() {
            return None;
        }
        let base = file_base(track, quality);
        KNOWN_EXTS
            .iter()
            .map(|ext| self.dir.join(format!("{base}.{ext}")))
            .find(|path| is_complete(path))
            .map(|path| {
                let container = container_of_ext(path.extension().and_then(|ext| ext.to_str()));
                touch(&path);
                CacheHit {
                    quality: sanitize(quality),
                    path,
                    container,
                }
            })
    }

    /// A melhor qualidade guardada da faixa quando a pedida não está: a
    /// exata primeiro, senão a maior até a pedida, senão a menor que há
    /// (o offline toca o que houver — como a cópia local `ANY_COPY`).
    /// Desligado, não serve (`None`).
    pub fn find_best(&self, track: u64, wanted: &str) -> Option<CacheHit> {
        if !self.is_enabled() {
            return None;
        }
        let wanted = sanitize(wanted);
        let mut have: Vec<(String, CacheHit)> = Vec::new();
        let entries = fs::read_dir(&self.dir).ok()?;
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some((id, quality, _)) = split_audio_name(&name) else {
                continue;
            };
            if id != track {
                continue;
            }
            let path = entry.path();
            if !is_complete(&path) {
                continue;
            }
            if have.iter().any(|(known, _)| known == &quality) {
                continue;
            }
            let container = container_of_ext(path.extension().and_then(|ext| ext.to_str()));
            have.push((
                quality.clone(),
                CacheHit {
                    quality,
                    path,
                    container,
                },
            ));
        }
        if have.is_empty() {
            return None;
        }
        // A exata vence; senão a maior até a pedida; senão a menor que há.
        if let Some(hit) = have.iter().find(|(quality, _)| quality == &wanted) {
            return Some(hit.1.clone());
        }
        let ceiling = quality_rank(&wanted);
        have.iter()
            .filter(|(quality, _)| quality_rank(quality) <= ceiling)
            .max_by_key(|(quality, _)| quality_rank(quality))
            .or_else(|| have.iter().min_by_key(|(quality, _)| quality_rank(quality)))
            .map(|(_, hit)| hit.clone())
    }

    /// Os metadados da faixa (o lado `{id}.json`), se íntegros.
    pub fn read_meta(&self, track: u64) -> Option<CacheMeta> {
        let bytes = fs::read(self.meta_path(track)).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    /// Grava o lado dos metadados da faixa (a fase 1 os tem antes dos
    /// bytes; idempotente — a última escrita vale). Desligado, recusa sem
    /// tocar o disco.
    pub fn store_meta(&self, track: u64, meta: &CacheMeta) -> io::Result<()> {
        if !self.is_enabled() {
            return Err(disabled_error());
        }
        fs::create_dir_all(&self.dir)?;
        let bytes = serde_json::to_vec(meta)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        write_atomic(&self.dir, &format!("{track}.json"), &bytes)?;
        Ok(())
    }

    /// Guarda os bytes COMPLETOS do áudio (só o corpo inteiro chega aqui:
    /// o fetch só chama com a busca concluída). Desligado, recusa sem
    /// tocar o disco. Recusa vazio e exige o
    /// lado dos metadados — sem ele o filtro não pode ser conferido e os
    /// bytes são descartados em vez de furá-lo. Grava atômico (`.part` +
    /// rename) e expulsa os mais velhos até o teto, sem expulsar o
    /// recém-gravado.
    pub fn store(
        &self,
        track: u64,
        quality: &str,
        container: Container,
        bytes: &[u8],
    ) -> io::Result<PathBuf> {
        if !self.is_enabled() {
            return Err(disabled_error());
        }
        if bytes.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "áudio vazio não entra no cache",
            ));
        }
        if self.read_meta(track).is_none() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "sem metadados: o filtro não pode ser conferido",
            ));
        }
        fs::create_dir_all(&self.dir)?;
        let name = format!("{}.{}", file_base(track, quality), ext_of(container));
        let path = write_atomic(&self.dir, &name, bytes)?;
        touch(&path);
        self.prune_except(Some(&path));
        Ok(path)
    }

    /// Expulsa os mais velhos até o teto (o LRU do T45).
    pub fn prune(&self) {
        self.prune_except(None);
    }

    /// O caminho de staging de um fluxo (`{base}.{ext}.part`, oculto com
    /// ponto: a poda, o `total_bytes` e o `find` nunca o tocam).
    pub fn stage_path(&self, track: u64, quality: &str, container: Container) -> PathBuf {
        self.dir.join(format!(
            ".{}.{}.part",
            file_base(track, quality),
            ext_of(container)
        ))
    }

    /// Anexa `chunk` ao staging do fluxo (cria o dir e o arquivo se
    /// preciso); devolve o total já em staging. O fluxo em voo nunca
    /// retém o arquivo inteiro em RAM: cada janela vai direto ao disco.
    pub fn stage_append(
        &self,
        track: u64,
        quality: &str,
        container: Container,
        chunk: &[u8],
    ) -> io::Result<u64> {
        if !self.is_enabled() {
            return Err(disabled_error());
        }
        fs::create_dir_all(&self.dir)?;
        let path = self.stage_path(track, quality, container);
        {
            use std::io::Write as _;
            let mut staging = fs::File::options().create(true).append(true).open(&path)?;
            staging.write_all(chunk)?;
        }
        Ok(fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0))
    }

    /// Promove o staging a áudio completo: exige o lado dos metadados
    /// (sem ele o filtro não pode ser conferido) e o tamanho anunciado;
    /// renomeia, encosta e poda como o `store`. Divergência de tamanho
    /// descarta o staging em vez de guardar parcial.
    pub fn stage_promote(
        &self,
        track: u64,
        quality: &str,
        container: Container,
        total: u64,
    ) -> io::Result<PathBuf> {
        if !self.is_enabled() {
            self.stage_discard(track, quality, container);
            return Err(disabled_error());
        }
        if self.read_meta(track).is_none() {
            self.stage_discard(track, quality, container);
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "sem metadados: o filtro não pode ser conferido",
            ));
        }
        let staging = self.stage_path(track, quality, container);
        let staged = fs::metadata(&staging).map(|meta| meta.len()).unwrap_or(0);
        if staged == 0 || staged != total {
            self.stage_discard(track, quality, container);
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "o staging não tem o arquivo inteiro",
            ));
        }
        let name = format!("{}.{}", file_base(track, quality), ext_of(container));
        let path = self.dir.join(&name);
        fs::rename(&staging, &path)?;
        touch(&path);
        self.prune_except(Some(&path));
        Ok(path)
    }

    /// Descarta o staging de um fluxo abandonado (melhor esforço).
    pub fn stage_discard(&self, track: u64, quality: &str, container: Container) {
        let _ = fs::remove_file(self.stage_path(track, quality, container));
    }

    /// O total de bytes em áudios guardados (para os testes conferirem o
    /// teto sem reler o dir).
    pub fn total_bytes(&self) -> u64 {
        let mut total = 0;
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return 0;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || !is_audio_name(&name) {
                continue;
            }
            if let Ok(meta) = fs::metadata(entry.path())
                && meta.is_file()
            {
                total += meta.len();
            }
        }
        total
    }

    /// O lado dos metadados da faixa.
    fn meta_path(&self, track: u64) -> PathBuf {
        self.dir.join(format!("{track}.json"))
    }

    /// Expulsa os áudios mais velhos até o teto, sem expulsar `keep`;
    /// limpa vazio e lado órfão (sem nenhum áudio da faixa) de passagem.
    /// Tudo no melhor esforço: falhar aqui nunca derruba a reprodução.
    fn prune_except(&self, keep: Option<&Path>) {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };
        let mut audios: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
        let mut total = 0u64;
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            // Temporário em voo: nunca toca.
            if name.starts_with('.') || !is_audio_name(&name) {
                continue;
            }
            let Ok(meta) = fs::metadata(&path) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            if meta.len() == 0 {
                let _ = fs::remove_file(&path);
                continue;
            }
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            total += meta.len();
            audios.push((modified, meta.len(), path));
        }
        // Os mais velhos primeiro (desempate determinístico).
        audios.sort();
        for (_, len, path) in &audios {
            if total <= self.max_bytes() {
                break;
            }
            if Some(path.as_path()) == keep {
                continue;
            }
            if fs::remove_file(path).is_ok() {
                total -= len;
            }
        }
        // Lado sem nenhum áudio da faixa não serve para nada: sai.
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(stem) = name.strip_suffix(".json") else {
                continue;
            };
            let Ok(track) = stem.parse::<u64>() else {
                continue;
            };
            if self.audios_of(track) == 0 {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    /// Quantos áudios completos a faixa tem guardados.
    fn audios_of(&self, track: u64) -> usize {
        let prefix = format!("{track}-");
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return 0;
        };
        entries
            .flatten()
            .filter(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                name.starts_with(&prefix) && is_audio_name(&name) && is_complete(&entry.path())
            })
            .count()
    }
}

/// A extensão guardada de cada container.
pub fn ext_of(container: Container) -> &'static str {
    match container {
        Container::Flac => "flac",
        Container::Mp4 => "m4a",
        Container::Adts => "adts",
    }
}

/// O container de cada extensão guardada (o padrão é MP4, como no BTS).
fn container_of_ext(ext: Option<&str>) -> Container {
    match ext {
        Some("flac") => Container::Flac,
        Some("adts") => Container::Adts,
        _ => Container::Mp4,
    }
}

/// O posto da qualidade na escada (a mesma ordem do `AudioQuality`).
fn quality_rank(label: &str) -> u8 {
    match label {
        "LOW" => 0,
        "HIGH" => 1,
        "LOSSLESS" => 2,
        "HI_RES_LOSSLESS" | "HI_RES" | "HIRES_LOSSLESS" => 3,
        _ => 1,
    }
}

/// O rótulo higienizado para o nome do arquivo (só `[A-Za-z0-9_-]`).
fn sanitize(quality: &str) -> String {
    let clean: String = quality
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if clean.is_empty() {
        String::from("q")
    } else {
        clean
    }
}

/// A base do nome do áudio: `{id}-{QUALIDADE}` higienizada.
fn file_base(track: u64, quality: &str) -> String {
    format!("{}-{}", track, sanitize(quality))
}

/// Parte `{id}-{QUALIDADE}.{ext}` nas três peças, se o formato confere.
fn split_audio_name(name: &str) -> Option<(u64, String, String)> {
    let (stem, ext) = name.rsplit_once('.')?;
    if !KNOWN_EXTS.contains(&ext) {
        return None;
    }
    let (id, quality) = stem.split_once('-')?;
    let track = id.parse::<u64>().ok()?;
    if quality.is_empty() {
        return None;
    }
    Some((track, quality.to_string(), ext.to_string()))
}

/// É um nome de áudio do cache (para a poda não tocar no resto do dir).
fn is_audio_name(name: &str) -> bool {
    split_audio_name(name).is_some()
}

/// Existe, é arquivo e tem bytes: completo (nunca parcial).
fn is_complete(path: &Path) -> bool {
    matches!(fs::metadata(path), Ok(meta) if meta.is_file() && meta.len() > 0)
}

/// Encosta no arquivo (vale como uso recente no LRU), no melhor esforço.
fn touch(path: &Path) {
    if let Ok(file) = fs::File::options().write(true).open(path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

/// Grava `bytes` em `dir/name` por temporário + rename (atômico): quem
/// procura só vê o arquivo quando ele está inteiro.
fn write_atomic(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|t| t.as_nanos())
        .unwrap_or(0);
    let tmp = dir.join(format!(".{}.{}.{}.part", name, std::process::id(), nanos));
    fs::write(&tmp, bytes)?;
    if let Ok(file) = fs::File::open(&tmp) {
        let _ = file.sync_all();
    }
    let path = dir.join(name);
    fs::rename(&tmp, &path)?;
    Ok(path)
}

/// A recusa com o cache desligado: quem chama com `let _` a ignora e
/// segue sem guardar.
fn disabled_error() -> io::Error {
    io::Error::other("cache de áudio desligado")
}

/// O teto da variável: número com sufixo opcional K/M/G/T.
fn parse_bytes(raw: &str) -> Option<u64> {
    let text = raw.trim();
    if text.is_empty() {
        return None;
    }
    let (number, factor) = match text.chars().last()? {
        'k' | 'K' => (&text[..text.len() - 1], 1024u64),
        'm' | 'M' => (&text[..text.len() - 1], 1024 * 1024),
        'g' | 'G' => (&text[..text.len() - 1], 1024 * 1024 * 1024),
        't' | 'T' => (&text[..text.len() - 1], 1024 * 1024 * 1024 * 1024),
        _ => (text, 1),
    };
    number.trim().parse::<u64>().ok()?.checked_mul(factor)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Um cache vazio num dir temporário, com o teto dado.
    fn empty_cache(max_bytes: u64) -> (tempfile::TempDir, AudioCache) {
        let dir = tempfile::tempdir().expect("dir temporário do teste");
        let cache = AudioCache::new(dir.path().to_path_buf(), max_bytes);
        (dir, cache)
    }

    /// Os metadados de uma faixa qualquer do teste.
    fn meta() -> CacheMeta {
        CacheMeta {
            title: "Faixa".to_string(),
            artist: "Artista".to_string(),
            duration_secs: 369,
            explicit: false,
            ai: false,
        }
    }

    /// Guarda e acha de volta: o áudio e o lado valem.
    #[test]
    fn guarda_e_acha_arquivo_completo() {
        let (_dir, cache) = empty_cache(1024 * 1024);
        cache.store_meta(7, &meta()).expect("lado");
        let bytes = vec![1u8; 100];
        let path = cache
            .store(7, "HIGH", Container::Mp4, &bytes)
            .expect("guarda");
        assert_eq!(fs::read(&path).expect("lê"), bytes);
        let hit = cache.find(7, "HIGH").expect("acha");
        assert_eq!(hit.path, path);
        assert_eq!(hit.quality, "HIGH");
        assert_eq!(hit.container, Container::Mp4);
        assert_eq!(cache.read_meta(7).expect("lado"), meta());
        assert_eq!(cache.total_bytes(), 100);
    }

    /// Parcial nunca é servido: `.part`, vazio e ausente dão `None`, e
    /// vazio nem entra.
    #[test]
    fn parcial_nunca_e_servido() {
        let (_dir, cache) = empty_cache(1024 * 1024);
        cache.store_meta(7, &meta()).expect("lado");
        // Um temporário em voo com o formato interno.
        fs::write(cache.dir().join(".7-HIGH.1.2.part"), [9u8; 50]).expect("part");
        // Um áudio zerado (queda no meio da gravação).
        fs::write(cache.dir().join("7-HIGH.m4a"), []).expect("zerado");
        assert!(cache.find(7, "HIGH").is_none(), "parcial não serve");
        assert!(
            cache.store(7, "HIGH", Container::Mp4, &[]).is_err(),
            "vazio não entra"
        );
        assert!(cache.find(8, "HIGH").is_none(), "ausente não serve");
        assert!(cache.find_best(7, "HIGH").is_none(), "nem o melhor acha");
    }

    /// Áudio sem o lado não é guardado: sem metadados o filtro não pode
    /// ser conferido — os bytes são descartados em vez de furá-lo.
    #[test]
    fn audio_sem_lado_nao_e_guardado() {
        let (_dir, cache) = empty_cache(1024 * 1024);
        let error = cache
            .store(7, "HIGH", Container::Mp4, &[1u8; 10])
            .expect_err("sem lado não guarda");
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert!(cache.find(7, "HIGH").is_none());
    }

    /// O teto LRU expulsa o mais velho: com teto para dois áudios, o
    /// terceiro expulsa o primeiro — o recém-gravado nunca sai.
    #[test]
    fn teto_lru_expulsa_o_mais_velho() {
        let (_dir, cache) = empty_cache(200);
        for (id, age_secs) in [(1u64, 300), (2, 200), (3, 100)] {
            cache.store_meta(id, &meta()).expect("lado");
            let path = cache
                .store(id, "HIGH", Container::Mp4, &[7u8; 100])
                .expect("guarda");
            // Idades distintas e ordenadas: o 1 é o mais velho.
            let when = SystemTime::now() - std::time::Duration::from_secs(age_secs);
            fs::File::options()
                .write(true)
                .open(&path)
                .expect("abre")
                .set_modified(when)
                .expect("envelhece");
        }
        cache.prune();
        assert!(cache.total_bytes() <= 200, "o teto vale");
        assert!(cache.find(1, "HIGH").is_none(), "o mais velho saiu");
        assert!(cache.find(2, "HIGH").is_some(), "o do meio fica");
        assert!(cache.find(3, "HIGH").is_some(), "o novo fica");
        // O lado do expulso saiu junto (não serve para nada sozinho).
        assert!(cache.read_meta(1).is_none(), "lado órfão sai");
        assert!(cache.read_meta(2).is_some(), "lado usado fica");
    }

    /// A melhor qualidade sem rede: a exata vence; sem ela, a maior até a
    /// pedida; sem nenhuma até, a menor que há.
    #[test]
    fn acha_melhor_qualidade_sem_rede() {
        let (_dir, cache) = empty_cache(1024 * 1024);
        cache.store_meta(7, &meta()).expect("lado");
        cache
            .store(7, "LOW", Container::Mp4, &[1u8; 10])
            .expect("low");
        cache
            .store(7, "HIGH", Container::Mp4, &[2u8; 10])
            .expect("high");
        assert_eq!(cache.find_best(7, "HIGH").expect("exata").quality, "HIGH");
        assert_eq!(cache.find_best(7, "LOSSLESS").expect("até").quality, "HIGH");
        assert_eq!(cache.find_best(7, "LOW").expect("piso").quality, "LOW");
        // Só LOW guardada e pedida acima: a menor que há toca.
        let (_dir, cache) = empty_cache(1024 * 1024);
        cache.store_meta(9, &meta()).expect("lado");
        cache
            .store(9, "HIGH", Container::Mp4, &[2u8; 10])
            .expect("high");
        assert_eq!(cache.find_best(9, "LOW").expect("menor").quality, "HIGH");
        assert!(cache.find_best(10, "LOW").is_none(), "outra faixa não");
    }

    /// Rótulo sujo não sai do dir: `../` vira `_` no nome do arquivo.
    #[test]
    fn rotulo_sujo_nao_sai_do_dir() {
        let (_dir, cache) = empty_cache(1024 * 1024);
        cache.store_meta(7, &meta()).expect("lado");
        let path = cache
            .store(7, "../../etc", Container::Flac, &[1u8; 10])
            .expect("guarda higienizado");
        assert_eq!(path.parent(), Some(cache.dir()), "fora do dir");
        let name = path.file_name().expect("nome").to_string_lossy();
        assert!(
            !name.contains('/') && !name.contains(".."),
            "sem fuga: {name}"
        );
        assert!(cache.find(7, "../../etc").is_some(), "acha pelo sujo");
    }

    /// O teto novo vale para todos os clones na hora e a poda
    /// apaga o excedente: baixar o teto nunca deixa o disco acima dele.
    #[test]
    fn teto_novo_apaga_o_excedente_em_todos_os_clones() {
        let (_dir, cache) = empty_cache(4096);
        let clone = cache.clone();
        for id in [1u64, 2, 3] {
            cache.store_meta(id, &meta()).expect("lado");
            cache
                .store(id, "HIGH", Container::Mp4, &[7u8; 400])
                .expect("guarda");
        }
        assert_eq!(cache.total_bytes(), 1200);
        // O teto cai no clone e vale no original: o estado é partilhado.
        clone.set_max_bytes(800);
        assert_eq!(cache.max_bytes(), 800);
        cache.prune();
        assert!(cache.total_bytes() <= 800, "o excedente saiu");
        assert!(clone.total_bytes() <= 800, "o clone vê o mesmo disco");
    }

    /// Desligado, o cache nem guarda nem serve: o disco fica
    /// intacto e a fila volta a pagar rede. Religar reativa o guardado.
    #[test]
    fn desligado_nem_guarda_nem_serve() {
        let (_dir, cache) = empty_cache(1024 * 1024);
        cache.store_meta(7, &meta()).expect("lado");
        cache
            .store(7, "HIGH", Container::Mp4, &[1u8; 100])
            .expect("guarda ligado");
        cache.set_enabled(false);
        assert!(cache.find(7, "HIGH").is_none(), "desligado não serve");
        assert!(cache.find_best(7, "HIGH").is_none(), "nem o melhor serve");
        assert!(
            cache.store(8, "HIGH", Container::Mp4, &[1u8; 10]).is_err(),
            "desligado não guarda"
        );
        cache.set_enabled(true);
        assert!(cache.find(7, "HIGH").is_some(), "religou, serve de novo");
    }

    /// A variável de ambiente troca o teto (sufixos K/M/G/T valem).
    #[test]
    fn variavel_de_ambiente_troca_o_teto() {
        assert_eq!(parse_bytes(""), None);
        assert_eq!(parse_bytes("0"), Some(0));
        assert_eq!(parse_bytes("512"), Some(512));
        assert_eq!(parse_bytes("2K"), Some(2048));
        assert_eq!(parse_bytes("3m"), Some(3 * 1024 * 1024));
        assert_eq!(parse_bytes("2G"), Some(2 * 1024 * 1024 * 1024));
    }
}
