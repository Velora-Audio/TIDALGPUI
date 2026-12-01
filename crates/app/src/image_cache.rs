//! O cache de capas em disco: as fixas (jpg) e o mp4 da capa animada.
//!
//! A capa é SEMPRE baixada na resolução máxima servida (1280×1280; o mp4
//! na maior disponível) e os tamanhos menores que a UI pede saem desse
//! arquivo — um pedido de 160 e outro de 640 da mesma capa viram UMA
//! requisição à URL 1280. Os arquivos levam `sha256(url_canônica)` no
//! nome, então a busca é O(1) sem índice: [`ImageCache::get`] é síncrono
//! e a UI pinta o caminho local no 1.º quadro, sem flash e sem placeholder.
//!
//! O orçamento é dividido — 1/3 para as fixas, 2/3 para os mp4 — para o
//! vídeo nunca expulsar a fixa ([`ImageCache::evict`] por tipo). Cada
//! acerto encosta no arquivo, então o LRU é de uso real; a gravação poupa
//! o recém-gravado. Teto por entrada + allowlist de content-type barram
//! lixo. As versões desfocadas (o fundo do now playing) também ficam em
//! cache, sob a mesma chave canônica com outro sufixo.

use std::collections::HashSet;
use std::fs;
use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use sha2::{Digest, Sha256};

/// O lado máximo servido das capas: todo pedido baixa esta resolução e
/// os tamanhos menores saem do arquivo guardado.
pub const MAX_COVER_PX: u32 = 1280;

/// O dir das capas dentro do cache do app.
pub const COVER_CACHE_DIR: &str = "covers";

/// A variável que troca o teto sem recompilar (bytes, com sufixo K/M/G/T).
pub const COVER_CACHE_BYTES_ENV: &str = "TIDALGPUI_COVER_CACHE_BYTES";

/// O teto padrão do cache de capas: 1 GiB.
pub const COVER_CACHE_DEFAULT_BYTES: u64 = 1024 * 1024 * 1024;

/// Os tetos que os Ajustes oferecem para o cache de capas: 1 GiB,
/// 512 MiB e 256 MiB.
pub const COVER_CACHE_SIZES: [u64; 3] = [1024 * 1024 * 1024, 512 * 1024 * 1024, 256 * 1024 * 1024];

/// O teto por capa fixa: acima disso, nem guarda (capa íntegra do TIDAL
/// tem poucos MB; algo maior é lixo ou resposta errada).
pub const MAX_STILL_BYTES: u64 = 16 * 1024 * 1024;

/// O teto por mp4 de capa animada: acima disso, nem guarda.
pub const MAX_VIDEO_BYTES: u64 = 512 * 1024 * 1024;

/// Os content-types aceitos para as capas fixas.
pub const STILL_CONTENT_TYPES: [&str; 3] = ["image/jpeg", "image/png", "image/webp"];

/// Os content-types aceitos para a capa animada.
pub const VIDEO_CONTENT_TYPES: [&str; 1] = ["video/mp4"];

/// A URL canônica da capa: o segmento final `{largura}x{altura}.{ext}`
/// vira `1280x1280.{ext}`. Pedidos de 160 e 640 da mesma capa caem no
/// mesmo arquivo — e a rede só vê a URL máxima. Sem o padrão de tamanho,
/// a URL volta como está (continua guardável, só não deduplica).
pub fn canonical_cover_url(url: &str) -> String {
    let Some(barra) = url.rfind('/') else {
        return url.to_string();
    };
    let (base, cauda) = url.split_at(barra + 1);
    let Some(ponto) = cauda.rfind('.') else {
        return url.to_string();
    };
    let (medidas, ext) = cauda.split_at(ponto);
    if !matches!(ext, ".jpg" | ".jpeg" | ".png" | ".webp" | ".mp4") {
        return url.to_string();
    }
    let Some((largura, altura)) = medidas.split_once('x') else {
        return url.to_string();
    };
    if largura.parse::<u32>().is_err() || altura.parse::<u32>().is_err() {
        return url.to_string();
    }
    format!("{base}{MAX_COVER_PX}x{MAX_COVER_PX}{ext}")
}

