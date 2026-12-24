//! Play report: diz ao TIDAL o que tocou aqui, como os apps próprios dele
//! fazem: eventos `playback_session` v2
//! (grupo `play_log`) POSTados ao coletor `ec.tidal.com/api/event-batch` em
//! lotes SQS `SendMessageBatch` de até 10 entradas, com fila em disco
//! (`play-reports.json`, por conta) e o registro local sempre — toda listen
//! terminada vai para a tabela `listens` da biblioteca da conta (a fila de
//! envio só leva o que o ajuste liga); o `listens.jsonl` de antes só recebe
//! listens enquanto não há biblioteca aberta, e é importado na próxima
//! abertura.
//!
//! Arquitetura (decisão documentada): [`PlayReporter`] é um struct plano,
//! NÃO uma entidade GPUI — a entidade [`crate::player::Player`], que já
//! vê os eventos do motor (`Started`/`Paused`/`Resumed`/`Stopped`/
//! `Finished`) e já amostra a posição a cada 250 ms, alimenta o
//! [`ListenTracker`] com [`Report`]s; o resto (fila em disco, flush a cada
//! 30 s e no quit, backoff) roda numa tarefa do runtime tokio estático, e a
//! UI nunca espera por isso.
//!
//! Regras: PLAYBACK_START ao começar/retomar o som,
//! PLAYBACK_STOP ao pausar/parar, stop+start ao redor de cada seek (salto
//! de mais de 3 s), `listened_ms` soma só os trechos ouvidos; stream conta com
//! ≥ 30 s ou metade de uma faixa curta; `completed` com a folga do
//! crossfade (`clamp(dur/10, 1,5 s, 13 s)`); fila em disco com backoff por
//! evento de 30 s dobrando até 6 h (≤ 16 tentativas, ≤ 14 dias, ≤ 2000
//! eventos); lote com falha de rede segura tudo (30 s → 30 min); eventos
//! por conta, enviados só com o token dela; ajuste OFF descarta a fila não
//! enviada; vídeos nunca são reportados (o engine nem tem vídeo — a
//! trava é o próprio tipo, e o guarda `is_video_uri` cobre a URI); o token
//! nunca sai em log (vai dentro do atributo `Headers` de cada entrada, e o
//! transporte do crate `tidal` monta o form dentro do laço do token).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tidalgpui_lastfm::{
    LastFmClient, LastFmSessionData, PendingScrobble, TrackMeta as LastFmTrackMeta,
};
use tidalgpui_library::{LibraryHandle, ListenSource, NewListen};
use tidalgpui_model::AudioQuality;
use tidalgpui_tidal::api::TidalApi;

/// Arquivo da fila de eventos não enviados, no dir de state (por conta:
/// cada evento carrega o `user_id` e só sai com o token dessa conta).
pub const QUEUE_FILE: &str = "play-reports.json";
/// Arquivo do log local de listens (sempre, toda listen completa).
pub const LISTENS_FILE: &str = "listens.jsonl";
/// O resto aposentado do log antigo (`<LISTENS_FILE>.imported`): a primeira
/// conta que o importou o renomeou para esse nome; depois disso um
/// `listens.jsonl` novo só pode ser resto de outra conta escrito sem
/// biblioteca aberta, e ninguém mais o importa.
pub const LISTENS_RETIRED_FILE: &str = "listens.jsonl.imported";
/// Arquivo da fila de scrobbles do last.fm, no dir de state (o mesmo
/// nome que `tidalgpui_lastfm::queue_path` monta a partir dos
/// `AppDirs`; aqui o reporter só conhece o dir de state).
pub const LASTFM_QUEUE_FILE: &str = "lastfm_queue.json";

/// A cada quanto a fila é enviada, como o SDK web do TIDAL.
pub const FLUSH_EVERY: Duration = Duration::from_secs(30);
/// Lotes enviados por flush no máximo.
const BATCHES_PER_FLUSH: usize = 5;
/// A espera do último flush no quit.
const SHUTDOWN_FLUSH: Duration = Duration::from_secs(4);
/// Primeiro backoff de um lote com falha de rede; dobra a cada falha.
const FIRST_NETWORK_BACKOFF_MS: i64 = 30_000;
/// Teto do backoff de lote (30 min).
const MAX_NETWORK_BACKOFF_MS: i64 = 30 * 60 * 1000;

/// Um salto de posição maior que isso sem comando de seek é um seek (o
/// motor reinicia a faixa sem avisar).
const SEEK_JUMP_MS: u32 = 3_000;

/// Unix ms agora.
fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_millis() as i64)
        .unwrap_or(0)
}

/// Um UUID v4 (o `playbackSessionId`).
pub fn uuid_v4() -> String {
    use rand::RngCore;
    let mut bytes = [0u8; 16];
    rand::rng().fill_bytes(&mut bytes);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

/// A faixa é um vídeo? O engine não tem vídeo (a trava é o tipo), mas a
/// URI diz — e vídeo nunca vai para o coletor.
pub fn is_video_uri(uri: &str) -> bool {
    uri.starts_with("tidal:video:")
}

/// Um play conta como stream com `listened_ms` de uma faixa de
/// `duration_ms`: ≥ 30 s, ou ≥ metade de uma faixa mais curta (regra do
/// TIDAL; mora na biblioteca, que a usa para o histórico).
pub fn is_stream(listened_ms: u64, duration_ms: u32) -> bool {
    tidalgpui_library::is_stream(listened_ms, duration_ms)
}

/// Tocou até o fim (com a folga do crossfade: até 12 s antes do fim o
/// próximo já começou): `clamp(dur/10, 1,5 s, 13 s)`.
fn completes(end_ms: u32, duration_ms: u32) -> bool {
    if duration_ms == 0 {
        return false;
    }
    let slack = (duration_ms / 10).clamp(1_500, 13_000);
    end_ms.saturating_add(slack) >= duration_ms
}

// ---------------------------------------------------------------- listen --

/// O que o motor está fazendo — o retrato que a entidade Player alimenta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Playback {
    Stopped,
    Loading,
    Playing,
    Paused,
}

/// O que a biblioteca guarda da faixa além do id (o histórico mostra nomes):
/// vazio quando o motor só conhece o id.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ListenMeta {
    pub title: String,
    /// `(id, nome)`; o id é vazio quando desconhecido.
    pub artists: Vec<(String, String)>,
    pub album_id: String,
    pub album_title: String,
}

/// A faixa de um [`Report`]: o leve que o play report precisa.
#[derive(Clone, Debug, PartialEq)]
pub struct ReportTrack {
    pub id: u64,
    /// URI completa (`tidal:track:<id>`; vídeo seria `tidal:video:`).
    pub uri: String,
    pub duration_ms: u32,
    pub quality: Option<AudioQuality>,
    pub meta: ListenMeta,
}

