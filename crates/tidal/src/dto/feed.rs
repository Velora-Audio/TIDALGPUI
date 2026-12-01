//! Os DTOs de `v2/feed/activities`:
//!
//! ```json
//! { "activities": [ { "followableActivity": {
//!       "activityType": "NEW_ALBUM_RELEASE" | "NEW_HISTORY_MIX",
//!       "occurredAt": "2026-10-01T00:00:00.000Z",
//!       "album": { ..álbum v1.. } | "historyMix": { ..mix v1.. } },
//!     "seen": true } ],
//!   "stats": { "totalNotSeenActivities": 0 } }
//! ```
//!
//! Leitura tolerante: atividade de tipo desconhecido, ou cujo conteúdo não
//! decodifica, é pulada sem derrubar a página.

use serde_json::Value;
use tidalgpui_model as model;

use super::catalog::AlbumDto;
use super::pages::MixDto;

pub(crate) fn feed(value: &Value) -> model::Feed {
    model::Feed {
        entries: value
            .get("activities")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(entry)
            .collect(),
        unseen: unseen(value),
    }
}

/// `stats.totalNotSeenActivities`; sem número, nada por ver.
pub(crate) fn unseen(value: &Value) -> u32 {
    value
        .get("stats")
        .and_then(|stats| stats.get("totalNotSeenActivities"))
        .and_then(Value::as_u64)
        .map_or(0, |count| u32::try_from(count).unwrap_or(u32::MAX))
}

fn entry(value: &Value) -> Option<model::FeedEntry> {
    let activity = value.get("followableActivity")?;
    let present = |key: &str| activity.get(key).filter(|value| !value.is_null());
    let item = if let Some(album) = present("album") {
        let kind = match album.get("type").and_then(Value::as_str) {
            Some("SINGLE") => model::ReleaseKind::Single,
            Some("EP") => model::ReleaseKind::Ep,
            _ => model::ReleaseKind::Album,
        };
        let album = serde_json::from_value::<AlbumDto>(album.clone())
            .ok()?
            .into_album();
        if album.id.0 == 0 {
            return None;
        }
        model::FeedItem::Release { album, kind }
    } else {
        let mix = serde_json::from_value::<MixDto>(present("historyMix")?.clone())
            .ok()?
            .into_mix();
        if mix.id.0.is_empty() {
            return None;
        }
        model::FeedItem::Mix(mix)
    };
    // O `occurredAt` completo (RFC 3339): a data civil sai na zona do
    // sistema, em `feed_group` (o prefixo UTC errava a semana em UTC−3).
    let date = activity
        .get("occurredAt")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    Some(model::FeedEntry {
        item,
        date,
        seen: value.get("seen").and_then(Value::as_bool).unwrap_or(true),
    })
}
