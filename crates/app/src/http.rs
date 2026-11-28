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
//! é ignorado de propósito. Sem rede, nenhuma sai ([`install`]).
//! As chamadas da API TIDAL continuam no
//! `tidalgpui_tidal::api` (com tokens, proxy e retry próprios).

use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Result;
use gpui_kit::http_client::{AsyncBody, HttpClient, Request, Response, Url, http::HeaderValue};
use gpui_kit::{App, Entity, ImgResourceLoader, Resource};

use crate::session::Session;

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

/// Instala o cliente das imagens no app, calado enquanto a sessão estiver
/// sem rede: o modo offline não pede nada ao TIDAL, nem capa. A que foi
/// recusada é esquecida na volta, para ser pedida de novo (o GPUI guarda
/// também as falhas).
pub fn install(inner: Arc<dyn HttpClient>, session: &Entity<Session>, cx: &mut App) {
    let gate = Arc::new(Gate::default());
    gate.offline
        .store(session.read(cx).is_offline(), Ordering::SeqCst);
    cx.set_http_client(Arc::new(GatedClient {
        inner,
        gate: gate.clone(),
    }));
    cx.observe(session, move |session, cx| {
        let offline = session.read(cx).is_offline();
        if gate.offline.swap(offline, Ordering::SeqCst) && !offline {
            let refused = std::mem::take(&mut *gate.refused.lock().expect("capas recusadas"));
            for url in refused {
                cx.remove_asset::<ImgResourceLoader>(&Resource::Uri(url.into()));
            }
            cx.refresh_windows();
        }
    })
    .detach();
}

/// Se as imagens podem sair, e o que foi recusado enquanto não podiam.
#[derive(Default)]
struct Gate {
    offline: AtomicBool,
    refused: Mutex<HashSet<String>>,
}

struct GatedClient {
    inner: Arc<dyn HttpClient>,
    gate: Arc<Gate>,
}

impl HttpClient for GatedClient {
    fn user_agent(&self) -> Option<&HeaderValue> {
        self.inner.user_agent()
    }

    fn proxy(&self) -> Option<&Url> {
        self.inner.proxy()
    }

    fn send(&self, request: Request<AsyncBody>) -> SendFuture {
        if self.gate.offline.load(Ordering::SeqCst) {
            self.gate
                .refused
                .lock()
                .expect("capas recusadas")
                .insert(request.uri().to_string());
            return Box::pin(async { Err(anyhow::anyhow!("offline")) });
        }
        self.inner.send(request)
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