/// Um retrato do que o motor está fazendo, visto em `now_ms`.
pub struct Report {
    /// Sequência da faixa (cada `Started`/load novo é outra sessão).
    pub sequence: u64,
    pub track: Option<ReportTrack>,
    pub playback: Playback,
    /// Posição ouvida nesse instante, ms.
    pub position_ms: u32,
    /// Sequência de seeks (cada seek é +1).
    pub seek_sequence: u64,
    /// O contexto de onde a faixa toca (`QueueView.context_uri`; vazio =
    /// desconhecido).
    pub context_uri: String,
}

/// Uma ação do evento: PLAYBACK_START/PLAYBACK_STOP.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActionType {
    #[serde(rename = "PLAYBACK_START")]
    Start,
    #[serde(rename = "PLAYBACK_STOP")]
    Stop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Action {
    pub kind: ActionType,
    pub position_ms: u32,
    /// Unix ms.
    pub timestamp_ms: i64,
}

/// Uma listen terminada de uma faixa.
#[derive(Clone, Debug, PartialEq)]
pub struct Listen {
    /// O `playbackSessionId`.
    pub session_id: String,
    pub track: ReportTrack,
    pub context_uri: String,
    pub quality: Option<AudioQuality>,
    pub actions: Vec<Action>,
    /// Só os trechos ouvidos (pausa e seek não contam).
    pub listened_ms: u64,
    /// Tocou até (perto do) fim, em vez de pulada/parada.
    pub completed: bool,
}

impl Listen {
    pub fn start_ms(&self) -> i64 {
        self.actions.first().map_or(0, |a| a.timestamp_ms)
    }
    pub fn end_ms(&self) -> i64 {
        self.actions.last().map_or(0, |a| a.timestamp_ms)
    }
    pub fn start_position_ms(&self) -> u32 {
        self.actions.first().map_or(0, |a| a.position_ms)
    }
    pub fn end_position_ms(&self) -> u32 {
        self.actions.last().map_or(0, |a| a.position_ms)
    }
    pub fn is_stream(&self) -> bool {
        is_stream(self.listened_ms, self.track.duration_ms)
    }
}

/// A sessão em curso de uma faixa.
struct Session {
    sequence: u64,
    seek_sequence: u64,
    session_id: String,
    track: ReportTrack,
    context_uri: String,
    quality: Option<AudioQuality>,
    actions: Vec<Action>,
    playing: bool,
    position_ms: u32,
    observed_ms: i64,
    segment_start_ms: u32,
    listened_ms: u64,
}

impl Session {
    /// Onde a música está agora, a partir do último retrato.
    fn position_at(&self, now_ms: i64) -> u32 {
        if !self.playing {
            return self.position_ms;
        }
        let elapsed = u32::try_from((now_ms - self.observed_ms).max(0)).unwrap_or(u32::MAX);
        let position = self.position_ms.saturating_add(elapsed);
        match self.track.duration_ms {
            0 => position,
            duration => position.min(duration),
        }
    }

    fn start(&mut self, position_ms: u32, now_ms: i64) {
        self.actions.push(Action {
            kind: ActionType::Start,
            position_ms,
            timestamp_ms: now_ms,
        });
        self.segment_start_ms = position_ms;
        self.playing = true;
    }

    fn stop(&mut self, position_ms: u32, now_ms: i64) {
        self.actions.push(Action {
            kind: ActionType::Stop,
            position_ms,
            timestamp_ms: now_ms,
        });
        self.listened_ms += u64::from(position_ms.saturating_sub(self.segment_start_ms));
        self.playing = false;
    }

    fn finish(mut self, now_ms: i64) -> Option<Listen> {
        if self.playing {
            let position = self.position_at(now_ms);
            self.stop(position, now_ms);
        }
        if self.actions.is_empty() {
            return None;
        }
        let end = self.actions.last().map_or(0, |a| a.position_ms);
        Some(Listen {
            completed: completes(end, self.track.duration_ms),
            session_id: self.session_id,
            track: self.track,
            context_uri: self.context_uri,
            quality: self.quality,
            actions: self.actions,
            listened_ms: self.listened_ms,
        })
    }
}

/// Corta os retratos do motor em listens, uma por faixa tocada.
#[derive(Default)]
pub struct ListenTracker {
    current: Option<Session>,
}

impl ListenTracker {
    /// Consome um retrato visto em `now_ms`; devolve a listen terminada,
    /// se alguma.
    pub fn observe(&mut self, report: &Report, now_ms: i64) -> Option<Listen> {
        let active = report.track.is_some() && report.playback != Playback::Stopped;
        let same = self
            .current
            .as_ref()
            .is_some_and(|s| active && s.sequence == report.sequence);
        let finished = if same {
            None
        } else {
            self.current.take().and_then(|s| s.finish(now_ms))
        };
        if !active {
            return finished;
        }
        let position = report.position_ms;
        let session = self.current.get_or_insert_with(|| Session {
            sequence: report.sequence,
            seek_sequence: report.seek_sequence,
            session_id: uuid_v4(),
            track: report.track.clone().expect("active tem faixa"),
            context_uri: report.context_uri.clone(),
            quality: report.track.as_ref().and_then(|t| t.quality),
            actions: Vec::new(),
            playing: false,
            position_ms: position,
            observed_ms: now_ms,
            segment_start_ms: position,
            listened_ms: 0,
        });
        if let Some(track) = &report.track
            && let Some(quality) = track.quality
        {
            session.quality = Some(quality);
        }
        let playing = report.playback == Playback::Playing;
        let expected = session.position_at(now_ms);
        // Um salto de volta sem comando de seek (reinício) também é seek.
        let seeked = report.seek_sequence != session.seek_sequence
            || (session.playing && playing && position.saturating_add(SEEK_JUMP_MS) < expected);
        if seeked {
            if session.playing {
                session.stop(expected, now_ms);
            }
            if playing {
                session.start(position, now_ms);
            }
        } else if playing && !session.playing {
            session.start(position, now_ms);
        } else if !playing && session.playing {
            session.stop(position.max(session.segment_start_ms), now_ms);
        }
        session.seek_sequence = report.seek_sequence;
        session.position_ms = position;
        session.observed_ms = now_ms;
        finished
    }

    /// Encerra a listen em curso (logout, quit).
    pub fn finish(&mut self, now_ms: i64) -> Option<Listen> {
        self.current.take().and_then(|s| s.finish(now_ms))
    }
}

// ----------------------------------------------------------------- event --

/// O grupo do evento no coletor.
pub const GROUP: &str = "play_log";
/// O nome do evento.
pub const NAME: &str = "playback_session";
/// A versão do payload.
pub const VERSION: u32 = 2;
/// Identidade honesta: o nome do app é o nosso, nunca o de um celular ou
/// dos apps do próprio TIDAL.
pub const APP_NAME: &str = "TidalGPUI";
/// O tipo de dispositivo que somos.
pub const DEVICE_TYPE: &str = "desktop";

