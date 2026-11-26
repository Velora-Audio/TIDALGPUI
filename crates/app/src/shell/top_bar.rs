//! Top bar do app desktop do TIDAL (spec §4 + referência): pílula
//! voltar/avançar à esquerda e, à direita, campo de busca e avatar. Ela é o
//! conteúdo da barra de título desenhada pelo app; os controles de janela
//! vêm depois do avatar, no fim da linha.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Disableable, Icon, IconName, Sizable, h_flex};
use gpui_kit::{App, IntoElement, ParentElement, RenderOnce, Styled, Window, div, px};

use crate::theme::hsla;
use crate::theme::tokens::{color, layout, space, typography};

use super::with_text_style;

/// A top bar, conteúdo da barra de título da coluna principal.
#[derive(IntoElement)]
pub struct TopBar;

impl RenderOnce for TopBar {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        h_flex()
            .h(px(layout::HEADER_HEIGHT))
            .w_full()
            .items_center()
            .pr(px(space::SCALE[3]))
            .child(nav_pill())
            .child(div().flex_1().min_w_0())
            .child(search_field())
            // Depois do avatar, os controles de janela (desenhados pela
            // `TitleBar` no fim da linha).
            .child(div().w(px(space::SCALE[3])).flex_shrink_0())
            .child(avatar())
    }
}

/// Pílula voltar/avançar: 70x36, raio `FULL`, fundo `HEADER_CHIP`, padding 2,
/// gap 2, dois botões 32x32 circulares desabilitados com ícone `TEXT_30`
/// (spec §4/§13).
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

/// Botão circular desabilitado do pill de navegação; ícone em `TEXT_30`.
fn nav_button(id: &'static str, icon: IconName, tooltip: &'static str) -> impl IntoElement {
    Button::new(id)
        .ghost()
        .disabled(true)
        .tooltip(tooltip)
        .icon(Icon::new(icon).text_color(hsla(color::TEXT_30)))
        .h(px(32.0))
        .w(px(32.0))
        .p_0()
        .rounded_full()
}

/// Campo de busca placeholder: 280x36, raio `FULL`, fundo `HEADER_CHIP`,
/// lupa à esquerda e placeholder "Search" 14/22 w400 `TEXT_20` (spec §4).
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

/// Avatar circular placeholder: 32x32, fundo `IMAGE_PLACEHOLDER`.
fn avatar() -> impl IntoElement {
    div()
        .w(px(32.0))
        .h(px(32.0))
        .flex_shrink_0()
        .rounded_full()
        .bg(hsla(color::IMAGE_PLACEHOLDER))
}
