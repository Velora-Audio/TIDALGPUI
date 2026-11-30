//! Os DTOs das páginas do TIDAL (`pages/home`, `pages/data/<uuid>`,
//! `pages/<slug>`) e do feed v2 da Home (`home/feed/static`), e a conversão
//! para `Vec<model::Shelf>` num só lugar.
//!
//! Páginas e feed são heterogêneos por natureza: o TIDAL Acrescenta tipos
//! de módulo e de card sem avisar, e tipos desconhecidos são pulados, nunca
//! erro. Por isso o envelope (rows/módulos/items) é lido como
//! `serde_json::Value` e cada entidade conhecida decodifica para o seu DTO
//! tipado (`TrackDto`, `AlbumDto`, … do catálogo, `MixDto` e `VideoDto`
//! daqui — o mix e o vídeo aparecem como cards de página nas duas formas,
//! v1 e v2). Nenhum desses payloads carrega URL de stream: as imagens são
//! uuids de capa (o app monta a URL no tamanho válido), então o `Debug`
//! derivado é seguro aqui.

use std::collections::HashMap;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tidalgpui_model as model;

use super::catalog::{
    AlbumDto, ArtistDto, PlaylistDto, TrackDto, artist_refs, id_u64, null_default,
};
use super::text;

/// Texto presente e não vazio como `String` (ausente, `null` e em branco
/// valem ausente).
fn present(value: &Option<String>) -> Option<String> {
    text(value).map(str::to_string)
}

/// Decodifica um valor na entidade; falha vira `None` (card pulado).
fn decode<T: DeserializeOwned>(value: &Value) -> Option<T> {
    serde_json::from_value(value.clone()).ok()
}

/// Texto presente e não vazio de um campo do envelope.
fn non_empty(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

/// O id do TIDAL como texto: número ou texto (mix e vídeo mandam texto).
fn id_string<'de, D>(deserializer: D) -> Result<String, D::Error>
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
        RawId::Number(id) => Ok(id.to_string()),
        RawId::Text(id) => Ok(id.trim().to_string()),
    }
}

/// O id do TIDAL como texto opcional: número, texto ou `null` (mix e vídeo
/// mandam texto; `artifactId` de promoção pode ser número ou URL).
fn opt_id_string<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = Option::<Value>::deserialize(deserializer)?;
    Ok(raw.and_then(|value| match value {
        Value::String(text) => Some(text.trim().to_string()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }))
}

/// Uma imagem de mix: URL pronta (o TIDAL não dá uuid de mix) com o tamanho.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct MixImageDto {
    #[serde(deserialize_with = "null_default")]
    pub url: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

/// O texto de um card v2 (`titleTextInfo`/`subtitleTextInfo`): a cor só
/// vem no título (o `color` do mix, `#DE6859`).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct TextInfoDto {
    #[serde(deserialize_with = "null_default")]
    pub text: String,
    #[serde(deserialize_with = "null_default")]
    pub color: String,
}

/// O mix nas duas formas em que aparece em páginas: v1 (`title`,
/// `images.{SMALL,MEDIUM,LARGE}`) ou v2 (`titleTextInfo`, `mixImages[]`).
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct MixDto {
    #[serde(deserialize_with = "id_string")]
    pub id: String,
    pub title: Option<String>,
    pub sub_title: Option<String>,
    pub short_subtitle: Option<String>,
    pub mix_type: Option<String>,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    #[serde(default, deserialize_with = "null_default")]
    pub images: HashMap<String, MixImageDto>,
    #[serde(default, deserialize_with = "null_default")]
    pub mix_images: Vec<MixImageDto>,
    pub title_text_info: Option<TextInfoDto>,
    pub subtitle_text_info: Option<TextInfoDto>,
}

