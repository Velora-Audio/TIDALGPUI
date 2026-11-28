//! As cores do que é desenhado sobre uma capa (mini-player, now playing,
//! play dos cards) e as tiradas da própria arte: não seguem o tema, porque o
//! fundo é a imagem.

use gpui_kit::Hsla;

use super::hsla;
use super::tokens::color::{dark, media};

pub use media::TINT_FALLBACK;

/// O branco de texto e ícones sobre a imagem.
pub fn ink() -> Hsla {
    hsla(media::INK)
}

pub fn black() -> Hsla {
    hsla(media::BLACK)
}

/// O véu preto que escurece a imagem.
pub fn scrim(alpha: f32) -> Hsla {
    black().opacity(alpha)
}

/// O texto escuro sobre um pill branco.
pub fn ink_on_light() -> Hsla {
    hsla(media::INK_ON_LIGHT)
}

pub fn button_hover() -> Hsla {
    hsla(media::BUTTON_HOVER)
}

/// O destaque sobre um véu escuro (o do tema escuro).
pub fn accent() -> Hsla {
    hsla(dark::ACCENT)
}

/// Uma cor opaca `0xRRGGBB` tirada da capa.
pub fn art(rgb: u32) -> Hsla {
    hsla((rgb << 8) | 0xff)
}
