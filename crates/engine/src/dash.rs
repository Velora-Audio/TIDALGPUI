//! DASH: o MPD, os segmentos e o seek por `tfdt`.
//!
//! Porta o parser de MPD do Talune (mesmo autor): quick-xml com recusa de
//! `ContentProtection` ANTES de qualquer busca — defesa em profundidade,
//! o app já recusa manifestos protegidos na fronteira dele. Onde cada
//! segmento começa na mídia é lido do `tfdt` do fragmento (porta do
//! TidalFast), e a busca dos segmentos é serial pelo [`Fetch`], no ritmo
//! em que a decodificação os puxa.

use std::fmt;
use std::io::{self, Read};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use crate::source::{Fetch, FetchError, LoadShared};

/// Teto de segmentos por manifesto (porta do Talune).
pub const MAX_SEGMENTS: usize = 10_000;

/// Erro do MPD.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DashError {
    /// O manifesto declara proteção (DRM): recusado antes de qualquer
    /// busca de segmento.
    #[error("manifesto DASH protegido (DRM)")]
    Protected,
    /// MPD malformado ou sem o que a reprodução precisa.
    #[error("{0}")]
    Malformed(String),
}

/// Um segmento da linha do tempo, na timescale do MPD.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment {
    pub number: u64,
    pub time: u64,
    pub duration: u64,
}

/// O MPD escolhido: init, template de mídia e linha do tempo.
#[derive(Clone)]
pub struct DashManifest {
    pub init_url: String,
    pub media_url: String,
    pub start_number: u64,
    pub timescale: u64,
    pub timeline: Vec<Segment>,
    pub explicit_urls: Vec<String>,
}

impl fmt::Debug for DashManifest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // As URLs de init e mídia vêm do MPD assinado (token na query):
        // não saem no Debug — só quantas são.
        formatter
            .debug_struct("DashManifest")
            .field("init_url", &"<stream url>")
            .field("media_url", &"<stream url>")
            .field("start_number", &self.start_number)
            .field("timescale", &self.timescale)
            .field("timeline", &self.timeline)
            .field(
                "explicit_urls",
                &format!("[{} urls]", self.explicit_urls.len()),
            )
            .finish()
    }
}