impl MixDto {
    pub(crate) fn into_mix(self) -> model::Mix {
        // A cor do título, como o web do TIDAL imprime (`#DE6859`): só
        // vale com `#` na frente, o resto é dado sujo e cai fora.
        let title_color = self
            .title_text_info
            .as_ref()
            .map(|info| info.color.clone())
            .filter(|color| color.starts_with('#'));
        let title = present(&self.title_text_info.map(|info| info.text))
            .or_else(|| present(&self.title))
            .unwrap_or_default();
        let subtitle = present(&self.subtitle_text_info.map(|info| info.text))
            .or_else(|| present(&self.sub_title))
            .or_else(|| present(&self.short_subtitle));
        // A imagem maior, como o TIDAL lista; URL pronta, sem uuid.
        let image_url = self
            .mix_images
            .iter()
            .chain(self.images.values())
            .filter(|image| !image.url.is_empty())
            .max_by_key(|image| image.width.unwrap_or(0))
            .map(|image| image.url.clone());
        model::Mix {
            id: model::MixId(self.id),
            title,
            subtitle,
            image_url,
            mix_type: present(&self.mix_type).or_else(|| present(&self.kind)),
            title_color,
        }
    }
}

/// O vídeo como card de página (`imageId` é o uuid da capa 16:9).
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct VideoDto {
    #[serde(deserialize_with = "id_u64")]
    pub id: u64,
    pub title: Option<String>,
    /// Segundos.
    pub duration: Option<u32>,
    pub image_id: Option<String>,
    pub artist: Option<ArtistDto>,
    #[serde(default, deserialize_with = "null_default")]
    pub artists: Vec<ArtistDto>,
    pub release_date: Option<String>,
}

impl VideoDto {
    pub(crate) fn into_video(self) -> model::Video {
        model::Video {
            id: model::VideoId(self.id),
            title: present(&self.title).unwrap_or_default(),
            artists: artist_refs(self.artist, self.artists),
            cover: present(&self.image_id).map(model::Image),
            duration_secs: self.duration.unwrap_or(0),
            release_date: present(&self.release_date),
        }
    }
}

/// Um card embrulhado (`{type, item}` das listas v1, `{type, data}` do feed
/// v2 e dos "view all").
#[derive(Debug, Deserialize)]
pub(crate) struct WrappedDto {
    #[serde(rename = "type")]
    kind: Option<String>,
    item: Option<Value>,
    data: Option<Value>,
}

/// Um card de promoção (`FEATURED_PROMOTIONS` e cia., `MAGAZINE` do feed).
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct PromotionDto {
    header: Option<String>,
    short_header: Option<String>,
    short_sub_header: Option<String>,
    image_id: Option<String>,
    #[serde(default, deserialize_with = "opt_id_string")]
    artifact_id: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
}

/// O uri no vocabulário do app (`tidal:<tipo>:<id>`) para um card que aponta
/// a uma entidade.
fn entity_path(kind: &str, id: &str) -> String {
    format!("tidal:{}:{}", kind.to_ascii_lowercase(), id)
}

/// A forma normalizada de um tipo de card (`ALBUM_LIST` → `ALBUM`).
fn card_kind(kind: &str) -> String {
    let kind = kind.to_ascii_uppercase();
    let kind = kind.trim_end_matches("_LIST");
    kind.trim_end_matches('S').to_string()
}

/// Uma entidade avulsa de tipo conhecido como cartão, com as marcas que ela
/// mesma carrega; entidade sem id não vira card.
fn card_of(kind: &str, value: &Value) -> Option<model::ShelfCard> {
    item(kind, value).map(|item| model::ShelfCard {
        item,
        marks: marks(value),
    })
}

/// A capa do cabeçalho "Porque…": a do disco ouvido, seja qual for a
/// entidade (faixa usa a do álbum); sem capa, só o texto (T26).
fn header_image(item: &model::ShelfItem) -> Option<model::Image> {
    match item {
        model::ShelfItem::Track(track) => {
            track.album.as_ref().and_then(|album| album.cover.clone())
        }
        model::ShelfItem::Album(album) => album.cover.clone(),
        model::ShelfItem::Artist(artist) => artist.picture.clone(),
        model::ShelfItem::Playlist(playlist) => {
            playlist.square_image.clone().or(playlist.image.clone())
        }
        model::ShelfItem::Video(video) => video.cover.clone(),
        model::ShelfItem::Promo { image, .. } => image.clone(),
        model::ShelfItem::Shortcut { image, .. } => image.clone(),
        _ => None,
    }
}

