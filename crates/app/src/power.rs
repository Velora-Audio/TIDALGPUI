//! Energia no app: o inibidor de sono (`delay` do logind) enquanto toca, o
//! salvamento da sessão de fila quando o sistema avisa que vai dormir, a
//! volta dele no resume e a saída pedida pelo sistema (desligamento e
//! SIGTERM).
//!
//! O fio vive aqui (o `desktop-platform` não conhece GPUI): threads próprias
//! escutam o `PrepareForSleep` e o `PrepareForShutdown` do logind e uma
//! tarefa do runtime escuta o SIGTERM (o que o encerramento da sessão manda,
//! inclusive no logout); todos só empurram o aviso por um canal, e as
//! tarefas de baixo o consomem na thread da interface, onde o [`Player`] pode
//! ser atualizado. O inibidor de sono segue a reprodução pelo observador do
//! player.
//!
//! O SIGTERM usa o `tokio::signal` (a feature `signal` do tokio, ligada no
//! `Cargo.toml` do app; o `signal-hook-registry` por trás dela já estava no
//! lock). Registrado o handler, o sinal deixa de matar o processo sozinho: se
//! a thread da interface travar, resta o SIGKILL (o systemd o manda no teto
//! dele).
//!
//! O orçamento de desenho ([`desktop_platform::power::Budget`]) fica sem fio
//! por ora: o GPUI 0.2.2 não expõe evento de janela oculta/ocluída (só o
//! foco, via `on_active_status_change`) — a regra pura já está testada no
//! `desktop-platform`; ligá-la ao desenho é o follow-up documentado da fase.

use std::cell::RefCell;
use std::rc::Rc;

use desktop_platform::power::{Ack, Event};
use gpui_kit::{App, Entity, Subscription, Task, WeakEntity};

use crate::player::Player;

/// Por que o app segura o inibidor (aparece em `systemd-inhibit`/loginctl).
const INHIBIT_REASON: &str = "TidalGPUI playback";

/// O mesmo, para o inibidor do desligamento (seguro enquanto o app roda).
#[cfg(target_os = "linux")]
const SHUTDOWN_REASON: &str = "TidalGPUI saves the playback queue";

/// Mantém vivos o observador do player e as tarefas que consomem os avisos do
/// sistema; soltá-los desliga a energia.
pub(crate) struct PowerHandle {
    _observe: Subscription,
    _drain: Task<()>,
    _exit: Task<()>,
}

/// Liga a energia ao app: o inibidor segue o player (toca = segura), o
/// `PrepareForSleep` do logind vira salvamento da sessão de fila e o
/// desligamento ou o SIGTERM viram a saída do app.
pub(crate) fn attach(cx: &mut App, player: &Entity<Player>) -> PowerHandle {
    let power = Rc::new(RefCell::new(desktop_platform::power::Power::new(
        INHIBIT_REASON,
    )));

    // O inibidor segue a reprodução: cada mudança do player sincroniza (o
    // tique de posição notifica a cada 250 ms; sync é um `bool` igual — barato).
    let sync = Rc::clone(&power);
    let watch = player.clone();
    let observe = cx.observe(player, move |_, cx| {
        let playing = watch.read(cx).is_playing();
        sync.borrow_mut().set_playback_active(playing);
    });

    // O fio do logind: uma thread própria escuta o PrepareForSleep e empurra
    // os eventos; a tarefa de baixo os consome na thread da interface, onde
    // o Player pode ser atualizado.
    let (tx, rx) = async_channel::unbounded::<Event>();
    #[cfg(target_os = "linux")]
    if let Err(error) = desktop_platform::power::spawn_suspend_listener(move |event| {
        let _ = tx.try_send(event);
    }) {
        log::info!("sem avisos de suspensão do logind: {error}");
    }
    #[cfg(not(target_os = "linux"))]
    drop(tx);

    // O consumidor, na thread da interface. A gravação roda FORA do
    // empréstimo do Power: o update do player pode disparar efeitos (os
    // observadores dele correm dentro do update), e um borrow_mut aninhado
    // entraria em pânico — o ack viaja de uma fase à outra.
    let (exit_tx, exit_rx) = async_channel::unbounded::<Ack>();
    listen_for_exit(exit_tx);
    let exit = serve_exit(cx, player.downgrade(), exit_rx, |cx| cx.quit());

    let player = player.downgrade();
    let drain = cx.spawn(async move |cx| {
        while let Ok(event) = rx.recv().await {
            match event {
                Event::Suspending => {
                    let ack = power.borrow_mut().suspending();
                    let saved = player
                        .update(cx, |player, _| player.save_queue_session())
                        .is_ok();
                    power.borrow_mut().suspend_done(ack, saved);
                }
                Event::Resumed => power.borrow_mut().resumed(),
            }
        }
    });
    PowerHandle {
        _observe: observe,
        _drain: drain,
        _exit: exit,
    }
}

