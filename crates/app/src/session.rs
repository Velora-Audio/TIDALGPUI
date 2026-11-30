//! A sessão TIDAL do app: login (device code e PKCE com a URL colada),
//! restauração do cofre do sistema ao abrir, logout e o guarda de gerações
//! que descarta respostas atrasadas.
//!
//! A rede nunca roda na thread da UI: cada operação larga o trabalho no
//! runtime tokio estático ([`crate::runtime`]), a UI aguarda o
//! `JoinHandle` num `cx.spawn` e aplica o resultado na entidade via
//! `WeakEntity::update` + `cx.notify` — a ponte de
//! `GPUI-KIT/website/docs/task.md`. Nada de GPUI é tocado dentro do
//! runtime tokio.
//!
//! O grant carrega segredos: nunca em `Debug`, log ou mensagem de teste.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use desktop_platform::secrets::SecretStore;
use gpui_kit::{Context, EventEmitter, Task};
use serde::{Deserialize, Serialize};
use tidalgpui_model as model;
use tidalgpui_tidal::api::TidalApi;
use tidalgpui_tidal::auth::{
    AuthError, PkceLogin, TidalGrant, device_poll, device_start, logout, parse_redirect,
    pkce_begin, pkce_finish,
};
#[cfg(test)]
use tidalgpui_tidal::config::ClientIds;
use tidalgpui_tidal::config::{ClientConfig, Endpoints};
use tidalgpui_tidal::error::ApiError;
use tidalgpui_tidal::http::{build_client, build_download_client};
use tidalgpui_tidal::tokens::{PersistGrant, Tokens};

use crate::error_text::{api_error_text, auth_error_text};
use crate::i18n::Locale;
use crate::messages;
use crate::settings::Settings;

/// Chave do grant no cofre do sistema.
pub(crate) const VAULT_KEY: &str = "tidal-grant";
/// Versão do envelope do grant no cofre.
const STORE_VERSION: u32 = 1;
/// Falhas de rede seguidas até a sessão cair no offline automático.
const AUTO_OFFLINE_AFTER: u32 = 3;
/// De quanto em quanto tempo a sessão sem rede (não a do modo ligado à mão)
/// sonda se ela voltou.
const RECONNECT_EVERY: Duration = Duration::from_secs(30);

/// Onde a sessão está no fluxo de login.
///
/// O `Debug` manual esconde a URL do PKCE (leva o client id e o desafio).
#[derive(PartialEq)]
pub enum AuthState {
    /// Restaurando o login do cofre ao abrir o app.
    Restoring,
    /// Sem sessão; `notice` opcional explica por quê.
    SignedOut { notice: Option<String> },
    /// Login por device code: mostre o código e o endereço.
    AwaitingDevice {
        user_code: String,
        verification_uri: String,
    },
    /// Login PKCE: a página aberta no navegador; o usuário cola o endereço final.
    AwaitingRedirect { url: String },
    /// Falando com o TIDAL.
    Connecting,
    /// Logado.
    SignedIn { user: model::User, offline: bool },
}

impl std::fmt::Debug for AuthState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Restoring => f.debug_struct("Restoring").finish(),
            Self::SignedOut { notice } => {
                f.debug_struct("SignedOut").field("notice", notice).finish()
            }
            Self::AwaitingDevice {
                user_code,
                verification_uri,
            } => f
                .debug_struct("AwaitingDevice")
                .field("user_code", user_code)
                .field("verification_uri", verification_uri)
                .finish(),
            // A URL leva client id e desafio: nunca sai no Debug.
            Self::AwaitingRedirect { .. } => {
                f.debug_struct("AwaitingRedirect").finish_non_exhaustive()
            }
            Self::Connecting => f.debug_struct("Connecting").finish(),
            Self::SignedIn { user, offline } => f
                .debug_struct("SignedIn")
                .field("user", user)
                .field("offline", offline)
                .finish(),
        }
    }
}

/// Um login PKCE ("Max") acabou de entrar. Restaurar o login guardado não
/// emite.
pub struct MaxSignIn;

impl EventEmitter<MaxSignIn> for Session {}

/// O que a sessão precisa para existir.
pub struct SessionDeps {
    /// O cofre do sistema (em produção, `KeyringStore::new("tidalgpui")`).
    pub store: Arc<dyn SecretStore>,
    /// Configurações do app (ids de cliente TIDAL e proxy).
    pub settings: Settings,
    /// Endpoints da API (padrão: produção; os testes apontam ao servidor local).
    pub endpoints: Endpoints,
    /// User-Agent do cliente HTTP.
    pub user_agent: String,
}

