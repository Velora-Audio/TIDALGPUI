//! Testes do play report: a fila em disco e as regras com relógio falso,
//! e o envio contra o servidor local do crate `tidal` fingindo o
//! `/api/event-batch` do coletor (só 127.0.0.1, nunca contra o TIDAL).

use std::path::Path;
use std::sync::Arc;

use serde_json::{Value, json};
use tidalgpui_model::AudioQuality;
use tidalgpui_tidal::api::TidalApi;
use tidalgpui_tidal::auth::TidalGrant;
use tidalgpui_tidal::config::{Endpoints, Flow};
use tidalgpui_tidal::http::{HttpConfig, ProxyConfig, build_client};
use tidalgpui_tidal::test_server::{ScriptedResponse, TestServer};
use tidalgpui_tidal::tokens::{PersistGrant, Tokens};

use super::*;

/// A conta A das fixtures.
const USER_A: u64 = 12_345_678;
/// A conta B (outra conta, outra fila dentro do mesmo arquivo).
const USER_B: u64 = 42;

/// Um access token que é um JWT com os claims das fixtures, para o envio
/// ler `user`/`client` do token como os SDKs do TIDAL fazem.
fn jwt_token(user_id: u64) -> String {
    use base64::Engine;
    let engine = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let head = engine.encode(r#"{"alg":"none"}"#);
    let payload = engine.encode(format!(
        r#"{{"uid":{user_id},"cid":"4321","sid":"sess-da-conta"}}"#
    ));
    format!("{head}.{payload}.assinatura")
}

/// A API de teste apontada ao servidor local, com o host `ec` local.
fn test_api(server: &TestServer, user_id: u64) -> Arc<TidalApi> {
    let http = build_client(&HttpConfig {
        proxy: ProxyConfig::Off,
        user_agent: "TidalGPUI-teste/0.1".into(),
    })
    .expect("cliente http");
    let base = server.base_url();
    let ep = Endpoints {
        auth: format!("{base}/oauth2"),
        v1: format!("{base}/v1"),
        ec: format!("{base}/ec"),
        ..Endpoints::default()
    };
    let grant = TidalGrant {
        flow: Flow::Device,
        client_id: "dev-client".into(),
        client_secret: "dev-secret".into(),
        access_token: jwt_token(user_id),
        refresh_token: "rt-teste".into(),
        expires_at: now_secs() + 3600,
        user_id,
        country_code: "BR".into(),
        client_unique_key: String::new(),
        scope: "r_usr".into(),
    };
    let persist: PersistGrant = Arc::new(|_: &TidalGrant| {});
    let tokens = Tokens::new(grant, http.clone(), ep.clone(), persist);
    Arc::new(TidalApi::new(http, ep, tokens))
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("relógio do sistema")
        .as_secs()
}

/// O núcleo do reporter com a fila no dir temporário e a conta A.
fn reporter(dir: &Path, server: &TestServer, enabled: bool) -> Reporter {
    Reporter {
        queue: EventQueue::load(&dir.join(QUEUE_FILE)),
        log: ListenLog::new(dir.join(LISTENS_FILE)),
        library: None,
        enabled,
        api: Some(test_api(server, USER_A)),
        network_hold_until: 0,
        network_failures: 0,
        lastfm_queue: dir.join(LASTFM_QUEUE_FILE),
        lastfm: None,
        lastfm_enabled: false,
        lastfm_offline: false,
        lastfm_fails: 0,
        lastfm_retry_at_ms: 0,
    }
}

/// Uma listen terminada de uma faixa (60 s ouvidos de 100 s).
fn listen(id: u64, uri: &str) -> Listen {
    Listen {
        session_id: uuid_v4(),
        track: ReportTrack {
            id,
            uri: uri.to_string(),
            duration_ms: 100_000,
            quality: Some(AudioQuality::Lossless),
            meta: Default::default(),
        },
        context_uri: "tidal:playlist:uuid-da-playlist".to_string(),
        quality: Some(AudioQuality::Lossless),
        actions: vec![
            Action {
                kind: ActionType::Start,
                position_ms: 0,
                timestamp_ms: 1,
            },
            Action {
                kind: ActionType::Stop,
                position_ms: 60_000,
                timestamp_ms: 60_001,
            },
        ],
        listened_ms: 60_000,
        completed: false,
    }
}

/// Um evento enfileirado direto (pra simular outra conta).
fn pending(id: &str, user_id: u64, created_ms: i64) -> Pending {
    Pending {
        id: id.to_string(),
        name: NAME.to_string(),
        user_id,
        created_ms,
        attempts: 0,
        next_ms: 0,
        body: json!({"uuid": id}),
    }
}

/// Resposta SQS vazia de sucesso (tudo aceito).
const SQS_VAZIO: &str = "<SendMessageBatchResponse/>";

/// Um retrato do motor (o instante vai na chamada do `observe`).
fn report(
    sequence: u64,
    track: Option<ReportTrack>,
    playback: Playback,
    position_ms: u32,
    seek: u64,
    context: &str,
) -> Report {
    Report {
        sequence,
        track,
        playback,
        position_ms,
        seek_sequence: seek,
        context_uri: context.to_string(),
    }
}

fn track(id: u64, duration_ms: u32) -> ReportTrack {
    ReportTrack {
        id,
        uri: format!("tidal:track:{id}"),
        duration_ms,
        quality: Some(AudioQuality::HiResLossless),
        meta: Default::default(),
    }
}

const T0: i64 = 1_760_000_000_000;

// ------------------------------------------------------------------ testes --

/// Tocada offline, a listen entra na fila da conta e fica lá: o flush
/// guardado não abre socket; com a rede de volta, o lote sai.
#[tokio::test]
async fn offline_listens_are_queued_for_the_account() {
    let server = TestServer::start().await;
    server.on(
        "POST",
        "/ec/api/event-batch",
        ScriptedResponse::json(200, SQS_VAZIO),
    );
    let dir = tempfile::tempdir().unwrap();
    let mut r = reporter(dir.path(), &server, true);
    // A sessão caiu no offline: a API da conta guarda tudo.
    let api = r.api.clone().expect("a conta A está na sessão");
    api.set_offline_mode(true);
    r.on_listen(&listen(7, "tidal:track:7"), 1_000);
    assert_eq!(r.queue.len(), 1, "a listen offline enfileira");
    let due = r.queue.due(USER_A, 2_000, 10);
    assert_eq!(due.len(), 1, "devida para a conta");
    assert_eq!(due[0].user_id, USER_A, "a fila é da conta que tocou");

    // O flush guardado segura tudo sem abrir socket.
    r.flush(2_000).await;
    assert_eq!(r.queue.len(), 1, "guardado, nada sai");
    assert!(
        server.requests_to("POST", "/ec/api/event-batch").is_empty(),
        "zero socket com a guarda ligada"
    );

    // De volta à rede (o relógio andou): o lote sai no flush seguinte.
    api.set_offline_mode(false);
    r.flush(200_000).await;
    assert!(r.queue.is_empty(), "o lote saiu ao voltar");
    assert_eq!(
        server.requests_to("POST", "/ec/api/event-batch").len(),
        1,
        "um lote ao voltar"
    );
}

/// 12 listens saem em 2 POSTs: o primeiro lote traz as entradas 1..10 (a
/// 10 existe, a 11 não), o segundo as 2 restantes — nunca mais de 10.
#[tokio::test]
async fn events_batched_max_ten() {
    let server = TestServer::start().await;
    server.on(
        "POST",
        "/ec/api/event-batch",
        ScriptedResponse::json(200, SQS_VAZIO),
    );
    let dir = tempfile::tempdir().unwrap();
    let mut r = reporter(dir.path(), &server, true);
    for id in 0..12u64 {
        let uri = format!("tidal:track:{id}");
        r.on_listen(&listen(id, &uri), 1_000);
    }
    assert_eq!(r.queue.len(), 12);
    assert_eq!(r.log.read().len(), 12, "toda listen cai no log local");

    r.flush(2_000).await;

    let posts = server.requests_to("POST", "/ec/api/event-batch");
    assert_eq!(posts.len(), 2, "12 eventos em lotes de no máximo 10");
    let first = posts[0].body_text();
    let second = posts[1].body_text();
    assert!(
        first.contains("SendMessageBatchRequestEntry.10.Id"),
        "{first}"
    );
    assert!(
        !first.contains("SendMessageBatchRequestEntry.11.Id"),
        "{first}"
    );
    assert!(
        second.contains("SendMessageBatchRequestEntry.2.Id"),
        "{second}"
    );
    assert!(
        !second.contains("SendMessageBatchRequestEntry.3.Id"),
        "{second}"
    );
    for body in [&first, &second] {
        assert_eq!(
            body.matches("MessageAttribute.2.Name").count(),
            if body.contains("Entry.10") { 10 } else { 2 },
            "entradas por lote: {body}"
        );
        assert!(body.contains("playback_session"));
        assert!(body.contains("PLAYBACK_START"));
        // Identidade honesta e token dentro do atributo Headers.
        assert!(body.contains("TidalGPUI"), "app-name: {body}");
        assert!(body.contains("desktop"), "deviceType: {body}");
        assert!(body.contains("sess-da-conta"), "claims do token: {body}");
        assert!(body.contains("authorization"), "Headers com token: {body}");
    }
    let bearer = format!("Bearer {}", jwt_token(USER_A));
    assert_eq!(posts[0].header("authorization"), Some(bearer.as_str()));
    assert!(r.queue.is_empty(), "tudo aceito saiu da fila");
    assert!(
        !dir.path().join(QUEUE_FILE).exists(),
        "fila vazia some do disco"
    );
}

/// A regra do stream: ≥ 30 s conta, ou metade de uma faixa curta; a
/// listen de 40 s numa faixa de 10 min é stream e vai marcada no log.
#[test]
fn thirty_second_rule_counts() {
    assert!(is_stream(30_000, 600_000));
    assert!(!is_stream(29_999, 600_000));
    assert!(is_stream(10_000, 20_000), "metade de faixa curta conta");
    assert!(!is_stream(9_999, 20_000));
    assert!(!is_stream(0, 0));

    let mut tracker = ListenTracker::default();
    // 40 s ouvidos de uma faixa de 10 min.
    let ctx = "tidal:album:9";
    tracker.observe(
        &report(1, Some(track(7, 600_000)), Playback::Loading, 0, 0, ctx),
        T0,
    );
    tracker.observe(
        &report(1, Some(track(7, 600_000)), Playback::Playing, 0, 0, ctx),
        T0 + 500,
    );
    tracker.observe(
        &report(
            1,
            Some(track(7, 600_000)),
            Playback::Playing,
            39_500,
            0,
            ctx,
        ),
        T0 + 40_000,
    );
    let listen = tracker
        .observe(&report(2, None, Playback::Stopped, 0, 0, ctx), T0 + 40_500)
        .expect("a listen terminou");
    assert_eq!(listen.listened_ms, 40_000, "o fim é interpolado");
    assert!(listen.is_stream());
    assert!(!listen.completed);

    // 10 s da mesma faixa: não conta.
    tracker.observe(
        &report(3, Some(track(8, 600_000)), Playback::Playing, 0, 0, ctx),
        T0 + 100_000,
    );
    tracker.observe(
        &report(3, Some(track(8, 600_000)), Playback::Playing, 9_500, 0, ctx),
        T0 + 110_000,
    );
    let curta = tracker
        .observe(&report(4, None, Playback::Stopped, 0, 0, ctx), T0 + 110_500)
        .expect("a listen curta terminou");
    assert!(!curta.is_stream());
}

/// Um seek (comando ou salto > 3 s) vira stop+start ao redor dele, e só os
/// trechos ouvidos contam no `listened_ms`.
#[test]
fn seek_creates_stop_start() {
    let mut tracker = ListenTracker::default();
    let ctx = "";
    let t = |id: u64| Some(track(id, 240_000));
    tracker.observe(&report(1, t(1), Playback::Loading, 0, 0, ctx), T0);
    tracker.observe(&report(1, t(1), Playback::Playing, 0, 0, ctx), T0 + 1_000);
    tracker.observe(
        &report(1, t(1), Playback::Playing, 10_000, 0, ctx),
        T0 + 11_000,
    );
    // Seek com comando: posição salta de 10 s para 100 s.
    tracker.observe(
        &report(1, t(1), Playback::Playing, 100_000, 1, ctx),
        T0 + 12_000,
    );
    tracker.observe(
        &report(1, t(1), Playback::Playing, 105_000, 1, ctx),
        T0 + 17_000,
    );
    // Salto sem comando (salto > 3 s na amostragem): 105 s para 50 s.
    tracker.observe(
        &report(1, t(1), Playback::Playing, 50_000, 1, ctx),
        T0 + 18_000,
    );
    tracker.observe(
        &report(1, t(1), Playback::Playing, 55_000, 1, ctx),
        T0 + 23_000,
    );
    let listen = tracker
        .observe(&report(2, None, Playback::Stopped, 0, 1, ctx), T0 + 24_000)
        .expect("fim da faixa");
    let kinds: Vec<_> = listen.actions.iter().map(|a| a.kind).collect();
    use ActionType::{Start, Stop};
    assert_eq!(
        kinds,
        [Start, Stop, Start, Stop, Start, Stop],
        "stop+start ao redor de cada seek: {:?}",
        listen.actions
    );
    // O stop do seek cai na posição interpolada até o instante do seek.
    assert_eq!(
        listen.actions[1].position_ms, 11_000,
        "stop no ponto do seek"
    );
    assert_eq!(listen.actions[2].position_ms, 100_000, "start no destino");
    assert_eq!(listen.actions[3].position_ms, 106_000);
    assert_eq!(
        listen.actions[4].position_ms, 50_000,
        "salto sem comando também é seek"
    );
    assert_eq!(
        listen.listened_ms,
        11_000 + 6_000 + 6_000,
        "só os trechos ouvidos contam"
    );
    assert!(!listen.completed);
}

/// O ajuste desligado descarta a fila não enviada e não enfileira mais —
/// mas o log local segue registrando.
#[tokio::test]
async fn setting_off_drops_queue() {
    let server = TestServer::start().await;
    server.on(
        "POST",
        "/ec/api/event-batch",
        ScriptedResponse::json(200, SQS_VAZIO),
    );
    let dir = tempfile::tempdir().unwrap();
    let mut r = reporter(dir.path(), &server, true);
    r.on_listen(&listen(1, "tidal:track:1"), 1_000);
    assert_eq!(r.queue.len(), 1);
    assert!(dir.path().join(QUEUE_FILE).exists());

    r.set_enabled(false);
    assert!(r.queue.is_empty(), "a fila não enviada é descartada");
    assert!(!dir.path().join(QUEUE_FILE).exists(), "e o arquivo some");

    r.on_listen(&listen(2, "tidal:track:2"), 2_000);
    assert!(r.queue.is_empty(), "desligado não enfileira para enviar");
    assert_eq!(r.log.read().len(), 2, "o log local é sempre");

    r.flush(3_000).await;
    assert_eq!(
        server.requests_to("POST", "/ec/api/event-batch").len(),
        0,
        "nada é enviado com o ajuste off"
    );
}

/// Eventos são por conta: com a conta A logada, só os dela vão no lote — os
/// da conta B ficam no disco esperando o token dela.
#[tokio::test]
async fn per_account_queue() {
    let server = TestServer::start().await;
    server.on(
        "POST",
        "/ec/api/event-batch",
        ScriptedResponse::json(200, SQS_VAZIO),
    );
    let dir = tempfile::tempdir().unwrap();
    let mut r = reporter(dir.path(), &server, true);
    // Um evento que já estava na fila de outra conta (troca de conta não
    // mistura).
    r.queue.push(pending("evento-da-conta-B", USER_B, 500));
    r.on_listen(&listen(1, "tidal:track:1"), 1_000);
    let id_a = r
        .queue
        .events()
        .iter()
        .find(|e| e.user_id == USER_A)
        .expect("evento da conta A")
        .id
        .clone();

    r.flush(2_000).await;

    let posts = server.requests_to("POST", "/ec/api/event-batch");
    assert_eq!(posts.len(), 1);
    let body = posts[0].body_text();
    assert!(body.contains(&id_a), "o evento da conta A foi: {body}");
    assert!(
        !body.contains("evento-da-conta-B"),
        "o da conta B não sai com o token da A: {body}"
    );
    assert_eq!(r.queue.len(), 1, "o da conta B continua na fila");
    assert_eq!(r.queue.events()[0].user_id, USER_B);

    // Com a conta B logada, é a vez dela.
    r.api = Some(test_api(&server, USER_B));
    r.flush(3_000).await;
    let posts = server.requests_to("POST", "/ec/api/event-batch");
    assert_eq!(posts.len(), 2);
    assert!(posts[1].body_text().contains("evento-da-conta-B"));
    assert!(r.queue.is_empty());
}

/// Backoff por evento com relógio falso: 30 s dobrando até 6 h, ≤ 16
/// tentativas, ≤ 14 dias, ≤ 2000 eventos; lote com falha de rede segura
/// tudo por 30 s (→ 30 min).
#[tokio::test]
async fn event_retry_backoff_caps() {
    let mut q = EventQueue::default();
    q.push(pending("a", USER_A, 0));
    q.failed(&["a".to_string()], 1_000);
    assert_eq!(q.events()[0].attempts, 1);
    assert_eq!(q.events()[0].next_ms, 1_000 + 30_000);
    assert_eq!(backoff_ms(1), 30_000);
    assert_eq!(backoff_ms(2), 60_000);
    assert_eq!(backoff_ms(100), MAX_BACKOFF_MS, "teto de 6 h");
    assert!(q.due(USER_A, 1_000, 10).is_empty(), "segurado pelo backoff");
    assert_eq!(q.due(USER_A, 31_000, 10).len(), 1);
    for _ in 1..MAX_ATTEMPTS {
        q.failed(&["a".to_string()], 1_000);
    }
    q.prune(1_000);
    assert!(q.is_empty(), "16 tentativas → descartado");

    let mut q = EventQueue::default();
    q.push(pending("velho", USER_A, 0));
    q.prune(MAX_AGE_MS + 1);
    assert!(q.is_empty(), "mais de 14 dias → descartado");

    let mut q = EventQueue::default();
    for index in 0..(MAX_EVENTS + 5) {
        q.push(pending(&format!("e{index}"), USER_A, index as i64));
    }
    assert_eq!(q.len(), MAX_EVENTS, "teto de 2000 eventos");
    assert_eq!(q.events()[0].id, "e5", "os mais velhos saem primeiro");

    // Lote com resposta 503 segura TUDO por 30 s (backoff por evento).
    let server = TestServer::start().await;
    server.on(
        "POST",
        "/ec/api/event-batch",
        ScriptedResponse::json(503, ""),
    );
    let dir = tempfile::tempdir().unwrap();
    let mut r = reporter(dir.path(), &server, true);
    r.on_listen(&listen(1, "tidal:track:1"), 1_000);
    r.flush(2_000).await;
    assert_eq!(r.queue.events()[0].attempts, 1);
    assert_eq!(
        r.queue.events()[0].next_ms,
        2_000 + 30_000,
        "o lote inteiro segura"
    );
    r.flush(2_000 + 29_999).await;
    assert_eq!(
        server.requests_to("POST", "/ec/api/event-batch").len(),
        1,
        "durante o backoff nada sai"
    );
    r.flush(2_000 + 30_000).await;
    assert_eq!(
        server.requests_to("POST", "/ec/api/event-batch").len(),
        2,
        "depois do backoff tenta de novo"
    );

    // Falha de REDE (nem resposta HTTP): a trava é do lote, 30 s dobrando
    // até 30 min, e cobre todos os eventos.
    let mut r = Reporter {
        queue: EventQueue::load(&dir.path().join(QUEUE_FILE)),
        log: ListenLog::new(dir.path().join(LISTENS_FILE)),
        library: None,
        enabled: true,
        api: Some(dead_api()),
        network_hold_until: 0,
        network_failures: 0,
        lastfm_queue: dir.path().join(LASTFM_QUEUE_FILE),
        lastfm: None,
        lastfm_enabled: false,
        lastfm_offline: false,
        lastfm_fails: 0,
        lastfm_retry_at_ms: 0,
    };
    r.on_listen(&listen(2, "tidal:track:2"), 1_000);
    r.flush(2_000).await;
    assert_eq!(
        r.network_hold_until,
        2_000 + 30_000,
        "rede fora segura o lote"
    );
    r.flush(2_000 + 30_000).await;
    assert_eq!(
        r.network_hold_until,
        2_000 + 30_000 + 60_000,
        "a segunda falha dobra"
    );
}

/// Uma API apontada a uma porta morta (falha de rede, sem resposta).
fn dead_api() -> Arc<TidalApi> {
    let http = build_client(&HttpConfig {
        proxy: ProxyConfig::Off,
        user_agent: "TidalGPUI-teste/0.1".into(),
    })
    .expect("cliente http");
    let ep = Endpoints {
        auth: "http://127.0.0.1:1/oauth2".into(),
        v1: "http://127.0.0.1:1/v1".into(),
        ec: "http://127.0.0.1:1/ec".into(),
        ..Endpoints::default()
    };
    let grant = TidalGrant {
        flow: Flow::Device,
        client_id: "dev-client".into(),
        client_secret: "dev-secret".into(),
        access_token: jwt_token(USER_A),
        refresh_token: "rt-teste".into(),
        expires_at: now_secs() + 3600,
        user_id: USER_A,
        country_code: "BR".into(),
        client_unique_key: String::new(),
        scope: "r_usr".into(),
    };
    let persist: PersistGrant = Arc::new(|_: &TidalGrant| {});
    let tokens = Tokens::new(grant, http.clone(), ep.clone(), persist);
    Arc::new(TidalApi::new(http, ep, tokens))
}

/// O quit encerra a listen em curso e esvazia a fila no coletor antes de
/// voltar.
#[tokio::test]
async fn quit_flushes_pending() {
    let server = TestServer::start().await;
    server.on(
        "POST",
        "/ec/api/event-batch",
        ScriptedResponse::json(200, SQS_VAZIO),
    );
    let dir = tempfile::tempdir().unwrap();
    let api = test_api(&server, USER_A);
    let reporter = PlayReporter::spawn(dir.path().to_path_buf(), true, Some(api));

    // Uma faixa começa e para: a listen terminada vai para a fila em disco.
    let ctx = "tidal:album:9";
    reporter.observe(&report(
        1,
        Some(track(7, 600_000)),
        Playback::Loading,
        0,
        0,
        ctx,
    ));
    reporter.observe(&report(
        1,
        Some(track(7, 600_000)),
        Playback::Playing,
        0,
        0,
        ctx,
    ));
    reporter.observe(&report(2, None, Playback::Stopped, 0, 0, ctx));

    // Espera a tarefa do runtime processar a listen (sem prazo de relógio).
    reporter.settled().await;
    let queue_path = dir.path().join(QUEUE_FILE);
    assert!(queue_path.exists(), "a fila em disco não apareceu");
    assert!(dir.path().join(LISTENS_FILE).exists(), "o log local também");

    reporter.shutdown().await;

    let posts = server.requests_to("POST", "/ec/api/event-batch");
    assert_eq!(posts.len(), 1, "o flush do quit enviou o que esperava");
    let body = posts[0].body_text();
    assert!(body.contains("playback_session"));
    assert!(body.contains("TidalGPUI"));
    assert!(!queue_path.exists(), "fila esvaziada não deixa arquivo");
}

/// Vídeo nunca é reportado (o engine nem tem vídeo — a trava é o tipo —,
/// mas a URI é guardada), e fica só no log local.
#[tokio::test]
async fn video_never_reported() {
    let server = TestServer::start().await;
    server.on(
        "POST",
        "/ec/api/event-batch",
        ScriptedResponse::json(200, SQS_VAZIO),
    );
    let dir = tempfile::tempdir().unwrap();
    let mut r = reporter(dir.path(), &server, true);
    r.on_listen(&listen(5, "tidal:video:5"), 1_000);
    assert!(r.queue.is_empty(), "vídeo não entra na fila de envio");
    assert_eq!(r.log.read().len(), 1, "mas fica no log local");
    r.flush(2_000).await;
    assert_eq!(server.requests_to("POST", "/ec/api/event-batch").len(), 0);
}

// --------------------------------------------------------- testes unitários --

#[test]
fn sqs_form_numbers_entries_from_one_with_both_attributes() {
    let entries: Vec<Entry<'_>> = ["a", "b"]
        .iter()
        .map(|id| Entry {
            id,
            name: "playback_session",
            body: format!(r#"{{"uuid":"{id}"}}"#),
            headers: "{}".into(),
        })
        .collect();
    let form = encode(&entries);
    assert_eq!(form.len(), 16);
    assert_eq!(
        form[0],
        ("SendMessageBatchRequestEntry.1.Id".into(), "a".into())
    );
    assert_eq!(
        form[3].0,
        "SendMessageBatchRequestEntry.1.MessageAttribute.1.Value.StringValue"
    );
    assert_eq!(form[3].1, "playback_session");
    assert_eq!(form[5].1, "Headers");
    assert_eq!(form[8].0, "SendMessageBatchRequestEntry.2.Id");

    // No máximo 10 entradas, o resto fica de fora.
    let ids: Vec<String> = (0..12).map(|index| index.to_string()).collect();
    let many: Vec<Entry<'_>> = ids
        .iter()
        .map(|id| Entry {
            id,
            name: "n",
            body: String::new(),
            headers: String::new(),
        })
        .collect();
    assert_eq!(encode(&many).len(), 10 * 8);
}

#[test]
fn judge_sorts_the_answer_into_accepted_dropped_and_retried() {
    let xml = r#"<?xml version="1.0"?>
<SendMessageBatchResponse xmlns="http://queue.amazonaws.com/doc/2012-11-05/">
  <SendMessageBatchResult>
    <SendMessageBatchResultEntry><Id>a</Id><MessageId>m</MessageId></SendMessageBatchResultEntry>
    <BatchResultErrorEntry><Id>b</Id><SenderFault>true</SenderFault><Code>InvalidMessageContents</Code></BatchResultErrorEntry>
    <BatchResultErrorEntry><Id>c</Id><SenderFault>false</SenderFault><Code>InternalError</Code></BatchResultErrorEntry>
  </SendMessageBatchResult>
</SendMessageBatchResponse>"#;
    let ids = vec!["a".to_string(), "b".into(), "c".into()];
    let outcome = judge(200, xml, &ids).unwrap();
    assert_eq!(outcome.accepted, ["a"]);
    assert_eq!(outcome.rejected, ["b"]);
    assert_eq!(outcome.retry, ["c"]);
    // Um 200 vazio vale como tudo aceito (reenviar contaria em dobro).
    let all = judge(200, "", &ids).unwrap();
    assert_eq!(all.accepted, ids);
}

#[test]
fn judge_classifies_whole_batch_failures() {
    let ids = vec!["a".to_string()];
    let duplicate = "<ErrorResponse><Error><Type>Sender</Type><Code>AWS.SimpleQueueService.BatchEntryIdsNotDistinct</Code></Error></ErrorResponse>";
    assert!(matches!(
        judge(400, duplicate, &ids),
        Err(Failure::Reject(_))
    ));
    assert!(matches!(judge(503, "", &ids), Err(Failure::Retry(_))));
    assert!(matches!(judge(401, "", &ids), Err(Failure::Retry(_))));
    assert!(matches!(judge(400, "", &ids), Err(Failure::Retry(_))));
}

#[test]
fn source_maps_the_engine_context_uri_never_null() {
    assert_eq!(source("tidal:album:9"), ("ALBUM", "9".to_string()));
    assert_eq!(
        source("tidal:playlist:ab-cd"),
        ("PLAYLIST", "ab-cd".to_string())
    );
    assert_eq!(source("tidal:mix:0abc"), ("MIX", "0abc".to_string()));
    assert_eq!(source("tidal:artist:7"), ("ARTIST", "7".to_string()));
    assert_eq!(source("tidal:track:77"), ("TRACK", "77".to_string()));
    // Play direto do app: a lista nomeia faixas → TRACK com o 1º id.
    assert_eq!(source("list:1,2,3"), ("TRACK", "1".to_string()));
    assert_eq!(source("list:42"), ("TRACK", "42".to_string()));
    // Rádio/autoplay: a estação vira a semente.
    assert_eq!(
        source("tidal:station:track:42"),
        ("TRACK", "42".to_string())
    );
    assert_eq!(source("tidal:station:album:9"), ("ALBUM", "9".to_string()));
    assert_eq!(
        source("tidal:station:artist:7"),
        ("ARTIST", "7".to_string())
    );
    assert_eq!(
        source("tidal:station:playlist:p"),
        ("PLAYLIST", "p".to_string())
    );
    assert_eq!(source("tidal:station:42"), ("TRACK", "42".to_string()));
    // Desconhecido: strings vazias, nunca null.
    assert_eq!(source(""), ("", String::new()));
    assert_eq!(source("tidal:collection"), ("", String::new()));
    assert_eq!(source("qualquer-coisa"), ("", String::new()));
}

#[test]
fn claims_come_from_the_token_payload() {
    let token = jwt_token(USER_A);
    assert_eq!(
        claims(&token),
        Claims {
            uid: Some(USER_A),
            cid: Some(4321),
            sid: Some("sess-da-conta".into()),
        }
    );
    assert_eq!(claims("nao-e-jwt"), Claims::default());
}

#[test]
fn the_event_matches_the_v2_schema_and_says_desktop_honestly() {
    let listen = Listen {
        session_id: "s-1".into(),
        track: ReportTrack {
            id: 77,
            uri: "tidal:track:77".into(),
            duration_ms: 200_000,
            quality: Some(AudioQuality::HiResLossless),
            meta: Default::default(),
        },
        context_uri: "tidal:album:9".to_string(),
        quality: Some(AudioQuality::HiResLossless),
        actions: vec![
            Action {
                kind: ActionType::Start,
                position_ms: 1_500,
                timestamp_ms: 1_000,
            },
            Action {
                kind: ActionType::Stop,
                position_ms: 61_500,
                timestamp_ms: 61_000,
            },
        ],
        listened_ms: 60_000,
        completed: false,
    };
    let queued = queued_body(&listen, "u-1", 62_000);
    let claims = Claims {
        uid: Some(5),
        cid: Some(6),
        sid: None,
    };
    let body: Value = serde_json::from_str(&message_body(&queued, &claims)).unwrap();
    assert_eq!(body["group"], "play_log");
    assert_eq!(body["version"], 2);
    assert_eq!(body["uuid"], "u-1");
    assert_eq!(body["user"]["id"], 5);
    assert_eq!(body["user"]["sessionId"], "");
    assert_eq!(body["client"]["token"], "6");
    assert_eq!(body["client"]["deviceType"], "desktop");
    assert_eq!(body["client"]["version"], env!("CARGO_PKG_VERSION"));
    let payload = &body["payload"];
    assert_eq!(payload["playbackSessionId"], "s-1");
    assert_eq!(payload["productType"], "TRACK");
    assert_eq!(payload["actualProductId"], "77");
    assert_eq!(payload["actualAssetPresentation"], "FULL");
    assert_eq!(payload["actualAudioMode"], "STEREO");
    assert_eq!(payload["actualQuality"], "HI_RES_LOSSLESS");
    assert_eq!(payload["sourceType"], "ALBUM");
    assert_eq!(payload["sourceId"], "9");
    assert_eq!(payload["isPostPaywall"], true);
    assert_eq!(payload["startAssetPosition"], 1.5);
    assert_eq!(payload["endAssetPosition"], 61.5);
    assert_eq!(payload["startTimestamp"], 1_000);
    assert_eq!(payload["endTimestamp"], 61_000);
    assert_eq!(payload["actions"][0]["actionType"], "PLAYBACK_START");
    assert_eq!(payload["actions"][1]["actionType"], "PLAYBACK_STOP");

    let headers: Value =
        serde_json::from_str(&headers_attribute("tok-secreto", "client-9", 9)).unwrap();
    assert_eq!(headers["app-name"], "TidalGPUI");
    assert_eq!(headers["app-version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(headers["consent-category"], "NECESSARY");
    assert_eq!(headers["authorization"], "tok-secreto");
    assert_eq!(headers["requested-sent-timestamp"], "9");
    assert_eq!(
        platform().0,
        if cfg!(target_os = "linux") {
            "linux"
        } else {
            platform().0
        }
    );
}

#[test]
fn completed_has_the_crossfade_slack() {
    // clamp(dur/10, 1,5 s, 13 s): 200 s de faixa → folga de 13 s (teto);
    // 30 s de faixa → 3 s; 10 s → 1,5 s (piso).
    assert!(completes(187_000, 200_000));
    assert!(!completes(186_999, 200_000));
    assert!(completes(27_000, 30_000));
    assert!(!completes(26_999, 30_000));
    assert!(completes(8_500, 10_000));
    assert!(!completes(0, 0));
}

#[test]
fn the_queue_survives_a_restart_and_is_bounded_and_atomic() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(QUEUE_FILE);
    let mut q = EventQueue::load(&path);
    for index in 0..(MAX_EVENTS + 5) {
        q.push(pending(&format!("e{index}"), USER_A, index as i64));
    }
    assert_eq!(q.len(), MAX_EVENTS);
    q.failed(&["e5".to_string()], 10);
    q.save();
    let mut again = EventQueue::load(&path);
    assert_eq!(again.len(), MAX_EVENTS);
    assert_eq!(again.events()[0].id, "e5");
    assert_eq!(again.events()[0].attempts, 1);
    let ids: Vec<String> = again.events().iter().map(|e| e.id.clone()).collect();
    again.remove(&ids);
    again.save();
    assert!(!path.exists(), "fila vazia remove o arquivo");
    std::fs::write(&path, "{lixo").unwrap();
    assert!(
        EventQueue::load(&path).is_empty(),
        "arquivo danificado começa vazio"
    );
}

#[test]
fn uuids_are_version_four() {
    let id = uuid_v4();
    assert_eq!(id.len(), 36);
    assert_eq!(&id[14..15], "4");
    assert!(matches!(&id[19..20], "8" | "9" | "a" | "b"));
    assert_ne!(id, uuid_v4());
}

/// Uma faixa com nome, artistas e álbum, como o player a descreve.
fn named_track(id: u64) -> ReportTrack {
    ReportTrack {
        meta: ListenMeta {
            title: "Song".into(),
            artists: vec![
                ("10".into(), "Artist A".into()),
                ("11".into(), "Artist B".into()),
            ],
            album_id: "90".into(),
            album_title: "The Album".into(),
        },
        ..track(id, 100_000)
    }
}

/// Toca 60 s da faixa e a larga: uma listen terminada no reporter.
fn play_and_stop(reporter: &PlayReporter, track: ReportTrack) {
    let ctx = "tidal:album:90";
    reporter.observe(&report(
        1,
        Some(track.clone()),
        Playback::Loading,
        0,
        0,
        ctx,
    ));
    reporter.observe(&report(
        1,
        Some(track.clone()),
        Playback::Playing,
        0,
        0,
        ctx,
    ));
    reporter.observe(&report(1, Some(track), Playback::Paused, 60_000, 0, ctx));
    reporter.observe(&report(2, None, Playback::Stopped, 0, 0, ctx));
}

/// Com a biblioteca aberta, a listen terminada vai para ela — com nome,
/// artistas, álbum e a conta — e o log local deixa de crescer.
#[tokio::test]
async fn a_finished_listen_goes_to_the_library_not_the_jsonl() {
    let dir = tempfile::tempdir().unwrap();
    let library = tidalgpui_library::Library::open(&dir.path().join("library"), "42").unwrap();
    let reporter = PlayReporter::spawn(dir.path().to_path_buf(), false, None);
    reporter.set_library(Some(library.clone()));

    play_and_stop(&reporter, named_track(7));
    reporter.settled().await;

    let rows = library.history(None, 10).await.unwrap().items;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].account_id, "42");
    assert_eq!(rows[0].track_id, "7");
    assert_eq!(rows[0].title, "Song");
    assert_eq!(rows[0].artists.len(), 2);
    assert_eq!(rows[0].album_title, "The Album");
    assert_eq!(rows[0].quality.as_deref(), Some("HI_RES_LOSSLESS"));
    assert_eq!(rows[0].context, "tidal:album:90");
    assert_eq!(rows[0].listened_ms, 60_000);
    assert!(!dir.path().join(LISTENS_FILE).exists());
}

/// O logout encerra a listen em curso ANTES de soltar a biblioteca: a
/// última listen da conta não se perde nem cai na conta seguinte.
#[tokio::test]
async fn the_listen_ended_by_logout_still_reaches_the_library() {
    let dir = tempfile::tempdir().unwrap();
    let library = tidalgpui_library::Library::open(&dir.path().join("library"), "42").unwrap();
    let reporter = PlayReporter::spawn(dir.path().to_path_buf(), false, None);
    reporter.set_library(Some(library.clone()));
    let ctx = "tidal:album:90";
    reporter.observe(&report(
        1,
        Some(named_track(7)),
        Playback::Loading,
        0,
        0,
        ctx,
    ));
    reporter.observe(&report(
        1,
        Some(named_track(7)),
        Playback::Playing,
        0,
        0,
        ctx,
    ));

    reporter.finish_listen();
    reporter.set_library(None);
    reporter.set_account(None);
    reporter.settled().await;
    // Sem biblioteca, a listen seguinte não entra em banco nenhum.
    play_and_stop(&reporter, named_track(8));
    reporter.settled().await;

    let all = library
        .stats_at(Default::default(), 0, tidalgpui_library::TimeZone::UTC)
        .await
        .unwrap();
    assert_eq!(all.totals.listens, 1, "só a do logout, na conta dela");
}

/// Aposentado o log antigo, sem biblioteca a listen não o ressuscita: um
/// `listens.jsonl` novo só poderia ser resto de outra conta e a próxima
/// conta o importaria como seu. O envio ao TIDAL segue normal.
#[tokio::test]
async fn no_library_after_retirement_does_not_resurrect_the_log() {
    let server = TestServer::start().await;
    server.on(
        "POST",
        "/ec/api/event-batch",
        ScriptedResponse::json(200, SQS_VAZIO),
    );
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(LISTENS_RETIRED_FILE), "").unwrap();
    let mut r = reporter(dir.path(), &server, true);
    r.on_listen(&listen(7, "tidal:track:7"), 1_000);
    assert!(
        !dir.path().join(LISTENS_FILE).exists(),
        "log aposentado não ressuscita"
    );
    assert_eq!(r.queue.len(), 1, "o envio ao TIDAL segue normal");
}