/// Se a URL (canônica ou não) é da capa animada (mp4).
pub fn is_video_url(url: &str) -> bool {
    url.rsplit('/').next().is_some_and(|cauda| {
        cauda
            .rsplit('.')
            .next()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"))
    })
}

/// O hex do sha256 da URL canônica: o nome do arquivo no disco.
fn digest_hex(canonical: &str) -> String {
    let mut hex = String::with_capacity(64);
    for byte in Sha256::digest(canonical.as_bytes()) {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

/// O motivo da recusa de uma gravação (nunca vira arquivo parcial).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    /// O content-type não está na allowlist do tipo (ou veio vazio).
    ContentType,
    /// Vazio ou acima do teto por entrada.
    TooLarge,
    /// O disco recusou a gravação.
    Io(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ContentType => write!(f, "content-type fora da allowlist"),
            Self::TooLarge => write!(f, "acima do teto por entrada"),
            Self::Io(error) => write!(f, "disco recusou: {error}"),
        }
    }
}

/// O uso do cache em disco, por tipo (para os Ajustes mostrarem).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CacheUsage {
    /// Os bytes das capas fixas (inclui as desfocadas).
    pub still_bytes: u64,
    /// Os bytes dos mp4.
    pub video_bytes: u64,
    /// Quantas fixas há guardadas.
    pub still_files: u64,
    /// Quantos mp4 há guardados.
    pub video_files: u64,
}

impl CacheUsage {
    /// A soma dos dois tipos.
    pub fn total_bytes(self) -> u64 {
        self.still_bytes + self.video_bytes
    }
}

/// De onde a UI tira a capa: o caminho local (cache quente, pinta no
/// 1.º quadro) ou a URL remota (cache frio, baixa e guarda).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoverSource {
    /// O arquivo já está no disco: o `img` pinta direto, sem flash.
    Local(PathBuf),
    /// Ainda não está guardada: o `img` pede a rede (que guarda).
    Remote(String),
}

/// O cache de capas: um dir + o teto móvel partilhado. Barato de clonar
/// — os clones PARTILHAM o teto: `set_max_bytes` num clone vale em todos,
/// então os Ajustes aplicam sem recriar ninguém.
#[derive(Debug, Clone)]
pub struct ImageCache {
    dir: PathBuf,
    max_bytes: Arc<AtomicU64>,
    in_flight: Arc<Mutex<HashSet<String>>>,
}

impl ImageCache {
    /// Um cache no `dir` com o teto dado em bytes.
    pub fn new(dir: PathBuf, max_bytes: u64) -> Self {
        Self {
            dir,
            max_bytes: Arc::new(AtomicU64::new(max_bytes)),
            in_flight: Arc::new(Mutex::new(HashSet::new())),
        }
    }

    /// O dir do cache (para os testes o observarem).
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// O teto em bytes (para os testes o conferirem).
    pub fn max_bytes(&self) -> u64 {
        self.max_bytes.load(Ordering::Relaxed)
    }

    /// Troca o teto e apaga o excedente na hora.
    pub fn set_max_bytes(&self, max_bytes: u64) {
        self.max_bytes.store(max_bytes, Ordering::Relaxed);
        self.prune();
    }

    /// O teto da variável de ambiente, quando definida e válida (`None` =
    /// ausente ou zerada — aí vale o das configurações).
    pub fn max_bytes_override() -> Option<u64> {
        let raw = std::env::var(COVER_CACHE_BYTES_ENV).unwrap_or_default();
        parse_bytes(&raw).filter(|bytes| *bytes > 0)
    }

    /// O orçamento das fixas: 1/3 do teto (o mp4 nunca expulsa a fixa).
    pub fn still_budget(&self) -> u64 {
        self.max_bytes() / 3
    }

    /// O orçamento dos mp4: os 2/3 restantes do teto.
    pub fn video_budget(&self) -> u64 {
        self.max_bytes() - self.still_budget()
    }

