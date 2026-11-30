//! Os testes da bandeja: a camada pura (menu, rótulo, decisão de fechar) sem
//! barramento; o barramento de verdade fica no teste `#[ignore]`.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::TestAppContext;

use super::{Close, Do, Entry, Item, Request, entries, on_close, resolve};
use crate::mpris::tests::{player, playing, seed};
use crate::mpris::{Action, perform};

/// O menu da bandeja é o dos comandos que o MPRIS já usa: cada item vira a
/// mesma `Action`, o rótulo de play/pause acompanha o player e um clique
/// chega de verdade ao `Player`.
#[gpui_kit::test]
async fn tray_menu_drives_player(cx: &mut TestAppContext) {
    // #then: a ordem do menu e o que cada item pede
    assert_eq!(
        entries(),
        vec![
            Entry::Item(Item::Show),
            Entry::Item(Item::PlayPause),
            Entry::Item(Item::Next),
            Entry::Item(Item::Previous),
            Entry::Separator,
            Entry::Item(Item::Quit),
        ]
    );
    assert_eq!(Item::Show.action(), Action::Raise);
    assert_eq!(Item::PlayPause.action(), Action::Toggle);
    assert_eq!(Item::Next.action(), Action::Next);
    assert_eq!(Item::Previous.action(), Action::Previous);
    assert_eq!(Item::Quit.action(), Action::Quit);

    // #then: o rótulo vira Pause tocando e Play parado; os outros não mudam
    assert_eq!(Item::PlayPause.label(false), "Play");
    assert_eq!(Item::PlayPause.label(true), "Pause");
    assert_eq!(Item::Next.label(true), Item::Next.label(false));

    // #then: o id volta ao item; o separador e o desconhecido não são item
    for item in [
        Item::Show,
        Item::PlayPause,
        Item::Next,
        Item::Previous,
        Item::Quit,
    ] {
        assert_eq!(Item::from_id(item.id()), Some(item));
    }
    assert_eq!(Item::from_id(0), None, "0 é a raiz do menu");
    assert_eq!(Item::from_id(super::SEPARATOR_ID), None);
    assert_eq!(Item::from_id(99), None);

    // #then: um clique no menu é a ação do item; o clique no ícone alterna
    assert_eq!(
        resolve(Request::Menu(Item::Next), true),
        Do::Act(Action::Next)
    );
    assert_eq!(resolve(Request::Activate, false), Do::Act(Action::Raise));
    assert_eq!(resolve(Request::Activate, true), Do::Hide);

    // #given: um player tocando, observado a cada comando que lhe chega
    let player = player(cx);
    seed(cx, &player, playing(7, false), 7);
    let window = cx
        .add_empty_window()
        .update(|window, _| window.window_handle());
    let notified = Rc::new(Cell::new(0_u32));
    let counter = Rc::clone(&notified);
    let _watch = cx.update(|cx| cx.observe(&player, move |_, _| counter.set(counter.get() + 1)));

    // #when: o usuário clica Pause, Next e Previous na bandeja
    for item in [Item::PlayPause, Item::Next, Item::Previous] {
        let before = notified.get();
        cx.update(|cx| perform(item.action(), &player, window, cx));
        cx.run_until_parked();
        // #then: o Player recebeu o comando (os três o notificam)
        assert!(notified.get() > before, "{item:?} não chegou ao player");
    }
}

/// Fechar a janela só esconde quando a bandeja está de fato à vista ou o
/// usuário pediu que fechar continue tocando; sem ela (watcher ausente,
/// host fora) esconder deixaria a janela inalcançável e o app invisível:
/// fecha de verdade e sai.
#[test]
fn close_hides_when_tray_shown_or_keeps_playing() {
    assert_eq!(on_close(true, true), Close::Hide);
    assert_eq!(on_close(true, false), Close::Hide);
    assert_eq!(on_close(false, true), Close::Hide);
    assert_eq!(on_close(false, false), Close::Quit);
}

/// "Quit" do menu é o caminho de saída que o app já tem: o `cx.quit()` do
/// quit cai no `on_app_quit` do player, que grava a sessão de fila (e manda
/// o play report). O teste fecha o app como o quit faz (`shutdown`) e confere
/// o arquivo da conta; a bandeja nunca sai por outro caminho.
#[gpui_kit::test]
async fn quit_saves_session_and_exits(cx: &mut TestAppContext) {
    // #then: Quit é a ação de sair; clicar no ícone jamais sai
    assert_eq!(
        resolve(Request::Menu(Item::Quit), false),
        Do::Act(Action::Quit)
    );
    assert_ne!(resolve(Request::Activate, true), Do::Act(Action::Quit));
    assert_ne!(resolve(Request::Activate, false), Do::Act(Action::Quit));

    // #given: um player com dir de state e conta, sem nada gravado
    let dir = tempfile::tempdir().expect("dir de state do teste");
    let player = crate::mpris::tests::player_in(cx, Some(dir.path().to_path_buf()));
    player.update(cx, |player, _| player.set_queue_account_for_test("42"));
    let file = crate::queue_session::file(dir.path(), "42");
    assert!(!file.exists());

    // #when: o app fecha (o que o `cx.quit()` dispara na plataforma real)
    cx.update(|cx| cx.shutdown());

    // #then: a sessão da fila foi gravada na saída
    assert!(file.exists(), "o quit não gravou a sessão de fila");
}