/// R7-5: o relato offline vai para o outbox com backoff: sem rede, a
/// listen fica na fila em disco segurada por 30 s e tenta de novo depois.
#[tokio::test]
async fn scrobble_offline_vai_para_outbox_com_backoff() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = Reporter {
        queue: EventQueue::load(&dir.path().join(QUEUE_FILE)),
        log: ListenLog::new(dir.path().join(LISTENS_FILE)),
        library: None,
        enabled: true,
        api: Some(dead_api()),
        network_hold_until: 0,
        network_failures: 0,
        lastfm_queue: dir.path().join(LASTFM_QUEUE_FILE),
        lastfm: None,
        lastfm_enabled: false,
        lastfm_offline: false,
        lastfm_fails: 0,
        lastfm_retry_at_ms: 0,
    };
    r.on_listen(&listen(1, "tidal:track:1"), 1_000);
    r.flush(2_000).await;
    assert_eq!(r.queue.len(), 1, "sem rede, o relato fica no outbox");
    assert_eq!(r.network_hold_until, 2_000 + 30_000, "o lote segura 30 s");
    // A fila sobrevive em disco: reabrir acha o evento com o backoff.
    let again = EventQueue::load(&dir.path().join(QUEUE_FILE));
    assert_eq!(again.len(), 1, "o outbox persiste");
    assert_eq!(
        again.events()[0].next_ms,
        2_000 + 30_000,
        "o backoff persiste"
    );
}

