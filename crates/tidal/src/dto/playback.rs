//! Os DTOs das respostas de stream (`v1/tracks/{id}/playbackinfopostpaywall`
//! e o OpenAPI `v2/trackManifests/{id}`) e a conversão para o
//! `model::PlaybackManifest`, num só lugar, como no `dto/catalog`.
//!
//! Um manifesto protegido (DRM) é recusado aqui, antes de qualquer URL
//! sair — nunca há descriptografia.
//!
//! Os DTOs **não** implementam `Debug` de propósito: `manifest`, `urls` e
//! `uri` carregam URLs de stream com token na query, e nenhum Debug pode
//! vazar URL (se alguém precisar imprimir, o compile quebra).

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use tidalgpui_model as model;

use crate::error::ApiError;

/// O mime do manifesto BTS (JSON em base64 com uma URL progressiva).
pub(crate) const BTS_MIME: &str = "application/vnd.tidal.bts";
/// O mime do manifesto DASH (um MPD XML em base64).
pub(crate) const DASH_MIME: &str = "application/dash+xml";
/// O mime do manifesto EMU de vídeo (JSON em base64 com a URL do mestre
/// HLS — a mesma forma do BTS, sem o áudio progressivo).
pub(crate) const EMU_MIME: &str = "application/vnd.tidal.emu";

/// A resposta de `v1/tracks/{id}/playbackinfopostpaywall`.
#[derive(Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct PlaybackInfoDto {
    pub asset_presentation: Option<String>,
    pub audio_quality: Option<String>,
    pub manifest_mime_type: Option<String>,
    pub manifest: Option<String>,
    pub bit_depth: Option<u32>,
    pub sample_rate: Option<u32>,
}

/// O manifesto BTS decodificado: `{mimeType, codecs, encryptionType,
/// keyId, urls, drmData?}`.
#[derive(Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct BtsManifestDto {
    pub codecs: Option<String>,
    pub encryption_type: Option<String>,
    pub key_id: Option<String>,
    /// `drmData` dentro do próprio manifesto (variante teórica) também é
    /// DRM.
    pub drm_data: Option<serde_json::Value>,
    pub urls: Vec<String>,
}

/// A resposta de `v1/videos/{id}/playbackinfopostpaywall`.
#[derive(Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct VideoPlaybackInfoDto {
    pub asset_presentation: Option<String>,
    pub manifest_mime_type: Option<String>,
    pub manifest: Option<String>,
}

impl VideoPlaybackInfoDto {
    /// O `model::VideoStream` da resposta. Um manifesto protegido é
    /// `ApiError::StreamProtected`, decidido antes de devolver qualquer
    /// URL — nunca há descriptografia e nada é baixado além do próprio
    /// `playbackinfo`.
    ///
    /// Desvio da referência (`manifest::video_stream_info`): o DASH limpo
    /// passa (a trilha de vídeo do engine o toca, com a própria recusa de
    /// `ContentProtection`); só o protegido é recusado. A referência
    /// recusava todo DASH porque o motor dela só tocava HLS.
    pub(crate) fn into_stream(self) -> Result<model::VideoStream, ApiError> {
        if self
            .asset_presentation
            .as_deref()
            .is_some_and(|presentation| presentation != "FULL")
        {
            return Err(preview_error());
        }
        let mime = self.manifest_mime_type.as_deref().unwrap_or_default();
        let manifest = self.manifest.as_deref().unwrap_or_default().trim();
        if manifest.is_empty() {
            return Err(ApiError::Decode("manifesto de vídeo vazio".into()));
        }
        // O manifesto vem em base64; se não for, é o JSON/XML puro.
        let decoded = match STANDARD.decode(manifest) {
            Ok(bytes) => bytes,
            Err(_) => manifest.as_bytes().to_vec(),
        };
        match mime {
            EMU_MIME | BTS_MIME => {
                let emu: BtsManifestDto = serde_json::from_slice(&decoded).map_err(|error| {
                    ApiError::Decode(format!("manifesto EMU ilegível: {error}"))
                })?;
                // DRM: `encryptionType` que não `NONE`, qualquer `keyId`
                // ou `drmData` — recusado antes de devolver URL; nunca
                // descriptografa.
                if emu.encryption_type.as_deref().unwrap_or("NONE") != "NONE" {
                    return Err(ApiError::StreamProtected);
                }
                if emu
                    .key_id
                    .as_deref()
                    .is_some_and(|key| !key.trim().is_empty())
                {
                    return Err(ApiError::StreamProtected);
                }
                if emu.drm_data.is_some() {
                    return Err(ApiError::StreamProtected);
                }
                let urls: Vec<String> = emu
                    .urls
                    .into_iter()
                    .filter(|url| !url.trim().is_empty())
                    .collect();
                if urls.is_empty() {
                    return Err(ApiError::Decode("manifesto EMU sem URL".into()));
                }
                let codec = emu.codecs.filter(|codec| !codec.trim().is_empty());
                Ok(model::VideoStream {
                    urls: Vec::new(),
                    container: "hls".to_string(),
                    codec: codec.unwrap_or_else(|| "hls".to_string()),
                    hls_master: urls.into_iter().next(),
                    mpd: None,
                })
            }
            DASH_MIME => {
                let xml = mpd_text(&decoded)?;
                let codec = mpd_codec(&xml);
                Ok(model::VideoStream {
                    urls: Vec::new(),
                    container: "mp4".to_string(),
                    codec,
                    hls_master: None,
                    mpd: Some(xml),
                })
            }
            other => Err(ApiError::Decode(format!(
                "manifestMimeType de vídeo desconhecido: {other}"
            ))),
        }
    }
}

