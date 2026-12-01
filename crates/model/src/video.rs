use std::fmt;

use serde::{Deserialize, Serialize};

use crate::{ArtistRef, Image, VideoId};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Video {
    pub id: VideoId,
    pub title: String,
    pub artists: Vec<ArtistRef>,
    pub cover: Option<Image>,
    pub duration_secs: u32,
    pub release_date: Option<String>,
}

/// O stream resolvido de um vídeo: ou o mestre HLS (URL assinada) ou o
/// MPD DASH em texto. Espelha o `PlaybackManifest` das faixas: as URLs
/// assinadas nunca saem no `Debug` e o parse fino do MPD fica no engine.
#[derive(Clone, PartialEq)]
pub struct VideoStream {
    /// As URLs assinadas do stream (o DASH carrega as dele no próprio
    /// MPD; no HLS o mestre vai em [`VideoStream::hls_master`]).
    pub urls: Vec<String>,
    /// O container do stream (`hls` ou `mp4`).
    pub container: String,
    /// O codec do stream (`hls` ou o `codecs` do MPD).
    pub codec: String,
    /// O mestre HLS assinado, quando o container é `hls`.
    pub hls_master: Option<String>,
    /// O MPD em texto quando o container é `mp4`.
    pub mpd: Option<String>,
}

/// Os tamanhos quadrados que o TIDAL serve para a capa animada
/// (`videoCover`): um clipe H.264 mudo em loop sobre a capa, onde ela
/// aparece grande. Tradução direta da referência (`convert.rs` — nunca
/// copiada): 80, 160, 320, 640, 750 e 1280.
pub const VIDEO_COVER_SIZES: &[u32] = &[80, 160, 320, 640, 750, 1280];

/// O menor tamanho servido que cobre `pixels` (o maior, além do teto).
pub fn video_cover_size(pixels: u32) -> u32 {
    VIDEO_COVER_SIZES
        .iter()
        .copied()
        .find(|&tamanho| tamanho >= pixels)
        .unwrap_or(1280)
}

/// A URL do loop mudo da capa animada `uuid` no tamanho `size`.
pub fn video_cover_url(uuid: &str, size: u32) -> String {
    format!(
        "https://resources.tidal.com/videos/{}/{size}x{size}.mp4",
        uuid.replace('-', "/")
    )
}

impl fmt::Debug for VideoStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // As URLs assinadas e as URLs dentro do MPD carregam token na
        // query: nenhuma delas sai no Debug.
        f.debug_struct("VideoStream")
            .field("urls", &"<stream urls>")
            .field("container", &self.container)
            .field("codec", &self.codec)
            .field(
                "hls_master",
                &self.hls_master.as_ref().map(|_| "<hls master>"),
            )
            .field("mpd", &self.mpd.as_ref().map(|_| "<mpd xml>"))
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capa_animada_cobre_os_tamanhos_servidos() {
        // A referência serve 80, 160, 320, 640, 750 e 1280: o menor que
        // cobre o pedido (o maior, além do teto).
        assert_eq!(video_cover_size(0), 80);
        assert_eq!(video_cover_size(80), 80);
        assert_eq!(video_cover_size(81), 160);
        assert_eq!(video_cover_size(640), 640);
        assert_eq!(video_cover_size(641), 750);
        assert_eq!(video_cover_size(750), 750);
        assert_eq!(video_cover_size(751), 1280);
        assert_eq!(video_cover_size(5000), 1280);
    }

    #[test]
    fn capa_animada_aponta_o_mp4_do_uuid() {
        assert_eq!(
            video_cover_url("6878308-7758431-95eb42915fdd9c", 640),
            "https://resources.tidal.com/videos/6878308/7758431/95eb42915fdd9c/640x640.mp4"
        );
    }
}