/// Os claims de que os eventos precisam, lidos do payload do access token
/// (um token que não é JWT não dá claim nenhuma).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Claims {
    /// `uid`: o usuário.
    pub uid: Option<u64>,
    /// `cid`: o id numérico do client OAuth.
    pub cid: Option<u64>,
    /// `sid`: a sessão.
    pub sid: Option<String>,
}

fn claim_number(value: Option<&Value>) -> Option<u64> {
    match value? {
        Value::Number(number) => number.as_u64(),
        Value::String(text) => text.parse().ok(),
        _ => None,
    }
}

/// Lê os claims do payload JWT do token.
pub fn claims(token: &str) -> Claims {
    use base64::Engine;
    let payload = token
        .split('.')
        .nth(1)
        .and_then(|part| {
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(part.trim_end_matches('='))
                .ok()
        })
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .unwrap_or(Value::Null);
    Claims {
        uid: claim_number(payload.get("uid")),
        cid: claim_number(payload.get("cid")),
        sid: match payload.get("sid") {
            Some(Value::String(text)) => Some(text.clone()),
            Some(Value::Number(number)) => Some(number.to_string()),
            _ => None,
        },
    }
}

/// `(kind, id)` de um URI `tidal:<kind>:<id>` bem formado.
fn uri_parts(uri: &str) -> Option<(&str, &str)> {
    let mut parts = uri.splitn(3, ':');
    let scheme = parts.next()?;
    let kind = parts.next()?;
    let id = parts.next()?;
    (scheme == "tidal" && !kind.is_empty() && !id.is_empty() && !id.contains(':'))
        .then_some((kind, id))
}

/// O `sourceType`/`sourceId` de um URI de contexto (ou vazio).
fn source_of(uri: &str) -> (&'static str, String) {
    // O contexto de play direto do app (`list:1,2,3`) nomeia faixas: a
    // fonte é a faixa, o primeiro id da lista.
    if let Some(rest) = uri.strip_prefix("list:") {
        return ("TRACK", rest.split(',').next().unwrap_or("").to_string());
    }
    match uri_parts(uri) {
        Some(("album", id)) => ("ALBUM", id.to_string()),
        Some(("playlist", id)) => ("PLAYLIST", id.to_string()),
        Some(("mix", id)) => ("MIX", id.to_string()),
        Some(("artist", id)) => ("ARTIST", id.to_string()),
        Some(("track", id)) => ("TRACK", id.to_string()),
        _ => ("", String::new()),
    }
}

/// A semente de uma estação `tidal:station:…` como URI `tidal:…`.
fn station_seed(station: &str) -> Option<String> {
    let rest = station.strip_prefix("tidal:station:")?;
    if rest.is_empty() {
        return None;
    }
    if rest.contains(':') {
        let seed = if rest.starts_with("tidal:") {
            rest.to_string()
        } else {
            format!("tidal:{rest}")
        };
        if uri_parts(&seed).is_some() {
            Some(seed)
        } else {
            None
        }
    } else {
        // Semente só com id (o engine guarda `tidal:station:42`): é faixa.
        Some(format!("tidal:track:{rest}"))
    }
}

/// O `sourceType`/`sourceId` do contexto de onde a faixa tocou — strings
/// vazias quando desconhecido (`null` faria o TIDAL descartar o evento).
///
/// Mapeamento do `context_uri` do engine (`QueueView.context_uri`):
/// - `tidal:album:<id>` → `ALBUM`, `tidal:playlist:<id>` → `PLAYLIST`,
///   `tidal:mix:<id>` → `MIX`, `tidal:artist:<id>` → `ARTIST`,
///   `tidal:track:<id>` → `TRACK` (id = o trecho depois de `tidal:`);
/// - `list:<ids>` (play direto do app, que nomeia faixas) → `TRACK` com o
///   primeiro id da lista;
/// - `tidal:station:<semente>` (rádio/autoplay) → o tipo e o id da SEMENTE
///   (`tidal:station:track:42` → `TRACK`/`42`; semente só com id,
///   `tidal:station:42`, vale como `TRACK`/`42`);
/// - qualquer outra coisa (ou vazio) → `""`/`""`.
pub fn source(context_uri: &str) -> (&'static str, String) {
    if let Some(seed) = station_seed(context_uri) {
        return source_of(&seed);
    }
    source_of(context_uri)
}

fn seconds(ms: u32) -> f64 {
    f64::from(ms) / 1000.0
}

/// O `payload` do evento, na forma v2.
pub fn payload(listen: &Listen) -> Value {
    let track_id = listen.track.id.to_string();
    let (source_type, source_id) = source(&listen.context_uri);
    let actions: Vec<Value> = listen
        .actions
        .iter()
        .map(|action| {
            json!({
                "actionType": action.kind,
                "assetPosition": seconds(action.position_ms),
                "timestamp": action.timestamp_ms,
            })
        })
        .collect();
    json!({
        "playbackSessionId": listen.session_id,
        "productType": "TRACK",
        "requestedProductId": track_id,
        "actualProductId": track_id,
        "actualAssetPresentation": "FULL",
        "actualAudioMode": "STEREO",
        "actualQuality": listen.quality.map_or("", |q| q.as_api()),
        "sourceType": source_type,
        "sourceId": source_id,
        "isPostPaywall": true,
        "startTimestamp": listen.start_ms(),
        "startAssetPosition": seconds(listen.start_position_ms()),
        "endTimestamp": listen.end_ms(),
        "endAssetPosition": seconds(listen.end_position_ms()),
        "actions": actions,
    })
}

/// O evento enfileirado: tudo menos a identidade, que é lida do token na
/// hora do envio.
pub fn queued_body(listen: &Listen, uuid: &str, ts_ms: i64) -> Value {
    json!({
        "group": GROUP,
        "version": VERSION,
        "ts": ts_ms,
        "uuid": uuid,
        "payload": payload(listen),
        "extras": Value::Null,
    })
}

/// O sistema operacional como `client.platform` e como o cabeçalho
/// `os-name` o nomeia.
pub fn platform() -> (&'static str, &'static str) {
    if cfg!(target_os = "windows") {
        ("windows", "Windows")
    } else if cfg!(target_os = "macos") {
        ("macos", "macOS")
    } else {
        ("linux", "Linux")
    }
}

/// O `MessageBody`: o evento enfileirado + os blocos `user` e `client`.
pub fn message_body(queued: &Value, claims: &Claims) -> String {
    let mut body = queued.clone();
    if let Some(fields) = body.as_object_mut() {
        fields.insert(
            "user".into(),
            json!({
                "id": claims.uid,
                "clientId": claims.cid,
                "sessionId": claims.sid.clone().unwrap_or_default(),
            }),
        );
        fields.insert(
            "client".into(),
            json!({
                "token": claims.cid.map(|cid| cid.to_string()).unwrap_or_default(),
                "deviceType": DEVICE_TYPE,
                "version": env!("CARGO_PKG_VERSION"),
                "platform": platform().0,
            }),
        );
    }
    body.to_string()
}

