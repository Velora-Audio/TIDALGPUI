//! Orçamento de energia e inibição de suspensão e de desligamento.
//!
//! Três coisas, Linux-first:
//!
//! (a) A regra do orçamento — quanto o app pode gastar no desenho e nos
//!     tiques, dado o estado do sistema e da janela ([`budget`], pura:
//!     ninguém vendo a janela → [`Budget::Background`]; poupando energia
//!     ou sem foco → [`Budget::Saver`]; bateria sozinha não é pedido de
//!     poupança). No app, o GPUI 0.2.2 não expõe evento de janela
//!     oculta/ocluída — a regra fica testada aqui e o fio no desenho é
//!     follow-up da fase.
//!
//! (b) A inibição de suspensão enquanto toca: um inibidor `delay` de
//!     `sleep` no logind ([`Activity`], via zbus). Quando o sistema avisa
//!     que vai dormir ([`Event::Suspending`]), o app grava a sessão e
//!     confirma ([`Ack`]); só então o inibidor solta — o `delay` do logind
//!     deu o tempo da gravação. No resume, o inibidor volta ([`Power`]).
//!
//! (c) O desligamento: um inibidor `delay` de `shutdown` seguro enquanto o
//! app roda ([`spawn_shutdown_listener`]); no `PrepareForShutdown` o app
//! recebe um [`Ack`], e o inibidor solta quando ele confirma.
//!
//! O IOKit (App Nap) do macOS e o Windows ficam como roteiro; a regra do
//! orçamento é a parte portátil.

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Quanto o desligamento espera o app confirmar: o teto padrão do `delay` do
/// logind (`InhibitDelayMaxSec`), depois do qual o sistema segue de qualquer
/// jeito.
#[cfg(target_os = "linux")]
const SHUTDOWN_GRACE: Duration = Duration::from_secs(5);

/// Quanto o app pode gastar no desenho e nos tiques.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Budget {
    /// Como projetado.
    #[default]
    Normal,
    /// O usuário pediu poupar energia, ou a janela não está em foco:
    /// animações à metade do ritmo.
    Saver,
    /// Ninguém vê a janela (escondida/ocluída, tela apagada ou sessão
    /// travada): nada é desenhado e o polling desacelera.
    Background,
}

/// O estado do sistema que o orçamento lê.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Conditions {
    /// Poupador de energia do sistema ligado.
    pub saver: bool,
    /// Tela apagada.
    pub display_off: bool,
    /// Sessão travada.
    pub locked: bool,
    /// Na bateria (sozinho, não é pedido de poupança — a reprodução manda).
    pub on_battery: bool,
}

/// O orçamento para `conditions`, dado se uma janela está mostrada e em
/// foco: ninguém vendo → [`Budget::Background`]; poupando energia ou janela
/// sem foco → [`Budget::Saver`]; bateria sozinha não é pedido de poupança.
pub fn budget(conditions: Conditions, window_shown: bool, focused: bool) -> Budget {
    if !window_shown || conditions.display_off || conditions.locked {
        Budget::Background
    } else if conditions.saver || !focused {
        Budget::Saver
    } else {
        Budget::Normal
    }
}

/// O que o logind avisou.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// O sistema está indo dormir.
    Suspending,
    /// O sistema voltou do sono.
    Resumed,
}

/// O bilhete do salvamento: [`Power::suspending`] (ou o ouvinte do
/// desligamento) o entrega e o app confirma o trabalho antes de o inibidor
/// soltar. O `delay` do logind (5 s por
/// padrão) é a folga; sem a confirmação, o teto dele solta o sistema por
/// conta própria — o sistema nunca fica preso ao app.
#[derive(Clone, Debug, Default)]
pub struct Ack(Arc<AckState>);

#[derive(Debug, Default)]
struct AckState {
    done: Mutex<bool>,
    signal: Condvar,
}

impl Ack {
    /// O trabalho antes de dormir (ou desligar) acabou.
    pub fn done(&self) {
        *self.0.done.lock().expect("ack da energia") = true;
        self.0.signal.notify_all();
    }

    /// O app confirmou?
    pub fn is_done(&self) -> bool {
        *self.0.done.lock().expect("ack da energia")
    }

    /// Espera (com teto) a confirmação — o fio da energia pode esperar o
    /// arquivo sair antes de soltar o sistema; a folga do `delay` do logind
    /// (5 s por padrão) cobre. `true` quando confirmou.
    pub fn wait(&self, timeout: Duration) -> bool {
        let start = Instant::now();
        let mut done = self.0.done.lock().expect("ack da energia");
        while !*done {
            let elapsed = start.elapsed();
            if elapsed >= timeout {
                return *done;
            }
            let (guard, _) = self
                .0
                .signal
                .wait_timeout(done, timeout - elapsed)
                .expect("ack da energia");
            done = guard;
        }
        *done
    }
}

