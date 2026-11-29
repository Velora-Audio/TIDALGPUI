use std::time::Duration;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext, Context, IntoElement, ParentElement, Render, Styled, TestAppContext, Window, div,
    px,
};

use super::{BAND, block, painted_sweeps, sweep_center};

#[test]
fn sweep_crosses_the_window_every_1_2_s() {
    let at = |secs: f32| sweep_center(Duration::from_secs_f32(secs), 1000.0);
    assert_eq!(at(0.0), -BAND);
    assert!((at(0.6) - 500.0).abs() < 1.0);
    assert!((at(1.2) - at(0.0)).abs() < 1.0);
}

struct Blocks;

impl Render for Blocks {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use crate::theme::ActiveTidalTheme;
        let tidal = cx.tidal().clone();
        div().child(block(&tidal).w(px(200.0)).h(px(20.0)))
    }
}

#[gpui_kit::test]
fn block_paints_the_sweep(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::init(cx);
    });
    let window = cx.add_window(|_, _| Blocks);
    let before = painted_sweeps();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
    })
    .unwrap();
    let _ = cx.new(|_| ());
    assert!(painted_sweeps() > before, "o brilho não foi desenhado");
}
