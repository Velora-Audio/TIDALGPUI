//! "Save for Later" do TIDAL (`openapi.tidal.com/v2/userCollectionSaveForLaters`),
//! a relação JSON:API da conta:
//!
//! ```text
//! GET    userCollectionSaveForLaters/me/relationships/items?include=items[&page[cursor]=…]
//! POST   userCollectionSaveForLaters/me/relationships/items   {"data":[{"id","type"}]}
//! DELETE userCollectionSaveForLaters/me/relationships/items   {"data":[{"id","type"}]}
//! ```
//!
//! O `type` é `albums`, `tracks`, `artists`, `playlists` ou `videos`. A
//! lista traz só os ids e o tipo; quem desenha a linha pede o catálogo.
//! Mix não tem Save for Later.

use serde_json::{Value, json};

use crate::api::{Base, TidalApi, WriteBody};
use crate::dto::catalog::jsonapi_cursor;
use crate::error::ApiError;

/// O caminho da relação, a partir da base OpenAPI.
const ITEMS_PATH: &str = "userCollectionSaveForLaters/me/relationships/items";

/// O que pode ficar guardado para depois.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SaveKind {
    Album,
    Track,
    Artist,
    Playlist,
    Video,
}

impl SaveKind {
    /// O `type` JSON:API deste tipo.
    pub fn api_type(self) -> &'static str {
        match self {
            Self::Album => "albums",
            Self::Track => "tracks",
            Self::Artist => "artists",
            Self::Playlist => "playlists",
            Self::Video => "videos",
        }
    }

    /// O tipo de um item da lista; `None` para tipo que não guardamos.
    pub fn from_api_type(raw: &str) -> Option<Self> {
        Some(match raw {
            "albums" => Self::Album,
            "tracks" => Self::Track,
            "artists" => Self::Artist,
            "playlists" => Self::Playlist,
            "videos" => Self::Video,
            _ => return None,
        })
    }
}

/// Uma página da lista: os itens na ordem do TIDAL e o cursor da próxima.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SaveLaterPage {
    pub items: Vec<(SaveKind, String)>,
    pub next: Option<String>,
}

/// Lê uma resposta da lista: os itens (tipos desconhecidos saem) e o cursor
/// de `links`, já decodificado.
pub(crate) fn parse(document: &Value) -> SaveLaterPage {
    let items = document["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let kind = SaveKind::from_api_type(entry["type"].as_str()?)?;
            Some((kind, id_of(entry)?))
        })
        .collect();
    SaveLaterPage {
        items,
        next: jsonapi_cursor(document),
    }
}

/// O id de um recurso JSON:API: texto, ou número (o TIDAL manda os dois).
fn id_of(entry: &Value) -> Option<String> {
    match entry.get("id")? {
        Value::String(id) if !id.trim().is_empty() => Some(id.clone()),
        Value::Number(id) => Some(id.to_string()),
        _ => None,
    }
}

/// O corpo de uma escrita: o id e o `type` JSON:API do item.
pub(crate) fn write_body(kind: SaveKind, id: &str) -> Value {
    json!({ "data": [{ "id": id, "type": kind.api_type() }] })
}

impl TidalApi {
    /// Uma página da lista ("Save for Later" inteira em `include=items`).
    /// `cursor` vem do `next` da página anterior.
    pub async fn save_later_page(&self, cursor: Option<&str>) -> Result<SaveLaterPage, ApiError> {
        let mut query = vec![("include", "items".to_string())];
        if let Some(cursor) = cursor {
            query.push(("page[cursor]", cursor.to_string()));
        }
        let document: Value = self.get_json(Base::OpenApi, ITEMS_PATH, &query).await?;
        Ok(parse(&document))
    }

