//! Servidor HTTP/1.1 local para os testes de rede (só 127.0.0.1, nunca
//! contra o TIDAL). Responde por rota (método + caminho) a partir de um
//! script de respostas e registra as requisições recebidas, para o app e
//! para as tarefas de teste. Uma tarefa por conexão, então requisições
//! paralelas são atendidas em paralelo.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// Uma resposta roteirizada. O `Debug` não mostra cabeçalhos nem corpo
/// (o corpo pode ser uma resposta de token com segredo).
#[derive(Clone)]
pub struct ScriptedResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub delay: Option<Duration>,
}

impl std::fmt::Debug for ScriptedResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScriptedResponse")
            .field("status", &self.status)
            .field(
                "headers",
                &self
                    .headers
                    .iter()
                    .map(|(name, _)| name.clone())
                    .collect::<Vec<_>>(),
            )
            .field("body_len", &self.body.len())
            .field("delay", &self.delay)
            .finish()
    }
}

impl ScriptedResponse {
    /// Resposta com corpo JSON.
    pub fn json(status: u16, body: &str) -> Self {
        Self {
            status,
            headers: vec![("content-type".to_string(), "application/json".to_string())],
            body: body.as_bytes().to_vec(),
            delay: None,
        }
    }

    /// Acrescenta um cabeçalho à resposta.
    pub fn with_header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }

    /// Atrasa a resposta (para testar esperas/timeout do cliente).
    pub fn with_delay(mut self, delay: Duration) -> Self {
        self.delay = Some(delay);
        self
    }
}

/// Uma requisição recebida pelo servidor. O `Debug` não mostra valores de
/// cabeçalhos, corpo nem a query do caminho (podem carregar token, código
/// ou verifier).
#[derive(Clone)]
pub struct RecordedRequest {
    pub method: String,
    /// Caminho + query, ex. `/v1/oauth2/token?a=1`.
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// Quando o servidor recebeu o pedido (antes do atraso roteirizado):
    /// prova sobreposição de rotas paralelas sem tempo de parede.
    pub arrived_at: std::time::Instant,
}

impl std::fmt::Debug for RecordedRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecordedRequest")
            .field("method", &self.method)
            .field("path", &path_only(&self.path))
            .field(
                "headers",
                &self
                    .headers
                    .iter()
                    .map(|(name, _)| name.clone())
                    .collect::<Vec<_>>(),
            )
            .field("body_len", &self.body.len())
            .finish()
    }
}

