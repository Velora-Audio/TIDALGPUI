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
            // Cache quente: serve do disco sem rede. O `cover_image`
            // pinta o caminho local no 1.º quadro; isto cobre os demais
            // `img` (barra, fila, compacto, herói) sem mudar cada tela.
            if method == reqwest::Method::GET
                && let Some(caminho) = crate::image_cache::global_get(&url)
                && let Ok(bytes) = std::fs::read(&caminho)
            {
                let mut builder = Response::builder().status(200);
                builder
                    .headers_mut()
                    .expect("resposta do cache com headers")
                    .insert(
                        "content-type",
                        HeaderValue::from_static(tipo_do_cache(&caminho)),
                    );
                return Ok(builder.body(AsyncBody::from(bytes))?);
            }
            crate::runtime::spawn(async move {
                let mut request = client.request(method, url.clone());
                for (name, value) in parts.headers.iter() {
                    request = request.header(name.as_str(), value.as_bytes());
                }
                let response = request.send().await?;
                let status = response.status().as_u16();
                let headers = response.headers().clone();
                let tipo = headers
                    .get("content-type")
                    .and_then(|valor| valor.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                let bytes = response.bytes().await?;
                // Cache frio: guarda o que a rede trouxe (a allowlist
                // recusa o que não é capa; o próximo `img` sai do disco).
                if let Some(cache) = crate::image_cache::global() {
                    let _ = cache.store(&url, &bytes, &tipo);
                }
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

/// O content-type pelo sufixo do arquivo guardado (para a resposta do
/// cache quente dizer o que é).
fn tipo_do_cache(caminho: &std::path::Path) -> &'static str {
    let ext = caminho
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase());
    match ext.as_deref() {
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        _ => "image/jpeg",
    }
}