/// O ícone é ARGB32 do tamanho dito, transparente fora do disco e opaco no
/// centro.
#[test]
fn icon_pixmap_is_argb32() {
    let (w, h, data) = super::icon_pixmap(48);
    assert_eq!((w, h), (48, 48));
    assert_eq!(data.len(), 48 * 48 * 4);
    assert_eq!(data[..4], [0, 0, 0, 0], "o canto é transparente");
    let centre = (24 * 48 + 24) * 4;
    assert_eq!(data[centre], 255, "o centro é opaco");
}

/// No barramento de verdade, com um watcher falso: o servidor se registra, a
/// bandeja passa a "à vista", o menu sai pelo `GetLayout` e um `Event`
/// `clicked` chega como pedido. Precisa de sessão D-Bus:
/// `dbus-run-session -- cargo test -p tidalgpui tray::tests::bus -- --ignored`.
#[test]
#[ignore = "precisa de um barramento de sessão (dbus-run-session)"]
fn bus_registers_and_serves_menu() {
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::{Duration, Instant};

    struct Watcher(Arc<Mutex<Vec<String>>>);

    #[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
    impl Watcher {
        fn register_status_notifier_item(&self, service: String) {
            self.0.lock().expect("lock").push(service);
        }

        #[zbus(property)]
        fn registered_status_notifier_items(&self) -> Vec<String> {
            self.0.lock().expect("lock").clone()
        }

        #[zbus(property)]
        fn is_status_notifier_host_registered(&self) -> bool {
            true
        }
    }

    let registered = Arc::new(Mutex::new(Vec::new()));
    let _watcher = zbus::blocking::connection::Builder::session()
        .and_then(|b| b.name("org.kde.StatusNotifierWatcher"))
        .and_then(|b| b.serve_at("/StatusNotifierWatcher", Watcher(Arc::clone(&registered))))
        .and_then(|b| b.build())
        .expect("watcher falso na sessão D-Bus");

    let (request_tx, request_rx) = async_channel::bounded(8);
    let (wake_tx, wake_rx) = mpsc::channel();
    let shown = Arc::new(AtomicBool::new(false));
    let inbox = super::Inbox {
        live: Arc::new(super::Live {
            playing: AtomicBool::new(false),
            revision: AtomicU32::new(1),
        }),
        requests: request_tx,
    };
    super::spawn_service(inbox, Arc::clone(&shown), wake_rx).expect("thread");

    // O registro e a conferência levam um instante: até 3 s.
    let deadline = Instant::now() + Duration::from_secs(3);
    while !shown.load(Ordering::Relaxed) {
        assert!(Instant::now() < deadline, "a bandeja não ficou à vista");
        std::thread::sleep(Duration::from_millis(50));
    }
    let service = registered.lock().expect("lock")[0].clone();
    assert!(service.starts_with("org.kde.StatusNotifierItem-"));

    let connection = zbus::blocking::Connection::session().expect("sessão D-Bus");
    let menu = zbus::blocking::Proxy::new(
        &connection,
        service.as_str(),
        super::MENU_PATH,
        super::MENU_IFACE,
    )
    .expect("proxy do menu");
    let reply = menu
        .call_method("GetLayout", &(0_i32, -1_i32, Vec::<String>::new()))
        .expect("GetLayout");
    let (_revision, (root, _props, children)): (u32, super::Layout) =
        reply.body().deserialize().expect("layout (u(ia{sv}av))");
    assert_eq!(root, 0);
    assert_eq!(children.len(), 6, "quatro ações, separador e Quit");

    menu.call_method(
        "Event",
        &(
            super::Item::Next.id(),
            "clicked",
            zbus::zvariant::Value::from(0_i32),
            0_u32,
        ),
    )
    .expect("Event");
    assert_eq!(
        request_rx.recv_blocking().expect("pedido"),
        super::Request::Menu(super::Item::Next)
    );

    // O clique no ícone chega como `Activate`.
    let item = zbus::blocking::Proxy::new(
        &connection,
        service.as_str(),
        super::ITEM_PATH,
        "org.kde.StatusNotifierItem",
    )
    .expect("proxy do item");
    item.call_method("Activate", &(0_i32, 0_i32))
        .expect("Activate");
    assert_eq!(
        request_rx.recv_blocking().expect("pedido"),
        super::Request::Activate
    );
    drop(wake_tx);
}
