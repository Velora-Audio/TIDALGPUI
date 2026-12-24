//! A pílula de qualidade de áudio no fim direito da player bar (spec §11):
//! mostra o rótulo da qualidade REAL que o TIDAL entregou
//! (`PlayerState::Playing::actual_quality` — nunca a pedida, para o
//! downgrade ficar visível), com a cor do tier.
//!
//! Cores da paleta do tema ativo: MAX dourada (`quality_max`), LOSSLESS
//! teal (`accent`), HIGH/LOW cinza (`text_20` sobre `fill_30`).
//!
//! A pílula do herói do álbum segue o badge do spec §6: 22 de altura,
//! padding 0 8, raio pill, texto 8/12 w700 em maiúsculas com tracking 1.1.
//! A pílula da barra segue o player web: 40 de altura, largura mínima 121,
//! padding 0 16, texto 12.
//!
//! O selo mostra `MAX`/`LOSSLESS`/`HIGH`/`LOW` conforme o tier. A
//! pílula da barra mostra o formato real do stream em reprodução
//! (o `Started` do motor traz bit depth e sample rate ao player)
//! quando ele é conhecido, e cai no rótulo do tier sem ele.

use gpui_kit::base::TestSupportExt;
use gpui_kit::{
    Div, ElementId, Hsla, InteractiveElement, IntoElement, ParentElement, Stateful,
    StatefulInteractiveElement, Styled, div, px,
};
use tidalgpui_model::AudioQuality;

use crate::messages;
use crate::player::StreamFormat;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, typography};

use super::with_text_style;

/// Altura da pílula (spec §6, badge de qualidade).
const PILL_HEIGHT: f32 = 22.0;
/// Padding horizontal da pílula (spec §6: `padding: 0 8`).
const PILL_PADDING_X: f32 = 8.0;

/// A pílula da barra segue o player web: 40 de altura, largura mínima
/// 121, texto 12 — o formato real em reprodução, ou o rótulo do tier sem
/// formato conhecido.
pub(crate) const BAR_PILL_HEIGHT: f32 = 40.0;

/// Largura fixa do slot da pílula na player bar: cabe o rótulo mais largo
/// ("24-BIT 192.0KHZ" em 12/700 com tracking) mais o padding. O slot existe
/// sempre — com ou sem qualidade — para o transporte não pular quando a
/// pílula aparece.
pub(crate) const BAR_PILL_SLOT_WIDTH: f32 = 160.0;
/// A largura mínima da pílula da barra (o texto manda acima dela).
const BAR_PILL_MIN_WIDTH: f32 = 121.0;
/// Padding horizontal da pílula da barra (`padding: 0 16`).
const BAR_PILL_PADDING_X: f32 = 16.0;

/// Rótulo da pílula para a qualidade `q`: `HiResLossless → "MAX"`,
/// `Lossless → "LOSSLESS"`, `High → "HIGH"`, `Low → "LOW"`.
/// O texto da pílula da barra: o formato real do stream quando ele é
/// conhecido (`24-bit 96.0kHz`), senão o rótulo do tier.
pub fn quality_pill_text(q: AudioQuality, format: Option<StreamFormat>) -> String {
    match format {
        Some(format) => messages::STREAM_FORMAT.fill(&[
            ("bits", &format.bit_depth.to_string()),
            (
                "rate",
                &format!("{:.1}", f64::from(format.sample_rate) / 1000.0),
            ),
        ]),
        None => quality_pill_label(q),
    }
}

pub fn quality_pill_label(q: AudioQuality) -> String {
    match q {
        AudioQuality::HiResLossless => "MAX".to_string(),
        AudioQuality::Lossless => "LOSSLESS".to_string(),
        AudioQuality::High => "HIGH".to_string(),
        AudioQuality::Low => "LOW".to_string(),
    }
}

/// Texto da pílula (spec §6). O rótulo já sai em maiúsculas e o tracking
/// não existe no GPUI.
const PILL_LABEL: typography::TextStyle = typography::TextStyle {
    size: 8.0,
    line_height: 12.0,
    weight: 700,
    uppercase: true,
    letter_spacing: 1.1,
};

/// Texto da pílula da barra: o mesmo rótulo em 12/18.
const BAR_PILL_LABEL: typography::TextStyle = typography::TextStyle {
    size: 12.0,
    line_height: 18.0,
    weight: 700,
    uppercase: true,
    letter_spacing: 1.1,
};

/// Cores da pílula por tier: texto na cor do tier, fundo no mesmo tom a 10%
/// (spec §6) — MAX dourada, LOSSLESS teal, HIGH/LOW cinza.
fn pill_colors(q: AudioQuality, tidal: &Palette) -> (Hsla, Hsla) {
    match q {
        AudioQuality::HiResLossless => (tidal.quality_max, tidal.quality_max.opacity(0.10)),
        AudioQuality::Lossless => (tidal.accent, tidal.accent.opacity(0.10)),
        AudioQuality::High | AudioQuality::Low => (tidal.text_20, tidal.fill_30),
    }
}