/// Uma entidade de tipo conhecido como card; entidade sem id não vira card.
fn item(kind: &str, value: &Value) -> Option<model::ShelfItem> {
    let item = match card_kind(kind).as_str() {
        "ALBUM" => decode::<AlbumDto>(value).map(|dto| model::ShelfItem::Album(dto.into_album())),
        "PLAYLIST" => {
            decode::<PlaylistDto>(value).map(|dto| model::ShelfItem::Playlist(dto.into_playlist()))
        }
        "MIX" => decode::<MixDto>(value).map(|dto| model::ShelfItem::Mix(dto.into_mix())),
        "ARTIST" => {
            decode::<ArtistDto>(value).map(|dto| model::ShelfItem::Artist(dto.into_artist()))
        }
        "TRACK" => decode::<TrackDto>(value).map(|dto| model::ShelfItem::Track(dto.into_track())),
        "VIDEO" => decode::<VideoDto>(value).map(|dto| model::ShelfItem::Video(dto.into_video())),
        _ => None,
    }?;
    let empty = match &item {
        model::ShelfItem::Album(album) => album.id.0 == 0,
        model::ShelfItem::Playlist(playlist) => playlist.id.0.is_empty(),
        model::ShelfItem::Mix(mix) => mix.id.0.is_empty(),
        model::ShelfItem::Artist(artist) => artist.id.0 == 0,
        model::ShelfItem::Track(track) => track.id.0 == 0,
        model::ShelfItem::Video(video) => video.id.0 == 0,
        _ => false,
    };
    (!empty).then_some(item)
}

/// As marcas de um card do feed v2, na ordem em que o enum as declara:
/// `upload`, `spotlighted` e `payToStream`; flags desconhecidas e falsas
/// são puladas.
fn marks(value: &Value) -> Vec<model::CardMark> {
    let mut marks = Vec::new();
    let flagged = |flag: &str| value.get(flag).and_then(Value::as_bool).unwrap_or(false);
    if flagged("upload") {
        marks.push(model::CardMark::Upload);
    }
    if flagged("spotlighted") {
        marks.push(model::CardMark::Spotlighted);
    }
    if flagged("payToStream") {
        marks.push(model::CardMark::PayToStream);
    }
    marks
}

/// O card embrulhado (`{type, item|data}`) como cartão de shelf, com as
/// marcas que vêm ao lado do embrulho ou dentro do `data`.
fn wrapped(value: &Value) -> Option<model::ShelfCard> {
    let wrapped: WrappedDto = decode(value)?;
    let kind = wrapped.kind?;
    let inner = wrapped.item.as_ref().or(wrapped.data.as_ref())?;
    let item = item(&kind, inner)?;
    let mut cards = marks(value);
    for mark in marks(inner) {
        if !cards.contains(&mark) {
            cards.push(mark);
        }
    }
    Some(model::ShelfCard { item, marks: cards })
}

/// Um card do `SHORTCUT_LIST`: título, capa (uuid) e o uri do app.
fn shortcut(value: &Value) -> Option<model::ShelfCard> {
    let wrapped: WrappedDto = decode(value)?;
    let kind = card_kind(wrapped.kind.as_deref()?);
    let data = wrapped.data.or(wrapped.item)?;
    let (title, image, path) = match kind.as_str() {
        "PLAYLIST" => {
            let dto: PlaylistDto = decode(&data)?;
            let image = present(&dto.square_image)
                .or_else(|| present(&dto.image))
                .map(model::Image);
            let id = present(&dto.uuid).unwrap_or_default();
            (
                present(&dto.title).unwrap_or_default(),
                image,
                entity_path("PLAYLIST", &id),
            )
        }
        "ARTIST" => {
            let dto: ArtistDto = decode(&data)?;
            (
                present(&dto.name).unwrap_or_default(),
                present(&dto.picture).map(model::Image),
                entity_path("ARTIST", &dto.id.to_string()),
            )
        }
        "MIX" => {
            let mix = decode::<MixDto>(&data)?.into_mix();
            (
                mix.title.clone(),
                None, // a capa do mix é URL pronta, não uuid
                entity_path("MIX", &mix.id.0),
            )
        }
        "ALBUM" => {
            let album = decode::<AlbumDto>(&data)?.into_album();
            (
                album.title.clone(),
                album.cover.clone(),
                entity_path("ALBUM", &album.id.0.to_string()),
            )
        }
        "TRACK" => {
            let track = decode::<TrackDto>(&data)?.into_track();
            (
                track.title.clone(),
                track.album.as_ref().and_then(|album| album.cover.clone()),
                entity_path("TRACK", &track.id.0.to_string()),
            )
        }
        "VIDEO" => {
            let video = decode::<VideoDto>(&data)?.into_video();
            (
                video.title.clone(),
                video.cover.clone(),
                entity_path("VIDEO", &video.id.0.to_string()),
            )
        }
        _ => return None,
    };
    if title.is_empty() {
        return None;
    }
    Some(model::ShelfCard {
        item: model::ShelfItem::Shortcut { title, image, path },
        marks: marks(value),
    })
}

