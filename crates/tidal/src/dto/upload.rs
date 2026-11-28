//! Os documentos JSON:API do TIDAL Upload: o que se lê (artista,
//! lançamentos, faixas, o link assinado) e os corpos de criação — as formas
//! são as do OpenAPI do TIDAL.

use serde_json::{Value, json};

use crate::upload::{ReleasePage, UploadArtist, UploadLink, UploadRelease, UploadTrack};

/// A largura de capa procurada.
const COVER_WIDTH: u64 = 640;

/// O id de um recurso, texto ou número.
pub(crate) fn id_of(entry: &Value) -> Option<String> {
    match &entry["id"] {
        Value::String(id) if !id.is_empty() => Some(id.clone()),
        Value::Number(id) => Some(id.to_string()),
        _ => None,
    }
}

fn entries(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

/// A entrada de `included` por `(type, id)`.
fn included<'a>(document: &'a Value, kind: &str, id: &str) -> Option<&'a Value> {
    entries(&document["included"])
        .find(|entry| entry["type"].as_str() == Some(kind) && id_of(entry).as_deref() == Some(id))
}

fn next_cursor(document: &Value) -> Option<String> {
    document["links"]["meta"]["nextCursor"]
        .as_str()
        .filter(|cursor| !cursor.is_empty())
        .map(str::to_string)
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

/// O primeiro recurso ligado por `relation`.
fn related<'a>(
    document: &'a Value,
    entry: &Value,
    relation: &str,
    kind: &str,
) -> Option<&'a Value> {
    let id = id_of(entry["relationships"][relation]["data"].get(0)?)?;
    included(document, kind, &id)
}

pub(crate) fn artist(document: &Value) -> Option<UploadArtist> {
    let entry = entries(&document["data"]).next()?;
    Some(UploadArtist {
        id: id_of(entry)?,
        name: text(&entry["attributes"]["name"]),
    })
}

/// A imagem do artwork na largura mais perto da procurada.
fn cover(artwork: &Value) -> Option<String> {
    entries(&artwork["attributes"]["files"])
        .filter_map(|file| {
            let width = file["meta"]["width"].as_u64().unwrap_or(0);
            Some((width.abs_diff(COVER_WIDTH), file["href"].as_str()?))
        })
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, href)| href.to_string())
}

pub(crate) fn releases(document: &Value) -> ReleasePage {
    let items = entries(&document["data"])
        .filter_map(|entry| {
            let attributes = &entry["attributes"];
            Some(UploadRelease {
                id: id_of(entry)?,
                title: text(&attributes["title"]),
                artist_name: related(document, entry, "artists", "artists")
                    .map(|artist| text(&artist["attributes"]["name"]))
                    .unwrap_or_default(),
                cover: related(document, entry, "coverArt", "artworks").and_then(cover),
                public: attributes["accessType"].as_str() == Some("PUBLIC"),
                tracks: attributes["numberOfItems"].as_u64().unwrap_or(0) as u32,
            })
        })
        .collect();
    ReleasePage {
        items,
        next: next_cursor(document),
    }
}

/// As faixas de uma página e o cursor da seguinte.
pub(crate) fn tracks(document: &Value) -> (Vec<UploadTrack>, Option<String>) {
    let tracks = entries(&document["data"])
        .filter(|entry| entry["type"].as_str() == Some("tracks"))
        .filter_map(|entry| {
            let id = id_of(entry)?;
            let track = included(document, "tracks", &id);
            let source = track
                .and_then(|track| id_of(&track["relationships"]["sourceFile"]["data"]))
                .and_then(|source| included(document, "trackSourceFiles", &source));
            Some(UploadTrack {
                title: track
                    .map(|track| text(&track["attributes"]["title"]))
                    .unwrap_or_default(),
                file: crate::upload::file_state(source),
                id,
            })
        })
        .collect();
    (tracks, next_cursor(document))
}

pub(crate) fn upload_link(attributes: &Value) -> Option<UploadLink> {
    let link = super::playlist_edit::parse_upload_link(attributes)?;
    Some(UploadLink {
        href: link.href,
        method: link.method,
        headers: link.headers,
    })
}

pub(crate) fn release_body(title: &str, artist: &str) -> Value {
    json!({"data": {
        "type": "albums",
        "attributes": {"albumType": "SINGLE", "title": title},
        "relationships": {"artists": {"data": [{"id": artist, "type": "artists"}]}},
    }})
}

pub(crate) fn track_body(title: &str, release: &str, artist: &str) -> Value {
    json!({"data": {
        "type": "tracks",
        "attributes": {"accessType": "UNLISTED", "title": title},
        "relationships": {
            "albums": {"data": [{"id": release, "type": "albums"}]},
            "artists": {"data": [{"id": artist, "type": "artists"}]},
        },
    }})
}

pub(crate) fn source_body(track: &str, md5_hex: &str, size: u64) -> Value {
    json!({"data": {
        "type": "trackSourceFiles",
        "attributes": {"md5Hash": md5_hex, "size": size},
        "relationships": {"track": {"data": {"id": track, "type": "tracks"}}},
    }})
}
