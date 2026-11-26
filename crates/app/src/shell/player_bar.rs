//! Player bar do app desktop do TIDAL (spec §11 + §15): sobreposto na base da
//! janela, largura total, fundo `FLOATING_SURFACE`, hairline superior, capa
//! placeholder com título/artista/heart/"...", transporte central com barra de
//! progresso e utilitários à direita.

use std::sync::Arc;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::{
    App, FontFeatures, InteractiveElement, IntoElement, ParentElement, RenderOnce, Styled, Window,
    div, px, relative,
};

use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{layout, radius, space, typography};

use super::{icon, with_text_style};

/// Título da faixa no player: 14/20 w600 (spec §11).
const TRACK_TITLE: typography::TextStyle = typography::TextStyle {
    size: 14.0,
    line_height: 20.0,
    weight: 600,
    uppercase: false,
    letter_spacing: 0.0,
};

/// Tempo da barra de progresso: 12/18 com números tabulares (`tnum`).
const TIME_LABEL: typography::TextStyle = typography::TextStyle {
    size: 12.0,
    line_height: 18.0,
    weight: 400,
    uppercase: false,
    letter_spacing: 0.0,
};

/// Largura máxima da barra de progresso: 704px, sem passar de 37% da janela
/// (spec §11).
const PROGRESS_MAX_WIDTH: f32 = 704.0;
const PROGRESS_WINDOW_SHARE: f32 = 0.37;

/// Fração estática da barra tocada (placeholder).
const PROGRESS_PLAYED: f32 = 0.4;

/// O player bar, sobreposto na base da janela.
#[derive(IntoElement)]
pub struct PlayerBar;

impl RenderOnce for PlayerBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        h_flex()
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .h(px(layout::PLAYER_BAR_HEIGHT))
            .items_center()
            .px(px(18.0))
            .gap(px(space::SCALE[7]))
            .bg(tidal.floating_surface)
            .border_t_1()
            .border_color(tidal.divider_20)
            .child(track_info(&tidal))
            .child(transport(window, &tidal))
            .child(utilities(&tidal))
    }
}

/// Esquerda: capa 52x52 raio `COVER`, título 14/20 w600, artista 12/18,
/// depois `heart` e "..." 20px `TEXT_20` (spec §11).
fn track_info(tidal: &Palette) -> impl IntoElement {
    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(space::SCALE[3]))
        .child(
            div()
                .w(px(52.0))
                .h(px(52.0))
                .flex_shrink_0()
                .rounded(px(radius::COVER))
                .bg(tidal.image_placeholder),
        )
        .child(
            v_flex()
                .min_w_0()
                .child(with_text_style(div().child("Track title"), TRACK_TITLE))
                .child(
                    with_text_style(div().child("Artist"), typography::PARAGRAPH_10)
                        .text_color(tidal.text_20),
                ),
        )
        .child(
            h_flex()
                .items_center()
                .gap(px(space::SCALE[2]))
                .child(player_button(
                    "like",
                    icon("icons/heart.svg", 20.0).text_color(tidal.text_20),
                    "Like",
                ))
                .child(player_button(
                    "track-menu",
                    Icon::new(IconName::Ellipsis)
                        .with_size(px(20.0))
                        .text_color(tidal.text_20),
                    "More",
                )),
        )
}

/// Centro (coluna): transporte shuffle/previous/play/next/repeat com gap 12 —
/// play é ícone branco simples de 32px, os demais 24px `TEXT_20` — e, abaixo,
/// a linha de progresso com os tempos dos dois lados (spec §11 + §15).
fn transport(window: &mut Window, tidal: &Palette) -> impl IntoElement {
    v_flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap(px(space::SCALE[2]))
        .child(
            h_flex()
                .items_center()
                .gap(px(space::SCALE[3]))
                .child(player_button(
                    "shuffle",
                    icon("icons/player-shuffle.svg", 24.0).text_color(tidal.text_20),
                    "Shuffle",
                ))
                .child(player_button(
                    "previous",
                    icon("icons/player-previous.svg", 24.0).text_color(tidal.text_20),
                    "Previous",
                ))
                .child(player_button(
                    "play",
                    icon("icons/player-play.svg", 32.0),
                    "Play",
                ))
                .child(player_button(
                    "next",
                    icon("icons/player-next.svg", 24.0).text_color(tidal.text_20),
                    "Next",
                ))
                .child(player_button(
                    "repeat",
                    icon("icons/player-repeat.svg", 24.0).text_color(tidal.text_20),
                    "Repeat",
                )),
        )
        .child(progress_line(window, tidal))
}

/// Botão de ícone do player: ghost, 32x32, sem círculo de fundo.
fn player_button(id: &'static str, icon: Icon, tooltip: &'static str) -> impl IntoElement {
    Button::new(id)
        .ghost()
        .tooltip(tooltip)
        .icon(icon)
        .h(px(32.0))
        .w(px(32.0))
        .p_0()
        .rounded_full()
}

/// Linha de progresso: tempo "0:00" dos dois lados, barra de 4px raio 2 com
/// largura mínima entre 704px e 37% da janela, parte tocada `ACCENT` sobre
/// trilho `FILL_30` (spec §11 + §15).
fn progress_line(window: &mut Window, tidal: &Palette) -> impl IntoElement {
    let window_width = f32::from(window.viewport_size().width) * PROGRESS_WINDOW_SHARE;
    let bar_width = px(PROGRESS_MAX_WIDTH.min(window_width));

    h_flex()
        .items_center()
        .gap(px(space::SCALE[3]))
        .child(time_label("elapsed", tidal))
        .child(
            div()
                .w(bar_width)
                .h(px(4.0))
                .rounded(px(2.0))
                .bg(tidal.fill_30)
                .child(
                    div()
                        .h_full()
                        .w(relative(PROGRESS_PLAYED))
                        .rounded(px(2.0))
                        .bg(tidal.accent),
                ),
        )
        .child(time_label("duration", tidal))
}

/// Rótulo de tempo "0:00" 12/18 `TEXT_20` com números tabulares.
fn time_label(id: &'static str, tidal: &Palette) -> impl IntoElement {
    with_text_style(div().id(id).child("0:00"), TIME_LABEL)
        .text_color(tidal.text_20)
        .font_features(FontFeatures(Arc::new(vec![("tnum".to_string(), 1)])))
}

/// Direita: `player-queue`, `player-output`, `player-volume`,
/// `picture-in-picture`, 24px `TEXT_20`, gap 16 (spec §11 + §15).
fn utilities(tidal: &Palette) -> impl IntoElement {
    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(space::SCALE[4]))
        .child(player_button(
            "queue",
            icon("icons/player-queue.svg", 24.0).text_color(tidal.text_20),
            "Queue",
        ))
        .child(player_button(
            "output",
            icon("icons/player-output.svg", 24.0).text_color(tidal.text_20),
            "Connect to a device",
        ))
        .child(player_button(
            "volume",
            icon("icons/player-volume.svg", 24.0).text_color(tidal.text_20),
            "Volume",
        ))
        .child(player_button(
            "picture-in-picture",
            icon("icons/picture-in-picture.svg", 24.0).text_color(tidal.text_20),
            "Picture in picture",
        ))
}