/// Um card de promoção: a imagem é sempre a 550x400 (único tamanho que o
/// TIDAL serve para `imageId` de promoção) e o destino é o caminho da
/// página, a URL da web ou o uri do app para a entidade promovida.
fn promotion(value: &Value) -> Option<model::ShelfCard> {
    let promo: PromotionDto = decode(value)?;
    let title = present(&promo.short_header).or_else(|| present(&promo.header));
    // O kicker em maiúsculas e a linha de texto, como o TidalFast guarda
    // (`magazine`): ausente ou em branco vale ausente.
    let kicker = present(&promo.header).map(|header| header.to_uppercase());
    let text = present(&promo.short_sub_header);
    let image = present(&promo.image_id).map(model::Image);
    let path = promo
        .artifact_id
        .as_deref()
        .and_then(|artifact| promotion_path(promo.kind.as_deref(), artifact));
    Some(model::ShelfCard {
        item: model::ShelfItem::Promo {
            title,
            kicker,
            text,
            image,
            path,
        },
        marks: marks(value),
    })
}

/// Para onde uma promoção leva, conforme o TIDAL a linka.
fn promotion_path(kind: Option<&str>, artifact: &str) -> Option<String> {
    let kind = kind?;
    match kind {
        "CATEGORY_PAGES" | "PAGE" => Some(normalize_path(artifact)),
        "EXTURL" if artifact.starts_with("https://") || artifact.starts_with("http://") => {
            Some(artifact.to_string())
        }
        "ALBUM" | "PLAYLIST" | "ARTIST" | "MIX" | "TRACK" | "VIDEO" => {
            (!artifact.is_empty()).then(|| entity_path(kind, artifact))
        }
        _ => None,
    }
}

/// Os cards de um módulo de lista do seu tipo: um cartão por item, com as
/// marcas calculadas na origem.
fn module_items(kind: &str, entries: &[&Value]) -> Vec<model::ShelfCard> {
    match kind {
        "ALBUM_LIST" | "PLAYLIST_LIST" | "MIX_LIST" | "ARTIST_LIST" | "TRACK_LIST"
        | "VIDEO_LIST" => entries
            .iter()
            .filter_map(|value| card_of(kind, value).or_else(|| wrapped(value)))
            .collect(),
        "MIXED_TYPES_LIST" | "HIGHLIGHT_MODULE" => entries
            .iter()
            .filter_map(|value| wrapped(value).or_else(|| value.get("item").and_then(wrapped)))
            .collect(),
        "ITEM_LIST_WITH_ROLES" => entries
            .iter()
            .filter_map(|value| {
                let item = value.get("item").and_then(|inner| item("ARTIST", inner))?;
                Some(model::ShelfCard {
                    item,
                    marks: marks(value),
                })
            })
            .collect(),
        "FEATURED_PROMOTIONS" | "MULTIPLE_TOP_PROMOTIONS" => entries
            .iter()
            .filter_map(|value| promotion(value))
            .collect(),
        _ => Vec::new(),
    }
}

/// Os itens de um módulo: `pagedList.items`, `items` (promoções) ou
/// `highlights`.
fn items_of(module: &Value) -> Vec<&Value> {
    module
        .get("pagedList")
        .and_then(|list| list.get("items"))
        .or_else(|| module.get("items"))
        .or_else(|| module.get("highlights"))
        .and_then(Value::as_array)
        .map(|items| items.iter().collect())
        .unwrap_or_default()
}

