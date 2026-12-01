//! Baixador de faixa: monta um manifesto resolvido (BTS de URL única ou
//! DASH com init + segmentos) num arquivo, com resume e cancelamento.
//!
//! Este crate continua TIDAL-free e `library`-free: o chamador (o app)
//! resolve o manifesto e dá o caminho `.part`; o trabalho aqui é só
//! buscar bytes pela costura [`Fetch`], gravar, e renomear no fim. O app
//! registra o resultado na biblioteca.
//!
//! Regras:
//!
//! - BTS: retoma do primeiro byte que falta (o `.part` existente vale
//!   entre invocações); DASH: recomeça do zero a cada invocação (os
//!   limites dos segmentos da execução anterior são desconhecidos) mas
//!   retoma dentro da execução.
//! - Servidor que ignora o Range (200 em vez de 206): trunca e recomeça
//!   do zero, sem duplicar byte.
//! - URL expirada (401/403): pede um manifesto fresco ao chamador
//!   (`refresh`); sem ele, volta [`DownloadError::Expired`].
//! - Cancelamento: nada resta no disco. Uma só thread toca no disco, e
//!   do ponto de commit (última checagem → fsync → rename) ao rename não
//!   há mais ponto de parada — o cancelamento não corre contra o rename.
//! - DASH é FLAC-em-MP4 quando o codec é FLAC: o container final é
//!   sempre [`Container::Mp4`] (recon F6 §0.4), nunca FLAC cru.
//! - Manifesto protegido (DRM): recusado ANTES de qualquer busca — nunca
//!   há descriptografia — e nada é baixado.
//!
//! Erros nunca carregam URLs nem bytes: só a razão curta.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

use crate::dash::{DashError, DashManifest};
use crate::decode::Container;
use crate::source::{Fetch, FetchError, ManifestSpec};

/// Tentativas transitórias seguidas antes de desistir como `Network`
/// (porta do `ATTEMPTS = 4` do TidalFast).
const MAX_TRANSIENTS: u32 = 4;
/// Manifestos frescos pedidos por execução antes de devolver `Expired`
/// (porta do `REFRESHES = 3` do TidalFast).
const MAX_REFRESHES: u32 = 3;

/// Falha de um download. Nenhuma variante carrega URL, caminho ou byte:
/// o `Display`/`Debug` nunca vaza a URL assinada.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DownloadError {
    /// Sem espaço em disco (`ENOSPC` na escrita/fsync/rename).
    #[error("disco cheio")]
    StorageFull,
    /// A faixa não está disponível (404/410, MPD sem segmentos, …).
    #[error("a faixa não está disponível")]
    Unavailable,
    /// O TIDAL está limitando as requisições.
    /// O recuo que o servidor pediu (`Retry-After`), quando ele o disse.
    #[error("o TIDAL está limitando as requisições; aguarde um pouco")]
    RateLimited(Option<std::time::Duration>),
    /// O manifesto é protegido (DRM): recusado, nada baixado.
    #[error("a faixa é protegida e não pode ser baixada")]
    Protected,
    /// A rede falhou (ou o disco, fora falta de espaço).
    #[error("falha de rede")]
    Network,
    /// A URL assinada expirou: o chamador renova o manifesto e repete.
    #[error("o link do stream expirou")]
    Expired,
    /// O chamador cancelou: nada resta no disco.
    #[error("download cancelado")]
    Cancelled,
}

/// O progresso de um download em andamento.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    /// Bytes gravados no `.part`.
    pub written: u64,
    /// O tamanho total, quando o servidor o disse (só no BTS).
    pub total: Option<u64>,
}

/// O download concluído: o que o app registra na biblioteca.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadOutcome {
    /// O container do arquivo final (DASH é sempre `Mp4`, mesmo com FLAC).
    pub container: Container,
    /// O codec, como o chamador informou (vem do manifesto resolvido).
    pub codec: String,
    /// Os bytes do arquivo final.
    pub size: u64,
}

/// As costuras do chamador (o app) num download.
#[derive(Default)]
pub struct DownloadHooks<'a> {
    /// Quando levantada, o trabalho para e nada resta no disco.
    pub cancel: Option<&'a AtomicBool>,
    /// Chamado a cada pedaço gravado.
    pub progress: Option<&'a mut dyn FnMut(Progress)>,
    /// Devolve um manifesto fresco quando a URL expira (401/403).
    pub refresh: Option<&'a mut dyn FnMut() -> Result<ManifestSpec, DownloadError>>,
}

/// Baixa o `manifest` no caminho `.part` dado e o renomeia para o final
/// (o `.part` sem o sufixo) com fsync antes do rename.
///
/// `codec` é o codec do manifesto resolvido (o app o tem); `hooks`
/// carrega cancelamento, progresso e renovação de URL expirada.
pub fn download_track(
    fetch: &dyn Fetch,
    manifest: &ManifestSpec,
    codec: &str,
    part_path: &Path,
    hooks: &mut DownloadHooks<'_>,
) -> Result<DownloadOutcome, DownloadError> {
    match manifest {
        ManifestSpec::HttpFile { url, container } => {
            download_single(fetch, url, *container, codec, part_path, hooks)
        }
        ManifestSpec::Dash { mpd } => download_dash(fetch, mpd, codec, part_path, hooks),
        // Já está em disco: nada a baixar (erro de programação do chamador).
        ManifestSpec::LocalFile { .. } => Err(DownloadError::Unavailable),
        // Vídeo é streaming apenas nesta fase (ruling da F8): sem download.
        ManifestSpec::Video { .. } => Err(DownloadError::Unavailable),
    }
}