impl RecordedRequest {
    /// O corpo como texto (perda em UTF-8 inválido).
    pub fn body_text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    /// O valor de um cabeçalho (nome sem caso).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

struct State {
    routes: HashMap<(String, String), VecDeque<ScriptedResponse>>,
    /// Corpos que honram `Range: bytes=N-` como um servidor de stream real:
    /// 200 inteiro sem Range (ou com `bytes=0-`) e 206 fatiado a partir de
    /// N, com `Content-Range`. Para os testes de resume do baixador.
    range_routes: HashMap<(String, String), Vec<u8>>,
    requests: Vec<RecordedRequest>,
}

/// Servidor de teste em 127.0.0.1 numa porta livre.
pub struct TestServer {
    base: String,
    state: Arc<Mutex<State>>,
    task: tokio::task::JoinHandle<()>,
}

impl TestServer {
    /// Sobe o servidor em 127.0.0.1:0.
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind 127.0.0.1:0");
        let base = format!("http://{}", listener.local_addr().expect("addr"));
        let state = Arc::new(Mutex::new(State {
            routes: HashMap::new(),
            range_routes: HashMap::new(),
            requests: Vec::new(),
        }));
        let shared = state.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(serve(stream, shared.clone()));
            }
        });
        Self { base, state, task }
    }

    /// A base, ex. `http://127.0.0.1:41234`.
    pub fn base_url(&self) -> String {
        self.base.clone()
    }

    /// Registra uma resposta para método+caminho (a query é ignorada no
    /// roteamento). Numa sequência de registros, cada requisição consome a
    /// próxima e a última se repete.
    pub fn on(&self, method: &str, path: &str, response: ScriptedResponse) {
        let key = (method.to_ascii_uppercase(), path_only(path));
        self.state
            .lock()
            .expect("server state")
            .routes
            .entry(key)
            .or_default()
            .push_back(response);
    }

    /// Registra um corpo que honra `Range: bytes=N-`: sem Range (ou
    /// `bytes=0-`) responde 200 com o corpo inteiro; com `bytes=N-`
    /// (0 < N < len) responde 206 com o corpo a partir de N e o
    /// `Content-Range`; com N além do fim responde 416. A query é
    /// ignorada no roteamento, como no `on`.
    pub fn on_range(&self, method: &str, path: &str, body: Vec<u8>) {
        let key = (method.to_ascii_uppercase(), path_only(path));
        self.state
            .lock()
            .expect("server state")
            .range_routes
            .insert(key, body);
    }

    /// Todas as requisições recebidas, na ordem.
    pub fn requests(&self) -> Vec<RecordedRequest> {
        self.state.lock().expect("server state").requests.clone()
    }

    /// As requisições recebidas para um método+caminho exatos.
    pub fn requests_to(&self, method: &str, path: &str) -> Vec<RecordedRequest> {
        let method = method.to_ascii_uppercase();
        self.requests()
            .into_iter()
            .filter(|request| request.method == method && request.path == path)
            .collect()
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn serve(mut stream: TcpStream, state: Arc<Mutex<State>>) {
    let Some(request) = read_request(&mut stream).await else {
        return;
    };
    let response = {
        let mut state = state.lock().expect("server state");
        let key = (request.method.clone(), path_only(&request.path));
        state.requests.push(request);
        let range = state
            .requests
            .last()
            .expect("recém-registrada")
            .header("range")
            .map(str::to_string);
        if let Some(body) = state.range_routes.get(&key).cloned() {
            range_response(&body, range_start(range.as_deref()))
        } else {
            match state.routes.get_mut(&key) {
                // Num script com várias respostas, consome a próxima; a última
                // se repete.
                Some(script) if script.len() > 1 => script.pop_front().expect("non-empty"),
                Some(script) => script.front().expect("non-empty").clone(),
                None => ScriptedResponse::json(404, "{}"),
            }
        }
    };
    if let Some(delay) = response.delay {
        tokio::time::sleep(delay).await;
    }
    let mut head = format!(
        "HTTP/1.1 {} {}\r\n",
        response.status,
        reason(response.status)
    );
    for (name, value) in &response.headers {
        head.push_str(name);
        head.push_str(": ");
        head.push_str(value);
        head.push_str("\r\n");
    }
    head.push_str(&format!(
        "content-length: {}\r\nconnection: close\r\n\r\n",
        response.body.len()
    ));
    let _ = stream.write_all(head.as_bytes()).await;
    let _ = stream.write_all(&response.body).await;
    let _ = stream.shutdown().await;
}

/// Lê uma requisição (cabeçalhos + corpo por `content-length` ou chunked).
async fn read_request(stream: &mut TcpStream) -> Option<RecordedRequest> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 8192];
    let header_end = loop {
        if let Some(position) = find(&buffer, b"\r\n\r\n") {
            break position + 4;
        }
        if buffer.len() > 1024 * 1024 {
            return None;
        }
        let read = stream.read(&mut chunk).await.ok()?;
        if read == 0 {
            return None;
        }
        buffer.extend_from_slice(&chunk[..read]);
    };
    let head = String::from_utf8_lossy(&buffer[..header_end]).to_string();
    let mut lines = head.lines();
    let request_line = lines.next()?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();
    let mut headers = Vec::new();
    let mut content_length = 0usize;
    let mut chunked = false;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim().to_string();
        let value = value.trim().to_string();
        if name.eq_ignore_ascii_case("content-length") {
            content_length = value.parse().unwrap_or(0);
        } else if name.eq_ignore_ascii_case("transfer-encoding")
            && value.to_ascii_lowercase().contains("chunked")
        {
            chunked = true;
        }
        headers.push((name, value));
    }
    let body = if chunked {
        read_chunked_body(stream, &mut buffer, header_end).await?
    } else {
        while buffer.len() < header_end + content_length {
            let read = stream.read(&mut chunk).await.ok()?;
            if read == 0 {
                break;
            }
            buffer.extend_from_slice(&chunk[..read]);
        }
        let body_end = (header_end + content_length).min(buffer.len());
        buffer[header_end..body_end].to_vec()
    };
    Some(RecordedRequest {
        method,
        path,
        headers,
        body,
        arrived_at: std::time::Instant::now(),
    })
}