/// A sessão TIDAL, entidade GPUI observada pela UI.
///
/// Sem `Debug` de propósito: carrega o access token do logout.
pub struct Session {
    state: AuthState,
    /// Aviso que acompanha `SignedIn` (cofre indisponível ao salvar).
    notice: Option<String>,
    deps: SessionDeps,
    /// Cliente HTTP; `None` quando o proxy das configurações é inválido (não
    /// há fallback em conexão direta).
    http: Option<reqwest::Client>,
    /// O cliente dos downloads (sem prazo total), com o mesmo proxy.
    download_http: Option<reqwest::Client>,
    /// A API da sessão logada.
    api: Option<Arc<TidalApi>>,
    /// O access token vivo, para o logout. Segredo: nunca imprimir.
    access_token: Option<String>,
    /// Geração corrente: cada operação do usuário incrementa; respostas de
    /// gerações antigas são descartadas.
    generation: u64,
    /// A mesma geração, visível às tarefas tokio: nada toca o cofre depois
    /// de cancelar ou sair.
    live_generation: Arc<AtomicU64>,
    /// Cancela a sonda do device code.
    cancel: Option<tokio::sync::watch::Sender<bool>>,
    /// O login PKCE em andamento (verifier e `client_unique_key`).
    login: Option<PkceLogin>,
    /// O resultado de cada gravação no cofre vinda do refresh.
    vault_tx: tokio::sync::mpsc::UnboundedSender<VaultStatus>,
    /// Modo offline manual (o ajuste `offline_mode`): ligado, a sessão não
    /// faz nenhuma requisição — resolve do que está guardado.
    manual_offline: bool,
    /// Offline pela detecção (falhas de rede repetidas): sai na `reconnect`
    /// quando uma sonda vinga.
    auto_offline: bool,
    /// Falhas de rede seguidas observadas nesta sessão; no limite, liga o
    /// automático.
    net_failures: u32,
    /// A ÚNICA trava do cofre: gravações e apagamentos em série, com a
    /// conferência da geração dentro dela — nenhuma gravação atrasada
    /// passa por cima de um apagamento.
    vault_lock: Arc<tokio::sync::Mutex<()>>,
    _vault_drain: Task<()>,
    /// A ponte da operação corrente.
    _task: Option<Task<()>>,
    /// O relógio das sondas de volta da rede.
    _probe: Task<()>,
}

/// Como o cofre respondeu à última gravação vinda do refresh.
enum VaultStatus {
    Saved,
    Failed,
}

/// O resultado de uma gravação no cofre, conferida dentro da trava.
enum VaultWrite {
    Saved,
    /// O cofre recusou (indisponível, verificação): vira aviso, não pânico.
    Failed,
    /// A geração passou dentro da trava: não escreve.
    Stale,
}

/// O que um fluxo de rede resolveu, pronto para aplicar na entidade.
enum Outcome {
    /// Sessão estabelecida: API viva, usuário e o token do logout.
    SignedIn {
        api: Arc<TidalApi>,
        user: model::User,
        /// Segredo: nunca imprimir.
        token: String,
        vault_save_failed: bool,
    },
    /// Logado sem rede: a API existe mas a guarda recusa tudo; o usuário
    /// vem do grant guardado (sem nome) e o token do logout não foi
    /// buscado (pediria rede) — sair não avisa o TIDAL.
    SignedInOffline {
        api: Arc<TidalApi>,
        user: model::User,
    },
    /// Sem sessão; o cofre já foi tratado pelo fluxo.
    SignedOut { notice: Option<String> },
    /// A geração envelheceu antes de tocar o cofre: nada a aplicar.
    Abandoned,
}

/// O que uma tarefa de rede leva: o mesmo contexto para todas as fases.
struct FlowCtx {
    store: Arc<dyn SecretStore>,
    /// A trava que serializa toda mutação do cofre (gravar e apagar).
    lock: Arc<tokio::sync::Mutex<()>>,
    http: reqwest::Client,
    download_http: Option<reqwest::Client>,
    ep: Endpoints,
    vault_tx: tokio::sync::mpsc::UnboundedSender<VaultStatus>,
    live: Arc<AtomicU64>,
    era: u64,
    /// O manual pedia offline ao restaurar: entra guardado sem rede.
    manual_offline: bool,
    /// O idioma dos pedidos ao TIDAL (`locale`), do idioma da interface
    /// quando o fluxo começou.
    locale_tag: String,
}

