//! A pílula de qualidade de áudio no fim direito da player bar (spec §11):
//! mostra o rótulo da qualidade REAL que o TIDAL entregou
//! (`PlayerState::Playing::actual_quality` — nunca a pedida, para o
//! downgrade ficar visível), com a cor do tier.
//!
//! Cores (tokens da paleta em `theme::tokens::color`): MAX dourada
//! (`YELLOW`), LOSSLESS teal (`ACCENT`), HIGH/LOW cinza (`TEXT_20` sobre
//! `FILL_30`). Geometria do badge de qualidade do spec §6: 22 de altura,
//! padding 0 8, raio 8, texto 8/12 w700 em maiúsculas com tracking .96.
//!
//! A referência de comportamento é `labs/TidalFast/src/ui/quality_pill.rs`
//! (o `._badge` do rodapé: `MAX`/`LOSSLESS`/`HIGH`/`LOW` conforme o tier);
//! aqui a geometria é a do spec §6, que tem precedência por cobrir o badge.

use gpui_kit::base::TestSupportExt;
use gpui_kit::{
    Hsla, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div,
    px,
};
use tidalgpui_model::AudioQuality;

use crate::theme::hsla;
use crate::theme::palette::Palette;
use crate::theme::tokens::{color, radius, typography};

use super::with_text_style;

/// Altura da pílula (spec §6, badge de qualidade).
const PILL_HEIGHT: f32 = 22.0;
/// Padding horizontal da pílula (spec §6: `padding: 0 8`).
const PILL_PADDING_X: f32 = 8.0;

/// Rótulo da pílula para a qualidade `q`: `HiResLossless → "MAX"`,
/// `Lossless → "LOSSLESS"`, `High → "HIGH"`, `Low → "LOW"`.
pub fn quality_pill_label(q: AudioQuality) -> String {
    match q {
        AudioQuality::HiResLossless => "MAX".to_string(),
        AudioQuality::Lossless => "LOSSLESS".to_string(),
        AudioQuality::High => "HIGH".to_string(),
        AudioQuality::Low => "LOW".to_string(),
    }
}

/// Texto da pílula: 8/12 w700 maiúsculas com tracking .96 (spec §6). O
/// rótulo já sai em maiúsculas e o tracking não existe no GPUI.
const PILL_LABEL: typography::TextStyle = typography::TextStyle {
    size: 8.0,
    line_height: 12.0,
    weight: 700,
    uppercase: true,
    letter_spacing: 0.96,
};

/// Cores da pílula por tier: texto na cor do tier, fundo no mesmo tom a 10%
/// (spec §6) — MAX dourada, LOSSLESS teal, HIGH/LOW cinza.
fn pill_colors(q: AudioQuality, tidal: &Palette) -> (Hsla, Hsla) {
    match q {
        AudioQuality::HiResLossless => {
            let gold = hsla(color::dark::YELLOW);
            (gold, gold.opacity(0.10))
        }
        AudioQuality::Lossless => {
            let teal = hsla(color::dark::ACCENT);
            (teal, teal.opacity(0.10))
        }
        AudioQuality::High | AudioQuality::Low => (tidal.text_20, tidal.fill_30),
    }
}

/// A pílula da qualidade `q` na barra do player. O rótulo também é o rótulo
/// acessível do elemento (`aria_label`), o que os testes de UI consultam.
pub(crate) fn quality_pill(q: AudioQuality, tidal: &Palette) -> impl IntoElement {
    let label = quality_pill_label(q);
    let (foreground, background) = pill_colors(q, tidal);
    div()
        .id("quality-pill")
        .aria_label(label.clone())
        .test_support()
        .h(px(PILL_HEIGHT))
        .px(px(PILL_PADDING_X))
        .rounded(px(radius::SMALL))
        .bg(background)
        .flex()
        .items_center()
        .child(with_text_style(div().child(label), PILL_LABEL).text_color(foreground))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// O rótulo cobre os quatro tiers: HiResLossless vira "MAX", o resto
    /// "LOSSLESS"/"HIGH"/"LOW".
    #[test]
    fn label_covers_every_tier() {
        assert_eq!(quality_pill_label(AudioQuality::HiResLossless), "MAX");
        assert_eq!(quality_pill_label(AudioQuality::Lossless), "LOSSLESS");
        assert_eq!(quality_pill_label(AudioQuality::High), "HIGH");
        assert_eq!(quality_pill_label(AudioQuality::Low), "LOW");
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