impl DashManifest {
    /// Lê o MPD; `ContentProtection` em qualquer lugar recusa com
    /// [`DashError::Protected`] — nada é buscado além do próprio MPD.
    pub fn parse(xml: &str) -> Result<Self, DashError> {
        let mut reader = Reader::from_str(xml);
        reader.config_mut().trim_text(true);

        let mut bases: Vec<Option<String>> = Vec::new();
        let mut depth: Vec<String> = Vec::new();
        let mut representations: Vec<Representation> = Vec::new();
        let mut current: Option<Representation> = None;
        let mut protected = false;
        let mut presentation_duration = None;

        loop {
            match reader.read_event() {
                Ok(Event::Start(element)) => {
                    let name = local_name(element.name().as_ref());
                    let base = attr(&element, b"BaseURL");
                    let inherited = base.clone().or_else(|| bases.last().cloned().flatten());
                    bases.push(inherited);
                    depth.push(name.clone());
                    match name.as_str() {
                        "MPD" => {
                            presentation_duration = attr(&element, b"mediaPresentationDuration")
                                .and_then(|value| parse_iso_duration(&value));
                        }
                        "Representation" => current = Some(Representation::new(&element)),
                        "SegmentTemplate" => {
                            if let Some(representation) = current.as_mut() {
                                representation.template(&element);
                            }
                        }
                        "SegmentList" => {
                            if let Some(representation) = current.as_mut() {
                                representation.list(&element);
                            }
                        }
                        "SegmentURL" => {
                            if let Some(representation) = current.as_mut() {
                                representation.segment_url(&element);
                            }
                        }
                        "S" => {
                            if let Some(representation) = current.as_mut() {
                                representation.timeline_segment(&element);
                            }
                        }
                        "ContentProtection" => protected = true,
                        _ => {}
                    }
                }
                Ok(Event::Empty(element)) => {
                    let name = local_name(element.name().as_ref());
                    match name.as_str() {
                        "MPD" => {
                            presentation_duration = attr(&element, b"mediaPresentationDuration")
                                .and_then(|value| parse_iso_duration(&value));
                        }
                        "Representation" => {
                            representations.push(Representation::new(&element));
                        }
                        "SegmentTemplate" => {
                            if let Some(representation) = current.as_mut() {
                                representation.template(&element);
                            }
                        }
                        "SegmentList" => {
                            if let Some(representation) = current.as_mut() {
                                representation.list(&element);
                            }
                        }
                        "SegmentURL" => {
                            if let Some(representation) = current.as_mut() {
                                representation.segment_url(&element);
                            }
                        }
                        "S" => {
                            if let Some(representation) = current.as_mut() {
                                representation.timeline_segment(&element);
                            }
                        }
                        "ContentProtection" => protected = true,
                        "BaseURL" => {
                            if let Some(slot) = bases.last_mut() {
                                *slot = attr(&element, b"BaseURL")
                                    .or_else(|| text_base(&mut reader).ok())
                                    .or(slot.take());
                            }
                        }
                        _ => {}
                    }
                }
                Ok(Event::End(_)) => {
                    let name = depth.pop().unwrap_or_default();
                    let base = bases.pop().flatten();
                    if name == "BaseURL"
                        && let Some(slot) = bases.last_mut()
                    {
                        *slot = base.clone().or(slot.take());
                    }
                    if name == "Representation"
                        && let Some(mut representation) = current.take()
                    {
                        representation.base_url = base;
                        representations.push(representation);
                    }
                }
                Ok(Event::Text(text)) => {
                    if depth.last().map(String::as_str) == Some("BaseURL") {
                        let value = text.decode().unwrap_or_default().trim().to_string();
                        if !value.is_empty()
                            && let Some(slot) = bases.last_mut()
                        {
                            *slot = Some(value);
                        }
                    }
                }
                Ok(Event::Eof) => break,
                Err(error) => return Err(DashError::Malformed(format!("MPD inválido: {error}"))),
                _ => {}
            }
        }

        if protected {
            return Err(DashError::Protected);
        }

        let mut representation = representations
            .into_iter()
            .max_by_key(|item| item.priority())
            .ok_or_else(|| DashError::Malformed("MPD sem Representation".to_string()))?;
        if representation.presentation_duration.is_none() {
            representation.presentation_duration = presentation_duration;
        }
        representation.finish()
    }

    /// URLs dos segmentos, na ordem.
    pub fn segment_urls(&self) -> Vec<String> {
        if !self.explicit_urls.is_empty() {
            return self.explicit_urls.clone();
        }
        (0..self.timeline.len())
            .map(|index| self.segment_url(index))
            .collect()
    }

    /// URL do segmento `index` do template.
    fn segment_url(&self, index: usize) -> String {
        let segment = self.timeline[index];
        self.media_url
            .replace("$Number$", &segment.number.to_string())
            .replace("$Time$", &segment.time.to_string())
    }

    /// Começo de cada segmento em segundos.
    pub fn segment_starts_secs(&self) -> Vec<f64> {
        let timescale = self.timescale.max(1) as f64;
        let mut starts = Vec::with_capacity(self.timeline.len());
        let mut time = 0.0;
        for segment in &self.timeline {
            starts.push(time);
            time += segment.duration as f64 / timescale;
        }
        starts
    }

    /// Duração total em segundos, se o MPD disser.
    pub fn total_secs(&self) -> Option<f64> {
        let total: u64 = self.timeline.iter().map(|segment| segment.duration).sum();
        (total > 0).then_some(total as f64 / self.timescale.max(1) as f64)
    }

    /// O segmento que contém `secs`.
    pub fn segment_for_time(&self, secs: f64) -> Option<usize> {
        if !secs.is_finite() || secs < 0.0 {
            return None;
        }
        let timescale = self.timescale.max(1) as f64;
        let mut start = 0.0;
        for (index, segment) in self.timeline.iter().enumerate() {
            let end = start + segment.duration as f64 / timescale;
            if secs < end {
                return Some(index);
            }
            start = end;
        }
        None
    }
}

/// Uma `Representation` do MPD em construção.
#[derive(Clone)]
struct Representation {
    id: Option<String>,
    codecs: Option<String>,
    bandwidth: Option<u64>,
    base_url: Option<String>,
    media: Option<String>,
    initialization: Option<String>,
    start_number: u64,
    timescale: Option<u64>,
    duration: Option<u64>,
    presentation_duration: Option<f64>,
    timeline: Vec<Segment>,
    list_urls: Vec<String>,
    overflow: bool,
}

