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

pub fn trophy_gold() -> Hsla {
    art(media::TROPHY_GOLD)
}

/// O alto e a base do disco de microfone.
pub fn mic_disc() -> (Hsla, Hsla) {
    (art(media::MIC_DISC_TOP), art(media::MIC_DISC_BOTTOM))
}

/// O alto e a base da capa de "Minhas músicas".
pub fn liked_cover() -> (Hsla, Hsla) {
    (art(media::LIKED_TOP), art(media::LIKED_BOTTOM))
}

/// A cor do artista que o TIDAL tirou da foto, ou o cinza neutro.
pub fn artist_tint(color: Option<[u8; 3]>) -> Hsla {
    art(color.map_or(media::ARTIST_NEUTRAL, |[r, g, b]| {
        u32::from_be_bytes([0, r, g, b])
    }))
}

/// Uma cor opaca `0xRRGGBB` tirada da capa.
pub fn art(rgb: u32) -> Hsla {
    hsla((rgb << 8) | 0xff)
}
