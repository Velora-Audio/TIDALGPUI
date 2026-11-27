//! O cliente HTTP que o GPUI usa para carregar imagens (`img()`).
//!
//! O GPUI nativo não instala cliente nenhum: sem `App::set_http_client`
//! toda capa remota falha com "No HttpClient available" (as capas do
//! now playing, da barra e das páginas). Este cliente leva cada pedido ao
//! runtime tokio do app — o executor do GPUI não é um runtime tokio — e
//! devolve a resposta em memória (as imagens são pequenas; nada de
//! `stream`, que exigiria outra feature do reqwest).
//!
//! Só as imagens passam por aqui: o corpo do request do `img()` é vazio e
//! é ignorado de propósito. As chamadas da API TIDAL continuam no
//! `tidalgpui_tidal::api` (com tokens, proxy e retry próprios).

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use anyhow::Result;
use gpui_kit::http_client::{AsyncBody, HttpClient, Request, Response, Url, http::HeaderValue};

/// O cliente dos `img()` remotos: um reqwest com user agent próprio.
pub struct AppHttpClient {
    client: reqwest::Client,
}

impl AppHttpClient {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .user_agent("TidalGPUI/0.1")
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .build()
            .expect("o cliente HTTP das imagens");
        Self { client }
    }
}

impl Default for AppHttpClient {
    fn default() -> Self {
        Self::new()
    }
}

/// O tipo do `send` do trait (sem trazer o alias `futures::BoxFuture` como
/// dependência direta).
type SendFuture = Pin<Box<dyn Future<Output = Result<Response<AsyncBody>>> + Send>>;

impl HttpClient for AppHttpClient {
    fn user_agent(&self) -> Option<&HeaderValue> {
        None
    }

    fn proxy(&self) -> Option<&Url> {
        None
    }

    fn send(&self, request: Request<AsyncBody>) -> SendFuture {
        let client = self.client.clone();
        Box::pin(async move {
            let (parts, _body) = request.into_parts();
            let method = reqwest::Method::from_bytes(parts.method.as_str().as_bytes())?;
            let url = parts.uri.to_string();
            crate::runtime::spawn(async move {
                let mut request = client.request(method, url);
                for (name, value) in parts.headers.iter() {
                    request = request.header(name.as_str(), value.as_bytes());
                }
                let response = request.send().await?;
                let status = response.status().as_u16();
                let headers = response.headers().clone();
                let bytes = response.bytes().await?;
                let mut builder = Response::builder().status(status);
                builder
                    .headers_mut()
                    .expect("resposta http com headers")
                    .extend(headers);
                Ok::<Response<AsyncBody>, anyhow::Error>(
                    builder.body(AsyncBody::from(bytes.to_vec()))?,
                )
            })
            .await
            .map_err(anyhow::Error::from)?
        })
    }
}