/// Uma listen com nome, artista e álbum (o que o scrobble exige), com o
/// começo num carimbo conhecido para conferir o `timestamp` enviado.
fn named_listen(listened_ms: u64, duration_ms: u32) -> Listen {
    Listen {
        session_id: uuid_v4(),
        track: ReportTrack {
            id: 7,
            uri: "tidal:track:7".to_string(),
            duration_ms,
            quality: Some(AudioQuality::Lossless),
            meta: ListenMeta {
                title: "Faixa".to_string(),
                artists: vec![("1".to_string(), "Artista".to_string())],
                album_id: "9".to_string(),
                album_title: "Álbum".to_string(),
            },
        },
        context_uri: "tidal:album:9".to_string(),
        quality: Some(AudioQuality::Lossless),
        actions: vec![
            Action {
                kind: ActionType::Start,
                position_ms: 0,
                timestamp_ms: 1_700_000_100_000,
            },
            Action {
                kind: ActionType::Stop,
                position_ms: listened_ms as u32,
                timestamp_ms: 1_700_000_160_000,
            },
        ],
        listened_ms,
        completed: false,
    }
}

/// A conta last.fm de teste apontada ao `/2.0/` do servidor local.
fn lastfm_config(server: &TestServer) -> LastFmConfig {
    let client = tidalgpui_lastfm::LastFmClient::new("chave-de-teste", "segredo-de-teste")
        .with_base_url(format!("{}/2.0/", server.base_url()));
    LastFmConfig::new(
        client,
        tidalgpui_lastfm::LastFmSessionData::new("ouvinte", "sessao-de-teste"),
    )
}