/// O atributo `Headers` da entrada: carrega o token cru, como os SDKs do
/// TIDAL — monta só para o envio e nunca vai ao log.
pub fn headers_attribute(token: &str, client_id: &str, now_ms: i64) -> String {
    json!({
        "app-name": APP_NAME,
        "app-version": env!("CARGO_PKG_VERSION"),
        "os-name": platform().1,
        "client-id": client_id,
        "consent-category": "NECESSARY",
        "requested-sent-timestamp": now_ms.to_string(),
        "authorization": token,
    })
    .to_string()
}

// ------------------------------------------------------------------- sqs --

/// O máximo de eventos num lote.
pub const MAX_BATCH: usize = 10;

/// Uma entrada pronta para o form.
pub struct Entry<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub body: String,
    pub headers: String,
}

/// Os campos do form para `entries` (no máximo [`MAX_BATCH`]; o resto fica
/// de fora). Os ids precisam ser distintos.
pub fn encode(entries: &[Entry<'_>]) -> Vec<(String, String)> {
    let mut form = Vec::with_capacity(entries.len().min(MAX_BATCH) * 9);
    for (index, entry) in entries.iter().take(MAX_BATCH).enumerate() {
        let prefix = format!("SendMessageBatchRequestEntry.{}", index + 1);
        let mut field = |key: &str, value: &str| {
            form.push((format!("{prefix}.{key}"), value.to_string()));
        };
        field("Id", entry.id);
        field("MessageBody", &entry.body);
        field("MessageAttribute.1.Name", "Name");
        field("MessageAttribute.1.Value.StringValue", entry.name);
        field("MessageAttribute.1.Value.DataType", "String");
        field("MessageAttribute.2.Name", "Headers");
        field("MessageAttribute.2.Value.StringValue", &entry.headers);
        field("MessageAttribute.2.Value.DataType", "String");
    }
    form
}

/// O que virou de cada evento de um lote.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// Aceito: sai da fila.
    pub accepted: Vec<String>,
    /// Malformado (`SenderFault=true`): descartado — reenviar não adianta.
    pub rejected: Vec<String>,
    /// Falhou do lado do coletor: fica e tenta de novo.
    pub retry: Vec<String>,
}

/// Por que um lote inteiro falhou.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// Reenviar depois pode dar certo (5xx, 401/403, desconhecido).
    Retry(String),
    /// O lote em si é malformado; descartar é o único caminho.
    Reject(String),
}

/// Nome da tag sem o prefixo de namespace.
fn local_name(name: &[u8]) -> &str {
    let bytes = match name.iter().rposition(|&b| b == b':') {
        Some(at) => &name[at + 1..],
        None => name,
    };
    std::str::from_utf8(bytes).unwrap_or("")
}

/// O `<Code>` de um `<Error>` do XML de erro SQS, se houver.
fn xml_error_code(body: &str) -> String {
    use quick_xml::Reader;
    use quick_xml::events::Event;
    let mut reader = Reader::from_str(body);
    let mut last_tag = String::new();
    let mut code = String::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) => last_tag = local_name(element.name().as_ref()).to_string(),
            Ok(Event::Text(text)) => {
                if last_tag == "Code" {
                    code = text.decode().unwrap_or_default().trim().to_string();
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }
    code
}

/// Julga a resposta do coletor para um lote de `ids`.
pub fn judge(status: u16, body: &str, ids: &[String]) -> Result<Outcome, Failure> {
    use quick_xml::Reader;
    use quick_xml::events::Event;
    if !(200..300).contains(&status) {
        let code = xml_error_code(body);
        let reason = format!("HTTP {status} {code}").trim().to_string();
        let malformed = [
            "BatchEntryIdsNotDistinct",
            "InvalidBatchEntryId",
            "TooManyEntriesInBatchRequest",
            "EmptyBatchRequest",
            "BatchRequestTooLong",
        ]
        .iter()
        .any(|marker| code.contains(marker));
        return Err(if malformed || (status == 400 && !code.is_empty()) {
            Failure::Reject(reason)
        } else {
            Failure::Retry(reason)
        });
    }
    let mut outcome = Outcome::default();
    let mut reader = Reader::from_str(body);
    // (aceito?, id, SenderFault) da entrada sendo lida.
    let mut entry: Option<(bool, String, Option<String>)> = None;
    let mut last_tag = String::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) => {
                let name = local_name(element.name().as_ref()).to_string();
                match name.as_str() {
                    "SendMessageBatchResultEntry" => entry = Some((true, String::new(), None)),
                    "BatchResultErrorEntry" => entry = Some((false, String::new(), None)),
                    _ => {}
                }
                last_tag = name;
            }
            Ok(Event::Text(text)) => {
                let text = text.decode().unwrap_or_default();
                let trimmed = text.trim();
                if let Some((_, id, fault)) = &mut entry {
                    match last_tag.as_str() {
                        "Id" => *id = trimmed.to_string(),
                        "SenderFault" => *fault = Some(trimmed.to_string()),
                        _ => {}
                    }
                }
            }
            Ok(Event::End(element)) => {
                let qname = element.name();
                let name = local_name(qname.as_ref());
                if (name == "SendMessageBatchResultEntry" || name == "BatchResultErrorEntry")
                    && let Some((accepted, id, fault)) = entry.take()
                {
                    if accepted {
                        outcome.accepted.push(id);
                    } else if fault.as_deref() == Some("true") {
                        outcome.rejected.push(id);
                    } else {
                        outcome.retry.push(id);
                    }
                }
                last_tag.clear();
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }
    let mentioned = |id: &String| {
        outcome.accepted.contains(id) || outcome.rejected.contains(id) || outcome.retry.contains(id)
    };
    // Um 200 que não nomeia entrada nenhuma vale como tudo aceito:
    // reenviar o mesmo play contaria em dobro.
    let unmentioned: Vec<String> = ids.iter().filter(|id| !mentioned(id)).cloned().collect();
    outcome.accepted.extend(unmentioned);
    outcome.accepted.retain(|id| ids.contains(id));
    outcome.rejected.retain(|id| ids.contains(id));
    outcome.retry.retain(|id| ids.contains(id));
    Ok(outcome)
}

// ----------------------------------------------------------------- queue --

const QUEUE_VERSION: u32 = 1;
/// O máximo de eventos guardados; os mais velhos saem primeiro.
pub const MAX_EVENTS: usize = 2_000;
/// Eventos mais velhos que isso são descartados sem enviar.
pub const MAX_AGE_MS: i64 = 14 * 24 * 60 * 60 * 1000;
/// Tentativas de envio antes de descartar um evento.
pub const MAX_ATTEMPTS: u32 = 16;
/// Primeiro backoff por evento; dobra a cada tentativa.
const FIRST_BACKOFF_MS: i64 = 30_000;
/// Teto do backoff por evento (6 h).
pub const MAX_BACKOFF_MS: i64 = 6 * 60 * 60 * 1000;

