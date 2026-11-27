//! As letras de uma faixa (openapi `tracks/{id}/relationships/lyrics`) e
//! o parser do LRC que o TIDAL manda no `lrcText`.
//!
//! Dois comportamentos que vêm do TidalFast e um ruling: 401/403/404
//! (sem direito à letra ou faixa desconhecida) devolvem `Ok(None)` — a
//! aba some, não é erro; o LRC manda sobre o texto corrido; e recurso
//! presente sem palavra nenhuma é instrumental (`model::Lyrics::
//! instrumental`), que a UI mostra como estado vazio em vez de sumir.

use serde_json::Value;
use tidalgpui_model as model;

use crate::api::{Base, TidalApi};
use crate::dto;
use crate::error::ApiError;

impl TidalApi {
    /// A letra da faixa; `None` quando o TIDAL não tem uma — resposta
    /// vazia, ou recusada por direitos (401/403) ou faixa desconhecida
    /// (404).
    pub async fn lyrics(&self, id: model::TrackId) -> Result<Option<model::Lyrics>, ApiError> {
        let document: Value = match self
            .get_json(
                Base::OpenApi,
                &format!("tracks/{}/relationships/lyrics", id.0),
                &[("include", "lyrics".to_string())],
            )
            .await
        {
            Ok(document) => document,
            Err(ApiError::Status {
                status: 401 | 403 | 404,
                ..
            }) => return Ok(None),
            Err(error) => return Err(error),
        };
        Ok(dto::lyrics::jsonapi_lyrics(&document).map(|attributes| attributes.into_lyrics()))
    }
}

/// Uma linha do LRC. Marcas como `[ar:…]` não carregam dígitos no tempo e
/// são puladas; uma linha pode abrir com vários carimbos (a mesma frase
/// volta no refrão) e expande em uma linha por carimbo; o resultado é
/// ordenado pelo tempo. Linha com carimbo e palavra nenhuma permanece —
/// é a pausa instrumental que a UI rende como ♪.
pub fn parse_lrc(text: &str) -> Vec<model::LyricsLine> {
    let mut lines = Vec::new();
    for raw in text.lines() {
        let mut rest = raw.trim_start();
        let mut times = Vec::new();
        while let Some(stamp) = leading_stamp(rest) {
            times.push(stamp.0);
            rest = &rest[stamp.1..];
        }
        if times.is_empty() {
            continue;
        }
        let body = rest.trim();
        for at_ms in times {
            lines.push(model::LyricsLine {
                at_ms: Some(at_ms),
                text: body.to_string(),
            });
        }
    }
    lines.sort_by_key(|line| line.at_ms);
    lines
}

/// Um carimbo no começo de `text`: os milissegundos dele e o tamanho que
/// ele ocupa. `[mm:ss]`, `[mm:ss.f]`, `[mm:ss.ff]` e `[mm:ss.fff]` (a
/// fração curta são centésimas/dez Avos; a longa, truncada a ms).
fn leading_stamp(text: &str) -> Option<(u32, usize)> {
    let inner = text.strip_prefix('[')?;
    let close = inner.find(']')?;
    let stamp = &inner[..close];
    let (minutes, seconds) = stamp.split_once(':')?;
    let (seconds, fraction) = match seconds.find(['.', ':']) {
        Some(dot) => (&seconds[..dot], Some(&seconds[dot + 1..])),
        None => (seconds, None),
    };
    let minutes: u32 = minutes.parse().ok()?;
    let seconds: u32 = seconds.parse().ok()?;
    let fraction_ms = match fraction {
        Some(digits) if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) => {
            let value: u32 = digits.chars().take(3).collect::<String>().parse().ok()?;
            value * 10u32.pow(3u32.saturating_sub(digits.len().min(3) as u32))
        }
        Some(_) => return None,
        None => 0,
    };
    Some((minutes * 60_000 + seconds * 1_000 + fraction_ms, close + 2))
}

#[cfg(test)]
mod tests {
    use tidalgpui_model as model;

    use super::parse_lrc;
    use crate::api::testing;
    use crate::test_server::{ScriptedResponse, TestServer};

    /// Copiada de `labs/TidalFast/src/api/tidal/fixtures/lyrics.json`
    /// (dados): o documento JSON:API de `relationships/lyrics`, com LRC
    /// multi-carimbo, provedora e `LEFT_TO_RIGHT`.
    const LYRICS: &str = include_str!("../tests/fixtures/lyrics.json");

    #[test]
    fn lyrics_lrc_parses_multi_stamp() {
        let lines = parse_lrc(
            "[ar:Daft Punk]\n\
             [00:28.12]Like the legend of the phoenix\n\
             [01:02.34][02:18.56]We are up all night to get lucky\n\
             [00:05.00]",
        );
        // A mesma frase com dois carimbos expande em duas linhas; as sem
        // carimbo (a marca `[ar:]`) somem; o resultado é ordenado; a linha
        // carimbada e vazia permanece vazia (a pausa que a UI rende ♪).
        assert_eq!(
            lines,
            vec![
                model::LyricsLine {
                    at_ms: Some(5_000),
                    text: String::new(),
                },
                model::LyricsLine {
                    at_ms: Some(28_120),
                    text: "Like the legend of the phoenix".into(),
                },
                model::LyricsLine {
                    at_ms: Some(62_340),
                    text: "We are up all night to get lucky".into(),
                },
                model::LyricsLine {
                    at_ms: Some(138_560),
                    text: "We are up all night to get lucky".into(),
                },
            ]
        );
    }

