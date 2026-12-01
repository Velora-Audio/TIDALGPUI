//! O stream de uma faixa: `v1/tracks/{id}/playbackinfopostpaywall` e, para
//! os tiers lossless quando o v1 recusa, o OpenAPI `v2/trackManifests/{id}`.
//!
//! O manifesto volta como `model::PlaybackManifest` com a qualidade REAL
//! que o TIDAL devolveu (o downgrade silencioso fica visível) e um
//! manifesto protegido (DRM) é recusado antes de qualquer URL — nunca há
//! descriptografia.

use tidalgpui_model as model;

use crate::api::{Base, TidalApi};
use crate::dto;
use crate::error::ApiError;

impl TidalApi {
    /// Os metadados de um vídeo: `GET v1/videos/{id}`. É o que a rota
    /// `Video(id)` precisa quando abre por deep link ou pelo top hit da
    /// busca, sem nenhum vídeo corrente no player: título, artistas
    /// (subtítulo), capa e duração. Nada de stream aqui — a rota de
    /// playbackinfo é separada e protegida da mesma forma.
    pub async fn video(&self, id: model::VideoId) -> Result<model::Video, ApiError> {
        let path = format!("videos/{}", id.0);
        let video: dto::pages::VideoDto = self.get_json(Base::V1, &path, &[]).await?;
        Ok(video.into_video())
    }

    /// O manifesto para tocar a faixa na qualidade pedida. O TIDAL pode
    /// devolver menos que o pedido — o `actual_quality` do manifesto diz
    /// o que veio. Um manifesto protegido é `ApiError::StreamProtected`.
    pub async fn playback_info(
        &self,
        track: model::TrackId,
        requested: model::AudioQuality,
    ) -> Result<model::PlaybackManifest, ApiError> {
        let path = format!("tracks/{}/playbackinfopostpaywall", track.0);
        let query = [
            ("audioquality", requested.as_api().to_string()),
            ("playbackmode", "STREAM".to_string()),
            ("assetpresentation", "FULL".to_string()),
        ];
        match self
            .get_json::<dto::playback::PlaybackInfoDto>(Base::V1, &path, &query)
            .await
        {
            Ok(info) => {
                // Manifesto vazio e tier lossless: a rota OpenAPI pode responder.
                if info.manifest_is_blank() && lossless_tier(requested) {
                    return self.track_manifest(track, requested).await;
                }
                info.into_manifest()
            }
            // O v1 recusou (código de protegido/disponibilidade) e o pedido
            // é Lossless/HiRes: tenta o OpenAPI `trackManifests`. Recusado
            // de novo, o erro volta.
            Err(ApiError::Status { .. }) if lossless_tier(requested) => {
                log::debug!("TIDAL GET /v1/{path} recusado; tentando trackManifests");
                self.track_manifest(track, requested).await
            }
            Err(error) => Err(error),
        }
    }

    /// A rota OpenAPI `v2/trackManifests/{id}`: o MPD vem numa `data:` URL
    /// base64 no `uri`. `drmData` na resposta é `ApiError::StreamProtected`.
    async fn track_manifest(
        &self,
        track: model::TrackId,
        requested: model::AudioQuality,
    ) -> Result<model::PlaybackManifest, ApiError> {
        let path = format!("trackManifests/{}", track.0);
        let mut query: Vec<(&str, String)> = vec![
            ("manifestType", "MPEG_DASH".to_string()),
            ("uriScheme", "DATA".to_string()),
            ("usage", "PLAYBACK".to_string()),
            ("adaptive", "false".to_string()),
        ];
        for format in formats_for(requested) {
            query.push(("formats", (*format).to_string()));
        }
        let document: dto::playback::TrackManifestsDto =
            self.get_json(Base::OpenApi, &path, &query).await?;
        document.into_manifest()
    }

    /// O stream de um vídeo: GET v1 `videos/{id}/playbackinfopostpaywall`
    /// com o mestre HLS (EMU) ou o MPD DASH em base64. Um manifesto
    /// protegido é `ApiError::StreamProtected` — recusado aqui, antes de
    /// qualquer download de segmento; nada descriptografa.
    pub async fn video_playbackinfo(
        &self,
        id: model::VideoId,
    ) -> Result<model::VideoStream, ApiError> {
        let path = format!("videos/{}/playbackinfopostpaywall", id.0);
        let query = [
            ("videoquality", "HIGH".to_string()),
            ("playbackmode", "STREAM".to_string()),
            ("assetpresentation", "FULL".to_string()),
        ];
        let info = self
            .get_json::<dto::playback::VideoPlaybackInfoDto>(Base::V1, &path, &query)
            .await?;
        info.into_stream()
    }
}