/// Um evento esperando envio.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pending {
    /// O id da entrada SQS, que também é o `uuid` do evento.
    pub id: String,
    /// O nome do evento, `playback_session`.
    pub name: String,
    /// A conta em que foi tocado; sai só com o token dessa conta.
    pub user_id: u64,
    pub created_ms: i64,
    #[serde(default)]
    pub attempts: u32,
    /// Não é enviado de novo antes disso (Unix ms).
    #[serde(default)]
    pub next_ms: i64,
    /// O evento sem os blocos de identidade; ver [`queued_body`].
    pub body: Value,
}

/// Backoff de um evento com `attempts` falhas: 30 s dobrando até 6 h.
pub fn backoff_ms(attempts: u32) -> i64 {
    FIRST_BACKOFF_MS
        .saturating_mul(1i64 << attempts.saturating_sub(1).min(20))
        .min(MAX_BACKOFF_MS)
}

#[derive(Serialize, Deserialize)]
struct QueueFile {
    version: u32,
    events: Vec<Pending>,
}

/// A fila em disco: um play feito offline ou pouco antes de fechar ainda
/// chega ao TIDAL depois. Gravada atomicamente; arquivo ilegível começa
/// vazia.
#[derive(Default)]
pub struct EventQueue {
    path: Option<PathBuf>,
    events: Vec<Pending>,
    dirty: bool,
}

impl EventQueue {
    /// A fila em `path`, ou vazia.
    pub fn load(path: &Path) -> Self {
        let events = std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<QueueFile>(&text).ok())
            .filter(|file| file.version == QUEUE_VERSION)
            .map(|file| file.events)
            .unwrap_or_default();
        Self {
            path: Some(path.to_path_buf()),
            events,
            dirty: false,
        }
    }

    // `len`/`is_empty`/`events` servem aos testes e ao diagnóstico; fora
    // deles a fila é tocada só pelos métodos de envio.
    #[allow(dead_code)] // só os testes e o diagnóstico usam
    pub fn len(&self) -> usize {
        self.events.len()
    }

    #[allow(dead_code)] // só os testes e o diagnóstico usam
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    #[allow(dead_code)] // só os testes e o diagnóstico usam
    pub fn events(&self) -> &[Pending] {
        &self.events
    }

    pub fn push(&mut self, event: Pending) {
        if self.events.iter().any(|queued| queued.id == event.id) {
            return;
        }
        self.events.push(event);
        if self.events.len() > MAX_EVENTS {
            let excess = self.events.len() - MAX_EVENTS;
            self.events.drain(..excess);
        }
        self.dirty = true;
    }

    /// Descarta os eventos velhos demais ou tentados demais.
    pub fn prune(&mut self, now_ms: i64) {
        let before = self.events.len();
        self.events.retain(|event| {
            now_ms - event.created_ms <= MAX_AGE_MS && event.attempts < MAX_ATTEMPTS
        });
        if self.events.len() != before {
            log::info!(
                "{} play reports descartados (velhos ou recusados) sem enviar",
                before - self.events.len()
            );
            self.dirty = true;
        }
    }

    /// Até `limit` eventos de `user_id` devidos, os mais velhos primeiro.
    pub fn due(&self, user_id: u64, now_ms: i64, limit: usize) -> Vec<Pending> {
        self.events
            .iter()
            .filter(|event| event.user_id == user_id && event.next_ms <= now_ms)
            .take(limit)
            .cloned()
            .collect()
    }

    /// Remove eventos: aceitos, ou recusados de vez.
    pub fn remove(&mut self, ids: &[String]) {
        let before = self.events.len();
        self.events.retain(|event| !ids.contains(&event.id));
        self.dirty |= self.events.len() != before;
    }

    /// Segura os eventos até `until_ms` sem contar tentativa: falha de
    /// rede não gasta as tentativas do evento (senão um offline longo os
    /// descartaria), mas o backoff do lote persiste em disco e vale depois
    /// de reabrir.
    pub fn hold(&mut self, ids: &[String], until_ms: i64) {
        for event in &mut self.events {
            if ids.contains(&event.id) && event.next_ms < until_ms {
                event.next_ms = until_ms;
                self.dirty = true;
            }
        }
    }

    /// Conta uma falha de envio e segura os eventos.
    pub fn failed(&mut self, ids: &[String], now_ms: i64) {
        for event in &mut self.events {
            if ids.contains(&event.id) {
                event.attempts += 1;
                event.next_ms = now_ms + backoff_ms(event.attempts);
                self.dirty = true;
            }
        }
    }

    /// Esvazia a fila (ajuste desligado descarta o que não foi enviado).
    pub fn clear(&mut self) {
        if !self.events.is_empty() {
            self.events.clear();
            self.dirty = true;
        }
    }

    /// Grava se mudou; o arquivo some quando a fila esvazia.
    pub fn save(&mut self) {
        let Some(path) = &self.path else {
            return;
        };
        if !self.dirty {
            return;
        }
        let result = if self.events.is_empty() {
            match std::fs::remove_file(path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            }
        } else {
            let file = QueueFile {
                version: QUEUE_VERSION,
                events: self.events.clone(),
            };
            serde_json::to_string(&file)
                .map_err(std::io::Error::other)
                .and_then(|text| desktop_platform::fs::write_atomic(path, text.as_bytes()))
        };
        match result {
            Ok(()) => self.dirty = false,
            Err(error) => log::warn!("não foi possível gravar a fila de play reports: {error}"),
        }
    }
}

/// O log local de listens (`listens.jsonl`): toda listen completa, sempre,
/// com ou sem o ajuste ligado.
struct ListenLog {
    path: PathBuf,
}

impl Listen {
    /// A listen como a biblioteca a guarda.
    fn to_new_listen(&self) -> NewListen {
        NewListen {
            track_id: self.track.id.to_string(),
            title: self.track.meta.title.clone(),
            artists: self.track.meta.artists.clone(),
            album_id: self.track.meta.album_id.clone(),
            album_title: self.track.meta.album_title.clone(),
            quality: self.quality.map(|q| q.as_api().to_owned()),
            duration_ms: self.track.duration_ms,
            listened_ms: self.listened_ms,
            completed: self.completed,
            started_ms: self.start_ms(),
            ended_ms: self.end_ms(),
            source: ListenSource::Local,
            context: self.context_uri.clone(),
        }
    }
}

