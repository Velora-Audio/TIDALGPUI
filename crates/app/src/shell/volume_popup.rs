//! O popup vertical de volume da player bar (T8): só o ícone fica na
//! barra; o trilho mora num cartão 32x98 que abre por hover ou foco e
//! fecha 0,5 s depois de sair. Aqui ficam as medidas da spec e a conta
//! pura (fração vertical, passo da roda); a `PlayerBar` monta o cartão.

use std::time::Duration;

use gpui_kit::{Bounds, Pixels, Point, ScrollDelta, px};

/// O cartão do popup: 32x98, raio 8, fundo `#242429` (spec T8).
pub const POPUP_WIDTH: f32 = 32.0;
pub const POPUP_HEIGHT: f32 = 98.0;
pub const POPUP_RADIUS: f32 = 8.0;
/// O fundo do cartão, opaco.
pub const POPUP_BG: u32 = 0x0024_2429;
/// O trilho vertical: 75 de alto, 4 de largo.
pub const TRACK_HEIGHT: f32 = 75.0;
pub const TRACK_WIDTH: f32 = 4.0;
/// A folga entre o botão e o cartão aberto.
pub const POPUP_GAP: f32 = 8.0;
/// Quanto o popup espera depois de sair antes de fechar.
pub const CLOSE_DELAY: Duration = Duration::from_millis(500);
/// Um tique da roda muda o volume em 5 pontos (o mesmo passo das setas).
pub const WHEEL_STEP: f32 = 0.05;

/// O ícone do botão conforme o nível: mudo, médio ou cheio.
pub fn icon_name(volume: f32) -> &'static str {
    if volume <= 0.0 {
        "player-volume-mute"
    } else if volume < 0.5 {
        "player-volume-mid"
    } else {
        "player-volume"
    }
}

/// A fração 0–1 de `position` dentro de `bounds` no eixo y (o topo é o
/// máximo, como nos sliders verticais).
pub fn fraction_at_vertical(bounds: Bounds<Pixels>, position: Point<Pixels>) -> f32 {
    if bounds.size.height <= px(0.0) {
        return 0.0;
    }
    (1.0 - (position.y - bounds.origin.y) / bounds.size.height).clamp(0.0, 1.0)
}

/// O passo de um evento de roda: para cima soma, para baixo subtrai,
/// parado não mexe (só o sinal do `delta` conta, não a magnitude). Para
/// cima é `delta` positivo nos dois backends: no X11 o botão 4 (subir)
/// vira `+SCROLL_LINES`, e no Wayland o tique discreto passa pelo
/// modificador vertical de `-1.0` (o subir vira positivo).
pub fn wheel_step(delta: &ScrollDelta) -> f32 {
    let y = match delta {
        ScrollDelta::Pixels(point) => f32::from(point.y),
        ScrollDelta::Lines(point) => point.y,
    };
    if y > 0.0 {
        WHEEL_STEP
    } else if y < 0.0 {
        -WHEEL_STEP
    } else {
        0.0
    }
}

/// O passo das setas com o popup focado: para cima/direita soma,
/// para baixo/esquerda subtrai (o mesmo ±5% da roda); outra tecla não
/// mexe. Recebe o `keystroke.key` do `on_key_down` do popup.
pub fn arrow_step(key: &str) -> f32 {
    match key {
        "up" | "right" => WHEEL_STEP,
        "down" | "left" => -WHEEL_STEP,
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::point;

    /// O topo é o máximo, a base é o mínimo e o meio é metade.
    #[test]
    fn vertical_fraction_maps_top_to_max() {
        let bounds = Bounds {
            origin: point(px(0.), px(10.)),
            size: gpui_kit::size(px(16.), px(75.)),
        };
        assert_eq!(fraction_at_vertical(bounds, point(px(8.), px(10.))), 1.0);
        assert!((fraction_at_vertical(bounds, point(px(8.), px(47.5))) - 0.5).abs() < f32::EPSILON);
        assert_eq!(fraction_at_vertical(bounds, point(px(8.), px(85.))), 0.0);
    }

    /// Altura zerada não divide por zero: trava em 0.
    #[test]
    fn vertical_fraction_guards_empty_bounds() {
        let bounds = Bounds {
            origin: point(px(0.), px(0.)),
            size: gpui_kit::size(px(16.), px(0.)),
        };
        assert_eq!(fraction_at_vertical(bounds, point(px(8.), px(0.))), 0.0);
    }

    /// Subir soma e descer subtrai, nos dois formatos de `delta` (só o
    /// sinal conta, não a magnitude): positivo é para cima — o botão 4
    /// do X11 vira `+SCROLL_LINES` e o tique do Wayland passa pelo
    /// modificador vertical de `-1.0`.
    #[test]
    fn wheel_step_follows_sign_only() {
        assert_eq!(
            wheel_step(&ScrollDelta::Pixels(point(px(0.), px(120.)))),
            WHEEL_STEP
        );
        assert_eq!(
            wheel_step(&ScrollDelta::Pixels(point(px(0.), px(-120.)))),
            -WHEEL_STEP
        );
        assert_eq!(wheel_step(&ScrollDelta::Lines(point(0.0, 3.0))), WHEEL_STEP);
        assert_eq!(
            wheel_step(&ScrollDelta::Lines(point(0.0, -3.0))),
            -WHEEL_STEP
        );
        assert_eq!(wheel_step(&ScrollDelta::Pixels(point(px(0.), px(0.)))), 0.0);
    }

    /// As setas andam ±5% (o passo da roda); outra tecla não mexe.
    #[test]
    fn arrows_step_by_sign() {
        assert_eq!(arrow_step("up"), WHEEL_STEP);
        assert_eq!(arrow_step("right"), WHEEL_STEP);
        assert_eq!(arrow_step("down"), -WHEEL_STEP);
        assert_eq!(arrow_step("left"), -WHEEL_STEP);
        assert_eq!(arrow_step("a"), 0.0);
    }
}
