//! O Feed da conta: uma entidade só ([`shared`]) com as linhas da página e
//! o número do badge, que a sidebar e a tela observam.
//!
//! O marcador de não lido é o do TIDAL. A contagem é consultada quando a
//! conta entra, quando a rede volta e a cada [`CHECK_EVERY`]. Com a página
//! aberta e as linhas à vista, o badge zera na hora e o TIDAL é avisado; um
//! aviso que a rede não levou fica **devendo** e parte de novo antes da
//! próxima consulta. Resposta pedida antes de a conta ver o Feed conta a
//! história de antes: a contagem dela é descartada.
//!
//! As linhas, o número e a dívida ficam em disco por conta
//! ([`crate::account_cache`]): sem rede a página mostra o que foi lido por
//! último.

use std::time::Duration;

use desktop_platform::paths::AppDirs;
use gpui_kit::{App, AppContext, Context, Entity, Global, Subscription, Task};
use tidalgpui_model as model;
use tidalgpui_tidal::error::ApiError;

use crate::account_cache::{AccountCache, FeedSnapshot};
use crate::error_text::api_error_text;
use crate::messages;
use crate::session::{AuthState, Session};

/// O intervalo entre as consultas do badge (o do TIDAL desktop).
const CHECK_EVERY: Duration = Duration::from_secs(300);

/// Por que a página não tem linhas novas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub notice: String,
    /// Falta rede (e não uma recusa do TIDAL).
    pub offline: bool,
}

struct Shared(Entity<FeedStore>);

impl Global for Shared {}

/// O estado do Feed.
pub struct FeedStore {
    session: Entity<Session>,
    dirs: AppDirs,
    account: Option<String>,
    online: bool,
    /// A geração da conta: resposta de outra geração é descartada.
    era: u64,
    /// O disco da conta já foi lido: antes disso nada sai para a rede.
    restored: bool,
    /// As linhas; `None` enquanto nunca vieram.
    rows: Option<model::Feed>,
    unseen: u32,
    owes_seen: bool,
    /// O aviso de "visto" está no ar.
    telling: bool,
    /// Muda quando a conta vê o Feed e quando o TIDAL responde ao aviso.
    marks: u64,
    visiting: bool,
    loading: bool,
    checking: bool,
    failure: Option<Failure>,
    /// A gravação no ar e a que espera por ela: uma de cada vez, em ordem.
    writing: bool,
    queued_write: Option<FeedSnapshot>,
    _session: Subscription,
    _poll: Task<()>,
}

/// Cria o Feed da sessão e o publica para [`shared`].
pub fn install(session: Entity<Session>, dirs: AppDirs, cx: &mut App) -> Entity<FeedStore> {
    let feed = cx.new(|cx| FeedStore::new(session, dirs, cx));
    cx.set_global(Shared(feed.clone()));
    feed
}

/// O Feed publicado; `None` fora da shell.
pub fn shared(cx: &App) -> Option<Entity<FeedStore>> {
    cx.try_global::<Shared>().map(|shared| shared.0.clone())
}

