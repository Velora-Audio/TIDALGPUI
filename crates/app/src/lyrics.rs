//! As letras sincronizadas: TIDAL primeiro, LRCLIB depois, com cache.
//!
//! Porta de `labs/TidalFast/src/lyrics.rs` para os nossos tipos (sem a
//! mecânica egui): a busca exata (`/get`) e depois a ranqueada (`/search`)
//! com os mesmos sinais (título solto obrigatório, artista +1000, deriva
//! de duração ≤30 s com proximidade até +300, sincronizada +200/corrida
//! +50); cache em disco de 30 dias com chave sha1
//! (`artist|title|album|duration_ms`), escrita atômica via
//! `desktop-platform`; retry transitório [2 s, 5 s] honrando `Retry-After`
//! ≤10 s, nunca cacheando o transitório. O host do LRCLIB nunca recebe
//! tokens do TIDAL (cliente reqwest próprio, sem cabeçalhos de auth); os
//! logs levam só host+caminho, nunca a query.
//!
//! A camada de fetch é só dados + async (nenhum tipo GPUI): a UI
//! (`shell::now_playing`) usa os ajudantes puros (`active_line`,
//! `heard_position`, `FollowSpring`, `LineStyle`, `FollowState`) para o
//! seguidor com spring ω=11.

use crate::messages;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use tidalgpui_model as model;

/// O host do LRCLIB (a API mora em `/api` sob ele). Sem tokens do TIDAL,
/// nunca em log com a query — só host+caminho.
pub const LRCLIB_HOST: &str = "https://lrclib.net";
/// O cache vale por 30 dias (as letras não mudam).
pub const CACHE_LIFETIME: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// Uma candidata além disto da duração da faixa é outra gravação.
pub const MAX_DRIFT_SECS: f64 = 30.0;
/// Quanto esperar antes de cada retry de falha transitória.
pub const RETRY_DELAYS: [Duration; 2] = [Duration::from_secs(2), Duration::from_secs(5)];
/// Um `Retry-After` além disto não é esperado.
pub const RETRY_AFTER_MAX: Duration = Duration::from_secs(10);
/// O código de "LRCLIB ocupado" ([`failure_notice`] diz o texto).
pub const BUSY: &str = "lyrics-service-busy";
/// O código de "LRCLIB inalcançável".
pub const UNREACHABLE: &str = "lyrics-service-unreachable";

/// A linha inativa é desenhada nesta fração do tamanho.
pub const LINE_SCALE_INACTIVE: f32 = 0.9;
/// A linha inativa é desenhada com esta opacidade.
pub const LINE_OPACITY_INACTIVE: f32 = 0.55;
/// Onde a linha cantada descansa, como fração da vista a partir do topo.
pub const LINE_REST_AT: f32 = 0.25;
/// A rigidez do spring do seguidor (criticamente amortecido).
pub const OMEGA: f32 = 11.0;
/// O passo mais longo do spring (1/30 s).
pub const MAX_STEP: f32 = 1.0 / 30.0;
/// O spring para a esta distância do alvo…
pub const STOP_DISTANCE: f32 = 0.5;
/// …e abaixo desta velocidade.
pub const STOP_SPEED: f32 = 8.0;
/// Uma vista além disto do que foi escrito foi movida à mão.
pub const MOVED_BY_HAND: f32 = 2.0;
/// O atraso da transição da linha (90 ms).
pub const TRANSITION_DELAY: Duration = Duration::from_millis(90);
/// A duração da transição da linha (.46 s).
pub const TRANSITION_DURATION: Duration = Duration::from_millis(460);

/// Os metadados para procurar a letra.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LyricsQuery {
    pub artist: String,
    pub title: String,
    pub album: String,
    pub duration_ms: u32,
}

impl LyricsQuery {
    pub fn new(
        artist: impl Into<String>,
        title: impl Into<String>,
        album: impl Into<String>,
        duration_ms: u32,
    ) -> Self {
        Self {
            artist: artist.into(),
            title: title.into(),
            album: album.into(),
            duration_ms,
        }
    }
}

/// A linha cantada em `position_ms` (a última com `at_ms ≤ heard`), ou
/// `None` antes da primeira e nas letras sem sincronia.
pub fn active_line(lyrics: &model::Lyrics, position_ms: u32) -> Option<usize> {
    if !lyrics.synced {
        return None;
    }
    let started = lyrics
        .lines
        .partition_point(|line| line.at_ms.is_some_and(|at| at <= position_ms));
    started.checked_sub(1)
}

/// A posição que as letras seguem: o que sai das caixas (o decodificado
/// menos o que ainda está na fila do dispositivo).
pub fn heard_position(position_ms: u32, output_delay_ms: u32) -> u32 {
    position_ms.saturating_sub(output_delay_ms)
}

/// Quanto falta até a próxima linha, a partir de `position_ms`.
pub fn until_next_line(lyrics: &model::Lyrics, position_ms: u32) -> Option<u32> {
    if !lyrics.synced {
        return None;
    }
    let started = lyrics
        .lines
        .partition_point(|line| line.at_ms.is_some_and(|at| at <= position_ms));
    let at = lyrics.lines.get(started)?.at_ms?;
    Some(at - position_ms)
}

