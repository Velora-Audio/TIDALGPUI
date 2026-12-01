//! Trilha de vídeo: DASH-vídeo/HLS/TS, demux e relógio A/V.
//!
//! Implementação própria (nada copiado de outro projeto): o som do vídeo
//! é o relógio (o quadro
//! nunca passa do áudio), o manifesto protegido (DRM) é recusado ANTES de
//! qualquer busca e nada de vídeo é guardado para offline (streaming só).
//!
//! - DASH-vídeo: o [`DashManifest`] de sempre (init + segmentos em série);
//!   `ContentProtection` recusa com [`VideoError::Protected`].
//! - HLS: mestre (variantes por resolução) + mídia (segmentos TS + `EXT-X-MAP`
//!   opcional); `EXT-X-KEY` com método que não `NONE` é protegido e um
//!   `EXT-X-SESSION-KEY` recusa o mestre inteiro.
//! - TS: varredura de sincronia (`0x47` a cada 188 bytes) e fatiamento em
//!   pacotes — o demux mínimo sem decodificar aqui (sem dep nova: o
//!   symphonia do workspace só tem flac/aac/isomp4).
//! - [`AvClock`]: a apresentação do vídeo nunca passa do áudio.

use std::collections::VecDeque;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::dash::DashManifest;
use crate::h264::Frame;
use crate::source::{Fetch, FetchError, LoadShared};

/// Tamanho do pacote TS (MPEG-TS).
pub const TS_PACKET: usize = 188;
/// Byte de sincronia de todo pacote TS.
pub const TS_SYNC: u8 = 0x47;

/// Qualidade de vídeo, como o ajuste do TIDAL a oferece. Gravada no
/// `settings.json` em minúscula (`"auto"`, `"p1080"`…); arquivos antigos,
/// sem o campo, caem no `Auto`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VideoQuality {
    /// A melhor que cabe na janela.
    #[default]
    Auto,
    P1080,
    P720,
    P480,
    P360,
}

impl VideoQuality {
    /// Todas as opções do ajuste, na ordem da referência.
    pub const ALL: [Self; 5] = [Self::Auto, Self::P1080, Self::P720, Self::P480, Self::P360];

    /// A altura máxima que o ajuste permite; `None` no Auto.
    pub fn max_height(self) -> Option<u32> {
        match self {
            Self::Auto => None,
            Self::P1080 => Some(1080),
            Self::P720 => Some(720),
            Self::P480 => Some(480),
            Self::P360 => Some(360),
        }
    }

    /// O rótulo do ajuste.
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::P1080 => "1080p",
            Self::P720 => "720p",
            Self::P480 => "480p",
            Self::P360 => "360p",
        }
    }
}

/// Erro da trilha de vídeo. Nunca carrega URL nem bytes: só a razão.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum VideoError {
    /// O manifesto declara proteção (DRM): recusado antes de qualquer busca.
    #[error("manifesto de vídeo protegido (DRM)")]
    Protected,
    /// Manifesto malformado ou sem o que a reprodução precisa.
    #[error("{0}")]
    Malformed(String),
}

/// Uma variante do mestre HLS (uma resolução). A URL é assinada: o `Debug`
/// manual nunca a entrega (o derivado entregaria).
#[derive(Clone, Default, PartialEq)]
pub struct Variant {
    pub url: String,
    pub bandwidth: u64,
    pub width: u32,
    pub height: u32,
}

impl fmt::Debug for Variant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Variant")
            .field("url", &"<stream url>")
            .field("bandwidth", &self.bandwidth)
            .field("width", &self.width)
            .field("height", &self.height)
            .finish()
    }
}

/// Um segmento da mídia HLS. A URL também carrega token na query: `Debug`
/// redigido, como no [`Variant`].
#[derive(Clone, Default, PartialEq)]
pub struct HlsSegment {
    pub url: String,
    /// Onde começa no vídeo, em milissegundos.
    pub start_ms: u32,
    pub duration_ms: u32,
}

impl fmt::Debug for HlsSegment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HlsSegment")
            .field("url", &"<stream url>")
            .field("start_ms", &self.start_ms)
            .field("duration_ms", &self.duration_ms)
            .finish()
    }
}

/// A mídia HLS: os segmentos TS e o init opcional.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaPlaylist {
    pub segments: Vec<HlsSegment>,
    /// O init `EXT-X-MAP` (fragmentos MP4 — sem suporte nesta fase).
    pub init: Option<String>,
}

impl MediaPlaylist {
    /// A duração total em milissegundos.
    pub fn duration_ms(&self) -> u32 {
        self.segments
            .last()
            .map_or(0, |last| last.start_ms + last.duration_ms)
    }

    /// O segmento que contém `position_ms` (o último, além do fim).
    pub fn segment_at(&self, position_ms: u32) -> usize {
        self.segments
            .iter()
            .position(|segment| position_ms < segment.start_ms + segment.duration_ms)
            .unwrap_or(self.segments.len().saturating_sub(1))
    }
}

/// Se a playlist é um mestre (lista variantes).
pub fn is_master(text: &str) -> bool {
    text.contains("#EXT-X-STREAM-INF")
}

/// As variantes do mestre, com as URLs resolvidas contra `base`.
///
/// `EXT-X-SESSION-KEY` vale para todas as variantes: o mestre inteiro é
/// recusado antes de devolver qualquer URL, sem tentar descriptografar.
pub fn parse_master(text: &str, base: &str) -> Result<Vec<Variant>, VideoError> {
    if text
        .lines()
        .map(str::trim)
        .any(|line| line.starts_with("#EXT-X-SESSION-KEY"))
    {
        return Err(VideoError::Protected);
    }
    let mut variants = Vec::new();
    let mut pending: Option<Variant> = None;
    for line in text.lines().map(str::trim) {
        if let Some(attributes) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            let mut variant = Variant::default();
            for (key, value) in attribute_list(attributes) {
                match key {
                    "BANDWIDTH" => variant.bandwidth = value.parse().unwrap_or(0),
                    "RESOLUTION" => {
                        if let Some((width, height)) = value.split_once(['x', 'X']) {
                            variant.width = width.parse().unwrap_or(0);
                            variant.height = height.parse().unwrap_or(0);
                        }
                    }
                    _ => {}
                }
            }
            pending = Some(variant);
        } else if !line.is_empty()
            && !line.starts_with('#')
            && let Some(mut variant) = pending.take()
        {
            variant.url = join_url(base, line);
            variants.push(variant);
        }
    }
    Ok(variants)
}

/// A mídia HLS: os segmentos com as URLs resolvidas contra `base`.
///
/// Criptografada (`EXT-X-KEY` com método que não `NONE`) recusa com
/// [`VideoError::Protected`] — nunca há descriptografia. Com init
/// (`EXT-X-MAP`, fragmentos MP4) recusa como malformada: sem suporte.
pub fn parse_media(text: &str, base: &str) -> Result<MediaPlaylist, VideoError> {
    let mut playlist = MediaPlaylist::default();
    let mut duration: Option<f64> = None;
    let mut at_ms = 0u32;
    for line in text.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("#EXTINF:") {
            let seconds = rest.split(',').next().unwrap_or_default().trim();
            duration = seconds.parse().ok();
        } else if let Some(attributes) = line.strip_prefix("#EXT-X-KEY:") {
            let method = attribute_list(attributes)
                .find(|(key, _)| *key == "METHOD")
                .map(|(_, value)| value)
                .unwrap_or("NONE");
            if !method.eq_ignore_ascii_case("NONE") {
                return Err(VideoError::Protected);
            }
        } else if let Some(attributes) = line.strip_prefix("#EXT-X-MAP:") {
            playlist.init = attribute_list(attributes)
                .find(|(key, _)| *key == "URI")
                .map(|(_, value)| join_url(base, value));
        } else if !line.is_empty() && !line.starts_with('#') {
            let seconds = duration.take().unwrap_or(0.0).max(0.0);
            let start_ms = at_ms;
            at_ms = at_ms.saturating_add((seconds * 1000.0).round() as u32);
            playlist.segments.push(HlsSegment {
                url: join_url(base, line),
                start_ms,
                duration_ms: at_ms.saturating_sub(start_ms),
            });
        }
    }
    if playlist.init.is_some() {
        return Err(VideoError::Malformed(
            "vídeo fragmentado (fMP4) sem suporte".to_string(),
        ));
    }
    if playlist.segments.is_empty() {
        return Err(VideoError::Malformed(
            "playlist HLS sem segmentos".to_string(),
        ));
    }
    Ok(playlist)
}

