use std::fmt;

use serde::{Deserialize, Serialize};

use crate::{AlbumId, ArtistId, AudioQuality, Image, MixId, Page, PlaylistId, TrackId};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArtistRef {
    pub id: ArtistId,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AlbumRef {
    pub id: AlbumId,
    pub title: String,
    pub cover: Option<Image>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: TrackId,
    pub title: String,
    pub version: Option<String>,
    pub duration_secs: u32,
    pub track_number: u32,
    pub volume_number: u32,
    pub explicit: bool,
    pub artists: Vec<ArtistRef>,
    pub album: Option<AlbumRef>,
    pub quality: Option<AudioQuality>,
    pub streamable: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Album {
    pub id: AlbumId,
    pub title: String,
    pub artists: Vec<ArtistRef>,
    pub cover: Option<Image>,
    pub release_date: Option<String>,
    pub number_of_tracks: u32,
    pub duration_secs: u32,
    pub explicit: bool,
    pub quality: Option<AudioQuality>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Artist {
    pub id: ArtistId,
    pub name: String,
    pub picture: Option<Image>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Playlist {
    pub id: PlaylistId,
    pub title: String,
    pub description: Option<String>,
    pub creator_name: Option<String>,
    pub image: Option<Image>,
    pub square_image: Option<Image>,
    pub number_of_tracks: u32,
    pub duration_secs: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mix {
    pub id: MixId,
    pub title: String,
    pub subtitle: Option<String>,
    pub image_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchResults {
    pub artists: Page<Artist>,
    pub albums: Page<Album>,
    pub tracks: Page<Track>,
    pub playlists: Page<Playlist>,
}

/// O manifesto de reprodução que o TIDAL devolveu para uma faixa: a
/// qualidade REAL (`actual_quality` — pode ser menor que a pedida, e o
/// downgrade fica visível), o codec e a fonte do stream.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackManifest {
    pub actual_quality: AudioQuality,
    pub codec: String,
    pub source: ManifestSource,
}

/// A fonte do stream: BTS (uma URL progressiva) ou o XML cru do MPD DASH
/// (o parse fica no engine, não aqui).
#[derive(Clone, PartialEq)]
pub enum ManifestSource {
    Bts { url: String },
    Dash(String),
}

impl fmt::Debug for ManifestSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // A URL do BTS e as URLs dentro do MPD carregam token na query:
        // nenhuma delas sai no Debug (como o `PkceLogin`).
        match self {
            ManifestSource::Bts { .. } => {
                f.debug_struct("Bts").field("url", &"<stream url>").finish()
            }
            ManifestSource::Dash(_) => f.debug_tuple("Dash").field(&"<mpd xml>").finish(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_debug_hides_stream_urls_and_tokens() {
        let bts = PlaybackManifest {
            actual_quality: AudioQuality::Lossless,
            codec: "flac".into(),
            source: ManifestSource::Bts {
                url: "https://sp-pr-fa.audio.tidal.com/x.flac?token=t1~x".into(),
            },
        };
        let debug = format!("{bts:?}");
        assert!(!debug.contains("t1~x"), "{debug}");
        assert!(!debug.contains("sp-pr-fa"), "{debug}");
        assert!(debug.contains("<stream url>"), "{debug}");
        assert!(debug.contains("Lossless"), "{debug}");

        let dash = PlaybackManifest {
            source: ManifestSource::Dash(
                r#"<MPD><Representation codecs="flac" media="https://x/$Number$?token=a"/></MPD>"#
                    .into(),
            ),
            ..bts
        };
        let debug = format!("{dash:?}");
        assert!(!debug.contains("token=a"), "{debug}");
        assert!(debug.contains("<mpd xml>"), "{debug}");
    }
}
