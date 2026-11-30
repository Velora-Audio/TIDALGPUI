//! Os DTOs do catálogo (`v1/tracks`, `v1/albums`, `v1/artists` e as
//! listas paginadas) e a conversão para o `model`, num só lugar para os
//! endpoints e a busca reutilizarem — incluindo a discografia do artista
//! (o dedupe de versões), a biografia (a marcação do TIDAL em texto) e os
//! documentos JSON:API do `openapi.tidal.com` (similares e seguidores).

use std::collections::HashMap;

use super::text;
use serde::Deserialize;
use serde_json::Value;
use tidalgpui_model as model;

/// O id do TIDAL: chega como número, mas alguns endpoints o mandam como
/// texto.
pub(crate) fn id_u64<'de, D>(deserializer: D) -> Result<u64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum RawId {
        Number(u64),
        Text(String),
    }
    match RawId::deserialize(deserializer)? {
        RawId::Number(id) => Ok(id),
        RawId::Text(id) => id.trim().parse::<u64>().map_err(serde::de::Error::custom),
    }
}

/// Um campo que veio `null` vale o padrão (o TIDAL manda `null` em listas).
pub(crate) fn null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// O artista: sozinho no `v1/artists/{id}` e dentro de faixas e álbuns.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct ArtistDto {
    #[serde(deserialize_with = "id_u64")]
    pub id: u64,
    pub name: Option<String>,
    pub picture: Option<String>,
}

impl ArtistDto {
    pub(crate) fn into_artist_ref(self) -> model::ArtistRef {
        model::ArtistRef {
            id: model::ArtistId(self.id),
            name: text(&self.name).unwrap_or_default().to_string(),
            picture: text(&self.picture).map(|uuid| model::Image(uuid.to_string())),
        }
    }

    pub(crate) fn into_artist(self) -> model::Artist {
        model::Artist {
            id: model::ArtistId(self.id),
            name: text(&self.name).unwrap_or_default().to_string(),
            picture: text(&self.picture).map(|uuid| model::Image(uuid.to_string())),
        }
    }
}

/// Os artistas da resposta: a lista, ou o campo único quando a lista não
/// veio (alguns endpoints mandam só `artist`).
pub(crate) fn artist_refs(
    single: Option<ArtistDto>,
    list: Vec<ArtistDto>,
) -> Vec<model::ArtistRef> {
    let mut artists = list;
    if artists.is_empty() {
        artists.extend(single);
    }
    artists
        .into_iter()
        .map(ArtistDto::into_artist_ref)
        .collect()
}

/// O álbum resumido que a faixa traz (`track.album`).
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct AlbumRefDto {
    #[serde(deserialize_with = "id_u64")]
    pub id: u64,
    pub title: Option<String>,
    pub cover: Option<String>,
}

impl AlbumRefDto {
    pub(crate) fn into_album_ref(self) -> model::AlbumRef {
        model::AlbumRef {
            id: model::AlbumId(self.id),
            title: text(&self.title).unwrap_or_default().to_string(),
            cover: text(&self.cover).map(|uuid| model::Image(uuid.to_string())),
        }
    }
}

/// A faixa (`v1/tracks/{id}` e os itens das listas paginadas).
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct TrackDto {
    #[serde(deserialize_with = "id_u64")]
    pub id: u64,
    pub title: Option<String>,
    pub version: Option<String>,
    /// Segundos.
    pub duration: Option<u32>,
    pub track_number: Option<u32>,
    pub volume_number: Option<u32>,
    pub explicit: Option<bool>,
    /// O rótulo de conteúdo feito com IA do TIDAL (regra 14).
    pub ai: Option<bool>,
    pub audio_quality: Option<String>,
    pub allow_streaming: Option<bool>,
    pub stream_ready: Option<bool>,
    /// O ISRC da gravação (`tracks/{id}` e os itens das listas o trazem).
    pub isrc: Option<String>,
    /// Quando a faixa entrou na playlist (os itens do v1 o trazem).
    pub date_added: Option<String>,
    /// Quem adicionou a faixa (só o web API traz; o v1 deixa `None`).
    pub added_by: Option<String>,
    pub artist: Option<ArtistDto>,
    #[serde(deserialize_with = "null_default")]
    pub artists: Vec<ArtistDto>,
    pub album: Option<AlbumRefDto>,
}

impl TrackDto {
    pub(crate) fn into_track(self) -> model::Track {
        model::Track {
            id: model::TrackId(self.id),
            title: text(&self.title).unwrap_or_default().to_string(),
            version: text(&self.version).map(str::to_string),
            duration_secs: self.duration.unwrap_or(0),
            track_number: self.track_number.unwrap_or(0),
            volume_number: self.volume_number.unwrap_or(0),
            explicit: self.explicit.unwrap_or(false),
            ai: self.ai.unwrap_or(false),
            quality: text(&self.audio_quality).and_then(model::AudioQuality::from_api),
            streamable: self.stream_ready.unwrap_or(false) || self.allow_streaming.unwrap_or(false),
            artists: artist_refs(self.artist, self.artists),
            album: self.album.map(AlbumRefDto::into_album_ref),
            isrc: text(&self.isrc).map(str::to_string),
            date_added: text(&self.date_added).map(str::to_string),
            added_by: text(&self.added_by).map(str::to_string),
        }
    }
}