/// A variante a tocar: a mais alta dentro do limite do ajuste; no Auto, a
/// menor que ainda cobre `fit_height` (a altura da janela; 0 = a melhor).
/// Sem nada pequeno o bastante, a menor que há.
pub fn choose(variants: &[Variant], quality: VideoQuality, fit_height: u32) -> Option<&Variant> {
    let mut sorted: Vec<&Variant> = variants.iter().collect();
    sorted.sort_by_key(|variant| (variant.height, variant.bandwidth));
    let limit = match quality.max_height() {
        Some(limit) => limit,
        None if fit_height > 0 => sorted
            .iter()
            .map(|variant| variant.height)
            .find(|&height| height >= fit_height)
            .unwrap_or(u32::MAX),
        None => u32::MAX,
    };
    sorted
        .iter()
        .rev()
        .find(|variant| variant.height <= limit)
        .or_else(|| sorted.first())
        .copied()
}

/// `reference` contra a URL da própria playlist.
fn join_url(base: &str, reference: &str) -> String {
    if reference.starts_with("http://") || reference.starts_with("https://") {
        return reference.to_string();
    }
    match base.rsplit_once('/') {
        Some((head, _)) if !head.is_empty() => format!("{head}/{reference}"),
        _ => reference.to_string(),
    }
}

/// Pares `CHAVE=valor` (com ou sem aspas) de uma linha de atributos HLS.
fn attribute_list(text: &str) -> impl Iterator<Item = (&str, &str)> {
    let mut rest = text;
    std::iter::from_fn(move || {
        rest = rest.trim_start_matches([',', ' ']);
        if rest.is_empty() {
            return None;
        }
        let (key, after) = rest.split_once('=')?;
        let (value, remaining) = if let Some(quoted) = after.strip_prefix('"') {
            let end = quoted.find('"').unwrap_or(quoted.len());
            (&quoted[..end], quoted.get(end + 1..).unwrap_or(""))
        } else {
            let end = after.find(',').unwrap_or(after.len());
            (&after[..end], &after[end..])
        };
        rest = remaining;
        Some((key.trim(), value))
    })
}

/// Onde começa o primeiro pacote TS válido: `0x47` com outro `0x47` 188
/// adiante (corta o lixo do começo do segmento).
pub fn ts_sync_offset(bytes: &[u8]) -> Option<usize> {
    bytes
        .windows(TS_PACKET + 1)
        .position(|window| window[0] == TS_SYNC && window[TS_PACKET] == TS_SYNC)
}

/// Quantos pacotes TS inteiros há a partir da sincronia.
pub fn ts_packet_count(bytes: &[u8]) -> usize {
    let Some(offset) = ts_sync_offset(bytes) else {
        return 0;
    };
    bytes.len().saturating_sub(offset) / TS_PACKET
}

/// Os pacotes TS a partir da sincronia (cada um com 188 bytes).
pub fn split_ts_packets(bytes: &[u8]) -> Vec<&[u8]> {
    let Some(offset) = ts_sync_offset(bytes) else {
        return Vec::new();
    };
    let body = &bytes[offset..];
    (0..body.len() / TS_PACKET)
        .map(|index| &body[index * TS_PACKET..(index + 1) * TS_PACKET])
        .collect()
}

/// Uma amostra de vídeo H.264 com o seu tempo no relógio do vídeo.
#[derive(Clone, Debug, PartialEq)]
pub struct VideoSample {
    /// Onde a amostra aparece, em milissegundos a partir de `start_ms`.
    pub pts_ms: u32,
    /// A amostra (unidades Annex B do PES).
    pub bytes: Vec<u8>,
}

/// As amostras H.264 de um segmento TS, com o tempo em ms: a âncora é o
/// menor PTS do segmento (som ou vídeo) valendo `start_ms`.
pub fn video_samples(segment: &[u8], start_ms: u32) -> Vec<VideoSample> {
    samples_of(&crate::ts::demux(segment), start_ms)
}

/// As amostras H.264 de um segmento JÁ demuxado, com o tempo em ms: a
/// âncora é o menor PTS do segmento (som ou vídeo) valendo `start_ms`.
pub fn samples_of(demuxed: &crate::ts::Demuxed, start_ms: u32) -> Vec<VideoSample> {
    let ancora = demuxed
        .first_audio_pts()
        .into_iter()
        .chain(demuxed.first_video_pts())
        .min()
        .unwrap_or(0);
    demuxed
        .video
        .iter()
        .map(|pes| VideoSample {
            pts_ms: pes.pts.map_or(start_ms, |pts| {
                let delta = pts as i64 - ancora as i64;
                (start_ms as i64 + delta * 1000 / crate::ts::TS_CLOCK as i64).max(0) as u32
            }),
            bytes: pes.data.clone(),
        })
        .collect()
}

/// O som de um segmento TS como fluxo ADTS: é o que o
/// [`decode`](crate::decode::decode) do motor toca
/// ([`Container::Adts`](crate::decode::Container::Adts)).
pub fn audio_adts(segment: &[u8]) -> Vec<u8> {
    crate::ts::demux(segment)
        .audio
        .into_iter()
        .flat_map(|pes| pes.data)
        .collect()
}

/// O MPD de vídeo: recusa `ContentProtection` (DRM) ANTES de devolver
/// qualquer URL — nada é buscado além do próprio MPD.
pub fn parse_video_mpd(xml: &str) -> Result<DashManifest, VideoError> {
    if xml.to_ascii_lowercase().contains("contentprotection") {
        return Err(VideoError::Protected);
    }
    DashManifest::parse(xml).map_err(|error| match error {
        crate::dash::DashError::Protected => VideoError::Protected,
        crate::dash::DashError::Malformed(reason) => VideoError::Malformed(reason),
    })
}

/// As URLs dos segmentos do MPD de vídeo, na ordem (parse + lista, sem
/// nenhuma busca).
pub fn video_segment_urls(xml: &str) -> Result<Vec<String>, VideoError> {
    parse_video_mpd(xml).map(|manifest| manifest.segment_urls())
}

/// O init do vídeo: primeiro o parse (a recusa DRM sai antes de qualquer
/// busca), depois a única busca — a do init.
pub fn load_video_init(mpd_xml: &str, fetch: &Arc<dyn Fetch>) -> Result<Vec<u8>, VideoError> {
    let manifest = parse_video_mpd(mpd_xml)?;
    fetch
        .get_bytes(&manifest.init_url)
        .map_err(|_| VideoError::Malformed("o init do vídeo não pôde ser baixado".to_string()))
}

/// O relógio A/V: o som do vídeo é o relógio — a apresentação do quadro
/// nunca passa do áudio (o vídeo nunca lidera).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AvClock {
    /// Onde o áudio ouvido está, em segundos.
    pub audio_secs: f64,
    /// Onde o quadro decodificado está, em segundos.
    pub video_secs: f64,
}

impl AvClock {
    /// Quando mostrar o quadro: o menor dos dois (nunca abaixo de zero).
    pub fn presentation_secs(&self) -> f64 {
        self.audio_secs.min(self.video_secs).max(0.0)
    }

    /// O vídeo passou do áudio (o quadro espera, nunca o contrário).
    pub fn video_leads(&self) -> bool {
        self.video_secs > self.audio_secs
    }

