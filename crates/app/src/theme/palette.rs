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
    /// O fundo da barra do player: opaco (nunca deixa a página aparecer).
    pub player_bar_bg: Hsla,
    /// O fundo do painel da fila: opaco (nunca deixa a página aparecer).
    pub queue_panel: Hsla,
    pub accent: Hsla,
    pub image_placeholder: Hsla,
    /// O fundo, o contorno e a sombra dos avisos.
    pub overlay: Hsla,
    pub outline: Hsla,
    /// A borda do cartão dos Ajustes (#18181b no escuro).
    pub card_line: Hsla,
    pub shadow: Hsla,
    /// A contagem de um aviso repetido.
    pub text_dim: Hsla,
    /// O ícone de um aviso de erro.
    pub danger: Hsla,
    /// As teclas e as descrições do cartão de atalhos.
    pub keycap: Hsla,
    pub card_description: Hsla,
    /// A capa de uma pasta e o glifo sobre ela.
    pub folder_plate: Hsla,
    pub folder_ink: Hsla,
    /// O hover sobre uma superfície flutuante.
    pub hover_veil: Hsla,
    pub progress_track: Hsla,
    pub job_failed: Hsla,
    /// Os rótulos e o preenchimento dos campos de um diálogo.
    pub text_muted: Hsla,
    pub field: Hsla,
    /// O pill destrutivo e o texto dele.
    pub delete: Hsla,
    pub on_delete: Hsla,
    /// A segunda linha de um card ou do topo de um menu.
    pub text_secondary: Hsla,
    /// O véu atrás de um diálogo.
    pub backdrop: Hsla,
    /// O pill principal de um diálogo e o texto dele.
    pub pill_fill: Hsla,
    pub pill_label: Hsla,
    /// A pílula de qualidade MAX.
    pub quality_max: Hsla,
    /// O contador do Feed na sidebar e o número nele.
    pub counter: Hsla,
    pub counter_ink: Hsla,
    /// O selo "E" e a letra dele.
    pub explicit_fill: Hsla,
    pub explicit_ink: Hsla,
    /// As pílulas do Explore.
    pub link_pill: Hsla,
    pub link_pill_hover: Hsla,
    pub link_pill_ink: Hsla,
}

/// A paleta de um módulo de tokens: os dois temas têm os mesmos papéis (um
/// que falte num deles não compila).
macro_rules! palette {
    ($theme:ident) => {
        Palette {
            window_bg: hsla(color::$theme::WINDOW_BG),
            surface_10: hsla(color::$theme::SURFACE_10),
            text_10: hsla(color::$theme::TEXT_10),
            text_20: hsla(color::$theme::TEXT_20),
            text_30: hsla(color::$theme::TEXT_30),
            fill_30: hsla(color::$theme::FILL_30),
            divider_20: hsla(color::$theme::DIVIDER_20),
            header_chip: hsla(color::$theme::HEADER_CHIP),
            floating_surface: hsla(color::$theme::FLOATING_SURFACE),
            player_bar_bg: hsla(color::$theme::PLAYER_BAR_BG),
            queue_panel: hsla(color::$theme::QUEUE_PANEL),
            accent: hsla(color::$theme::ACCENT),
            image_placeholder: hsla(color::$theme::IMAGE_PLACEHOLDER),
            overlay: hsla(color::$theme::OVERLAY),
            outline: hsla(color::$theme::OUTLINE),
            card_line: hsla(color::$theme::CARD_LINE),
            shadow: hsla(color::$theme::SHADOW),
            text_dim: hsla(color::$theme::TEXT_DIM),
            danger: hsla(color::$theme::DANGER),
            keycap: hsla(color::$theme::KEYCAP),
            card_description: hsla(color::$theme::CARD_DESCRIPTION),
            folder_plate: hsla(color::$theme::FOLDER_PLATE),
            folder_ink: hsla(color::$theme::FOLDER_INK),
            hover_veil: hsla(color::$theme::HOVER_VEIL),
            progress_track: hsla(color::$theme::PROGRESS_TRACK),
            job_failed: hsla(color::$theme::JOB_FAILED),
            text_muted: hsla(color::$theme::TEXT_MUTED),
            field: hsla(color::$theme::FIELD),
            delete: hsla(color::$theme::DELETE),
            on_delete: hsla(color::$theme::ON_DELETE),
            text_secondary: hsla(color::$theme::TEXT_SECONDARY),
            backdrop: hsla(color::$theme::BACKDROP),
            pill_fill: hsla(color::$theme::PILL_FILL),
            pill_label: hsla(color::$theme::PILL_LABEL),
            quality_max: hsla(color::$theme::QUALITY_MAX),
            counter: hsla(color::$theme::COUNTER),
            counter_ink: hsla(color::$theme::COUNTER_INK),
            explicit_fill: hsla(color::$theme::EXPLICIT_FILL),
            explicit_ink: hsla(color::$theme::EXPLICIT_INK),
            link_pill: hsla(color::$theme::LINK_PILL),
            link_pill_hover: hsla(color::$theme::LINK_PILL_HOVER),
            link_pill_ink: hsla(color::$theme::LINK_PILL_INK),
        }
    };
}

impl Palette {
    /// Paleta do tema escuro, derivada de `tokens::color::dark`.
    pub fn dark() -> Self {
        palette!(dark)
    }

    /// Paleta do tema claro, derivada de `tokens::color::light`.
    pub fn light() -> Self {
        palette!(light)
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