/// Um módulo de links (`PAGE_LINKS_CLOUD`, pílulas; `PAGE_LINKS`, grade com
/// ícone); link sem título ou sem caminho é pulado.
fn links_shelf(layout: model::ShelfLayout, module: &Value) -> Option<model::Shelf> {
    let items: Vec<model::ShelfCard> = items_of(module)
        .into_iter()
        .filter_map(|value| {
            Some(model::ShelfCard {
                item: model::ShelfItem::PageLink {
                    title: non_empty(value.get("title"))?,
                    path: normalize_path(&non_empty(value.get("apiPath"))?),
                    icon: non_empty(value.get("icon")),
                },
                marks: Vec::new(),
            })
        })
        .collect();
    if items.is_empty() {
        return None;
    }
    let more = non_empty(module.get("showMore").and_then(|more| more.get("apiPath")))
        .or_else(|| non_empty(module.get("viewAll")));
    Some(model::Shelf {
        title: non_empty(module.get("title")),
        layout,
        items,
        more: more.map(|path| normalize_path(&path)),
        // Módulos v1 não têm cabeçalho "Porque…".
        header_title: None,
        header_cover: None,
    })
}

/// Os tipos de módulo de lista que este cliente mostra.
const LIST_MODULES: &[&str] = &[
    "ALBUM_LIST",
    "PLAYLIST_LIST",
    "MIX_LIST",
    "ARTIST_LIST",
    "TRACK_LIST",
    "VIDEO_LIST",
    "MIXED_TYPES_LIST",
    "HIGHLIGHT_MODULE",
    "ITEM_LIST_WITH_ROLES",
    "FEATURED_PROMOTIONS",
    "MULTIPLE_TOP_PROMOTIONS",
];

/// Um módulo de página v1 vira uma shelf; módulo sem lista e sem lugar de
/// onde carregá-la é pulado, e o que chega sem os cards fica preguiçoso
/// (só o `more`, que é de onde o app busca os cards).
fn module_shelf(module: &Value) -> Option<model::Shelf> {
    let kind = module.get("type")?.as_str()?;
    match kind {
        "PAGE_LINKS_CLOUD" => return links_shelf(model::ShelfLayout::Pills, module),
        "PAGE_LINKS" => return links_shelf(model::ShelfLayout::Links, module),
        _ => {}
    }
    if !LIST_MODULES.contains(&kind) {
        return None;
    }
    let title = non_empty(module.get("title"));
    let items = module_items(kind, &items_of(module));
    let more = non_empty(module.get("showMore").and_then(|more| more.get("apiPath")))
        .or_else(|| non_empty(module.get("viewAll")));
    if !items.is_empty() {
        return Some(model::Shelf {
            title,
            layout: model::ShelfLayout::Cards,
            items,
            more: more.map(|path| normalize_path(&path)),
            header_title: None,
            header_cover: None,
        });
    }
    // Sem cards: a lista está no `dataApiPath`, senão atrás do "View all".
    let source = non_empty(
        module
            .get("pagedList")
            .and_then(|list| list.get("dataApiPath")),
    )
    .or(more)?;
    Some(model::Shelf {
        title,
        layout: model::ShelfLayout::Cards,
        items: Vec::new(),
        more: Some(normalize_path(&source)),
        header_title: None,
        header_cover: None,
    })
}