impl FeedStore {
    fn new(session: Entity<Session>, dirs: AppDirs, cx: &mut Context<Self>) -> Self {
        let _session = cx.observe(&session, |this, _, cx| this.session_changed(cx));
        let _poll = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(CHECK_EVERY).await;
                if this.update(cx, |this, cx| this.check(cx)).is_err() {
                    break;
                }
            }
        });
        let mut this = Self {
            session,
            dirs,
            account: None,
            online: false,
            era: 0,
            restored: false,
            rows: None,
            unseen: 0,
            owes_seen: false,
            telling: false,
            marks: 0,
            visiting: false,
            loading: false,
            checking: false,
            failure: None,
            writing: false,
            queued_write: None,
            _session,
            _poll,
        };
        this.session_changed(cx);
        this
    }

    /// O número do badge (0 não mostra nada).
    pub fn unseen(&self) -> u32 {
        self.unseen
    }

    /// As linhas da página.
    pub fn rows(&self) -> Option<&model::Feed> {
        self.rows.as_ref()
    }

    /// Por que a última leitura da página não veio.
    pub fn failure(&self) -> Option<&Failure> {
        self.failure.as_ref()
    }

    /// A página do Feed abriu ou fechou. Abrir relê as linhas.
    pub fn set_visiting(&mut self, visiting: bool, cx: &mut Context<Self>) {
        if self.visiting == visiting {
            return;
        }
        self.visiting = visiting;
        if visiting {
            // O que a visita anterior viu já não é novidade.
            if self.unseen == 0
                && let Some(rows) = &mut self.rows
            {
                rows.mark_seen();
            }
            self.load(cx);
            cx.notify();
        }
    }

    /// Lê as linhas da página.
    pub fn load(&mut self, cx: &mut Context<Self>) {
        if !self.restored || self.loading {
            return;
        }
        let Some(api) = self.session.read(cx).api() else {
            return;
        };
        self.failure = None;
        if !self.online {
            self.fail(&ApiError::Offline, cx);
            return;
        }
        self.loading = true;
        let (era, marks) = (self.era, self.marks);
        let start = std::time::Instant::now();
        let read = crate::runtime::spawn(async move { api.feed().await });
        cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |this, cx| {
                if this.era != era {
                    return;
                }
                this.loading = false;
                match result {
                    Ok(Ok(rows)) => {
                        if this.current(marks) {
                            this.unseen = rows.unseen;
                        }
                        this.rows = Some(rows);
                        this.persist(cx);
                        this.see(cx);
                    }
                    Ok(Err(error)) => this.fail(&error, cx),
                    Err(error) => {
                        log::warn!("a leitura do Feed caiu: {error}");
                        this.failure = Some(Failure {
                            notice: messages::SOMETHING_WRONG.text().into(),
                            offline: false,
                        });
                    }
                }
                log::info!(target: "tidalgpui::perf", "feed {} ms", start.elapsed().as_millis());
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// A leitura falhou: o que foi lido por último fica, e conta como visto.
    fn fail(&mut self, error: &ApiError, cx: &mut Context<Self>) {
        log::debug!("o Feed não foi lido: {error}");
        self.failure = Some(Failure {
            notice: api_error_text(error),
            offline: matches!(error, ApiError::Network(_) | ApiError::Offline),
        });
        self.see(cx);
        cx.notify();
    }

    /// Uma contagem pedida na marca `marks` ainda vale.
    fn current(&self, marks: u64) -> bool {
        marks == self.marks && !self.owes_seen && !self.telling
    }

    /// Com a página aberta e linhas à vista, a conta viu: o badge zera.
    fn see(&mut self, cx: &mut Context<Self>) {
        if !self.visiting || self.rows.is_none() || self.unseen == 0 {
            return;
        }
        self.unseen = 0;
        self.marks += 1;
        self.owes_seen = true;
        self.persist(cx);
        self.tell(false, cx);
        cx.notify();
    }

    /// Manda o aviso devido de "visto"; com `then_check`, a contagem que
    /// esperava por ele sai em seguida.
    fn tell(&mut self, then_check: bool, cx: &mut Context<Self>) {
        if !self.owes_seen || self.telling || !self.online {
            return;
        }
        let Some(api) = self.session.read(cx).api() else {
            return;
        };
        self.telling = true;
        let era = self.era;
        let write = crate::runtime::spawn(async move { api.mark_feed_seen().await });
        cx.spawn(async move |this, cx| {
            let result = write.await;
            let _ = this.update(cx, |this, cx| {
                if this.era != era {
                    return;
                }
                this.telling = false;
                // O que foi pedido durante o aviso é de antes dele.
                this.marks += 1;
                let again = match &result {
                    Ok(Ok(())) => false,
                    Ok(Err(error)) => {
                        log::debug!("o TIDAL não soube que o Feed foi visto: {error}");
                        tell_again(error)
                    }
                    Err(error) => {
                        log::warn!("o aviso do Feed caiu: {error}");
                        true
                    }
                };
                if !again {
                    this.owes_seen = false;
                    this.persist(cx);
                    if then_check {
                        this.check(cx);
                    }
                }
            });
        })
        .detach();
    }

    /// A consulta do badge. Com um aviso devido, ele vai antes.
    fn check(&mut self, cx: &mut Context<Self>) {
        if !self.restored || !self.online {
            return;
        }
        if self.owes_seen {
            self.tell(true, cx);
            return;
        }
        let Some(api) = self.session.read(cx).api() else {
            return;
        };
        if self.checking || self.telling {
            return;
        }
        self.checking = true;
        let (era, marks) = (self.era, self.marks);
        let read = crate::runtime::spawn(async move { api.feed_unseen().await });
        cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |this, cx| {
                if this.era != era {
                    return;
                }
                this.checking = false;
                // Uma falha deixa o número como estava.
                let Ok(Ok(unseen)) = result else {
                    return;
                };
                if !this.current(marks) || this.unseen == unseen {
                    return;
                }
                this.unseen = unseen;
                this.persist(cx);
                // Com a página aberta, as linhas novas vêm e são vistas.
                if this.visiting && unseen > 0 {
                    this.load(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// A sessão mudou: outra conta recomeça do disco dela; a rede que volta
    /// paga o aviso devido, consulta o badge e relê a página aberta.
    fn session_changed(&mut self, cx: &mut Context<Self>) {
        let (account, online) = match self.session.read(cx).state() {
            AuthState::SignedIn { user, offline } => (Some(user.id.to_string()), !offline),
            _ => (None, false),
        };
        let back = online && !self.online;
        self.online = online;
        if account != self.account {
            self.account = account;
            self.era += 1;
            self.restored = false;
            self.rows = None;
            self.unseen = 0;
            self.owes_seen = false;
            self.telling = false;
            self.loading = false;
            self.checking = false;
            self.failure = None;
            self.queued_write = None;
            self.restore(cx);
            cx.notify();
        } else if back {
            self.check(cx);
            if self.visiting {
                self.load(cx);
            }
        }
    }

    /// Lê o Feed gravado da conta, fora da thread da UI.
    fn restore(&mut self, cx: &mut Context<Self>) {
        let Some(account) = self.account.clone() else {
            return;
        };
        let (era, dirs) = (self.era, self.dirs.clone());
        let read = crate::runtime::spawn(async move {
            tokio::task::spawn_blocking(move || AccountCache::new(&dirs, &account).load_feed())
                .await
        });
        cx.spawn(async move |this, cx| {
            let saved = match read.await {
                Ok(Ok(saved)) => saved,
                _ => None,
            };
            let _ = this.update(cx, |this, cx| {
                if this.era != era {
                    return;
                }
                this.restored = true;
                if let Some(saved) = saved {
                    this.unseen = saved.feed.unseen;
                    this.owes_seen = saved.owes_seen;
                    this.rows = saved.loaded.then_some(saved.feed);
                }
                this.check(cx);
                if this.visiting {
                    this.load(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Grava o estado da conta.
    fn persist(&mut self, cx: &mut Context<Self>) {
        let mut feed = self.rows.clone().unwrap_or_default();
        feed.unseen = self.unseen;
        if self.unseen == 0 {
            feed.mark_seen();
        }
        self.queued_write = Some(FeedSnapshot {
            feed,
            loaded: self.rows.is_some(),
            owes_seen: self.owes_seen,
        });
        self.write_next(cx);
    }

    fn write_next(&mut self, cx: &mut Context<Self>) {
        if self.writing {
            return;
        }
        let (Some(snapshot), Some(account)) = (self.queued_write.take(), &self.account) else {
            return;
        };
        self.writing = true;
        let write = AccountCache::new(&self.dirs, account).save_feed(&snapshot);
        cx.spawn(async move |this, cx| {
            write.await;
            let _ = this.update(cx, |this, cx| {
                this.writing = false;
                this.write_next(cx);
            });
        })
        .detach();
    }
}

/// O aviso que falhou vai de novo (sem rede, limite ou falha do servidor);
/// uma recusa é definitiva.
fn tell_again(error: &ApiError) -> bool {
    match error {
        ApiError::Network(_) | ApiError::Offline | ApiError::RateLimited(_) => true,
        ApiError::Status { status, .. } => *status == 429 || *status >= 500,
        _ => false,
    }
}

/// A data civil de um `occurredAt`: o RFC 3339 completo cai na data
/// local da zona dada, e um `YYYY-MM-DD` puro (dados antigos e
/// snapshots) vale como está.
fn feed_date(date: &str, zone: &jiff::tz::TimeZone) -> Option<jiff::civil::Date> {
    if let Ok(stamp) = date.parse::<jiff::Timestamp>() {
        return Some(stamp.to_zoned_datetime(zone.clone()).date());
    }
    date.parse::<jiff::civil::Date>().ok()
}

/// O grupo de uma data visto de `today` (ambos na zona `zone`): 0 esta
/// semana (segunda–domingo, ISO), 1 a semana anterior, 2 este mês fora
/// delas, 3 mais antigo (ou sem data).
pub fn feed_group(date: &str, today: jiff::civil::Date, zone: &jiff::tz::TimeZone) -> usize {
    let Some(date) = feed_date(date, zone) else {
        return 3;
    };
    let back = i64::from(today.weekday().to_monday_zero_offset());
    let monday = today
        .checked_sub(jiff::Span::new().days(back))
        .unwrap_or(today);
    if date >= monday {
        return 0;
    }
    let previous = monday
        .checked_sub(jiff::Span::new().days(7))
        .unwrap_or(monday);
    if date >= previous {
        return 1;
    }
    if date.year() == today.year() && date.month() == today.month() {
        2
    } else {
        3
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weeks_group_as_this_last_month_and_older() {
        let zone = jiff::tz::TimeZone::UTC;
        let today: jiff::civil::Date = "2026-10-14".parse().expect("quarta de referência");
        assert_eq!(feed_group("2026-10-13", today, &zone), 0);
        assert_eq!(feed_group("2026-10-11", today, &zone), 1);
        assert_eq!(feed_group("2026-10-05", today, &zone), 1);
        assert_eq!(feed_group("2026-10-01", today, &zone), 2);
        assert_eq!(feed_group("2026-09-30", today, &zone), 3);
        assert_eq!(feed_group("", today, &zone), 3);
        let november: jiff::civil::Date = "2026-11-02".parse().expect("segunda de referência");
        assert_eq!(feed_group("2026-10-26", november, &zone), 1);
    }

    #[test]
    fn feed_group_uses_local_date() {
        // `2026-11-30T01:00:00Z` é domingo 29/11 às 22:00 em São Paulo:
        // com `today` na segunda 30/11, cai na semana passada (1), não
        // nesta (0).
        let zone = jiff::tz::TimeZone::get("America/Sao_Paulo").expect("a zona de teste existe");
        let monday: jiff::civil::Date = "2026-11-30".parse().expect("segunda de referência");
        assert_eq!(monday.weekday(), jiff::civil::Weekday::Monday);
        assert_eq!(
            feed_group("2026-11-30T01:00:00Z", monday, &zone),
            1,
            "a data civil é a local, não o prefixo UTC"
        );
        assert_eq!(
            feed_group("2026-11-30T05:00:00Z", monday, &zone),
            0,
            "segunda 02:00 local ainda é esta semana"
        );
    }
}
