use serde::{Deserialize, Serialize};

use crate::{AudioQuality, Image, UserId};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct User {
    pub id: UserId,
    pub name: String,
    pub picture: Option<Image>,
    pub country_code: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Subscription {
    pub kind: String,
    pub status: String,
    pub valid_until: Option<String>,
    pub highest_quality: Option<AudioQuality>,
}