impl fmt::Debug for Representation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // BaseURL, templates e SegmentURL carregam o token do MPD
        // assinado: saem como placeholders, só com a contagem.
        formatter
            .debug_struct("Representation")
            .field("id", &self.id)
            .field("codecs", &self.codecs)
            .field("bandwidth", &self.bandwidth)
            .field("base_url", &"<base url>")
            .field("media", &"<media template>")
            .field("initialization", &"<init template>")
            .field("start_number", &self.start_number)
            .field("timescale", &self.timescale)
            .field("duration", &self.duration)
            .field("presentation_duration", &self.presentation_duration)
            .field("timeline", &self.timeline)
            .field("list_urls", &format!("[{} urls]", self.list_urls.len()))
            .field("overflow", &self.overflow)
            .finish()
    }
}

impl Representation {
    fn new(element: &BytesStart<'_>) -> Self {
        Self {
            id: attr(element, b"id"),
            codecs: attr(element, b"codecs"),
            bandwidth: attr(element, b"bandwidth").and_then(|value| value.parse().ok()),
            base_url: None,
            media: None,
            initialization: None,
            start_number: 1,
            timescale: None,
            duration: None,
            presentation_duration: None,
            timeline: Vec::new(),
            list_urls: Vec::new(),
            overflow: false,
        }
    }

    fn template(&mut self, element: &BytesStart<'_>) {
        self.media = attr(element, b"media").or(self.media.take());
        self.initialization = attr(element, b"initialization").or(self.initialization.take());
        if let Some(start) = attr(element, b"startNumber").and_then(|value| value.parse().ok()) {
            self.start_number = start;
        }
        if let Some(timescale) = attr(element, b"timescale").and_then(|value| value.parse().ok()) {
            self.timescale = Some(timescale);
        }
        if let Some(duration) = attr(element, b"duration").and_then(|value| value.parse().ok()) {
            self.duration = Some(duration);
        }
    }

    fn list(&mut self, element: &BytesStart<'_>) {
        if let Some(initialization) = attr(element, b"initialization") {
            self.initialization = Some(initialization);
        }
        if let Some(timescale) = attr(element, b"timescale").and_then(|value| value.parse().ok()) {
            self.timescale = Some(timescale);
        }
        if let Some(duration) = attr(element, b"duration").and_then(|value| value.parse().ok()) {
            self.duration = Some(duration);
        }
    }

    fn segment_url(&mut self, element: &BytesStart<'_>) {
        if let Some(media) = attr(element, b"media") {
            self.list_urls.push(media);
        }
    }

    fn timeline_segment(&mut self, element: &BytesStart<'_>) {
        let duration = attr(element, b"d")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
        let repeat = attr(element, b"r")
            .and_then(|value| value.parse::<i64>().ok())
            .unwrap_or(0);
        let mut time = attr(element, b"t")
            .and_then(|value| value.parse().ok())
            .or_else(|| {
                self.timeline
                    .last()
                    .map(|last: &Segment| last.time + last.duration)
            })
            .unwrap_or(0);
        let repeat = repeat.max(0) as u64;
        if self.timeline.len().saturating_add(repeat as usize + 1) > MAX_SEGMENTS {
            self.overflow = true;
            return;
        }
        for _ in 0..=repeat {
            self.timeline.push(Segment {
                number: self.start_number + self.timeline.len() as u64,
                time,
                duration,
            });
            time += duration;
        }
    }

    /// FLAC na frente (sem perdas), depois banda (porta do Talune).
    fn priority(&self) -> (u8, u64) {
        let flac = self
            .codecs
            .as_deref()
            .is_some_and(|codecs| codecs.to_ascii_lowercase().contains("flac"));
        (u8::from(flac), self.bandwidth.unwrap_or(0))
    }