    /// A apresentação segue o áudio.
    pub fn follows_audio(&self) -> bool {
        self.presentation_secs() <= self.audio_secs
    }
}

/// O atraso que reabre o segmento onde o som está: além dele para frente
/// ou para trás, o aberto não serve mais (seek ou fim de segmento).
pub const BEHIND_MS: u32 = 1_500;
/// Sem nada pintar a vista por este tempo, a decodificação para: a vista
/// fechou (ou a janela sumiu) e o quadro não faz falta a ninguém.
pub const HIDDEN_AFTER_MS: u64 = 400;

/// Dos quadros na espera (os tempos em ms, os mais velhos primeiro),
/// quantos já venceram no `clock_ms` do som: o último vence e mostra, os
/// anteriores são os atrasados que caem. Tradução direta do `due` da
/// referência (`video_player.rs` — nunca copiada).
pub fn due(times: impl IntoIterator<Item = u32>, clock_ms: u32) -> usize {
    times
        .into_iter()
        .take_while(|time| *time <= clock_ms)
        .count()
}

/// Se o quadro em `at_ms` (que dura `frame_ms`) chega atrasado: o som já
/// o passou e há mais quadros na espera — cai sem mostrar. Sem mais na
/// espera, mostra mesmo atrasado (a tela não pisca).
pub fn late(at_ms: u32, frame_ms: u32, clock_ms: u32, queued: bool) -> bool {
    at_ms.saturating_add(frame_ms) < clock_ms && queued
}

/// Se o segmento aberto não serve mais: o som saiu dele além da folga
/// ([`BEHIND_MS`]) — reabre onde o som está, em vez de decodificar à toa.
pub fn stale(first_ms: u32, end_ms: u32, clock_ms: u32) -> bool {
    clock_ms > end_ms.saturating_add(BEHIND_MS) || clock_ms.saturating_add(BEHIND_MS) < first_ms
}

/// Se o que mostra ficou no futuro além da folga: seek para trás — limpa
/// o que mostra, para o quadro devido entrar.
pub fn seek_back(shown_ms: Option<u32>, clock_ms: u32) -> bool {
    shown_ms.is_some_and(|shown| shown > clock_ms.saturating_add(BEHIND_MS))
}

/// O seletor do quadro: consome os vencidos no relógio do som e devolve o
/// último (o devido); os anteriores caem como atrasados. Sem nada vencido
/// e sem nada à mostra, o primeiro vale como espera — a tela não abre
/// vazia.
#[derive(Debug, Default)]
pub struct FramePicker {
    shown_ms: Option<u32>,
}

impl FramePicker {
    /// O quadro devido no `clock_ms`, tirando os vencidos de `times` (os
    /// mais velhos primeiro). `None` segura o que já mostra.
    pub fn pick(&mut self, times: &mut VecDeque<u32>, clock_ms: u32) -> Option<u32> {
        let count = due(times.iter().copied(), clock_ms);
        let take = if count == 0 && self.shown_ms.is_none() {
            usize::from(!times.is_empty())
        } else {
            count
        };
        let mut latest = None;
        for _ in 0..take {
            latest = times.pop_front();
        }
        if let Some(at_ms) = latest {
            self.shown_ms = Some(at_ms);
        }
        latest
    }

    /// O relógio andou: seek para trás limpa o que mostra.
    pub fn note_clock(&mut self, clock_ms: u32) {
        if seek_back(self.shown_ms, clock_ms) {
            self.shown_ms = None;
        }
    }
}

/// A vista do vídeo: anota cada pintura; sem pintura por mais de
/// [`HIDDEN_AFTER_MS`], a decodificação para (a vista fechou). Quem
/// decodifica consulta [`ViewGate::should_decode`] antes de abrir ou
/// adiantar qualquer segmento.
#[derive(Debug, Default)]
pub struct ViewGate {
    last_painted_ms: Option<u64>,
}

impl ViewGate {
    /// A vista pintou agora: a decodificação pode correr.
    pub fn painted(&mut self, now_ms: u64) {
        self.last_painted_ms = Some(now_ms);
    }

    /// Se há quem veja o quadro: só decodifica com pintura recente.
    pub fn should_decode(&self, now_ms: u64) -> bool {
        self.last_painted_ms
            .is_some_and(|last| now_ms.saturating_sub(last) <= HIDDEN_AFTER_MS)
    }
}

/// Um quadro decodificado com o seu tempo no relógio do áudio: os
/// milissegundos desde o começo do clipe. É o que a página pinta.
#[derive(Clone, Debug, PartialEq)]
pub struct TimedFrame {
    /// Onde o quadro aparece, em milissegundos desde o começo do clipe.
    pub pts_ms: u32,
    /// O quadro decodificado (RGB, 3 bytes por pixel).
    pub frame: Frame,
}

/// A hora atual em milissegundos: a época que a página e a carga usam
/// na [`VideoGate`].
pub fn now_ms() -> u64 {
    u64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duracao| duracao.as_millis())
            .unwrap_or(0),
    )
    .unwrap_or(u64::MAX)
}

/// A guarda partilhada da vista: a página carimba cada pintura e a carga
/// só decodifica com pintura recente — sem vista, só o som decodifica.
#[derive(Debug, Default)]
pub struct VideoGate {
    inner: Mutex<ViewGate>,
}

impl VideoGate {
    /// A guarda aberta: a carga nova decodifica até a página pintar (ou
    /// não — sem pintura, ela fecha sozinha em [`HIDDEN_AFTER_MS`]).
    pub fn primed() -> Self {
        let gate = Self::default();
        gate.painted();
        gate
    }

    /// A vista está viva e drenando: a decodificação pode correr. A
    /// página carimba a cada batida da bomba (esteja ou não mostrando
    /// quadro novo) — sem carimbo, a guarda fecha sozinha.
    pub fn painted(&self) {
        self.inner
            .lock()
            .expect("vista envenenada")
            .painted(now_ms());
    }

    /// Se há quem veja o quadro: só decodifica com pintura recente.
    pub fn should_decode(&self) -> bool {
        self.inner
            .lock()
            .expect("vista envenenada")
            .should_decode(now_ms())
    }
}

/// Quantos quadros a carga segura no máximo esperando a página: o
/// bastante para o descompasso carga/pintura, sem estourar a RAM.
pub(crate) const FRAME_QUEUE: usize = 8;
/// Quanto a carga cochila com o canal cheio antes de tentar de novo:
/// vista aberta e página drenando passam direto; vista fechada ou carga
/// cancelada saem no próximo giro.
const FRAME_RETRY_WAIT: Duration = Duration::from_millis(5);

/// O coletor do vídeo de uma carga HLS: para onde vão os quadros e quem
/// diz se há vista. O motor o cria por carga e a página lê o receptor.
#[derive(Clone)]
pub(crate) struct VideoSink {
    pub(crate) sender: std::sync::mpsc::SyncSender<TimedFrame>,
    pub(crate) gate: Arc<VideoGate>,
}

/// O canal de quadros de uma carga HLS: o coletor (carga) e o receptor
/// (página). A guarda nasce aberta: a carga nova decodifica até a
/// página pintar (ou não).
pub(crate) fn video_channel() -> (VideoSink, std::sync::mpsc::Receiver<TimedFrame>) {
    let (sender, rx) = std::sync::mpsc::sync_channel(FRAME_QUEUE);
    (
        VideoSink {
            sender,
            gate: Arc::new(VideoGate::primed()),
        },
        rx,
    )
}

/// Erro da carga HLS. Nunca carrega URL nem bytes: só a razão — e a
/// busca carrega a classe ([`FetchError`]), para o retentar do motor.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub(crate) enum HlsError {
    /// O manifesto declara proteção (DRM): recusado antes de qualquer segmento.
    #[error("manifesto de vídeo protegido (DRM)")]
    Protected,
    /// Manifesto malformado ou sem o que a reprodução precisa.
    #[error("{0}")]
    Malformed(String),
    /// A busca falhou: a classe (transitória, expirado…) viaja junto.
    #[error("{0}")]
    Fetch(#[from] FetchError),
}

