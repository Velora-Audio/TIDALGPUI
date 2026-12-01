//! Testes da sessão: restauração do cofre, login PKCE e device code,
//! cancelamento com resposta atrasada e logout — sempre contra o servidor
//! HTTP local do `tidal`, rodando no runtime real do app.
//!
//! As esperas usam o executor de teste: `cx.condition` para estados da
//! entidade e `until` para condições do servidor/cofre. A rede é de
//! verdade (127.0.0.1), então cada teste libera o parking do executor
//! (`allow_parking`) para a thread da UI esperar o runtime tokio.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use desktop_platform::secrets::{MemoryStore, SecretError, SecretStore};
use gpui_kit::{AppContext, Entity, TestAppContext};
use tidalgpui_model as model;
use tidalgpui_tidal::config::Endpoints;
use tidalgpui_tidal::test_server::{RecordedRequest, ScriptedResponse, TestServer};

use super::{AuthState, Session, SessionDeps, StoredGrant, VAULT_KEY};
use crate::i18n::Locale;
use crate::settings::{ProxyMode, Settings};

/// Resposta do `/token`: access novo, usuário e país presentes.
pub(crate) const TOKEN_OK: &str = r#"{"access_token":"new-access","expires_in":3600,"user_id":12345678,"user":{"userId":12345678,"countryCode":"BR"}}"#;
/// Resposta do `/token` no fluxo PKCE: traz o refresh token de primeira.
pub(crate) const PKCE_TOKEN: &str = r#"{"access_token":"pkce-access","refresh_token":"pkce-refresh","expires_in":3600,"scope":"r_usr w_usr w_sub","user_id":12345678,"user":{"userId":12345678,"countryCode":"BR"}}"#;
/// Resposta do `/v1/users/{id}`.
pub(crate) const USER_JSON: &str =
    r#"{"id":12345678,"firstName":"Ada","lastName":"Lovelace","countryCode":"BR"}"#;
/// Resposta do `/device_authorization`.
pub(crate) const DEVICE_AUTH: &str = r#"{"deviceCode":"fixture-device-code","userCode":"ABCD-1234","verificationUri":"https://link.tidal.com/ABCD-1234","expiresIn":300,"interval":1}"#;
/// O endereço que o navegador mostraria depois do login PKCE.
pub(crate) const REDIRECT: &str = "https://tidal.com/android/login/auth?code=abc-123";

/// O usuário das fixtures.
pub(crate) fn user() -> model::User {
    model::User {
        id: model::UserId(12_345_678),
        name: "Ada Lovelace".to_string(),
        picture: None,
        country_code: "BR".to_string(),
    }
}

/// O servidor HTTP local, rodando no runtime real do app.
pub(crate) fn local_server() -> TestServer {
    crate::runtime::runtime().block_on(TestServer::start())
}

/// As quatro bases apontadas ao servidor local.
pub(crate) fn endpoints(server: &TestServer) -> Endpoints {
    let base = server.base_url();
    Endpoints {
        auth: format!("{base}/oauth2"),
        v1: format!("{base}/v1"),
        v2: format!("{base}/v2"),
        openapi: format!("{base}/openapi"),
        ec: format!("{base}/ec"),
    }
}

/// Grant guardado no cofre: vencido (`expires_at` 1), o restore refresca.
fn expired_grant_json() -> String {
    r#"{"version":1,"grant":{"flow":"device","client_id":"dev-client","client_secret":"dev-secret","access_token":"stale-access","refresh_token":"dev-refresh","expires_at":1,"user_id":12345678,"country_code":"BR","scope":"r_usr"}}"#
        .to_string()
}

/// Cofre que nunca grava: simula o sistema sem Secret Service.
struct UnavailableStore;

impl SecretStore for UnavailableStore {
    fn load(&self, _key: &str) -> Result<Option<String>, SecretError> {
        Ok(None)
    }
    fn save(&self, _key: &str, _value: &str) -> Result<(), SecretError> {
        Err(SecretError::Unavailable("sem cofre no teste".to_string()))
    }
    fn delete(&self, _key: &str) -> Result<(), SecretError> {
        Err(SecretError::Unavailable("sem cofre no teste".to_string()))
    }
}