    fn finish(self) -> Result<DashManifest, DashError> {
        if self.overflow {
            return Err(DashError::Malformed(format!(
                "MPD com mais de {MAX_SEGMENTS} segmentos"
            )));
        }
        let base = self.base_url.unwrap_or_default();
        let join = |value: &str| -> String {
            if value.starts_with("http://") || value.starts_with("https://") || base.is_empty() {
                value.to_string()
            } else if base.ends_with('/') {
                format!("{base}{value}")
            } else {
                format!("{base}/{value}")
            }
        };
        let substitute = |template: &str| -> String {
            let mut value = template.to_string();
            if let Some(id) = &self.id {
                value = value.replace("$RepresentationID$", id);
            }
            if let Some(bandwidth) = self.bandwidth {
                value = value.replace("$Bandwidth$", &bandwidth.to_string());
            }
            value
        };

        if !self.list_urls.is_empty() {
            let init = self
                .initialization
                .as_deref()
                .map(|value| join(&substitute(value)))
                .ok_or_else(|| DashError::Malformed("MPD SegmentList sem initialization".into()))?;
            let urls: Vec<String> = self
                .list_urls
                .iter()
                .map(|value| join(&substitute(value)))
                .collect();
            if urls.len() > MAX_SEGMENTS {
                return Err(DashError::Malformed(format!(
                    "MPD com mais de {MAX_SEGMENTS} segmentos"
                )));
            }
            let timeline: Vec<Segment> = urls
                .iter()
                .enumerate()
                .map(|(index, _)| Segment {
                    number: self.start_number + index as u64,
                    time: 0,
                    duration: self.duration.unwrap_or(0),
                })
                .collect();
            return Ok(DashManifest {
                init_url: init,
                media_url: urls.first().cloned().unwrap_or_default(),
                start_number: self.start_number,
                timescale: self.timescale.unwrap_or(1),
                timeline,
                explicit_urls: urls,
            });
        }

        let media = self
            .media
            .as_deref()
            .map(|value| join(&substitute(value)))
            .ok_or_else(|| DashError::Malformed("MPD sem media".into()))?;
        let init = self
            .initialization
            .as_deref()
            .map(|value| join(&substitute(value)))
            .ok_or_else(|| DashError::Malformed("MPD sem initialization".into()))?;
        let timescale = self.timescale.unwrap_or(1);
        let timeline = if !self.timeline.is_empty() {
            self.timeline
        } else if let Some(duration) = self.duration {
            // sem linha do tempo: conta pelo `duration` e a duração do MPD
            let segment_secs = duration as f64 / timescale.max(1) as f64;
            let count = match self.presentation_duration {
                Some(total) if segment_secs > 0.0 => (total / segment_secs).ceil() as usize,
                _ => 1,
            };
            let count = count.clamp(1, MAX_SEGMENTS);
            (0..count)
                .map(|index| Segment {
                    number: self.start_number + index as u64,
                    time: index as u64 * duration,
                    duration,
                })
                .collect()
        } else {
            return Err(DashError::Malformed("MPD sem SegmentTimeline".into()));
        };

        Ok(DashManifest {
            init_url: init,
            media_url: media,
            start_number: self.start_number,
            timescale,
            timeline,
            explicit_urls: Vec::new(),
        })
    }
}

/// Duração ISO-8601 (`PT12.5S`) em segundos (porta do Talune).
fn parse_iso_duration(value: &str) -> Option<f64> {
    let mut total = 0.0;
    let mut number = String::new();
    let mut seen = false;
    for character in value.chars() {
        match character {
            'P' | 'T' => {}
            '0'..='9' | '.' => number.push(character),
            'D' => {
                total += number.parse::<f64>().ok()? * 86_400.0;
                number.clear();
                seen = true;
            }
            'H' => {
                total += number.parse::<f64>().ok()? * 3_600.0;
                number.clear();
                seen = true;
            }
            'M' => {
                total += number.parse::<f64>().ok()? * 60.0;
                number.clear();
                seen = true;
            }
            'S' => {
                total += number.parse::<f64>().ok()?;
                number.clear();
                seen = true;
            }
            _ => return None,
        }
    }
    (seen && number.is_empty()).then_some(total)
}

/// Nome local do elemento (sem namespace).
fn local_name(name: &[u8]) -> String {
    let text = String::from_utf8_lossy(name);
    text.rsplit(':').next().unwrap_or(&text).to_string()
}

/// Valor de um atributo por nome local.
fn attr(element: &BytesStart<'_>, name: &[u8]) -> Option<String> {
    element
        .attributes()
        .flatten()
        .find(|attribute| local_name(attribute.key.as_ref()).as_bytes() == name)
        .and_then(|attribute| attribute.unescape_value().ok())
        .map(|value| value.into_owned())
}