/// O documento JSON:API de `v2/trackManifests/{id}`.
#[derive(Default, serde::Deserialize)]
#[serde(default)]
pub(crate) struct TrackManifestsDto {
    pub data: TrackManifestsDataDto,
}

#[derive(Default, serde::Deserialize)]
#[serde(default)]
pub(crate) struct TrackManifestsDataDto {
    pub attributes: TrackManifestsAttributesDto,
}

#[derive(Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct TrackManifestsAttributesDto {
    pub track_presentation: Option<String>,
    pub uri: Option<String>,
    pub formats: Vec<String>,
    /// `drmData` presente (não nulo) é DRM.
    pub drm_data: Option<serde_json::Value>,
}

impl PlaybackInfoDto {
    /// Se o manifesto veio vazio, para os tiers lossless a rota OpenAPI
    /// `trackManifests` ainda pode responder.
    pub(crate) fn manifest_is_blank(&self) -> bool {
        self.manifest
            .as_deref()
            .map(str::trim)
            .is_none_or(str::is_empty)
    }

    /// O `model::PlaybackManifest` da resposta. Um manifesto protegido é
    /// `ApiError::StreamProtected`, decidido antes de devolver qualquer
    /// URL.
    pub(crate) fn into_manifest(self) -> Result<model::PlaybackManifest, ApiError> {
        if self
            .asset_presentation
            .as_deref()
            .is_some_and(|presentation| presentation != "FULL")
        {
            return Err(preview_error());
        }
        let mime = self.manifest_mime_type.as_deref().unwrap_or_default();
        let manifest = self.manifest.as_deref().unwrap_or_default().trim();
        // O manifesto vem em base64; se não for, é o JSON/XML puro.
        let decoded = match STANDARD.decode(manifest) {
            Ok(bytes) => bytes,
            Err(_) => manifest.as_bytes().to_vec(),
        };
        let named_quality = self
            .audio_quality
            .as_deref()
            .and_then(model::AudioQuality::from_api);
        match mime {
            BTS_MIME => {
                let bts: BtsManifestDto = serde_json::from_slice(&decoded).map_err(|error| {
                    ApiError::Decode(format!("manifesto BTS ilegível: {error}"))
                })?;
                // DRM: `encryptionType` que não `NONE`, qualquer `keyId`
                // ou `drmData` dentro do manifesto — recusado antes de
                // devolver URL; nunca descriptografa.
                if bts.encryption_type.as_deref().unwrap_or("NONE") != "NONE" {
                    return Err(ApiError::StreamProtected);
                }
                if bts
                    .key_id
                    .as_deref()
                    .is_some_and(|key| !key.trim().is_empty())
                {
                    return Err(ApiError::StreamProtected);
                }
                if bts.drm_data.is_some() {
                    return Err(ApiError::StreamProtected);
                }
                let url = bts
                    .urls
                    .into_iter()
                    .find(|url| !url.trim().is_empty())
                    .ok_or_else(|| ApiError::Decode("manifesto BTS sem URL".into()))?;
                let codec = bts.codecs.unwrap_or_default();
                Ok(model::PlaybackManifest {
                    actual_quality: named_quality
                        .unwrap_or_else(|| infer_quality(&codec, self.bit_depth, self.sample_rate)),
                    codec,
                    source: model::ManifestSource::Bts { url },
                })
            }
            DASH_MIME => {
                let xml = mpd_text(&decoded)?;
                let codec = mpd_codec(&xml);
                Ok(model::PlaybackManifest {
                    actual_quality: named_quality
                        .unwrap_or_else(|| infer_quality(&codec, self.bit_depth, self.sample_rate)),
                    codec,
                    source: model::ManifestSource::Dash(xml),
                })
            }
            other => Err(ApiError::Decode(format!(
                "manifestMimeType desconhecido: {other}"
            ))),
        }
    }
}