/// Os tiers que têm a rota OpenAPI como alternativa ao v1.
fn lossless_tier(quality: model::AudioQuality) -> bool {
    matches!(
        quality,
        model::AudioQuality::Lossless | model::AudioQuality::HiResLossless
    )
}

/// Os formatos pedidos ao `trackManifests`, do pior para o melhor (o TIDAL
/// devolve o melhor que tiver), como no player oficial.
fn formats_for(quality: model::AudioQuality) -> &'static [&'static str] {
    match quality {
        model::AudioQuality::Low => &["HEAACV1"],
        model::AudioQuality::High => &["HEAACV1", "AACLC"],
        model::AudioQuality::Lossless => &["HEAACV1", "AACLC", "FLAC"],
        model::AudioQuality::HiResLossless => &["HEAACV1", "AACLC", "FLAC", "FLAC_HIRES"],
    }
}

#[cfg(test)]
mod tests {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use tidalgpui_model as model;

    use crate::api::testing;
    use crate::error::ApiError;
    use crate::test_server::{ScriptedResponse, TestServer};

    const BTS: &str = include_str!("../tests/fixtures/playbackinfo_bts.json");
    const MPD: &str = include_str!("../tests/fixtures/manifest_dash.mpd");
    const REFUSED: &str = include_str!("../tests/fixtures/manifest_refused.json");
    const OPENAPI: &str = include_str!("../tests/fixtures/manifests_openapi.json");

    const TRACK: u64 = 77_646_168;
    const V1_PATH: &str = "/v1/tracks/77646168/playbackinfopostpaywall";
    const V2_PATH: &str = "/v2/trackManifests/77646168";
    const VIDEO: u64 = 113_264;
    const VIDEO_PATH: &str = "/v1/videos/113264/playbackinfopostpaywall";

    /// A resposta `playbackinfopostpaywall` com o MPD dado em base64 no
    /// campo `manifest`, como o TIDAL manda.
    fn dash_response(mpd: &str) -> String {
        format!(
            r#"{{"trackId":{TRACK},"assetPresentation":"FULL","audioMode":"STEREO","audioQuality":"HI_RES_LOSSLESS","manifestMimeType":"application/dash+xml","manifestHash":"aGFzaA==","manifest":"{}"}}"#,
            STANDARD.encode(mpd)
        )
    }

    /// O MPD que vem na `data:` URL base64 da fixture OpenAPI.
    fn openapi_fixture_mpd() -> String {
        let document: serde_json::Value = serde_json::from_str(OPENAPI).expect("fixture");
        let uri = document["data"]["attributes"]["uri"].as_str().expect("uri");
        let encoded = uri
            .strip_prefix("data:application/dash+xml;base64,")
            .expect("data url");
        String::from_utf8(STANDARD.decode(encoded).expect("base64")).expect("utf-8")
    }

    #[tokio::test]
    async fn playbackinfo_bts_maps_url_and_quality() {
        let server = TestServer::start().await;
        server.on("GET", V1_PATH, ScriptedResponse::json(200, BTS));
        let (_tokens, api) = testing::api(&server);
        let manifest = api
            .playback_info(model::TrackId(TRACK), model::AudioQuality::Lossless)
            .await
            .expect("manifesto BTS");
        assert_eq!(manifest.actual_quality, model::AudioQuality::Lossless);
        assert_eq!(manifest.codec, "flac");
        let model::ManifestSource::Bts { url } = &manifest.source else {
            panic!("fonte: {:?}", manifest.source)
        };
        assert_eq!(
            url,
            "https://sp-pr-fa.audio.tidal.com/mediatracks/abc/0.flac?token=t1~x"
        );
        // A requisição levou a qualidade pedida e os parâmetros do player.
        let gets = testing::gets_to(&server, V1_PATH);
        assert_eq!(gets.len(), 1);
        let path = &gets[0].path;
        assert!(path.contains("audioquality=LOSSLESS"), "{path}");
        assert!(path.contains("playbackmode=STREAM"), "{path}");
        assert!(path.contains("assetpresentation=FULL"), "{path}");
        // O Debug não entrega a URL (ela carrega token na query).
        let debug = format!("{manifest:?}");
        assert!(!debug.contains("t1~x"), "{debug}");
        assert!(!debug.contains("sp-pr-fa"), "{debug}");
        assert!(debug.contains("<stream url>"), "{debug}");
    }

