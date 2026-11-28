//! Pede ao servidor de som para largar uma placa de som.
//!
//! O PipeWire (via WirePlumber) e o PulseAudio seguram aberta cada placa que
//! usam, então um open ALSA direto de `hw:` falha como ocupado. Ambos seguem
//! o protocolo de reserva de dispositivo do desktop
//! (`org.freedesktop.ReserveDevice1`, o do JACK): quem tem o nome de barramento
//! `…ReserveDevice1.AudioN` segura a placa N, e é convidado a largá-la com
//! `RequestRelease`. Os servidores reservam suas placas com prioridade baixa e
//! as largam para quem pedir com uma mais alta, e as retomam quando o nome
//! fica livre de novo. Isto segura o nome enquanto o TidalGPUI toca
//! bit-perfect.
//!
//! Portado do `reserve.rs` do TidalFast (~verbatim, ruling da F5): mesma
//! dança em duas fases, mesma prioridade, mesmo `RequestRelease` sempre falso
//! (seguramos até o drop, os outros esperam o nome), mesma thread própria com
//! runtime current-thread e mesmo timeout.

use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use zbus::fdo::{RequestNameFlags, RequestNameReply};

/// Acima dos servidores de som (PulseAudio 0, WirePlumber −20) e abaixo do
/// JACK, para que um servidor pro-audio ainda possa tomar a placa da gente.
const PRIORITY: i32 = 10;
/// Quanto a troca toda pode durar.
const TIMEOUT: Duration = Duration::from_secs(3);
/// Quanto o drop espera o barramento confirmar a devolução do nome. Pause,
/// stop e quit passam por ele; sem resposta, o nome sai junto com a conexão.
const RELEASE_TIMEOUT: Duration = Duration::from_millis(500);

/// No que a reserva resultou.
#[derive(Debug)]
pub(super) enum Outcome {
    /// O TidalGPUI segura a placa; o servidor de som a largou.
    Held(Reservation),
    /// Outro programa segura a placa e não largou.
    Refused(String),
    /// Sem barramento de sessão, ou nada ali fala o protocolo: a placa é
    /// aberta sem pedir.
    Unavailable,
}