/// O seek (em segundos) que o clique numa linha pede; `None` nas linhas
/// sem carimbo (o clique nelas não busca).
pub fn seek_secs_for_line(line: &model::LyricsLine) -> Option<f64> {
    line.at_ms.map(|at| f64::from(at) / 1000.0)
}

/// O quanto a linha chegou a ser a atual (0 a 1), `.46s` depois de 90 ms.
pub fn transition_lit(elapsed: Duration) -> f32 {
    if elapsed < TRANSITION_DELAY {
        return 0.0;
    }
    let over = elapsed.as_secs_f32() - TRANSITION_DELAY.as_secs_f32();
    (over / TRANSITION_DURATION.as_secs_f32()).clamp(0.0, 1.0)
}

/// Como uma linha é desenhada: o tamanho e a opacidade (1 = opaco).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineStyle {
    pub scale: f32,
    pub opacity: f32,
}

impl LineStyle {
    #[cfg(test)]
    pub fn settled(current: bool) -> Self {
        Self::at(if current { 1.0 } else { 0.0 })
    }

    /// O quanto a linha está acesa (0 a 1).
    #[cfg(test)]
    pub fn lit(self) -> f32 {
        ((self.scale - LINE_SCALE_INACTIVE) / (1.0 - LINE_SCALE_INACTIVE)).clamp(0.0, 1.0)
    }

    pub fn at(lit: f32) -> Self {
        Self {
            scale: LINE_SCALE_INACTIVE + (1.0 - LINE_SCALE_INACTIVE) * lit,
            opacity: LINE_OPACITY_INACTIVE + (1.0 - LINE_OPACITY_INACTIVE) * lit,
        }
    }

    /// O estilo a `elapsed` do começo da transição para `current`.
    #[cfg(test)]
    pub fn transitioning(current: bool, elapsed: Duration) -> Self {
        let lit = transition_lit(elapsed);
        Self::at(if current { lit } else { 1.0 - lit })
    }
}

/// O deslize do seguidor até a linha atual (ported `lyrics_follow.rs`:
/// spring criticamente amortecido ω=11, passo máximo 1/30 s, para a 0.5 px
/// e 8 px/s).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FollowSpring {
    pos: f32,
    vel: f32,
    animating: bool,
    written: Option<f32>,
}

impl FollowSpring {
    pub fn animating(&self) -> bool {
        self.animating
    }

    /// Solta a vista (como ao pausar o seguidor).
    pub fn release(&mut self) {
        *self = Self::default();
    }

    /// Se a vista em `actual` foi movida à mão desde a última escrita.
    pub fn moved_by_hand(&self, actual: f32) -> bool {
        self.written
            .is_some_and(|written| (actual - written).abs() >= MOVED_BY_HAND)
    }

    /// O offset para pôr na vista neste quadro (`actual` onde ela está,
    /// `target` onde a linha atual a quer, `dt` os segundos desde o último
    /// quadro; `immediate` pula para lá). Devolve `None` quando nada muda.
    pub fn follow(&mut self, actual: f32, target: f32, dt: f32, immediate: bool) -> Option<f32> {
        if immediate {
            self.animating = false;
            self.vel = 0.0;
            self.pos = target;
            self.written = Some(target);
            return ((actual - target).abs() >= 0.01).then_some(target);
        }
        if !self.animating {
            if (actual - target).abs() < STOP_DISTANCE {
                return None;
            }
            self.pos = actual;
            self.vel = 0.0;
            self.animating = true;
        }
        let dt = dt.clamp(0.0, MAX_STEP);
        let accel = -2.0 * OMEGA * self.vel - OMEGA * OMEGA * (self.pos - target);
        self.vel += accel * dt;
        self.pos += self.vel * dt;
        if (self.pos - target).abs() < STOP_DISTANCE && self.vel.abs() < STOP_SPEED {
            self.pos = target;
            self.vel = 0.0;
            self.animating = false;
        }
        self.written = Some(self.pos);
        Some(self.pos)
    }
}

/// O estado do seguidor da UI: seguindo ou pausado pela mão do leitor.
#[derive(Clone, Copy, Debug, Default)]
pub struct FollowState {
    pub following: bool,
    spring: FollowSpring,
    placed: bool,
}

impl FollowState {
    pub fn following() -> Self {
        Self {
            following: true,
            spring: FollowSpring::default(),
            placed: false,
        }
    }

    /// Só os testes constroem o estado pausado (a produção nasce seguindo).
    #[cfg(test)]
    pub fn paused() -> Self {
        Self {
            following: false,
            spring: FollowSpring::default(),
            placed: false,
        }
    }

    /// A rolagem manual (`delta_px` desde o último quadro): ≥2 px pausa o
    /// seguidor. Devolve `true` quando pausou agora.
    pub fn manual_scroll(&mut self, delta_px: f32) -> bool {
        if delta_px.abs() >= MOVED_BY_HAND && self.following {
            self.following = false;
            self.spring.release();
            self.placed = false;
            return true;
        }
        false
    }

    /// O botão Sync Lyrics: volta a seguir (a próxima colocação é imediata).
    pub fn resume(&mut self) {
        self.following = true;
        self.spring.release();
        self.placed = false;
    }