impl Session {
    /// A sessão a partir das dependências; o estado inicial é `SignedOut`
    /// até [`Session::restore`] (chamado ao abrir o app).
    pub fn new(deps: SessionDeps, cx: &mut Context<Self>) -> Session {
        let http = build_client(&deps.settings.http_config(&deps.user_agent));
        let (http, proxy_notice) = match http {
            Ok(http) => (Some(http), None),
            Err(error) => {
                // Proxy inválido nas configurações: sem cliente HTTP nada
                // funciona — e nunca uma conexão direta que ninguém pediu.
                log::warn!("cliente HTTP não montou (confira o proxy): {error}");
                (None, Some(messages::PROXY_INVALID.text().to_string()))
            }
        };
        // Mesmo proxy: se este não montar, os downloads usam o da API.
        let download_http =
            build_download_client(&deps.settings.http_config(&deps.user_agent)).ok();
        let (vault_tx, mut vault_rx) = tokio::sync::mpsc::unbounded_channel();
        // O refresh grava no cofre a partir do runtime; o resultado chega
        // aqui e vira aviso enquanto a sessão estiver `SignedIn`.
        let vault_drain = cx.spawn(async move |this, cx| {
            while let Some(status) = vault_rx.recv().await {
                _ = this.update(cx, |session, cx| {
                    if !matches!(session.state, AuthState::SignedIn { .. }) {
                        return;
                    }
                    session.notice = match status {
                        VaultStatus::Saved => None,
                        VaultStatus::Failed => Some(messages::VAULT_SAVE_FAILED.text().to_string()),
                    };
                    cx.notify();
                });
            }
        });
        let probe = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(RECONNECT_EVERY).await;
                if this
                    .update(cx, |session, cx| session.reconnect(cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        Session {
            state: AuthState::SignedOut {
                notice: proxy_notice.clone(),
            },
            notice: None,
            manual_offline: deps.settings.offline_mode,
            auto_offline: false,
            net_failures: 0,
            deps,
            http,
            download_http,
            api: None,
            access_token: None,
            generation: 0,
            live_generation: Arc::new(AtomicU64::new(0)),
            cancel: None,
            login: None,
            vault_tx,
            vault_lock: Arc::new(tokio::sync::Mutex::new(())),
            _vault_drain: vault_drain,
            _task: None,
            _probe: probe,
        }
    }

    /// O cofre de segredos (os Ajustes guardam o segredo do cliente nele).
    pub(crate) fn secret_store(&self) -> Arc<dyn SecretStore> {
        self.deps.store.clone()
    }

    /// Troca os ids de cliente vindos dos Ajustes (o segredo mora no cofre;
    /// vem na memória): vale nos próximos logins novos.
    pub fn apply_client_ids(
        &mut self,
        settings: &Settings,
        secret: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.deps.settings.tidal_client_id = settings.tidal_client_id.clone();
        self.deps.settings.tidal_pkce_client_id = settings.tidal_pkce_client_id.clone();
        self.deps.settings.tidal_client_secret = secret;
        cx.notify();
    }

    /// Troca o proxy na tela de login: os clientes HTTP renascem. Um proxy
    /// inválido deixa a sessão sem cliente, nunca em conexão direta.
    pub fn apply_proxy(&mut self, settings: &Settings, cx: &mut Context<Self>) {
        self.deps.settings.proxy_mode = settings.proxy_mode;
        self.deps.settings.proxy_host = settings.proxy_host.clone();
        self.deps.settings.proxy_port = settings.proxy_port;
        self.deps.settings.proxy_username = settings.proxy_username.clone();
        let config = self.deps.settings.http_config(&self.deps.user_agent);
        let notice = match build_client(&config) {
            Ok(http) => {
                self.http = Some(http);
                None
            }
            Err(error) => {
                log::warn!("cliente HTTP não montou (confira o proxy): {error}");
                self.http = None;
                Some(messages::PROXY_INVALID.text().to_string())
            }
        };
        self.download_http = build_download_client(&config).ok();
        if matches!(self.state, AuthState::SignedOut { .. }) {
            self.state = AuthState::SignedOut { notice };
        }
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn proxy_mode(&self) -> crate::settings::ProxyMode {
        self.deps.settings.proxy_mode
    }

    /// Os ids de cliente que os próximos logins novos usam (o segredo vem
    /// da memória, do cofre).
    #[cfg(test)]
    pub(crate) fn client_ids_for_test(&self) -> ClientIds {
        self.deps.settings.client_ids()
    }

    /// O estado atual do fluxo de sessão.
    pub fn state(&self) -> &AuthState {
        &self.state
    }

    /// O aviso vigente: no `SignedOut` é o aviso do estado; no `SignedIn`,
    /// o do cofre que falhou ao guardar o login.
    pub fn notice(&self) -> Option<&str> {
        match &self.state {
            AuthState::SignedOut { notice } => notice.as_deref(),
            _ => self.notice.as_deref(),
        }
    }

    /// A API TIDAL da sessão logada (para o catálogo).
    #[allow(dead_code)] // o catálogo (próxima fase) é quem chama a API da sessão
    pub fn api(&self) -> Option<Arc<TidalApi>> {
        self.api.clone()
    }

    /// Logado sem rede: a sessão resolve do que está guardado (F6/T9).
    pub fn is_offline(&self) -> bool {
        matches!(self.state, AuthState::SignedIn { offline: true, .. })
    }

    /// A guarda vale quando o manual ou o automático pedem (só faz efeito
    /// com API na mão — sem login não há o que guardar).
    fn offline_effective(&self) -> bool {
        self.manual_offline || self.auto_offline
    }

    /// Reflete o offline vigente na guarda da API da sessão.
    fn apply_offline_guard(&self) {
        if let Some(api) = &self.api {
            api.set_offline_mode(self.offline_effective());
        }
    }

    /// Aplica o idioma da interface aos pedidos ao TIDAL: vale na hora
    /// para os próximos pedidos. A shell o chama na troca de idioma (e
    /// quando uma sessão nova entra) e refaz as páginas em cache já no
    /// idioma novo.
    pub fn apply_locale(&self, locale: Locale) {
        if let Some(api) = &self.api {
            api.set_locale(locale.tidal_tag());
        }
    }

    /// Põe o `SignedIn` no offline dado (sem login, nada a pôr). Devolve se
    /// mudou (quem chama avisa).
    fn set_signed_offline(&mut self, offline: bool) -> bool {
        if !matches!(self.state, AuthState::SignedIn { .. }) {
            return false;
        }
        if let AuthState::SignedIn {
            offline: current, ..
        } = &mut self.state
        {
            if *current == offline {
                return false;
            }
            *current = offline;
        }
        self.net_failures = 0;
        self.apply_offline_guard();
        true
    }

    /// O interruptor manual (a página de Downloads e o "Go online" do
    /// aviso): ligar derruba a sessão no offline guardado; desligar sonda a rede antes
    /// de voltar.
    pub fn set_offline_mode(&mut self, offline: bool, cx: &mut Context<Self>) {
        if self.manual_offline == offline {
            return;
        }
        self.manual_offline = offline;
        if offline {
            if self.set_signed_offline(true) {
                cx.notify();
            }
        } else {
            self.reconnect(cx);
        }
    }

    /// Uma resposta de rede chegou: zera as falhas seguidas (o automático
    /// só cai depois de [`AUTO_OFFLINE_AFTER`] falhas em sequência).
    pub fn note_network_ok(&mut self) {
        self.net_failures = 0;
    }

    /// A rede falhou (`Network`, ou a guarda): na terceira seguida, a
    /// sessão cai no offline automático — a fila e a conta seguem. Devolve
    /// se mudou (quem chama avisa).
    pub fn note_network_error(&mut self) -> bool {
        self.net_failures = self.net_failures.saturating_add(1);
        if self.net_failures >= AUTO_OFFLINE_AFTER && !self.auto_offline {
            self.auto_offline = true;
            return self.set_signed_offline(true);
        }
        false
    }

    /// Sonda a rede para sair do offline: a guarda abre para o `me()` e o
    /// resultado decide — vingou, online (a não ser com o manual ligado);
    /// rede fora, segue guardado; grant recusado, desloga.
    pub fn reconnect(&mut self, cx: &mut Context<Self>) {
        if self.manual_offline || !matches!(self.state, AuthState::SignedIn { offline: true, .. }) {
            return;
        }
        let Some(api) = self.api.clone() else {
            return;
        };
        // A mesma geração: a sessão é a mesma, e uma geração nova faria o
        // cofre recusar os próximos tokens desta API.
        let era = self.generation;
        api.set_offline_mode(false);
        let store = self.deps.store.clone();
        let lock = self.vault_lock.clone();
        let live = self.live_generation.clone();
        self._task = Some(cx.spawn(async move |this, cx| {
            let user = crate::runtime::spawn({
                let api = api.clone();
                async move { api.me().await }
            })
            .await;
            _ = this.update(cx, |session, cx| {
                if session.generation != era {
                    api.set_offline_mode(true);
                    return;
                }
                match user {
                    Ok(Ok(user)) => {
                        session.auto_offline = false;
                        session.net_failures = 0;
                        api.set_offline_mode(session.manual_offline);
                        if !session.manual_offline
                            && let AuthState::SignedIn { offline, .. } = &mut session.state
                        {
                            *offline = false;
                        }
                        if let AuthState::SignedIn { user: current, .. } = &mut session.state {
                            *current = user;
                        }
                        cx.notify();
                    }
                    Ok(Err(ApiError::SignInExpired)) => {
                        session.settle(era, Outcome::SignedOut { notice: None }, cx);
                        let live = live.clone();
                        let store = store.clone();
                        let lock = lock.clone();
                        crate::runtime::spawn(async move {
                            vault_delete(&store, &lock, &live, era).await;
                        });
                    }
                    Ok(Err(_)) | Err(_) => {
                        api.set_offline_mode(true);
                    }
                }
            });
        }));
    }

    /// Abre uma nova geração: cancela a sonda anterior e devolve o número
    /// que guia as respostas deste fluxo.
    fn begin(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.live_generation
            .store(self.generation, Ordering::SeqCst);
        if let Some(cancel) = self.cancel.take() {
            let _ = cancel.send(true);
        }
        self.generation
    }

    /// O contexto que toda tarefa de rede da operação corrente leva.
    fn flow_ctx(&self, era: u64) -> FlowCtx {
        FlowCtx {
            store: self.deps.store.clone(),
            lock: self.vault_lock.clone(),
            http: self
                .http
                .clone()
                .expect("operação de sessão sem cliente HTTP"),
            download_http: self.download_http.clone(),
            ep: self.deps.endpoints.clone(),
            vault_tx: self.vault_tx.clone(),
            live: self.live_generation.clone(),
            era,
            manual_offline: self.manual_offline,
            locale_tag: self.deps.settings.locale().tidal_tag().to_string(),
        }
    }

    /// Restaura o login guardado no cofre ao abrir o app. Com o manual
    /// ligado (ou sem rede e com grant válido), entra logado-offline em
    /// vez de cair no login.
    pub fn restore(&mut self, cx: &mut Context<Self>) {
        if self.http.is_none() {
            log::warn!("restauração sem cliente HTTP (proxy inválido?)");
            return;
        }
        let era = self.begin();
        self.login = None;
        self.state = AuthState::Restoring;
        cx.notify();
        let ctx = self.flow_ctx(era);
        let store = self.deps.store.clone();
        self._task = Some(cx.spawn(async move |this, cx| {
            // O segredo do cliente mora no cofre, não no `settings.json`:
            // ele é lido para a memória antes de qualquer login novo.
            let secret = crate::runtime::spawn(async move {
                tokio::task::spawn_blocking(move || {
                    crate::settings::Settings::load_client_secret(&*store)
                })
                .await
                .ok()
                .flatten()
            })
            .await
            .ok()
            .flatten();
            _ = this.update(cx, |session, _| {
                session.deps.settings.tidal_client_secret = secret;
            });
            let outcome = crate::runtime::spawn(async move { restore_flow(ctx).await })
                .await
                .unwrap_or_else(|_| crashed());
            _ = this.update(cx, |session, cx| session.settle(era, outcome, cx));
        }));
    }

    /// Login por device code: pede o código, mostra-o e sonda até aprovar.
    pub fn sign_in_device(&mut self, cx: &mut Context<Self>) {
        if self.http.is_none() {
            log::warn!("login por device sem cliente HTTP (proxy inválido?)");
            return;
        }
        let era = self.begin();
        self.login = None;
        self.state = AuthState::Connecting;
        cx.notify();
        let ctx = self.flow_ctx(era);
        let cfg = ClientConfig::device(&self.deps.settings.client_ids());
        // O cancelamento da sonda viaja no watch; `cancel` guarda o remetente.
        let (cancel, cancelled) = tokio::sync::watch::channel(false);
        self.cancel = Some(cancel);
        self._task = Some(cx.spawn(async move |this, cx| {
            let FlowCtx {
                store,
                lock,
                http,
                download_http,
                ep,
                vault_tx,
                live,
                era,
                manual_offline,
                locale_tag,
            } = ctx;
            // Fase 1: pedir o código de dispositivo.
            let start = crate::runtime::spawn({
                let http = http.clone();
                let ep = ep.clone();
                let cfg = cfg.clone();
                async move { device_start(&http, &ep, &cfg).await }
            });
            let device = match start.await {
                Ok(Ok(device)) => device,
                Ok(Err(error)) => {
                    _ = this.update(cx, |session, cx| {
                        session.settle(era, auth_error_outcome(error), cx)
                    });
                    return;
                }
                Err(_) => {
                    _ = this.update(cx, |session, cx| session.settle(era, crashed(), cx));
                    return;
                }
            };
            // Fase 2: mostrar o código enquanto a sonda corre.
            let shown = this
                .update(cx, |session, cx| {
                    if session.generation != era {
                        return false;
                    }
                    session.state = AuthState::AwaitingDevice {
                        user_code: device.user_code.clone(),
                        verification_uri: device.verification_uri.clone(),
                    };
                    cx.notify();
                    true
                })
                .unwrap_or(false);
            if !shown {
                // A geração passou (ou a entidade sumiu): a sonda morre
                // sozinha, com o receptor caindo fora em cima.
                return;
            }
            // Fase 3: sondar até o usuário aprovar (o cancel vem no watch).
            let poll = crate::runtime::spawn({
                let http = http.clone();
                let ep = ep.clone();
                let cfg = cfg.clone();
                async move { device_poll(&http, &ep, &cfg, &device, cancelled).await }
            });
            let grant = match poll.await {
                Ok(Ok(grant)) => grant,
                Ok(Err(error)) => {
                    _ = this.update(cx, |session, cx| {
                        session.settle(era, auth_error_outcome(error), cx)
                    });
                    return;
                }
                Err(_) => {
                    _ = this.update(cx, |session, cx| session.settle(era, crashed(), cx));
                    return;
                }
            };
            // Fase 4: aprovado — a mesma sequência do PKCE depois do grant.
            _ = this.update(cx, |session, cx| {
                if session.generation == era {
                    session.state = AuthState::Connecting;
                    cx.notify();
                }
            });
            let outcome = crate::runtime::spawn(async move {
                establish(
                    FlowCtx {
                        store,
                        lock,
                        http,
                        download_http,
                        ep,
                        vault_tx,
                        live,
                        era,
                        manual_offline,
                        locale_tag,
                    },
                    GrantOrigin::New,
                    grant,
                )
                .await
            })
            .await
            .unwrap_or_else(|_| crashed());
            _ = this.update(cx, |session, cx| session.settle(era, outcome, cx));
        }));
    }

    /// Login PKCE: abre a página do TIDAL no navegador.
    pub fn sign_in_pkce(&mut self, cx: &mut Context<Self>) {
        if self.http.is_none() {
            log::warn!("login PKCE sem cliente HTTP (proxy inválido?)");
            return;
        }
        let _era = self.begin();
        let cfg = ClientConfig::pkce(&self.deps.settings.client_ids());
        let login = pkce_begin(&cfg);
        cx.open_url(&login.url);
        self.state = AuthState::AwaitingRedirect {
            url: login.url.clone(),
        };
        self.login = Some(login);
        cx.notify();
    }

    /// Troca o endereço colado do navegador pelo grant.
    pub fn submit_redirect(&mut self, input: String, cx: &mut Context<Self>) {
        if self.http.is_none() {
            log::warn!("login PKCE sem cliente HTTP (proxy inválido?)");
            return;
        }
        let era = self.begin();
        // O parse é local, sem rede: endereço sem código volta ao login
        // com o aviso certo.
        let code = match parse_redirect(&input) {
            Ok(code) => code,
            Err(error) => {
                self.state = AuthState::SignedOut {
                    notice: Some(auth_error_text(&error)),
                };
                cx.notify();
                return;
            }
        };
        let Some(login) = self.login.take() else {
            // Sem login PKCE em andamento: começa de novo no estado abaixo.
            self.state = AuthState::SignedOut { notice: None };
            cx.notify();
            return;
        };
        self.state = AuthState::Connecting;
        cx.notify();
        let ctx = self.flow_ctx(era);
        let cfg = ClientConfig::pkce(&self.deps.settings.client_ids());
        self._task = Some(cx.spawn(async move |this, cx| {
            let FlowCtx {
                store,
                lock,
                http,
                download_http,
                ep,
                vault_tx,
                live,
                era,
                manual_offline,
                locale_tag,
            } = ctx;
            // O código vira grant no endpoint de token.
            let finish = crate::runtime::spawn({
                let http = http.clone();
                let ep = ep.clone();
                async move { pkce_finish(&http, &ep, &cfg, &login, &code).await }
            });
            let grant = match finish.await {
                Ok(Ok(grant)) => grant,
                Ok(Err(error)) => {
                    _ = this.update(cx, |session, cx| {
                        session.settle(era, auth_error_outcome(error), cx)
                    });
                    return;
                }
                Err(_) => {
                    _ = this.update(cx, |session, cx| session.settle(era, crashed(), cx));
                    return;
                }
            };
            let outcome = crate::runtime::spawn(async move {
                establish(
                    FlowCtx {
                        store,
                        lock,
                        http,
                        download_http,
                        ep,
                        vault_tx,
                        live,
                        era,
                        manual_offline,
                        locale_tag,
                    },
                    GrantOrigin::New,
                    grant,
                )
                .await
            })
            .await
            .unwrap_or_else(|_| crashed());
            _ = this.update(cx, |session, cx| {
                session.settle(era, outcome, cx);
                if session.generation == era && matches!(session.state, AuthState::SignedIn { .. })
                {
                    cx.emit(MaxSignIn);
                }
            });
        }));
    }

    /// Cancela o login em andamento; a resposta que chegar depois é
    /// descartada pelo guarda de gerações (a ponte segue até o fim e o
    /// resultado velho nunca é aplicado).
    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        let _era = self.begin();
        self.login = None;
        self.state = AuthState::SignedOut { notice: None };
        cx.notify();
    }

    /// Sai: limpa a sessão na hora, avisa o TIDAL e apaga o cofre.
    pub fn sign_out(&mut self, cx: &mut Context<Self>) {
        let era = self.begin();
        self.login = None;
        self.api = None;
        let token = self.access_token.take();
        self.notice = None;
        self.state = AuthState::SignedOut { notice: None };
        cx.notify();
        // O logout no TIDAL é esforço melhor; o cofre é apagado de todo jeito.
        // Sem cliente HTTP (proxy inválido), só o cofre é limpo.
        let store = self.deps.store.clone();
        let lock = self.vault_lock.clone();
        let http = self.http.clone();
        let ep = self.deps.endpoints.clone();
        let live = self.live_generation.clone();
        self._task = Some(cx.spawn(async move |_this, _cx| {
            let _ = crate::runtime::spawn(async move {
                if let (Some(http), Some(token)) = (http.as_ref(), token.as_deref()) {
                    logout(http, &ep, token).await;
                }
                // O apagamento confere a geração DENTRO da trava do cofre:
                // um login novo iniciado em cima não tem o cofre limpo por
                // baixo, e uma gravação em voo nunca sobrevive a ele.
                vault_delete(&store, &lock, &live, era).await;
            })
            .await;
        }));
    }

    /// Aplica o resultado de um fluxo — SE a geração dele ainda for a
    /// atual. Resposta de geração antiga é descartada: nunca reabre a
    /// sessão nem desfaz um cancelamento.
    fn settle(&mut self, era: u64, outcome: Outcome, cx: &mut Context<Self>) {
        if self.generation != era {
            return;
        }
        match outcome {
            Outcome::SignedIn {
                api,
                user,
                token,
                vault_save_failed,
            } => {
                self.api = Some(api);
                self.access_token = Some(token);
                self.notice =
                    vault_save_failed.then(|| messages::VAULT_SAVE_FAILED.text().to_string());
                self.cancel = None;
                self.login = None;
                self.auto_offline = false;
                self.net_failures = 0;
                self.apply_offline_guard();
                self.state = AuthState::SignedIn {
                    user,
                    offline: false,
                };
            }
            Outcome::SignedInOffline { api, user } => {
                self.api = Some(api);
                self.access_token = None;
                self.notice = None;
                self.cancel = None;
                self.login = None;
                self.auto_offline = true;
                self.net_failures = 0;
                self.apply_offline_guard();
                self.state = AuthState::SignedIn {
                    user,
                    offline: true,
                };
            }
            Outcome::SignedOut { notice } => {
                self.api = None;
                self.access_token = None;
                self.notice = None;
                self.state = AuthState::SignedOut { notice };
            }
            // A geração envelheceu do lado tokio antes de tocar o cofre;
            // o estado atual manda.
            Outcome::Abandoned => return,
        }
        cx.notify();
    }
}

/// O envelope do grant no cofre: `{"version":1,"grant":…}`.
#[derive(Serialize, Deserialize)]
struct StoredGrant {
    version: u32,
    grant: TidalGrant,
}

/// De onde veio o grant que vai ser estabelecido.
enum GrantOrigin {
    /// Login de agora: guarda no cofre antes de mais nada.
    New,
    /// Cofre: já está guardado, não grava de novo.
    Vault,
}

/// Traz o grant do cofre e, se ainda valer, estabelece a sessão. Com o
/// manual ligado, entra logado-offline sem rede; sem rede e com grant
/// válido, entra logado-offline em vez de cair no login. Um grant que o
/// TIDAL recusa ativamente continua deslogando.
async fn restore_flow(ctx: FlowCtx) -> Outcome {
    let Some(grant) = vault_load(ctx.store.clone()).await else {
        return Outcome::SignedOut { notice: None };
    };
    if !grant.valid() {
        // Grant que nunca vai logar nada: apaga para não estorvar o cofre.
        vault_delete(&ctx.store, &ctx.lock, &ctx.live, ctx.era).await;
        return Outcome::SignedOut { notice: None };
    }
    if ctx.manual_offline {
        return sign_in_offline(ctx, grant);
    }
    establish(ctx, GrantOrigin::Vault, grant).await
}

/// Logado-offline a partir do grant guardado, sem nenhuma requisição: a
/// API existe com a guarda ligada e a conta vem do grant (o nome e a foto
/// só voltam com rede — a Task 10 os mostra).
fn sign_in_offline(ctx: FlowCtx, grant: TidalGrant) -> Outcome {
    let user = offline_user(grant.user_id, &grant.country_code);
    let persist = persist_closure(
        ctx.store.clone(),
        ctx.lock.clone(),
        ctx.vault_tx.clone(),
        ctx.live.clone(),
        ctx.era,
    );
    let tokens = Tokens::new(grant, ctx.http.clone(), ctx.ep.clone(), persist);
    let api = Arc::new(TidalApi::new(ctx.http.clone(), ctx.ep.clone(), tokens));
    if let Some(download) = &ctx.download_http {
        api.set_download_client(download.clone());
    }
    api.set_offline_mode(true);
    api.set_locale(&ctx.locale_tag);
    Outcome::SignedInOffline { api, user }
}

/// A conta do grant guardado, sem rede: só id e país existem.
fn offline_user(user_id: u64, country_code: &str) -> model::User {
    model::User {
        id: model::UserId(user_id),
        name: String::new(),
        picture: None,
        country_code: country_code.to_string(),
    }
}

/// Depois de um grant válido: guarda no cofre (nos logins novos), busca a
/// sessão quando falta país, busca o usuário e entrega o estado final.
async fn establish(ctx: FlowCtx, origin: GrantOrigin, grant: TidalGrant) -> Outcome {
    // Login novo: guardado no cofre antes de qualquer outra coisa. A
    // conferência da geração acontece DENTRO da trava do cofre: um login
    // atrasado nunca grava por cima de um apagamento que já rodou.
    let mut vault_save_failed = false;
    if matches!(origin, GrantOrigin::New) {
        match vault_save(&ctx.store, &grant, &ctx.lock, &ctx.live, ctx.era).await {
            VaultWrite::Stale => return Outcome::Abandoned,
            VaultWrite::Failed => vault_save_failed = true,
            VaultWrite::Saved => {}
        }
    }
    let needs_country = grant.country_code.is_empty();
    // A sessão viva: cada refresh aqui persiste no cofre via `persist_closure`.
    let persist = persist_closure(
        ctx.store.clone(),
        ctx.lock.clone(),
        ctx.vault_tx.clone(),
        ctx.live.clone(),
        ctx.era,
    );
    let tokens = Tokens::new(grant, ctx.http.clone(), ctx.ep.clone(), persist);
    let api = Arc::new(TidalApi::new(
        ctx.http.clone(),
        ctx.ep.clone(),
        tokens.clone(),
    ));
    if let Some(download) = &ctx.download_http {
        api.set_download_client(download.clone());
    }
    api.set_offline_mode(ctx.manual_offline);
    api.set_locale(&ctx.locale_tag);
    if needs_country && let Err(error) = api.session().await {
        return establish_error(error, &ctx, &tokens, api).await;
    }
    let user = match api.me().await {
        Ok(user) => user,
        Err(error) => return establish_error(error, &ctx, &tokens, api).await,
    };
    // O access token vivo (pós-refresh) para o logout — do cache, sem rede.
    let token = match tokens.access_token(None).await {
        Ok(token) => token,
        Err(error) => return establish_error(error, &ctx, &tokens, api).await,
    };
    Outcome::SignedIn {
        api,
        user,
        token,
        vault_save_failed,
    }
}

/// O erro vira estado: recusado apaga o grant do cofre e desloga; rede
/// fora (ou a guarda) com grant válido entra logado-offline em vez de
/// cair no login.
async fn establish_error(
    error: ApiError,
    ctx: &FlowCtx,
    tokens: &Arc<Tokens>,
    api: Arc<TidalApi>,
) -> Outcome {
    match error {
        // O TIDAL recusou o grant: só um novo login resolve — apaga.
        ApiError::SignInExpired => {
            vault_delete(&ctx.store, &ctx.lock, &ctx.live, ctx.era).await;
            Outcome::SignedOut { notice: None }
        }
        // Rede fora não diz nada sobre o grant: ele fica no cofre e a
        // sessão entra guardada.
        ApiError::Network(_) | ApiError::Offline => {
            api.set_offline_mode(true);
            Outcome::SignedInOffline {
                user: offline_user(tokens.user_id(), &tokens.country_code()),
                api,
            }
        }
        error => Outcome::SignedOut {
            notice: Some(api_error_text(&error)),
        },
    }
}

/// O erro de login vira o estado da UI (mensagens legíveis, sem segredos —
/// o crate `tidal` garante nos `Display`).
fn auth_error_outcome(error: AuthError) -> Outcome {
    match error {
        AuthError::Cancelled | AuthError::Pending | AuthError::Slow => {
            Outcome::SignedOut { notice: None }
        }
        AuthError::Unreachable(_) => Outcome::SignedOut {
            notice: Some(messages::NO_CONNECTION.text().to_string()),
        },
        error => {
            log::warn!("login recusado: {error}");
            Outcome::SignedOut {
                notice: Some(auth_error_text(&error)),
            }
        }
    }
}

/// Uma tarefa do runtime morreu (pânico): aviso genérico.
fn crashed() -> Outcome {
    Outcome::SignedOut {
        notice: Some(messages::SOMETHING_WRONG.text().to_string()),
    }
}

/// A persistência de cada grant novo (refresh ou país): grava no cofre pela
/// mesma trava em série de toda mutação, com a conferência da geração
/// DENTRO dela — um refresh atrasado não ressuscita um login cancelado — e
/// fora das threads do runtime (`spawn_blocking`; o cofre do sistema pode
/// bloquear até 30 s). O resultado chega à UI pelo canal: falha vira aviso
/// na entidade, nunca pânico.
fn persist_closure(
    store: Arc<dyn SecretStore>,
    lock: Arc<tokio::sync::Mutex<()>>,
    vault_tx: tokio::sync::mpsc::UnboundedSender<VaultStatus>,
    live: Arc<AtomicU64>,
    era: u64,
) -> PersistGrant {
    Arc::new(move |grant: &TidalGrant| {
        // Tomar a trava e aguardar a gravação não pode travar o pipeline da
        // API: a gravação corre numa tarefa própria do runtime.
        let grant = grant.clone();
        let store = store.clone();
        let lock = lock.clone();
        let vault_tx = vault_tx.clone();
        let live = live.clone();
        tokio::spawn(async move {
            match vault_save(&store, &grant, &lock, &live, era).await {
                VaultWrite::Saved => {
                    let _ = vault_tx.send(VaultStatus::Saved);
                }
                VaultWrite::Failed => {
                    let _ = vault_tx.send(VaultStatus::Failed);
                }
                // Geração velha: a sessão já mudou de dono, nem avisa.
                VaultWrite::Stale => {}
            }
        });
    })
}

/// Lê o grant do cofre (fora das threads do runtime); ilegível é o mesmo que
/// ausente — o aviso nunca traz o conteúdo (o grant carrega segredos).
async fn vault_load(store: Arc<dyn SecretStore>) -> Option<TidalGrant> {
    match tokio::task::spawn_blocking(move || store.load(VAULT_KEY)).await {
        Ok(Ok(Some(json))) => match serde_json::from_str::<StoredGrant>(&json) {
            Ok(stored) if stored.version == STORE_VERSION => Some(stored.grant),
            _ => {
                log::warn!("o login guardado no cofre não é legível; ignorado");
                None
            }
        },
        Ok(Ok(None)) => None,
        Ok(Err(error)) => {
            log::warn!("cofre do sistema inacessível ao restaurar: {error}");
            None
        }
        Err(_) => {
            log::warn!("a leitura do cofre falhou ao restaurar");
            None
        }
    }
}

/// Grava o grant no cofre, em série com TODA mutação do cofre (uma trava
/// só) e com a conferência da geração DENTRO dela: quem chega depois de um
/// apagamento vê a geração nova e não escreve; quem chega antes, escreve e
/// o apagamento seguinte passa por cima — nenhuma gravação atrasada
/// sobrevive a um logout. A gravação em si corre fora das threads do
/// runtime (`spawn_blocking`; o cofre do sistema pode bloquear 30 s).
async fn vault_save(
    store: &Arc<dyn SecretStore>,
    grant: &TidalGrant,
    lock: &Arc<tokio::sync::Mutex<()>>,
    live: &Arc<AtomicU64>,
    era: u64,
) -> VaultWrite {
    let _guard = lock.lock().await;
    if live.load(Ordering::SeqCst) != era {
        return VaultWrite::Stale;
    }
    let Ok(json) = serde_json::to_string(&StoredGrant {
        version: STORE_VERSION,
        grant: grant.clone(),
    }) else {
        return VaultWrite::Failed;
    };
    let store = store.clone();
    match tokio::task::spawn_blocking(move || store.save(VAULT_KEY, &json)).await {
        Ok(Ok(())) => VaultWrite::Saved,
        Ok(Err(error)) => {
            log::warn!("cofre do sistema indisponível ao guardar o login: {error}");
            VaultWrite::Failed
        }
        Err(_) => VaultWrite::Failed,
    }
}

/// Apaga o grant do cofre, em série com toda gravação pela mesma trava e
/// com a conferência da geração DENTRO dela: um apagamento nunca corre
/// por baixo de uma gravação em andamento, e vice-versa.
async fn vault_delete(
    store: &Arc<dyn SecretStore>,
    lock: &Arc<tokio::sync::Mutex<()>>,
    live: &Arc<AtomicU64>,
    era: u64,
) {
    let _guard = lock.lock().await;
    if live.load(Ordering::SeqCst) != era {
        return;
    }
    let store = store.clone();
    let _ = tokio::task::spawn_blocking(move || store.delete(VAULT_KEY)).await;
}

#[cfg(test)]
mod live;
#[cfg(test)]
pub(crate) mod tests;
