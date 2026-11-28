//! Paleta TIDAL global por tema: as cores que o shell usa, servidas pelo
//! global `Palette` em vez de constantes de um único tema, para que a troca
//! de tema (F7) alcance as views do TIDAL junto com os componentes do kit.

use gpui_kit::{App, Global, Hsla};

use super::hsla;
use super::tokens::color;

/// Paleta do tema ativo: um campo `Hsla` por token de cor hoje usado pelo
/// shell, com o nome do token em snake_case.
#[derive(Clone, Debug)]
pub struct Palette {
    pub window_bg: Hsla,
    pub surface_10: Hsla,
    pub text_10: Hsla,
    pub text_20: Hsla,
    pub text_30: Hsla,
    pub fill_30: Hsla,
    pub divider_20: Hsla,
    pub header_chip: Hsla,
    pub floating_surface: Hsla,
    /// O fundo do painel da fila: opaco (nunca deixa a página aparecer).
    pub queue_panel: Hsla,
    pub accent: Hsla,
    pub image_placeholder: Hsla,
    /// O fundo, o contorno e a sombra dos avisos.
    pub overlay: Hsla,
    pub outline: Hsla,
    pub shadow: Hsla,
    /// A contagem de um aviso repetido.
    pub text_dim: Hsla,
    /// O ícone de um aviso de erro.
    pub danger: Hsla,
    /// As teclas e as descrições do cartão de atalhos.
    pub keycap: Hsla,
    pub card_description: Hsla,
}

impl Palette {
    /// Paleta do tema escuro, derivada de `tokens::color::dark`.
    pub fn dark() -> Self {
        Self {
            window_bg: hsla(color::dark::WINDOW_BG),
            surface_10: hsla(color::dark::SURFACE_10),
            text_10: hsla(color::dark::TEXT_10),
            text_20: hsla(color::dark::TEXT_20),
            text_30: hsla(color::dark::TEXT_30),
            fill_30: hsla(color::dark::FILL_30),
            divider_20: hsla(color::dark::DIVIDER_20),
            header_chip: hsla(color::dark::HEADER_CHIP),
            floating_surface: hsla(color::dark::FLOATING_SURFACE),
            queue_panel: hsla(color::dark::QUEUE_PANEL),
            accent: hsla(color::dark::ACCENT),
            image_placeholder: hsla(color::dark::IMAGE_PLACEHOLDER),
            overlay: hsla(color::dark::OVERLAY),
            outline: hsla(color::dark::OUTLINE),
            shadow: hsla(color::dark::SHADOW),
            text_dim: hsla(color::dark::TEXT_DIM),
            danger: hsla(color::dark::DANGER),
            keycap: hsla(color::dark::KEYCAP),
            card_description: hsla(color::dark::CARD_DESCRIPTION),
        }
    }
}

impl Global for Palette {}

/// Acesso à paleta TIDAL ativa: `cx.tidal()` funciona em `render` de
/// `Render` (o `Context<T>` derefereça para `App`) e em `RenderOnce`
/// (`&mut App`).
pub trait ActiveTidalTheme {
    fn tidal(&self) -> &Palette;
}

impl ActiveTidalTheme for App {
    fn tidal(&self) -> &Palette {
        self.global()
    }
}