    /// O clique numa linha com carimbo: busca e volta a seguir.
    pub fn click_line(&mut self, line: &model::LyricsLine) -> Option<f64> {
        let secs = seek_secs_for_line(line)?;
        self.resume();
        Some(secs)
    }

    /// O offset para a vista neste quadro, se ela deve mudar (`actual`
    /// onde ela está, `target` onde a linha atual a quer, `dt` os segundos
    /// desde o último quadro).
    pub fn step(&mut self, actual: f32, target: Option<f32>, dt: f32) -> Option<f32> {
        if !self.following {
            return None;
        }
        let target = target?;
        let immediate = !self.placed;
        let next = self.spring.follow(actual, target, dt, immediate);
        self.placed = true;
        next
    }

    /// Se o spring ainda desliza: a UI repinta o próximo quadro.
    pub fn animating(&self) -> bool {
        self.spring.animating()
    }

    /// Se a vista em `actual` foi movida à mão (a barra de rolagem solta
    /// sem evento de roda): pausa o seguidor.
    pub fn check_drift(&mut self, actual: f32) -> bool {
        if self.following && self.spring.moved_by_hand(actual) {
            self.following = false;
            self.spring.release();
            self.placed = false;
            return true;
        }
        false
    }
}

/// Uma falha que pode passar: o LRCLIB ocupado (429/500/502/503/504) ou
/// inalcançável (timeout, conexão).
#[derive(Debug)]
enum Transient {
    Busy {
        status: reqwest::StatusCode,
        retry_after: Option<Duration>,
    },
    Unreachable(reqwest::Error),
}

impl std::fmt::Display for Transient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Busy { status, .. } => {
                f.write_str(&messages::LRCLIB_STATUS.fill(&[("status", status)]))
            }
            Self::Unreachable(error) => {
                f.write_str(&messages::LRCLIB_UNREACHABLE.fill(&[("error", error)]))
            }
        }
    }
}

impl std::error::Error for Transient {}

/// O que a tela de letras diz de uma falha.
pub fn failure_notice(error: &anyhow::Error) -> String {
    match failure_detail(error).as_str() {
        BUSY => messages::LYRICS_BUSY.text().to_owned(),
        UNREACHABLE => messages::LYRICS_UNREACHABLE.text().to_owned(),
        detail => detail.to_owned(),
    }
}