impl TrackManifestsDto {
    /// O `model::PlaybackManifest` do documento JSON:API: o MPD vem numa
    /// `data:` URL no `uri`. `drmData` presente é recusado como DRM.
    pub(crate) fn into_manifest(self) -> Result<model::PlaybackManifest, ApiError> {
        let attributes = self.data.attributes;
        if attributes
            .track_presentation
            .as_deref()
            .is_some_and(|presentation| presentation != "FULL")
        {
            return Err(preview_error());
        }
        // `drmData` não nulo é DRM: recusado, nunca descriptografado.
        if attributes.drm_data.is_some() {
            return Err(ApiError::StreamProtected);
        }
        let uri = attributes.uri.as_deref().unwrap_or_default();
        let (header, data) = uri
            .strip_prefix("data:")
            .and_then(|rest| rest.split_once(','))
            .ok_or_else(|| ApiError::Decode("trackManifests sem data: URL".into()))?;
        let (mime, base64) = match header.strip_suffix(";base64") {
            Some(mime) => (mime, true),
            None => (header, false),
        };
        if mime != DASH_MIME {
            return Err(ApiError::Decode(format!(
                "trackManifests devolveu um manifesto {mime}"
            )));
        }
        let decoded = if base64 {
            STANDARD
                .decode(data.trim())
                .map_err(|_| ApiError::Decode("o MPD do trackManifests não é base64".into()))?
        } else {
            data.as_bytes().to_vec()
        };
        let xml = mpd_text(&decoded)?;
        let codec = mpd_codec(&xml);
        let format = attributes
            .formats
            .first()
            .map(String::as_str)
            .unwrap_or_default();
        let actual_quality = match format {
            "HEAACV1" => model::AudioQuality::Low,
            "AACLC" => model::AudioQuality::High,
            "FLAC" => model::AudioQuality::Lossless,
            "FLAC_HIRES" => model::AudioQuality::HiResLossless,
            _ => infer_quality(&codec, None, None),
        };
        let codec = match format {
            "HEAACV1" => "mp4a.40.5".to_string(),
            "AACLC" => "mp4a.40.2".to_string(),
            _ => codec,
        };
        Ok(model::PlaybackManifest {
            actual_quality,
            codec,
            source: model::ManifestSource::Dash(xml),
        })
    }
}

/// O MPD em texto; recusado se trouxer `ContentProtection` (DRM) — defesa
/// em profundidade: o engine também varre o XML.
fn mpd_text(decoded: &[u8]) -> Result<String, ApiError> {
    let text =
        std::str::from_utf8(decoded).map_err(|_| ApiError::Decode("o MPD não é UTF-8".into()))?;
    if text.to_ascii_lowercase().contains("contentprotection") {
        return Err(ApiError::StreamProtected);
    }
    Ok(text.to_string())
}