/// Um módulo do feed v2 vira uma shelf; cards do feed (os que têm `data`)
/// não são módulos e são pulados.
fn feed_shelf(module: &Value) -> Option<model::Shelf> {
    let entries = module.get("items")?.as_array()?;
    if module.get("data").is_some() {
        return None;
    }
    let title = non_empty(module.get("title"));
    // O "Because you liked/gostou" diz do que gosta no cabeçalho: o nome
    // vira o título do cabeçalho (duas linhas com a capa — T26) em vez de
    // grudar no título da shelf, que fica como o kicker.
    let header_data = module
        .get("header")
        .and_then(|header| header.get("data").or_else(|| header.get("item")));
    let header_item = module
        .get("header")
        .and_then(|header| header.get("type"))
        .and_then(Value::as_str)
        .zip(header_data)
        .and_then(|(kind, data)| item(kind, data));
    let header_title = header_item
        .as_ref()
        .and_then(|item| match item {
            model::ShelfItem::Track(track) => Some(track.title.clone()),
            model::ShelfItem::Album(album) => Some(album.title.clone()),
            model::ShelfItem::Artist(artist) => Some(artist.name.clone()),
            model::ShelfItem::Playlist(playlist) => Some(playlist.title.clone()),
            model::ShelfItem::Mix(mix) => Some(mix.title.clone()),
            model::ShelfItem::Video(video) => Some(video.title.clone()),
            model::ShelfItem::Promo { title, .. } => title.clone(),
            model::ShelfItem::Shortcut { title, .. } => Some(title.clone()),
            model::ShelfItem::PageLink { title, .. } => Some(title.clone()),
            model::ShelfItem::Unknown => None,
        })
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty());
    let header_cover = header_item.as_ref().and_then(header_image);
    let layout = match module.get("type").and_then(Value::as_str) {
        Some("COMPACT_GRID_CARD") => model::ShelfLayout::Compact,
        Some("SHORTCUT_LIST") => model::ShelfLayout::Shortcuts,
        _ => model::ShelfLayout::Cards,
    };
    let mut items = Vec::new();
    for entry in entries {
        if entry.get("type").and_then(Value::as_str) == Some("MAGAZINE") {
            if let Some(promo) = entry.get("data").and_then(promotion) {
                items.push(promo);
            }
        } else if layout == model::ShelfLayout::Shortcuts {
            if let Some(shortcut) = shortcut(entry) {
                items.push(shortcut);
            }
        } else if let Some(item) = wrapped(entry) {
            items.push(item);
        }
    }
    let more = non_empty(module.get("viewAll"))
        .or_else(|| non_empty(module.get("showMore").and_then(|more| more.get("apiPath"))))
        .map(|path| v2_path(&path));
    if items.is_empty() {
        // Listado vazio com "View all": os cards chegam de lá, sob demanda.
        return more.map(|more| model::Shelf {
            title,
            layout,
            items: Vec::new(),
            more: Some(more),
            header_title: header_title.clone(),
            header_cover: header_cover.clone(),
        });
    }
    Some(model::Shelf {
        title,
        layout,
        items,
        more,
        header_title,
        header_cover,
    })
}

/// O feed v2 da Home (`home/feed/static`): cada módulo que lista cards vira
/// uma shelf, seja qual for o tipo.
pub(crate) fn feed_shelves(feed: &Value) -> Vec<model::Shelf> {
    let Some(modules) = feed.get("items").and_then(Value::as_array) else {
        return Vec::new();
    };
    modules.iter().filter_map(feed_shelf).collect()
}

/// O cursor da página seguinte do feed, se houver.
pub(crate) fn feed_cursor(feed: &Value) -> Option<String> {
    non_empty(feed.get("page").and_then(|page| page.get("cursor")))
}

/// O mix do cabeçalho da página do mix (`pages/mix`, módulo MIX_HEADER,
/// chave `mix` — docs `tidal-api.md:214`); `None` quando a página não o
/// traz ou o mix dele não decodifica.
pub(crate) fn mix_header(page: &Value) -> Option<model::Mix> {
    let module = page
        .get("rows")?
        .as_array()?
        .iter()
        .filter_map(|row| row.get("modules").and_then(Value::as_array))
        .flatten()
        .find(|module| module.get("type").and_then(Value::as_str) == Some("MIX_HEADER"))?;
    Some(decode::<MixDto>(module.get("mix")?)?.into_mix())
}

/// A adivinhação de forma de uma página de dados (`{items}` sem módulos):
/// pelo `uuid` é playlist; `numberOfTracks`/`cover` com `duration`+`album`
/// é faixa, só é álbum; `album` é faixa; `mixType`/`mixImages` é mix;
/// `picture` é artista.
fn guess_item(value: &Value) -> Option<model::ShelfCard> {
    let kind = if value.get("uuid").is_some() {
        "PLAYLIST"
    } else if value.get("numberOfTracks").is_some() || value.get("cover").is_some() {
        if value.get("duration").is_some() && value.get("album").is_some() {
            "TRACK"
        } else {
            "ALBUM"
        }
    } else if value.get("album").is_some() {
        "TRACK"
    } else if value.get("mixType").is_some() || value.get("mixImages").is_some() {
        "MIX"
    } else if value.get("picture").is_some() {
        "ARTIST"
    } else {
        return None;
    };
    card_of(kind, value)
}