/// Texto de um `BaseURL` vazio.
fn text_base(reader: &mut Reader<&[u8]>) -> Result<String, DashError> {
    let mut buffer = String::new();
    loop {
        match reader.read_event() {
            Ok(Event::Text(text)) => buffer.push_str(&text.decode().unwrap_or_default()),
            Ok(Event::End(_)) => return Ok(buffer.trim().to_string()),
            Ok(Event::Eof) => return Ok(buffer.trim().to_string()),
            Err(error) => return Err(DashError::Malformed(format!("{error}"))),
            _ => {}
        }
    }
}

// ============================== tfdt =====================================

/// As caixas diretamente dentro de `data`, como (tipo, corpo).
fn children(data: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    let mut at = 0usize;
    std::iter::from_fn(move || {
        if at + 8 > data.len() {
            return None;
        }
        let mut size = u32::from_be_bytes(data[at..at + 4].try_into().ok()?) as usize;
        let kind: [u8; 4] = data[at + 4..at + 8].try_into().ok()?;
        let mut header = 8usize;
        if size == 1 {
            size = u64::from_be_bytes(data.get(at + 8..at + 16)?.try_into().ok()?) as usize;
            header = 16;
        } else if size == 0 {
            size = data.len().saturating_sub(at);
        }
        if size < header {
            return None;
        }
        let end = at.checked_add(size).filter(|end| *end <= data.len())?;
        let body = &data[at + header..end];
        at = end;
        Some((kind, body))
    })
}

/// A primeira caixa filha do tipo dado.
fn child<'a>(data: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    children(data)
        .find(|(found, _)| found == kind)
        .map(|(_, body)| body)
}

/// Timescale da faixa de áudio do segmento de inicialização
/// (`moov/trak/mdia/mdhd`) — a unidade dos `tfdt`.
pub fn track_timescale(init: &[u8]) -> Option<u32> {
    let moov = child(init, b"moov")?;
    let trak = children(moov)
        .filter(|(kind, _)| kind == b"trak")
        .map(|(_, trak)| trak)
        .find(|trak| {
            child(trak, b"mdia")
                .and_then(|mdia| child(mdia, b"hdlr"))
                .and_then(|hdlr| hdlr.get(8..12))
                .is_none_or(|handler| handler == b"soun")
        })?;
    let mdhd = child(child(trak, b"mdia")?, b"mdhd")?;
    let at = if mdhd.first() == Some(&1) { 20 } else { 12 };
    Some(u32::from_be_bytes(mdhd.get(at..at + 4)?.try_into().ok()?))
}

/// Onde o primeiro fragmento do segmento começa na mídia, em segundos:
/// o `tfdt` do `moof/traf` na timescale da faixa (porta do TidalFast).
pub fn fragment_start_secs(segment: &[u8], timescale: u32) -> Option<f64> {
    let moof = child(segment, b"moof")?;
    let traf = child(moof, b"traf")?;
    let tfdt = child(traf, b"tfdt")?;
    let decode_time = if tfdt.first() == Some(&1) {
        u64::from_be_bytes(tfdt.get(4..12)?.try_into().ok()?)
    } else {
        u64::from(u32::from_be_bytes(tfdt.get(4..8)?.try_into().ok()?))
    };
    (timescale > 0).then_some(decode_time as f64 / f64::from(timescale))
}

// ========================= leitor de segmentos ===========================

/// Leitor serial de segmentos para a decodificação: serve o init e os
/// segmentos na ordem, buscando cada um pelo [`Fetch`] conforme é pedido;
/// cancela e estaciona pelo portão da carga (pausa sem CPU).
pub(crate) struct DashReader {
    fetch: Arc<dyn Fetch>,
    /// Bytes ainda não servidos: o init e os segmentos que chegaram.
    pending: Vec<u8>,
    position: usize,
    urls: Vec<String>,
    next_index: usize,
    shared: Arc<LoadShared>,
    /// A última falha de busca, para o carregador classificar.
    slot: Arc<Mutex<Option<FetchError>>>,
}

