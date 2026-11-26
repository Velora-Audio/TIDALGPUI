//! Esqueleto da janela do TIDAL: barra de título própria, sidebar, top bar,
//! área de conteúdo e player bar.
//!
//! Nesta fase tudo é placeholder estático; as fases seguintes preenchem as
//! regiões sem mudar essa composição.

mod sidebar;

pub use sidebar::Sidebar;

use gpui_kit::component::{Icon, Sizable, TitleBar, h_flex, v_flex};
use gpui_kit::{Context, FontWeight, IntoElement, ParentElement, Render, Styled, Window, px};

use crate::theme::hsla;
use crate::theme::tokens::{color, typography};

/// Aplica um `TextStyle` de `theme::tokens::typography` a qualquer elemento
/// `Styled` (tamanho, altura de linha e peso; o tracking não existe no gpui).
pub(crate) fn with_text_style<T: Styled>(element: T, style: typography::TextStyle) -> T {
    element
        .text_size(px(style.size))
        .line_height(px(style.line_height))
        .font_weight(FontWeight::from(style.weight as f32))
}

/// Ícone próprio de `assets/icons`, servido como `icons/<nome>.svg`.
pub(crate) fn icon(path: &str, size: f32) -> Icon {
    Icon::empty().path(path).with_size(px(size))
}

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
            .child(
                h_flex()
                    .items_stretch()
                    .flex_1()
                    .min_h_0()
                    .child(Sidebar)
                    // Coluna principal (top bar + conteúdo), vazia por enquanto.
                    .child(v_flex().flex_1().min_w_0().min_h_0()),
            )
    }
}