    /// O caminho do arquivo da `url` (canoniza antes do hash).
    pub fn path_for(&self, url: &str) -> PathBuf {
        let canonical = canonical_cover_url(url);
        let ext = canonical
            .rsplit('.')
            .next()
            .filter(|ext| {
                ["jpg", "jpeg", "png", "webp", "mp4"].contains(&ext.to_ascii_lowercase().as_str())
            })
            .unwrap_or("jpg");
        self.dir.join(format!("{}.{ext}", digest_hex(&canonical)))
    }

    /// O caminho da versão desfocada da `url` (o fundo do now playing):
    /// a mesma chave canônica, com outro sufixo.
    pub fn path_for_blurred(&self, url: &str) -> PathBuf {
        let canonical = canonical_cover_url(url);
        self.dir
            .join(format!("{}-desfocada.jpg", digest_hex(&canonical)))
    }

    /// A capa guardada da `url`, se COMPLETA: vazio e ausente dão `None`
    /// (parcial nunca é servido). O acerto encosta no arquivo (vale como
    /// uso recente no LRU).
    pub fn get(&self, url: &str) -> Option<PathBuf> {
        acertar(&self.path_for(url))
    }

    /// A versão desfocada guardada da `url`, se completa (com `touch`).
    pub fn get_blurred(&self, url: &str) -> Option<PathBuf> {
        acertar(&self.path_for_blurred(url))
    }

    /// Guarda os `bytes` da `url` (sempre sob a chave canônica máxima):
    /// content-type fora da allowlist ou tamanho acima do teto por
    /// entrada recusam sem tocar o disco; a gravação passa por um `.part`
    /// e é renomeada no fim. Depois de guardar, expulsa os mais velhos do
    /// mesmo tipo até caber — o recém-gravado nunca sai na própria
    /// gravação.
    pub fn store(
        &self,
        url: &str,
        bytes: &[u8],
        content_type: &str,
    ) -> Result<PathBuf, StoreError> {
        let video = is_video_url(url);
        let allowlist = if video {
            VIDEO_CONTENT_TYPES.as_slice()
        } else {
            STILL_CONTENT_TYPES.as_slice()
        };
        let tipo = content_type.split(';').next().unwrap_or("").trim();
        if !allowlist
            .iter()
            .any(|aceito| tipo.eq_ignore_ascii_case(aceito))
        {
            return Err(StoreError::ContentType);
        }
        let teto = if video {
            MAX_VIDEO_BYTES
        } else {
            MAX_STILL_BYTES
        };
        if bytes.is_empty() || bytes.len() as u64 > teto {
            return Err(StoreError::TooLarge);
        }
        let caminho = self.path_for(url);
        gravar_atomico(&self.dir, &caminho, bytes)
            .map_err(|error| StoreError::Io(error.to_string()))?;
        self.evict(Some(&caminho));
        Ok(caminho)
    }

    /// Guarda a versão desfocada (jpeg do fundo) da `url`.
    pub fn store_blurred(&self, url: &str, jpeg: &[u8]) -> Result<PathBuf, StoreError> {
        if jpeg.is_empty() || jpeg.len() as u64 > MAX_STILL_BYTES {
            return Err(StoreError::TooLarge);
        }
        let caminho = self.path_for_blurred(url);
        gravar_atomico(&self.dir, &caminho, jpeg)
            .map_err(|error| StoreError::Io(error.to_string()))?;
        self.evict(Some(&caminho));
        Ok(caminho)
    }

    /// Baixa a `url` (na resolução máxima canônica) com `download` e
    /// guarda: com o cache quente, nem chama a rede. O `download` recebe
    /// a URL canônica e devolve os bytes + o content-type da resposta.
    /// Duas chamadas seguidas da mesma capa (160 e 640) viram UMA
    /// requisição à URL 1280.
    pub async fn fetch_with<F, Fut, E>(&self, url: &str, download: F) -> Option<PathBuf>
    where
        F: FnOnce(String) -> Fut,
        Fut: Future<Output = Result<(Vec<u8>, String), E>>,
    {
        if let Some(hit) = self.get(url) {
            return Some(hit);
        }
        let canonica = canonical_cover_url(url);
        if !self.marcar_voo(&canonica) {
            return self.get(url);
        }
        let baixado = download(canonica).await;
        self.desmarcar_voo(&canonical_cover_url(url));
        let (bytes, tipo) = baixado.ok()?;
        self.store(url, &bytes, &tipo).ok()
    }

