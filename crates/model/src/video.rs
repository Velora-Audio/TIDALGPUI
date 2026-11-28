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
    /// As URLs assinadas do stream (o mestre HLS; o DASH carrega as dele
    /// no próprio MPD).
    pub urls: Vec<String>,
    /// O container do stream (`hls` ou `mp4`).
    pub container: String,
    /// O codec do stream (`hls` ou o `codecs` do MPD).
    pub codec: String,
    /// O MPD em texto quando o container é `mp4`.
    pub mpd: Option<String>,
}

impl fmt::Debug for VideoStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // As URLs assinadas e as URLs dentro do MPD carregam token na
        // query: nenhuma delas sai no Debug.
        f.debug_struct("VideoStream")
            .field("urls", &"<stream urls>")
            .field("container", &self.container)
            .field("codec", &self.codec)
            .field("mpd", &self.mpd.as_ref().map(|_| "<mpd xml>"))
            .finish()
    }
}