    /// Guarda (`saved`) ou tira da lista um item. Tirar um item que já não
    /// está na lista (404) vale como feito.
    pub async fn set_save_later(
        &self,
        kind: SaveKind,
        id: &str,
        saved: bool,
    ) -> Result<(), ApiError> {
        let body = Some(WriteBody::JsonApi(write_body(kind, id)));
        let method = if saved {
            reqwest::Method::POST
        } else {
            reqwest::Method::DELETE
        };
        match self
            .send_write(method, Base::OpenApi, ITEMS_PATH, &[], &[], body)
            .await
        {
            Ok(_) => Ok(()),
            Err(ApiError::Status { status: 404, .. }) if !saved => Ok(()),
            Err(error) => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::testing;
    use crate::test_server::{ScriptedResponse, TestServer};

    /// O caminho completo da relação no servidor de teste (a base OpenAPI
    /// é `…/v2`).
    const SERVER_PATH: &str = "/v2/userCollectionSaveForLaters/me/relationships/items";

    #[tokio::test]
    async fn the_save_later_list_reads_ids_and_the_next_cursor() {
        let document = json!({
            "data": [
                {"id": "496871321", "type": "videos"},
                {"id": "5", "type": "albums"},
                {"id": "9", "type": "mixes"},
                {"id": 7, "type": "tracks"}
            ],
            "links": {"next": "/userCollectionSaveForLaters/me/relationships/items?page%5Bcursor%5D=abc&include=items"}
        });
        let page = parse(&document);
        assert_eq!(
            page.items,
            vec![
                (SaveKind::Video, "496871321".to_string()),
                (SaveKind::Album, "5".to_string()),
                (SaveKind::Track, "7".to_string()),
            ]
        );
        assert_eq!(page.next.as_deref(), Some("abc"));
        assert_eq!(parse(&json!({"data": []})), SaveLaterPage::default());

        let server = TestServer::start().await;
        server.on(
            "GET",
            SERVER_PATH,
            ScriptedResponse::json(200, &document.to_string()),
        );
        let (_tokens, api) = testing::api(&server);

        let first = api.save_later_page(None).await.expect("a primeira página");
        assert_eq!(first.items, page.items);
        assert_eq!(first.next.as_deref(), Some("abc"));
        api.save_later_page(Some("abc"))
            .await
            .expect("a página seguinte");

        let reads: Vec<String> = server
            .requests()
            .into_iter()
            .filter(|request| request.method == "GET")
            .map(|request| request.path)
            .collect();
        assert_eq!(reads.len(), 2);
        assert!(reads[0].contains("include=items"), "{}", reads[0]);
        assert!(!reads[0].contains("cursor"), "{}", reads[0]);
        assert!(reads[1].contains("cursor"), "{}", reads[1]);
        assert!(reads[1].contains("abc"), "{}", reads[1]);
    }

    #[tokio::test]
    async fn a_save_later_write_names_the_id_and_json_api_type() {
        assert_eq!(
            write_body(SaveKind::Video, "496871321"),
            json!({"data": [{"id": "496871321", "type": "videos"}]})
        );

        let server = TestServer::start().await;
        server.on("POST", SERVER_PATH, ScriptedResponse::json(201, "{}"));
        server.on("DELETE", SERVER_PATH, ScriptedResponse::json(204, ""));
        let (_tokens, api) = testing::api(&server);

        api.set_save_later(SaveKind::Album, "5", true)
            .await
            .expect("guardar");
        api.set_save_later(SaveKind::Album, "5", false)
            .await
            .expect("tirar");

        let writes: Vec<_> = server
            .requests()
            .into_iter()
            .filter(|request| request.path.starts_with(SERVER_PATH))
            .collect();
        assert_eq!(writes.len(), 2);
        assert_eq!(writes[0].method, "POST");
        assert_eq!(writes[1].method, "DELETE");
        let body: Value = serde_json::from_str(&writes[0].body_text()).expect("json");
        assert_eq!(body, json!({"data": [{"id": "5", "type": "albums"}]}));
        assert_eq!(
            writes[0].header("content-type"),
            Some("application/vnd.api+json")
        );
    }
}