/// As tags de qualidade do TIDAL (`mediaMetadata.tags`).
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
pub(crate) struct RawMediaMetadata {
    #[serde(deserialize_with = "null_default")]
    pub tags: Vec<String>,
}

/// As tags de qualidade do álbum: o `mediaMetadata.tags`, ou o
/// `audioQuality` quando as tags não vêm (como o TidalFast lê).
fn quality_tags(audio_quality: Option<&str>, metadata: Option<RawMediaMetadata>) -> Vec<String> {
    match metadata.map(|metadata| metadata.tags) {
        Some(tags) if !tags.is_empty() => tags,
        _ => audio_quality.map(str::to_string).into_iter().collect(),
    }
}

/// Os créditos P/C do lançamento a partir do `copyright` solto do v1:
/// o prefixo `(P)`/`℗` vira `P` e o resto (incluindo `(C)`/`©`) vira
/// `C`; vazio ou ausente não vira linha.
fn copyrights(copyright: &Option<String>) -> Vec<model::Copyright> {
    let line = match text(copyright) {
        Some(line) => line,
        None => return Vec::new(),
    };
    let kind = if line.starts_with("(P)") || line.starts_with('℗') {
        model::CopyrightKind::P
    } else {
        model::CopyrightKind::C
    };
    vec![model::Copyright {
        kind,
        text: line.to_string(),
    }]
}

/// O álbum (`v1/albums/{id}`).
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct AlbumDto {
    #[serde(deserialize_with = "id_u64")]
    pub id: u64,
    pub title: Option<String>,
    /// Segundos.
    pub duration: Option<u32>,
    pub number_of_tracks: Option<u32>,
    pub release_date: Option<String>,
    pub cover: Option<String>,
    pub copyright: Option<String>,
    pub explicit: Option<bool>,
    pub audio_quality: Option<String>,
    pub media_metadata: Option<RawMediaMetadata>,
    pub video_cover: Option<String>,
    pub artist: Option<ArtistDto>,
    #[serde(deserialize_with = "null_default")]
    pub artists: Vec<ArtistDto>,
}

impl AlbumDto {
    pub(crate) fn into_album(self) -> model::Album {
        model::Album {
            id: model::AlbumId(self.id),
            title: text(&self.title).unwrap_or_default().to_string(),
            cover: text(&self.cover).map(|uuid| model::Image(uuid.to_string())),
            release_date: text(&self.release_date).map(str::to_string),
            number_of_tracks: self.number_of_tracks.unwrap_or(0),
            duration_secs: self.duration.unwrap_or(0),
            explicit: self.explicit.unwrap_or(false),
            quality: text(&self.audio_quality).and_then(model::AudioQuality::from_api),
            artists: artist_refs(self.artist, self.artists),
            copyright: text(&self.copyright).map(str::to_string),
            copyrights: copyrights(&self.copyright),
            quality_tags: quality_tags(text(&self.audio_quality), self.media_metadata),
            video_cover: text(&self.video_cover).map(str::to_string),
        }
    }
}

/// O envelope `limit`/`offset`/`totalNumberOfItems` das listas do v1.
#[derive(Debug, serde::Deserialize)]
#[serde(
    default,
    rename_all = "camelCase",
    bound(deserialize = "T: serde::Deserialize<'de>")
)]
pub(crate) struct PageDto<T> {
    pub limit: Option<u32>,
    pub offset: Option<u32>,
    pub total_number_of_items: Option<u32>,
    #[serde(deserialize_with = "null_default")]
    pub items: Vec<T>,
}

impl<T> Default for PageDto<T> {
    fn default() -> Self {
        Self {
            limit: None,
            offset: None,
            total_number_of_items: None,
            items: Vec::new(),
        }
    }
}

impl<T> PageDto<T> {
    /// A página do `model` com cada entrada convertido. O `limit` é o que
    /// a resposta trouxe; sem ele, o que foi pedido (a janela que se
    /// tentou cobrir).
    pub(crate) fn into_page<U>(
        self,
        asked_limit: u32,
        convert: impl FnMut(T) -> U,
    ) -> model::Page<U> {
        let scanned = self.items.len() as u32;
        model::Page {
            items: self.items.into_iter().map(convert).collect(),
            offset: self.offset.unwrap_or(0),
            limit: self.limit.unwrap_or(asked_limit),
            total: self.total_number_of_items.unwrap_or(0),
            scanned,
        }
    }
}