/// As qualidades que o modal da barra oferece, da mais leve à mais
/// pesada (a ordem em que o modal as lista).
pub(crate) fn quality_options() -> [AudioQuality; 4] {
    [
        AudioQuality::Low,
        AudioQuality::High,
        AudioQuality::Lossless,
        AudioQuality::HiResLossless,
    ]
}

/// A pílula da qualidade `q` (na barra do player e no cabeçalho do álbum),
/// com o id `id`. O rótulo também é o rótulo acessível do elemento
/// (`aria_label`), o que os testes de UI consultam.
pub(crate) fn quality_pill(
    id: impl Into<ElementId>,
    q: AudioQuality,
    tidal: &Palette,
) -> impl IntoElement {
    pill(id, q, tidal).test_support()
}

/// A pílula clicável da qualidade `q` (o gatilho do modal na barra): as
/// medidas do player web (40 de altura, largura mínima 121, texto 12) com
/// o formato real em reprodução quando o player o conhece e o rótulo
/// do tier sem ele, cursor e realce de botão. O clique quem põe é quem
/// chama.
pub(crate) fn quality_pill_button(
    id: impl Into<ElementId>,
    q: AudioQuality,
    format: Option<StreamFormat>,
    tidal: &Palette,
) -> impl StatefulInteractiveElement + IntoElement {
    let label = quality_pill_text(q, format);
    let (foreground, background) = pill_colors(q, tidal);
    div()
        .id(id)
        .aria_label(label.clone())
        .h(px(BAR_PILL_HEIGHT))
        .min_w(px(BAR_PILL_MIN_WIDTH))
        .px(px(BAR_PILL_PADDING_X))
        .rounded(px(radius::PILL))
        .bg(background)
        .flex()
        .items_center()
        .justify_center()
        .child(with_text_style(div().child(label), BAR_PILL_LABEL).text_color(foreground))
        .cursor_pointer()
        .hover(|style| style.opacity(0.8))
        .test_support()
}

/// O corpo compartilhado das duas pílulas (visual do spec §6).
fn pill(id: impl Into<ElementId>, q: AudioQuality, tidal: &Palette) -> Stateful<Div> {
    let label = quality_pill_label(q);
    let (foreground, background) = pill_colors(q, tidal);
    div()
        .id(id)
        .aria_label(label.clone())
        .h(px(PILL_HEIGHT))
        .px(px(PILL_PADDING_X))
        .rounded(px(radius::PILL))
        .bg(background)
        .flex()
        .items_center()
        .child(with_text_style(div().child(label), PILL_LABEL).text_color(foreground))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::hsla;
    use crate::theme::tokens::color;

    /// O rótulo cobre os quatro tiers: HiResLossless vira "MAX", o resto
    /// "LOSSLESS"/"HIGH"/"LOW".
    #[test]
    fn label_covers_every_tier() {
        assert_eq!(quality_pill_label(AudioQuality::HiResLossless), "MAX");
        assert_eq!(quality_pill_label(AudioQuality::Lossless), "LOSSLESS");
        assert_eq!(quality_pill_label(AudioQuality::High), "HIGH");
        assert_eq!(quality_pill_label(AudioQuality::Low), "LOW");
    }

    /// Com o formato do stream conhecido, a pílula da barra mostra o
    /// formato real; sem formato, cai no rótulo do tier.
    #[test]
    fn quality_pill_shows_stream_format() {
        use crate::player::StreamFormat;
        assert_eq!(
            quality_pill_text(
                AudioQuality::HiResLossless,
                Some(StreamFormat {
                    bit_depth: 24,
                    sample_rate: 96_000,
                }),
            ),
            "24-bit 96.0kHz"
        );
        assert_eq!(
            quality_pill_text(
                AudioQuality::Lossless,
                Some(StreamFormat {
                    bit_depth: 16,
                    sample_rate: 44_100,
                }),
            ),
            "16-bit 44.1kHz"
        );
        assert_eq!(
            quality_pill_text(AudioQuality::HiResLossless, None),
            "MAX",
            "sem formato conhecido, o rótulo do tier"
        );
    }

    /// As cores dos tiers vêm dos tokens da paleta: MAX dourada, LOSSLESS
    /// teal (accent), HIGH/LOW cinza.
    #[test]
    fn colors_follow_the_palette_tokens() {
        let tidal = Palette::dark();
        let (max_fg, _) = pill_colors(AudioQuality::HiResLossless, &tidal);
        assert_eq!(max_fg, hsla(color::dark::YELLOW), "MAX é dourada");
        let (lossless_fg, _) = pill_colors(AudioQuality::Lossless, &tidal);
        assert_eq!(lossless_fg, hsla(color::dark::ACCENT), "LOSSLESS é teal");
        for q in [AudioQuality::High, AudioQuality::Low] {
            let (fg, bg) = pill_colors(q, &tidal);
            assert_eq!(fg, tidal.text_20, "{q:?} é cinza");
            assert_eq!(bg, tidal.fill_30, "{q:?} fundo cinza");
        }
    }
}