impl DashReader {
    pub(crate) fn new(
        fetch: Arc<dyn Fetch>,
        prefix: Vec<u8>,
        urls: Vec<String>,
        next_index: usize,
        shared: Arc<LoadShared>,
        slot: Arc<Mutex<Option<FetchError>>>,
    ) -> Self {
        Self {
            fetch,
            pending: prefix,
            position: 0,
            urls,
            next_index,
            shared,
            slot,
        }
    }

    /// Busca o próximo segmento — respeitando o portão (pausa) e o
    /// cancelamento; `Ok(false)` é o fim do manifesto.
    fn fetch_next(&mut self) -> io::Result<bool> {
        if !self.shared.wait_unparked() {
            return Err(io::Error::new(
                io::ErrorKind::ConnectionAborted,
                "carga cancelada",
            ));
        }
        let Some(url) = self.urls.get(self.next_index) else {
            self.shared.mark_fetch_complete();
            return Ok(false);
        };
        let started = Instant::now();
        let bytes = self.fetch.get_bytes(url).map_err(|error| {
            if let Ok(mut slot) = self.slot.lock() {
                *slot = Some(error);
            }
            io::Error::new(
                io::ErrorKind::ConnectionAborted,
                "a busca do segmento falhou",
            )
        })?;
        self.shared.record_fetch(bytes.len(), started.elapsed());
        self.next_index += 1;
        self.pending.extend_from_slice(&bytes);
        Ok(true)
    }
}