/// O decodificador de um segmento: alimenta as amostras em série e
/// devolve o quadro pronto (ou nada, quando precisa de mais dados).
/// O objeto é local ao segmento — nunca atravessa threads.
pub(crate) trait SegmentDecode {
    /// Decodifica a amostra; `None` quando consumiu e precisa de mais.
    fn decode(&mut self, bytes: &[u8]) -> Option<Frame>;
}

/// O decodificador de verdade: abre a OpenH264 (se há) e alimenta as
/// amostras em série — o objeto junta as referências dos P-frames dentro
/// do segmento (todo HLS abre o segmento com IDR). Sem a biblioteca, só
/// o som decodifica e a página mostra a capa.
pub(crate) struct H264Decode {
    inner: Option<crate::h264::Decoder>,
}

impl H264Decode {
    /// Abre a OpenH264; sem ela, o `decode` só devolve `None`.
    pub(crate) fn load() -> Self {
        Self {
            inner: crate::h264::Decoder::load(),
        }
    }
}

impl SegmentDecode for H264Decode {
    fn decode(&mut self, bytes: &[u8]) -> Option<Frame> {
        self.inner.as_mut()?.decode(bytes).ok().flatten()
    }
}

/// A fábrica do decodificador de um segmento: um por segmento, criado e
/// usado na thread da carga (o objeto nunca atravessa threads, então a
/// fábrica pode ser partilhada).
pub(crate) type DecodeFactory = Arc<dyn Fn() -> Box<dyn SegmentDecode> + Send + Sync>;

/// O leitor HLS: mestre → variante ([`VideoQuality::max_height`]) →
/// mídia → segmentos TS, puxados sob demanda pelo `decode` (o som sai
/// cedo, como no DASH progressivo). A recusa DRM sai antes de qualquer
/// segmento (mestre com `EXT-X-SESSION-KEY`, mídia com `EXT-X-KEY`). O
/// som de cada segmento sai como ADTS; as amostras de vídeo passam no
/// decodificador da fábrica e os quadros viajam pelo coletor da carga,
/// no ritmo da vista (sem vista, só o som). `from_ms` pula os segmentos
/// inteiros antes dele (o seek carrega daqui) e cala os quadros antes
/// dele. A classe da busca viaja no `slot`, como no DASH — o retentar
/// do motor vale igual.
pub(crate) struct HlsReader {
    fetch: Arc<dyn Fetch>,
    segments: Vec<HlsSegment>,
    index: usize,
    from_ms: u32,
    audio_start_ms: u32,
    audio: VecDeque<u8>,
    shared: Arc<LoadShared>,
    slot: Arc<Mutex<Option<FetchError>>>,
    factory: DecodeFactory,
}

/// Abre o fluxo HLS: resolve mestre e mídia (duas buscas, com a recusa
/// DRM antes de qualquer segmento) e devolve o leitor no segmento do
/// `from_ms`, com a variante escolhida pelo ajuste.
#[allow(clippy::too_many_arguments)]
pub(crate) fn open_hls_stream(
    fetch: &Arc<dyn Fetch>,
    master_url: &str,
    quality: VideoQuality,
    shared: &Arc<LoadShared>,
    slot: &Arc<Mutex<Option<FetchError>>>,
    from_ms: u32,
    factory: DecodeFactory,
) -> Result<(HlsReader, Variant), HlsError> {
    let master = timed_get(fetch, master_url, shared)?;
    let master_text =
        String::from_utf8(master).map_err(|_| HlsError::Malformed("mestre HLS ilegível".into()))?;
    let variants = parse_master(&master_text, master_url).map_err(|error| match error {
        VideoError::Protected => HlsError::Protected,
        VideoError::Malformed(reason) => HlsError::Malformed(reason),
    })?;
    let variant = choose(&variants, quality, 0)
        .cloned()
        .ok_or_else(|| HlsError::Malformed("mestre HLS sem variante".into()))?;
    let media = timed_get(fetch, &variant.url, shared)?;
    let media_text =
        String::from_utf8(media).map_err(|_| HlsError::Malformed("mídia HLS ilegível".into()))?;
    let playlist = parse_media(&media_text, &variant.url).map_err(|error| match error {
        VideoError::Protected => HlsError::Protected,
        VideoError::Malformed(reason) => HlsError::Malformed(reason),
    })?;
    let index = playlist
        .segments
        .iter()
        .position(|segment| segment.start_ms.saturating_add(segment.duration_ms) > from_ms)
        .ok_or_else(|| HlsError::Malformed("seek além do fim do vídeo".into()))?;
    let reader = HlsReader {
        fetch: Arc::clone(fetch),
        audio_start_ms: playlist.segments[index].start_ms,
        segments: playlist.segments,
        index,
        from_ms,
        audio: VecDeque::new(),
        shared: Arc::clone(shared),
        slot: Arc::clone(slot),
        factory,
    };
    Ok((reader, variant))
}

impl HlsReader {
    /// Onde o som começa, em milissegundos (o seek carrega daqui).
    pub(crate) fn audio_start_ms(&self) -> u32 {
        self.audio_start_ms
    }

    /// Uma busca contabilizada no medidor (bytes + tempo), como as do DASH.
    fn timed_get(&self, url: &str) -> Result<Vec<u8>, FetchError> {
        let comeco = Instant::now();
        let bytes = self.fetch.get_bytes(url)?;
        self.shared.record_fetch(bytes.len(), comeco.elapsed());
        Ok(bytes)
    }

    /// A falha de busca: a classe no `slot` e um erro de leitura (como o
    /// leitor de `Range` faz) — o `feed` classifica pelo `slot`.
    fn fail(&self, error: FetchError) -> std::io::Error {
        if let Ok(mut slot) = self.slot.lock() {
            *slot = Some(error);
        }
        std::io::Error::new(
            std::io::ErrorKind::ConnectionAborted,
            "a busca do segmento falhou",
        )
    }

    /// O cancelamento vira erro de leitura: o `feed` morre e o `fail_load`
    /// ignora (a carga cancelada não relata).
    fn cancelled() -> std::io::Error {
        std::io::Error::new(std::io::ErrorKind::ConnectionAborted, "carga cancelada")
    }

    /// Puxa o próximo segmento: busca e demuxa, com o som no tampão NA
    /// HORA (antes de qualquer decode de vídeo) e as amostras de vídeo
    /// devolvidas para o laço. `Ok(None)` é fim.
    fn puxa_segmento(&mut self) -> std::io::Result<Option<Vec<VideoSample>>> {
        let Some(segment) = self.segments.get(self.index) else {
            return Ok(None);
        };
        self.index += 1;
        if self.shared.is_cancelled() {
            return Err(Self::cancelled());
        }
        let bytes = self
            .timed_get(&segment.url)
            .map_err(|error| self.fail(error))?;
        let demuxed = crate::ts::demux(&bytes);
        let amostras = samples_of(&demuxed, segment.start_ms);
        // O som sai antes do vídeo do mesmo segmento: o tampão estende
        // aqui, sem esperar os 100+ decodes do laço.
        self.audio
            .extend(demuxed.audio.into_iter().flat_map(|pes| pes.data));
        Ok(Some(amostras))
    }