/// Liga o desligamento do logind e o SIGTERM ao canal da saída. Os dois só
/// avisam: quem trabalha é a thread da interface ([`serve_exit`]).
fn listen_for_exit(requests: async_channel::Sender<Ack>) {
    // Nos testes não: o inibidor seria o da máquina e o handler do sinal vale
    // para o processo de teste inteiro.
    if cfg!(test) {
        return;
    }
    #[cfg(target_os = "linux")]
    {
        let shutdown = requests.clone();
        if let Err(error) =
            desktop_platform::power::spawn_shutdown_listener(SHUTDOWN_REASON, move |ack| {
                let _ = shutdown.try_send(ack);
            })
        {
            log::info!("sem avisos de desligamento do logind: {error}");
        }
    }
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};

        let _runtime = crate::runtime::runtime().enter();
        match signal(SignalKind::terminate()) {
            Ok(mut terminate) => {
                crate::runtime::spawn(async move {
                    while terminate.recv().await.is_some() {
                        // Ninguém espera a confirmação de um sinal.
                        let _ = requests.try_send(Ack::default());
                    }
                });
            }
            Err(error) => log::warn!("sem o aviso de SIGTERM: {error}"),
        }
    }
    #[cfg(not(unix))]
    drop(requests);
}

/// Atende a saída pedida pelo sistema: grava a sessão de fila, manda o play
/// report, confirma ([`Ack::done`], o que solta o inibidor do desligamento) e
/// sai por `quit`. Não dá para deixar isso só para o quit: o GPUI espera os
/// observadores dele por 200 ms.
fn serve_exit(
    cx: &mut App,
    player: WeakEntity<Player>,
    requests: async_channel::Receiver<Ack>,
    quit: impl Fn(&mut App) + 'static,
) -> Task<()> {
    cx.spawn(async move |cx| {
        while let Ok(ack) = requests.recv().await {
            if let Ok(flush) = player.update(cx, |player, _| player.prepare_quit()) {
                flush.await;
            }
            ack.done();
            cx.update(|cx| quit(cx));
        }
    })
}

#[cfg(test)]
mod tests {
    use desktop_platform::power::Ack;
    use gpui_kit::TestAppContext;

    use crate::play_report::{Playback, Report, ReportTrack};

    /// O desligamento (ou o SIGTERM) chega com a janela escondida na bandeja:
    /// a sessão de fila vai ao disco e o play report encerra a listen em curso
    /// ANTES da confirmação — só então o app sai.
    #[gpui_kit::test]
    async fn shutdown_saves_session_and_quits(cx: &mut TestAppContext) {
        // #given: um player com conta e uma faixa tocando no play report
        let dir = tempfile::tempdir().expect("dir de state do teste");
        let player = crate::mpris::tests::player_in(cx, Some(dir.path().to_path_buf()));
        player.update(cx, |player, _| {
            player.set_queue_account_for_test("42");
            for (sequence, playback) in [(1, Playback::Loading), (2, Playback::Playing)] {
                player.report_for_test(&Report {
                    sequence,
                    track: Some(ReportTrack {
                        id: 7,
                        uri: "tidal:track:7".into(),
                        duration_ms: 600_000,
                        quality: None,
                        meta: Default::default(),
                    }),
                    playback,
                    position_ms: 0,
                    seek_sequence: 0,
                    context_uri: "tidal:album:9".into(),
                });
            }
        });
        let session = crate::queue_session::file(dir.path(), "42");
        let listens = dir.path().join(crate::play_report::LISTENS_FILE);
        assert!(!session.exists() && !listens.exists());

        let (requests, inbox) = async_channel::unbounded::<Ack>();
        let (quits, quit) = async_channel::unbounded();
        let ack = Ack::default();
        let seen = ack.clone();
        let _serve = cx.update(|cx| {
            super::serve_exit(cx, player.downgrade(), inbox, move |_| {
                let _ = quits.try_send((session.exists(), listens.exists(), seen.is_done()));
            })
        });

        // #when: o sistema pede a saída
        requests.try_send(ack).expect("pedido de saída");

        // #then: ao sair, a sessão e a listen já estavam no disco e confirmadas
        let (session_saved, listen_flushed, acked) = quit.recv().await.expect("o app saiu");
        assert!(session_saved, "a sessão de fila não foi gravada");
        assert!(listen_flushed, "o play report não encerrou a listen");
        assert!(acked, "a saída não foi confirmada");
    }
}