/// Baixa uma URL única: retoma do primeiro byte que falta (o `.part` de
/// uma execução anterior continua valendo) e recomeça do zero quando o
/// servidor ignora o Range.
fn download_single(
    fetch: &dyn Fetch,
    url: &str,
    container: Container,
    codec: &str,
    part_path: &Path,
    hooks: &mut DownloadHooks<'_>,
) -> Result<DownloadOutcome, DownloadError> {
    if cancelled(hooks) {
        return Err(DownloadError::Cancelled);
    }
    ensure_parent(part_path)?;
    // Entre invocações, o BTS retoma do primeiro byte que falta.
    let mut written = existing_len(part_path);
    let mut file = open_append(part_path)?;
    let mut transients = 0u32;
    let mut refreshes = 0u32;
    let mut url = url.to_string();
    loop {
        if cancelled(hooks) {
            drop(file);
            remove_quiet(part_path);
            return Err(DownloadError::Cancelled);
        }
        let offset = written;
        let mut io_error = None;
        let mut sink = |data: &[u8], total: Option<u64>| -> bool {
            if let Err(error) = file.write_all(data) {
                io_error = Some(map_io_error(error));
                return false;
            }
            written += data.len() as u64;
            fire_progress(hooks, written, total);
            !cancelled(hooks)
        };
        let outcome = fetch.get_range(&url, offset, &mut sink);
        if let Some(error) = io_error {
            return Err(error);
        }
        match outcome {
            Ok(done) => {
                transients = 0;
                if !done.resumed {
                    // Servidor ignorou o Range: trunca e recomeça do
                    // zero, sem duplicar o que já estava gravado.
                    if offset == 0 {
                        return Err(DownloadError::Network);
                    }
                    file.set_len(0).map_err(map_io_error)?;
                    written = 0;
                    continue;
                }
                if !done.complete {
                    if cancelled(hooks) {
                        drop(file);
                        remove_quiet(part_path);
                        return Err(DownloadError::Cancelled);
                    }
                    return Err(DownloadError::Network);
                }
                if cancelled(hooks) {
                    drop(file);
                    remove_quiet(part_path);
                    return Err(DownloadError::Cancelled);
                }
                return commit(file, part_path, container, codec);
            }
            Err(FetchError::Transient) => {
                transients += 1;
                if transients >= MAX_TRANSIENTS {
                    return Err(DownloadError::Network);
                }
            }
            Err(FetchError::RateLimited(wait)) => return Err(DownloadError::RateLimited(wait)),
            Err(FetchError::Expired) => {
                transients = 0;
                match renew_single_url(hooks, &mut url, &mut refreshes) {
                    Ok(true) => continue,
                    Ok(false) => return Err(DownloadError::Expired),
                    Err(error) => {
                        if error == DownloadError::Protected {
                            drop(file);
                            remove_quiet(part_path);
                        }
                        return Err(error);
                    }
                }
            }
            Err(FetchError::Permanent(reason)) => {
                if is_unsatisfiable(&reason) {
                    // 416 com offset: já temos tudo em disco — conclui.
                    if offset == 0 {
                        return Err(DownloadError::Unavailable);
                    }
                    if cancelled(hooks) {
                        drop(file);
                        remove_quiet(part_path);
                        return Err(DownloadError::Cancelled);
                    }
                    return commit(file, part_path, container, codec);
                }
                if is_expired_status(&reason) {
                    transients = 0;
                    match renew_single_url(hooks, &mut url, &mut refreshes) {
                        Ok(true) => continue,
                        Ok(false) => return Err(DownloadError::Expired),
                        Err(error) => {
                            if error == DownloadError::Protected {
                                drop(file);
                                remove_quiet(part_path);
                            }
                            return Err(error);
                        }
                    }
                } else if is_rate_status(&reason) {
                    return Err(DownloadError::RateLimited(None));
                } else if is_protected_reason(&reason) {
                    drop(file);
                    remove_quiet(part_path);
                    return Err(DownloadError::Protected);
                } else {
                    return Err(DownloadError::Unavailable);
                }
            }
        }
    }
}

/// Baixa um DASH: init + segmentos concatenados. Sem resume entre
/// invocações (os limites dos segmentos anteriores são desconhecidos —
/// o `.part` prévio é descartado), mas com resume dentro da execução;
/// Range ignorado recomeça do zero.
fn download_dash(
    fetch: &dyn Fetch,
    mpd: &str,
    codec: &str,
    part_path: &Path,
    hooks: &mut DownloadHooks<'_>,
) -> Result<DownloadOutcome, DownloadError> {
    // Protegido recusa ANTES de qualquer busca — nada é baixado.
    let parsed = DashManifest::parse(mpd).map_err(|error| match error {
        DashError::Protected => DownloadError::Protected,
        DashError::Malformed(_) => DownloadError::Unavailable,
    })?;
    let mut urls = Vec::with_capacity(parsed.timeline.len() + 1);
    urls.push(parsed.init_url.clone());
    urls.extend(parsed.segment_urls());
    if urls.len() < 2 {
        return Err(DownloadError::Unavailable);
    }
    if cancelled(hooks) {
        return Err(DownloadError::Cancelled);
    }
    remove_quiet(part_path);
    ensure_parent(part_path)?;
    let mut file = open_append(part_path)?;
    let mut index = 0usize;
    let mut seg_start = 0u64;
    let mut written = 0u64;
    let mut transients = 0u32;
    let mut refreshes = 0u32;
    loop {
        if cancelled(hooks) {
            drop(file);
            remove_quiet(part_path);
            return Err(DownloadError::Cancelled);
        }
        let within = written - seg_start;
        let mut io_error = None;
        // O total de cada resposta é só o do segmento: para o progresso
        // da faixa inteira ele não serve — o DASH reporta `None`.
        let mut sink = |data: &[u8], _: Option<u64>| -> bool {
            if let Err(error) = file.write_all(data) {
                io_error = Some(map_io_error(error));
                return false;
            }
            written += data.len() as u64;
            fire_progress(hooks, written, None);
            !cancelled(hooks)
        };
        let outcome = fetch.get_range(&urls[index], within, &mut sink);
        if let Some(error) = io_error {
            return Err(error);
        }
        match outcome {
            Ok(done) => {
                transients = 0;
                if !done.resumed {
                    if within == 0 {
                        return Err(DownloadError::Network);
                    }
                    file.set_len(0).map_err(map_io_error)?;
                    written = 0;
                    seg_start = 0;
                    index = 0;
                    continue;
                }
                if !done.complete {
                    if cancelled(hooks) {
                        drop(file);
                        remove_quiet(part_path);
                        return Err(DownloadError::Cancelled);
                    }
                    return Err(DownloadError::Network);
                }
                seg_start = written;
                index += 1;
                if index >= urls.len() {
                    if cancelled(hooks) {
                        drop(file);
                        remove_quiet(part_path);
                        return Err(DownloadError::Cancelled);
                    }
                    // FLAC-em-MP4: o container final do DASH é Mp4.
                    return commit(file, part_path, Container::Mp4, codec);
                }
            }
            Err(FetchError::Transient) => {
                transients += 1;
                if transients >= MAX_TRANSIENTS {
                    return Err(DownloadError::Network);
                }
            }
            Err(FetchError::RateLimited(wait)) => return Err(DownloadError::RateLimited(wait)),
            Err(FetchError::Expired) => {
                transients = 0;
                match renew_dash_urls(hooks, &mut urls, &mut refreshes) {
                    Ok(true) => {
                        file.set_len(0).map_err(map_io_error)?;
                        written = 0;
                        seg_start = 0;
                        index = 0;
                    }
                    Ok(false) => return Err(DownloadError::Expired),
                    Err(error) => {
                        drop(file);
                        if error == DownloadError::Protected {
                            remove_quiet(part_path);
                        }
                        return Err(error);
                    }
                }
            }
            Err(FetchError::Permanent(reason)) => {
                if is_expired_status(&reason) {
                    transients = 0;
                    match renew_dash_urls(hooks, &mut urls, &mut refreshes) {
                        Ok(true) => {
                            file.set_len(0).map_err(map_io_error)?;
                            written = 0;
                            seg_start = 0;
                            index = 0;
                        }
                        Ok(false) => return Err(DownloadError::Expired),
                        Err(error) => {
                            drop(file);
                            if error == DownloadError::Protected {
                                remove_quiet(part_path);
                            }
                            return Err(error);
                        }
                    }
                } else if is_rate_status(&reason) {
                    return Err(DownloadError::RateLimited(None));
                } else if is_protected_reason(&reason) {
                    drop(file);
                    remove_quiet(part_path);
                    return Err(DownloadError::Protected);
                } else {
                    return Err(DownloadError::Unavailable);
                }
            }
        }
    }
}