    /// O [`fetch_with`](Self::fetch_with) com o reqwest de verdade.
    pub async fn fetch(&self, url: &str) -> Option<PathBuf> {
        self.fetch_with(url, baixar_canonical).await
    }

    /// Expulsa os mais velhos de cada tipo até caber no orçamento (1/3
    /// fixas + 2/3 mp4), sem tocar no `keep` (o recém-gravado).
    pub fn evict(&self, keep: Option<&Path>) {
        self.evict_tipo(false, keep);
        self.evict_tipo(true, keep);
    }

    /// Expulsa o excedente dos dois tipos (o mesmo que `evict(None)`).
    pub fn prune(&self) {
        self.evict(None);
    }

    /// O uso em disco por tipo (para os Ajustes).
    pub fn usage(&self) -> CacheUsage {
        let mut uso = CacheUsage::default();
        for (_, tamanho, _) in self.listados(false) {
            uso.still_bytes += tamanho;
            uso.still_files += 1;
        }
        for (_, tamanho, _) in self.listados(true) {
            uso.video_bytes += tamanho;
            uso.video_files += 1;
        }
        uso
    }

    /// Apaga tudo o que foi guardado (o Limpar dos Ajustes): os
    /// completos e os `.part` órfãos de baixas interrompidas.
    pub fn clear(&self) {
        let Ok(entradas) = fs::read_dir(self.dir()) else {
            return;
        };
        for entrada in entradas.flatten() {
            let caminho = entrada.path();
            if caminho.is_file() {
                let _ = fs::remove_file(caminho);
            }
        }
    }

    /// Marca a canônica em voo (`false` = outra baixa já leva).
    fn marcar_voo(&self, canonica: &str) -> bool {
        self.in_flight
            .lock()
            .expect("voos do cache de capas")
            .insert(canonica.to_string())
    }

    /// Tira a canônica do voo (no fim da baixa, com erro ou não).
    fn desmarcar_voo(&self, canonica: &str) {
        self.in_flight
            .lock()
            .expect("voos do cache de capas")
            .remove(canonica);
    }

    /// Expulsa os mais velhos do tipo até caber no orçamento dele, sem
    /// tocar no `keep` (o recém-gravado).
    fn evict_tipo(&self, video: bool, keep: Option<&Path>) {
        let teto = if video {
            self.video_budget()
        } else {
            self.still_budget()
        };
        let listados = self.listados(video);
        let mut total: u64 = listados.iter().map(|(_, tamanho, _)| tamanho).sum();
        for (caminho, tamanho, _) in &listados {
            if total <= teto {
                break;
            }
            if keep.is_some_and(|guardado| guardado == caminho) {
                continue;
            }
            if fs::remove_file(caminho).is_ok() {
                total = total.saturating_sub(*tamanho);
            }
        }
    }

    /// (caminho, tamanho, modificado) dos arquivos COMPLETOS do tipo, do
    /// mais velho ao mais novo. O staging `.part` nunca entra: parcial
    /// não é servido nem conta no orçamento.
    fn listados(&self, video: bool) -> Vec<(PathBuf, u64, SystemTime)> {
        let mut saidas = Vec::new();
        let Ok(entradas) = fs::read_dir(self.dir()) else {
            return saidas;
        };
        for entrada in entradas.flatten() {
            let caminho = entrada.path();
            if !caminho.is_file() {
                continue;
            }
            if entrada.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let eh_video = caminho
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"));
            if eh_video != video {
                continue;
            }
            let Ok(meta) = entrada.metadata() else {
                continue;
            };
            if !meta.is_file() || meta.len() == 0 {
                continue;
            }
            saidas.push((
                caminho,
                meta.len(),
                meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            ));
        }
        saidas.sort_by(|a, b| a.2.cmp(&b.2).then_with(|| a.0.cmp(&b.0)));
        saidas
    }
}