    #[test]
    fn lrc_fractions_and_colon_fractions_parse() {
        let lines = parse_lrc("[00:28.1]um dígito\n[00:28.123456]três\n[01:02]sem fração");
        assert_eq!(
            lines.iter().map(|line| line.at_ms).collect::<Vec<_>>(),
            [Some(28_100), Some(28_123), Some(62_000)]
        );
        // Carimbo malformado (fração com letra) pula a linha.
        assert!(parse_lrc("[00:28.x]não").is_empty());
        assert!(parse_lrc("sem carimbo nenhum").is_empty());
    }

    #[tokio::test]
    async fn lyrics_fixture_maps_lrc_provider_and_direction() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/v2/tracks/77646168/relationships/lyrics",
            ScriptedResponse::json(200, LYRICS),
        );
        let (_tokens, api) = testing::api(&server);
        let lyrics = api
            .lyrics(model::TrackId(77_646_168))
            .await
            .expect("letras")
            .expect("o TIDAL tem uma");

        assert!(lyrics.synced);
        assert!(!lyrics.instrumental);
        assert!(!lyrics.rtl);
        assert_eq!(lyrics.provider.as_deref(), Some("MUSIXMATCH"));
        // As linhas do lrcText, já expandidas e ordenadas — sem a linha
        // carimbada e vazia, que a conversão do TIDAL descarta.
        assert_eq!(
            lyrics.lines,
            vec![
                model::LyricsLine {
                    at_ms: Some(28_120),
                    text: "Like the legend of the phoenix".into(),
                },
                model::LyricsLine {
                    at_ms: Some(31_400),
                    text: "All ends with beginnings".into(),
                },
                model::LyricsLine {
                    at_ms: Some(62_340),
                    text: "We are up all night to get lucky".into(),
                },
                model::LyricsLine {
                    at_ms: Some(138_560),
                    text: "We are up all night to get lucky".into(),
                },
            ]
        );

        let gets = testing::gets_to(&server, "/v2/tracks/77646168/relationships/lyrics");
        assert_eq!(gets.len(), 1);
        assert!(gets[0].path.contains("include=lyrics"), "{}", gets[0].path);
    }

    #[tokio::test]
    async fn lyrics_404_is_none() {
        let server = TestServer::start().await;
        // Faixa sem letra (404), sem direito (401 de disponibilidade) e
        // recusada (403): nenhuma é erro — a letra some.
        server.on(
            "GET",
            "/v2/tracks/1/relationships/lyrics",
            ScriptedResponse::json(404, r#"{"status":404,"subStatus":null}"#),
        );
        server.on(
            "GET",
            "/v2/tracks/2/relationships/lyrics",
            ScriptedResponse::json(
                401,
                r#"{"status":401,"subStatus":4005,"userMessage":"Asset is not ready for playback"}"#,
            ),
        );
        server.on(
            "GET",
            "/v2/tracks/3/relationships/lyrics",
            ScriptedResponse::json(403, r#"{"status":403,"subStatus":null}"#),
        );
        let (_tokens, api) = testing::api(&server);
        for id in [1, 2, 3] {
            let lyrics = api
                .lyrics(model::TrackId(id))
                .await
                .expect("sem letra não é erro");
            assert_eq!(lyrics, None, "faixa {id}");
        }
        for id in [1, 2, 3] {
            assert_eq!(
                testing::gets_to(&server, &format!("/v2/tracks/{id}/relationships/lyrics")).len(),
                1
            );
        }
    }

    #[tokio::test]
    async fn instrumental_flag() {
        let server = TestServer::start().await;
        // Recurso presente, palavra nenhuma: o TIDAL sabe que a gravação
        // é instrumental (ruling — o openapi não traz marca própria).
        server.on(
            "GET",
            "/v2/tracks/7/relationships/lyrics",
            ScriptedResponse::json(
                200,
                r#"{"data":[{"id":"l1","type":"lyrics"}],"included":[
                    {"id":"l1","type":"lyrics","attributes":{"technicalStatus":"OK"}}]}"#,
            ),
        );
        let (_tokens, api) = testing::api(&server);
        let lyrics = api
            .lyrics(model::TrackId(7))
            .await
            .expect("letras")
            .expect("instrumental é Some, para a UI mostrar o estado vazio");
        assert!(lyrics.instrumental);
        assert!(!lyrics.synced);
        assert!(lyrics.lines.is_empty());
        assert_eq!(
            testing::gets_to(&server, "/v2/tracks/7/relationships/lyrics").len(),
            1
        );
    }

    #[tokio::test]
    async fn rtl_flag() {
        let server = TestServer::start().await;
        // Hebraico, escrito da direita para a esquerda (a direita é o
        // primeiro caractere do texto bruto).
        server.on(
            "GET",
            "/v2/tracks/8/relationships/lyrics",
            ScriptedResponse::json(
                200,
                r#"{"data":[{"id":"l1","type":"lyrics"}],"included":[
                    {"id":"l1","type":"lyrics","attributes":{
                        "direction":"RIGHT_TO_LEFT",
                        "text":"שורה ראשונה\nשורה שנייה",
                        "provider":{"name":"MUSIXMATCH"}}}]}"#,
            ),
        );
        let (_tokens, api) = testing::api(&server);
        let lyrics = api
            .lyrics(model::TrackId(8))
            .await
            .expect("letras")
            .expect("letra");
        assert!(lyrics.rtl);
        assert!(!lyrics.synced);
        assert_eq!(lyrics.provider.as_deref(), Some("MUSIXMATCH"));
        assert_eq!(lyrics.lines.len(), 2);
        assert_eq!(lyrics.lines[0].text, "שורה ראשונה");
        assert_eq!(lyrics.lines[0].at_ms, None);
    }
}
