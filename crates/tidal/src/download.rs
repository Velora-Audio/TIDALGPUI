//! Busca em streaming com Range para os downloads de faixa.
//!
//! Ao contrário do [`TidalApi::get_bytes`](crate::api::TidalApi::get_bytes)
//! — que carrega o corpo inteiro na RAM sob o timeout total de 30 s —,
//! o [`TidalApi::download_range`] entrega a resposta em pedaços ao `sink`
//! (sem bufferizar o corpo) e o teto é a ociosidade: `idle_timeout` sem
//! nenhum byte novo vira [`ApiError::Network`], nunca um prazo total.
//!
//! `offset > 0` sai como `Range: bytes={offset}-`. Um servidor que ignora
//! o Range responde 200 em vez de 206: o `sink` nem é chamado e o
//! [`RangeDone::resumed`] volta `false` para o chamador recomeçar do zero.
//! A URL assinada nunca aparece em erros, logs ou `Debug`: só status e
//! contagens.

use std::time::Duration;

use crate::api::TidalApi;
use crate::error::ApiError;

/// Ociosidade máxima sem progresso numa busca de download (20 s):
/// sem nenhum byte novo nesse prazo, a busca morre
/// como [`ApiError::Network`]. Nunca há timeout total no download.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(20);

/// O resultado de um [`TidalApi::download_range`]. Não carrega a URL —
/// o `Debug` é seguro.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RangeDone {
    /// A resposta começa no `offset` pedido (sempre `true` com
    /// `offset == 0`; `false` é um 200 de servidor que ignorou o Range).
    pub resumed: bool,
    /// O `sink` recebeu tudo que o servidor mandou nesta resposta
    /// (`false` é o `sink` pedindo para parar antes do fim).
    pub complete: bool,
    /// O tamanho total do recurso, quando o servidor o disse
    /// (`Content-Range` no 206, `Content-Length` no 200).
    pub total: Option<u64>,
}

impl TidalApi {
    /// Baixa `url` em streaming chamando `sink` por pedaço, a partir de
    /// `offset` (`Range: bytes={offset}-` quando `offset > 0`).
    ///
    /// Cada pedaço vem com o tamanho total do recurso, quando o servidor o
    /// disse (é o que o progresso mostra).
    ///
    /// O `sink` devolve `false` para parar antes do fim (o [`RangeDone`]
    /// volta com `complete: false`). `idle_timeout` sem byte novo é
    /// [`ApiError::Network`]. Um 200 com `offset > 0` é Range ignorado:
    /// volta `resumed: false` sem chamar o `sink`. 429 é
    /// [`ApiError::RateLimited`]; o resto não-2xx é
    /// [`ApiError::Status`] com `o stream respondeu HTTP {status}` (sem
    /// a URL, que carrega a assinatura na query).
    pub async fn download_range(
        &self,
        url: &str,
        offset: u64,
        idle_timeout: Duration,
        sink: &mut dyn FnMut(&[u8], Option<u64>) -> bool,
    ) -> Result<RangeDone, ApiError> {
        if let Some(refused) = self.refuse_if_offline() {
            return Err(refused);
        }
        let client = self.download_client();
        let mut request = client.get(url);
        if offset > 0 {
            request = request.header(reqwest::header::RANGE, format!("bytes={offset}-"));
        }
        // A ociosidade cobre a espera inteira: cabeçalhos e cada pedaço.
        let response = match tokio::time::timeout(idle_timeout, request.send()).await {
            Err(_) => {
                return Err(ApiError::Network(
                    "o stream parou de responder (sem progresso)".to_string(),
                ));
            }
            Ok(Err(error)) => {
                return Err(ApiError::Network(error.without_url().to_string()));
            }
            Ok(Ok(response)) => response,
        };
        let status = response.status();
        // Só método, status e ms no log: nunca a URL (assinatura na query).
        log::debug!("TIDAL download respondeu {status}");
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            // O recuo que o servidor pediu viaja no erro, como no
            // `get_json` — a fila de downloads o honra.
            return Err(ApiError::RateLimited(crate::api::retry_after(
                response.headers(),
            )));
        }
        if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE && offset > 0 {
            // O pedido passou do fim (sem `Content-Length` a leitura no
            // fim pede `bytes=N-` com N == tamanho): não é erro — o
            // recurso acaba aqui.
            return Ok(RangeDone {
                resumed: true,
                complete: true,
                total: Some(offset),
            });
        }
        if !status.is_success() {
            return Err(ApiError::Status {
                status: status.as_u16(),
                sub_status: None,
                message: format!("o stream respondeu HTTP {}", status.as_u16()),
            });
        }
        let total = content_total(&response, status);
        if offset > 0 && status != reqwest::StatusCode::PARTIAL_CONTENT {
            // 200 com offset é Range ignorado: o `sink` nem é chamado e o
            // chamador recomeça do zero (sem corrupção por duplicação).
            return Ok(RangeDone {
                resumed: false,
                complete: false,
                total,
            });
        }
        let mut response = response;
        loop {
            match tokio::time::timeout(idle_timeout, response.chunk()).await {
                Err(_) => {
                    return Err(ApiError::Network(
                        "o stream parou de responder (sem progresso)".to_string(),
                    ));
                }
                Ok(Err(error)) => {
                    return Err(ApiError::Network(error.without_url().to_string()));
                }
                Ok(Ok(None)) => break,
                Ok(Ok(Some(bytes))) => {
                    if bytes.is_empty() {
                        continue;
                    }
                    if !sink(&bytes, total) {
                        return Ok(RangeDone {
                            resumed: true,
                            complete: false,
                            total,
                        });
                    }
                }
            }
        }
        Ok(RangeDone {
            resumed: true,
            complete: true,
            total,
        })
    }
}