/// Um inibidor ativo: enquanto o valor vive, o sistema não dorme. No Linux
/// é o fd do logind (fechá-lo no drop solta a trava); nos testes, um fd
/// qualquer com o contador do dublê.
#[derive(Debug)]
pub struct Activity {
    /// Manter o fd aberto = inibidor ativo; fechá-lo (drop) solta a trava.
    #[cfg(target_os = "linux")]
    _fd: zbus::zvariant::OwnedFd,
    #[cfg(not(target_os = "linux"))]
    _private: (),
    #[cfg(test)]
    live: Option<Arc<std::sync::atomic::AtomicUsize>>,
}

#[cfg(target_os = "linux")]
impl Activity {
    fn from_fd(fd: zbus::zvariant::OwnedFd) -> Activity {
        Activity {
            _fd: fd,
            #[cfg(test)]
            live: None,
        }
    }

    /// Um inibidor de teste: um fd real (um par de sockets, que o drop
    /// fecha) com o contador do dublê — o comportamento do fd do logind,
    /// sem o logind. O contador já foi somado por quem criou ([`Counting`]).
    #[cfg(test)]
    fn for_test(live: Arc<std::sync::atomic::AtomicUsize>) -> Activity {
        use std::os::fd::OwnedFd as StdOwnedFd;
        use std::os::unix::net::UnixStream;

        let (_keep, guard) = UnixStream::pair().expect("par de sockets");
        Activity {
            _fd: StdOwnedFd::from(guard).into(),
            live: Some(live),
        }
    }
}

