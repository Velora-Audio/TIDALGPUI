//! Esqueleto da janela do TIDAL: sidebar em altura total, coluna principal com
//! a top bar dentro da barra de título desenhada pelo app, área de conteúdo e
//! player bar sobreposto na base.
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
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Render, Styled, Window, px,
};

use crate::theme::ActiveTidalTheme;
use crate::theme::tokens::{layout, typography};

/// Aplica um `TextStyle` de `theme::tokens::typography` a qualquer elemento
/// `Styled` (tamanho, altura de linha e peso; o tracking não existe no gpui).
pub(crate) fn with_text_style<T: Styled>(element: T, style: typography::TextStyle) -> T {
    element
        .text_size(px(style.size))
        .line_height(px(style.line_height))
        .font_weight(FontWeight::from(style.weight as f32))
}

/// Ícone próprio de `assets/icons`, servido como `tidal/icons/<nome>.svg`:
/// `icon("house", 24.)` monta o caminho `tidal/icons/house.svg`.
pub(crate) fn icon(name: &str, size: f32) -> Icon {
    Icon::empty()
        .path(format!("tidal/icons/{name}.svg"))
        .with_size(px(size))
}

/// A janela do TIDAL.
pub struct Shell;

impl Shell {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self
    }
}

impl Render for Shell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        // Uma única linha superior, desenhada pelo app: a barra de título
        // dentro da coluna principal contém a top bar e os controles de janela
        // do GPUI-KIT no fim à direita; a linha inteira arrasta a janela.
        h_flex()
            .relative()
            .items_stretch()
            .size_full()
            .bg(tidal.window_bg)
            .text_color(tidal.text_10)
            .child(Sidebar)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .child(
                        TitleBar::new()
                            .h(px(layout::HEADER_HEIGHT))
                            // No macOS os semáforos ficam à esquerda, sobre a
                            // sidebar; no Linux/Windows a pílula começa 16px
                            // depois da borda da coluna.
                            .when(cfg!(target_os = "macos"), |bar| bar.pl(px(80.0)))
                            .when(!cfg!(target_os = "macos"), |bar| bar.pl(px(16.0)))
                            .child(TopBar),
                    )
                    .child(content_area()),
            )
            // O player bar flutua sobre a base, largura total.
            .child(PlayerBar)
    }
}

/// Área de conteúdo rolável da coluna principal: inset lateral de
/// `PAGE_SIDE_INSET` e padding inferior de `CONTENT_BOTTOM_PADDING` (para o
/// conteúdo rolar acima do player bar). Vazia nesta fase.
fn content_area() -> impl IntoElement {
    v_flex()
        .id("content")
        .flex_1()
        .min_h_0()
        .overflow_y_scrollbar()
        .px(px(layout::PAGE_SIDE_INSET))
        .pb(px(layout::CONTENT_BOTTOM_PADDING))
}