/// A reserva da placa, segurada até o drop.
///
/// `pub(crate)` (em vez do `pub(super)` do TidalFast): o backend real da
/// saída exclusiva a carrega no seu tipo associado.
#[derive(Debug)]
pub(crate) struct Reservation {
    release: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Reservation {
    fn drop(&mut self) {
        drop(self.release.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn bus_name(card: i32) -> String {
    format!("org.freedesktop.ReserveDevice1.Audio{card}")
}

fn object_path(card: i32) -> String {
    format!("/org/freedesktop/ReserveDevice1/Audio{card}")
}

/// O que os outros programas veem da reserva.
struct Reserved {
    device: String,
}

#[zbus::interface(name = "org.freedesktop.ReserveDevice1")]
impl Reserved {
    /// O TidalGPUI larga a placa quando para de tocar, não a pedido: quem a
    /// quer espera o nome ficar livre.
    fn request_release(&self, _priority: i32) -> bool {
        false
    }

    #[zbus(property)]
    fn priority(&self) -> i32 {
        PRIORITY
    }

    #[zbus(property)]
    fn application_name(&self) -> String {
        "TidalGPUI".into()
    }

    #[zbus(property)]
    fn application_device_name(&self) -> String {
        self.device.clone()
    }
}

/// Reserva a placa `card` (seu índice ALSA), pedindo a quem a segura para
/// largar. `device` nomeia a placa para os outros programas.
pub(super) fn acquire(card: i32, device: &str) -> Outcome {
    let (answer, outcome) = mpsc::channel();
    let (release, released) = tokio::sync::oneshot::channel::<()>();
    let device = device.to_string();
    let spawned = thread::Builder::new()
        .name("alsa-reserve".into())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(error) => {
                    log::debug!("reserva de dispositivo: sem runtime: {error}");
                    let _ = answer.send(Err(None));
                    return;
                }
            };
            runtime.block_on(async move {
                match reserve(card, device).await {
                    Ok(connection) => {
                        let _ = answer.send(Ok(()));
                        // Segurada até a reserva ser dropada.
                        let _ = released.await;
                        // Espera a devolução para o resume seguinte achar o
                        // nome livre.
                        let release = connection.release_name(bus_name(card));
                        if tokio::time::timeout(RELEASE_TIMEOUT, release)
                            .await
                            .is_err()
                        {
                            log::debug!("reserva da placa {card}: o barramento não respondeu");
                        }
                    }
                    Err(refusal) => {
                        let _ = answer.send(Err(refusal));
                    }
                }
            });
        });
    let thread = match spawned {
        Ok(thread) => thread,
        Err(_) => return Outcome::Unavailable,
    };
    match outcome.recv_timeout(TIMEOUT) {
        Ok(Ok(())) => Outcome::Held(Reservation {
            release: Some(release),
            thread: Some(thread),
        }),
        Ok(Err(Some(owner))) => {
            let _ = thread.join();
            Outcome::Refused(owner)
        }
        Ok(Err(None)) => {
            let _ = thread.join();
            Outcome::Unavailable
        }
        Err(_) => {
            // O barramento não respondeu; a thread termina quando suas
            // chamadas falharem ou o canal de release fechar.
            drop(release);
            log::debug!("reserva de dispositivo para a placa {card} expirou");
            Outcome::Unavailable
        }
    }
}

/// `Err(Some(dono))`: o detentor não largou; `Err(None)`: o protocolo não
/// está disponível.
async fn reserve(card: i32, device: String) -> Result<zbus::Connection, Option<String>> {
    let unavailable = |error: zbus::Error| {
        log::debug!("reserva de dispositivo para a placa {card}: {error}");
        None
    };
    let name = bus_name(card);
    let path = object_path(card);
    let connection = zbus::connection::Builder::session()
        .and_then(|builder| builder.serve_at(path.as_str(), Reserved { device }))
        .map_err(unavailable)?
        .build()
        .await
        .map_err(unavailable)?;
    let flags = RequestNameFlags::DoNotQueue.into();
    if owned(
        connection
            .request_name_with_flags(name.as_str(), flags)
            .await,
    )
    .map_err(unavailable)?
    {
        return Ok(connection);
    }
    // Alguém segura a placa: pede para largar.
    let owner = zbus::Proxy::new(
        &connection,
        name.as_str(),
        path.as_str(),
        "org.freedesktop.ReserveDevice1",
    )
    .await
    .map_err(unavailable)?;
    let holder: String = owner
        .get_property("ApplicationName")
        .await
        .unwrap_or_else(|_| "outro programa".into());
    let released: bool = match owner.call("RequestRelease", &(PRIORITY,)).await {
        Ok(released) => released,
        Err(error) => {
            log::debug!("reserva de dispositivo: {holder} não respondeu: {error}");
            false
        }
    };
    if !released {
        return Err(Some(holder));
    }
    let flags = RequestNameFlags::DoNotQueue | RequestNameFlags::ReplaceExisting;
    if owned(
        connection
            .request_name_with_flags(name.as_str(), flags)
            .await,
    )
    .map_err(unavailable)?
    {
        log::info!("{holder} largou a placa de som {card} para a reprodução bit-perfect");
        Ok(connection)
    } else {
        Err(Some(holder))
    }
}

/// Se um pedido de nome fez da conexão a dona do nome. O zbus reporta um
/// nome que outro segura como `NameTaken`.
fn owned(reply: zbus::Result<RequestNameReply>) -> zbus::Result<bool> {
    match reply {
        Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner) => Ok(true),
        Ok(RequestNameReply::Exists | RequestNameReply::InQueue) | Err(zbus::Error::NameTaken) => {
            Ok(false)
        }
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Um servidor de som segurando uma placa, largando quando pedem ou não.
    struct Holder {
        releases: bool,
    }

    #[zbus::interface(name = "org.freedesktop.ReserveDevice1")]
    impl Holder {
        fn request_release(&self, priority: i32) -> bool {
            self.releases && priority > 0
        }

        #[zbus(property)]
        fn application_name(&self) -> String {
            "Fake sound server".into()
        }
    }

    async fn hold(card: i32, releases: bool) -> zbus::Connection {
        let connection = zbus::connection::Builder::session()
            .unwrap()
            .serve_at(object_path(card), Holder { releases })
            .unwrap()
            .build()
            .await
            .unwrap();
        let flags = RequestNameFlags::DoNotQueue | RequestNameFlags::AllowReplacement;
        connection
            .request_name_with_flags(bus_name(card), flags)
            .await
            .unwrap();
        connection
    }

    /// Roda os filhos num barramento de sessão privado, para nunca pedir
    /// nada ao servidor de som de verdade. Sem `dbus-run-session`, pula
    /// (o `check.sh` continua verde).
    fn run_on_private_bus(test: &str) -> Option<()> {
        const CHILD: &str = "TIDALGPUI_RESERVE_PRIVATE_BUS";
        if std::env::var_os(CHILD).is_none() {
            let slug = test.replace(':', "-");
            let root = std::env::temp_dir().join(format!(
                "tidalgpui-reserve-bus-{}-{slug}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir(&root).ok()?;
            let config = root.join("session.conf");
            std::fs::write(&config, r#"<busconfig><type>session</type><listen>unix:tmpdir=/tmp</listen><auth>EXTERNAL</auth><policy context="default"><allow own="*"/><allow send_destination="*"/><allow receive_sender="*"/></policy></busconfig>"#).ok()?;
            let result = std::process::Command::new("dbus-run-session")
                .arg("--config-file")
                .arg(&config)
                .arg("--")
                .arg(std::env::current_exe().ok()?)
                .args(["--exact", test, "--nocapture"])
                .env(CHILD, "1")
                .output();
            let _ = std::fs::remove_dir_all(root);
            let Ok(result) = result else {
                eprintln!("dbus-run-session não instalado; pulado");
                return None;
            };
            assert!(
                result.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            );
            return None;
        }
        Some(())
    }

    /// A reserva segura contra um segundo claim: quem pede depois é recusado
    /// com o nosso nome, e um detentor teimoso é nomeado na recusa.
    #[test]
    fn reserve_holds_against_second_claim() {
        if run_on_private_bus("exclusive::reserve::tests::reserve_holds_against_second_claim")
            .is_none()
        {
            return;
        }
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        // Ninguém segura a placa 97: ela é simplesmente nossa.
        assert!(matches!(acquire(97, "Placa livre"), Outcome::Held(_)));
        // A placa 98 tem um detentor que larga; o nome é nosso até o drop.
        let _server = runtime.block_on(hold(98, true));
        let held = acquire(98, "Placa de teste");
        assert!(matches!(held, Outcome::Held(_)), "{held:?}");
        // Um segundo claim da mesma placa é recusado com o nosso nome.
        match acquire(98, "Segunda tentativa") {
            Outcome::Refused(holder) => assert_eq!(holder, "TidalGPUI"),
            other => panic!("o segundo claim deveria ser recusado: {other:?}"),
        }
        drop(held);
        // A placa 99 tem um detentor teimoso: a recusa o nomeia.
        let _stubborn = runtime.block_on(hold(99, false));
        match acquire(99, "Placa de teste") {
            Outcome::Refused(holder) => assert_eq!(holder, "Fake sound server"),
            other => panic!("{other:?}"),
        }
    }

    /// Um barramento travado (o fim da sessão) não prende quem solta a
    /// reserva: pause, stop e quit passam por esse drop.
    #[test]
    fn reserve_drop_returns_on_a_stuck_bus() {
        if run_on_private_bus("exclusive::reserve::tests::reserve_drop_returns_on_a_stuck_bus")
            .is_none()
        {
            return;
        }
        // #given: a placa reservada e o daemon do barramento privado parado
        let held = acquire(95, "Placa de teste");
        assert!(matches!(held, Outcome::Held(_)), "{held:?}");
        let bus = zbus::blocking::Connection::session().expect("barramento privado");
        let daemon: u32 = zbus::blocking::fdo::DBusProxy::new(&bus)
            .expect("proxy do daemon")
            .get_connection_unix_process_id("org.freedesktop.DBus".try_into().expect("nome"))
            .expect("pid do daemon");
        assert_ne!(daemon, std::process::id());
        let signal = |signal: &str| {
            let status = std::process::Command::new("kill")
                .args([signal, &daemon.to_string()])
                .status()
                .expect("kill");
            assert!(status.success(), "kill {signal}");
        };
        signal("-STOP");

        // #when: o drop, numa thread à parte para o teste não travar junto
        let (done, dropped) = mpsc::channel();
        thread::spawn(move || {
            drop(held);
            let _ = done.send(());
        });
        let returned = dropped.recv_timeout(Duration::from_secs(2));
        signal("-CONT");

        // #then
        assert!(returned.is_ok(), "o drop ficou preso no barramento");
    }

    /// A reserva solta no drop — e o ciclo de pause (largar) + resume
    /// (retomar) é o mesmo drop + novo acquire.
    #[test]
    fn reserve_released_on_drop_and_on_pause() {
        if run_on_private_bus("exclusive::reserve::tests::reserve_released_on_drop_and_on_pause")
            .is_none()
        {
            return;
        }
        // Segura a placa 96...
        let held = acquire(96, "Placa de teste");
        assert!(matches!(held, Outcome::Held(_)), "{held:?}");
        // ...larga no drop (é o que o pause da saída exclusiva faz: drena,
        // fecha e solta a reserva junto)...
        drop(held);
        // ...e a placa fica livre de novo.
        assert!(
            matches!(acquire(96, "Placa de teste"), Outcome::Held(_)),
            "o drop deveria liberar o nome"
        );
        // O ciclo pause/resume: resume retoma o que o pause largou.
        let playing = acquire(96, "Placa de teste");
        assert!(matches!(playing, Outcome::Held(_)), "{playing:?}");
        drop(playing); // pause: solta
        assert!(
            matches!(acquire(96, "Placa de teste"), Outcome::Held(_)),
            "o resume deveria retomar a reserva"
        );
    }
}
