//! Top bar do TIDAL (spec §4): pill voltar/avançar desabilitado e campo de
//! busca placeholder, centralizado.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Disableable, Icon, IconName, Sizable, h_flex};
use gpui_kit::{App, IntoElement, ParentElement, RenderOnce, Styled, Window, div, px};

use crate::theme::hsla;
use crate::theme::tokens::{color, layout, space, typography};

use super::with_text_style;

/// A top bar da coluna principal.
#[derive(IntoElement)]
pub struct TopBar;

impl RenderOnce for TopBar {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        h_flex()
            .h(px(layout::HEADER_HEIGHT))
            .w_full()
            .items_center()
            .pl(px(space::SCALE[4]))
            .pr(px(space::SCALE[3]))
            .border_b_1()
            .border_color(hsla(color::DIVIDER_20))
            .child(nav_pill())
            // Campo de busca centralizado entre duas faixas flexíveis.
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .justify_center()
                    .child(search_field()),
            )
            .child(h_flex().flex_1().min_w_0())
    }
}

/// Pill voltar/avançar: 70x36, raio 1000, fundo `HEADER_CHIP`, botões
/// circulares 32x32 desabilitados (spec §4).
fn nav_pill() -> impl IntoElement {
    h_flex()
        .h(px(36.0))
        .p(px(space::SCALE[1]))
        .gap(px(space::SCALE[1]))
        .rounded_full()
        .bg(hsla(color::HEADER_CHIP))
        .child(nav_button("nav-back", IconName::ChevronLeft, "Back"))
        .child(nav_button("nav-forward", IconName::ChevronRight, "Forward"))
}

/// Botão circular desabilitado do pill de navegação; ícone em `FILL_30`
/// (rgba(255,255,255,.15), spec §4/§13).
fn nav_button(id: &'static str, icon: IconName, tooltip: &'static str) -> impl IntoElement {
    Button::new(id)
        .ghost()
        .disabled(true)
        .tooltip(tooltip)
        .icon(Icon::new(icon).text_color(hsla(color::FILL_30)))
        .h(px(32.0))
        .w(px(32.0))
        .p_0()
        .rounded_full()
}

/// Campo de busca placeholder: 280x36, raio 1000, fundo `HEADER_CHIP`,
/// ícone de lupa e texto "Search" (spec §4).
fn search_field() -> impl IntoElement {
    h_flex()
        .h(px(36.0))
        .w(px(280.0))
        .items_center()
        .pl(px(space::SCALE[4]))
        .gap(px(space::SCALE[3]))
        .rounded_full()
        .bg(hsla(color::HEADER_CHIP))
        .text_color(hsla(color::TEXT_20))
        .child(Icon::new(IconName::Search).with_size(px(16.0)))
        .child(with_text_style(
            div().child("Search"),
            typography::PARAGRAPH_20,
        ))
}