/// Ponto de commit: desta checagem (feita pelo chamador logo antes) ao
/// rename não há mais ponto de parada — uma só thread toca no disco,
/// então o cancelamento não corre contra o rename.
fn commit(
    file: File,
    part_path: &Path,
    container: Container,
    codec: &str,
) -> Result<DownloadOutcome, DownloadError> {
    file.sync_all().map_err(map_io_error)?;
    drop(file);
    let final_path = final_path_of(part_path);
    fs::rename(part_path, &final_path).map_err(map_io_error)?;
    let size = fs::metadata(&final_path).map_err(map_io_error)?.len();
    Ok(DownloadOutcome {
        container,
        codec: codec.to_string(),
        size,
    })
}

/// Renova a URL do BTS com um manifesto fresco do chamador: `Ok(true)`
/// continua com a URL nova, `Ok(false)` devolve `Expired` (sem `refresh`
/// ou limite de renovações), `Err` repassa a falha do `refresh`.
fn renew_single_url(
    hooks: &mut DownloadHooks<'_>,
    url: &mut String,
    refreshes: &mut u32,
) -> Result<bool, DownloadError> {
    if *refreshes >= MAX_REFRESHES {
        return Ok(false);
    }
    let Some(refresh) = hooks.refresh.as_mut() else {
        return Ok(false);
    };
    *refreshes += 1;
    match refresh() {
        Ok(ManifestSpec::HttpFile { url: fresh, .. }) => {
            *url = fresh;
            Ok(true)
        }
        Ok(_) => Ok(false),
        Err(error) => Err(error),
    }
}

/// Renova as URLs do DASH com um MPD fresco: recomeça do zero com as
/// URLs novas (os limites antigos não valem para elas).
fn renew_dash_urls(
    hooks: &mut DownloadHooks<'_>,
    urls: &mut Vec<String>,
    refreshes: &mut u32,
) -> Result<bool, DownloadError> {
    if *refreshes >= MAX_REFRESHES {
        return Ok(false);
    }
    let Some(refresh) = hooks.refresh.as_mut() else {
        return Ok(false);
    };
    *refreshes += 1;
    match refresh() {
        Ok(ManifestSpec::Dash { mpd }) => {
            let parsed = DashManifest::parse(&mpd).map_err(|error| match error {
                DashError::Protected => DownloadError::Protected,
                DashError::Malformed(_) => DownloadError::Unavailable,
            })?;
            let mut fresh = Vec::with_capacity(parsed.timeline.len() + 1);
            fresh.push(parsed.init_url.clone());
            fresh.extend(parsed.segment_urls());
            if fresh.len() < 2 {
                return Err(DownloadError::Unavailable);
            }
            *urls = fresh;
            Ok(true)
        }
        Ok(_) => Ok(false),
        Err(error) => Err(error),
    }
}

/// Classifica um erro de disco: sem espaço é `StorageFull`, o resto é
/// `Network` (ambos pedem nova tentativa mais tarde).
fn map_io_error(error: std::io::Error) -> DownloadError {
    if error.kind() == std::io::ErrorKind::StorageFull {
        DownloadError::StorageFull
    } else {
        DownloadError::Network
    }
}

/// O final é o `.part` sem o sufixo (o `.part` é o caminho dado).
fn final_path_of(part_path: &Path) -> PathBuf {
    let name = part_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    match name.strip_suffix(".part") {
        Some(stripped) => part_path.with_file_name(stripped),
        None => part_path.to_path_buf(),
    }
}

fn ensure_parent(part_path: &Path) -> Result<(), DownloadError> {
    if let Some(parent) = part_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(map_io_error)?;
    }
    Ok(())
}

fn existing_len(path: &Path) -> u64 {
    fs::metadata(path).map(|meta| meta.len()).unwrap_or(0)
}

fn open_append(path: &Path) -> Result<File, DownloadError> {
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(map_io_error)
}

fn remove_quiet(path: &Path) {
    let _ = fs::remove_file(path);
}