/// O arquivo COMPLETO no `caminho` (com `touch`): vazio e ausente dão
/// `None` — parcial nunca é servido.
fn acertar(caminho: &Path) -> Option<PathBuf> {
    match fs::metadata(caminho) {
        Ok(meta) if meta.is_file() && meta.len() > 0 => {
            tocar(caminho);
            Some(caminho.to_path_buf())
        }
        _ => None,
    }
}

/// Encosta no arquivo (vale como uso recente no LRU), no melhor esforço.
fn tocar(caminho: &Path) {
    if let Ok(arquivo) = fs::File::options().write(true).open(caminho) {
        let _ = arquivo.set_modified(SystemTime::now());
    }
}

/// Grava `bytes` em `caminho` por temporário + rename (atômico): quem
/// procura só vê o arquivo quando ele está inteiro.
fn gravar_atomico(dir: &Path, caminho: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let nome = caminho
        .file_name()
        .and_then(|nome| nome.to_str())
        .unwrap_or("capa");
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|tempo| tempo.as_nanos())
        .unwrap_or(0);
    let tmp = dir.join(format!(".{nome}.{}.{nanos}.part", std::process::id()));
    fs::write(&tmp, bytes)?;
    if let Ok(arquivo) = fs::File::open(&tmp) {
        let _ = arquivo.sync_all();
    }
    fs::rename(&tmp, caminho)?;
    Ok(caminho.to_path_buf())
}

/// Baixa a URL canônica com o reqwest: os bytes + o content-type da
/// resposta (vazio quando o servidor não manda).
async fn baixar_canonical(canonica: String) -> Result<(Vec<u8>, String), reqwest::Error> {
    let resposta = reqwest::get(canonica).await?;
    let tipo = resposta
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|valor| valor.to_str().ok())
        .unwrap_or("")
        .to_string();
    Ok((resposta.bytes().await?.to_vec(), tipo))
}

/// A origem da capa para a UI: local quando o cache está quente.
pub fn cover_source_for(cache: Option<&ImageCache>, url: &str) -> CoverSource {
    match cache.and_then(|cache| cache.get(url)) {
        Some(caminho) => CoverSource::Local(caminho),
        None => CoverSource::Remote(url.to_string()),
    }
}

/// A origem da capa pelo cache global (sem global, sempre remota).
pub fn cover_source(url: &str) -> CoverSource {
    cover_source_for(global(), url)
}

/// O `img` da capa: o arquivo local no cache quente (pinta no 1.º
/// quadro, sem flash) ou a URL remota (o cliente HTTP guarda ao baixar).
/// O caminho local passa como `PathBuf` de propósito: como `String` o
/// GPUI o tomaria por URI remota.
pub fn cover_img(url: &str) -> gpui_kit::Img {
    match cover_source(url) {
        CoverSource::Local(caminho) => gpui_kit::img(caminho),
        CoverSource::Remote(url) => gpui_kit::img(url),
    }
}

static GLOBAL: OnceLock<ImageCache> = OnceLock::new();

/// Instala o cache global das capas (na abertura, com o dir e o teto das
/// configurações). Chamar duas vezes mantém o primeiro.
pub fn init_global(dir: PathBuf, max_bytes: u64) -> &'static ImageCache {
    GLOBAL.get_or_init(|| ImageCache::new(dir, max_bytes))
}

/// O cache global, quando instalado.
pub fn global() -> Option<&'static ImageCache> {
    GLOBAL.get()
}

/// O atalho do cache quente para os `img`: o caminho local, ou `None`.
pub fn global_get(url: &str) -> Option<PathBuf> {
    global().and_then(|cache| cache.get(url))
}

/// Aplica o teto novo no cache global (os Ajustes, sem recriar).
pub fn apply_budget(max_bytes: u64) {
    if let Some(cache) = global() {
        cache.set_max_bytes(max_bytes);
    }
}