    /// Puxa o próximo segmento: o som vai para o tampão e o vídeo passa
    /// no decodificador do segmento, com os quadros no coletor. `Ok(false)`
    /// é fim; sem coletor ou sem vista, só o som.
    fn load_next(&mut self) -> std::io::Result<bool> {
        let Some(amostras) = self.puxa_segmento()? else {
            return Ok(false);
        };
        if let Some(ref coletor) = self.shared.video_target() {
            let mut decoder = (self.factory)();
            for sample in &amostras {
                if self.shared.is_cancelled() {
                    return Err(Self::cancelled());
                }
                if !coletor.gate.should_decode() {
                    break; // a vista fechou: o resto do vídeo deste segmento cai
                }
                // O descarte do seek é no ENVIO, não no decode: pular o
                // decode quebraria as referências dos P-frames seguintes.
                let quadro = decoder.decode(&sample.bytes);
                if sample.pts_ms < self.from_ms {
                    continue;
                }
                if let Some(quadro) = quadro {
                    self.send_frame(
                        coletor,
                        TimedFrame {
                            pts_ms: sample.pts_ms,
                            frame: quadro,
                        },
                    )?;
                }
            }
        }
        Ok(true)
    }

    /// Entrega um quadro no coletor, no ritmo da página: com vista, cochila
    /// com o canal cheio e tenta de novo; sem vista ou com a carga
    /// cancelada, o quadro cai.
    fn send_frame(&self, coletor: &VideoSink, quadro: TimedFrame) -> std::io::Result<()> {
        let mut pendente = Some(quadro);
        while let Some(atual) = pendente.take() {
            if self.shared.is_cancelled() {
                return Err(Self::cancelled());
            }
            if !coletor.gate.should_decode() {
                return Ok(());
            }
            match coletor.sender.try_send(atual) {
                Ok(()) => return Ok(()),
                Err(std::sync::mpsc::TrySendError::Full(devolvido)) => {
                    pendente = Some(devolvido);
                    std::thread::sleep(FRAME_RETRY_WAIT);
                }
                Err(std::sync::mpsc::TrySendError::Disconnected(_)) => return Ok(()),
            }
        }
        Ok(())
    }
}

impl std::io::Read for HlsReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        while self.audio.is_empty() {
            if !self.load_next()? {
                return Ok(0);
            }
        }
        let take = buf.len().min(self.audio.len());
        for (slot, byte) in buf[..take].iter_mut().zip(self.audio.drain(..take)) {
            *slot = byte;
        }
        Ok(take)
    }
}

impl std::io::Seek for HlsReader {
    fn seek(&mut self, _pos: std::io::SeekFrom) -> std::io::Result<u64> {
        // O HLS lê para a frente (o ADTS do motor não volta): o seek do
        // clipe reabre o fluxo no alvo, como o DASH progressivo.
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "o HLS lê para a frente",
        ))
    }
}