/// As shelves de um documento de página, seja qual for a forma: página v1
/// (`rows[].modules[]`), página de dados/v2 "view all" (`{items}` de
/// entidades ou embrulhados) ou feed v2 (`{items}` de módulos).
pub(crate) fn shelves_of(page: &Value) -> Vec<model::Shelf> {
    if let Some(rows) = page.get("rows").and_then(Value::as_array) {
        return rows
            .iter()
            .filter_map(|row| row.get("modules").and_then(Value::as_array))
            .flatten()
            .filter_map(module_shelf)
            .collect();
    }
    if let Some(entries) = page.get("items").and_then(Value::as_array) {
        let items: Vec<model::ShelfCard> = entries
            .iter()
            .filter_map(|value| wrapped(value).or_else(|| guess_item(value)))
            .collect();
        if !items.is_empty() {
            return vec![model::Shelf {
                title: non_empty(page.get("title")),
                layout: model::ShelfLayout::Cards,
                items,
                more: None,
                header_title: None,
                header_cover: None,
            }];
        }
    }
    feed_shelves(page)
}

/// Um caminho de página relativo à base v1: sem host, sem barra inicial e
/// sem o prefixo `v1/`. O prefixo `v2/` é mantido: esse caminho é no host v2.
pub(crate) fn normalize_path(path: &str) -> String {
    let mut path = path.trim();
    for host in [
        "https://api.tidal.com",
        "https://tidal.com",
        "https://listen.tidal.com",
    ] {
        if let Some(rest) = path.strip_prefix(host) {
            path = rest;
        }
    }
    let path = path.trim_start_matches('/');
    path.strip_prefix("v1/").unwrap_or(path).to_string()
}