impl Drop for Activity {
    fn drop(&mut self) {
        #[cfg(test)]
        if let Some(live) = self.live.take() {
            use std::sync::atomic::Ordering;
            live.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

/// O estado de energia do app: a reprodução pede (ou não) o inibidor, o
/// inibidor é tomado e solto, e os avisos do logind são honrados.
pub struct Power {
    inhibitor: Box<dyn Inhibitor>,
    reason: String,
    activity: Option<Activity>,
    wanted: bool,
    save_honored: bool,
}

impl Power {
    /// O Power real: logind no Linux; fora dele, nenhum inibidor (roteiro).
    pub fn new(reason: impl Into<String>) -> Self {
        Self::with_inhibitor(real_inhibitor(), reason)
    }

    /// Com uma fonte de inibidor à escolha (os testes usam um dublê).
    fn with_inhibitor(inhibitor: Box<dyn Inhibitor>, reason: impl Into<String>) -> Self {
        Self {
            inhibitor,
            reason: reason.into(),
            activity: None,
            wanted: false,
            save_honored: true,
        }
    }

    /// A reprodução quer (ou não) o inibidor agora: toma quando começa a
    /// querer, solta quando para. Não tomar (sem logind) só registra: o app
    /// segue, e a suspensão pode pausar a reprodução.
    pub fn set_playback_active(&mut self, active: bool) {
        self.wanted = active;
        match (active, self.activity.is_some()) {
            (true, false) => {
                self.activity = self.inhibitor.begin(&self.reason);
                if self.activity.is_none() {
                    log::info!("sem inibidor de sono: a suspensão pode pausar a reprodução");
                }
            }
            (false, true) => self.activity = None,
            _ => {}
        }
    }

    /// O inibidor está seguro agora?
    pub fn holds_inhibitor(&self) -> bool {
        self.activity.is_some()
    }

    /// A reprodução pede o inibidor (mesmo que ele não tenha sido tomado)?
    pub fn wanted(&self) -> bool {
        self.wanted
    }

    /// O último suspend foi honrado (o app confirmou o salvamento)?
    pub fn save_honored(&self) -> bool {
        self.save_honored
    }

    /// O sistema vai dormir: devolve o [`Ack`] que o app confirma quando o
    /// salvamento da sessão acabar. O inibidor continua seguro até
    /// [`Self::suspend_done`] — o `delay` do logind deu o tempo da
    /// gravação; sem a confirmação, o teto do `delay` (5 s por padrão) solta
    /// o sistema por fora (o sistema nunca fica preso ao app).
    pub fn suspending(&mut self) -> Ack {
        self.save_honored = false;
        Ack::default()
    }

    /// O salvamento do suspend acabou (`saved`) e o [`Ack`] voltou: solta o
    /// inibidor — o sistema pode dormir.
    pub fn suspend_done(&mut self, ack: Ack, saved: bool) {
        self.save_honored = ack.is_done() && saved;
        if !self.save_honored {
            log::warn!("a sessão não confirmou o salvamento antes de dormir");
        }
        self.activity = None;
    }

    /// O sistema voltou: retoma o inibidor se a reprodução ainda pede.
    pub fn resumed(&mut self) {
        if self.wanted && self.activity.is_none() {
            self.activity = self.inhibitor.begin(&self.reason);
        }
    }
}

/// De onde vem um inibidor. O logind no Linux; um dublê nos testes
/// (`with_inhibitor`) e um no-op fora do Linux (o IOKit do macOS e o
/// Windows ficam como roteiro).
trait Inhibitor: Send {
    /// Toma o inibidor; `None` = não deu (sem logind, recusa).
    fn begin(&self, reason: &str) -> Option<Activity>;
}

#[cfg(target_os = "linux")]
fn real_inhibitor() -> Box<dyn Inhibitor> {
    Box::new(Logind("sleep"))
}

#[cfg(not(target_os = "linux"))]
fn real_inhibitor() -> Box<dyn Inhibitor> {
    Box::new(NoInhibitor)
}

/// O inibidor `delay` do logind sobre o que ele diz (`sleep`, `shutdown`).
#[cfg(target_os = "linux")]
struct Logind(&'static str);

#[cfg(target_os = "linux")]
impl Inhibitor for Logind {
    fn begin(&self, reason: &str) -> Option<Activity> {
        match logind::inhibit(self.0, reason) {
            Ok(fd) => Some(Activity::from_fd(fd)),
            Err(error) => {
                log::info!("logind recusou o inibidor de {}: {error}", self.0);
                None
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
struct NoInhibitor;

#[cfg(not(target_os = "linux"))]
impl Inhibitor for NoInhibitor {
    fn begin(&self, _reason: &str) -> Option<Activity> {
        None
    }
}

#[cfg(target_os = "linux")]
mod logind {
    //! O logind (`org.freedesktop.login1`), por zbus — D-Bus puro Rust, sem
    //! libdbus: o flake não ganha biblioteca nenhuma.

    /// O manager do logind: destino, caminho e interface.
    const MANAGER: (&str, &str, &str) = (
        "org.freedesktop.login1",
        "/org/freedesktop/login1",
        "org.freedesktop.login1.Manager",
    );

    /// O manager do logind, com conexão própria (a chamada e a thread do
    /// ouvinte ficam donas delas).
    pub(super) fn manager() -> Result<zbus::blocking::Proxy<'static>, String> {
        let conn = zbus::blocking::Connection::system().map_err(|error| error.to_string())?;
        zbus::blocking::Proxy::new_owned(conn, MANAGER.0, MANAGER.1, MANAGER.2)
            .map_err(|error| error.to_string())
    }

    /// Toma um inibidor `delay` de `what`: o fd mantém a trava e fechá-lo
    /// (drop) solta. Conexão própria por tomada: o app pede pouco (as
    /// transições de tocar/pausar), e uma conexão nova é mais simples do
    /// que uma compartilhada.
    pub(super) fn inhibit(what: &str, reason: &str) -> Result<zbus::zvariant::OwnedFd, String> {
        manager()?
            .call("Inhibit", &(what, "TidalGPUI", reason, "delay"))
            .map_err(|error| error.to_string())
    }
}

/// Assina `PrepareForSleep` no logind: uma thread própria consome o sinal e
/// entrega [`Event::Suspending`]/[`Event::Resumed`] ao app. `Err` = sem
/// barramento de sistema (contêiner, CI): o app segue sem saber de
/// suspensões — e sem inibidor não há nada a soltar.
#[cfg(target_os = "linux")]
pub fn spawn_suspend_listener(
    mut on_event: impl FnMut(Event) + Send + 'static,
) -> Result<(), String> {
    let proxy = logind::manager()?;
    std::thread::Builder::new()
        .name("desktop-platform-power".to_owned())
        .spawn(move || {
            let Ok(signals) = proxy.receive_signal("PrepareForSleep") else {
                log::warn!("logind: não consegui assinar PrepareForSleep");
                return;
            };
            for message in signals {
                match message.body().deserialize::<bool>() {
                    Ok(sleeping) => on_event(if sleeping {
                        Event::Suspending
                    } else {
                        Event::Resumed
                    }),
                    Err(error) => log::warn!("logind: PrepareForSleep ilegível: {error}"),
                }
            }
        })
        .map_err(|error| error.to_string())?;
    Ok(())
}

/// Assina `PrepareForShutdown` no logind, segurando um inibidor `delay` de
/// `shutdown`: uma thread própria entrega um [`Ack`] a `on_shutdown` quando o
/// sistema vai desligar e solta o inibidor quando o app confirma (ou no teto
/// do `delay`). Desligamento cancelado: o inibidor volta. `Err` = sem
/// barramento de sistema.
#[cfg(target_os = "linux")]
pub fn spawn_shutdown_listener(
    reason: impl Into<String>,
    on_shutdown: impl FnMut(Ack) + Send + 'static,
) -> Result<(), String> {
    let proxy = logind::manager()?;
    let reason = reason.into();
    std::thread::Builder::new()
        .name("desktop-platform-shutdown".to_owned())
        .spawn(move || {
            let Ok(signals) = proxy.receive_signal("PrepareForShutdown") else {
                log::warn!("logind: não consegui assinar PrepareForShutdown");
                return;
            };
            let events = signals.filter_map(|message| {
                message
                    .body()
                    .deserialize::<bool>()
                    .inspect_err(|error| {
                        log::warn!("logind: PrepareForShutdown ilegível: {error}");
                    })
                    .ok()
            });
            watch_shutdown(
                events,
                &Logind("shutdown"),
                &reason,
                SHUTDOWN_GRACE,
                on_shutdown,
            );
        })
        .map_err(|error| error.to_string())?;
    Ok(())
}

/// O laço do desligamento: `true` em `events` é o sistema desligando,
/// `false` o desligamento cancelado.
#[cfg(target_os = "linux")]
fn watch_shutdown(
    events: impl Iterator<Item = bool>,
    inhibitor: &dyn Inhibitor,
    reason: &str,
    grace: Duration,
    mut on_shutdown: impl FnMut(Ack),
) {
    let mut held = inhibitor.begin(reason);
    for shutting_down in events {
        if shutting_down {
            let ack = Ack::default();
            on_shutdown(ack.clone());
            if !ack.wait(grace) {
                log::warn!("o app não confirmou o salvamento antes de desligar");
            }
            drop(held.take());
        } else if held.is_none() {
            held = inhibitor.begin(reason);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// O dublê do logind: conta os inibidores tomados; o drop de cada
    /// [`Activity`] decreta — o saldo é o que está seguro.
    struct Counting {
        live: Arc<AtomicUsize>,
    }

    impl Inhibitor for Counting {
        fn begin(&self, _reason: &str) -> Option<Activity> {
            self.live.fetch_add(1, Ordering::SeqCst);
            Some(Activity::for_test(Arc::clone(&self.live)))
        }
    }

    /// O logind recusou (sem barramento): nenhum inibidor, sem pânico.
    struct Refusing;

    impl Inhibitor for Refusing {
        fn begin(&self, _reason: &str) -> Option<Activity> {
            None
        }
    }

    #[test]
    fn power_budget_follows_occlusion() {
        // #given
        let normal = Conditions::default();
        // #then: janela mostrada e em foco, sistema normal
        assert_eq!(budget(normal, true, true), Budget::Normal);
        // #then: ninguém vendo a janela (escondida/ocluída) — o desenho para
        assert_eq!(budget(normal, false, true), Budget::Background, "oculta");
        // #then: tela apagada ou sessão travada — ninguém vendo também
        for conditions in [
            Conditions {
                display_off: true,
                ..normal
            },
            Conditions {
                locked: true,
                ..normal
            },
        ] {
            assert_eq!(budget(conditions, true, true), Budget::Background);
        }
        // #then: poupador de energia ou janela sem foco — metade do ritmo
        assert_eq!(
            budget(
                Conditions {
                    saver: true,
                    ..normal
                },
                true,
                true
            ),
            Budget::Saver
        );
        assert_eq!(budget(normal, true, false), Budget::Saver, "sem foco");
        // #then: bateria sozinha não é pedido de poupança
        assert_eq!(
            budget(
                Conditions {
                    on_battery: true,
                    ..normal
                },
                true,
                true
            ),
            Budget::Normal
        );
    }

    #[test]
    fn suspend_saves_session_and_acks() {
        // #given: tocando, com o inibidor seguro
        let live = Arc::new(AtomicUsize::new(0));
        let mut power = Power::with_inhibitor(
            Box::new(Counting {
                live: Arc::clone(&live),
            }),
            "TidalGPUI playback",
        );
        power.set_playback_active(true);
        assert!(power.holds_inhibitor(), "tocando: segura o inibidor");
        assert_eq!(live.load(Ordering::SeqCst), 1);

        // #when: o sistema avisa que vai dormir — o app grava a sessão (aqui,
        // o arquivo da conta) e confirma; o inibidor só solta DEPOIS.
        let ack = power.suspending();
        let session = tempfile::tempdir().expect("dir da sessão");
        std::fs::write(session.path().join("queue.json"), b"retrato do motor")
            .expect("grava a sessão");
        assert!(
            power.holds_inhibitor(),
            "durante a gravação o inibidor ainda segura (o delay do logind)"
        );

        // #when: a gravação acabou e o ack confirmou
        ack.done();
        power.suspend_done(ack, true);

        // #then: o inibidor solta, o sistema pode dormir, a sessão ficou
        assert!(
            !power.holds_inhibitor(),
            "depois da gravação o inibidor solta"
        );
        assert_eq!(live.load(Ordering::SeqCst), 0, "o inibidor foi solto");
        assert!(power.save_honored(), "o ack confirmou o salvamento");
        assert!(
            session.path().join("queue.json").exists(),
            "a sessão foi gravada antes de dormir"
        );

        // #then: a reprodução continua pedindo — o resume retoma o inibidor
        power.resumed();
        assert!(power.holds_inhibitor(), "o resume retoma o inibidor");
        assert_eq!(live.load(Ordering::SeqCst), 1);

        // #then: pausa solta; e, pausado, o resume NÃO retoma
        power.set_playback_active(false);
        assert!(!power.holds_inhibitor(), "pausa solta o inibidor");
        let ack = power.suspending();
        ack.done();
        power.suspend_done(ack, true);
        power.resumed();
        assert!(
            !power.holds_inhibitor(),
            "pausado: a suspensão não retoma nada"
        );
    }

    /// A confirmação do ack: o fio da energia espera (com teto) o app
    /// terminar o salvamento antes de soltar o sistema.
    #[test]
    fn the_ack_waits_for_done() {
        let ack = Ack::default();
        assert!(!ack.is_done());
        let waiter = ack.clone();
        let thread = std::thread::spawn(move || waiter.wait(Duration::from_secs(5)));
        std::thread::sleep(Duration::from_millis(50));
        ack.done();
        assert!(thread.join().expect("thread do ack"), "o ack confirmou");
        assert!(ack.is_done());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn shutdown_holds_the_inhibitor_until_the_ack() {
        // #given: o ouvinte do desligamento, com o app confirmando de outra
        // thread depois de olhar o inibidor
        let live = Arc::new(AtomicUsize::new(0));
        let inhibitor = Counting {
            live: Arc::clone(&live),
        };
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut workers = Vec::new();

        // #when: desliga, o desligamento é cancelado e desliga de novo
        watch_shutdown(
            [true, false, true].into_iter(),
            &inhibitor,
            "teste",
            Duration::from_secs(5),
            |ack| {
                let (live, seen) = (Arc::clone(&live), Arc::clone(&seen));
                workers.push(std::thread::spawn(move || {
                    seen.lock().expect("lock").push(live.load(Ordering::SeqCst));
                    ack.done();
                }));
            },
        );
        for worker in workers {
            worker.join().expect("thread do app");
        }

        // #then: seguro durante cada gravação (retomado após o cancelamento)
        // e solto no fim
        assert_eq!(*seen.lock().expect("lock"), vec![1, 1]);
        assert_eq!(live.load(Ordering::SeqCst), 0);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn shutdown_without_ack_releases_at_the_ceiling() {
        let live = Arc::new(AtomicUsize::new(0));
        let inhibitor = Counting {
            live: Arc::clone(&live),
        };
        let mut released = None;
        let events = [true].into_iter();

        watch_shutdown(
            events,
            &inhibitor,
            "teste",
            Duration::from_millis(20),
            |ack| {
                released = Some(ack);
            },
        );

        assert!(!released.expect("o app foi avisado").is_done());
        assert_eq!(live.load(Ordering::SeqCst), 0, "o sistema não fica preso");
    }

    #[test]
    fn a_refused_inhibitor_never_holds() {
        // #given
        let mut power = Power::with_inhibitor(Box::new(Refusing), "TidalGPUI playback");
        // #when / #then: sem logind, o app segue sem inibidor — e sem pânico
        power.set_playback_active(true);
        assert!(!power.holds_inhibitor(), "recusa: nada seguro");
        assert!(power.wanted(), "a reprodução continua pedindo");
        power.resumed();
        assert!(!power.holds_inhibitor(), "o resume também não segura");
    }
}