/// Uma listen no arquivo local (campos curtos, uma linha por listen).
#[derive(Clone, Debug, Serialize, Deserialize)]
struct ListenRecord {
    #[serde(rename = "t")]
    start_ms: i64,
    #[serde(rename = "l")]
    listened_ms: u64,
    #[serde(rename = "d")]
    duration_ms: u32,
    #[serde(rename = "c")]
    completed: bool,
    #[serde(rename = "s")]
    streamed: bool,
    #[serde(rename = "tr")]
    track_id: String,
    #[serde(rename = "cx", default, skip_serializing_if = "String::is_empty")]
    context_uri: String,
}

impl From<&Listen> for ListenRecord {
    fn from(listen: &Listen) -> Self {
        Self {
            start_ms: listen.start_ms(),
            listened_ms: listen.listened_ms,
            duration_ms: listen.track.duration_ms,
            completed: listen.completed,
            streamed: listen.is_stream(),
            track_id: listen.track.id.to_string(),
            context_uri: listen.context_uri.clone(),
        }
    }
}

impl ListenLog {
    fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// O log antigo já se aposentou (`<log>.imported` existe)?
    fn retired(&self) -> bool {
        self.path
            .parent()
            .is_some_and(|dir| dir.join(LISTENS_RETIRED_FILE).exists())
    }

    fn append(&mut self, record: &ListenRecord) -> std::io::Result<()> {
        use std::io::Write;
        let mut line = serde_json::to_string(record).map_err(std::io::Error::other)?;
        line.push('\n');
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        file.write_all(line.as_bytes())
    }

    /// Lê o arquivo inteiro (testes e diagnóstico).
    #[cfg(test)]
    fn read(&self) -> Vec<ListenRecord> {
        std::fs::read_to_string(&self.path)
            .ok()
            .map(|text| {
                text.lines()
                    .filter_map(|line| serde_json::from_str(line).ok())
                    .collect()
            })
            .unwrap_or_default()
    }
}

// --------------------------------------------------------------- reporter --

/// A conta last.fm do reporter: cliente (chave + segredo do cofre) e a
/// sessão logada. Sem ele, o scrobble não sai nem enfileira.
#[derive(Clone)]
pub struct LastFmConfig {
    pub client: LastFmClient,
    pub session: LastFmSessionData,
}

impl LastFmConfig {
    /// Monta a conta a partir do cliente e da sessão.
    pub fn new(client: LastFmClient, session: LastFmSessionData) -> Self {
        Self { client, session }
    }
}