/// A playlist (`v1/playlists/{uuid}`): o uuid é o id e as capas
/// (`image`/`squareImage`) são uuids de imagem.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct PlaylistDto {
    pub uuid: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub creator: Option<CreatorDto>,
    pub image: Option<String>,
    pub square_image: Option<String>,
    pub number_of_tracks: Option<u32>,
    /// Segundos.
    pub duration: Option<u32>,
    pub last_updated: Option<String>,
    pub public_playlist: Option<bool>,
}

/// O criador da playlist (`{id, name}`); playlists de usuário nem sempre
/// trazem o nome.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct CreatorDto {
    pub name: Option<String>,
}

impl PlaylistDto {
    pub(crate) fn into_playlist(self) -> model::Playlist {
        model::Playlist {
            id: model::PlaylistId(text(&self.uuid).unwrap_or_default().to_string()),
            title: text(&self.title).unwrap_or_default().to_string(),
            description: text(&self.description).map(str::to_string),
            creator_name: self
                .creator
                .and_then(|creator| text(&creator.name).map(str::to_string)),
            image: text(&self.image).map(|uuid| model::Image(uuid.to_string())),
            square_image: text(&self.square_image).map(|uuid| model::Image(uuid.to_string())),
            number_of_tracks: self.number_of_tracks.unwrap_or(0),
            duration_secs: self.duration.unwrap_or(0),
            last_updated: text(&self.last_updated).map(str::to_string),
            public: self.public_playlist,
            followers: None,
        }
    }
}

/// `{ "item": {…faixa…}, "type": "track" }`: como as listas de itens de
/// playlist e mix embrulham cada entrada (vídeos entram como `video`).
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
pub(crate) struct WrappedTrackDto {
    pub item: Option<TrackDto>,
    #[serde(rename = "type")]
    pub kind: Option<String>,
}

impl WrappedTrackDto {
    /// Vídeos andam junto nas listas; este cliente toca só faixa.
    fn is_track(&self) -> bool {
        self.kind
            .as_deref()
            .is_none_or(|kind| kind.eq_ignore_ascii_case("track"))
    }
}

/// A página de itens embrulhados: só faixas seguem; o `total` é o do
/// envelope, que conta tudo, e o `limit` é a janela que o TIDAL respondeu
/// (senão a pedida) — por isso a paginação segue certa com vídeo pulado.
pub(crate) fn into_track_page(
    page: PageDto<WrappedTrackDto>,
    asked_limit: u32,
) -> model::Page<model::Track> {
    let offset = page.offset.unwrap_or(0);
    let limit = page.limit.unwrap_or(asked_limit);
    let total = page.total_number_of_items.unwrap_or(0);
    let scanned = page.items.len() as u32;
    model::Page {
        items: page
            .items
            .into_iter()
            .filter(WrappedTrackDto::is_track)
            .filter_map(|entry| entry.item)
            .map(TrackDto::into_track)
            .collect(),
        offset,
        limit,
        total,
        scanned,
    }
}

/// A resposta de `v1/search`: uma página por tipo pedido (`topHit` e
/// `videos` não interessam a este cliente e são ignorados).
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct SearchDto {
    #[serde(deserialize_with = "null_default")]
    artists: PageDto<ArtistDto>,
    #[serde(deserialize_with = "null_default")]
    albums: PageDto<AlbumDto>,
    #[serde(deserialize_with = "null_default")]
    tracks: PageDto<TrackDto>,
    #[serde(deserialize_with = "null_default")]
    playlists: PageDto<PlaylistDto>,
}

impl SearchDto {
    pub(crate) fn into_search_results(self, asked_limit: u32) -> model::SearchResults {
        model::SearchResults {
            artists: self.artists.into_page(asked_limit, ArtistDto::into_artist),
            albums: self.albums.into_page(asked_limit, AlbumDto::into_album),
            tracks: self.tracks.into_page(asked_limit, TrackDto::into_track),
            playlists: self
                .playlists
                .into_page(asked_limit, PlaylistDto::into_playlist),
        }
    }
}

// ---- discografia do artista ---------------------------------------------------------

/// Uma versão de cada título (maiúsculas e minúsculas iguais), a explícita
/// quando há uma, no lugar da primeira versão do título: é o que a página
/// do TIDAL mostra, porque `artists/{id}/albums` lista todas as versões
/// de cada lançamento, limpa e explícita, sem ordem estável.
pub(crate) fn one_version_per_title(albums: Vec<model::Album>) -> Vec<model::Album> {
    let mut kept: Vec<model::Album> = Vec::with_capacity(albums.len());
    let mut first_at: HashMap<String, usize> = HashMap::new();
    for album in albums {
        let title = album.title.to_lowercase();
        match first_at.get(&title) {
            Some(&at) => {
                if album.explicit && !kept[at].explicit {
                    kept[at] = album;
                }
            }
            None => {
                first_at.insert(title, kept.len());
                kept.push(album);
            }
        }
    }
    kept
}

// ---- biografia ----------------------------------------------------------------------