/// Decodifica um corpo `transfer-encoding: chunked` que começa em `start`.
async fn read_chunked_body(
    stream: &mut TcpStream,
    buffer: &mut Vec<u8>,
    mut start: usize,
) -> Option<Vec<u8>> {
    let mut chunk = [0u8; 8192];
    let mut body = Vec::new();
    loop {
        let line_end = loop {
            if let Some(position) = find(&buffer[start..], b"\r\n") {
                break start + position;
            }
            let read = stream.read(&mut chunk).await.ok()?;
            if read == 0 {
                return None;
            }
            buffer.extend_from_slice(&chunk[..read]);
        };
        let size_text = String::from_utf8_lossy(&buffer[start..line_end]).to_string();
        let size = usize::from_str_radix(size_text.trim().split(';').next()?, 16).ok()?;
        start = line_end + 2;
        while buffer.len() < start + size + 2 {
            let read = stream.read(&mut chunk).await.ok()?;
            if read == 0 {
                break;
            }
            buffer.extend_from_slice(&chunk[..read]);
        }
        body.extend_from_slice(&buffer[start..start + size]);
        start += size + 2; // dados + CRLF
        if size == 0 {
            break;
        }
    }
    Some(body)
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        206 => "Partial Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        408 => "Request Timeout",
        416 => "Range Not Satisfiable",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "",
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// O deslocamento pedido pelo `Range: bytes=N-`, se houver e for válido.
fn range_start(header: Option<&str>) -> Option<u64> {
    let header = header?;
    let rest = header.strip_prefix("bytes=")?;
    let (start, _) = rest.split_once('-')?;
    start.trim().parse().ok()
}

/// A resposta de uma rota `on_range`: 200 inteiro, 206 fatiado ou 416.
fn range_response(body: &[u8], start: Option<u64>) -> ScriptedResponse {
    let len = body.len() as u64;
    match start {
        None | Some(0) => ScriptedResponse {
            status: 200,
            headers: vec![("accept-ranges".to_string(), "bytes".to_string())],
            body: body.to_vec(),
            delay: None,
        },
        Some(start) if start < len => {
            let from = start as usize;
            ScriptedResponse {
                status: 206,
                headers: vec![
                    ("accept-ranges".to_string(), "bytes".to_string()),
                    (
                        "content-range".to_string(),
                        format!("bytes {start}-{}/{len}", len - 1),
                    ),
                ],
                body: body[from..].to_vec(),
                delay: None,
            }
        }
        Some(_) => ScriptedResponse {
            status: 416,
            headers: vec![("content-range".to_string(), format!("bytes */{len}"))],
            body: Vec::new(),
            delay: None,
        },
    }
}

/// O caminho sem a query, ex. `/v1/token?a=1` -> `/v1/token`.
fn path_only(path: &str) -> String {
    path.split('?').next().unwrap_or(path).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn serves_a_scripted_response_and_records_the_request() {
        let server = TestServer::start().await;
        server.on(
            "POST",
            "/v1/oauth2/token",
            ScriptedResponse::json(200, r#"{"ok":true}"#).with_header("x-extra", "sim"),
        );
        let response = reqwest::Client::new()
            .post(format!("{}/v1/oauth2/token?a=1", server.base_url()))
            .form(&[("k", "v")])
            .send()
            .await
            .expect("send");
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers().get("x-extra").unwrap(), "sim");
        assert_eq!(response.text().await.unwrap(), r#"{"ok":true}"#);

        let requests = server.requests();
        assert_eq!(requests.len(), 1);
        let request = &requests[0];
        assert_eq!(request.method, "POST");
        assert_eq!(request.path, "/v1/oauth2/token?a=1");
        assert_eq!(
            request.header("content-type"),
            Some("application/x-www-form-urlencoded")
        );
        assert!(
            request.body_text().contains("k=v"),
            "{}",
            request.body_text()
        );
    }

    #[tokio::test]
    async fn debug_hides_bodies_header_values_and_query() {
        let server = TestServer::start().await;
        server.on(
            "POST",
            "/segredo",
            ScriptedResponse::json(200, r#"{"access_token":"token-fixture"}"#),
        );
        let response = reqwest::Client::new()
            .post(format!("{}/segredo?code=abc123", server.base_url()))
            .header("authorization", "Bearer token-fixture")
            .body("code_verifier=verifier-fixture")
            .send()
            .await
            .expect("send");
        assert_eq!(response.status(), 200);

        let requests = server.requests();
        assert_eq!(requests.len(), 1);
        let debug = format!("{:?}", requests[0]);
        assert!(!debug.contains("token-fixture"), "{debug}");
        assert!(!debug.contains("verifier-fixture"), "{debug}");
        assert!(!debug.contains("abc123"), "{debug}");
        assert!(debug.contains("POST"), "{debug}");
        assert!(debug.contains("/segredo"), "{debug}");
        assert!(debug.contains("body_len"), "{debug}");

        let scripted = ScriptedResponse::json(200, r#"{"access_token":"token-fixture"}"#)
            .with_header("x-token", "token-fixture");
        let debug = format!("{scripted:?}");
        assert!(!debug.contains("token-fixture"), "{debug}");
        assert!(debug.contains("200"), "{debug}");
        assert!(debug.contains("body_len"), "{debug}");
    }

    #[tokio::test]
    async fn handles_ten_parallel_requests() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/ping",
            ScriptedResponse::json(200, "pong").with_delay(Duration::from_millis(50)),
        );
        let client = reqwest::Client::new();
        let base = server.base_url();
        let mut handles = Vec::new();
        for _ in 0..10 {
            let client = client.clone();
            let base = base.clone();
            handles.push(tokio::spawn(async move {
                client
                    .get(format!("{base}/ping"))
                    .send()
                    .await
                    .expect("send")
                    .text()
                    .await
                    .expect("body")
            }));
        }
        for handle in handles {
            assert_eq!(handle.await.unwrap(), "pong");
        }
        assert_eq!(server.requests_to("GET", "/ping").len(), 10);
    }

    #[tokio::test]
    async fn a_script_repeats_its_last_response_and_unknown_paths_get_404() {
        let server = TestServer::start().await;
        server.on("POST", "/token", ScriptedResponse::json(400, "a"));
        server.on("POST", "/token", ScriptedResponse::json(200, "b"));
        let client = reqwest::Client::new();
        let url = format!("{}/token", server.base_url());
        assert_eq!(client.post(&url).send().await.unwrap().status(), 400);
        assert_eq!(
            client
                .post(&url)
                .send()
                .await
                .unwrap()
                .text()
                .await
                .unwrap(),
            "b"
        );
        assert_eq!(
            client
                .post(&url)
                .send()
                .await
                .unwrap()
                .text()
                .await
                .unwrap(),
            "b"
        );
        assert_eq!(server.requests_to("POST", "/token").len(), 3);
        assert_eq!(
            client
                .get(format!("{}/nao-existe", server.base_url()))
                .send()
                .await
                .unwrap()
                .status(),
            404
        );
    }

    #[tokio::test]
    async fn range_routes_serve_200_206_and_416() {
        let server = TestServer::start().await;
        let body: Vec<u8> = (0..1024u32).map(|value| (value % 251) as u8).collect();
        server.on_range("GET", "/audio", body.clone());
        let client = reqwest::Client::new();
        let base = server.base_url();

        let response = client
            .get(format!("{base}/audio"))
            .send()
            .await
            .expect("send");
        assert_eq!(response.status(), 200);
        assert_eq!(response.bytes().await.expect("body"), body);

        let response = client
            .get(format!("{base}/audio"))
            .header("Range", "bytes=100-")
            .send()
            .await
            .expect("send");
        assert_eq!(response.status(), 206);
        assert_eq!(
            response
                .headers()
                .get("content-range")
                .expect("content-range"),
            &"bytes 100-1023/1024".to_string()
        );
        assert_eq!(
            response.bytes().await.expect("body"),
            &body[100..],
            "fatia a partir de N"
        );

        let response = client
            .get(format!("{base}/audio"))
            .header("Range", "bytes=9999-")
            .send()
            .await
            .expect("send");
        assert_eq!(response.status(), 416);

        let requests = server.requests_to("GET", "/audio");
        assert_eq!(requests.len(), 3);
        assert_eq!(requests[1].header("range"), Some("bytes=100-"));
    }

    #[tokio::test]
    async fn the_delay_happens_before_the_response() {
        let server = TestServer::start().await;
        server.on(
            "GET",
            "/lento",
            ScriptedResponse::json(200, "{}").with_delay(Duration::from_millis(120)),
        );
        let start = std::time::Instant::now();
        let response = reqwest::Client::new()
            .get(format!("{}/lento", server.base_url()))
            .send()
            .await
            .expect("send");
        assert_eq!(response.status(), 200);
        assert!(
            start.elapsed() >= Duration::from_millis(100),
            "{:?}",
            start.elapsed()
        );
    }
}