fn cancelled(hooks: &DownloadHooks<'_>) -> bool {
    hooks.cancel.is_some_and(|flag| flag.load(Ordering::SeqCst))
}

fn fire_progress(hooks: &mut DownloadHooks<'_>, written: u64, total: Option<u64>) {
    if let Some(progress) = hooks.progress.as_mut() {
        progress(Progress { written, total });
    }
}

/// O status HTTP dentro de uma razão `Permanent` (`o stream respondeu
/// HTTP {status}`, como o pipeline do app formata).
fn http_status(reason: &str) -> Option<u16> {
    reason
        .split("HTTP ")
        .nth(1)?
        .split(|char: char| !char.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}

/// 401/403 na URL assinada: expirou (o chamador renova o manifesto).
fn is_expired_status(reason: &str) -> bool {
    matches!(http_status(reason), Some(401 | 403))
}

/// 429: limite de requisições.
fn is_rate_status(reason: &str) -> bool {
    matches!(http_status(reason), Some(429))
}

/// 416: o Range passou do fim — com offset, já temos tudo.
fn is_unsatisfiable(reason: &str) -> bool {
    matches!(http_status(reason), Some(416))
}

/// DRM/protegido no meio do stream: recusa e limpa o parcial.
fn is_protected_reason(reason: &str) -> bool {
    let lower = reason.to_lowercase();
    lower.contains("proteg") || lower.contains("drm")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, VecDeque};
    use std::path::PathBuf;
    use std::sync::Mutex;

    use crate::source::RangeDone;

    /// URL assinada dos testes: o token nunca pode vazar num erro.
    const SIGNED: &str = "https://cdn.invalid/faixa.flac?token=segredo-do-stream";

    /// Um passo roteirizado do fetch falso.
    enum Step {
        /// Alimenta `bytes[from..]` em pedaços e completa.
        Feed { bytes: Vec<u8>, from: usize },
        /// Alimenta `bytes[offset..at]` e cai como `Transient` (o corte).
        Cut { bytes: Vec<u8>, at: usize },
        /// Range ignorado: 200 sem alimentar o `sink`.
        Ignore,
        /// Falha direta.
        Fail(FetchError),
    }

    struct Expect {
        url: String,
        offset: u64,
        step: Step,
    }

    /// Fetch roteirizado: cada `get_range` consome o próximo passo,
    /// conferindo URL e offset exatos.
    struct ScriptFetch {
        expects: Mutex<VecDeque<Expect>>,
        calls: Mutex<Vec<(String, u64)>>,
    }

    impl ScriptFetch {
        fn new(expects: Vec<Expect>) -> Self {
            Self {
                expects: Mutex::new(expects.into()),
                calls: Mutex::new(Vec::new()),
            }
        }

        fn calls(&self) -> Vec<(String, u64)> {
            self.calls.lock().expect("calls").clone()
        }
    }

    impl Fetch for ScriptFetch {
        fn get_bytes(&self, _url: &str) -> Result<Vec<u8>, FetchError> {
            Err(FetchError::Permanent(
                "sem get_bytes nos testes".to_string(),
            ))
        }

        fn get_range(
            &self,
            url: &str,
            offset: u64,
            sink: &mut dyn FnMut(&[u8], Option<u64>) -> bool,
        ) -> Result<RangeDone, FetchError> {
            self.calls
                .lock()
                .expect("calls")
                .push((url.to_string(), offset));
            let expect = self
                .expects
                .lock()
                .expect("script")
                .pop_front()
                .expect("script esgotado");
            assert_eq!(expect.url, url, "URL fora do script");
            assert_eq!(expect.offset, offset, "offset fora do script");
            match expect.step {
                Step::Feed { bytes, from } => {
                    assert!(from <= bytes.len(), "from além do corpo");
                    let mut complete = true;
                    for piece in bytes[from..].chunks(1024) {
                        if !sink(piece, Some(bytes.len() as u64)) {
                            complete = false;
                            break;
                        }
                    }
                    Ok(RangeDone {
                        resumed: true,
                        complete,
                        total: Some(bytes.len() as u64),
                    })
                }
                Step::Cut { bytes, at } => {
                    assert!((offset as usize) < at, "o corte é depois do offset");
                    for piece in bytes[offset as usize..at].chunks(1024) {
                        if !sink(piece, None) {
                            break;
                        }
                    }
                    Err(FetchError::Transient)
                }
                Step::Ignore => Ok(RangeDone {
                    resumed: false,
                    complete: false,
                    total: None,
                }),
                Step::Fail(error) => Err(error),
            }
        }
    }

    /// Fetch por mapa, sem `get_range` próprio: exercita o padrão
    /// (fatiar o `get_bytes`) e conta as buscas por URL.
    struct MapFetch {
        files: HashMap<String, Vec<u8>>,
        calls: Mutex<Vec<String>>,
    }

    impl Fetch for MapFetch {
        fn get_bytes(&self, url: &str) -> Result<Vec<u8>, FetchError> {
            self.calls.lock().expect("calls").push(url.to_string());
            self.files
                .get(url)
                .cloned()
                .ok_or_else(|| FetchError::Permanent("HTTP 404".to_string()))
        }
    }

    /// Corpo determinístico para os testes de resume.
    fn body(len: usize) -> Vec<u8> {
        (0..len as u32)
            .map(|value| (value.wrapping_mul(2_654_435_761) >> 8) as u8)
            .collect()
    }

    fn bts(url: &str) -> ManifestSpec {
        ManifestSpec::HttpFile {
            url: url.to_string(),
            container: Container::Flac,
        }
    }

    fn part_in(dir: &tempfile::TempDir) -> PathBuf {
        dir.path().join("faixa.bin.part")
    }

    fn final_of(part: &Path) -> PathBuf {
        part.with_extension("")
    }

    /// Recorta o fixture fragmentado em init e segmentos, como os testes
    /// do motor fazem para o DASH.
    fn dash_parts() -> (Vec<u8>, Vec<Vec<u8>>) {
        let bytes = fixture("frag.mp4");
        let mut edges = Vec::new();
        let mut at = 0usize;
        while at + 8 <= bytes.len() {
            let size = u32::from_be_bytes(bytes[at..at + 4].try_into().expect("caixa")) as usize;
            if &bytes[at + 4..at + 8] == b"moof" {
                edges.push(at);
            }
            let size = if size == 0 { bytes.len() - at } else { size };
            at += size;
        }
        let init = bytes[..edges[0]].to_vec();
        let mut segments = Vec::new();
        for (index, start) in edges.iter().enumerate() {
            let end = edges.get(index + 1).copied().unwrap_or(bytes.len());
            segments.push(bytes[*start..end].to_vec());
        }
        (init, segments)
    }

    fn fixture(name: &str) -> Vec<u8> {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name);
        std::fs::read(&path).unwrap_or_else(|error| panic!("fixture {name}: {error}"))
    }

    const INIT_URL: &str = "https://dash.invalid/init.mp4";
    const SEG_URLS: [&str; 3] = [
        "https://dash.invalid/1.m4s",
        "https://dash.invalid/2.m4s",
        "https://dash.invalid/3.m4s",
    ];

    /// O MPD dos 3 segmentos do `frag.mp4`.
    fn dash_mpd() -> String {
        r#"<MPD mediaPresentationDuration="PT6.06S"><Period><AdaptationSet>
<Representation id="audio" codecs="mp4a.40.2" audioSamplingRate="44100" bandwidth="128000">
<SegmentTemplate initialization="https://dash.invalid/init.mp4" media="https://dash.invalid/$Number$.m4s" startNumber="1" timescale="44100">
<SegmentTimeline><S t="0" d="89088" r="2"/></SegmentTimeline>
</SegmentTemplate></Representation></AdaptationSet></Period></MPD>"#
            .to_string()
    }

    fn dash_manifest() -> ManifestSpec {
        ManifestSpec::Dash { mpd: dash_mpd() }
    }

    /// Drena um arquivo decodificado e devolve os frames de PCM.
    fn decoded_frames(path: &Path, container: Container) -> u64 {
        let file = File::open(path).expect("arquivo final");
        let mut stream = crate::decode::decode(file, container).expect("decodifica");
        let frame_size = stream.params().frame_size();
        let mut frames = 0u64;
        while let Some(chunk) = stream.next_pcm().expect("next_pcm") {
            frames += (chunk.bytes.len() / frame_size) as u64;
        }
        frames
    }

    #[test]
    fn a_cut_download_resumes_at_the_first_missing_byte() {
        let dir = tempfile::tempdir().expect("tempdir");
        let part = part_in(&dir);
        let content = body(32_768);
        let half = content.len() / 2;
        let fetch = ScriptFetch::new(vec![
            Expect {
                url: SIGNED.to_string(),
                offset: 0,
                step: Step::Cut {
                    bytes: content.clone(),
                    at: half,
                },
            },
            Expect {
                url: SIGNED.to_string(),
                offset: half as u64,
                step: Step::Feed {
                    bytes: content.clone(),
                    from: half,
                },
            },
        ]);
        let mut seen = Vec::new();
        let mut hooks = DownloadHooks {
            progress: Some(&mut |progress: Progress| {
                seen.push((progress.written, progress.total));
            }),
            ..DownloadHooks::default()
        };
        let outcome = download_track(&fetch, &bts(SIGNED), "flac", &part, &mut hooks)
            .expect("o resume completa");
        // O resume pediu exato o primeiro byte que faltava.
        assert_eq!(
            fetch.calls(),
            vec![(SIGNED.to_string(), 0), (SIGNED.to_string(), half as u64),]
        );
        // Progresso monotônico até o tamanho final.
        assert!(!seen.is_empty());
        for pair in seen.windows(2) {
            assert!(pair[0].0 < pair[1].0, "progresso anda para a frente");
        }
        let (written, total) = seen.last().copied().expect("progresso");
        assert_eq!(written, content.len() as u64);
        assert_eq!(total, Some(content.len() as u64));
        // O arquivo final é o corpo inteiro, sem faltar nem repetir.
        assert_eq!(outcome.container, Container::Flac);
        assert_eq!(outcome.codec, "flac");
        assert_eq!(outcome.size, content.len() as u64);
        let final_path = final_of(&part);
        assert_eq!(std::fs::read(&final_path).expect("final"), content);
        assert!(!part.exists(), "o .part virou o final");
        let debug = format!("{outcome:?}");
        assert!(!debug.contains("segredo-do-stream"), "{debug}");
    }

    #[test]
    fn a_server_ignoring_range_restarts_from_zero_without_corruption() {
        let dir = tempfile::tempdir().expect("tempdir");
        let part = part_in(&dir);
        let content = body(32_768);
        let half = content.len() / 2;
        let fetch = ScriptFetch::new(vec![
            Expect {
                url: SIGNED.to_string(),
                offset: 0,
                step: Step::Cut {
                    bytes: content.clone(),
                    at: half,
                },
            },
            Expect {
                url: SIGNED.to_string(),
                offset: half as u64,
                step: Step::Ignore,
            },
            Expect {
                url: SIGNED.to_string(),
                offset: 0,
                step: Step::Feed {
                    bytes: content.clone(),
                    from: 0,
                },
            },
        ]);
        let mut hooks = DownloadHooks::default();
        let outcome = download_track(&fetch, &bts(SIGNED), "flac", &part, &mut hooks)
            .expect("recomeça do zero");
        assert_eq!(
            fetch.calls(),
            vec![
                (SIGNED.to_string(), 0),
                (SIGNED.to_string(), half as u64),
                (SIGNED.to_string(), 0),
            ]
        );
        assert_eq!(outcome.size, content.len() as u64);
        assert_eq!(
            std::fs::read(final_of(&part)).expect("final"),
            content,
            "sem duplicar a metade já gravada"
        );
    }

    #[test]
    fn already_have_everything_commits_on_416() {
        let dir = tempfile::tempdir().expect("tempdir");
        let part = part_in(&dir);
        let content = body(4096);
        // Um `.part` completo de uma execução interrompida antes do rename.
        std::fs::write(&part, &content).expect("part prévio");
        let fetch = ScriptFetch::new(vec![Expect {
            url: SIGNED.to_string(),
            offset: content.len() as u64,
            step: Step::Fail(FetchError::Permanent(
                "o stream respondeu HTTP 416".to_string(),
            )),
        }]);
        let mut hooks = DownloadHooks::default();
        let outcome = download_track(&fetch, &bts(SIGNED), "flac", &part, &mut hooks)
            .expect("416 com tudo em disco é conclusão");
        assert_eq!(outcome.size, content.len() as u64);
        assert_eq!(std::fs::read(final_of(&part)).expect("final"), content);
    }

    #[test]
    fn dash_segments_concatenate_into_a_file_that_decodes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let part = part_in(&dir);
        let (init, segments) = dash_parts();
        assert_eq!(segments.len(), 3, "o fixture tem 3 segmentos");
        let mut files = HashMap::new();
        files.insert(INIT_URL.to_string(), init.clone());
        for (url, segment) in SEG_URLS.iter().zip(&segments) {
            files.insert(url.to_string(), segment.clone());
        }
        let fetch = MapFetch {
            files,
            calls: Mutex::new(Vec::new()),
        };
        let manifest = dash_manifest();
        let mut totals = Vec::new();
        let mut hooks = DownloadHooks {
            progress: Some(&mut |progress: Progress| {
                totals.push(progress.total);
            }),
            ..DownloadHooks::default()
        };
        let outcome = download_track(&fetch, &manifest, "mp4a.40.2", &part, &mut hooks)
            .expect("DASH concatena");
        // init + 3 segmentos, nesta ordem.
        assert_eq!(
            fetch.calls.lock().expect("calls").clone(),
            vec![
                INIT_URL.to_string(),
                SEG_URLS[0].to_string(),
                SEG_URLS[1].to_string(),
                SEG_URLS[2].to_string(),
            ]
        );
        assert!(totals.iter().all(|total| total.is_none()));
        // DASH com FLAC seria FLAC-em-MP4: o container final é Mp4.
        assert_eq!(outcome.container, Container::Mp4);
        assert_eq!(outcome.codec, "mp4a.40.2");
        let final_path = final_of(&part);
        let mut expected = init;
        for segment in &segments {
            expected.extend_from_slice(segment);
        }
        assert_eq!(std::fs::read(&final_path).expect("final"), expected);
        assert_eq!(outcome.size, expected.len() as u64);
        // E decodifica no próprio motor como o `frag.mp4` inteiro.
        let direct = {
            let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/frag.mp4");
            decoded_frames(&path, Container::Mp4)
        };
        assert!(direct > 0);
        assert_eq!(decoded_frames(&final_path, Container::Mp4), direct);
    }

    #[test]
    fn a_cut_dash_segment_resumes_within_the_segment() {
        let dir = tempfile::tempdir().expect("tempdir");
        let part = part_in(&dir);
        let (init, segments) = dash_parts();
        let cut_at = segments[1].len() / 2;
        let seg_start = (init.len() + segments[0].len()) as u64;
        let fetch = ScriptFetch::new(vec![
            Expect {
                url: INIT_URL.to_string(),
                offset: 0,
                step: Step::Feed {
                    bytes: init.clone(),
                    from: 0,
                },
            },
            Expect {
                url: SEG_URLS[0].to_string(),
                offset: 0,
                step: Step::Feed {
                    bytes: segments[0].clone(),
                    from: 0,
                },
            },
            Expect {
                url: SEG_URLS[1].to_string(),
                offset: 0,
                step: Step::Cut {
                    bytes: segments[1].clone(),
                    at: cut_at,
                },
            },
            Expect {
                url: SEG_URLS[1].to_string(),
                offset: cut_at as u64,
                step: Step::Feed {
                    bytes: segments[1].clone(),
                    from: cut_at,
                },
            },
            Expect {
                url: SEG_URLS[2].to_string(),
                offset: 0,
                step: Step::Feed {
                    bytes: segments[2].clone(),
                    from: 0,
                },
            },
        ]);
        let manifest = dash_manifest();
        let mut hooks = DownloadHooks::default();
        let outcome = download_track(&fetch, &manifest, "mp4a.40.2", &part, &mut hooks)
            .expect("o segmento retoma no byte do corte");
        // O retry do segmento 2 parte do deslocamento dentro do segmento.
        let calls = fetch.calls();
        assert_eq!(calls[3], (SEG_URLS[1].to_string(), cut_at as u64));
        assert!(seg_start > 0);
        let mut expected = init;
        expected.extend_from_slice(&segments[0]);
        expected.extend_from_slice(&segments[1]);
        expected.extend_from_slice(&segments[2]);
        assert_eq!(outcome.size, expected.len() as u64);
        assert_eq!(std::fs::read(final_of(&part)).expect("final"), expected);
    }

    #[test]
    fn dash_restarts_from_zero_when_range_is_ignored() {
        let dir = tempfile::tempdir().expect("tempdir");
        let part = part_in(&dir);
        let (init, segments) = dash_parts();
        let cut_at = segments[1].len() / 2;
        let fetch = ScriptFetch::new(vec![
            Expect {
                url: INIT_URL.to_string(),
                offset: 0,
                step: Step::Feed {
                    bytes: init.clone(),
                    from: 0,
                },
            },
            Expect {
                url: SEG_URLS[0].to_string(),
                offset: 0,
                step: Step::Feed {
                    bytes: segments[0].clone(),
                    from: 0,
                },
            },
            Expect {
                url: SEG_URLS[1].to_string(),
                offset: 0,
                step: Step::Cut {
                    bytes: segments[1].clone(),
                    at: cut_at,
                },
            },
            // O retry ignora o Range: recomeça do zero, sem duplicar.
            Expect {
                url: SEG_URLS[1].to_string(),
                offset: cut_at as u64,
                step: Step::Ignore,
            },
            Expect {
                url: INIT_URL.to_string(),
                offset: 0,
                step: Step::Feed {
                    bytes: init.clone(),
                    from: 0,
                },
            },
            Expect {
                url: SEG_URLS[0].to_string(),
                offset: 0,
                step: Step::Feed {
                    bytes: segments[0].clone(),
                    from: 0,
                },
            },
            Expect {
                url: SEG_URLS[1].to_string(),
                offset: 0,
                step: Step::Feed {
                    bytes: segments[1].clone(),
                    from: 0,
                },
            },
            Expect {
                url: SEG_URLS[2].to_string(),
                offset: 0,
                step: Step::Feed {
                    bytes: segments[2].clone(),
                    from: 0,
                },
            },
        ]);
        let manifest = dash_manifest();
        let mut hooks = DownloadHooks::default();
        let outcome = download_track(&fetch, &manifest, "mp4a.40.2", &part, &mut hooks)
            .expect("recomeça do zero");
        let mut expected = init;
        for segment in &segments {
            expected.extend_from_slice(segment);
        }
        assert_eq!(outcome.size, expected.len() as u64);
        assert_eq!(std::fs::read(final_of(&part)).expect("final"), expected);
    }

    #[test]
    fn a_protected_manifest_downloads_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let part = part_in(&dir);
        let mpd = r#"<MPD><Period><AdaptationSet>