/// A biografia (`artists/{id}/bio`): `{source, text}`, com o texto na
/// marcação do TIDAL (`<br/>`, `[wimpLink artistId="…"…]…[/wimpLink]`).
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct BioDto {
    pub text: Option<String>,
    /// "TiVo", "Wikipedia", … quando o TIDAL nomeia uma.
    pub source: Option<String>,
}

impl BioDto {
    /// O texto da biografia em texto corrido (a marcação vira texto e
    /// quebra de linha); vazia, em branco ou só de marcação vale `None`.
    pub(crate) fn into_bio(self) -> Option<String> {
        let plain = bio_plain(text(&self.text)?);
        text(&Some(plain)).map(str::to_string)
    }
}

/// A marcação da biografia do TIDAL em texto corrido: `<br/>` vira quebra
/// de linha, `[wimpLink …]rótulo[/wimpLink]` fica com o rótulo e as
/// outras marcações somem; colchete sem fecho fica como veio (o rótulo de
/// um link é o que está fora da marcação, então nenhuma delas precisa ser
/// entendida de verdade).
pub(crate) fn bio_plain(markup: &str) -> String {
    let mut out = String::with_capacity(markup.len());
    let mut rest = markup;
    while let Some(start) = rest.find(['[', '<']) {
        out.push_str(&rest[..start]);
        let close = if rest[start..].starts_with('[') {
            ']'
        } else {
            '>'
        };
        match rest[start..].find(close) {
            Some(end) => {
                let tag = &rest[start + 1..start + end];
                if tag.eq_ignore_ascii_case("br")
                    || tag.eq_ignore_ascii_case("br/")
                    || tag.eq_ignore_ascii_case("br /")
                {
                    out.push('\n');
                }
                rest = &rest[start + end + 1..];
            }
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

// ---- rádio e mix ---------------------------------------------------------------------

/// A resposta de `tracks/{id}/mix` e `artists/{id}/mix`: o id do mix que
/// a faixa (ou o artista) semeia; vazio quando não há um.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct MixRefDto {
    pub id: Option<String>,
}

impl MixRefDto {
    pub(crate) fn into_id(self) -> Option<model::MixId> {
        text(&self.id).map(|id| model::MixId(id.to_string()))
    }
}

// ---- créditos -----------------------------------------------------------------------

/// Uma entrada dos créditos do lançamento (`albums/{id}/credits`): o
/// papel e quem o exerceu (`{"type": "Producer", "contributors":
/// [{"name": "…"}]}`), a mesma forma de `tracks/{id}/credits`.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct CreditsEntryDto {
    /// O papel: "Main Artist", "Producer", "Mixing Engineer", …
    #[serde(rename = "type")]
    pub kind: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub contributors: Vec<CreditContributorDto>,
}

/// Quem exerce um papel nos créditos.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct CreditContributorDto {
    pub id: Option<u64>,
    pub name: Option<String>,
}

