//! O Feed da conta (`v2/feed/activities`): lançamentos dos artistas
//! seguidos e mixes mensais, como a página Feed do player web, com o
//! marcador de não lido do próprio TIDAL
//! (`stats.totalNotSeenActivities` e `PUT v2/feed/activities/seen`).

use serde_json::Value;
use tidalgpui_model as model;

use crate::api::{Base, TidalApi};
use crate::dto;
use crate::error::ApiError;

const ACTIVITIES: &str = "feed/activities";
/// Quantas atividades a consulta do badge pede (o `limit=9` do TIDAL
/// desktop); só os `stats` são lidos.
const CHECK_LIMIT: u32 = 9;

impl TidalApi {
    /// O Feed da conta.
    pub async fn feed(&self) -> Result<model::Feed, ApiError> {
        let value: Value = self
            .get_json(Base::V2, ACTIVITIES, &self.feed_query())
            .await?;
        Ok(dto::feed::feed(&value))
    }

    /// Quantas atividades a conta ainda não viu (a consulta leve do badge:
    /// só os `stats` das primeiras linhas).
    pub async fn feed_unseen(&self) -> Result<u32, ApiError> {
        let mut query = self.feed_query();
        query.push(("limit", CHECK_LIMIT.to_string()));
        let value: Value = self.get_json(Base::V2, ACTIVITIES, &query).await?;
        Ok(dto::feed::unseen(&value))
    }

    /// Diz ao TIDAL que a conta viu o Feed.
    pub async fn mark_feed_seen(&self) -> Result<(), ApiError> {
        self.send_write(
            reqwest::Method::PUT,
            Base::V2,
            "feed/activities/seen",
            &self.feed_query(),
            &[],
            None,
        )
        .await?;
        Ok(())
    }

    fn feed_query(&self) -> Vec<(&'static str, String)> {
        vec![
            ("userId", self.tokens().user_id().to_string()),
            ("deviceType", "BROWSER".to_string()),
            ("locale", self.locale()),
        ]
    }
}

#[cfg(test)]
mod tests {
    use tidalgpui_model as model;

    use crate::api::testing;
    use crate::test_server::{ScriptedResponse, TestServer};

