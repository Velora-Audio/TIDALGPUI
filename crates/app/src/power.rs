//! Energia no app: o inibidor de sono (`delay` do logind) enquanto toca, o
//! salvamento da sessão de fila quando o sistema avisa que vai dormir e a
//! volta dele no resume.
//!
//! O fio vive aqui (o `desktop-platform` não conhece GPUI): uma thread
//! própria escuta o `PrepareForSleep` do logind e empurra os eventos por um
//! canal; a tarefa de baixo os consome na thread da interface, onde o
//! [`Player`] pode ser atualizado. O inibidor segue a reprodução pelo
//! observador do player.
//!
//! O orçamento de desenho ([`desktop_platform::power::Budget`]) fica sem fio
//! por ora: o GPUI 0.2.2 não expõe evento de janela oculta/ocluída (só o
//! foco, via `on_active_status_change`) — a regra pura já está testada no
//! `desktop-platform`; ligá-la ao desenho é o follow-up documentado da fase.

use std::cell::RefCell;
use std::rc::Rc;

use desktop_platform::power::Event;
use gpui_kit::{App, Entity, Subscription, Task};

use crate::player::Player;

/// Por que o app segura o inibidor (aparece em `systemd-inhibit`/loginctl).
const INHIBIT_REASON: &str = "TidalGPUI playback";

/// Mantém vivos o observador do player e a tarefa que consome os avisos do
/// logind; soltá-los desliga a energia.
pub(crate) struct PowerHandle {
    _observe: Subscription,
    _drain: Task<()>,
}

/// Liga a energia ao app: o inibidor segue o player (toca = segura) e o
/// `PrepareForSleep` do logind vira salvamento da sessão de fila.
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
    }
}