    #[tokio::test]
    async fn drm_manifest_refused_without_urls() {
        let server = TestServer::start().await;
        server.on("GET", V1_PATH, ScriptedResponse::json(200, REFUSED));
        let (_tokens, api) = testing::api(&server);
        let error = api
            .playback_info(model::TrackId(TRACK), model::AudioQuality::Lossless)
            .await
            .expect_err("manifesto protegido");
        assert_eq!(error, ApiError::StreamProtected);
        assert_eq!(
            error.to_string(),
            "a faixa é protegida e não pode ser tocada"
        );
        // O erro não carrega URL nenhuma (nem no Debug).
        let text = format!("{error} {error:?}");
        assert!(!text.contains("segredo-drm"), "{text}");
        assert!(!text.contains("mediatracks"), "{text}");
        assert!(!text.contains("http"), "{text}");
        // Nada foi baixado: a única requisição foi a do próprio playbackinfo.
        assert_eq!(server.requests().len(), 1, "servidor não recebe download");
        assert_eq!(testing::gets_to(&server, V1_PATH).len(), 1);
    }

    #[tokio::test]
    async fn downgrade_surfaces_actual_quality() {
        let server = TestServer::start().await;
        // Pedido HI_RES_LOSSLESS, resposta LOSSLESS (a fixture BTS diz LOSSLESS).
        server.on("GET", V1_PATH, ScriptedResponse::json(200, BTS));
        let (_tokens, api) = testing::api(&server);
        let manifest = api
            .playback_info(model::TrackId(TRACK), model::AudioQuality::HiResLossless)
            .await
            .expect("manifesto");
        assert_eq!(
            manifest.actual_quality,
            model::AudioQuality::Lossless,
            "o downgrade fica visível: a qualidade real, não a pedida"
        );
        // O v1 respondeu 200: nenhuma chamada à rota OpenAPI.
        assert_eq!(testing::gets_to(&server, "/v2/trackManifests").len(), 0);
        let gets = testing::gets_to(&server, V1_PATH);
        assert_eq!(gets.len(), 1);
        assert!(
            gets[0].path.contains("audioquality=HI_RES_LOSSLESS"),
            "{}",
            gets[0].path
        );
    }

    #[tokio::test]
    async fn openapi_lossless_route_on_refusal() {
        let server = TestServer::start().await;
        // O v1 recusa (403 de assinatura/código de protegido)...
        server.on(
            "GET",
            V1_PATH,
            ScriptedResponse::json(
                403,
                r#"{"status":403,"subStatus":4033,"userMessage":"Subscription does not include this"}"#,
            ),
        );
        server.on("GET", V2_PATH, ScriptedResponse::json(200, OPENAPI));
        let (_tokens, api) = testing::api(&server);
        let manifest = api
            .playback_info(model::TrackId(TRACK), model::AudioQuality::Lossless)
            .await
            .expect("a rota OpenAPI responde");
        // A resposta trackManifests da fixture é FLAC 16/44.1 em DASH.
        assert_eq!(manifest.actual_quality, model::AudioQuality::Lossless);
        assert_eq!(manifest.codec, "flac");
        let model::ManifestSource::Dash(xml) = &manifest.source else {
            panic!("fonte: {:?}", manifest.source)
        };
        // O MPD veio da data: URL base64 da fixture, passado como está.
        assert_eq!(xml, &openapi_fixture_mpd());
        // As duas chamadas aconteceram, com os parâmetros certos.
        let v1 = testing::gets_to(&server, V1_PATH);
        assert_eq!(v1.len(), 1);
        assert!(
            v1[0].path.contains("audioquality=LOSSLESS"),
            "{}",
            v1[0].path
        );
        let v2 = testing::gets_to(&server, V2_PATH);
        assert_eq!(v2.len(), 1);
        let path = &v2[0].path;
        assert!(path.contains("manifestType=MPEG_DASH"), "{path}");
        assert!(path.contains("uriScheme=DATA"), "{path}");
        assert!(path.contains("usage=PLAYBACK"), "{path}");
        assert!(path.contains("adaptive=false"), "{path}");
        assert!(path.contains("formats=FLAC"), "{path}");
        assert!(!path.contains("FLAC_HIRES"), "{path}");
    }