    const ACTIVITIES: &str = r#"{
        "activities": [
            {"followableActivity": {
                "activityType": "NEW_ALBUM_RELEASE",
                "occurredAt": "2026-10-01T00:00:00.000Z",
                "album": {"id": 561498456, "title": "Mad", "type": "SINGLE", "explicit": true,
                          "cover": "562d2866-4f10-4912-bb5f-db6b751365b9", "videoCover": null,
                          "artists": [{"id": 9028244, "name": "Pip Millett", "main": true}]}},
             "seen": false},
            {"followableActivity": {
                "activityType": "NEW_ALBUM_RELEASE",
                "occurredAt": "2026-09-20T00:00:00.000Z",
                "album": {"id": 77, "title": "Curto", "type": "EP", "artists": []}}},
            {"followableActivity": {
                "activityType": "NEW_HISTORY_MIX",
                "occurredAt": "2026-09-01T09:14:56.499Z",
                "historyMix": {"id": "008ddf", "mixType": "HISTORY_MONTHLY_MIX",
                    "title": "August 2026", "subTitle": "Carla's Dreams and more",
                    "images": {"SMALL": {"width": 267, "height": 267, "url": "https://images.tidal.com/x"}}}},
             "seen": true},
            {"followableActivity": {"activityType": "SOMETHING_NEW", "occurredAt": "2026-08-01T00:00:00Z"}},
            {"followableActivity": {"album": {"title": "sem id"}}},
            "junk"
        ],
        "stats": {"totalNotSeenActivities": 1}
    }"#;

    #[tokio::test]
    async fn feed_maps_releases_and_mixes_and_skips_the_rest() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v2/feed/activities",
            ScriptedResponse::json(200, ACTIVITIES),
        );
        let (_tokens, api) = testing::api(&server);
        let feed = api.feed().await.expect("feed");

        assert_eq!(feed.unseen, 1);
        assert_eq!(feed.entries.len(), 3);
        let first = &feed.entries[0];
        // O `occurredAt` completo: a data civil sai na zona do sistema,
        // em `feed_group` (o prefixo UTC errava a semana em UTC−3).
        assert_eq!(first.date, "2026-10-01T00:00:00.000Z");
        assert!(!first.seen);
        assert!(
            matches!(&first.item, model::FeedItem::Release { album, kind: model::ReleaseKind::Single }
                if album.id == model::AlbumId(561498456)
                    && album.title == "Mad"
                    && album.explicit
                    && album.artists[0].name == "Pip Millett"),
            "{first:?}"
        );
        assert!(
            matches!(
                &feed.entries[1].item,
                model::FeedItem::Release {
                    kind: model::ReleaseKind::Ep,
                    ..
                }
            ) && feed.entries[1].seen,
            "sem `seen`, a atividade conta como vista"
        );
        assert!(
            matches!(&feed.entries[2].item, model::FeedItem::Mix(mix)
                if mix.title == "August 2026"
                    && mix.subtitle.as_deref() == Some("Carla's Dreams and more")
                    && mix.image_url.as_deref() == Some("https://images.tidal.com/x")),
            "{:?}",
            feed.entries[2]
        );

        let gets = testing::gets_to(&server, "/v2/feed/activities");
        assert_eq!(gets.len(), 1);
        let path = &gets[0].path;
        assert!(
            path.contains("userId=12345678")
                && path.contains("deviceType=BROWSER")
                && path.contains("locale=en_US")
                && !path.contains("limit="),
            "{path}"
        );
    }

    #[tokio::test]
    async fn feed_locale_follows_set_locale() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v2/feed/activities",
            ScriptedResponse::json(200, ACTIVITIES),
        );
        let (_tokens, api) = testing::api(&server);

        // O padrão é o inglês no formato que o TIDAL espera.
        api.feed().await.expect("feed");
        let path = testing::gets_to(&server, "/v2/feed/activities")[0]
            .path
            .clone();
        assert!(path.contains("locale=en_US"), "{path}");

        // A troca de idioma chega ao pedido seguinte.
        api.set_locale("pt_BR");
        api.feed().await.expect("feed");
        let path = testing::gets_to(&server, "/v2/feed/activities")[1]
            .path
            .clone();
        assert!(path.contains("locale=pt_BR"), "{path}");
    }

    #[tokio::test]
    async fn feed_unseen_reads_only_the_stats_of_the_first_rows() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v2/feed/activities",
            ScriptedResponse::json(
                200,
                r#"{"activities": 3, "stats": {"totalNotSeenActivities": 4}}"#,
            ),
        );
        server.on(
            "GET",
            "/v2/feed/activities",
            ScriptedResponse::json(200, r#"{"stats": {"totalNotSeenActivities": "2"}}"#),
        );
        let (_tokens, api) = testing::api(&server);

        assert_eq!(api.feed_unseen().await.expect("contagem"), 4);
        assert_eq!(api.feed_unseen().await.expect("sem número"), 0);
        let path = testing::gets_to(&server, "/v2/feed/activities")[0]
            .path
            .clone();
        assert!(
            path.contains("limit=9") && path.contains("userId=12345678"),
            "{path}"
        );
    }

    #[tokio::test]
    async fn mark_feed_seen_puts_the_account() {
        let server = TestServer::start().await;
        server.on(
            "PUT",
            "/v2/feed/activities/seen",
            ScriptedResponse::json(200, "{}"),
        );
        let (_tokens, api) = testing::api(&server);

        api.mark_feed_seen().await.expect("visto");

        let puts: Vec<_> = server
            .requests()
            .into_iter()
            .filter(|request| request.method == "PUT")
            .collect();
        assert_eq!(puts.len(), 1);
        let path = &puts[0].path;
        assert!(
            path.starts_with("/v2/feed/activities/seen?") && path.contains("userId=12345678"),
            "{path}"
        );
    }
}
