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