/// Cofre cuja gravação trava até o teste soltar: reproduz a gravação do
/// cofre em pleno voo enquanto o usuário sai.
#[derive(Default)]
struct GatedStore {
    inner: Arc<GatedInner>,
}

#[derive(Default)]
struct GatedInner {
    map: Mutex<HashMap<String, String>>,
    saves: AtomicUsize,
    saves_done: AtomicUsize,
    deletes: AtomicUsize,
    /// O portão: `false` trava toda gravação; `release` abre.
    open: Mutex<bool>,
    released: Condvar,
}

impl GatedStore {
    /// Quantas gravações entraram no portão.
    fn saves(&self) -> usize {
        self.inner.saves.load(Ordering::SeqCst)
    }

    /// Quantas gravações terminaram (depois do portão).
    fn saves_done(&self) -> usize {
        self.inner.saves_done.load(Ordering::SeqCst)
    }

    /// Quantos apagamentos rodaram.
    fn deletes(&self) -> usize {
        self.inner.deletes.load(Ordering::SeqCst)
    }

    /// Abre o portão: as gravações travadas seguem.
    fn release(&self) {
        let mut open = self.inner.open.lock().unwrap();
        *open = true;
        self.inner.released.notify_all();
    }
}

impl SecretStore for GatedStore {
    fn load(&self, key: &str) -> Result<Option<String>, SecretError> {
        Ok(self.inner.map.lock().unwrap().get(key).cloned())
    }