/// O detalhe para o evento de letras: o código da UI numa falha
/// transitória, o detalhe técnico no resto.
pub fn failure_detail(error: &anyhow::Error) -> String {
    match error.downcast_ref::<Transient>() {
        Some(Transient::Busy { .. }) => BUSY.to_owned(),
        Some(Transient::Unreachable(_)) => UNREACHABLE.to_owned(),
        None => format!("{error:#}"),
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Record {
    track_name: String,
    artist_name: String,
    duration: Option<f64>,
    instrumental: bool,
    synced_lyrics: Option<String>,
    plain_lyrics: Option<String>,
}

impl Record {
    fn synced(&self) -> Option<&str> {
        self.synced_lyrics
            .as_deref()
            .filter(|text| !text.trim().is_empty())
    }

    fn plain(&self) -> Option<&str> {
        self.plain_lyrics
            .as_deref()
            .filter(|text| !text.trim().is_empty())
    }

    fn into_lyrics(self) -> Option<model::Lyrics> {
        if self.instrumental {
            return Some(model::Lyrics {
                instrumental: true,
                ..model::Lyrics::default()
            });
        }
        if let Some(synced) = self.synced() {
            let lines = tidalgpui_tidal::lyrics::parse_lrc(synced);
            if !lines.is_empty() {
                return Some(model::Lyrics {
                    lines,
                    synced: true,
                    instrumental: false,
                    provider: Some("LRCLIB".to_string()),
                    rtl: false,
                });
            }
        }
        let plain = self.plain()?;
        Some(model::Lyrics {
            lines: plain
                .lines()
                .map(|line| model::LyricsLine {
                    at_ms: None,
                    text: line.trim_end().to_string(),
                })
                .collect(),
            synced: false,
            instrumental: false,
            provider: Some("LRCLIB".to_string()),
            rtl: false,
        })
    }
}

/// O serviço de letras: TIDAL primeiro, LRCLIB depois, com o cache em
/// disco. Sem tipos GPUI (só dados + async).
pub struct LyricsService {
    client: reqwest::Client,
    cache_dir: PathBuf,
    base_url: String,
    retry_delays: [Duration; 2],
}

impl LyricsService {
    /// O serviço sobre o dir de cache (account-agnostic:
    /// `AppDirs.cache/lyrics`).
    pub fn new(cache_dir: impl Into<PathBuf>) -> Self {
        Self {
            client: reqwest::Client::builder()
                .user_agent("TidalGPUI/0.1")
                .connect_timeout(Duration::from_secs(10))
                .timeout(Duration::from_secs(30))
                .build()
                .expect("o cliente HTTP das letras"),
            cache_dir: cache_dir.into(),
            base_url: format!("{LRCLIB_HOST}/api"),
            retry_delays: RETRY_DELAYS,
        }
    }

    /// A base da API (os testes apontam para o servidor local).
    #[cfg(test)]
    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into();
        self
    }

    /// Os atrasos de retry (os testes usam milissegundos: o relógio falso).
    #[cfg(test)]
    pub fn with_retry_delays(mut self, delays: [Duration; 2]) -> Self {
        self.retry_delays = delays;
        self
    }

    /// O caminho do cache da consulta.
    pub fn cache_path(&self, query: &LyricsQuery) -> PathBuf {
        self.cache_dir.join(format!("{}.json", cache_key(query)))
    }

    /// A letra: TIDAL primeiro (via `TidalApi`), depois o LRCLIB com o
    /// cache. `None` quando ninguém tem a letra.
    pub async fn resolve(
        &self,
        api: &tidalgpui_tidal::api::TidalApi,
        id: model::TrackId,
        query: &LyricsQuery,
    ) -> Result<Option<model::Lyrics>, anyhow::Error> {
        match api.lyrics(id).await {
            Ok(Some(found)) if !found.lines.is_empty() || found.instrumental => Ok(Some(found)),
            Ok(_) => self.fetch_lrclib(query).await,
            Err(error) => {
                log::debug!("tidal lyrics missed, trying lrclib: {error}");
                self.fetch_lrclib(query).await
            }
        }
    }

    /// Só o LRCLIB, com o cache em disco (o seam dos testes).
    pub async fn fetch_lrclib(
        &self,
        query: &LyricsQuery,
    ) -> Result<Option<model::Lyrics>, anyhow::Error> {
        self.fetch_with_delays(query, &self.retry_delays).await
    }

    async fn fetch_with_delays(
        &self,
        query: &LyricsQuery,
        delays: &[Duration],
    ) -> Result<Option<model::Lyrics>, anyhow::Error> {
        let path = self.cache_path(query);
        if let Some(cached) = read_cache(&path) {
            return Ok(cached);
        }
        let mut delays = delays.iter();
        let found = loop {
            match lookup(&self.client, &self.base_url, query).await {
                Ok(found) => break found,
                Err(error) => {
                    let Some(transient) = error.downcast_ref::<Transient>() else {
                        return Err(error);
                    };
                    let (host, api_path) = split_host_path(&self.base_url);
                    log::info!("lyrics: transient from {host}{api_path}: {transient}");
                    let Some(&delay) = delays.next() else {
                        return Err(error);
                    };
                    let wait = match transient {
                        Transient::Busy {
                            retry_after: Some(after),
                            ..
                        } if *after <= RETRY_AFTER_MAX => *after,
                        _ => delay,
                    };
                    tokio::time::sleep(wait).await;
                }
            }
        };
        write_cache(&path, &found);
        Ok(found)
    }
}

/// O host e o caminho da base (para os logs: nunca a query, nunca tokens).
fn split_host_path(base: &str) -> (&str, &str) {
    let without_scheme = base.split("://").nth(1).unwrap_or(base);
    match without_scheme.find('/') {
        Some(at) => (
            &base[..base.len() - without_scheme.len() + at],
            &base[base.len() - without_scheme.len() + at..],
        ),
        None => (base, "/"),
    }
}

async fn lookup(
    http: &reqwest::Client,
    api: &str,
    query: &LyricsQuery,
) -> Result<Option<model::Lyrics>, anyhow::Error> {
    let title = clean_title(&query.title);
    let artist = clean_artist(&query.artist);
    if title.is_empty() || artist.is_empty() {
        return Ok(None);
    }
    let duration = (query.duration_ms / 1000).to_string();
    let mut exact = vec![
        ("artist_name", artist.as_str()),
        ("track_name", title.as_str()),
    ];
    if !query.album.trim().is_empty() {
        exact.push(("album_name", query.album.trim()));
    }
    if query.duration_ms > 0 {
        exact.push(("duration", duration.as_str()));
    }
    if let Some(record) = get::<Record>(http, api, "/get", &exact).await?
        && let Some(lyrics) = record.into_lyrics()
    {
        return Ok(Some(lyrics));
    }
    let candidates = get::<Vec<Record>>(
        http,
        api,
        "/search",
        &[
            ("artist_name", artist.as_str()),
            ("track_name", title.as_str()),
        ],
    )
    .await?
    .unwrap_or_default();
    Ok(pick(candidates, query).and_then(Record::into_lyrics))
}

/// Um pedido ao LRCLIB. 404 é "ninguém transcreveu"; 400 é "pergunta sem
/// resposta" — nenhum dos dois é falha. 429/500/502/503/504 ou
/// inalcançável é transitório (retry); o resto é erro.
async fn get<T: serde::de::DeserializeOwned>(
    http: &reqwest::Client,
    api: &str,
    path: &str,
    params: &[(&str, &str)],
) -> Result<Option<T>, anyhow::Error> {
    let response = match http
        .get(format!("{api}{path}"))
        .query(params)
        .header("Accept", "application/json")
        .send()
        .await
    {
        Ok(response) => response,
        Err(error) if error.is_timeout() || error.is_connect() => {
            return Err(Transient::Unreachable(error).into());
        }
        Err(error) => {
            let text = messages::LRCLIB_UNREACHABLE.fill(&[("error", &error)]);
            return Err(anyhow::Error::msg(text));
        }
    };
    let status = response.status();
    if matches!(status.as_u16(), 429 | 500 | 502 | 503 | 504) {
        let retry_after = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse::<u64>().ok())
            .map(Duration::from_secs);
        return Err(Transient::Busy {
            status,
            retry_after,
        }
        .into());
    }
    if status == reqwest::StatusCode::NOT_FOUND || status == reqwest::StatusCode::BAD_REQUEST {
        return Ok(None);
    }
    if !status.is_success() {
        let text = messages::LRCLIB_STATUS.fill(&[("status", &status)]);
        return Err(anyhow::Error::msg(text));
    }
    Ok(Some(response.json().await.map_err(|error| {
        anyhow::Error::msg(messages::LRCLIB_UNEXPECTED.fill(&[("error", &error)]))
    })?))
}