/// Uma busca contabilizada no medidor (bytes + tempo), como as do DASH.
fn timed_get(fetch: &Arc<dyn Fetch>, url: &str, shared: &LoadShared) -> Result<Vec<u8>, HlsError> {
    let comeco = Instant::now();
    let bytes = fetch.get_bytes(url)?;
    shared.record_fetch(bytes.len(), comeco.elapsed());
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::source::{Fetch, FetchError};

    /// O MPD de vídeo com `ContentProtection` (Widevine): DRM.
    fn protected_mpd() -> String {
        r#"<MPD mediaPresentationDuration="PT10S"><Period><AdaptationSet>
<ContentProtection schemeIdUri="urn:uuid:edef8ba9-79d6-4ace-a3c8-27dcd51d21ed"/>
<Representation id="video" codecs="avc1.640028" bandwidth="5000000" width="1920" height="1080">
<SegmentTemplate initialization="https://video.test/init.mp4" media="https://video.test/$Number$.m4s" startNumber="1" timescale="90000">
<SegmentTimeline><S t="0" d="180000" r="4"/></SegmentTimeline>
</SegmentTemplate></Representation></AdaptationSet></Period></MPD>"#
            .to_string()
    }

    /// O MPD de vídeo limpo: 5 segmentos de 2 s na timescale 90000.
    fn clean_mpd() -> String {
        r#"<MPD mediaPresentationDuration="PT10S"><Period><AdaptationSet>
<Representation id="video" codecs="avc1.640028" bandwidth="5000000" width="1920" height="1080">
<SegmentTemplate initialization="https://video.test/init.mp4" media="https://video.test/$Number$.m4s" startNumber="1" timescale="90000">
<SegmentTimeline><S t="0" d="180000" r="4"/></SegmentTimeline>
</SegmentTemplate></Representation></AdaptationSet></Period></MPD>"#
            .to_string()
    }

    /// A busca que conta chamadas (nada de rede: os bytes vêm da memória).
    struct CountingFetch {
        calls: AtomicUsize,
        init: Vec<u8>,
    }

    impl Fetch for CountingFetch {
        fn get_bytes(&self, _url: &str) -> Result<Vec<u8>, FetchError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(self.init.clone())
        }
    }

    #[test]
    fn protected_video_refused_before_download() {
        let counting = Arc::new(CountingFetch {
            calls: AtomicUsize::new(0),
            init: vec![0u8; 8],
        });
        let fetch: Arc<dyn Fetch> = counting.clone();

        // DASH com ContentProtection: recusa tipada, sem nenhuma busca.
        let error = load_video_init(&protected_mpd(), &fetch).expect_err("DRM recusa");
        assert_eq!(error, VideoError::Protected);
        assert_eq!(
            counting.calls.load(Ordering::SeqCst),
            0,
            "protegido não baixa nem o init"
        );
        let text = format!("{error} {error:?}");
        assert!(!text.contains("video.test"), "URL nunca vaza: {text}");

        // HLS com EXT-X-KEY criptografado: protegido também.
        let media = "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"https://key.test/k\"\n#EXTINF:6.0,\nseg0.ts\n";
        let error = parse_media(media, "https://video.test/list.m3u8")
            .expect_err("HLS criptografado recusa");
        assert_eq!(error, VideoError::Protected);

        // HLS com fragmentos fMP4 (EXT-X-MAP): sem suporte, recusa limpa.
        let media = "#EXTM3U\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:6.0,\nseg0.ts\n";
        let error = parse_media(media, "https://video.test/list.m3u8")
            .expect_err("fMP4 recusa sem decodificar");
        assert!(matches!(error, VideoError::Malformed(_)));

        // O limpo passa e baixa só o init (1 chamada).
        let init = load_video_init(&clean_mpd(), &fetch).expect("manifesto limpo");
        assert_eq!(init, vec![0u8; 8]);
        assert_eq!(counting.calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn video_clock_follows_audio() {
        // A linha do tempo cortada: o vídeo marca 12 s, o áudio só 10 s.
        let clock = AvClock {
            audio_secs: 10.0,
            video_secs: 12.0,
        };
        assert_eq!(
            clock.presentation_secs(),
            10.0,
            "o vídeo nunca passa do áudio"
        );
        assert!(clock.video_leads(), "12 s de vídeo lideram 10 s de áudio");

        // Em dia: apresentação é o próprio vídeo, sem liderar.
        let clock = AvClock {
            audio_secs: 10.0,
            video_secs: 9.5,
        };
        assert_eq!(clock.presentation_secs(), 9.5);
        assert!(!clock.video_leads());
        assert!(clock.follows_audio());
    }

    #[test]
    fn master_lists_variants_and_chooses_by_window() {
        let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360\nlow.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=5000000,RESOLUTION=1920x1080\nhigh.m3u8\n";
        assert!(is_master(master));
        let variants =
            parse_master(master, "https://video.test/master.m3u8").expect("mestre limpo");
        assert_eq!(variants.len(), 2);
        assert_eq!(variants[0].url, "https://video.test/low.m3u8");
        assert_eq!((variants[1].width, variants[1].height), (1920, 1080));
        // Auto com janela 720: a menor que ainda cobre.
        let picked = choose(&variants, VideoQuality::Auto, 720).expect("há variante");
        assert_eq!(picked.height, 1080);
        // Trava em 360: a baixa.
        let picked = choose(&variants, VideoQuality::P360, 0).expect("há variante");
        assert_eq!(picked.height, 360);
        // Mídia não é mestre.
        assert!(!is_master("#EXTM3U\n#EXTINF:6.0,\nseg0.ts\n"));
    }

    #[test]
    fn hls_session_key_refused() {
        // Uma chave de sessão cobre TODAS as variantes: recusar o mestre
        // inteiro antes de devolver qualquer URL assinada.
        let master = "#EXTM3U\n#EXT-X-SESSION-KEY:METHOD=AES-128,URI=\"https://key.test/session\"\n#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360\nlow.m3u8?token=segredo\n";
        let error = parse_master(master, "https://video.test/master.m3u8")
            .expect_err("chave de sessão é protegida");
        assert_eq!(error, VideoError::Protected);
        let text = format!("{error} {error:?}");
        assert!(!text.contains("key.test"), "{text}");
        assert!(!text.contains("segredo"), "{text}");
    }

    #[test]
    fn hls_debug_redacts_signed_urls() {
        let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360\nlow.m3u8?token=segredo-variante\n";
        let variants = parse_master(master, "https://video.test/master.m3u8").expect("mestre");
        let media = "#EXTM3U\n#EXTINF:6.0,\nseg0.ts?token=segredo-segmento\n";
        let playlist = parse_media(media, "https://video.test/list.m3u8").expect("mídia");
        let debug = format!("{variants:?} {playlist:?}");
        assert!(!debug.contains("segredo-variante"), "{debug}");
        assert!(!debug.contains("segredo-segmento"), "{debug}");
        assert!(!debug.contains("video.test"), "{debug}");
        assert!(debug.contains("<stream url>"), "{debug}");
    }

    #[test]
    fn media_lists_segments_and_seeks_by_time() {
        let media = "#EXTM3U\n#EXTINF:6.0,\nseg0.ts\n#EXTINF:6.0,\nseg1.ts\n#EXT-X-KEY:METHOD=NONE\n#EXTINF:4.0,\nseg2.ts\n";
        let playlist = parse_media(media, "https://video.test/list.m3u8").expect("mídia");
        assert_eq!(playlist.duration_ms(), 16_000);
        assert_eq!(playlist.segments[1].url, "https://video.test/seg1.ts");
        assert_eq!(playlist.segment_at(0), 0);
        assert_eq!(playlist.segment_at(6_000), 1);
        assert_eq!(playlist.segment_at(15_999), 2);
        assert_eq!(playlist.segment_at(99_000), 2);
    }

    #[test]
    fn ts_demux_finds_sync_and_splits_packets() {
        // Lixo + 3 pacotes com sync a cada 188.
        let mut bytes = vec![0xFFu8; 7];
        for _ in 0..3 {
            let mut packet = vec![0u8; TS_PACKET];
            packet[0] = TS_SYNC;
            bytes.extend_from_slice(&packet);
        }
        assert_eq!(ts_sync_offset(&bytes), Some(7));
        assert_eq!(ts_packet_count(&bytes), 3);
        assert_eq!(split_ts_packets(&bytes).len(), 3);
        // Sem sync: nada.
        assert_eq!(ts_sync_offset(&[0u8; 400]), None);
        assert_eq!(ts_packet_count(&[0u8; 400]), 0);
    }

    #[test]
    fn dash_video_lists_init_and_segments() {
        let manifest = parse_video_mpd(&clean_mpd()).expect("MPD de vídeo");
        assert_eq!(manifest.init_url, "https://video.test/init.mp4");
        assert_eq!(manifest.segment_urls().len(), 5);
        assert_eq!(
            video_segment_urls(&clean_mpd()).expect("URLs"),
            manifest.segment_urls()
        );
    }

    #[test]
    fn ts_fixture_demux_counts_samples_with_rising_pts() {
        // Seis quadros a 25 fps a partir de 10 s (90000 * 10 em 90 kHz).
        let bytes = crate::ts::fixture::segment(900_000, 6);
        let demuxed = crate::ts::demux(&bytes);
        assert_eq!(demuxed.video.len(), 6, "um PES por quadro H.264");
        assert_eq!(demuxed.audio.len(), 6, "um PES por quadro de som");
        let pts: Vec<u64> = demuxed
            .video
            .iter()
            .map(|pes| pes.pts.expect("quadro sem tempo"))
            .collect();
        assert!(
            pts.windows(2).all(|par| par[1] > par[0]),
            "PTS sempre sobe: {pts:?}"
        );
        assert_eq!(demuxed.frame_rate(), Some(25.0));
        // As amostras do vídeo carregam o tempo em ms a partir do início.
        let samples = super::video_samples(&bytes, 0);
        assert_eq!(samples.len(), 6);
        assert_eq!(samples[0].pts_ms, 0);
        assert!(samples.windows(2).all(|par| par[1].pts_ms > par[0].pts_ms));
        assert_eq!(samples[1].pts_ms - samples[0].pts_ms, 40);
    }

    #[test]
    fn ts_fixture_audio_plays_through_engine_decoder() {
        use std::io::Cursor;

        use crate::decode::{Container, decode};

        // O som do segmento sai como ADTS e toca no `decode` do motor.
        let bytes = crate::ts::fixture::playable_segment(0, 4);
        let adts = super::audio_adts(&bytes);
        assert!(!adts.is_empty(), "sem ADTS não há som");
        let mut stream = decode(Cursor::new(adts), Container::Adts).expect("ADTS do demux");
        let params = stream.params();
        assert_eq!(params.sample_rate, 44_100);
        assert_eq!(params.channels, 2);
        let pcm = stream.next_pcm().expect("decodifica").expect("tem áudio");
        assert!(!pcm.bytes.is_empty(), "silêncio também é PCM");
    }

    #[test]
    fn ts_protected_media_refused_before_demux() {
        // Criptografada recusa no manifesto: o demux nunca vê os bytes.
        let media = "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"https://key.test/k\"\n#EXTINF:4.0,\nseg0.ts\n";
        let error = parse_media(media, "https://video.test/list.m3u8").expect_err("DRM recusa");
        assert_eq!(error, VideoError::Protected);
    }

    #[test]
    fn quadro_devido_sai_do_relogio_injetado() {
        // Quadros de 40 ms a partir de 1000 ms (o passo da referência).
        let quadros = [1000u32, 1040, 1080, 1120];
        assert_eq!(super::due(quadros, 990), 0, "antes do primeiro, nada vence");
        assert_eq!(super::due(quadros, 1000), 1);
        // O som está em 1090: 1000 e 1040 são atrasados, 1080 mostra.
        assert_eq!(super::due(quadros, 1090), 3);
        assert_eq!(super::due(quadros, 5000), 4);
        assert_eq!(super::due([], 5000), 0);
    }

    #[test]
    fn seletor_mostra_o_devido_e_descarta_os_atrasados() {
        use std::collections::VecDeque;

        // 13 quadros a 25 fps a partir de 0 ms; o som está em 500 ms.
        let mut espera: VecDeque<u32> = (0..13).map(|quadro| quadro * 40).collect();
        let mut seletor = super::FramePicker::default();
        assert_eq!(seletor.pick(&mut espera, 500), Some(480));
        assert!(espera.is_empty(), "os atrasados caem: {espera:?}");

        // Sem nada vencido e sem nada à mostra, o primeiro vale de espera.
        let mut espera: VecDeque<u32> = [1000, 1040].into();
        let mut seletor = super::FramePicker::default();
        assert_eq!(seletor.pick(&mut espera, 990), Some(1000));
        // Já mostrando e sem nada novo vencido: segura o atual.
        assert_eq!(seletor.pick(&mut espera, 1000), None);
        assert_eq!(espera, [1040]);
    }

    #[test]
    fn atrasado_segmento_velho_e_seek_limpam_o_que_mostra() {
        // O quadro dura 40 ms: em 1050 com mais na espera, o de 1000 cai.
        assert!(super::late(1000, 40, 1050, true));
        // Sem mais na espera, mostra mesmo atrasado (não pisca).
        assert!(!super::late(1000, 40, 1050, false));
        // No prazo, mostra.
        assert!(!super::late(1000, 40, 1020, true));

        // O som saiu do segmento além da folga: reabre onde ele está.
        assert!(!super::stale(0, 1000, 500));
        assert!(super::stale(0, 1000, 1000 + super::BEHIND_MS + 1));
        assert!(super::stale(2000, 3000, 2000 - super::BEHIND_MS - 1));

        // Seek para trás além da folga limpa o que mostra.
        assert!(super::seek_back(Some(5000), 100));
        assert!(!super::seek_back(Some(500), 490));
        assert!(!super::seek_back(None, 100));
    }

    #[test]
    fn vista_fechada_para_a_decodificacao() {
        let mut vista = super::ViewGate::default();
        // Sem nunca pintar, não decodifica (a vista fechou).
        assert!(!vista.should_decode(10_000));
        vista.painted(10_000);
        assert!(vista.should_decode(10_000));
        assert!(vista.should_decode(10_000 + super::HIDDEN_AFTER_MS));
        // Passou do limite sem pintar: a decodificação para.
        assert!(!vista.should_decode(10_000 + super::HIDDEN_AFTER_MS + 1));
    }

    /// O fetch roteirizado do teste HLS: serve os bytes por URL e conta
    /// as chamadas — a recusa DRM não pode buscar segmentos.
    struct RouteFetch {
        files: std::collections::HashMap<String, Vec<u8>>,
        calls: AtomicUsize,
    }

    impl Fetch for RouteFetch {
        fn get_bytes(&self, url: &str) -> Result<Vec<u8>, FetchError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.files
                .get(url)
                .cloned()
                .ok_or_else(|| FetchError::Permanent("HTTP 404".into()))
        }
    }

    /// Um segmento HLS do teste: `frames` quadros de vídeo (25 fps) e som
    /// que cobre o vídeo — 44 ADTS silenciosos (~1 s) por segmento de 1 s.
    fn hls_segment(start_pts: u64, frames: u64) -> Vec<u8> {
        let mut saida = crate::ts::fixture::pat();
        saida.extend(crate::ts::fixture::pmt());
        for quadro in 0..frames {
            let unidade = [0, 0, 0, 1, 0x65, quadro as u8, 0xaa, 0xbb];
            saida.extend(crate::ts::fixture::pes(
                crate::ts::fixture::VIDEO_PID,
                0xe0,
                start_pts + quadro * 3600,
                &unidade,
            ));
        }
        for quadro in 0..44 {
            saida.extend(crate::ts::fixture::pes(
                crate::ts::fixture::AUDIO_PID,
                0xc0,
                start_pts + quadro * 2090,
                &crate::ts::fixture::adts(&crate::ts::fixture::silent_aac()),
            ));
        }
        saida
    }

    /// O decodificador falso do teste HLS: só aceita Annex B com fatia
    /// de vídeo e devolve o quadro no tamanho da variante.
    struct Falso {
        largura: u32,
        altura: u32,
        contador: Arc<AtomicUsize>,
    }

    impl super::SegmentDecode for Falso {
        fn decode(&mut self, bytes: &[u8]) -> Option<crate::h264::Frame> {
            let nals = crate::h264::split_annex_b(bytes);
            assert!(
                nals.iter().any(|nal| nal.is_slice()),
                "a amostra tem que ter fatia de vídeo"
            );
            self.contador.fetch_add(1, Ordering::SeqCst);
            Some(crate::h264::Frame {
                width: self.largura,
                height: self.altura,
                rgb: vec![0x80; self.largura as usize * self.altura as usize * 3],
            })
        }
    }

    /// O fluxo HLS de verdade, de ponta a ponta no motor: mestre →
    /// variante (`VideoQuality::max_height`) → mídia → segmentos; o som
    /// sai como ADTS que o `decode` toca e cada amostra de vídeo vira um
    /// quadro com o tempo no relógio do áudio (nunca à frente dele).
    #[test]
    fn hls_toca_som_e_entrega_quadro() {
        use std::io::{Cursor, Read};

        use crate::decode::{Container, decode};

        let base = "https://video-teste";
        let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360\nlow.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=5000000,RESOLUTION=1280x720\nhigh.m3u8\n";
        let media = "#EXTM3U\n#EXTINF:1.0,\nseg0.ts\n#EXTINF:1.0,\nseg1.ts\n";
        let mut files = std::collections::HashMap::new();
        files.insert(format!("{base}/master.m3u8"), master.as_bytes().to_vec());
        files.insert(format!("{base}/low.m3u8"), media.as_bytes().to_vec());
        files.insert(format!("{base}/high.m3u8"), media.as_bytes().to_vec());
        files.insert(format!("{base}/seg0.ts"), hls_segment(0, 3));
        files.insert(format!("{base}/seg1.ts"), hls_segment(90_000, 3));
        let fetch = Arc::new(RouteFetch {
            files,
            calls: AtomicUsize::new(0),
        });
        let rede: Arc<dyn Fetch> = fetch.clone();

        let shared = Arc::new(crate::source::LoadShared::new(false));
        let (coletor, quadros_rx) = super::video_channel();
        shared.set_video_sink(coletor);
        let slot = Arc::new(std::sync::Mutex::new(None));

        // Trava em 360p: a variante baixa; o falso conta as amostras.
        let decodificados = Arc::new(AtomicUsize::new(0));
        let conta = Arc::clone(&decodificados);
        let factory: super::DecodeFactory = Arc::new(move || {
            Box::new(Falso {
                largura: 640,
                altura: 360,
                contador: Arc::clone(&conta),
            }) as Box<dyn super::SegmentDecode>
        });
        let (mut leitor, variante) = super::open_hls_stream(
            &rede,
            &format!("{base}/master.m3u8"),
            super::VideoQuality::P360,
            &shared,
            &slot,
            0,
            factory,
        )
        .expect("HLS limpo");
        assert_eq!(
            (variante.width, variante.height),
            (640, 360),
            "a trava de 360p escolhe a variante baixa"
        );
        assert_eq!(leitor.audio_start_ms(), 0);

        // O som sai em fluxo, segmento a segmento.
        let mut adts = Vec::new();
        leitor.read_to_end(&mut adts).expect("o fluxo lê até o fim");
        assert_eq!(
            fetch.calls.load(Ordering::SeqCst),
            4,
            "só mestre + mídia + 2 segmentos"
        );

        // O som: o ADTS do demux toca no `decode` do motor.
        assert!(!adts.is_empty(), "sem ADTS não há som");
        let mut fluxo = decode(Cursor::new(adts), Container::Adts).expect("ADTS do HLS");
        let params = fluxo.params();
        assert_eq!(params.sample_rate, 44_100);
        assert_eq!(params.channels, 2);
        let mut pcm_bytes = 0usize;
        while let Some(pedaco) = fluxo.next_pcm().expect("decodifica o som") {
            pcm_bytes += pedaco.bytes.len();
        }
        assert!(pcm_bytes > 0, "silêncio também é PCM");
        let audio_secs =
            pcm_bytes as f64 / params.frame_size() as f64 / f64::from(params.sample_rate);

        // Os quadros: um por amostra, com a altura da variante e o vídeo
        // nunca à frente do áudio.
        let quadros: Vec<super::TimedFrame> = quadros_rx.try_iter().collect();
        assert_eq!(quadros.len(), 6, "3 amostras por segmento");
        assert_eq!(decodificados.load(Ordering::SeqCst), 6);
        let tempos: Vec<u32> = quadros.iter().map(|quadro| quadro.pts_ms).collect();
        assert_eq!(tempos, vec![0, 40, 80, 1000, 1040, 1080]);
        for quadro in &quadros {
            assert_eq!(
                (quadro.frame.width, quadro.frame.height),
                (640, 360),
                "o quadro tem a altura da variante"
            );
            let relogio = super::AvClock {
                audio_secs,
                video_secs: f64::from(quadro.pts_ms) / 1000.0,
            };
            assert!(
                relogio.follows_audio(),
                "a apresentação segue o áudio: {relogio:?}"
            );
            assert!(
                !relogio.video_leads(),
                "o vídeo nunca passa do áudio: {relogio:?}"
            );
        }
    }

    /// O som do segmento entra no tampão antes de qualquer decode de
    /// vídeo: o 1.º som nunca espera os 100+ quadros do laço.
    #[test]
    fn hls_som_sai_antes_do_video_do_segmento() {
        use std::io::Read;

        let base = "https://video-teste";
        let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360\nlow.m3u8\n";
        let media = "#EXTM3U\n#EXTINF:1.0,\nseg0.ts\n";
        let mut files = std::collections::HashMap::new();
        files.insert(format!("{base}/master.m3u8"), master.as_bytes().to_vec());
        files.insert(format!("{base}/low.m3u8"), media.as_bytes().to_vec());
        files.insert(format!("{base}/seg0.ts"), hls_segment(0, 4));
        let fetch = Arc::new(RouteFetch {
            files,
            calls: AtomicUsize::new(0),
        });
        let rede: Arc<dyn Fetch> = fetch.clone();

        let shared = Arc::new(crate::source::LoadShared::new(false));
        let (coletor, _rx) = super::video_channel();
        shared.set_video_sink(coletor);
        let slot = Arc::new(std::sync::Mutex::new(None));
        let decodificados = Arc::new(AtomicUsize::new(0));
        let conta = Arc::clone(&decodificados);
        let factory: super::DecodeFactory = Arc::new(move || {
            Box::new(Falso {
                largura: 640,
                altura: 360,
                contador: Arc::clone(&conta),
            }) as Box<dyn super::SegmentDecode>
        });
        let (mut leitor, _) = super::open_hls_stream(
            &rede,
            &format!("{base}/master.m3u8"),
            super::VideoQuality::P360,
            &shared,
            &slot,
            0,
            factory,
        )
        .expect("HLS limpo");

        // O puxo demuxa e estende o áudio sem passar no decodificador.
        let amostras = leitor
            .puxa_segmento()
            .expect("o puxo não falha")
            .expect("há segmento");
        assert!(!amostras.is_empty(), "o segmento tem amostras de vídeo");
        assert!(
            !leitor.audio.is_empty(),
            "o tampão já tem o som do segmento"
        );
        assert_eq!(
            decodificados.load(Ordering::SeqCst),
            0,
            "nenhum decode de vídeo antes do laço"
        );
        // O fluxo de som sai do tampão sem esperar o laço de vídeo.
        let mut primeiro = [0u8; 64];
        let n = leitor.read(&mut primeiro).expect("o som sai");
        assert!(n > 0, "o 1.º som sai do tampão cheio");
    }

    /// O decodificador com referência: o 1.º decode ancora, os seguintes
    /// rendem quadro (como os P-frames sobre o IDR do segmento).
    struct ComReferencia {
        decodificados: Arc<AtomicUsize>,
    }

    impl super::SegmentDecode for ComReferencia {
        fn decode(&mut self, bytes: &[u8]) -> Option<crate::h264::Frame> {
            let nals = crate::h264::split_annex_b(bytes);
            assert!(
                nals.iter().any(|nal| nal.is_slice()),
                "a amostra tem que ter fatia de vídeo"
            );
            let vistos = self.decodificados.fetch_add(1, Ordering::SeqCst);
            if vistos == 0 {
                return None; // sem referência anterior, nada rende
            }
            Some(crate::h264::Frame {
                width: 16,
                height: 16,
                rgb: vec![0x80; 16 * 16 * 3],
            })
        }
    }

    /// Seek no meio do segmento decodifica as referências: as amostras
    /// antes do alvo passam no decodificador (o descarte é no envio) e
    /// chega quadro com `pts >= from_ms`.
    #[test]
    fn hls_seek_decodifica_referencias() {
        use std::io::Read;

        let base = "https://video-teste";
        let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360\nlow.m3u8\n";
        let media = "#EXTM3U\n#EXTINF:1.0,\nseg0.ts\n";
        let mut files = std::collections::HashMap::new();
        files.insert(format!("{base}/master.m3u8"), master.as_bytes().to_vec());
        files.insert(format!("{base}/low.m3u8"), media.as_bytes().to_vec());
        files.insert(format!("{base}/seg0.ts"), hls_segment(0, 3));
        let fetch = Arc::new(RouteFetch {
            files,
            calls: AtomicUsize::new(0),
        });
        let rede: Arc<dyn Fetch> = fetch.clone();

        let shared = Arc::new(crate::source::LoadShared::new(false));
        let (coletor, quadros_rx) = super::video_channel();
        shared.set_video_sink(coletor);
        let slot = Arc::new(std::sync::Mutex::new(None));
        let decodificados = Arc::new(AtomicUsize::new(0));
        let conta = Arc::clone(&decodificados);
        let factory: super::DecodeFactory = Arc::new(move || {
            Box::new(ComReferencia {
                decodificados: Arc::clone(&conta),
            }) as Box<dyn super::SegmentDecode>
        });
        // Seek para 41 ms: as amostras de 0 e 40 ms decodificam (referência)
        // e só a de 80 ms é enviada.
        let (mut leitor, _) = super::open_hls_stream(
            &rede,
            &format!("{base}/master.m3u8"),
            super::VideoQuality::P360,
            &shared,
            &slot,
            41,
            factory,
        )
        .expect("HLS limpo");
        let mut adts = Vec::new();
        leitor.read_to_end(&mut adts).expect("o som sai");
        assert_eq!(
            decodificados.load(Ordering::SeqCst),
            3,
            "todas as amostras passam no decodificador"
        );
        let quadros: Vec<super::TimedFrame> = quadros_rx.try_iter().collect();
        assert!(
            quadros.iter().any(|quadro| quadro.pts_ms >= 41),
            "chega quadro do alvo do seek: {quadros:?}"
        );
        assert!(
            quadros.iter().all(|quadro| quadro.pts_ms >= 41),
            "nada antes do alvo é enviado: {quadros:?}"
        );
    }

    /// Protegido (`EXT-X-KEY`) recusa antes de baixar qualquer segmento.
    #[test]
    fn hls_protegido_recusa_antes_dos_segmentos() {
        let base = "https://video-teste";
        let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360\nlow.m3u8\n";
        let protegida = "#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"https://chave.teste/k\"\n#EXTINF:1.0,\nseg0.ts\n";
        let mut files = std::collections::HashMap::new();
        files.insert(format!("{base}/master.m3u8"), master.as_bytes().to_vec());
        files.insert(format!("{base}/low.m3u8"), protegida.as_bytes().to_vec());
        files.insert(format!("{base}/seg0.ts"), hls_segment(0, 3));
        let fetch = Arc::new(RouteFetch {
            files,
            calls: AtomicUsize::new(0),
        });
        let rede: Arc<dyn Fetch> = fetch.clone();

        let shared = Arc::new(crate::source::LoadShared::new(false));
        let (coletor, _rx) = super::video_channel();
        shared.set_video_sink(coletor);
        let slot = Arc::new(std::sync::Mutex::new(None));
        let conta = Arc::new(AtomicUsize::new(0));
        let factory: super::DecodeFactory = Arc::new(move || {
            Box::new(Falso {
                largura: 640,
                altura: 360,
                contador: Arc::clone(&conta),
            }) as Box<dyn super::SegmentDecode>
        });
        let Err(erro) = super::open_hls_stream(
            &rede,
            &format!("{base}/master.m3u8"),
            super::VideoQuality::P360,
            &shared,
            &slot,
            0,
            factory,
        ) else {
            panic!("DRM recusa");
        };
        assert_eq!(erro, super::HlsError::Protected);
        assert_eq!(
            fetch.calls.load(Ordering::SeqCst),
            2,
            "só mestre + mídia: nenhum segmento baixa"
        );
    }
}