<ContentProtection schemeIdUri="urn:uuid:edef8ba9-79d6-4ace-a3c8-27dcd51d21ed"/>
<Representation id="audio" codecs="flac">
<SegmentTemplate initialization="https://dash.invalid/init.mp4?token=segredo-do-stream" media="https://dash.invalid/$Number$.m4s?token=segredo-do-stream" timescale="44100">
<SegmentTimeline><S t="0" d="89088"/></SegmentTimeline>
</SegmentTemplate></Representation></AdaptationSet></Period></MPD>"#
            .to_string();
        let fetch = MapFetch {
            files: HashMap::new(),
            calls: Mutex::new(Vec::new()),
        };
        let mut hooks = DownloadHooks::default();
        let error = download_track(
            &fetch,
            &ManifestSpec::Dash { mpd },
            "flac",
            &part,
            &mut hooks,
        )
        .expect_err("protegido recusa antes de buscar");
        assert_eq!(error, DownloadError::Protected);
        assert!(
            fetch.calls.lock().expect("calls").is_empty(),
            "nenhuma busca sai"
        );
        assert!(!part.exists(), "nada é baixado");
        assert!(!final_of(&part).exists());
    }

    #[test]
    fn a_cancelled_job_leaves_nothing_on_disk() {
        // Cancelado antes de começar: nem busca.
        let dir = tempfile::tempdir().expect("tempdir");
        let part = part_in(&dir);
        let content = body(32_768);
        let fetch = ScriptFetch::new(vec![Expect {
            url: SIGNED.to_string(),
            offset: 0,
            step: Step::Feed {
                bytes: content.clone(),
                from: 0,
            },
        }]);
        let cancel = AtomicBool::new(true);
        let mut hooks = DownloadHooks {
            cancel: Some(&cancel),
            ..DownloadHooks::default()
        };
        let error = download_track(&fetch, &bts(SIGNED), "flac", &part, &mut hooks)
            .expect_err("cancelado antes");
        assert_eq!(error, DownloadError::Cancelled);
        assert!(fetch.calls().is_empty());
        assert!(!part.exists());
        assert!(!final_of(&part).exists());

        // Cancelado no meio: o `.part` parcial é removido.
        let dir = tempfile::tempdir().expect("tempdir");
        let part = part_in(&dir);
        let fetch = ScriptFetch::new(vec![Expect {
            url: SIGNED.to_string(),
            offset: 0,
            step: Step::Feed {
                bytes: content.clone(),
                from: 0,
            },
        }]);
        let cancel = AtomicBool::new(false);
        let mut hooks = DownloadHooks {
            cancel: Some(&cancel),
            progress: Some(&mut |progress: Progress| {
                if progress.written > 0 {
                    cancel.store(true, Ordering::SeqCst);
                }
            }),
            ..DownloadHooks::default()
        };
        let error = download_track(&fetch, &bts(SIGNED), "flac", &part, &mut hooks)
            .expect_err("cancelado no meio");
        assert_eq!(error, DownloadError::Cancelled);
        assert!(!part.exists(), "o parcial é removido");
        assert!(!final_of(&part).exists());
    }

    #[test]
    fn an_expired_url_asks_for_a_fresh_manifest() {
        let dir = tempfile::tempdir().expect("tempdir");
        let part = part_in(&dir);
        let content = body(8192);
        let fresh_url = "https://cdn.invalid/nova.flac?token=segredo-novo";
        let fetch = ScriptFetch::new(vec![
            Expect {
                url: SIGNED.to_string(),
                offset: 0,
                step: Step::Fail(FetchError::Permanent(
                    "o stream respondeu HTTP 403".to_string(),
                )),
            },
            Expect {
                url: fresh_url.to_string(),
                offset: 0,
                step: Step::Feed {
                    bytes: content.clone(),
                    from: 0,
                },
            },
        ]);
        let mut refreshes = 0u32;
        let mut hooks = DownloadHooks {
            refresh: Some(&mut || -> Result<ManifestSpec, DownloadError> {
                refreshes += 1;
                Ok(bts(fresh_url))
            }),
            ..DownloadHooks::default()
        };
        let outcome = download_track(&fetch, &bts(SIGNED), "flac", &part, &mut hooks)
            .expect("com manifesto fresco completa");
        assert_eq!(refreshes, 1);
        assert_eq!(
            fetch.calls(),
            vec![(SIGNED.to_string(), 0), (fresh_url.to_string(), 0),]
        );
        assert_eq!(outcome.size, content.len() as u64);
        assert_eq!(std::fs::read(final_of(&part)).expect("final"), content);
    }

    #[test]
    fn an_expired_url_without_refresh_is_typed_and_keeps_the_part() {
        let dir = tempfile::tempdir().expect("tempdir");
        let part = part_in(&dir);
        let content = body(8192);
        let half = content.len() / 2;
        let fetch = ScriptFetch::new(vec![
            Expect {
                url: SIGNED.to_string(),
                offset: 0,
                step: Step::Cut {
                    bytes: content.clone(),
                    at: half,
                },
            },
            Expect {
                url: SIGNED.to_string(),
                offset: half as u64,
                step: Step::Fail(FetchError::Permanent(
                    "o stream respondeu HTTP 403".to_string(),
                )),
            },
        ]);
        let mut hooks = DownloadHooks::default();
        let error = download_track(&fetch, &bts(SIGNED), "flac", &part, &mut hooks)
            .expect_err("sem refresh, expira");
        assert_eq!(error, DownloadError::Expired);
        // O parcial fica: o resume continua quando houver URL nova.
        assert_eq!(
            std::fs::read(&part).expect("part mantido").len(),
            half,
            "o parcial fica para o resume"
        );
        assert!(!final_of(&part).exists());
    }

    #[test]
    fn expired_with_offline_refresh_is_network_and_keeps_the_part() {
        let dir = tempfile::tempdir().expect("tempdir");
        let part = part_in(&dir);
        let content = body(8192);
        let half = content.len() / 2;
        let fetch = ScriptFetch::new(vec![
            Expect {
                url: SIGNED.to_string(),
                offset: 0,
                step: Step::Cut {
                    bytes: content.clone(),
                    at: half,
                },
            },
            Expect {
                url: SIGNED.to_string(),
                offset: half as u64,
                step: Step::Fail(FetchError::Permanent(
                    "o stream respondeu HTTP 403".to_string(),
                )),
            },
        ]);
        // O refresh precisa de rede para o manifesto fresco: fora do ar,
        // ele devolve `Network` (o app mapeia o offline para lá).
        let mut hooks = DownloadHooks {
            refresh: Some(&mut || -> Result<ManifestSpec, DownloadError> {
                Err(DownloadError::Network)
            }),
            ..DownloadHooks::default()
        };
        let error = download_track(&fetch, &bts(SIGNED), "flac", &part, &mut hooks)
            .expect_err("com o refresh fora do ar, é rede");
        // Transitório (a fila retenta depois), nunca `Expired`: a URL não
        // foi julgada — foi o refresh que não saiu — e o parcial fica
        // para o resume com rede de volta.
        assert_eq!(error, DownloadError::Network);
        assert_eq!(
            std::fs::read(&part).expect("part mantido").len(),
            half,
            "o parcial fica para o resume"
        );
        assert!(!final_of(&part).exists());
    }

    #[test]
    fn refresh_gives_up_after_three_tries() {
        let dir = tempfile::tempdir().expect("tempdir");
        let part = part_in(&dir);
        let fetch = ScriptFetch::new(vec![
            Expect {
                url: SIGNED.to_string(),
                offset: 0,
                step: Step::Fail(FetchError::Expired),
            },
            Expect {
                url: SIGNED.to_string(),
                offset: 0,
                step: Step::Fail(FetchError::Expired),
            },
            Expect {
                url: SIGNED.to_string(),
                offset: 0,
                step: Step::Fail(FetchError::Expired),
            },
            Expect {
                url: SIGNED.to_string(),
                offset: 0,
                step: Step::Fail(FetchError::Expired),
            },
        ]);
        let mut refreshes = 0u32;
        let mut hooks = DownloadHooks {
            refresh: Some(&mut || -> Result<ManifestSpec, DownloadError> {
                refreshes += 1;
                Ok(bts(SIGNED))
            }),
            ..DownloadHooks::default()
        };
        let error = download_track(&fetch, &bts(SIGNED), "flac", &part, &mut hooks)
            .expect_err("depois de 3 renovações, expira");
        assert_eq!(error, DownloadError::Expired);
        assert_eq!(refreshes, 3);
        assert_eq!(fetch.calls().len(), 4);
    }

    #[test]
    fn repeated_transients_become_a_network_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let part = part_in(&dir);
        let fetch = ScriptFetch::new(vec![
            Expect {
                url: SIGNED.to_string(),
                offset: 0,
                step: Step::Fail(FetchError::Transient),
            },
            Expect {
                url: SIGNED.to_string(),
                offset: 0,
                step: Step::Fail(FetchError::Transient),
            },
            Expect {
                url: SIGNED.to_string(),
                offset: 0,
                step: Step::Fail(FetchError::Transient),
            },
            Expect {
                url: SIGNED.to_string(),
                offset: 0,
                step: Step::Fail(FetchError::Transient),
            },
        ]);
        let mut hooks = DownloadHooks::default();
        let error = download_track(&fetch, &bts(SIGNED), "flac", &part, &mut hooks)
            .expect_err("4 transitórios seguidos desistem");
        assert_eq!(error, DownloadError::Network);
        assert_eq!(fetch.calls().len(), 4);
    }

    #[test]
    fn disk_full_is_typed() {
        let full = map_io_error(std::io::Error::from_raw_os_error(28));
        assert_eq!(full, DownloadError::StorageFull, "ENOSPC é disco cheio");
        let denied = map_io_error(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "sem permissão",
        ));
        assert_eq!(denied, DownloadError::Network);
    }

    #[test]
    fn download_errors_never_show_the_signed_url() {
        for error in [
            DownloadError::StorageFull,
            DownloadError::Unavailable,
            DownloadError::RateLimited(None),
            DownloadError::Protected,
            DownloadError::Network,
            DownloadError::Expired,
            DownloadError::Cancelled,
        ] {
            for text in [error.to_string(), format!("{error:?}")] {
                assert!(!text.contains("segredo-do-stream"), "{text}");
                assert!(!text.contains("token="), "{text}");
                assert!(!text.contains("cdn.invalid"), "{text}");
                assert!(!text.contains("dash.invalid"), "{text}");
            }
        }
        // O manifesto com a URL assinada também não vaza no Debug.
        let manifest = bts(SIGNED);
        let debug = format!("{manifest:?}");
        assert!(!debug.contains("segredo-do-stream"), "{debug}");
        let dash = ManifestSpec::Dash {
            mpd: "https://dash.invalid/m?token=segredo-do-stream".to_string(),
        };
        let debug = format!("{dash:?}");
        assert!(!debug.contains("segredo-do-stream"), "{debug}");
    }
}