/// O quanto um resultado da busca combina com o que toca; `None` descarta.
fn score(record: &Record, query: &LyricsQuery) -> Option<i64> {
    if !loose_match(&record.track_name, &clean_title(&query.title)) {
        return None;
    }
    let mut score = 0;
    if loose_match(&record.artist_name, &clean_artist(&query.artist)) {
        score += 1000;
    }
    if query.duration_ms > 0
        && let Some(duration) = record.duration.filter(|duration| *duration > 0.0)
    {
        let drift = (duration - f64::from(query.duration_ms) / 1000.0).abs();
        if drift > MAX_DRIFT_SECS {
            return None;
        }
        score += ((MAX_DRIFT_SECS - drift) * 10.0) as i64;
    }
    if record.synced().is_some() {
        score += 200;
    } else if record.plain().is_some() {
        score += 50;
    }
    Some(score)
}

fn pick(records: Vec<Record>, query: &LyricsQuery) -> Option<Record> {
    let mut best: Option<(i64, Record)> = None;
    for record in records {
        let Some(score) = score(&record, query) else {
            continue;
        };
        if best.as_ref().is_none_or(|(held, _)| score > *held) {
            best = Some((score, record));
        }
    }
    best.map(|(_, record)| record)
}

// ---- names ----

/// Palavras que um título carrega entre colchetes e um banco de letras não.
const BRACKET_NOISE: &[&str] = &[
    "remaster",
    "remastered",
    "remix",
    "live",
    "acoustic",
    "version",
    "edit",
    "mix",
    "mono",
    "stereo",
    "deluxe",
    "bonus",
    "expanded",
    "explicit",
    "anniversary",
    "feat",
    "featuring",
    "with",
];

/// O que um sufixo " - " diz quando não é parte do título.
const SUFFIX_NOISE: &[&str] = &[
    "remaster",
    "remastered",
    "radio edit",
    "single version",
    "album version",
    "live",
    "mono",
    "stereo",
    "rerecorded",
    "re-recorded",
];

/// Invisíveis sem sentido: zero-width space, word joiner, operadores
/// invisíveis e BOM. Não o joiner/non-joiner (emoji e escritas).
fn is_disposable(c: char) -> bool {
    matches!(c, '\u{200b}' | '\u{2060}'..='\u{2064}' | '\u{feff}')
}

/// Se `text` contém `phrase` como palavras inteiras (sem caso).
fn has_phrase(text: &str, phrase: &str) -> bool {
    let words: Vec<String> = text
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '-')
        .filter(|word| !word.is_empty())
        .map(|word| word.trim_matches('-').to_string())
        .collect();
    let wanted: Vec<&str> = phrase.split(' ').collect();
    words
        .windows(wanted.len())
        .any(|window| window.iter().zip(&wanted).all(|(a, b)| a == b))
}

/// Tira o que o player põe e o banco não arquiva: "(Remastered 2011)",
/// " - Live at Wembley", "feat. Someone".
pub fn clean_title(title: &str) -> String {
    let original: String = title.chars().filter(|c| !is_disposable(*c)).collect();
    let mut cleaned = String::with_capacity(original.len());
    let mut rest = original.as_str();
    while let Some(open) = rest.find(['(', '[']) {
        let closer = if rest[open..].starts_with('(') {
            ')'
        } else {
            ']'
        };
        let Some(close) = rest[open..].find(closer) else {
            break;
        };
        let inner = &rest[open + 1..open + close];
        let noisy = BRACKET_NOISE.iter().any(|word| has_phrase(inner, word));
        if noisy {
            cleaned.push_str(rest[..open].trim_end());
        } else {
            cleaned.push_str(&rest[..open + close + 1]);
        }
        rest = &rest[open + close + 1..];
    }
    cleaned.push_str(rest);
    let mut cleaned = cleaned.trim().to_string();
    let mut cut = None;
    for (index, _) in cleaned.match_indices(" - ") {
        let tail = &cleaned[index + 3..];
        if SUFFIX_NOISE.iter().any(|phrase| has_phrase(tail, phrase))
            || tail
                .split_whitespace()
                .next()
                .is_some_and(|word| word.len() == 4 && word.chars().all(|c| c.is_ascii_digit()))
                && has_phrase(tail, "version")
        {
            cut = Some(index);
            break;
        }
    }
    if let Some(index) = cut {
        cleaned.truncate(index);
    }
    let cleaned = strip_featuring(cleaned.trim());
    if cleaned.is_empty() {
        original.trim().to_string()
    } else {
        cleaned
    }
}