/// Aquece o cache com as `urls` fora da thread da UI (a próxima faixa da
/// fila e os cards visíveis): só baixa o que falta, sem travar a tela.
pub fn prefetch(urls: Vec<String>) {
    let Some(cache) = global().cloned() else {
        return;
    };
    let faltantes: Vec<String> = urls
        .into_iter()
        .filter(|url| cache.get(url).is_none())
        .collect();
    if faltantes.is_empty() {
        return;
    }
    crate::runtime::spawn(async move {
        for url in faltantes {
            let _ = cache.fetch(&url).await;
        }
    });
}

/// Os bytes com o sufixo K/M/G/T (`1G` = 1 GiB); vazio ou inválido é
/// `None`.
fn parse_bytes(raw: &str) -> Option<u64> {
    let texto = raw.trim();
    if texto.is_empty() {
        return None;
    }
    let (numero, fator) = match texto.chars().last()? {
        'k' | 'K' => (&texto[..texto.len() - 1], 1024u64),
        'm' | 'M' => (&texto[..texto.len() - 1], 1024 * 1024),
        'g' | 'G' => (&texto[..texto.len() - 1], 1024 * 1024 * 1024),
        't' | 'T' => (&texto[..texto.len() - 1], 1024 * 1024 * 1024 * 1024),
        _ => (texto, 1),
    };
    numero.trim().parse::<u64>().ok()?.checked_mul(fator)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Um cache temporário com o teto dado (o `TempDir` segura o dir).
    fn cache_temporario(teto: u64) -> (tempfile::TempDir, ImageCache) {
        let dir = tempfile::tempdir().expect("dir temporário do teste");
        let cache = ImageCache::new(dir.path().join(COVER_CACHE_DIR), teto);
        (dir, cache)
    }

    /// Grava os bytes DIRETO no caminho do cache (para envelhecer o
    /// arquivo na mão, sem passar pelo `store`).
    fn gravar_direto(cache: &ImageCache, url: &str, bytes: &[u8]) -> PathBuf {
        let caminho = cache.path_for(url);
        fs::create_dir_all(caminho.parent().expect("dir do cache")).expect("cria o dir");
        fs::write(&caminho, bytes).expect("grava a fixture");
        caminho
    }

    /// Envelhece o arquivo em `segundos` (para o LRU ter passado e futuro).
    fn envelhecer(caminho: &Path, segundos: u64) {
        let antigo = SystemTime::now() - std::time::Duration::from_secs(segundos);
        fs::File::options()
            .write(true)
            .open(caminho)
            .expect("abre para envelhecer")
            .set_modified(antigo)
            .expect("envelhece o arquivo");
    }

    #[test]
    fn canonica_sobe_para_1280() {
        // Os tamanhos menores viram 1280, no jpg e no mp4.
        assert_eq!(
            canonical_cover_url("https://resources.tidal.com/images/a1b2/c3d4/320x320.jpg"),
            "https://resources.tidal.com/images/a1b2/c3d4/1280x1280.jpg"
        );
        assert_eq!(
            canonical_cover_url("https://resources.tidal.com/videos/a1/b2/c3/640x640.mp4"),
            "https://resources.tidal.com/videos/a1/b2/c3/1280x1280.mp4"
        );
        // Sem o padrão de tamanho, a URL volta como está.
        let estranha = "https://exemplo.com/capa-sem-tamanho.jpg";
        assert_eq!(canonical_cover_url(estranha), estranha);
    }

    #[test]
    fn capa_em_cache_pinta_no_primeiro_quadro() {
        // Cache quente: a origem é o caminho local, que já existe — o
        // `img` pinta no 1.º quadro, sem placeholder.
        let (_tmp, cache) = cache_temporario(COVER_CACHE_DEFAULT_BYTES);
        let url = "https://resources.tidal.com/images/a1b2/c3d4/320x320.jpg";
        cache
            .store(url, &[1, 2, 3, 4], "image/jpeg")
            .expect("guarda a capa");
        match cover_source_for(Some(&cache), url) {
            CoverSource::Local(caminho) => assert!(caminho.is_file(), "o local existe"),
            CoverSource::Remote(_) => panic!("cache quente tinha de ser local"),
        }
        // Cache frio: a origem segue remota (baixa e guarda).
        let (_tmp, vazio) = cache_temporario(COVER_CACHE_DEFAULT_BYTES);
        match cover_source_for(Some(&vazio), url) {
            CoverSource::Local(_) => panic!("cache frio tinha de ser remoto"),
            CoverSource::Remote(pedida) => assert_eq!(pedida, url),
        }
        // Sem cache instalado, sempre remota.
        assert_eq!(cover_source_for(None, url), CoverSource::Remote(url.into()));
    }

    #[test]
    fn capa_baixa_uma_vez_na_resolucao_maxima() {
        // Pedidos de 160 e 640 da mesma capa: UMA requisição, na URL 1280.
        let (_tmp, cache) = cache_temporario(COVER_CACHE_DEFAULT_BYTES);
        let base = "https://resources.tidal.com/images/a1b2/c3d4";
        let chamadas = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let pedidas = Arc::new(Mutex::new(Vec::new()));
        let baixar = |canonica: String| {
            let chamadas = chamadas.clone();
            let pedidas = pedidas.clone();
            async move {
                chamadas.fetch_add(1, Ordering::Relaxed);
                pedidas.lock().expect("pedidas").push(canonica.clone());
                assert!(
                    canonica.ends_with("/1280x1280.jpg"),
                    "tinha de pedir a máxima: {canonica}"
                );
                Ok::<(Vec<u8>, String), String>((vec![7; 64], "image/jpeg".into()))
            }
        };
        let primeiro = crate::runtime::runtime()
            .block_on(cache.fetch_with(&format!("{base}/160x160.jpg"), baixar))
            .expect("baixa a 160");
        let baixar = |canonica: String| {
            let chamadas = chamadas.clone();
            let pedidas = pedidas.clone();
            async move {
                chamadas.fetch_add(1, Ordering::Relaxed);
                pedidas.lock().expect("pedidas").push(canonica.clone());
                Ok::<(Vec<u8>, String), String>((vec![7; 64], "image/jpeg".into()))
            }
        };
        let segundo = crate::runtime::runtime()
            .block_on(cache.fetch_with(&format!("{base}/640x640.jpg"), baixar))
            .expect("reaproveita a 640");
        assert_eq!(primeiro, segundo, "o mesmo arquivo serve os dois tamanhos");
        assert_eq!(chamadas.load(Ordering::Relaxed), 1, "baixou uma vez só");
        assert!(primeiro.is_file());
    }

    #[test]
    fn lru_poupa_recem_gravado_e_toca_no_read() {
        // O teto cabe duas fixas de 40 B (orçamento 100 B), não três: a
        // terceira gravação expulsa a mais velha — menos a recém-gravada
        // (o `keep`) e a tocada no `read`.
        let (_tmp, cache) = cache_temporario(300);
        assert_eq!(cache.still_budget(), 100);
        let (a, b, c) = (
            "https://resources.tidal.com/images/a/a/80x80.jpg",
            "https://resources.tidal.com/images/b/b/80x80.jpg",
            "https://resources.tidal.com/images/c/c/80x80.jpg",
        );
        let caminho_a = gravar_direto(&cache, a, &[1; 40]);
        envelhecer(&caminho_a, 200);
        let caminho_b = gravar_direto(&cache, b, &[2; 40]);
        envelhecer(&caminho_b, 100);
        // O `read` encosta na A: ela vira a mais nova sem regravar.
        assert_eq!(cache.get(a), Some(caminho_a.clone()));
        cache.store(c, &[3; 40], "image/jpeg").expect("guarda a C");
        assert!(cache.get(a).is_some(), "a tocada fica");
        assert!(cache.get(c).is_some(), "a recém-gravada fica");
        assert!(cache.get(b).is_none(), "a mais velha intocada sai");
        assert!(!caminho_b.exists(), "a mais velha sai do disco");
    }

    #[test]
    fn mp4_nao_expulsa_capas_fixas() {
        // O mp4 come do próprio orçamento (2/3): as fixas ficam intactas
        // e os mp4 se expulsam entre si.
        let (_tmp, cache) = cache_temporario(300);
        let fixas = [
            "https://resources.tidal.com/images/1/1/80x80.jpg",
            "https://resources.tidal.com/images/2/2/80x80.jpg",
            "https://resources.tidal.com/images/3/3/80x80.jpg",
        ];
        for url in fixas {
            cache
                .store(url, &[9; 30], "image/jpeg")
                .expect("guarda a fixa");
        }
        let mp4_a = "https://resources.tidal.com/videos/a/a/a/640x640.mp4";
        let mp4_b = "https://resources.tidal.com/videos/b/b/b/640x640.mp4";
        cache
            .store(mp4_a, &[1; 150], "video/mp4")
            .expect("guarda o mp4");
        cache
            .store(mp4_b, &[2; 150], "video/mp4")
            .expect("guarda o mp4 novo");
        for url in fixas {
            assert!(cache.get(url).is_some(), "a fixa sobrevive ao mp4: {url}");
        }
        assert!(cache.get(mp4_a).is_none(), "o mp4 velho sai para o novo");
        assert!(cache.get(mp4_b).is_some(), "o mp4 novo fica");
    }

    #[test]
    fn limpar_cache_apaga_tudo() {
        // O Limpar dos Ajustes esvazia os dois tipos e zera o uso.
        let (_tmp, cache) = cache_temporario(COVER_CACHE_DEFAULT_BYTES);
        cache
            .store(
                "https://resources.tidal.com/images/a/a/80x80.jpg",
                &[1; 16],
                "image/jpeg",
            )
            .expect("guarda a fixa");
        cache
            .store(
                "https://resources.tidal.com/videos/a/a/a/640x640.mp4",
                &[2; 16],
                "video/mp4",
            )
            .expect("guarda o mp4");
        assert!(cache.usage().total_bytes() > 0);
        cache.clear();
        assert_eq!(cache.usage(), CacheUsage::default(), "o uso zera");
        assert!(
            fs::read_dir(cache.dir())
                .expect("lê o dir")
                .next()
                .is_none(),
            "o dir esvazia"
        );
    }

    #[test]
    fn desfocada_vem_do_cache() {
        // O fundo do now playing guarda e reencontra a versão desfocada
        // sem confundir com a original.
        let (_tmp, cache) = cache_temporario(COVER_CACHE_DEFAULT_BYTES);
        let url = "https://resources.tidal.com/images/a1b2/c3d4/320x320.jpg";
        assert_eq!(cache.get_blurred(url), None, "antes de guardar, fria");
        let desfocada = cache
            .store_blurred(url, &[5; 32])
            .expect("guarda a desfocada");
        assert_eq!(cache.get_blurred(url), Some(desfocada));
        assert_ne!(
            cache.path_for(url),
            cache.path_for_blurred(url),
            "a desfocada tem chave própria"
        );
    }

    #[test]
    fn tipo_ou_tamanho_ruim_nao_guarda() {
        // Allowlist + teto por entrada: lixo nunca vira arquivo.
        let (_tmp, cache) = cache_temporario(COVER_CACHE_DEFAULT_BYTES);
        let url = "https://resources.tidal.com/images/a1b2/c3d4/320x320.jpg";
        assert_eq!(
            cache.store(url, &[1; 8], "text/html"),
            Err(StoreError::ContentType)
        );
        assert_eq!(cache.store(url, &[1; 8], ""), Err(StoreError::ContentType));
        assert_eq!(
            cache.store(
                "https://resources.tidal.com/videos/a/a/a/640x640.mp4",
                &[1; 8],
                "image/jpeg"
            ),
            Err(StoreError::ContentType)
        );
        assert_eq!(
            cache.store(url, &[], "image/jpeg"),
            Err(StoreError::TooLarge)
        );
        assert_eq!(cache.get(url), None, "a recusa não deixa resto");
    }
}