/// Os metadados last.fm de uma listen terminada: artista e título são
/// obrigatórios para valer (a guarda é do chamador).
fn lastfm_meta(listen: &Listen) -> LastFmTrackMeta {
    let artist = listen
        .track
        .meta
        .artists
        .iter()
        .map(|(_, name)| name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let album = listen.track.meta.album_title.clone();
    LastFmTrackMeta {
        artist,
        title: listen.track.meta.title.clone(),
        album: (!album.trim().is_empty()).then_some(album),
    }
}

enum Msg {
    Listen(Box<Listen>),
    /// Liga/desliga o envio: o toggle `report_plays` dos Ajustes manda.
    Enabled(bool),
    /// A conta last.fm (cliente + sessão), ou `None` ao desconectar.
    LastFmConfig(Option<LastFmConfig>),
    /// Liga/desliga o scrobble do last.fm (o toggle dos Ajustes manda).
    LastFmEnabled(bool),
    /// A sessão TIDAL está offline (a guarda `!is_offline` do scrobble).
    LastFmOffline(bool),
    /// A faixa começou (`Started`): `updateNowPlaying` no last.fm.
    NowPlaying(Box<LastFmTrackMeta>),
    Account(Option<Arc<TidalApi>>),
    /// A biblioteca da conta: aberta no login, solta no logout.
    Library(Option<LibraryHandle>),
    #[allow(dead_code)] // só os testes usam
    Flush,
    Shutdown(tokio::sync::oneshot::Sender<()>),
    /// Responde quando chega a vez dele: o que veio antes já foi processado.
    #[cfg(test)]
    Ping(tokio::sync::oneshot::Sender<()>),
}

/// O núcleo: fila em disco + log local + envios. A tarefa do runtime dono
/// dele troca as mensagens; os testes chamam os métodos direto com um
/// relógio falso (`now_ms` explícito).
struct Reporter {
    queue: EventQueue,
    /// O log local de antes da biblioteca: só recebe listens enquanto não
    /// há biblioteca aberta (falha ao abrir, ou antes de ela abrir) e o
    /// log antigo ainda não se aposentou.
    log: ListenLog,
    /// A biblioteca da conta da sessão: onde as listens terminadas vão.
    library: Option<LibraryHandle>,
    enabled: bool,
    api: Option<Arc<TidalApi>>,
    /// Depois de falha de rede, nada é enviado antes disso (Unix ms).
    network_hold_until: i64,
    network_failures: u32,
    /// A fila de scrobbles do last.fm em disco (`state/lastfm_queue.json`).
    lastfm_queue: PathBuf,
    /// A conta last.fm (cliente + sessão); `None` = desconectado.
    lastfm: Option<LastFmConfig>,
    /// O scrobble do last.fm está ligado (o ajuste `lastfm_enabled`).
    lastfm_enabled: bool,
    /// A sessão TIDAL está offline: nada sai para o last.fm, tudo fica
    /// na fila e drena na volta.
    lastfm_offline: bool,
    /// Descargas da fila do last.fm que falharam em sequência (backoff).
    lastfm_fails: u32,
    /// Só tenta descarregar a fila do last.fm depois deste carimbo (ms).
    lastfm_retry_at_ms: i64,
}

impl Reporter {
    fn on_listen(&mut self, listen: &Listen, now_ms: i64) {
        match &self.library {
            // Vídeo não é faixa: a biblioteca guarda só faixas.
            Some(_) if is_video_uri(&listen.track.uri) => {}
            Some(library) => library.record_listen_detached(listen.to_new_listen()),
            None => {
                // Log antigo aposentado: não ressuscita. Um `listens.jsonl`
                // novo depois disso é resto de outra conta escrito sem
                // biblioteca aberta; recriá-lo faria a próxima conta
                // importá-lo como seu.
                if !self.log.retired()
                    && let Err(error) = self.log.append(&ListenRecord::from(listen))
                {
                    log::warn!("não foi possível registrar a listen local: {error}");
                }
            }
        }
        // O scrobble do last.fm não depende do play report do TIDAL nem
        // da conta dele: vale pela própria guarda (ligado, conectado,
        // metade/teto ouvidos, título + artista).
        self.enqueue_lastfm(listen);
        // Vídeo fica só no log local: como os apps do TIDAL reportam vídeo
        // não se sabe, e o engine nem toca vídeo hoje (a trava é o tipo).
        if !self.enabled || is_video_uri(&listen.track.uri) {
            return;
        }
        let Some(api) = self.api.clone() else {
            return;
        };
        let id = uuid_v4();
        let body = queued_body(listen, &id, now_ms);
        self.queue.push(Pending {
            id,
            name: NAME.to_string(),
            user_id: api.user_id(),
            created_ms: now_ms,
            attempts: 0,
            next_ms: 0,
            body,
        });
        self.queue.save();
    }

    /// Enfileira o scrobble da listen terminada, se ela valer para o
    /// last.fm: ajuste ligado, conta conectada, não-vídeo, metade da
    /// faixa ou o teto de 4 min ouvidos (`should_scrobble`) e título +
    /// artista não vazios. O carimbo é o início da reprodução.
    fn enqueue_lastfm(&self, listen: &Listen) {
        if !self.lastfm_enabled || self.lastfm.is_none() || is_video_uri(&listen.track.uri) {
            return;
        }
        if !tidalgpui_lastfm::should_scrobble(
            listen.listened_ms / 1000,
            u64::from(listen.track.duration_ms) / 1000,
        ) {
            return;
        }
        let meta = lastfm_meta(listen);
        if !meta.has_metadata() {
            return;
        }
        tidalgpui_lastfm::push_scrobble(
            &self.lastfm_queue,
            PendingScrobble {
                artist: meta.artist,
                title: meta.title,
                album: meta.album,
                timestamp: listen.start_ms() / 1000,
            },
        );
    }

    /// Troca a conta last.fm (login, troca de chave/segredo, logout):
    /// o backoff zera — é uma conta (ou a ausência dela) nova.
    fn set_lastfm_config(&mut self, config: Option<LastFmConfig>) {
        self.lastfm = config;
        self.lastfm_fails = 0;
        self.lastfm_retry_at_ms = 0;
    }

    /// `track.updateNowPlaying` da faixa que começou: só com o ajuste
    /// ligado, conta conectada, online e metadados. Falha só vai ao log
    /// (o erro do crate nunca carrega credencial).
    async fn on_now_playing(&self, meta: &LastFmTrackMeta) {
        if !self.lastfm_enabled || self.lastfm_offline || !meta.has_metadata() {
            return;
        }
        let Some(config) = self.lastfm.clone() else {
            return;
        };
        if let Err(error) = config
            .client
            .update_now_playing(config.session.session_key(), meta)
            .await
        {
            log::debug!("last.fm: updateNowPlaying não enviado ({error})");
        }
    }

    /// Drena a fila do last.fm em lotes de até 50, com backoff
    /// exponencial (60 s dobrando até 1 h) entre descargas com falha.
    /// Desligado, desconectado ou offline, nada sai.
    async fn flush_lastfm(&mut self, now_ms: i64) {
        if !self.lastfm_enabled || self.lastfm_offline || now_ms < self.lastfm_retry_at_ms {
            return;
        }
        let Some(config) = self.lastfm.clone() else {
            return;
        };
        loop {
            let batch = tidalgpui_lastfm::take_batch(&self.lastfm_queue);
            if batch.is_empty() {
                self.lastfm_fails = 0;
                return;
            }
            let sent = batch.len();
            match config
                .client
                .scrobble_batch(config.session.session_key(), &batch)
                .await
            {
                Ok(()) => {
                    tidalgpui_lastfm::ack_batch(&self.lastfm_queue, sent);
                    self.lastfm_fails = 0;
                }
                Err(error) => {
                    let wait = tidalgpui_lastfm::retry_delay_secs(self.lastfm_fails);
                    self.lastfm_fails = self.lastfm_fails.saturating_add(1);
                    self.lastfm_retry_at_ms = now_ms + (wait * 1000) as i64;
                    log::debug!(
                        "last.fm: scrobbles não enviados ({error}); próxima tentativa em {wait} s"
                    );
                    return;
                }
            }
        }
    }

    /// Liga/desliga o envio; desligar descarta a fila não enviada.
    fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.queue.clear();
            self.queue.save();
        }
    }

    async fn flush(&mut self, now_ms: i64) {
        self.queue.prune(now_ms);
        // A fila do last.fm drena junto (a própria guarda decide).
        self.flush_lastfm(now_ms).await;
        if !self.enabled || now_ms < self.network_hold_until {
            self.queue.save();
            return;
        }
        let Some(api) = self.api.clone() else {
            self.queue.save();
            return;
        };
        for _ in 0..BATCHES_PER_FLUSH {
            let batch = self.queue.due(api.user_id(), now_ms, MAX_BATCH);
            if batch.is_empty() || !self.send(&api, &batch, now_ms).await {
                break;
            }
        }
        self.queue.save();
    }

    /// Envia um lote; `false` para este flush.
    async fn send(&mut self, api: &Arc<TidalApi>, batch: &[Pending], now_ms: i64) -> bool {
        let ids: Vec<String> = batch.iter().map(|event| event.id.clone()).collect();
        let client_id = api.client_id();
        // O form (com o token dentro do atributo Headers de cada entrada) é
        // montado só aqui, dentro do laço do token no transporte.
        let reply = api
            .post_event_batch(|token| {
                let claims = claims(token);
                let entries: Vec<Entry<'_>> = batch
                    .iter()
                    .map(|pending| Entry {
                        id: &pending.id,
                        name: &pending.name,
                        body: message_body(&pending.body, &claims),
                        headers: headers_attribute(token, &client_id, now_ms),
                    })
                    .collect();
                encode(&entries)
            })
            .await;
        let reply = match reply {
            Ok(reply) => reply,
            Err(error) => {
                self.network_failures += 1;
                let wait = (FIRST_NETWORK_BACKOFF_MS
                    << self.network_failures.saturating_sub(1).min(10))
                .min(MAX_NETWORK_BACKOFF_MS);
                self.network_hold_until = now_ms + wait;
                self.queue.hold(&ids, self.network_hold_until);
                log::debug!(
                    "play reports não enviados ({error}); próxima tentativa em {} s",
                    wait / 1000
                );
                return false;
            }
        };
        self.network_failures = 0;
        match judge(reply.status, &reply.body, &ids) {
            Ok(outcome) => {
                if !outcome.accepted.is_empty() {
                    log::info!("{} plays reportados ao TIDAL", outcome.accepted.len());
                }
                if !outcome.rejected.is_empty() {
                    log::warn!(
                        "o TIDAL recusou {} play reports como malformados; descartados",
                        outcome.rejected.len()
                    );
                }
                self.queue.remove(&outcome.accepted);
                self.queue.remove(&outcome.rejected);
                self.queue.failed(&outcome.retry, now_ms);
                outcome.retry.is_empty()
            }
            Err(Failure::Reject(reason)) => {
                log::warn!("o TIDAL recusou um lote de play reports ({reason}); descartado");
                self.queue.remove(&ids);
                true
            }
            Err(Failure::Retry(reason)) => {
                log::debug!("play reports ainda não aceitos ({reason}); nova tentativa depois");
                self.queue.failed(&ids, now_ms);
                false
            }
        }
    }
}

