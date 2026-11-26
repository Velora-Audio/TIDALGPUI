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