/// Tudo a partir de um "feat"/"ft"/"featuring" solto.
fn strip_featuring(text: &str) -> String {
    let mut lower = String::with_capacity(text.len());
    let mut starts: Vec<usize> = Vec::with_capacity(text.len() + 1);
    for (at, character) in text.char_indices() {
        for lowered in character.to_lowercase() {
            for _ in 0..lowered.len_utf8() {
                starts.push(at);
            }
            lower.push(lowered);
        }
    }
    starts.push(text.len());
    let mut cut = None;
    for marker in ["featuring", "feat", "ft"] {
        let mut from = 0;
        while let Some(found) = lower[from..].find(marker) {
            let start = from + found;
            let end = start + marker.len();
            let before = lower[..start].trim_end_matches(['-', '(']).trim_end();
            let preceded = before.len() < start && !before.is_empty();
            let followed = lower[end..]
                .strip_prefix('.')
                .unwrap_or(&lower[end..])
                .starts_with(' ');
            if preceded && followed {
                let at = before.len();
                cut = Some(cut.map_or(at, |held: usize| held.min(at)));
                break;
            }
            from = end;
        }
    }
    match cut {
        Some(at) => text[..starts[at]].trim().to_string(),
        None => text.trim().to_string(),
    }
}

/// Os players listam colaborações de um jeito que o banco não arquiva; o
/// próprio LRCLIB às vezes guarda "TOOL;Tool" para um artista.
pub fn clean_artist(artist: &str) -> String {
    let original: String = artist.chars().filter(|c| !is_disposable(*c)).collect();
    let cleaned = strip_featuring(&original);
    let cleaned = cleaned.split(';').next().unwrap_or_default().trim();
    if cleaned.is_empty() {
        original.trim().to_string()
    } else {
        cleaned.to_string()
    }
}

/// Minúsculas, acentos dobrados, pontuação fora, um espaço entre palavras.
fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for c in text.chars() {
        let folded = fold(c);
        if folded == '\'' || folded == '’' || folded == '`' {
            continue;
        }
        if folded == '&' {
            for word in [' ', 'a', 'n', 'd', ' '] {
                push_normalized(&mut out, &mut space, word);
            }
            continue;
        }
        push_normalized(&mut out, &mut space, folded);
    }
    out.trim().to_string()
}

fn push_normalized(out: &mut String, space: &mut bool, c: char) {
    if c.is_alphanumeric() {
        out.extend(c.to_lowercase());
        *space = false;
    } else if !*space {
        out.push(' ');
        *space = true;
    }
}

/// A letra simples por trás dos acentos latinos que os títulos carregam.
fn fold(c: char) -> char {
    match c {
        'À'..='Å' | 'à'..='å' => 'a',
        'Ç' | 'ç' => 'c',
        'È'..='Ë' | 'è'..='ë' => 'e',
        'Ì'..='Ï' | 'ì'..='ï' => 'i',
        'Ñ' | 'ñ' => 'n',
        'Ò'..='Ö' | 'Ø' | 'ò'..='ö' | 'ø' => 'o',
        'Ù'..='Ü' | 'ù'..='ü' => 'u',
        'Ý' | 'ý' | 'ÿ' => 'y',
        'ß' => 's',
        _ => c,
    }
}

fn loose_match(left: &str, right: &str) -> bool {
    let a = normalize(left);
    let b = normalize(right);
    if a.is_empty() || b.is_empty() {
        return false;
    }
    a == b || a.contains(&b) || b.contains(&a)
}

// ---- cache ----

#[derive(Serialize, Deserialize)]
struct Cached {
    found: Option<StoredLyrics>,
}

#[derive(Serialize, Deserialize)]
struct StoredLyrics {
    lines: Vec<StoredLine>,
    synced: bool,
    instrumental: bool,
}

#[derive(Serialize, Deserialize)]
struct StoredLine {
    at_ms: Option<u32>,
    text: String,
}

impl From<&model::Lyrics> for StoredLyrics {
    fn from(lyrics: &model::Lyrics) -> Self {
        Self {
            lines: lyrics
                .lines
                .iter()
                .map(|line| StoredLine {
                    at_ms: line.at_ms,
                    text: line.text.clone(),
                })
                .collect(),
            synced: lyrics.synced,
            instrumental: lyrics.instrumental,
        }
    }
}

impl StoredLyrics {
    fn into_lyrics(self) -> model::Lyrics {
        model::Lyrics {
            lines: self
                .lines
                .into_iter()
                .map(|line| model::LyricsLine {
                    at_ms: line.at_ms,
                    text: line.text,
                })
                .collect(),
            synced: self.synced,
            instrumental: self.instrumental,
            provider: Some("LRCLIB".to_string()),
            rtl: false,
        }
    }
}

