//! Trilha de vídeo: DASH-vídeo/HLS/TS, demux e relógio A/V.
//!
//! Reescrita a partir do comportamento do TidalFast (`tidal_engine/video.rs`,
//! `hls.rs`, `ts.rs` — nunca copiada): o som do vídeo é o relógio (o quadro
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
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::dash::DashManifest;
use crate::source::Fetch;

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
    let demuxed = crate::ts::demux(segment);
    let ancora = demuxed
        .first_audio_pts()
        .into_iter()
        .chain(demuxed.first_video_pts())
        .min()
        .unwrap_or(0);
    demuxed
        .video
        .into_iter()
        .map(|pes| VideoSample {
            pts_ms: pes.pts.map_or(start_ms, |pts| {
                let delta = pts as i64 - ancora as i64;
                (start_ms as i64 + delta * 1000 / crate::ts::TS_CLOCK as i64).max(0) as u32
            }),
            bytes: pes.data,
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
}
