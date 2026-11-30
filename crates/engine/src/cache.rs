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
//! continua valendo no cache (T45).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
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

/// O cache de áudio: um dir + um teto. Barato de clonar (só caminho e
/// número) — as resoluções o carregam por valor, como a loja local.
#[derive(Debug, Clone)]
pub struct AudioCache {
    dir: PathBuf,
    max_bytes: u64,
}

impl AudioCache {
    /// Um cache no `dir` com o teto dado em bytes.
    pub fn new(dir: PathBuf, max_bytes: u64) -> Self {
        Self { dir, max_bytes }
    }

    /// Um cache no `dir` com o teto da variável de ambiente (ou o padrão).
    pub fn with_defaults(dir: PathBuf) -> Self {
        Self {
            dir,
            max_bytes: Self::max_bytes_from_env(),
        }
    }

    /// O teto em vigor: a variável, ou o padrão quando ausente ou zerada.
    pub fn max_bytes_from_env() -> u64 {
        let raw = std::env::var(MAX_BYTES_ENV).unwrap_or_default();
        parse_bytes(&raw)
            .filter(|bytes| *bytes > 0)
            .unwrap_or(DEFAULT_MAX_BYTES)
    }

    /// O dir do cache (para os testes o observarem).
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// O teto em bytes (para os testes o conferirem).
    pub fn max_bytes(&self) -> u64 {
        self.max_bytes
    }

    /// O áudio guardado de `(faixa, qualidade)`, se COMPLETO: `.part`,
    /// vazio e ausente dão `None` (parcial nunca é servido). O acerto
    /// encosta no arquivo (vale como uso recente no LRU).
    pub fn find(&self, track: u64, quality: &str) -> Option<CacheHit> {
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
    pub fn find_best(&self, track: u64, wanted: &str) -> Option<CacheHit> {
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
    /// bytes; idempotente — a última escrita vale).
    pub fn store_meta(&self, track: u64, meta: &CacheMeta) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let bytes = serde_json::to_vec(meta)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        write_atomic(&self.dir, &format!("{track}.json"), &bytes)?;
        Ok(())
    }

    /// Guarda os bytes COMPLETOS do áudio (só o corpo inteiro chega aqui:
    /// o fetch só chama com a busca concluída). Recusa vazio e exige o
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
            if total <= self.max_bytes {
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
