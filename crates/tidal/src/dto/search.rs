//! Os DTOs da busca v2 (`v2/search/`, a da página de resultados) e das
//! sugestões (`v2/suggestions/`, a do dropdown) e a conversão para o
//! `model` — ao lado do `SearchDto` do v1 no catálogo. As duas respostas
//! não são documentadas, então cada parte é lida tolerante: a que não
//! decodifica fica vazia (ou some), e a busca nunca falha por um pedaço
//! estranho (a lição do TidalFast).

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tidalgpui_model as model;

use super::catalog::{AlbumDto, ArtistDto, PageDto, PlaylistDto, TrackDto};
use super::pages::VideoDto;

/// Uma entrada de `topHits`/`directHits`: `{type, value}`, com o valor na
/// mesma forma do v1 (a de faixa, álbum, artista, playlist e vídeo).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct TopHitDto {
    /// "ARTISTS", "ALBUMS", "TRACKS", "PLAYLISTS", "VIDEOS" — o TIDAL
    /// manda também no singular ("ARTIST"); tipo novo some.
    #[serde(rename = "type")]
    kind: Option<String>,
    value: Option<Value>,
}

impl TopHitDto {
    /// O destaque convertido; tipo desconhecido ou valor que não
    /// decodifica vira `None` e some — nunca um erro.
    pub(crate) fn into_top_hit(self) -> Option<model::SearchTopHit> {
        use model::SearchTopHit as Hit;
        let value = self.value?;
        let kind = self.kind.as_deref().unwrap_or("").to_ascii_uppercase();
        match kind.as_str() {
            "ARTISTS" | "ARTIST" => {
                decode::<ArtistDto>(&value).map(|dto| Hit::Artist(dto.into_artist()))
            }
            "ALBUMS" | "ALBUM" => {
                decode::<AlbumDto>(&value).map(|dto| Hit::Album(dto.into_album()))
            }
            "TRACKS" | "TRACK" => {
                decode::<TrackDto>(&value).map(|dto| Hit::Track(dto.into_track()))
            }
            "PLAYLISTS" | "PLAYLIST" => {
                decode::<PlaylistDto>(&value).map(|dto| Hit::Playlist(dto.into_playlist()))
            }
            "VIDEOS" | "VIDEO" => {
                decode::<VideoDto>(&value).map(|dto| Hit::Video(dto.into_video()))
            }
            _ => None,
        }
    }
}

/// Os hits úteis da lista: entradas que não viram destaque somem (o
/// TIDAL manda tipo novo de vez em quando).
fn into_hits(entries: &[Value]) -> Vec<model::SearchTopHit> {
    entries
        .iter()
        .filter_map(|entry| decode::<TopHitDto>(entry).and_then(TopHitDto::into_top_hit))
        .collect()
}

/// O primeiro hit de `topHits`/`directHits` — o ranqueado que a página de
/// resultados destaca.
fn first_top_hit(list: Option<&Value>) -> Option<model::SearchTopHit> {
    list.and_then(Value::as_array)
        .and_then(|entries| into_hits(entries).into_iter().next())
}

/// A resposta de `v2/search/`: o ranque (`topHits`), uma página por tipo
/// e a correção ortográfica. Cada página fica um `Value` até a conversão,
/// porque a que não decodifica vale uma página vazia — o resto segue.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct SearchV2Dto {
    top_hits: Option<Value>,
    artists: Option<Value>,
    albums: Option<Value>,
    tracks: Option<Value>,
    playlists: Option<Value>,
    videos: Option<Value>,
    uploads: Option<Value>,
    did_you_mean: Option<Value>,
}

impl SearchV2Dto {
    pub(crate) fn into_search_results(self, asked_limit: u32) -> model::SearchResultsV2 {
        model::SearchResultsV2 {
            top_hits: first_top_hit(self.top_hits.as_ref()),
            tracks: page(&self.tracks, asked_limit, TrackDto::into_track),
            albums: page(&self.albums, asked_limit, AlbumDto::into_album),
            artists: page(&self.artists, asked_limit, ArtistDto::into_artist),
            playlists: page(&self.playlists, asked_limit, PlaylistDto::into_playlist),
            videos: page(&self.videos, asked_limit, VideoDto::into_video),
            uploads: page(&self.uploads, asked_limit, TrackDto::into_track),
            did_you_mean: did_you_mean(self.did_you_mean.as_ref()),
        }
    }
}

/// A página de um tipo decodificada tolerante: o que não decodifica vale
/// uma página vazia, nunca um erro da busca inteira.
fn page<T, U>(
    value: &Option<Value>,
    asked_limit: u32,
    convert: impl FnMut(T) -> U,
) -> model::Page<U>
where
    T: DeserializeOwned,
{
    value
        .as_ref()
        .and_then(decode::<PageDto<T>>)
        .map(|page| page.into_page(asked_limit, convert))
        .unwrap_or_else(model::Page::empty)
}