impl Read for DashReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            if self.position < self.pending.len() {
                let take = (self.pending.len() - self.position).min(buf.len());
                buf[..take].copy_from_slice(&self.pending[self.position..self.position + take]);
                self.position += take;
                return Ok(take);
            }
            if !self.fetch_next()? {
                return Ok(0); // fim do manifesto
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_time_to_segment() {
        let xml = r#"<MPD><Period><AdaptationSet><Representation codecs="flac"><SegmentTemplate initialization="init.mp4" media="$Number$.m4s" timescale="1"><SegmentTimeline><S d="4" r="2"/></SegmentTimeline></SegmentTemplate></Representation></AdaptationSet></Period></MPD>"#;
        let dash = DashManifest::parse(xml).expect("MPD");
        assert_eq!(dash.total_secs(), Some(12.0));
        assert_eq!(dash.segment_starts_secs(), vec![0.0, 4.0, 8.0]);
        assert_eq!(dash.segment_for_time(0.0), Some(0));
        assert_eq!(dash.segment_for_time(3.9), Some(0));
        assert_eq!(dash.segment_for_time(4.0), Some(1));
        assert_eq!(dash.segment_for_time(12.0), None);
    }

    #[test]
    fn duration_template_expands_to_all_segments() {
        let xml = r#"<MPD mediaPresentationDuration="PT12S"><Period><AdaptationSet><Representation codecs="flac"><SegmentTemplate initialization="init.mp4" media="$Number$.m4s" duration="4" timescale="1"/></Representation></AdaptationSet></Period></MPD>"#;
        let dash = DashManifest::parse(xml).expect("MPD");
        assert_eq!(dash.timeline.len(), 3);
        assert_eq!(dash.total_secs(), Some(12.0));
        assert_eq!(dash.segment_for_time(4.0), Some(1));
        assert_eq!(dash.segment_urls(), vec!["1.m4s", "2.m4s", "3.m4s"]);
    }

    #[test]
    fn rejects_content_protection() {
        let xml = r#"<MPD><Period><AdaptationSet><ContentProtection schemeIdUri="urn:uuid:edef8ba9-79d6-4ace-a3c8-27dcd51d21ed"/><Representation><SegmentTemplate initialization="i" media="$Number$"><SegmentTimeline><S d="1"/></SegmentTimeline></SegmentTemplate></Representation></AdaptationSet></Period></MPD>"#;
        assert_eq!(
            DashManifest::parse(xml).err(),
            Some(DashError::Protected),
            "ContentProtection recusa antes de qualquer busca"
        );
    }

    #[test]
    fn parses_number_template_with_base_url() {
        let xml = r#"<MPD><BaseURL>https://cdn.invalid/base/</BaseURL><Period><AdaptationSet><Representation id="audio" codecs="flac" bandwidth="900000"><SegmentTemplate initialization="$RepresentationID$/init.mp4" media="$RepresentationID$/$Number$.m4s" startNumber="1"><SegmentTimeline><S d="4" r="2"/></SegmentTimeline></SegmentTemplate></Representation></AdaptationSet></Period></MPD>"#;
        let dash = DashManifest::parse(xml).expect("MPD");
        assert_eq!(dash.init_url, "https://cdn.invalid/base/audio/init.mp4");
        assert_eq!(
            dash.segment_urls(),
            vec![
                "https://cdn.invalid/base/audio/1.m4s",
                "https://cdn.invalid/base/audio/2.m4s",
                "https://cdn.invalid/base/audio/3.m4s",
            ]
        );
    }

    #[test]
    fn parses_segment_list() {
        let xml = r#"<MPD><Period><AdaptationSet><Representation><SegmentList initialization="init.mp4"><SegmentURL media="s1.m4s"/><SegmentURL media="s2.m4s"/></SegmentList></Representation></AdaptationSet></Period></MPD>"#;
        let dash = DashManifest::parse(xml).expect("MPD");
        assert_eq!(dash.init_url, "init.mp4");
        assert_eq!(dash.segment_urls(), vec!["s1.m4s", "s2.m4s"]);
    }

    #[test]
    fn prefers_flac_representation() {
        let xml = r#"<MPD><Period><AdaptationSet>
<Representation codecs="mp4a.40.2" bandwidth="999999"><SegmentTemplate initialization="a/init" media="a/$Number$"><SegmentTimeline><S d="1"/></SegmentTimeline></SegmentTemplate></Representation>
<Representation codecs="flac" bandwidth="100"><SegmentTemplate initialization="b/init" media="b/$Number$"><SegmentTimeline><S d="1"/></SegmentTimeline></SegmentTemplate></Representation>
</AdaptationSet></Period></MPD>"#;
        let dash = DashManifest::parse(xml).expect("MPD");
        assert_eq!(dash.init_url, "b/init");
    }

    #[test]
    fn refuses_manifest_without_media() {
        let xml = r#"<MPD><Period><AdaptationSet><Representation/></AdaptationSet></Period></MPD>"#;
        assert!(matches!(
            DashManifest::parse(xml),
            Err(DashError::Malformed(_))
        ));
    }

    /// Caixas MP4 mínimas para os testes do tfdt (porta do TidalFast).
    fn mp4_box(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        out
    }

    /// Init com uma faixa de som na timescale dada.
    fn init(timescale: u32) -> Vec<u8> {
        let mut mdhd = vec![0u8; 12];
        mdhd.extend_from_slice(&timescale.to_be_bytes());
        mdhd.extend_from_slice(&[0; 8]);
        let mut hdlr = vec![0u8; 8];
        hdlr.extend_from_slice(b"soun");
        hdlr.extend_from_slice(&[0; 13]);
        let mdia = [mp4_box(b"mdhd", &mdhd), mp4_box(b"hdlr", &hdlr)].concat();
        let trak = mp4_box(b"trak", &mp4_box(b"mdia", &mdia));
        [mp4_box(b"ftyp", b"iso6mp41"), mp4_box(b"moov", &trak)].concat()
    }

    /// Segmento cujo fragmento começa em `decode_time`.
    fn segment(decode_time: u64, version: u8) -> Vec<u8> {
        let mut tfdt = vec![version, 0, 0, 0];
        if version == 1 {
            tfdt.extend_from_slice(&decode_time.to_be_bytes());
        } else {
            tfdt.extend_from_slice(&(decode_time as u32).to_be_bytes());
        }
        let traf = mp4_box(
            b"traf",
            &[mp4_box(b"tfhd", &[0; 8]), mp4_box(b"tfdt", &tfdt)].concat(),
        );
        let moof = mp4_box(b"moof", &[mp4_box(b"mfhd", &[0; 8]), traf].concat());
        [mp4_box(b"styp", b"msdh"), moof, mp4_box(b"mdat", &[0; 32])].concat()
    }

    #[test]
    fn fragment_start_reads_the_tfdt() {
        let init = init(44_100);
        assert_eq!(track_timescale(&init), Some(44_100));
        for version in [0, 1] {
            let segment = segment(44_100 * 12, version);
            assert_eq!(fragment_start_secs(&segment, 44_100), Some(12.0));
        }
        // sem moof, não há começo
        assert_eq!(fragment_start_secs(&init, 44_100), None);
    }
}