/// O `codecs` da primeira Representation do MPD (uma varredura simples; o
/// parse de verdade do manifesto fica no engine).
fn mpd_codec(xml: &str) -> String {
    xml.split("codecs=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap_or_default()
        .to_string()
}

/// O tier quando a resposta não o disse: pelo codec (e bits/taxa no caso
/// do FLAC).
fn infer_quality(
    codec: &str,
    bit_depth: Option<u32>,
    sample_rate: Option<u32>,
) -> model::AudioQuality {
    if codec.eq_ignore_ascii_case("flac") {
        if sample_rate.is_some_and(|rate| rate > 48_000) || bit_depth.is_some_and(|bits| bits > 16)
        {
            model::AudioQuality::HiResLossless
        } else {
            model::AudioQuality::Lossless
        }
    } else if codec == "mp4a.40.5" {
        model::AudioQuality::Low
    } else {
        model::AudioQuality::High
    }
}

/// Só preview (sem entitlement para a faixa inteira): erro legível.
fn preview_error() -> ApiError {
    ApiError::Status {
        status: 403,
        sub_status: None,
        message: "o TIDAL só ofereceu um preview desta faixa".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BTS: &str = include_str!("../../tests/fixtures/playbackinfo_bts.json");
    const REFUSED: &str = include_str!("../../tests/fixtures/manifest_refused.json");
    const OPENAPI: &str = include_str!("../../tests/fixtures/manifests_openapi.json");

    /// Um `playbackinfopostpaywall` de teste com o manifesto BTS dado em
    /// base64.
    fn playback_info_with_bts(bts_json: &str) -> PlaybackInfoDto {
        let body = format!(
            r#"{{"assetPresentation":"FULL","audioQuality":"LOSSLESS","manifestMimeType":"application/vnd.tidal.bts","manifest":"{}"}}"#,
            STANDARD.encode(bts_json)
        );
        serde_json::from_str(&body).expect("dto")
    }

    #[test]
    fn drm_data_inside_the_bts_manifest_is_refused_before_any_url() {
        let info = playback_info_with_bts(
            r#"{"mimeType":"audio/mp4","codecs":"mp4a.40.2","encryptionType":"NONE","drmData":{"drmSystem":"WIDEVINE"},"urls":["https://sp-pr-fa.audio.tidal.com/mediatracks/drm/0.mp4?token=token-drm-interno"]}"#,
        );
        let error = info.into_manifest().expect_err("drmData no manifesto");
        assert_eq!(error, ApiError::StreamProtected);
        let text = format!("{error} {error:?}");
        assert!(!text.contains("token-drm-interno"), "{text}");
        assert!(!text.contains("mediatracks"), "{text}");

        // `drmData` nulo não é DRM: a URL segue.
        let info = playback_info_with_bts(
            r#"{"mimeType":"audio/mp4","codecs":"mp4a.40.2","encryptionType":"NONE","drmData":null,"urls":["https://sp-pr-fa.audio.tidal.com/mediatracks/abc/0.mp4?token=t1"]}"#,
        );
        let manifest = info.into_manifest().expect("drmData nulo não recusa");
        let model::ManifestSource::Bts { url } = &manifest.source else {
            panic!("fonte: {:?}", manifest.source)
        };
        assert!(url.contains("0.mp4?token=t1"), "{url}");
    }

    /// Toda URL dentro dos manifestos das fixtures reais (decodificados):
    /// o que não pode aparecer em nenhum Debug da corrente.
    fn fixture_url_fragments() -> Vec<String> {
        fn urls_in_text(text: &str) -> Vec<String> {
            text.split(|ch: char| ch == '"' || ch == '\'' || ch.is_whitespace())
                .filter(|part| part.starts_with("https://"))
                .map(str::to_string)
                .collect()
        }
        let mut fragments = Vec::new();
        for fixture in [BTS, REFUSED] {
            let dto: PlaybackInfoDto = serde_json::from_str(fixture).expect("fixture");
            let decoded = STANDARD
                .decode(dto.manifest.as_deref().unwrap_or_default().trim())
                .expect("base64");
            let text = String::from_utf8(decoded).expect("utf-8");
            fragments.extend(urls_in_text(&text));
        }
        let document: TrackManifestsDto = serde_json::from_str(OPENAPI).expect("fixture");
        let uri = document.data.attributes.uri.as_deref().unwrap_or_default();
        let encoded = uri
            .strip_prefix("data:application/dash+xml;base64,")
            .expect("data url");
        let decoded = STANDARD.decode(encoded).expect("base64");
        let text = String::from_utf8(decoded).expect("utf-8");
        fragments.extend(urls_in_text(&text));
        // Os atributos do MPD vêm com `&amp;`; cobre a variante com `&`.
        fragments.extend(urls_in_text(&text.replace("&amp;", "&")));
        fragments
    }

    /// Os DTOs não implementam `Debug` (removido de propósito — o compile
    /// quebra se alguém tentar). O que resta de Debug na corrente é o
    /// manifesto do `model` e o erro: nenhum pode vazar URL das fixtures.
    #[test]
    fn fixture_manifests_leak_no_urls_in_any_remaining_debug() {
        let fragments = fixture_url_fragments();
        assert!(
            fragments.len() >= 3,
            "as fixtures têm URLs para o teste valer: {fragments:?}"
        );

        let bts: PlaybackInfoDto = serde_json::from_str(BTS).expect("fixture");
        let manifest = bts.into_manifest().expect("BTS limpo");
        let debug = format!("{manifest:?}");
        for fragment in &fragments {
            assert!(!debug.contains(fragment), "{fragment} em {debug}");
        }

        let refused: PlaybackInfoDto = serde_json::from_str(REFUSED).expect("fixture");
        let error = refused.into_manifest().expect_err("protegido");
        let text = format!("{error} {error:?}");
        for fragment in &fragments {
            assert!(!text.contains(fragment), "{fragment} em {text}");
        }

        let openapi: TrackManifestsDto = serde_json::from_str(OPENAPI).expect("fixture");
        let manifest = openapi.into_manifest().expect("OpenAPI limpo");
        let debug = format!("{manifest:?}");
        for fragment in &fragments {
            assert!(!debug.contains(fragment), "{fragment} em {debug}");
        }
    }
}