/// Um caminho de `viewAll`/`showMore` marcado para o host v2.
fn v2_path(path: &str) -> String {
    let path = path.trim().trim_start_matches('/');
    if path.starts_with("http") || path.starts_with("v1/") || path.starts_with("pages/") {
        return path.to_string();
    }
    let path = path.strip_prefix("v2/").unwrap_or(path);
    format!("v2/{path}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_from_links_are_relative_to_the_v1_base() {
        assert_eq!(normalize_path("/v1/pages/genre_rnb"), "pages/genre_rnb");
        assert_eq!(normalize_path("pages/data/x?a=b"), "pages/data/x?a=b");
        assert_eq!(
            normalize_path("https://api.tidal.com/v1/pages/data/x"),
            "pages/data/x"
        );
        assert_eq!(normalize_path("v2/home/pages/x"), "v2/home/pages/x");
        assert_eq!(v2_path("home/pages/x"), "v2/home/pages/x");
        assert_eq!(v2_path("v2/home/pages/x"), "v2/home/pages/x");
        assert_eq!(v2_path("pages/data/x"), "pages/data/x");
        assert_eq!(v2_path("https://tidal.com/v2/x"), "https://tidal.com/v2/x");
    }

    #[test]
    fn page_links_become_pill_rows_and_icon_grids() {
        let page: Value = serde_json::from_str(
            r#"{"title": "Explore", "rows": [
                {"modules": [{"type": "PAGE_LINKS_CLOUD", "title": "Genres",
                    "showMore": {"apiPath": "pages/genre_page"},
                    "pagedList": {"items": [
                        {"title": "Hip-Hop", "icon": "", "apiPath": "/v1/pages/genre_hip_hop"},
                        {"title": "", "apiPath": "pages/genre_blank"},
                        {"title": "Sem caminho"}
                    ]}}]},
                {"modules": [{"type": "PAGE_LINKS", "title": "",
                    "pagedList": {"items": [{"title": "New", "icon": "new", "apiPath": "pages/new"}]}}]},
                {"modules": [{"type": "PAGE_LINKS", "title": "Vazio", "pagedList": {"items": []}}]}
            ]}"#,
        )
        .unwrap();
        let shelves = shelves_of(&page);
        assert_eq!(shelves.len(), 2);
        assert_eq!(shelves[0].layout, model::ShelfLayout::Pills);
        assert_eq!(shelves[0].title.as_deref(), Some("Genres"));
        assert_eq!(shelves[0].more.as_deref(), Some("pages/genre_page"));
        let links: Vec<_> = shelves[0].items.iter().map(|card| &card.item).collect();
        assert_eq!(
            links,
            [&model::ShelfItem::PageLink {
                title: "Hip-Hop".into(),
                path: "pages/genre_hip_hop".into(),
                icon: None,
            }]
        );
        assert_eq!(shelves[1].layout, model::ShelfLayout::Links);
        assert_eq!(shelves[1].title, None);
        assert!(matches!(&shelves[1].items[0].item,
            model::ShelfItem::PageLink { icon: Some(icon), .. } if icon == "new"));
    }

    #[test]
    fn marks_map_known_flags_and_skip_unknown_ones() {
        let card: Value = serde_json::from_str(
            r#"{"type": "TRACK", "payToStream": true, "hologram": true,
                "data": {"id": 4000001, "title": "Pago", "duration": 200,
                         "artists": [{"id": 2000001, "name": "Sample Artist"}]}}"#,
        )
        .unwrap();
        let card = wrapped(&card).expect("card");
        assert_eq!(card.marks, vec![model::CardMark::PayToStream]);

        let plain: Value =
            serde_json::from_str(r#"{"type": "TRACK", "data": {"id": 4000002, "title": "Livre"}}"#)
                .unwrap();
        assert!(wrapped(&plain).expect("card").marks.is_empty());
    }

    #[test]
    fn garbage_never_fails_a_page() {
        for text in [
            "{}",
            "[]",
            "null",
            r#"{"items": 3}"#,
            r#"{"items": [1, "x", null]}"#,
        ] {
            let value: Value = serde_json::from_str(text).unwrap();
            assert!(feed_shelves(&value).is_empty(), "{text}");
            assert!(shelves_of(&value).is_empty(), "{text}");
            assert!(feed_cursor(&value).is_none(), "{text}");
        }
    }

    #[test]
    fn because_header_becomes_a_header_not_a_longer_title() {
        let page: Value = serde_json::from_str(
            r#"{"items": [
                {"type": "HORIZONTAL_LIST_WITH_CONTEXT", "title": "Because you liked",
                 "moduleId": "because",
                 "header": {"type": "ALBUM",
                            "data": {"id": 1000002, "title": "Sample Record",
                                     "cover": "aaaa1111-2222-3333-4444-555566667770"}},
                 "items": [{"type": "ALBUM", "data": {"id": 1000003, "title": "Similar Record"}}]},
                {"type": "HORIZONTAL_LIST_WITH_CONTEXT", "title": "Because you listened",
                 "moduleId": "because2",
                 "header": {"type": "ALBUM", "data": {"id": 1000004, "title": "Bare Record"}},
                 "items": [{"type": "ALBUM", "data": {"id": 1000005, "title": "Other Record"}}]}
            ]}"#,
        )
        .unwrap();
        let shelves = feed_shelves(&page);
        assert_eq!(shelves.len(), 2);
        // O título do módulo vira o kicker, verbatim (a tradução vem no T3).
        assert_eq!(shelves[0].title.as_deref(), Some("Because you liked"));
        assert_eq!(
            shelves[0].header_title.as_deref(),
            Some("Sample Record"),
            "o disco ouvido sai do título"
        );
        assert_eq!(
            shelves[0].header_cover,
            Some(model::Image("aaaa1111-2222-3333-4444-555566667770".into())),
            "a capa do disco ouvido"
        );
        assert_eq!(shelves[1].title.as_deref(), Some("Because you listened"));
        assert_eq!(shelves[1].header_title.as_deref(), Some("Bare Record"));
        assert_eq!(shelves[1].header_cover, None, "sem capa, só o texto (T26)");
    }

    #[test]
    fn a_module_sent_without_its_list_is_a_lazy_shelf() {
        let page: Value = serde_json::from_str(
            r#"{"rows": [{"modules": [
                {"type": "PLAYLIST_LIST", "title": "Recommended for you",
                 "showMore": {"apiPath": "pages/data/aaaa-0001"},
                 "pagedList": {"items": [], "dataApiPath": "pages/data/aaaa-0002?limit=20"}},
                {"type": "BRAND_NEW_MODULE", "title": "Novo",
                 "pagedList": {"items": [], "dataApiPath": "pages/data/ignored"}},
                {"type": "MIX_LIST", "title": "Vazio", "pagedList": {"items": []}}
            ]}]}"#,
        )
        .unwrap();
        let shelves = shelves_of(&page);
        assert_eq!(shelves.len(), 1, "só o preguiçoso fica");
        assert_eq!(shelves[0].title.as_deref(), Some("Recommended for you"));
        assert!(shelves[0].items.is_empty());
        assert_eq!(
            shelves[0].more.as_deref(),
            Some("pages/data/aaaa-0002?limit=20"),
            "o dataApiPath vale antes do View all"
        );
    }
}
