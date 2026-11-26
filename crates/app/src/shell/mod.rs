//! Esqueleto da janela do TIDAL: barra de título própria, sidebar, top bar,
//! área de conteúdo e player bar.
//!
//! Nesta fase tudo é placeholder estático; as fases seguintes preenchem as
//! regiões sem mudar essa composição.

use gpui_kit::component::{TitleBar, v_flex};
use gpui_kit::{Context, IntoElement, ParentElement, Render, Styled, Window, div};

use crate::theme::hsla;
use crate::theme::tokens::color;

/// A janela do TIDAL.
pub struct Shell;

impl Shell {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self
    }
}

impl Render for Shell {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .bg(hsla(color::WINDOW_BG))
            .text_color(hsla(color::TEXT_10))
            // A barra de título própria mostra só os controles de janela.
            .child(TitleBar::new().bg(hsla(color::WINDOW_BG)))
            // Corpo da janela (sidebar + conteúdo), vazio por enquanto.
            .child(div().flex_1().min_h_0())
    }
}
