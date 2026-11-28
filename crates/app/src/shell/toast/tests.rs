//! Os avisos pelo relógio falso do executor de teste.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, WindowOptions};

use super::{Toast, Toasts};

fn messages(cx: &mut TestAppContext, toasts: &Entity<Toasts>) -> Vec<String> {
    toasts.read_with(cx, |toasts, _| toasts.messages())
}

fn advance(cx: &mut TestAppContext, millis: u64) {
    cx.executor().advance_clock(Duration::from_millis(millis));
    cx.run_until_parked();
}

/// A confirmação vive 5,5 s e o erro 8 s: ele é lido, não só visto.
#[gpui_kit::test]
fn toast_expires_and_errors_stay_longer(cx: &mut TestAppContext) {
    let toasts = cx.update(|cx| cx.new(|_| Toasts::default()));
    toasts.update(cx, |toasts, cx| {
        toasts.info("Added to My Collection", cx);
        toasts.error("Could not add the track", cx);
    });
    cx.run_until_parked();
    assert_eq!(
        messages(cx, &toasts),
        ["Added to My Collection", "Could not add the track"],
        "o mais novo por último (embaixo na pilha)"
    );

    advance(cx, 5400);
    assert_eq!(messages(cx, &toasts).len(), 2, "ambos antes de 5,5 s");

    advance(cx, 200);
    assert_eq!(
        messages(cx, &toasts),
        ["Could not add the track"],
        "a confirmação saiu aos 5,5 s e o erro ficou"
    );

    advance(cx, 2300);
    assert_eq!(messages(cx, &toasts).len(), 1, "o erro antes de 8 s");

    advance(cx, 200);
    assert!(messages(cx, &toasts).is_empty(), "o erro saiu aos 8 s");
}

/// A mesma mensagem de novo não empilha: conta, recomeça o relógio e vai
/// para baixo; no máximo três aparecem.
#[gpui_kit::test]
fn repeated_toast_counts_and_stack_keeps_three(cx: &mut TestAppContext) {
    let toasts = cx.update(|cx| cx.new(|_| Toasts::default()));
    toasts.update(cx, |toasts, cx| toasts.info("one", cx));
    advance(cx, 5000);
    toasts.update(cx, |toasts, cx| toasts.info("one", cx));
    advance(cx, 5000);
    assert_eq!(messages(cx, &toasts), ["one"], "o relógio recomeçou");
    toasts.read_with(cx, |toasts, _| assert_eq!(toasts.find("one").count, 2));

    toasts.update(cx, |toasts, cx| {
        toasts.info("two", cx);
        toasts.info("three", cx);
        toasts.info("four", cx);
    });
    assert_eq!(
        messages(cx, &toasts),
        ["two", "three", "four"],
        "o mais velho sai primeiro"
    );
}

/// O ponteiro em cima para o relógio; ao sair ele segue de onde parou.
#[gpui_kit::test]
fn hovering_a_toast_stops_its_clock(cx: &mut TestAppContext) {
    let toasts = cx.update(|cx| cx.new(|_| Toasts::default()));
    toasts.update(cx, |toasts, cx| toasts.info("held", cx));
    advance(cx, 3000);
    let id = toasts.read_with(cx, |toasts, _| toasts.find("held").id);
    toasts.update(cx, |toasts, cx| toasts.hover(id, true, cx));
    advance(cx, 20_000);
    assert_eq!(messages(cx, &toasts), ["held"], "parado sob o ponteiro");
    toasts.update(cx, |toasts, cx| toasts.hover(id, false, cx));
    advance(cx, 2400);
    assert_eq!(messages(cx, &toasts), ["held"], "faltavam 2,5 s");
    advance(cx, 200);
    assert!(messages(cx, &toasts).is_empty());
}

/// O botão do cartão roda a ação e leva o aviso junto.
#[gpui_kit::test]
fn toast_action_runs_and_dismisses(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::init(cx);
        // Sem os fades o cartão não pede quadros: o clique é no lugar final.
        cx.set_reduce_motion(true);
    });
    let (window, toasts) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|_| Toasts::default())
        })
        .expect("janela de teste")
    });
    let ran = Rc::new(Cell::new(false));
    let flag = ran.clone();
    toasts.update(cx, |toasts, cx| {
        toasts.show(
            Toast::info("Removed").action("Undo", move |_| flag.set(true)),
            cx,
        );
    });
    let id = toasts.read_with(cx, |toasts, _| toasts.find("Removed").id);
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click(format!("toast-action-{id}"), cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(ran.get(), "a ação rodou");
    assert!(messages(cx, &toasts).is_empty(), "o aviso saiu");
}