/// Os créditos achatados: uma linha por pessoa, na ordem do TIDAL, com o
/// papel da entrada (`None` quando a entrada não o nomeia). Papel sem
/// gente e gente sem nome somem — nunca viram linha.
pub(crate) fn into_credits(entries: Vec<CreditsEntryDto>) -> Vec<model::Credit> {
    entries
        .into_iter()
        .flat_map(|entry| {
            let role = text(&entry.kind).map(str::to_string);
            entry
                .contributors
                .into_iter()
                .filter_map(move |person| {
                    let name = text(&person.name).map(str::to_string)?;
                    Some(model::Credit {
                        name,
                        role: role.clone(),
                        artist_id: person.id.map(model::ArtistId),
                    })
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Uma entrada de `albums/{id}/items/credits`: os créditos de uma faixa
/// do álbum e a própria faixa (vídeo entra como `type: "video"` e sai).
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct CreditsItemDto {
    #[serde(rename = "type")]
    pub kind: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub credits: Vec<CreditsEntryDto>,
    pub item: Option<TrackDto>,
}

impl CreditsItemDto {
    /// Vídeos andam junto nas listas; os créditos por faixa são de faixa.
    fn is_track(&self) -> bool {
        self.kind
            .as_deref()
            .is_none_or(|kind| kind.eq_ignore_ascii_case("track"))
    }

    /// O id vem da faixa; entrada sem faixa (o TIDAL não manda, mas o id
    /// 0 não pode vazar) é pulada.
    fn into_track_credits(self) -> Option<model::TrackCredits> {
        Some(model::TrackCredits {
            track_id: model::TrackId(self.item?.id),
            credits: into_credits(self.credits),
        })
    }
}

/// A página de créditos por faixa: cada entrada vira `TrackCredits`, o
/// vídeo sai e o `total`/`limit` seguem o envelope (como em
/// `into_track_page`, a paginação fica certa com o vídeo pulado).
pub(crate) fn into_track_credits_page(
    page: PageDto<CreditsItemDto>,
    asked_limit: u32,
) -> model::Page<model::TrackCredits> {
    let offset = page.offset.unwrap_or(0);
    let limit = page.limit.unwrap_or(asked_limit);
    let total = page.total_number_of_items.unwrap_or(0);
    let scanned = page.items.len() as u32;
    model::Page {
        items: page
            .items
            .into_iter()
            .filter(CreditsItemDto::is_track)
            .filter_map(CreditsItemDto::into_track_credits)
            .collect(),
        offset,
        limit,
        total,
        scanned,
    }
}

// ---- openapi (JSON:API) ---------------------------------------------------------------

/// Os artistas de um documento JSON:API de
/// `artists/{id}/relationships/similarArtists`: os identificadores de
/// `data` resolvidos, na ordem, nos recursos completos de `included`;
/// identificador sem recurso (e recurso sem id numérico) é pulado.
pub(crate) fn jsonapi_artists(document: &Value) -> Vec<model::Artist> {
    let included = included_of(document);
    data_of(document)
        .into_iter()
        .filter_map(|identifier| {
            let kind = identifier.get("type")?.as_str()?;
            let id = id_text(identifier)?;
            let resource = *included.get(&(kind, id))?;
            jsonapi_artist(resource, &included)
        })
        .collect()
}

/// `data.attributes.numberOfFollowers` de um artista do openapi; sem
/// contagem no documento vale `None` (a linha some na página).
pub(crate) fn jsonapi_followers(document: &Value) -> Option<u64> {
    document
        .pointer("/data/attributes/numberOfFollowers")
        .and_then(Value::as_u64)
}

/// O cursor da página seguinte de um documento JSON:API: o
/// `links.meta.nextCursor`, senão o `page[cursor]` de `links.next` — já
/// decodificado, porque o TIDAL o manda percent-escapado e ele volta
/// como valor de query.
pub(crate) fn jsonapi_cursor(document: &Value) -> Option<String> {
    if let Some(cursor) = document
        .pointer("/links/meta/nextCursor")
        .and_then(Value::as_str)
    {
        return (!cursor.trim().is_empty()).then(|| percent_decode(cursor));
    }
    let next = document.pointer("/links/next").and_then(Value::as_str)?;
    let (_, query) = next.split_once('?')?;
    query.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        (key == "page%5Bcursor%5D" || key == "page[cursor]").then(|| percent_decode(value))
    })
}

/// Os recursos completos de `included`, por `(tipo, id)`.
fn included_of(document: &Value) -> HashMap<(&str, String), &Value> {
    document
        .get("included")
        .and_then(Value::as_array)
        .map(|resources| {
            resources
                .iter()
                .filter_map(|resource| {
                    Some((
                        (resource.get("type")?.as_str()?, id_text(resource)?),
                        resource,
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// O `data` do documento: a lista, ou o único recurso de uma leitura
/// simples; nada vale lista vazia.
fn data_of(document: &Value) -> Vec<&Value> {
    match document.get("data") {
        Some(Value::Array(entries)) => entries.iter().collect(),
        Some(single @ Value::Object(_)) => vec![single],
        _ => Vec::new(),
    }
}

/// O id de um recurso ou identificador JSON:API como texto (chega número
/// ou texto); vazio vale `None`.
fn id_text(resource: &Value) -> Option<String> {
    match resource.get("id")? {
        Value::String(text) => {
            let id = text.trim();
            (!id.is_empty()).then(|| id.to_string())
        }
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

/// Um recurso `artists` do openapi: o nome e a capa do `profileArt` (o
/// uuid atrás do endereço do arquivo de imagem). `None` quando o id não é
/// numérico — o `model` numera os artistas, e um id 0 não pode vazar.
fn jsonapi_artist(
    resource: &Value,
    included: &HashMap<(&str, String), &Value>,
) -> Option<model::Artist> {
    let id = id_text(resource).and_then(|id| id.parse::<u64>().ok())?;
    let picture = resource
        .pointer("/relationships/profileArt/data")
        .and_then(|data| match data {
            Value::Array(entries) => entries.first(),
            single @ Value::Object(_) => Some(single),
            _ => None,
        })
        .and_then(|identifier| {
            let kind = identifier.get("type")?.as_str()?;
            included.get(&(kind, id_text(identifier)?)).copied()
        })
        .and_then(|artwork| jsonapi_artwork_uuid(artwork).map(model::Image));
    Some(model::Artist {
        id: model::ArtistId(id),
        name: resource
            .pointer("/attributes/name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or_default()
            .to_string(),
        picture,
    })
}

/// O uuid de imagem (com hífens, como o v1 o manda) atrás do endereço de
/// um arquivo de capa do openapi
/// (`…/images/{uuid por barras}/{W}x{H}.jpg`).
fn jsonapi_artwork_uuid(artwork: &Value) -> Option<String> {
    let files = artwork.pointer("/attributes/files")?.as_array()?;
    files.iter().find_map(|file| {
        let path = file.get("href")?.as_str()?.split("/images/").nth(1)?;
        let parts: Vec<&str> = path.split('/').collect();
        // Cinco grupos do uuid, depois o nome do arquivo.
        (parts.len() == 6).then(|| parts[..5].join("-"))
    })
}

/// `%XX` decodificado; o `+` fica (cursor não é form-urlencoded) e o que
/// não decodifica segue como veio.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%'
            && at + 3 <= bytes.len()
            && bytes[at + 1..at + 3].iter().all(u8::is_ascii_hexdigit)
        {
            out.push(
                u8::from_str_radix(
                    std::str::from_utf8(&bytes[at + 1..at + 3]).unwrap_or(""),
                    16,
                )
                .unwrap_or(b'%'),
            );
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn track_without_artist_list_uses_the_single_artist() {
        let dto: TrackDto =
            serde_json::from_str(r#"{"id":7,"title":"Só","artist":{"id":1,"name":"Um"}}"#)
                .expect("faixa");
        let track = dto.into_track();
        assert_eq!(
            track.artists,
            vec![model::ArtistRef {
                id: model::ArtistId(1),
                name: "Um".into(),
                picture: None,
            }]
        );
        assert_eq!(track.album, None);
        assert_eq!(track.quality, None);
        assert!(!track.streamable);
        assert_eq!(track.duration_secs, 0);
    }

    #[test]
    fn album_reads_quality_tags_video_cover_picture_and_copyrights() {
        // A fixture do álbum: tags do `mediaMetadata`, `videoCover`, a
        // foto do artista e o `(P)` dos créditos.
        let dto: AlbumDto = serde_json::from_str(
            r#"{"id":77646164,"title":"Random Access Memories","cover":"7e58f111-5b1a-492a-aaf1-88fb55ce8a44",
                "releaseDate":"2013-05-17","numberOfTracks":13,"duration":4473,"explicit":false,
                "audioQuality":"LOSSLESS","mediaMetadata":{"tags":["LOSSLESS","HIRES_LOSSLESS"]},
                "videoCover":"687b8308-7758-43f1-95eb-42915f65dd9c","copyright":"(P) 2013 Daft Life Limited",
                "artist":{"id":8847,"name":"Daft Punk","picture":"5e5f5c1b-0f34-4b62-9b54-0d6cbe4ec2a1"},
                "artists":[{"id":8847,"name":"Daft Punk","picture":"5e5f5c1b-0f34-4b62-9b54-0d6cbe4ec2a1"}]}"#,
        )
        .expect("álbum");
        let album = dto.into_album();
        assert_eq!(
            album.quality_tags,
            vec!["LOSSLESS".to_string(), "HIRES_LOSSLESS".to_string()]
        );
        assert_eq!(
            album.video_cover.as_deref(),
            Some("687b8308-7758-43f1-95eb-42915f65dd9c")
        );
        assert_eq!(
            album.artists[0].picture,
            Some(model::Image("5e5f5c1b-0f34-4b62-9b54-0d6cbe4ec2a1".into()))
        );
        assert_eq!(
            album.copyrights,
            vec![model::Copyright {
                kind: model::CopyrightKind::P,
                text: "(P) 2013 Daft Life Limited".into(),
            }]
        );
    }

    #[test]
    fn album_without_the_new_keys_uses_defaults() {
        // O JSON antigo não tem os campos novos: tudo volta ao padrão.
        let dto: AlbumDto = serde_json::from_str(r#"{"id":1,"title":"T"}"#).expect("álbum mínimo");
        let album = dto.into_album();
        assert!(album.quality_tags.is_empty());
        assert_eq!(album.video_cover, None);
        assert!(album.copyrights.is_empty());
        assert_eq!(album.artists, Vec::new());
    }

    #[test]
    fn copyright_c_prefix_maps_to_c_and_tags_fall_back_to_audio_quality() {
        // O `(C)`/`©` dos créditos vira `C`; sem tags, o `audioQuality`
        // vira as tags (como o TidalFast faz).
        let dto: AlbumDto = serde_json::from_str(
            r#"{"id":2,"copyright":"(C) 2020 Exemplo","audioQuality":"LOSSLESS"}"#,
        )
        .expect("álbum");
        let album = dto.into_album();
        assert_eq!(
            album.copyrights,
            vec![model::Copyright {
                kind: model::CopyrightKind::C,
                text: "(C) 2020 Exemplo".into(),
            }]
        );
        assert_eq!(album.quality_tags, vec!["LOSSLESS".to_string()]);
        // Sem `videoCover`, sem capa animada.
        assert_eq!(album.video_cover, None);
    }

    #[test]
    fn track_artist_picture_is_read() {
        let dto: TrackDto = serde_json::from_str(
            r#"{"id":1,"artist":{"id":8847,"name":"Daft Punk","picture":"5e5f5c1b-0f34-4b62-9b54-0d6cbe4ec2a1"}}"#,
        )
        .expect("faixa");
        assert_eq!(
            dto.into_track().artists[0].picture,
            Some(model::Image("5e5f5c1b-0f34-4b62-9b54-0d6cbe4ec2a1".into()))
        );
    }

    /// (regra 14) O rótulo de IA do TIDAL: o campo `ai` chega no JSON e
    /// vira `Track.ai`; ausente vale `false` (fixtures antigas).
    #[test]
    fn track_ai_label_parses_and_defaults_false() {
        let dto: TrackDto = serde_json::from_str(r#"{"id":1,"ai":true}"#).expect("faixa");
        assert!(dto.into_track().ai);
        let dto: TrackDto = serde_json::from_str(r#"{"id":2}"#).expect("faixa");
        assert!(!dto.into_track().ai);
    }

    #[test]
    fn track_is_streamable_when_either_flag_is_true() {
        let parse = |json: &str| -> model::Track {
            serde_json::from_str::<TrackDto>(json)
                .expect("faixa")
                .into_track()
        };
        assert!(parse(r#"{"id":1,"streamReady":true}"#).streamable);
        assert!(parse(r#"{"id":1,"allowStreaming":true}"#).streamable);
        assert!(!parse(r#"{"id":1,"allowStreaming":false}"#).streamable);
    }

    #[test]
    fn track_id_accepts_text_and_blank_texts_are_none() {
        let dto: TrackDto =
            serde_json::from_str(r#"{"id":"77646168","version":"  ","album":null}"#)
                .expect("id em texto");
        assert_eq!(dto.id, 77_646_168);
        let track = dto.into_track();
        assert_eq!(track.version, None);
        assert_eq!(track.album, None);
    }

    #[test]
    fn page_envelope_maps_offset_limit_total() {
        let page: PageDto<u32> = serde_json::from_str(
            r#"{"limit":10,"offset":20,"totalNumberOfItems":45,"items":[1,2]}"#,
        )
        .expect("página");
        let mapped = page.into_page(10, |number| number);
        assert_eq!(mapped.offset, 20);
        assert_eq!(mapped.limit, 10, "o limit da resposta vale");
        assert_eq!(mapped.total, 45);
        assert_eq!(mapped.items, vec![1, 2]);

        // Sem `limit` na resposta, vale o que foi pedido.
        let page: PageDto<u32> =
            serde_json::from_str(r#"{"offset":20,"totalNumberOfItems":45,"items":[1,2]}"#)
                .expect("sem limit");
        let mapped = page.into_page(10, |number| number);
        assert_eq!(mapped.limit, 10);

        // Envelope vazio: o que foi pedido e zeros, nunca erro.
        let page: PageDto<u32> = serde_json::from_str(r#"{}"#).expect("vazia");
        let mapped = page.into_page(10, |number| number);
        assert_eq!(mapped.offset, 0);
        assert_eq!(mapped.limit, 10);
        assert_eq!(mapped.total, 0);
        assert!(mapped.items.is_empty());
    }

    #[test]
    fn playlist_without_creator_name_maps_none() {
        let dto: PlaylistDto = serde_json::from_str(
            r#"{"uuid":"p-1","title":"Minha","numberOfTracks":2,"creator":{"id":7}}"#,
        )
        .expect("playlist");
        let playlist = dto.into_playlist();
        assert_eq!(playlist.id, model::PlaylistId("p-1".into()));
        assert_eq!(playlist.title, "Minha");
        assert_eq!(playlist.creator_name, None);
        assert_eq!(playlist.number_of_tracks, 2);

        // Com nome no criador, ele segue.
        let dto: PlaylistDto = serde_json::from_str(r#"{"uuid":"p-1","creator":{"name":"Ada"}}"#)
            .expect("playlist com criador");
        assert_eq!(dto.into_playlist().creator_name.as_deref(), Some("Ada"));
    }

    #[test]
    fn playlist_with_video_paginates_by_the_window() {
        let page: PageDto<WrappedTrackDto> = serde_json::from_str(
            r#"{"limit":2,"offset":0,"totalNumberOfItems":2,"items":[
                {"item":{"id":1,"title":"Faixa","duration":60,"allowStreaming":true,
                         "streamReady":true},"type":"track"},
                {"item":{"id":2,"title":"Vídeo","duration":30},"type":"video"}
            ]}"#,
        )
        .expect("página");
        let mapped = into_track_page(page, 2);
        assert_eq!(mapped.total, 2);
        assert_eq!(mapped.limit, 2);
        assert_eq!(mapped.items.len(), 1, "o vídeo é pulado");
        assert_eq!(mapped.items[0].id, model::TrackId(1));
        assert!(mapped.items[0].streamable);
        // O vídeo pulado não convence a paginação de que há mais páginas.
        assert!(!mapped.has_more());
        assert_eq!(mapped.next_offset(), 2);
    }

    /// Um álbum do `model` só com o que o dedupe olha.
    fn album(id: u64, title: &str, explicit: bool) -> model::Album {
        model::Album {
            id: model::AlbumId(id),
            title: title.into(),
            artists: Vec::new(),
            cover: None,
            release_date: None,
            number_of_tracks: 0,
            duration_secs: 0,
            explicit,
            quality: None,
            copyright: None,
            copyrights: Vec::new(),
            quality_tags: Vec::new(),
            video_cover: None,
        }
    }

    #[test]
    fn one_version_per_title_keeps_the_first_and_prefers_the_explicit() {
        let deduped = one_version_per_title(vec![
            album(1, "Discovery", false),
            album(2, "discovery", true), // maiúsculas iguais: mesma versão
            album(3, "Discovery", false),
            album(4, "Homework", false),
            album(5, "Homework", true),
            album(6, "TRON: Legacy", false),
        ]);
        let kept: Vec<(u64, &str, bool)> = deduped
            .iter()
            .map(|a| (a.id.0, a.title.as_str(), a.explicit))
            .collect();
        // A explícita de cada título fica no lugar da primeira versão; a
        // que vem depois de outra explícita é descartada.
        assert_eq!(
            kept,
            [
                (2, "discovery", true),
                (5, "Homework", true),
                (6, "TRON: Legacy", false),
            ]
        );
        assert_eq!(one_version_per_title(Vec::new()), Vec::new());
    }

    #[test]
    fn bio_markup_becomes_plain_text_and_blank_is_none() {
        assert_eq!(bio_plain("A <br/> B"), "A \n B");
        assert_eq!(
            bio_plain(r#"com [wimpLink artistId="9"]Daft Punk[/wimpLink] dentro"#),
            "com Daft Punk dentro"
        );
        assert_eq!(bio_plain("A <i>itálico</i> B"), "A itálico B");
        assert_eq!(bio_plain("colchete solto [tag"), "colchete solto [tag");
        assert_eq!(bio_plain(""), "");
        // A marcação sozinha não é biografia.
        let empty = BioDto {
            text: Some("<br/>".into()),
            source: Some("TiVo".into()),
        };
        assert_eq!(empty.into_bio(), None);
    }

    #[test]
    fn the_jsonapi_cursor_comes_decoded() {
        let meta = json!({"links": {"meta": {"nextCursor": "a%3Db"}}});
        assert_eq!(jsonapi_cursor(&meta).as_deref(), Some("a=b"));
        let link = json!({"links": {"next": "/x?include=y&page%5Bcursor%5D=c%20d"}});
        assert_eq!(jsonapi_cursor(&link).as_deref(), Some("c d"));
        let none = json!({"links": {"self": "/x"}});
        assert_eq!(jsonapi_cursor(&none), None);
        // O '+' fica: cursor não é form-urlencoded.
        let plus = json!({"links": {"meta": {"nextCursor": "a+b%3Dc"}}});
        assert_eq!(jsonapi_cursor(&plus).as_deref(), Some("a+b=c"));
    }

    #[test]
    fn jsonapi_artists_resolve_in_data_order_and_skip_the_unknown() {
        let document = json!({
            "data": [
                {"id": 1, "type": "artists"},
                {"id": "2", "type": "artists"},
                {"id": "gone", "type": "artists"}
            ],
            "included": [
                {"id": "2", "type": "artists", "attributes": {"name": " Dois "}},
                {"id": 1, "type": "artists",
                 "attributes": {"name": "Um"},
                 "relationships": {"profileArt": {"data": {"id": "art", "type": "artworks"}}}},
                {"id": "art", "type": "artworks", "attributes": {"files": [
                    {"href": "https://resources.tidal.com/images/aa/bb/cc/dd/ee/160x160.jpg",
                     "meta": {"width": 160, "height": 160}}
                ]}}
            ]
        });
        let artists = jsonapi_artists(&document);
        assert_eq!(artists.len(), 2, "o identificador sem recurso é pulado");
        assert_eq!(artists[0].id, model::ArtistId(1));
        assert_eq!(artists[0].name, "Um");
        assert_eq!(
            artists[0].picture,
            Some(model::Image("aa-bb-cc-dd-ee".into()))
        );
        assert_eq!(artists[1].id, model::ArtistId(2));
        assert_eq!(artists[1].name, "Dois", "o nome vem aparado");
        assert_eq!(artists[1].picture, None);
        // O id que não é número não pode virar artista com id 0.
        let strange = json!({
            "data": [{"id": "abc", "type": "artists"}],
            "included": [{"id": "abc", "type": "artists", "attributes": {"name": "X"}}]
        });
        assert!(jsonapi_artists(&strange).is_empty());
    }

    #[test]
    fn jsonapi_followers_read_the_count_and_none_without_it() {
        let document = json!({"data": {"id": "9249", "type": "artists",
            "attributes": {"name": "Eminem", "numberOfFollowers": 1951000}}});
        assert_eq!(jsonapi_followers(&document), Some(1_951_000));
        assert_eq!(jsonapi_followers(&json!({"data": {}})), None);
        assert_eq!(jsonapi_followers(&json!({})), None);
    }
}