/// A alça do play report: o tracker vive num `Mutex` (chamado leve, da
/// thread da UI) e a fila/envio rodam na tarefa do runtime.
#[derive(Clone)]
pub struct PlayReporter {
    tracker: Arc<Mutex<ListenTracker>>,
    sender: tokio::sync::mpsc::UnboundedSender<Msg>,
}

impl PlayReporter {
    /// Sobe o reporter no dir de state dado, com a fila que já houver lá.
    /// `enabled` desligado de cara descarta o que esperava envio.
    pub fn spawn(state_dir: PathBuf, enabled: bool, api: Option<Arc<TidalApi>>) -> Self {
        let mut queue = EventQueue::load(&state_dir.join(QUEUE_FILE));
        if !enabled {
            queue.clear();
            queue.save();
        }
        let log = ListenLog::new(state_dir.join(LISTENS_FILE));
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        let lastfm_queue = state_dir.join(LASTFM_QUEUE_FILE);
        let mut core = Reporter {
            queue,
            log,
            library: None,
            enabled,
            api,
            network_hold_until: 0,
            network_failures: 0,
            lastfm_queue,
            lastfm: None,
            lastfm_enabled: false,
            lastfm_offline: false,
            lastfm_fails: 0,
            lastfm_retry_at_ms: 0,
        };
        crate::runtime::spawn(async move {
            let mut tick = tokio::time::interval(FLUSH_EVERY);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            // O primeiro tique é imediato: o que sobrou da execução anterior
            // sai ANTES das mensagens. Dentro do `select!` a ordem era
            // sorteada, e uma listen recém-enfileirada podia sair na hora.
            tick.tick().await;
            core.flush(now_ms()).await;
            loop {
                tokio::select! {
                    message = receiver.recv() => match message {
                        None => break,
                        Some(Msg::Listen(listen)) => core.on_listen(&listen, now_ms()),
                        Some(Msg::Enabled(enabled)) => core.set_enabled(enabled),
                        Some(Msg::LastFmConfig(config)) => core.set_lastfm_config(config),
                        Some(Msg::LastFmEnabled(enabled)) => core.lastfm_enabled = enabled,
                        Some(Msg::LastFmOffline(offline)) => core.lastfm_offline = offline,
                        Some(Msg::NowPlaying(meta)) => core.on_now_playing(&meta).await,
                        Some(Msg::Account(api)) => {
                            core.api = api;
                            core.network_hold_until = 0;
                        }
                        Some(Msg::Library(library)) => core.library = library,
                        Some(Msg::Flush) => core.flush(now_ms()).await,
                        Some(Msg::Shutdown(done)) => {
                            core.network_hold_until = 0;
                            core.lastfm_retry_at_ms = 0;
                            let _ = tokio::time::timeout(SHUTDOWN_FLUSH, core.flush(now_ms())).await;
                            core.queue.save();
                            let _ = done.send(());
                            break;
                        }
                        #[cfg(test)]
                        Some(Msg::Ping(done)) => {
                            let _ = done.send(());
                        }
                    },
                    _ = tick.tick() => core.flush(now_ms()).await,
                }
            }
        });
        Self {
            tracker: Arc::default(),
            sender,
        }
    }

    /// Consome um retrato do motor (barato; chamado na thread da UI).
    pub fn observe(&self, report: &Report) {
        let finished = self
            .tracker
            .lock()
            .unwrap_or_else(|lock| lock.into_inner())
            .observe(report, now_ms());
        if let Some(listen) = finished {
            let _ = self.sender.send(Msg::Listen(Box::new(listen)));
        }
    }

    /// Encerra a listen em curso, se houver (logout, quit).
    pub fn finish_listen(&self) {
        let finished = self
            .tracker
            .lock()
            .unwrap_or_else(|lock| lock.into_inner())
            .finish(now_ms());
        if let Some(listen) = finished {
            let _ = self.sender.send(Msg::Listen(Box::new(listen)));
        }
    }

    /// Liga/desliga o envio (desligar descarta a fila não enviada). O
    /// toggle `report_plays` dos Ajustes chama com o valor novo.
    pub fn set_enabled(&self, enabled: bool) {
        let _ = self.sender.send(Msg::Enabled(enabled));
    }

    /// A conta last.fm (cliente + sessão) ou `None` ao desconectar.
    pub fn set_lastfm_config(&self, config: Option<LastFmConfig>) {
        let _ = self.sender.send(Msg::LastFmConfig(config));
    }

    /// Liga/desliga o scrobble do last.fm (o toggle dos Ajustes chama).
    pub fn set_lastfm_enabled(&self, enabled: bool) {
        let _ = self.sender.send(Msg::LastFmEnabled(enabled));
    }

    /// A sessão TIDAL entrou/saiu do offline: com ela offline, o
    /// last.fm não recebe nada (a fila drena na volta).
    pub fn set_lastfm_offline(&self, offline: bool) {
        let _ = self.sender.send(Msg::LastFmOffline(offline));
    }

    /// A faixa começou: avisa o last.fm (`updateNowPlaying`), se valer.
    pub fn update_now_playing(&self, meta: LastFmTrackMeta) {
        let _ = self.sender.send(Msg::NowPlaying(Box::new(meta)));
    }

    /// A conta da sessão: eventos só saem com o token da conta deles.
    pub fn set_account(&self, api: Option<Arc<TidalApi>>) {
        let _ = self.sender.send(Msg::Account(api));
    }

    /// A biblioteca da conta da sessão (`None` no logout): as listens
    /// terminadas vão para ela. O canal é FIFO — uma listen encerrada pelo
    /// logout entra antes de a biblioteca ser solta.
    pub fn set_library(&self, library: Option<LibraryHandle>) {
        let _ = self.sender.send(Msg::Library(library));
    }

    /// Pede um flush agora (além do a cada 30 s). Só os testes usam fora
    /// do loop do reporter.
    #[allow(dead_code)] // só os testes usam
    pub fn flush(&self) {
        let _ = self.sender.send(Msg::Flush);
    }

    /// Espera a tarefa processar tudo o que foi mandado até aqui (o canal é
    /// FIFO).
    #[cfg(test)]
    async fn settled(&self) {
        let (done, wait) = tokio::sync::oneshot::channel();
        assert!(self.sender.send(Msg::Ping(done)).is_ok(), "reporter parado");
        wait.await.expect("o reporter respondeu");
    }

    /// Encerra a listen em curso e envia o que espera, por até alguns
    /// segundos (o flush do quit).
    pub async fn shutdown(&self) {
        self.finish_listen();
        let (done, wait) = tokio::sync::oneshot::channel();
        if self.sender.send(Msg::Shutdown(done)).is_ok() {
            let _ = tokio::time::timeout(SHUTDOWN_FLUSH + Duration::from_secs(1), wait).await;
        }
    }
}

#[cfg(test)]
mod tests;
