//! Player bar do TIDAL (spec §11): sobreposto na base da janela, largura
//! total, fundo `FLOATING_SURFACE`, com capa placeholder, título/artista,
//! botões de transporte e barra de progresso estáticos.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{App, IntoElement, ParentElement, RenderOnce, Styled, Window, div, px, relative};

use crate::theme::hsla;
use crate::theme::tokens::{color, layout, radius, space, typography};

use super::{icon, with_text_style};

/// Título da faixa no player: 14/22 w600 (spec §11).
const TRACK_TITLE: typography::TextStyle = typography::TextStyle {
    size: 14.0,
    line_height: 22.0,
    weight: 600,
    uppercase: false,
    letter_spacing: 0.0,
};

/// O player bar, sobreposto na base da janela.
#[derive(IntoElement)]
pub struct PlayerBar;

impl RenderOnce for PlayerBar {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        h_flex()
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .h(px(layout::PLAYER_BAR_HEIGHT))
            .items_center()
            .px(px(space::SCALE[4]))
            .gap(px(space::SCALE[7]))
            .bg(hsla(color::FLOATING_SURFACE))
            .border_t_1()
            .border_color(hsla(color::DIVIDER_20))
            .child(track_info())
            .child(transport())
            .child(utilities())
    }
}

/// Capa placeholder (52x52, raio `COVER`, fundo `IMAGE_PLACEHOLDER`) com
/// título e artista ao lado (spec §11).
fn track_info() -> impl IntoElement {
    h_flex()
        .w(px(280.0))
        .flex_shrink_0()
        .items_center()
        .gap(px(space::SCALE[3]))
        .child(
            div()
                .w(px(52.0))
                .h(px(52.0))
                .rounded(px(radius::COVER))
                .bg(hsla(color::IMAGE_PLACEHOLDER)),
        )
        .child(
            v_flex()
                .min_w_0()
                .child(with_text_style(div().child("Track title"), TRACK_TITLE))
                .child(
                    with_text_style(div().child("Artist"), typography::PARAGRAPH_10)
                        .text_color(hsla(color::TEXT_20)),
                ),
        )
}

/// Transporte central: botões shuffle/anterior/play/próxima/repeat em linha
/// e, abaixo, a barra de progresso estática (spec §11).
fn transport() -> impl IntoElement {
    v_flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap(px(space::SCALE[2]))
        .child(
            h_flex()
                .items_center()
                .gap(px(space::SCALE[3]))
                .child(control_button(
                    "shuffle",
                    "icons/player-shuffle.svg",
                    "Shuffle",
                ))
                .child(control_button(
                    "previous",
                    "icons/player-previous.svg",
                    "Previous",
                ))
                .child(play_button())
                .child(control_button("next", "icons/player-next.svg", "Next"))
                .child(control_button(
                    "repeat",
                    "icons/player-repeat.svg",
                    "Repeat",
                )),
        )
        .child(progress_bar())
}

/// Botão de transporte: ghost, 32x32, ícone de `assets/icons`.
fn control_button(
    id: &'static str,
    icon_path: &'static str,
    tooltip: &'static str,
) -> impl IntoElement {
    Button::new(id)
        .ghost()
        .tooltip(tooltip)
        .icon(icon(icon_path, 24.0))
        .h(px(32.0))
        .w(px(32.0))
        .p_0()
        .rounded_full()
}

/// Botão play: círculo branco 40x40 com ícone escuro (spec §5/§11).
fn play_button() -> impl IntoElement {
    Button::new("play")
        .primary()
        .tooltip("Play")
        .icon(icon("icons/player-play.svg", 20.0))
        .h(px(40.0))
        .w(px(40.0))
        .p_0()
        .rounded_full()
}

/// Barra de progresso estática: trilho de 4px em `FILL_30` com 40% preenchido
/// em branco (spec §11).
fn progress_bar() -> impl IntoElement {
    div()
        .w_full()
        .h(px(4.0))
        .rounded(px(2.0))
        .bg(hsla(color::FILL_30))
        .child(
            div()
                .h_full()
                .w(relative(0.4))
                .rounded(px(2.0))
                .bg(hsla(color::FILL_WHITE)),
        )
}

/// Botões utilitários à direita: fila e volume (spec §11).
fn utilities() -> impl IntoElement {
    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(space::SCALE[3]))
        .child(control_button("queue", "icons/player-queue.svg", "Queue"))
        .child(control_button(
            "volume",
            "icons/player-volume.svg",
            "Volume",
        ))
}