    #[tokio::test]
    async fn openapi_also_refused_is_an_error() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            V1_PATH,
            ScriptedResponse::json(403, r#"{"status":403,"subStatus":4033}"#),
        );
        server.on(
            "GET",
            V2_PATH,
            ScriptedResponse::json(
                404,
                r#"{"errors":[{"status":"404","code":"CONTENT_NOT_FOUND"}]}"#,
            ),
        );
        let (_tokens, api) = testing::api(&server);
        let error = api
            .playback_info(model::TrackId(TRACK), model::AudioQuality::Lossless)
            .await
            .expect_err("recusado de novo");
        assert!(
            matches!(error, ApiError::Status { status: 404, .. }),
            "{error:?}"
        );
        assert_eq!(testing::gets_to(&server, V1_PATH).len(), 1);
        assert_eq!(testing::gets_to(&server, V2_PATH).len(), 1);
    }

    #[tokio::test]
    async fn dash_manifest_returns_xml() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            V1_PATH,
            ScriptedResponse::json(200, &dash_response(MPD)),
        );
        let protected = MPD.replace(
            "<Representation",
            r#"<ContentProtection schemeIdUri="urn:uuid:edef8ba9-79d6-4ace-a3c8-27dcd51d21ed"/><Representation"#,
        );
        server.on(
            "GET",
            V1_PATH,
            ScriptedResponse::json(200, &dash_response(&protected)),
        );
        let (_tokens, api) = testing::api(&server);

        // Sem ContentProtection: o XML passa como está, com a qualidade real.
        let manifest = api
            .playback_info(model::TrackId(TRACK), model::AudioQuality::HiResLossless)
            .await
            .expect("manifesto DASH");
        assert_eq!(manifest.actual_quality, model::AudioQuality::HiResLossless);
        assert_eq!(manifest.codec, "flac");
        let model::ManifestSource::Dash(xml) = &manifest.source else {
            panic!("fonte: {:?}", manifest.source)
        };
        assert_eq!(xml, MPD, "o MPD passa para o engine sem alterar");

        // Com ContentProtection no MPD: recusado antes de devolver o XML.
        let error = api
            .playback_info(model::TrackId(TRACK), model::AudioQuality::HiResLossless)
            .await
            .expect_err("MPD protegido");
        assert_eq!(error, ApiError::StreamProtected);
        // Só as duas chamadas de manifesto; nenhum download.
        assert_eq!(server.requests().len(), 2);
    }

    #[tokio::test]
    async fn drm_data_inside_bts_manifest_is_refused_before_any_url() {
        let server = TestServer::start().await;
        // Variante teórica: `drmData` dentro do próprio manifesto BTS.
        let bts = r#"{"mimeType":"audio/mp4","codecs":"mp4a.40.2","encryptionType":"NONE","drmData":{"drmSystem":"WIDEVINE"},"urls":["https://sp-pr-fa.audio.tidal.com/mediatracks/drm/0.mp4?token=token-drm-interno"]}"#;
        let body = format!(
            r#"{{"trackId":{TRACK},"assetPresentation":"FULL","audioQuality":"LOSSLESS","manifestMimeType":"application/vnd.tidal.bts","manifest":"{}"}}"#,
            STANDARD.encode(bts)
        );
        server.on("GET", V1_PATH, ScriptedResponse::json(200, &body));
        let (_tokens, api) = testing::api(&server);
        let error = api
            .playback_info(model::TrackId(TRACK), model::AudioQuality::Lossless)
            .await
            .expect_err("drmData no manifesto");
        assert_eq!(error, ApiError::StreamProtected);
        // O erro não carrega a URL do manifesto.
        let text = format!("{error} {error:?}");
        assert!(!text.contains("token-drm-interno"), "{text}");
        assert!(!text.contains("mediatracks"), "{text}");
        // Nada foi baixado: só a requisição do próprio playbackinfo.
        assert_eq!(server.requests().len(), 1, "servidor não recebe download");
    }

    /// A resposta `videos/{id}/playbackinfopostpaywall` com o manifesto
    /// dado em base64 no campo `manifest`, como o TIDAL manda.
    fn video_response(mime: &str, manifest: &str) -> String {
        format!(
            r#"{{"assetPresentation":"FULL","videoQuality":"HIGH","manifestMimeType":"{mime}","manifest":"{}"}}"#,
            STANDARD.encode(manifest)
        )
    }

    /// O `GET v1/videos/{id}` devolve os metadados do card: título,
    /// artistas (o subtítulo), capa e duração.
    #[tokio::test]
    async fn video_id_resolves_its_own_page_metadata() {
        let server = TestServer::start().await;
        let path = format!("/v1/videos/{VIDEO}");
        server.on(
            "GET",
            &path,
            ScriptedResponse::json(
                200,
                r#"{"id":113264,"title":"Get Lucky (Video)","duration":372,"imageId":"aaaa1111-2222-3333-4444-555566667777","artists":[{"id":8847,"name":"Daft Punk"},{"id":3651,"name":"Pharrell Williams"}],"releaseDate":"2013-04-19"}"#,
            ),
        );
        let (_tokens, api) = testing::api(&server);
        let video = api.video(model::VideoId(VIDEO)).await.expect("metadados");
        assert_eq!(video.id, model::VideoId(VIDEO));
        assert_eq!(video.title, "Get Lucky (Video)");
        assert_eq!(video.duration_secs, 372);
        assert_eq!(
            video.cover,
            Some(model::Image("aaaa1111-2222-3333-4444-555566667777".into()))
        );
        assert_eq!(
            video
                .artists
                .iter()
                .map(|artist| artist.name.as_str())
                .collect::<Vec<_>>(),
            vec!["Daft Punk", "Pharrell Williams"]
        );
        assert_eq!(video.release_date.as_deref(), Some("2013-04-19"));
        // Só a chamada de metadados: nada de playbackinfo nem download.
        assert_eq!(server.requests().len(), 1);
        assert_eq!(testing::gets_to(&server, &path).len(), 1);
    }

    #[tokio::test]
    async fn video_playbackinfo_maps_url_and_container() {
        let server = TestServer::start().await;
        // EMU (HLS): o mestre com token na query.
        let emu = r#"{"mimeType":"application/vnd.apple.mpegurl","urls":["https://video.tidal.com/master.m3u8?token=segredo-video"]}"#;
        server.on(
            "GET",
            VIDEO_PATH,
            ScriptedResponse::json(200, &video_response("application/vnd.tidal.emu", emu)),
        );
        // DASH limpo: o MPD passa como está.
        let mpd = MPD.replace("flac", "avc1.640028");
        server.on(
            "GET",
            VIDEO_PATH,
            ScriptedResponse::json(200, &video_response("application/dash+xml", &mpd)),
        );
        let (_tokens, api) = testing::api(&server);

        let stream = api
            .video_playbackinfo(model::VideoId(VIDEO))
            .await
            .expect("mestre HLS");
        assert_eq!(
            stream.hls_master.as_deref(),
            Some("https://video.tidal.com/master.m3u8?token=segredo-video")
        );
        assert!(stream.urls.is_empty(), "o mestre vai no hls_master");
        assert_eq!(stream.container, "hls");
        assert_eq!(stream.codec, "hls");
        assert!(stream.mpd.is_none());
        // A requisição levou os parâmetros do player de vídeo.
        let gets = testing::gets_to(&server, VIDEO_PATH);
        assert_eq!(gets.len(), 1);
        let path = &gets[0].path;
        assert!(path.contains("videoquality=HIGH"), "{path}");
        assert!(path.contains("playbackmode=STREAM"), "{path}");
        assert!(path.contains("assetpresentation=FULL"), "{path}");
        // O Debug não entrega a URL (ela carrega token na query).
        let debug = format!("{stream:?}");
        assert!(!debug.contains("segredo-video"), "{debug}");
        assert!(!debug.contains("video.tidal.com"), "{debug}");
        assert!(debug.contains("hls"), "{debug}");

        let stream = api
            .video_playbackinfo(model::VideoId(VIDEO))
            .await
            .expect("MPD de vídeo");
        assert_eq!(stream.container, "mp4");
        assert_eq!(stream.codec, "avc1.640028");
        assert!(stream.urls.is_empty(), "o MPD carrega as URLs");
        assert_eq!(stream.mpd.as_deref(), Some(mpd.as_str()));
        let debug = format!("{stream:?}");
        assert!(debug.contains("<mpd xml>"), "{debug}");
    }

    #[tokio::test]
    async fn video_drm_refused_without_url() {
        let server = TestServer::start().await;
        // EMU com `encryptionType` de DRM: recusado sem tocar nas URLs.
        let emu = r#"{"mimeType":"application/vnd.apple.mpegurl","encryptionType":"FAIRPLAY","urls":["https://video.tidal.com/segredo-drm/master.m3u8?token=segredo-video"]}"#;
        server.on(
            "GET",
            VIDEO_PATH,
            ScriptedResponse::json(200, &video_response("application/vnd.tidal.emu", emu)),
        );
        // DASH com `ContentProtection`: recusado antes de devolver o XML.
        let protected = MPD.replace(
            "<Representation",
            r#"<ContentProtection schemeIdUri="urn:uuid:edef8ba9-79d6-4ace-a3c8-27dcd51d21ed"/><Representation"#,
        );
        server.on(
            "GET",
            VIDEO_PATH,
            ScriptedResponse::json(200, &video_response("application/dash+xml", &protected)),
        );
        let (_tokens, api) = testing::api(&server);

        for _ in 0..2 {
            let error = api
                .video_playbackinfo(model::VideoId(VIDEO))
                .await
                .expect_err("vídeo protegido");
            assert_eq!(error, ApiError::StreamProtected);
            // O erro não carrega URL nenhuma (nem no Debug).
            let text = format!("{error} {error:?}");
            assert!(!text.contains("segredo-video"), "{text}");
            assert!(!text.contains("segredo-drm"), "{text}");
            assert!(!text.contains("video.tidal.com"), "{text}");
            assert!(!text.contains("http"), "{text}");
        }
        // Nada foi baixado: só as duas chamadas de manifesto.
        assert_eq!(server.requests().len(), 2, "servidor não recebe download");
    }

    /// Os parâmetros do `playbackinfopostpaywall` vão em minúsculas, como
    /// o player oficial manda.
    #[tokio::test]
    async fn playbackinfo_usa_parametros_minusculos() {
        let server = TestServer::start().await;
        server.on("GET", V1_PATH, ScriptedResponse::json(200, BTS));
        let emu = r#"{"mimeType":"application/vnd.apple.mpegurl","urls":["https://video.tidal.com/master.m3u8?token=segredo-video"]}"#;
        server.on(
            "GET",
            VIDEO_PATH,
            ScriptedResponse::json(200, &video_response("application/vnd.tidal.emu", emu)),
        );
        let (_tokens, api) = testing::api(&server);

        api.playback_info(model::TrackId(TRACK), model::AudioQuality::Lossless)
            .await
            .expect("manifesto da faixa");
        let gets = testing::gets_to(&server, V1_PATH);
        assert_eq!(gets.len(), 1);
        let path = &gets[0].path;
        assert!(path.contains("audioquality=LOSSLESS"), "{path}");
        assert!(path.contains("playbackmode=STREAM"), "{path}");
        assert!(path.contains("assetpresentation=FULL"), "{path}");
        assert!(!path.contains("audioQuality"), "{path}");
        assert!(!path.contains("playbackMode"), "{path}");
        assert!(!path.contains("assetPresentation"), "{path}");

        api.video_playbackinfo(model::VideoId(VIDEO))
            .await
            .expect("manifesto do vídeo");
        let gets = testing::gets_to(&server, VIDEO_PATH);
        assert_eq!(gets.len(), 1);
        let path = &gets[0].path;
        assert!(path.contains("videoquality=HIGH"), "{path}");
        assert!(path.contains("playbackmode=STREAM"), "{path}");
        assert!(path.contains("assetpresentation=FULL"), "{path}");
        assert!(!path.contains("videoQuality"), "{path}");
        assert!(!path.contains("playbackMode"), "{path}");
        assert!(!path.contains("assetPresentation"), "{path}");
    }
}