/// Offline, o scrobble vale e cai na fila em disco sem abrir socket;
/// de volta a rede, o flush drena a fila no `POST /2.0/` do last.fm.
#[tokio::test]
async fn lastfm_offline_vai_para_fila_e_sai_na_volta() {
    let server = TestServer::start().await;
    server.on(
        "POST",
        "/2.0/",
        ScriptedResponse::json(200, r#"{"scrobbles":{"@attr":{}}}"#),
    );
    let dir = tempfile::tempdir().unwrap();
    let mut r = reporter(dir.path(), &server, false);
    r.lastfm_enabled = true;
    r.lastfm = Some(lastfm_config(&server));
    r.lastfm_offline = true;

    // 60 s ouvidos de uma faixa de 100 s: vale (metade) e enfileira.
    r.on_listen(&named_listen(60_000, 100_000), 1_000);
    let fila = tidalgpui_lastfm::load_queue(&r.lastfm_queue);
    assert_eq!(fila.len(), 1, "offline enfileira na fila do last.fm");
    assert_eq!(fila[0].artist, "Artista");
    assert_eq!(fila[0].title, "Faixa");
    assert_eq!(
        fila[0].timestamp, 1_700_000_100,
        "o carimbo é o início da reprodução"
    );

    r.flush(2_000).await;
    assert!(
        server.requests_to("POST", "/2.0/").is_empty(),
        "offline: zero socket para o last.fm"
    );
    assert_eq!(
        tidalgpui_lastfm::load_queue(&r.lastfm_queue).len(),
        1,
        "a fila fica para a volta"
    );

    r.lastfm_offline = false;
    r.flush(3_000).await;
    let posts = server.requests_to("POST", "/2.0/");
    assert_eq!(posts.len(), 1, "na volta, a fila drena");
    let body = posts[0].body_text();
    assert!(body.contains("method=track.scrobble"), "{body}");
    assert!(body.contains("artist%5B0%5D=Artista"), "{body}");
    assert!(body.contains("track%5B0%5D=Faixa"), "{body}");
    assert!(body.contains("timestamp%5B0%5D=1700000100"), "{body}");
    assert!(
        !body.contains("segredo-de-teste"),
        "o segredo nunca sai: {body}"
    );
    assert!(
        tidalgpui_lastfm::load_queue(&r.lastfm_queue).is_empty(),
        "a fila esvaziou ao voltar"
    );
}

/// Listen curta (10 s de 100 s) não vale scrobble: nada enfileira e
/// nada sai, mesmo ligado, conectado e online.
#[tokio::test]
async fn listen_curta_nao_scrobbla() {
    let server = TestServer::start().await;
    server.on(
        "POST",
        "/2.0/",
        ScriptedResponse::json(200, r#"{"scrobbles":{"@attr":{}}}"#),
    );
    let dir = tempfile::tempdir().unwrap();
    let mut r = reporter(dir.path(), &server, false);
    r.lastfm_enabled = true;
    r.lastfm = Some(lastfm_config(&server));

    r.on_listen(&named_listen(10_000, 100_000), 1_000);
    assert!(
        tidalgpui_lastfm::load_queue(&r.lastfm_queue).is_empty(),
        "listen curta não enfileira"
    );
    r.flush(2_000).await;
    assert!(
        server.requests_to("POST", "/2.0/").is_empty(),
        "listen curta não scrobbla"
    );
}
