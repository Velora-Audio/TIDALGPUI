//! Os DTOs de `v2/my-activity`:
//!
//! ```json
//! { "timeline": [ { "year": 2026, "month": 9, "title": "September" } ] }
//!
//! { "activity": { "artists": [ { "id": 1, "name": "A", "nrOfStreams": 84 } ],
//!                 "totalNrOfDaysLeft": 17 },
//!   "artists": [ { "artist": { "id": 1, "name": "A", "picture": "uuid",
//!                  "selectedAlbumCoverFallback": "uuid", "vibrantColor": "#802020" },
//!                  "nrOfStreams": 84 } ],
//!   "disclaimers": [ { "text": "…", "url": "https://…" } ],
//!   "metadata": { "timeline": [ ] } }
//! ```
//!
//! Leitura tolerante: campo desconhecido é ignorado, número pode vir como
//! texto, `null` vale ausente e item que não se entende é pulado.

use serde_json::Value;
use tidalgpui_model as model;

pub(crate) fn timeline(value: &Value) -> Vec<model::ActivityMonth> {
    let mut months: Vec<_> = list(value, "timeline").filter_map(month).collect();
    months.sort_unstable_by(|a, b| b.cmp(a));
    months.dedup();
    months
}

pub(crate) fn report(value: &Value) -> model::ActivityReport {
    let mut artists: Vec<_> = list(value, "artists")
        .filter_map(|entry| artist(entry.get("artist")?, entry))
        .collect();
    let card = value.get("activity");
    // Sem a lista, o resumo do card ainda nomeia os líderes.
    if artists.is_empty()
        && let Some(card) = card
    {
        artists = list(card, "artists")
            .filter_map(|summary| artist(summary, summary))
            .collect();
    }
    // O TIDAL já ordena; a ordenação estável mantém a dele nos empates.
    artists.sort_by_key(|artist| std::cmp::Reverse(artist.streams));
    artists.truncate(model::TOP_ARTISTS);
    model::ActivityReport {
        artists,
        days_left: card
            .and_then(|card| number(card.get("totalNrOfDaysLeft")?))
            .and_then(|days| u32::try_from(days).ok()),
        disclaimer: list(value, "disclaimers").find_map(disclaimer),
        timeline: value.get("metadata").map(timeline).unwrap_or_default(),
    }
}

fn list<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

/// Um número, que também pode vir como texto.
fn number(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

fn filled<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

fn month(value: &Value) -> Option<model::ActivityMonth> {
    let year = i32::try_from(number(value.get("year")?)?).ok()?;
    let month = u32::try_from(number(value.get("month")?)?).ok()?;
    (1..=12)
        .contains(&month)
        .then_some(model::ActivityMonth { year, month })
}

/// O artista `value`, com os streams de `entry`.
fn artist(value: &Value, entry: &Value) -> Option<model::ActivityArtist> {
    let id = u64::try_from(number(value.get("id")?)?).ok()?;
    let image = |key: &str| filled(value, key).map(|uuid| model::Image(uuid.to_string()));
    Some(model::ActivityArtist {
        id: model::ArtistId(id),
        name: filled(value, "name")?.to_string(),
        streams: entry
            .get("nrOfStreams")
            .and_then(number)
            .and_then(|count| u64::try_from(count).ok())
            .unwrap_or(0),
        picture: image("picture"),
        cover: image("selectedAlbumCoverFallback"),
        color: filled(value, "vibrantColor").and_then(color),
    })
}

/// `#rrggbb`, `#rrggbbaa` ou `#rgb`.
fn color(text: &str) -> Option<[u8; 3]> {
    let hex = text.strip_prefix('#')?;
    let channel = |range: std::ops::Range<usize>| u8::from_str_radix(hex.get(range)?, 16).ok();
    match hex.len() {
        6 | 8 => Some([channel(0..2)?, channel(2..4)?, channel(4..6)?]),
        3 => Some([
            channel(0..1)? * 17,
            channel(1..2)? * 17,
            channel(2..3)? * 17,
        ]),
        _ => None,
    }
}

/// O "Learn more" abre o endereço no navegador: só página web fica.
fn disclaimer(value: &Value) -> Option<model::ActivityDisclaimer> {
    let url = filled(value, "url")
        .and_then(|url| url::Url::parse(url).ok())
        .filter(|url| matches!(url.scheme(), "http" | "https") && url.host_str().is_some())
        .map(String::from);
    Some(model::ActivityDisclaimer {
        text: filled(value, "text")?.to_string(),
        url,
    })
}