/// O `didYouMean` do TIDAL: a consulta corrigida, mantida só quando diz
/// algo. Ao vivo chega como texto simples; objeto (com `query`, `text`,
/// `value` ou `suggestion`) e lista são lidos por cima, e o resto vale
/// `None`.
pub(crate) fn did_you_mean(value: Option<&Value>) -> Option<String> {
    let text = match value? {
        Value::String(text) => Some(text.as_str()),
        Value::Object(object) => ["query", "text", "value", "suggestion"]
            .into_iter()
            .find_map(|key| object.get(key).and_then(Value::as_str)),
        Value::Array(list) => list.iter().find_map(Value::as_str),
        _ => None,
    }?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// A resposta de `v2/suggestions/` (o dropdown): só os `directHits`
/// interessam a este cliente — as consultas completas (`suggestions`) e o
/// histórico digitado o app ainda não mostra.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct SuggestionsDto {
    direct_hits: Option<Value>,
}

impl SuggestionsDto {
    pub(crate) fn into_direct_hits(self) -> Vec<model::SearchTopHit> {
        self.direct_hits
            .as_ref()
            .and_then(Value::as_array)
            .map(|entries| into_hits(entries))
            .unwrap_or_default()
    }
}

/// JSON decodificado; o que falha vale `None` (a leitura tolerante).
fn decode<T: DeserializeOwned>(value: &Value) -> Option<T> {
    serde_json::from_value(value.clone()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// O `didYouMean` visto ao vivo chega como texto simples ("eminme"
    /// respondeu "eminem"); objeto e lista são lidos por cima, e texto
    /// em branco ou tipo estranho vale nada.
    #[test]
    fn did_you_mean_reads_the_shapes_seen_in_the_wild() {
        let read = |value: Value| did_you_mean(Some(&value));
        assert_eq!(read(json!("eminem")).as_deref(), Some("eminem"));
        assert_eq!(read(json!(" eminem ")).as_deref(), Some("eminem"));
        assert_eq!(read(json!({"query": "eminem"})).as_deref(), Some("eminem"));
        assert_eq!(
            read(json!(["a", "b"])).as_deref(),
            Some("a"),
            "lista: a primeira"
        );
        for none in [
            json!(null),
            json!(""),
            json!("   "),
            json!(3),
            json!({"outra": "chave"}),
            json!([]),
        ] {
            assert_eq!(read(none), None);
        }
        assert_eq!(did_you_mean(None), None);
    }

    /// Tipos desconhecidos e valores que não decodificam somem do ranque;
    /// o singular e o plural do tipo entram igual.
    #[test]
    fn top_hit_skips_the_unknown_and_reads_singular_kinds() {
        let hits = into_hits(&[
            json!({"type": "ARTIST", "value": {"id": 1, "name": "Um"}}),
            json!({"type": "UPLOADS", "value": {"id": 4, "title": "Minha"}}),
            json!({"type": "SOMETHING_NEW", "value": {}}),
            json!({"type": "TRACKS"}),
            json!({"type": "VIDEOS", "value": {"id": 3, "title": "Clipe"}}),
        ]);
        assert_eq!(hits.len(), 2, "só artista e vídeo entram");
        assert!(matches!(hits[0], model::SearchTopHit::Artist(_)));
        assert!(
            matches!(&hits[1], model::SearchTopHit::Video(video) if video.id == model::VideoId(3))
        );
        // Uma lista que não é lista, ou entrada que não é objeto: nada.
        assert!(first_top_hit(Some(&json!("não é lista"))).is_none());
        assert!(first_top_hit(Some(&json!([3]))).is_none());
        assert!(first_top_hit(None).is_none());
    }

    /// Uma parte que não decodifica fica vazia — o resto da resposta
    /// segue (o `topHits` da fixture v2 manda uma página de playlist que
    /// não é página, e ela some sem erro).
    #[test]
    fn a_part_that_does_not_parse_is_left_out() {
        let dto: SearchV2Dto = serde_json::from_value(json!({
            "tracks": {"limit": 8, "offset": 0, "totalNumberOfItems": 1,
                       "items": [{"id": 2, "title": "Without Me", "duration": 290}]},
            "playlists": "not a page",
            "videos": {"items": [{"id": 3, "title": "Stan", "duration": 400}]},
            "topHits": [{"type": "TRACKS", "value": {"id": 2, "title": "Without Me"}}],
            "didYouMean": {"query": "eminem"}
        }))
        .expect("resposta");
        let results = dto.into_search_results(8);
        assert_eq!(results.tracks.items[0].id, model::TrackId(2));
        assert_eq!(
            results.tracks.limit, 8,
            "sem limit na página, o que foi pedido"
        );
        assert!(results.playlists.items.is_empty(), "a parte estranha some");
        assert_eq!(results.videos.items[0].id, model::VideoId(3));
        assert!(matches!(
            results.top_hits,
            Some(model::SearchTopHit::Track(_))
        ));
        assert_eq!(results.did_you_mean.as_deref(), Some("eminem"));
    }
}
