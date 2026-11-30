//! O "My Activity" do TIDAL (API v2 privada): os meses com relatório
//! (`my-activity/timeline`) e os artistas mais ouvidos de um mês
//! (`my-activity/top-artists`). São os dois endpoints que o TidalFast usa; o
//! formato deles só é conhecido pelos modelos de um cliente aberto, então a
//! leitura é tolerante (`dto::activity`).

use serde_json::Value;
use tidalgpui_model as model;

use crate::api::{Base, TidalApi};
use crate::dto;
use crate::error::ApiError;

impl TidalApi {
    /// Os meses que têm relatório, do mais novo ao mais velho.
    pub async fn activity_timeline(&self) -> Result<Vec<model::ActivityMonth>, ApiError> {
        let value: Value = self
            .get_json(Base::V2, "my-activity/timeline", &self.locale_query())
            .await?;
        Ok(dto::activity::timeline(&value))
    }

    /// Os artistas mais ouvidos de um mês.
    pub async fn activity_top_artists(
        &self,
        month: model::ActivityMonth,
    ) -> Result<model::ActivityReport, ApiError> {
        let mut query = self.locale_query();
        query.push(("year", month.year.to_string()));
        query.push(("month", month.month.to_string()));
        let value: Value = self
            .get_json(Base::V2, "my-activity/top-artists", &query)
            .await?;
        Ok(dto::activity::report(&value))
    }
}

impl TidalApi {
    /// A query só com o idioma dos pedidos.
    fn locale_query(&self) -> Vec<(&'static str, String)> {
        vec![("locale", self.locale())]
    }
}

#[cfg(test)]
mod tests {
    use tidalgpui_model as model;

    use crate::api::testing;
    use crate::test_server::{ScriptedResponse, TestServer};

    const TIMELINE: &str = include_str!("../tests/fixtures/activity_timeline.json");
    const TOP_ARTISTS: &str = include_str!("../tests/fixtures/activity_top_artists.json");

    fn month(year: i32, month: u32) -> model::ActivityMonth {
        model::ActivityMonth { year, month }
    }

    #[tokio::test]
    async fn activity_timeline_lists_months_newest_first() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v2/my-activity/timeline",
            ScriptedResponse::json(200, TIMELINE),
        );
        server.on(
            "GET",
            "/v2/my-activity/timeline",
            ScriptedResponse::json(200, r#"{"timeline":null}"#),
        );
        let (_tokens, api) = testing::api(&server);

        assert_eq!(
            api.activity_timeline().await.expect("meses"),
            [month(2026, 10), month(2026, 9), month(2026, 8)]
        );
        assert!(api.activity_timeline().await.expect("nulo").is_empty());
        let path = testing::gets_to(&server, "/v2/my-activity/timeline")[0]
            .path
            .clone();
        assert!(path.contains("locale=en_US"), "{path}");
    }

    #[tokio::test]
    async fn activity_top_artists_reads_the_month() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v2/my-activity/top-artists",
            ScriptedResponse::json(200, TOP_ARTISTS),
        );
        let (_tokens, api) = testing::api(&server);

        let report = api.activity_top_artists(month(2026, 9)).await.expect("mês");

        let ranked: Vec<_> = report
            .artists
            .iter()
            .map(|artist| (artist.id.0, artist.name.as_str(), artist.streams))
            .collect();
        assert_eq!(ranked, [(1, "First", 84), (2, "Second", 69)]);
        assert_eq!(report.artists[0].picture, None);
        assert_eq!(report.artists[0].cover, Some(model::Image("cc-dd".into())));
        assert_eq!(report.artists[0].color, None);
        assert_eq!(
            report.artists[1].picture,
            Some(model::Image("aa-bb".into()))
        );
        assert_eq!(report.artists[1].color, Some([0x80, 0x20, 0x20]));
        assert_eq!(report.days_left, Some(17));
        assert_eq!(
            report.disclaimer,
            Some(model::ActivityDisclaimer {
                text: "We do our best.".into(),
                url: Some("https://tidal.com/activity".into()),
            })
        );
        assert_eq!(report.timeline, [month(2026, 9)]);
        let path = testing::gets_to(&server, "/v2/my-activity/top-artists")[0]
            .path
            .clone();
        assert!(
            path.contains("year=2026") && path.contains("month=9") && path.contains("locale=en_US"),
            "{path}"
        );
    }

    /// Sem a lista, o resumo do card nomeia os líderes; a lista para no teto;
    /// o link da nota só vale se for uma página web.
    #[tokio::test]
    async fn activity_report_falls_back_to_the_card_and_keeps_only_web_links() {
        let server = TestServer::start().await;
        let many: Vec<String> = (1..=40)
            .map(|id| format!(r#"{{"artist":{{"id":{id},"name":"A{id}"}},"nrOfStreams":{id}}}"#))
            .collect();
        for body in [
            r#"{"activity":{"artists":[{"id":9,"name":"Only","nrOfStreams":5}]},
                "disclaimers":[{"text":"Note","url":"file:///etc/passwd"}]}"#
                .to_string(),
            format!(r#"{{"artists":[{}]}}"#, many.join(",")),
        ] {
            server.on(
                "GET",
                "/v2/my-activity/top-artists",
                ScriptedResponse::json(200, &body),
            );
        }
        let (_tokens, api) = testing::api(&server);

        let card = api
            .activity_top_artists(month(2026, 9))
            .await
            .expect("card");
        assert_eq!(card.artists.len(), 1);
        assert_eq!(card.artists[0].streams, 5);
        assert_eq!(card.disclaimer.expect("nota").url, None);
        let full = api
            .activity_top_artists(month(2026, 8))
            .await
            .expect("lista");
        assert_eq!(full.artists.len(), model::TOP_ARTISTS);
        assert_eq!(full.artists[0].name, "A40");
    }
}
