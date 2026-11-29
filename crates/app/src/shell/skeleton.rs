//! O bloco de esqueleto com o brilho que varre a tela, como no TidalFast
//! (`ui/skeleton.rs`): uma faixa de 420 px atravessa a janela a cada 1,2 s,
//! compartilhada por todos os blocos. O `Skeleton` do kit só pulsa a
//! opacidade e o `ShimmerText` só vale para texto.

use std::sync::LazyLock;
use std::time::{Duration, Instant};

use gpui_kit::component::{ActiveTheme, StyledExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    App, Bounds, ContentMask, Hsla, IntoElement, ParentElement, Pixels, RenderOnce,
    StyleRefinement, Styled, Window, canvas, div, fill, linear_color_stop, linear_gradient, point,
    px, size,
};

use crate::theme::palette::Palette;

#[cfg(test)]
mod tests;

/// A duração de uma passada, em segundos.
const SWEEP: f32 = 1.2;
/// A largura da faixa de brilho.
const BAND: f32 = 420.0;

/// Um bloco: o tamanho, as margens e o raio vêm de quem chama (`Styled`).
#[derive(IntoElement)]
pub(crate) struct Block {
    style: StyleRefinement,
    fill: Hsla,
    light_ink: Hsla,
    light_ground: Hsla,
}

pub(crate) fn block(tidal: &Palette) -> Block {
    Block {
        style: StyleRefinement::default(),
        fill: tidal.surface_10,
        light_ink: tidal.text_10,
        light_ground: tidal.window_bg,
    }
}

impl Styled for Block {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Block {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let radius = self
            .style
            .corner_radii
            .top_left
            .map(|radius| radius.to_pixels(window.rem_size()))
            .unwrap_or_default();
        // O brilho é o claro de cada paleta: o texto no escuro, o fundo no
        // claro.
        let peak = if cx.theme().is_dark() {
            self.light_ink.opacity(16.0 / 255.0)
        } else {
            self.light_ground.opacity(90.0 / 255.0)
        };
        let still = cx.reduce_motion();
        div()
            .bg(self.fill)
            .refine_style(&self.style)
            .when(!still, |el| {
                el.child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| paint_sweep(bounds, radius, peak, window),
                    )
                    .absolute()
                    .inset_0(),
                )
            })
    }
}

/// O centro da faixa, em x da janela, `elapsed` depois do começo.
fn sweep_center(elapsed: Duration, viewport: f32) -> f32 {
    let phase = (elapsed.as_secs_f32() / SWEEP).fract();
    -BAND + phase * (viewport + 2.0 * BAND)
}

#[cfg(test)]
thread_local! {
    static PAINTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Quantos blocos já desenharam o brilho nesta thread.
#[cfg(test)]
pub(crate) fn painted_sweeps() -> usize {
    PAINTED.with(std::cell::Cell::get)
}

fn paint_sweep(bounds: Bounds<Pixels>, radius: Pixels, peak: Hsla, window: &mut Window) {
    #[cfg(test)]
    PAINTED.with(|painted| painted.set(painted.get() + 1));
    static EPOCH: LazyLock<Instant> = LazyLock::new(Instant::now);
    window.request_animation_frame();
    let center = sweep_center(EPOCH.elapsed(), window.viewport_size().width.into());
    let left = f32::from(bounds.left());
    let right = f32::from(bounds.right());
    let half = BAND / 2.0;
    if center + half <= left || center - half >= right {
        return;
    }
    let side = bounds.size.width.min(bounds.size.height);
    // Os redondos (retratos, pílulas) clareiam inteiros, para não aparecer
    // canto quadrado.
    if radius * 2.0 >= side - px(0.5) {
        let distance = (((left + right) / 2.0 - center).abs() / half).min(1.0);
        let color = peak.opacity(1.0 - distance * distance);
        window.paint_quad(fill(bounds, color).corner_radii(radius.min(side / 2.0)));
        return;
    }
    let clear = peak.opacity(0.0);
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        for (from, start, end) in [(center - half, clear, peak), (center, peak, clear)] {
            let band = Bounds::new(
                point(px(from), bounds.top()),
                size(px(half), bounds.size.height),
            );
            window.paint_quad(fill(
                band,
                linear_gradient(
                    90.0,
                    linear_color_stop(start, 0.0),
                    linear_color_stop(end, 1.0),
                ),
            ));
        }
    });
}
