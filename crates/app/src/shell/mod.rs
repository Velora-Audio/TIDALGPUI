//! Esqueleto da janela do TIDAL: barra de título própria, sidebar, top bar,
//! área de conteúdo e player bar.
//!
//! Nesta fase tudo é placeholder estático; as fases seguintes preenchem as
//! regiões sem mudar essa composição.

mod player_bar;
mod sidebar;
mod top_bar;

pub use player_bar::PlayerBar;
pub use sidebar::Sidebar;
pub use top_bar::TopBar;

use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{Icon, Sizable, TitleBar, h_flex, v_flex};
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Render, Styled, Window,
    div, px,
};

use crate::theme::hsla;
use crate::theme::tokens::{color, layout, space, typography};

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
            .relative()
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
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .child(TopBar)
                            .child(content_area()),
                    ),
            )
            // O player bar flutua sobre a base, largura total.
            .child(PlayerBar)
    }
}

/// Área de conteúdo rolável da coluna principal: inset lateral de
/// `PAGE_SIDE_INSET`, padding inferior de `CONTENT_BOTTOM_PADDING` (para o
/// conteúdo rolar acima do player bar) e o título da página em `PAGE_TITLE`.
fn content_area() -> impl IntoElement {
    v_flex()
        .id("content")
        .flex_1()
        .min_h_0()
        .overflow_y_scrollbar()
        .px(px(layout::PAGE_SIDE_INSET))
        .pt(px(space::SCALE[6]))
        .pb(px(layout::CONTENT_BOTTOM_PADDING))
        .child(with_text_style(div().child("Home"), typography::PAGE_TITLE))
}