/// O tamanho total do recurso: `Content-Range: bytes S-E/T` no 206,
/// `Content-Length` no 200. `None` quando o servidor não disse.
fn content_total(response: &reqwest::Response, status: reqwest::StatusCode) -> Option<u64> {
    if status == reqwest::StatusCode::PARTIAL_CONTENT
        && let Some(range) = response
            .headers()
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|value| value.to_str().ok())
        && let Some((_, total)) = range.split_once('/')
    {
        return total.trim().parse().ok();
    }
    response
        .headers()
        .get(reqwest::header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::testing;
    use crate::test_server::{ScriptedResponse, TestServer};

    /// Corpo determinístico de 64 KiB para os testes de resume.
    fn body() -> Vec<u8> {
        (0..65_536u32)
            .map(|value| (value.wrapping_mul(2_654_435_761) >> 8) as u8)
            .collect()
    }

    /// As requisições GET ao caminho do stream (a query com o token vai
    /// junto no registro).
    fn audio_requests(server: &TestServer) -> Vec<crate::test_server::RecordedRequest> {
        server
            .requests()
            .into_iter()
            .filter(|request| request.method == "GET" && request.path.starts_with("/audio"))
            .collect()
    }

    #[tokio::test]
    async fn a_cut_download_resumes_at_the_first_missing_byte() {
        let body = body();
        let server = TestServer::start().await;
        server.on_range("GET", "/audio", body.clone());
        let (_tokens, api) = testing::api(&server);
        // A URL assinada: token na query, como as do stream real.
        let url = format!("{}/audio?token=segredo-do-stream", server.base_url());

        // O corte: o `sink` guarda só os primeiros 1000 bytes e manda
        // parar — o resto do pedaço em voo se perde, como num corte real.
        const KEPT: usize = 1000;
        let mut kept = Vec::new();
        let mut sink = |data: &[u8], _: Option<u64>| -> bool {
            let want = KEPT.saturating_sub(kept.len());
            kept.extend_from_slice(&data[..data.len().min(want)]);
            kept.len() < KEPT
        };
        let first = api
            .download_range(&url, 0, IDLE_TIMEOUT, &mut sink)
            .await
            .expect("primeira tentativa corta no meio");
        assert!(first.resumed, "offset zero sempre resume");
        assert!(!first.complete, "o sink mandou parar antes do fim");
        assert_eq!(kept.len(), KEPT, "o corte guarda exatos {KEPT} bytes");
        assert_eq!(kept, &body[..KEPT]);
        assert_eq!(first.total, Some(body.len() as u64));

        // O resume: o segundo pedido começa no primeiro byte que falta.
        let mut rest = Vec::new();
        let mut sink = |data: &[u8], _: Option<u64>| -> bool {
            rest.extend_from_slice(data);
            true
        };
        let second = api
            .download_range(&url, KEPT as u64, IDLE_TIMEOUT, &mut sink)
            .await
            .expect("o resume completa");
        assert!(second.resumed, "o servidor honrou o Range");
        assert!(second.complete);
        assert_eq!(second.total, Some(body.len() as u64));
        assert_eq!(rest, &body[KEPT..], "o resto vem do ponto do corte");

        // Montado, o arquivo é o corpo inteiro, sem faltar nem repetir.
        let mut assembled = kept;
        assembled.extend_from_slice(&rest);
        assert_eq!(assembled, body);

        // O segundo pedido levou `Range: bytes=1000-`; o primeiro, nenhum.
        let requests = audio_requests(&server);
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].header("range"), None);
        assert_eq!(requests[1].header("range"), Some("bytes=1000-"));
    }

    #[tokio::test]
    async fn a_server_ignoring_range_restarts_from_zero_without_corruption() {
        let body = body();
        let server = TestServer::start().await;
        // Servidor sem Range: sempre 200 com o corpo inteiro.
        server.on(
            "GET",
            "/audio",
            ScriptedResponse {
                status: 200,
                headers: vec![("content-type".to_string(), "audio/flac".to_string())],
                body: body.clone(),
                delay: None,
            },
        );
        let (_tokens, api) = testing::api(&server);
        let url = format!("{}/audio?token=segredo-do-stream", server.base_url());

        // Offset além do zero num servidor que ignora Range: 200, o `sink`
        // nem é chamado e o chamador recomeça do zero.
        let mut calls = 0u32;
        let mut sink = |_: &[u8], _: Option<u64>| -> bool {
            calls += 1;
            true
        };
        let ignored = api
            .download_range(&url, 1000, IDLE_TIMEOUT, &mut sink)
            .await
            .expect("200 não é erro");
        assert!(!ignored.resumed, "200 com offset é Range ignorado");
        assert_eq!(calls, 0, "nada do corpo parcial entra no arquivo");
        assert_eq!(ignored.total, Some(body.len() as u64));

        // Recomeçando do zero, o corpo vem inteiro e íntegro.
        let mut full = Vec::new();
        let mut sink = |data: &[u8], _: Option<u64>| -> bool {
            full.extend_from_slice(data);
            true
        };
        let done = api
            .download_range(&url, 0, IDLE_TIMEOUT, &mut sink)
            .await
            .expect("do zero completa");
        assert!(done.resumed);
        assert!(done.complete);
        assert_eq!(full, body, "sem duplicar nem faltar byte");

        let requests = audio_requests(&server);
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].header("range"), Some("bytes=1000-"));
        assert_eq!(requests[1].header("range"), None);
    }

    /// 416 com offset no tamanho é fim, não erro: o `RangeReader`
    /// termina sem pulo.
    #[tokio::test]
    async fn range_416_no_fim_e_eof() {
        let body = body();
        let server = TestServer::start().await;
        server.on_range("GET", "/audio", body.clone());
        let (_tokens, api) = testing::api(&server);
        let url = format!("{}/audio?token=segredo-do-stream", server.base_url());

        let mut calls = 0u32;
        let mut sink = |_: &[u8], _: Option<u64>| -> bool {
            calls += 1;
            true
        };
        let fim = api
            .download_range(&url, body.len() as u64, IDLE_TIMEOUT, &mut sink)
            .await
            .expect("416 no fim não é erro");
        assert!(fim.resumed, "o pedido cobriu o que havia");
        assert!(fim.complete, "nada mais a buscar");
        assert_eq!(fim.total, Some(body.len() as u64));
        assert_eq!(calls, 0, "nada a entregar no fim");
        let pedidos = audio_requests(&server);
        assert_eq!(pedidos.len(), 1);
        assert_eq!(
            pedidos[0].header("range"),
            Some(format!("bytes={}-", body.len()).as_str())
        );
    }

    #[tokio::test]
    async fn rate_limit_is_typed() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/audio",
            ScriptedResponse::json(429, "{}").with_header("Retry-After", "1"),
        );
        let (_tokens, api) = testing::api(&server);
        let url = format!("{}/audio?token=segredo-do-stream", server.base_url());
        let mut sink = |_: &[u8], _: Option<u64>| -> bool { true };
        let error = api
            .download_range(&url, 0, IDLE_TIMEOUT, &mut sink)
            .await
            .expect_err("429 é RateLimited");
        assert_eq!(error, ApiError::RateLimited(Some(Duration::from_secs(1))));
        let text = format!("{error} {error:?}");
        assert!(!text.contains("segredo-do-stream"), "{text}");
    }

    #[tokio::test]
    async fn expired_signed_url_is_a_status_without_the_url() {
        let server = TestServer::start().await;
        server.on("GET", "/audio", ScriptedResponse::json(403, "{}"));
        let (_tokens, api) = testing::api(&server);
        let url = format!("{}/audio?token=segredo-do-stream", server.base_url());
        let mut sink = |_: &[u8], _: Option<u64>| -> bool { true };
        let error = api
            .download_range(&url, 0, IDLE_TIMEOUT, &mut sink)
            .await
            .expect_err("URL vencida é 403");
        assert!(
            matches!(error, ApiError::Status { status: 403, .. }),
            "{error:?}"
        );
        assert!(error.to_string().contains("HTTP 403"), "{error}");
        let text = format!("{error} {error:?}");
        assert!(!text.contains("segredo-do-stream"), "{text}");
        assert!(!text.contains("/audio"), "{text}");
    }

    #[tokio::test]
    async fn idle_timeout_fires_without_progress() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/audio",
            ScriptedResponse::json(200, "{}").with_delay(Duration::from_millis(300)),
        );
        let (_tokens, api) = testing::api(&server);
        let url = format!("{}/audio?token=segredo-do-stream", server.base_url());
        let mut sink = |_: &[u8], _: Option<u64>| -> bool { true };
        let start = std::time::Instant::now();
        let error = api
            .download_range(&url, 0, Duration::from_millis(50), &mut sink)
            .await
            .expect_err("sem progresso, morre na ociosidade");
        assert!(
            matches!(error, ApiError::Network(_)),
            "ociosidade é erro de rede: {error:?}"
        );
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "morreu rápido, sem esperar o total: {:?}",
            start.elapsed()
        );
        let text = format!("{error} {error:?}");
        assert!(!text.contains("segredo-do-stream"), "{text}");
    }

    #[tokio::test]
    async fn download_errors_never_show_the_signed_url() {
        let server = TestServer::start().await;
        server.on("GET", "/audio", ScriptedResponse::json(403, "{}"));
        let (_tokens, api) = testing::api(&server);
        let url = format!("{}/audio?token=segredo-assinado-xyz", server.base_url());
        let mut sink = |_: &[u8], _: Option<u64>| -> bool { true };
        let error = api
            .download_range(&url, 0, IDLE_TIMEOUT, &mut sink)
            .await
            .expect_err("403");
        for text in [error.to_string(), format!("{error:?}")] {
            assert!(!text.contains("segredo-assinado-xyz"), "{text}");
            assert!(!text.contains("token="), "{text}");
            assert!(!text.contains(&url), "{text}");
        }
        // O `Debug` do resultado também não teria onde vazar a URL: nem
        // campo de URL ele tem.
        let done = RangeDone {
            resumed: true,
            complete: true,
            total: Some(3),
        };
        let debug = format!("{done:?}");
        assert!(debug.contains("resumed"), "{debug}");
    }
}