/// A chave do cache: o sha1 de `artist|title|album|duration_ms`.
pub fn cache_key(query: &LyricsQuery) -> String {
    let digest = Sha1::digest(
        format!(
            "{}|{}|{}|{}",
            query.artist, query.title, query.album, query.duration_ms
        )
        .as_bytes(),
    );
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Se `modified` expirou em `now` (o relógio falso dos testes entra aqui).
pub fn is_expired(modified: SystemTime, now: SystemTime) -> bool {
    now.duration_since(modified).unwrap_or(CACHE_LIFETIME) >= CACHE_LIFETIME
}

/// O cache em `path`, se fresco em `now`.
pub fn read_cache_at(path: &Path, now: SystemTime) -> Option<Option<model::Lyrics>> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    if is_expired(modified, now) {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str::<Cached>(&text)
        .ok()
        .map(|cached| cached.found.map(StoredLyrics::into_lyrics))
}

/// O cache em `path`, se fresco agora.
pub fn read_cache(path: &Path) -> Option<Option<model::Lyrics>> {
    read_cache_at(path, SystemTime::now())
}

fn write_cache(path: &Path, found: &Option<model::Lyrics>) {
    let stored = Cached {
        found: found.as_ref().map(StoredLyrics::from),
    };
    if let Ok(text) = serde_json::to_string(&stored)
        && let Err(error) = desktop_platform::fs::write_atomic(path, text.as_bytes())
    {
        log::debug!("lyrics cache did not persist: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn query() -> LyricsQuery {
        LyricsQuery::new("Artist", "Song", "", 100_000)
    }

    fn synced_lyrics() -> model::Lyrics {
        model::Lyrics {
            lines: vec![
                model::LyricsLine {
                    at_ms: Some(1_000),
                    text: "first".into(),
                },
                model::LyricsLine {
                    at_ms: Some(5_000),
                    text: "second".into(),
                },
                model::LyricsLine {
                    at_ms: Some(9_000),
                    text: String::new(),
                },
            ],
            synced: true,
            instrumental: false,
            provider: None,
            rtl: false,
        }
    }

    fn service_on(server: &tidalgpui_tidal::test_server::TestServer) -> LyricsService {
        let dir = std::env::temp_dir().join(format!(
            "tidalgpui-lyrics-test-{}-{}",
            std::process::id(),
            std::sync::atomic::AtomicU64::new(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .expect("relógio")
                    .as_nanos() as u64
            )
            .load(std::sync::atomic::Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        LyricsService::new(dir)
            .with_base_url(format!("{}/api", server.base_url()))
            .with_retry_delays([Duration::from_millis(5), Duration::from_millis(5)])
    }

    /// O `/get` exato acerta em cheio: a busca nem sai.
    #[tokio::test]
    async fn lrclib_get_then_search_fallback() {
        let server = tidalgpui_tidal::test_server::TestServer::start().await;
        server.on(
            "GET",
            "/api/get",
            tidalgpui_tidal::test_server::ScriptedResponse::json(404, "{}"),
        );
        server.on(
            "GET",
            "/api/search",
            tidalgpui_tidal::test_server::ScriptedResponse::json(
                200,
                r#"[{"trackName":"Other","artistName":"Artist","duration":100.0,"plainLyrics":"wrong"},
                    {"trackName":"Song","artistName":"Artist","duration":101.0,"syncedLyrics":"[00:01.00] hello"}]"#,
            ),
        );
        let service = service_on(&server);
        let found = service
            .fetch_lrclib(&query())
            .await
            .expect("a busca escolhe")
            .expect("a busca acha");
        assert!(found.synced);
        assert_eq!(found.lines[0].text, "hello");
        assert_eq!(found.lines[0].at_ms, Some(1_000));
        // O exato e depois a busca: um pedido em cada caminho.
        let gets = server
            .requests()
            .iter()
            .filter(|request| request.path.starts_with("/api/get"))
            .count();
        let searches = server
            .requests()
            .iter()
            .filter(|request| request.path.starts_with("/api/search"))
            .count();
        assert_eq!((gets, searches), (1, 1));

        // Com o exato acertando, a busca nem é chamada.
        let server = tidalgpui_tidal::test_server::TestServer::start().await;
        server.on(
            "GET",
            "/api/get",
            tidalgpui_tidal::test_server::ScriptedResponse::json(
                200,
                r#"{"trackName":"Song","artistName":"Artist","duration":100.0,"plainLyrics":"exact"}"#,
            ),
        );
        let service = service_on(&server);
        let found = service
            .fetch_lrclib(&query())
            .await
            .expect("o exato acerta")
            .expect("o exato acha");
        assert!(!found.synced);
        assert_eq!(found.lines[0].text, "exact");
        assert_eq!(server.requests().len(), 1);
    }

    /// O cache acerta sem rede e expira em 30 dias (relógio falso).
    #[test]
    fn cache_hits_and_expires() {
        let dir = tempfile::tempdir().expect("dir de teste");
        let service = LyricsService::new(dir.path())
            .with_base_url("http://127.0.0.1:1/api".to_string())
            .with_retry_delays([Duration::from_millis(1), Duration::from_millis(1)]);
        let path = service.cache_path(&query());
        let lyrics = synced_lyrics();
        write_cache(&path, &Some(lyrics.clone()));
        // Acerta sem rede: o que foi gravado volta igual.
        let hit = read_cache(&path)
            .expect("o cache acerta")
            .expect("há letra");
        assert_eq!(hit.lines, lyrics.lines);
        assert!(hit.synced);
        // 29 dias depois ainda vale; 31 dias depois expirou.
        let modified = std::fs::metadata(&path)
            .expect("o arquivo")
            .modified()
            .expect("o mtime");
        assert!(!is_expired(
            modified,
            modified + Duration::from_secs(29 * 24 * 60 * 60)
        ));
        assert!(is_expired(
            modified,
            modified + Duration::from_secs(31 * 24 * 60 * 60)
        ));
        assert!(read_cache_at(&path, modified + Duration::from_secs(31 * 24 * 60 * 60)).is_none());
    }

    /// 429/5xx retentam e nunca gravam nada no cache.
    #[tokio::test]
    async fn transient_not_cached() {
        let server = tidalgpui_tidal::test_server::TestServer::start().await;
        server.on(
            "GET",
            "/api/get",
            tidalgpui_tidal::test_server::ScriptedResponse::json(503, "busy")
                .with_header("Retry-After", "0"),
        );
        let dir = tempfile::tempdir().expect("dir de teste");
        let service = LyricsService::new(dir.path())
            .with_base_url(format!("{}/api", server.base_url()))
            .with_retry_delays([Duration::from_millis(5), Duration::from_millis(5)]);
        let error = service
            .fetch_lrclib(&query())
            .await
            .expect_err("três ocupados falham");
        assert_eq!(failure_detail(&error), BUSY);
        // Três tentativas (a primeira + dois retries) e nada gravado.
        assert_eq!(server.requests().len(), 3);
        assert!(read_cache(&service.cache_path(&query())).is_none());
        let names: Vec<String> = std::fs::read_dir(dir.path())
            .expect("o dir")
            .map(|entry| {
                entry
                    .expect("a entrada")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert!(
            names.iter().all(|name| !name.ends_with(".json")),
            "{names:?}"
        );
    }

    /// A linha ativa é a última com `at_ms ≤ heard`.
    #[test]
    fn active_line_follows_position() {
        let lyrics = synced_lyrics();
        assert_eq!(active_line(&lyrics, 0), None);
        assert_eq!(active_line(&lyrics, 1_000), Some(0));
        assert_eq!(active_line(&lyrics, 4_999), Some(0));
        assert_eq!(active_line(&lyrics, 5_000), Some(1));
        assert_eq!(active_line(&lyrics, 99_000), Some(2));
        // O que se ouve é o decodificado menos o atraso da saída.
        assert_eq!(heard_position(126_300, 400), 125_900);
        assert_eq!(heard_position(100, 400), 0);
        assert_eq!(active_line(&lyrics, heard_position(5_300, 400)), Some(0));
        // Sem sincronia não há linha ativa.
        let plain = model::Lyrics {
            lines: vec![model::LyricsLine {
                at_ms: None,
                text: "words".into(),
            }],
            synced: false,
            ..model::Lyrics::default()
        };
        assert_eq!(active_line(&plain, 99_000), None);
    }

    /// A rolagem manual ≥2 px pausa; o Sync retoma.
    #[test]
    fn manual_scroll_pauses_and_sync_resumes() {
        let mut follow = FollowState::following();
        assert!(follow.following);
        assert!(!follow.manual_scroll(1.0));
        assert!(follow.following);
        assert!(follow.manual_scroll(2.0));
        assert!(!follow.following);
        // O passo parado não move nada enquanto pausado.
        assert_eq!(follow.step(0.0, Some(92.0), 1.0 / 60.0), None);
        follow.resume();
        assert!(follow.following);
        // A primeira colocação é imediata (como a referência).
        assert_eq!(follow.step(0.0, Some(92.0), 1.0 / 60.0), Some(92.0));
        // A deriva da barra (sem evento de roda) também pausa.
        let mut follow = FollowState::following();
        let _ = follow.step(0.0, Some(400.0), 1.0 / 60.0);
        let at = follow.step(0.0, Some(400.0), 1.0 / 60.0).unwrap_or(0.0);
        assert!(follow.check_drift(at + 3.0));
        assert!(!follow.following);
    }

    /// O clique numa linha com carimbo busca e volta a seguir.
    #[test]
    fn click_line_seeks() {
        let mut follow = FollowState::paused();
        let timed = model::LyricsLine {
            at_ms: Some(5_000),
            text: "second".into(),
        };
        assert_eq!(follow.click_line(&timed), Some(5.0));
        assert!(follow.following);
        let plain = model::LyricsLine {
            at_ms: None,
            text: "words".into(),
        };
        assert_eq!(seek_secs_for_line(&plain), None);
        assert_eq!(FollowState::paused().click_line(&plain), None);
        assert_eq!(seek_secs_for_line(&timed), Some(5.0));
    }

    /// A transição da linha: .9/.55 vai a 1/1 em .46 s após 90 ms.
    #[test]
    fn line_transition_timing() {
        assert_eq!(transition_lit(Duration::ZERO), 0.0);
        assert_eq!(transition_lit(TRANSITION_DELAY), 0.0);
        assert_eq!(transition_lit(TRANSITION_DELAY + TRANSITION_DURATION), 1.0);
        let mid = LineStyle::transitioning(true, TRANSITION_DELAY + Duration::from_millis(230));
        assert!(
            (mid.scale - 0.95).abs() < 0.01,
            "meio da transição: {mid:?}"
        );
        assert_eq!(LineStyle::settled(true).scale, 1.0);
        assert_eq!(LineStyle::settled(false).opacity, LINE_OPACITY_INACTIVE);
        assert!((LineStyle::settled(true).lit() - 1.0).abs() < f32::EPSILON);
    }
}