    fn save(&self, key: &str, value: &str) -> Result<(), SecretError> {
        self.inner.saves.fetch_add(1, Ordering::SeqCst);
        // Trava até o teste abrir: a gravação fica em pleno voo.
        let mut open = self.inner.open.lock().unwrap();
        while !*open {
            open = self.inner.released.wait(open).unwrap();
        }
        self.inner
            .map
            .lock()
            .unwrap()
            .insert(key.to_string(), value.to_string());
        self.inner.saves_done.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<(), SecretError> {
        self.inner.deletes.fetch_add(1, Ordering::SeqCst);
        self.inner.map.lock().unwrap().remove(key);
        Ok(())
    }
}

/// A entidade sessão apontada ao servidor local, sem proxy.
pub(crate) fn new_session(
    cx: &mut TestAppContext,
    store: Arc<dyn SecretStore>,
    endpoints: Endpoints,
) -> Entity<Session> {
    cx.update(|cx| {
        cx.new(|cx| {
            Session::new(
                SessionDeps {
                    store,
                    settings: Settings {
                        proxy_mode: ProxyMode::Off,
                        ..Settings::default()
                    },
                    endpoints,
                    user_agent: "TidalGPUI-test/0.1".to_string(),
                },
                cx,
            )
        })
    })
}

/// Espera até a condição virar verdade, em passos de 10 ms de tempo real
/// (a rede contra o servidor local é de verdade).
pub(crate) async fn until(cx: &TestAppContext, timeout: Duration, mut ready: impl FnMut() -> bool) {
    let mut elapsed = Duration::ZERO;
    while !ready() {
        assert!(elapsed < timeout, "condição não chegou em {timeout:?}");
        let step = Duration::from_millis(10).min(timeout - elapsed);
        cx.executor().timer(step).await;
        elapsed += step;
    }
}

/// Os GETs de um caminho (a query vem junto no registro).
fn gets_to(server: &TestServer, prefix: &str) -> Vec<RecordedRequest> {
    server
        .requests()
        .into_iter()
        .filter(|request| request.method == "GET" && request.path.starts_with(prefix))
        .collect()
}

/// O grant guardado no cofre, decodificado do envelope.
fn stored_grant(store: &MemoryStore) -> StoredGrant {
    let raw = store.load(VAULT_KEY).unwrap().unwrap();
    serde_json::from_str(&raw).expect("envelope do grant no cofre")
}

#[gpui_kit::test]
async fn restore_with_valid_grant_signs_in(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let store = Arc::new(MemoryStore::default());
    store.save(VAULT_KEY, &expired_grant_json()).unwrap();
    let server = local_server();
    server.on(
        "POST",
        "/oauth2/token",
        ScriptedResponse::json(200, TOKEN_OK),
    );
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let session = new_session(cx, store.clone(), endpoints(&server));
    session.update(cx, |session, cx| session.restore(cx));

    // Polling com prazo generoso (a restauração passa por `spawn_blocking`
    // do cofre + refresh + `me()` reais): o `cx.condition` tem prazo fixo
    // curto e intermitia sob carga.
    until(cx, Duration::from_secs(30), || {
        session.read_with(cx, |session, _| {
            matches!(session.state(), AuthState::SignedIn { .. })
        })
    })
    .await;
    // A gravação no cofre vem depois da troca de estado: espera o grant
    // novo com o mesmo polling antes das asserções.
    until(cx, Duration::from_secs(30), || {
        stored_grant(&store).grant.access_token == "new-access"
    })
    .await;

    session.read_with(cx, |session, _| {
        assert_eq!(
            session.state(),
            &AuthState::SignedIn {
                user: user(),
                offline: false
            }
        );
        assert!(session.api().is_some(), "API pronta para o catálogo");
        assert_eq!(session.notice(), None);
    });
    // O refresh da restauração persistiu o grant novo no cofre.
    let stored = stored_grant(&store);
    assert_eq!(stored.version, 1);
    assert_eq!(stored.grant.access_token, "new-access");
    assert_eq!(stored.grant.refresh_token, "dev-refresh", "refresh mantido");
    // O me() saiu com o token novo, não com o vencido do cofre.
    let gets = gets_to(&server, "/v1/users/12345678");
    assert_eq!(gets.len(), 1);
    assert_eq!(gets[0].header("authorization"), Some("Bearer new-access"));
}

/// O idioma da interface chega aos pedidos ao TIDAL: com pt-BR o login
/// já pede `locale=pt_BR`, e a troca para inglês passa a pedir `en_US`.
#[gpui_kit::test]
async fn interface_language_reaches_tidal_requests(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let store = Arc::new(MemoryStore::default());
    store.save(VAULT_KEY, &expired_grant_json()).unwrap();
    let server = local_server();
    server.on(
        "POST",
        "/oauth2/token",
        ScriptedResponse::json(200, TOKEN_OK),
    );
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on(
        "GET",
        "/v2/feed/activities",
        ScriptedResponse::json(
            200,
            r#"{"activities":[],"stats":{"totalNotSeenActivities":0}}"#,
        ),
    );
    let session = cx.update(|cx| {
        cx.new(|cx| {
            Session::new(
                SessionDeps {
                    store,
                    settings: Settings {
                        proxy_mode: ProxyMode::Off,
                        language: Some(Locale::PortugueseBrazil.tag().to_string()),
                        ..Settings::default()
                    },
                    endpoints: endpoints(&server),
                    user_agent: "TidalGPUI-test/0.1".into(),
                },
                cx,
            )
        })
    });
    session.update(cx, |session, cx| session.restore(cx));

    cx.condition(&session, |session, _| {
        matches!(session.state(), AuthState::SignedIn { .. })
    })
    .await;

    let api = session.read_with(cx, |session, _| session.api().expect("API logada"));
    let runtime = crate::runtime::runtime();
    runtime.block_on(api.feed()).expect("feed em pt-BR");
    let path = gets_to(&server, "/v2/feed/activities")
        .last()
        .expect("pedido do feed")
        .path
        .clone();
    assert!(path.contains("locale=pt_BR"), "{path}");

    // A troca de idioma vale na hora, sem novo login.
    session.update(cx, |session, _| session.apply_locale(Locale::English));
    runtime.block_on(api.feed()).expect("feed em inglês");
    let path = gets_to(&server, "/v2/feed/activities")
        .last()
        .expect("pedido do feed")
        .path
        .clone();
    assert!(path.contains("locale=en_US"), "{path}");
}

/// A detecção automática: duas falhas seguidas ainda é online; a terceira
/// cai no offline guardado (com a guarda da API ligada) — e um acerto no
/// meio zera a contagem.
#[gpui_kit::test]
async fn repeated_network_failures_trip_offline_and_success_resets(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let store = Arc::new(MemoryStore::default());
    store.save(VAULT_KEY, &expired_grant_json()).unwrap();
    let server = local_server();
    server.on(
        "POST",
        "/oauth2/token",
        ScriptedResponse::json(200, TOKEN_OK),
    );
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let session = new_session(cx, store, endpoints(&server));
    session.update(cx, |session, cx| session.restore(cx));
    cx.condition(&session, |session, _| {
        matches!(session.state(), AuthState::SignedIn { .. })
    })
    .await;

    session.update(cx, |session, _| {
        session.note_network_error();
        session.note_network_error();
    });
    session.read_with(cx, |session, _| {
        assert!(!session.is_offline(), "duas falhas ainda é online");
    });
    // Um acerto no meio zera: mais duas falhas e segue online.
    session.update(cx, |session, _| {
        session.note_network_ok();
        session.note_network_error();
        session.note_network_error();
    });
    session.read_with(cx, |session, _| {
        assert!(!session.is_offline(), "o acerto zerou a contagem");
    });
    session.update(cx, |session, _| session.note_network_error());
    session.read_with(cx, |session, _| {
        assert!(session.is_offline(), "a terceira seguida cai no guardado");
        assert!(
            session.api().is_some_and(|api| api.is_offline()),
            "a guarda da API liga junto"
        );
        match session.state() {
            AuthState::SignedIn {
                user,
                offline: true,
            } => {
                assert_eq!(user.id.0, 12345678, "a conta segue a mesma");
            }
            other => panic!("esperava logado-offline, veio {other:?}"),
        }
    });
}

/// Caída no offline automático, a sessão sonda a rede sozinha e volta; o
/// token renovado depois disso continua indo para o cofre. Com o modo
/// offline ligado à mão, nunca sonda.
#[gpui_kit::test]
async fn an_automatic_offline_session_reconnects_by_itself(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let store = Arc::new(MemoryStore::default());
    store.save(VAULT_KEY, &expired_grant_json()).unwrap();
    let server = local_server();
    server.on(
        "POST",
        "/oauth2/token",
        ScriptedResponse::json(200, TOKEN_OK),
    );
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let session = new_session(cx, store.clone(), endpoints(&server));
    session.update(cx, |session, cx| session.restore(cx));
    cx.condition(&session, |session, _| {
        matches!(session.state(), AuthState::SignedIn { .. })
    })
    .await;
    session.update(cx, |session, cx| {
        for _ in 0..3 {
            session.note_network_error();
        }
        cx.notify();
    });
    session.read_with(cx, |session, _| assert!(session.is_offline()));

    cx.executor().advance_clock(Duration::from_secs(31));
    until(cx, Duration::from_secs(5), || {
        session.read_with(cx, |session, _| !session.is_offline())
    })
    .await;

    // Um 401 depois da volta renova o token e ele é gravado.
    store.delete(VAULT_KEY).unwrap();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(401, r#"{"status":401,"subStatus":11003}"#),
    );
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let api = session.read_with(cx, |session, _| session.api().expect("api"));
    let again = api.clone();
    // A fila de respostas ainda tem a de antes na frente do 401.
    for _ in 0..2 {
        let api = again.clone();
        crate::runtime::spawn(async move { api.me().await })
            .await
            .expect("tarefa")
            .expect("o usuário");
    }
    until(cx, Duration::from_secs(5), || {
        store.load(VAULT_KEY).unwrap().is_some()
    })
    .await;

    // À mão, nenhuma sonda.
    session.update(cx, |session, cx| session.set_offline_mode(true, cx));
    let before = server.requests().len();
    cx.executor().advance_clock(Duration::from_secs(120));
    cx.executor().timer(Duration::from_millis(300)).await;
    session.read_with(cx, |session, _| assert!(session.is_offline()));
    assert_eq!(server.requests().len(), before, "o manual não sonda");
}

#[gpui_kit::test]
async fn restore_without_grant_is_signed_out(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let store = Arc::new(MemoryStore::default());
    let server = local_server();
    let session = new_session(cx, store, endpoints(&server));
    session.update(cx, |session, cx| session.restore(cx));

    cx.condition(&session, |session, _| {
        matches!(session.state(), AuthState::SignedOut { notice: None })
    })
    .await;

    session.read_with(cx, |session, _| {
        assert_eq!(session.state(), &AuthState::SignedOut { notice: None });
        assert!(session.api().is_none());
    });
    assert!(
        server.requests().is_empty(),
        "sem grant no cofre não há rede"
    );
}

#[gpui_kit::test]
async fn restore_rejected_grant_signs_out_and_deletes(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let store = Arc::new(MemoryStore::default());
    store.save(VAULT_KEY, &expired_grant_json()).unwrap();
    let server = local_server();
    server.on(
        "POST",
        "/oauth2/token",
        ScriptedResponse::json(400, r#"{"status":400,"error":"invalid_grant"}"#),
    );
    let session = new_session(cx, store.clone(), endpoints(&server));
    session.update(cx, |session, cx| session.restore(cx));

    cx.condition(&session, |session, _| {
        matches!(session.state(), AuthState::SignedOut { .. })
    })
    .await;

    // O grant recusado sai do cofre: só um novo login resolve.
    assert_eq!(
        store.load(VAULT_KEY).unwrap(),
        None,
        "grant recusado apagado do cofre"
    );
    assert_eq!(server.requests_to("POST", "/oauth2/token").len(), 1);
    assert!(
        server
            .requests()
            .iter()
            .all(|request| request.method != "GET"),
        "me() nem chega a rodar com o refresh recusado"
    );
}

#[gpui_kit::test]
async fn pkce_redirect_signs_in_and_saves_grant(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let store = Arc::new(MemoryStore::default());
    let server = local_server();
    server.on(
        "POST",
        "/oauth2/token",
        ScriptedResponse::json(200, PKCE_TOKEN),
    );
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let session = new_session(cx, store.clone(), endpoints(&server));

    session.update(cx, |session, cx| session.sign_in_pkce(cx));
    let url = session.read_with(cx, |session, _| match session.state() {
        AuthState::AwaitingRedirect { url } => url.clone(),
        other => panic!("esperava AwaitingRedirect, veio {other:?}"),
    });
    assert!(
        url.starts_with("https://login.tidal.com/authorize?response_type=code&"),
        "a URL é a página de login do TIDAL"
    );
    // Sem ecoar a URL na falha: ela leva o client id e o desafio.
    assert!(
        cx.opened_url().as_deref() == Some(url.as_str()),
        "a página de login não abriu no navegador"
    );

    session.update(cx, |session, cx| {
        session.submit_redirect(REDIRECT.to_string(), cx)
    });
    cx.condition(&session, |session, _| {
        matches!(session.state(), AuthState::SignedIn { .. })
    })
    .await;

    // O cofre guarda o grant na chave certa, com o envelope versionado.
    let stored = stored_grant(&store);
    assert_eq!(stored.version, 1);
    assert_eq!(stored.grant.access_token, "pkce-access");
    assert_eq!(stored.grant.refresh_token, "pkce-refresh");
    assert_eq!(stored.grant.country_code, "BR");
    assert_eq!(stored.grant.client_unique_key.len(), 16);
    session.read_with(cx, |session, _| {
        assert_eq!(
            session.state(),
            &AuthState::SignedIn {
                user: user(),
                offline: false
            }
        );
        assert_eq!(session.notice(), None);
    });
}

#[gpui_kit::test]
async fn sign_in_without_keyring_keeps_session_in_memory(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let store = Arc::new(UnavailableStore);
    let server = local_server();
    server.on(
        "POST",
        "/oauth2/token",
        ScriptedResponse::json(200, PKCE_TOKEN),
    );
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let session = new_session(cx, store, endpoints(&server));

    session.update(cx, |session, cx| session.sign_in_pkce(cx));
    session.update(cx, |session, cx| {
        session.submit_redirect(REDIRECT.to_string(), cx)
    });
    cx.condition(&session, |session, _| {
        matches!(session.state(), AuthState::SignedIn { .. })
    })
    .await;

    // Sem cofre: a sessão vale na memória, com o aviso.
    session.read_with(cx, |session, _| {
        assert_eq!(
            session.state(),
            &AuthState::SignedIn {
                user: user(),
                offline: false
            }
        );
        assert!(session.api().is_some(), "sessão viva na memória");
        assert_eq!(
            session.notice(),
            Some(crate::messages::VAULT_SAVE_FAILED.en)
        );
    });
}

#[gpui_kit::test]
async fn late_sign_in_after_cancel_is_dropped(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let store = Arc::new(MemoryStore::default());
    let server = local_server();
    // O /token demora 300 ms: a resposta chega depois do cancelamento.
    server.on(
        "POST",
        "/oauth2/token",
        ScriptedResponse::json(200, PKCE_TOKEN).with_delay(Duration::from_millis(300)),
    );
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let session = new_session(cx, store.clone(), endpoints(&server));

    session.update(cx, |session, cx| session.sign_in_pkce(cx));
    session.update(cx, |session, cx| {
        session.submit_redirect(REDIRECT.to_string(), cx)
    });
    // A requisição do /token sai antes do cancelamento: a resposta é que
    // chega tarde.
    until(cx, Duration::from_secs(2), || {
        !server.requests_to("POST", "/oauth2/token").is_empty()
    })
    .await;
    session.update(cx, |session, cx| session.cancel(cx));
    session.read_with(cx, |session, _| {
        assert_eq!(session.state(), &AuthState::SignedOut { notice: None });
    });

    // Espera a resposta atrasada chegar e ser descartada.
    until(cx, Duration::from_secs(2), || {
        !server.requests_to("POST", "/oauth2/token").is_empty()
    })
    .await;
    cx.executor().timer(Duration::from_millis(600)).await;
    cx.run_until_parked();

    // A resposta atrasada NÃO reabre a sessão nem grava no cofre.
    session.read_with(cx, |session, _| {
        assert_eq!(
            session.state(),
            &AuthState::SignedOut { notice: None },
            "resposta atrasada descartada"
        );
        assert!(session.api().is_none());
    });
    assert_eq!(
        store.load(VAULT_KEY).unwrap(),
        None,
        "nada gravado depois do cancelamento"
    );
    assert_eq!(
        server.requests_to("POST", "/oauth2/token").len(),
        1,
        "a resposta atrasada existiu: o /token foi chamado"
    );
    assert!(
        server
            .requests()
            .iter()
            .all(|request| request.method != "GET"),
        "nenhum me() depois do cancelamento"
    );
}

#[gpui_kit::test]
async fn a_start_without_network_enters_the_offline_session(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let store = Arc::new(MemoryStore::default());
    store.save(VAULT_KEY, &expired_grant_json()).unwrap();
    // Porta sem nada em 127.0.0.1: rede fora sem tocar o TIDAL de verdade.
    let endpoints = Endpoints {
        auth: "http://127.0.0.1:1/oauth2".to_string(),
        v1: "http://127.0.0.1:1/v1".to_string(),
        ..Endpoints::default()
    };
    let session = new_session(cx, store.clone(), endpoints);
    session.update(cx, |session, cx| session.restore(cx));

    cx.condition(&session, |session, _| {
        matches!(session.state(), AuthState::SignedIn { offline: true, .. })
    })
    .await;

    session.read_with(cx, |session, _| {
        match session.state() {
            AuthState::SignedIn {
                user,
                offline: true,
            } => {
                assert_eq!(
                    user.id.0, 12345678,
                    "a conta vem do grant guardado, sem rede"
                );
            }
            other => panic!("esperava logado-offline, veio {other:?}"),
        }
        assert!(session.is_offline());
        assert!(session.api().is_some(), "a API existe, guardada");
    });
    // Rede fora não diz nada sobre o grant: ele fica no cofre, intacto.
    let stored = stored_grant(&store);
    assert_eq!(stored.grant.access_token, "stale-access");
    assert_eq!(stored.grant.refresh_token, "dev-refresh");
}

/// Um grant que o TIDAL recusa de verdade (401 de token inválido no
/// `me()`) continua deslogando — com o cofre limpo — em vez de cair no
/// offline.
#[gpui_kit::test]
async fn a_refused_grant_still_signs_out(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let store = Arc::new(MemoryStore::default());
    // Grant ainda válido (sem refresh no caminho): o `me()` é quem recusa.
    let fresh = expired_grant_json().replace("\"expires_at\":1", "\"expires_at\":9999999999");
    store.save(VAULT_KEY, &fresh).unwrap();
    let server = local_server();
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(
            401,
            r#"{"status":401,"subStatus":11001,"userMessage":"Token is invalid"}"#,
        ),
    );
    let session = new_session(cx, store.clone(), endpoints(&server));
    session.update(cx, |session, cx| session.restore(cx));

    cx.condition(&session, |session, _| {
        matches!(session.state(), AuthState::SignedOut { .. })
    })
    .await;

    session.read_with(cx, |session, _| {
        assert_eq!(session.state(), &AuthState::SignedOut { notice: None });
        assert!(!session.is_offline(), "recusa não é offline");
        assert!(session.api().is_none());
    });
    assert_eq!(
        store.load(VAULT_KEY).unwrap(),
        None,
        "grant recusado apagado do cofre"
    );
    assert!(
        !gets_to(&server, "/v1/users/12345678").is_empty(),
        "a recusa veio do me() de verdade, não de um atalho offline"
    );
}

#[gpui_kit::test]
async fn late_vault_save_after_sign_out_is_dropped(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let store = Arc::new(GatedStore::default());
    let server = local_server();
    server.on(
        "POST",
        "/oauth2/token",
        ScriptedResponse::json(200, PKCE_TOKEN),
    );
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let session = new_session(cx, store.clone(), endpoints(&server));

    session.update(cx, |session, cx| session.sign_in_pkce(cx));
    session.update(cx, |session, cx| {
        session.submit_redirect(REDIRECT.to_string(), cx)
    });
    // A gravação do login entra no cofre e trava, em pleno voo.
    until(cx, Duration::from_secs(2), || store.saves() >= 1).await;

    // O usuário sai: `SignedOut` na hora.
    session.update(cx, |session, cx| session.sign_out(cx));
    session.read_with(cx, |session, _| {
        assert_eq!(session.state(), &AuthState::SignedOut { notice: None });
        assert!(session.api().is_none());
    });

    // Um tique deixa o fluxo do sign_out chegar ao cofre: sem a trava, o
    // apagamento corre POR BAIXO da gravação em voo e termina antes dela
    // (o bug); com a trava, ele espera na fila.
    cx.run_until_parked();
    cx.executor().timer(Duration::from_millis(150)).await;

    // Solta a gravação atrasada e espera ela terminar: sem a trava ela
    // cai POR CIMA do apagamento que já rodou (o bug); com a trava, o
    // apagamento do sign_out é quem fecha a fila.
    store.release();
    until(cx, Duration::from_secs(2), || store.saves_done() >= 1).await;
    until(cx, Duration::from_secs(2), || store.deletes() >= 1).await;
    assert!(
        store.load(VAULT_KEY).unwrap().is_none(),
        "a gravação atrasada não pode ressuscitar o login apagado"
    );
    session.read_with(cx, |session, _| {
        assert_eq!(session.state(), &AuthState::SignedOut { notice: None });
    });
}

#[gpui_kit::test]
async fn sign_out_deletes_grant_and_calls_logout(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let store = Arc::new(MemoryStore::default());
    store.save(VAULT_KEY, &expired_grant_json()).unwrap();
    let server = local_server();
    server.on(
        "POST",
        "/oauth2/token",
        ScriptedResponse::json(200, TOKEN_OK),
    );
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    server.on("POST", "/v1/logout", ScriptedResponse::json(200, "{}"));
    let session = new_session(cx, store.clone(), endpoints(&server));
    session.update(cx, |session, cx| session.restore(cx));
    cx.condition(&session, |session, _| {
        matches!(session.state(), AuthState::SignedIn { .. })
    })
    .await;

    session.update(cx, |session, cx| session.sign_out(cx));
    // Sai na hora (UI otimista): sem API, sem usuário.
    session.read_with(cx, |session, _| {
        assert_eq!(session.state(), &AuthState::SignedOut { notice: None });
        assert!(session.api().is_none());
    });

    // O logout no TIDAL e a limpeza do cofre acontecem fora da UI.
    until(cx, Duration::from_secs(2), || {
        server.requests_to("POST", "/v1/logout").len() == 1
            && store.load(VAULT_KEY).unwrap().is_none()
    })
    .await;
    let logouts = server.requests_to("POST", "/v1/logout");
    assert_eq!(
        logouts[0].header("authorization"),
        Some("Bearer new-access"),
        "o logout saiu com o token vivo da sessão"
    );
}

#[gpui_kit::test]
async fn device_code_signs_in_after_approval(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let store = Arc::new(MemoryStore::default());
    let server = local_server();
    server.on(
        "POST",
        "/oauth2/device_authorization",
        ScriptedResponse::json(200, DEVICE_AUTH),
    );
    server.on(
        "POST",
        "/oauth2/token",
        ScriptedResponse::json(200, TOKEN_OK),
    );
    server.on(
        "GET",
        "/v1/users/12345678",
        ScriptedResponse::json(200, USER_JSON),
    );
    let session = new_session(cx, store.clone(), endpoints(&server));

    session.update(cx, |session, cx| session.sign_in_device(cx));
    cx.condition(&session, |session, _| {
        matches!(
            session.state(),
            AuthState::AwaitingDevice { user_code, verification_uri }
                if user_code == "ABCD-1234"
                    && verification_uri == "https://link.tidal.com/ABCD-1234"
        )
    })
    .await;

    // A sonda aprova no primeiro tiro (interval de 1 s) e o login completa.
    cx.condition(&session, |session, _| {
        matches!(session.state(), AuthState::SignedIn { .. })
    })
    .await;
    let stored = stored_grant(&store);
    assert_eq!(stored.grant.access_token, "new-access");
    session.read_with(cx, |session, _| {
        assert_eq!(
            session.state(),
            &AuthState::SignedIn {
                user: user(),
                offline: false
            }
        );
    });
}

#[gpui_kit::test]
async fn device_cancel_stops_the_poll(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let store = Arc::new(MemoryStore::default());
    let server = local_server();
    server.on(
        "POST",
        "/oauth2/device_authorization",
        ScriptedResponse::json(200, DEVICE_AUTH),
    );
    // A aprovação nunca chega: sem cancelamento, a sonda ia a cada 1 s.
    server.on(
        "POST",
        "/oauth2/token",
        ScriptedResponse::json(400, r#"{"status":400,"error":"authorization_pending"}"#),
    );
    let session = new_session(cx, store, endpoints(&server));

    session.update(cx, |session, cx| session.sign_in_device(cx));
    cx.condition(&session, |session, _| {
        matches!(session.state(), AuthState::AwaitingDevice { .. })
    })
    .await;
    session.update(cx, |session, cx| session.cancel(cx));

    // Cancelado antes da primeira sonda (1 s): nenhuma vai ao /token.
    cx.executor().timer(Duration::from_millis(1500)).await;
    cx.run_until_parked();
    assert!(
        server.requests_to("POST", "/oauth2/token").is_empty(),
        "a sonda morreu com o cancelamento"
    );
    session.read_with(cx, |session, _| {
        assert_eq!(session.state(), &AuthState::SignedOut { notice: None });
    });
}
