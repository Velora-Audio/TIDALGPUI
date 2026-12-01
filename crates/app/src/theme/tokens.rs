//! Design tokens do TIDAL (valores da especificação visual, §1, §2 e §11).
//!
//! Sem dependência de GPUI: cores são `u32` no formato `0xRRGGBBAA`.
//!
//! Catálogo da spec: as entradas sem uso são reservadas para as tarefas
//! seguintes (cada módulo carrega o `allow` com esta justificativa em vez
//! do blanket do F0).

#[allow(dead_code)] // catálogo da spec (ver acima)
pub mod color {
    //! Cores no formato `0xRRGGBBAA`, agrupadas por tema.

    /// Tema escuro (padrão do app): cores no formato `0xRRGGBBAA`.
    pub mod dark {
        pub const WINDOW_BG: u32 = 0x000000ff;
        pub const SURFACE_5: u32 = 0x080808ff;
        pub const SURFACE_10: u32 = 0x141414ff;
        pub const SURFACE_20: u32 = 0x1c1c1cff;
        pub const SURFACE_30: u32 = 0x2d2d2dff;
        pub const WAVE_BRIGHT: u32 = 0x18181bff;
        pub const WAVE_BRIGHTER: u32 = 0x242429ff;
        pub const WAVE_BRIGHTEST: u32 = 0x303036ff;
        pub const IMAGE_PLACEHOLDER: u32 = 0x242429ff;
        pub const FILL_WHITE: u32 = 0xffffffff;
        pub const FILL_30: u32 = 0xffffff26;
        pub const FILL_40: u32 = 0xffffff14;
        pub const FILL_50: u32 = 0xffffff0d;
        pub const ROW_HOVER: u32 = 0xffffff1a;
        pub const DIVIDER_20: u32 = 0xffffff14;
        pub const DIVIDER_10: u32 = 0xffffff4d;
        pub const FROSTED_NAV: u32 = 0x0000008c;
        pub const FLOATING_SURFACE: u32 = 0x282828bf;
        /// O fundo da barra do player: opaco (o `#1e1e1e` do TidalFast).
        pub const PLAYER_BAR_BG: u32 = 0x1e1e1eff;
        /// O painel da fila é totalmente opaco: TIDAL desktop's #171717.
        pub const QUEUE_PANEL: u32 = 0x171717ff;
        pub const HEADER_CHIP: u32 = 0x282828bf;
        pub const SMALL_HEADER_BG: u32 = 0x0000008c;
        pub const TEXT_10: u32 = 0xffffffff;
        pub const TEXT_20: u32 = 0xffffff8c;
        pub const TEXT_30: u32 = 0xffffff4d;
        pub const TEXT_DESCRIPTION: u32 = 0xafafb6ff;
        pub const TEXT_TERTIARY: u32 = 0x787887ff;
        pub const INDEX_NUMBER: u32 = 0x79777fff;
        pub const TABLE_HEADER: u32 = 0xffffff99;
        pub const BUTTON_PRIMARY_LABEL: u32 = 0x101010ff;
        pub const ACCENT: u32 = 0x33ffeeff;
        pub const ACCENT_DARK: u32 = 0x3d8f88ff;
        pub const WARNING: u32 = 0xff3269ff;
        pub const RED: u32 = 0xff4242ff;
        pub const YELLOW: u32 = 0xffd432ff;
        pub const GREEN: u32 = 0x33ffa9ff;
        pub const BLUE_FOCUS: u32 = 0x006affff;
        pub const HEADLINERS: u32 = 0xc0ff00ff;
        pub const OVERLAY: u32 = 0x18181bff;
        pub const OUTLINE: u32 = 0x26262bff;
        /// A borda do cartão dos Ajustes: a #18181b do TIDAL.
        pub const CARD_LINE: u32 = 0x18181bff;
        pub const SHADOW: u32 = 0x000000a0;
        pub const TEXT_DIM: u32 = 0x79777fff;
        pub const DANGER: u32 = 0xff6b7aff;
        pub const KEYCAP: u32 = 0x464648ff;
        pub const CARD_DESCRIPTION: u32 = 0xb0b0b2ff;
        /// A capa de uma pasta e o glifo sobre ela.
        pub const FOLDER_PLATE: u32 = 0x1c1c1cff;
        pub const FOLDER_INK: u32 = 0xffffff59;
        /// O hover sobre uma superfície flutuante.
        pub const HOVER_VEIL: u32 = 0xffffff1a;
        /// O trilho de uma barra de progresso de download.
        pub const PROGRESS_TRACK: u32 = 0xffffff26;
        pub const JOB_FAILED: u32 = 0xff6b6bff;
        /// Os rótulos e o preenchimento dos campos de um diálogo.
        pub const TEXT_MUTED: u32 = 0x787887ff;
        pub const FIELD: u32 = 0x242429ff;
        /// O pill destrutivo e o texto dele.
        pub const DELETE: u32 = 0xcc0023ff;
        pub const ON_DELETE: u32 = 0xffffffff;
        /// A segunda linha de um card ou do topo de um menu.
        pub const TEXT_SECONDARY: u32 = 0xafafb6ff;
        /// O véu atrás de um diálogo.
        pub const BACKDROP: u32 = 0x000000cc;
        /// O pill principal de um diálogo e o texto dele.
        pub const PILL_FILL: u32 = 0xffffffff;
        pub const PILL_LABEL: u32 = 0x000000ff;
        pub const QUALITY_MAX: u32 = YELLOW;
        /// O contador do Feed na sidebar e o número nele.
        pub const COUNTER: u32 = 0xcc0023ff;
        pub const COUNTER_INK: u32 = 0xffffffff;
        /// O selo "E" e a letra dele.
        pub const EXPLICIT_FILL: u32 = 0xe6e6e6ff;
        pub const EXPLICIT_INK: u32 = 0x101010ff;
        /// As pílulas do Explore.
        pub const LINK_PILL: u32 = 0x323232ff;
        pub const LINK_PILL_HOVER: u32 = 0x404040ff;
        pub const LINK_PILL_INK: u32 = 0xeaeaeaff;
    }

    /// Tema claro: os mesmos papéis do escuro (os que a paleta e o tema do
    /// kit usam), para fundo claro.
    pub mod light {
        pub const WINDOW_BG: u32 = 0xffffffff;
        pub const SURFACE_10: u32 = 0xf2f2f4ff;
        pub const SURFACE_30: u32 = 0xffffffff;
        pub const IMAGE_PLACEHOLDER: u32 = 0xe4e4e8ff;
        /// O preenchimento principal (no escuro, o branco).
        pub const FILL_WHITE: u32 = 0x101012ff;
        pub const FILL_30: u32 = 0x00000024;
        pub const FILL_40: u32 = 0x00000014;
        pub const ROW_HOVER: u32 = 0x0000000f;
        pub const DIVIDER_20: u32 = 0x0000001a;
        pub const FLOATING_SURFACE: u32 = 0xfafafaf2;
        /// O fundo da barra do player: opaco (par do escuro no tema claro).
        pub const PLAYER_BAR_BG: u32 = 0xfafafaff;
        pub const QUEUE_PANEL: u32 = 0xf5f5f6ff;
        pub const HEADER_CHIP: u32 = 0x0000000f;
        pub const TEXT_10: u32 = 0x101012ff;
        pub const TEXT_20: u32 = 0x000000ad;
        pub const TEXT_30: u32 = 0x0000008f;
        pub const TABLE_HEADER: u32 = 0x00000099;
        pub const BUTTON_PRIMARY_LABEL: u32 = 0xffffffff;
        pub const ACCENT: u32 = 0x007068ff;
        pub const RED: u32 = 0xc41030ff;
        pub const OVERLAY: u32 = 0xffffffff;
        pub const OUTLINE: u32 = 0xdcdce0ff;
        /// A borda do cartão dos Ajustes (o contorno no claro).
        pub const CARD_LINE: u32 = 0xdcdce0ff;
        pub const SHADOW: u32 = 0x00000040;
        pub const TEXT_DIM: u32 = 0x6b6a70ff;
        pub const DANGER: u32 = 0xc41030ff;
        pub const KEYCAP: u32 = 0xe4e4e8ff;
        pub const CARD_DESCRIPTION: u32 = 0x4c4c50ff;
        pub const FOLDER_PLATE: u32 = 0xe4e4e8ff;
        pub const FOLDER_INK: u32 = 0x00000066;
        pub const HOVER_VEIL: u32 = 0x0000000f;
        pub const PROGRESS_TRACK: u32 = 0x0000001f;
        pub const JOB_FAILED: u32 = 0xc41030ff;
        pub const TEXT_MUTED: u32 = 0x66666eff;
        pub const FIELD: u32 = 0xececefff;
        pub const DELETE: u32 = 0xcc0023ff;
        pub const ON_DELETE: u32 = 0xffffffff;
        pub const TEXT_SECONDARY: u32 = 0x55555cff;
        pub const BACKDROP: u32 = 0x00000066;
        pub const PILL_FILL: u32 = 0x101012ff;
        pub const PILL_LABEL: u32 = 0xffffffff;
        pub const QUALITY_MAX: u32 = 0x7a5d00ff;
        pub const COUNTER: u32 = 0xcc0023ff;
        pub const COUNTER_INK: u32 = 0xffffffff;
        pub const EXPLICIT_FILL: u32 = 0x55555cff;
        pub const EXPLICIT_INK: u32 = 0xffffffff;
        pub const LINK_PILL: u32 = 0xececefff;
        pub const LINK_PILL_HOVER: u32 = 0xe0e0e5ff;
        pub const LINK_PILL_INK: u32 = 0x101012ff;
    }

    /// Cores sobre capas e vídeo: iguais nos dois temas, porque o fundo é a
    /// imagem.
    pub mod media {
        pub const INK: u32 = 0xffffffff;
        pub const BLACK: u32 = 0x000000ff;
        /// O texto escuro sobre um pill branco.
        pub const INK_ON_LIGHT: u32 = 0x101010ff;
        /// O hover do botão branco de play.
        pub const BUTTON_HOVER: u32 = 0xddddddff;
        /// A cor de um fundo sem capa (`0xRRGGBB`).
        pub const TINT_FALLBACK: u32 = 0x1c1c1c;
        /// O troféu do My Activity (`0xRRGGBB`).
        pub const TROPHY_GOLD: u32 = 0xf2b22e;
        /// Os dois tons do disco de microfone de um artista sem foto e o
        /// fundo de um artista sem cor (`0xRRGGBB`).
        pub const MIC_DISC_TOP: u32 = 0x9a9a9e;
        pub const MIC_DISC_BOTTOM: u32 = 0x3a3a3e;
        pub const ARTIST_NEUTRAL: u32 = 0x5a5a5e;
        /// Os dois tons do degradê da capa de "Minhas músicas" (`0xRRGGBB`).
        pub const LIKED_TOP: u32 = 0x450af5;
        pub const LIKED_BOTTOM: u32 = 0xc4efd9;
    }

    /// Canal alfa de uma cor `0xRRGGBBAA` normalizado para `0.0..=1.0`.
    pub const fn alpha(c: u32) -> f32 {
        (c & 0xff) as f32 / 255.0
    }
}

#[allow(dead_code)] // catálogo da spec (ver o topo)
pub mod radius {
    //! Raios de canto em pixels.

    pub const EXTRA_SMALL: f32 = 4.0;
    pub const SMALL: f32 = 8.0;
    pub const REGULAR: f32 = 12.0;
    pub const FULL: f32 = 1000.0;
    /// Botões e chips clicáveis: pill cheia (o raio do desenho do TIDAL).
    pub const PILL: f32 = FULL;
    pub const COVER: f32 = 2.0;
    pub const NAV_ITEM: f32 = 12.0;
    pub const FLOATING_PANEL: f32 = 16.0;
    pub const FORM: f32 = 8.0;
    pub const MODAL: f32 = 20.0;
}

pub mod space {
    //! Escala de espaçamento em pixels.

    pub const SCALE: [f32; 12] = [
        2.0, 4.0, 8.0, 12.0, 16.0, 20.0, 24.0, 32.0, 40.0, 48.0, 64.0, 80.0,
    ];
}

#[allow(dead_code)] // catálogo da spec (ver o topo)
pub mod typography {
    //! Tipografia: família, estilos de texto e pesos.

    pub const FAMILY: &str = "Geist";

    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct TextStyle {
        pub size: f32,
        pub line_height: f32,
        pub weight: u16,
        pub uppercase: bool,
        pub letter_spacing: f32,
    }

    pub const BODY: TextStyle = TextStyle {
        size: 14.0,
        line_height: 20.0,
        weight: 500,
        uppercase: false,
        letter_spacing: 0.0,
    };
    pub const DISPLAY_10: TextStyle = TextStyle {
        size: 32.0,
        line_height: 40.0,
        weight: 700,
        uppercase: false,
        letter_spacing: 0.0,
    };
    pub const DISPLAY_20: TextStyle = TextStyle {
        size: 48.0,
        line_height: 56.0,
        weight: 500,
        uppercase: false,
        letter_spacing: 0.0,
    };
    pub const HEADING_30: TextStyle = TextStyle {
        size: 25.0,
        line_height: 32.0,
        weight: 700,
        uppercase: false,
        letter_spacing: 0.0,
    };
    pub const HEADING_20: TextStyle = TextStyle {
        size: 19.0,
        line_height: 26.0,
        weight: 700,
        uppercase: false,
        letter_spacing: 0.0,
    };
    pub const HEADING_10: TextStyle = TextStyle {
        size: 14.0,
        line_height: 22.0,
        weight: 700,
        uppercase: false,
        letter_spacing: 0.0,
    };
    pub const PARAGRAPH_30: TextStyle = TextStyle {
        size: 16.0,
        line_height: 24.0,
        weight: 400,
        uppercase: false,
        letter_spacing: 0.0,
    };
    pub const PARAGRAPH_20: TextStyle = TextStyle {
        size: 14.0,
        line_height: 22.0,
        weight: 400,
        uppercase: false,
        letter_spacing: 0.0,
    };
    pub const PARAGRAPH_10: TextStyle = TextStyle {
        size: 12.0,
        line_height: 18.0,
        weight: 400,
        uppercase: false,
        letter_spacing: 0.0,
    };
    pub const HEADING_5: TextStyle = TextStyle {
        size: 12.0,
        line_height: 20.0,
        weight: 500,
        uppercase: true,
        letter_spacing: 0.8,
    };
    pub const CAPITAL_DEMI: TextStyle = TextStyle {
        size: 10.0,
        line_height: 16.0,
        weight: 600,
        uppercase: true,
        letter_spacing: 1.5,
    };
    pub const PAGE_TITLE: TextStyle = TextStyle {
        size: 32.0,
        line_height: 40.0,
        weight: 700,
        uppercase: false,
        letter_spacing: -0.32,
    };
    pub const SMALL_HEADER_TITLE: TextStyle = TextStyle {
        size: 16.0,
        line_height: 24.0,
        weight: 700,
        uppercase: false,
        letter_spacing: 0.0,
    };
}

#[allow(dead_code)] // catálogo da spec (ver o topo)
pub mod layout {
    //! Dimensões de layout em pixels.

    pub const SIDEBAR_WIDTH: f32 = 240.0;
    pub const HEADER_HEIGHT: f32 = 56.0;
    pub const SMALL_HEADER_HEIGHT: f32 = 168.0;
    pub const PLAYER_BAR_HEIGHT: f32 = 88.0;
    pub const CONTENT_BOTTOM_PADDING: f32 = 112.0;
    pub const PAGE_SIDE_INSET: f32 = 48.0;
    pub const MIN_WINDOW_WIDTH: f32 = 800.0;
    pub const MIN_WINDOW_HEIGHT: f32 = 600.0;
    pub const DEFAULT_WINDOW_WIDTH: f32 = 1440.0;
    pub const DEFAULT_WINDOW_HEIGHT: f32 = 900.0;
    /// Abaixo desta largura a sidebar vira o rail e a página perde margem.
    pub const NARROW_WIDTH: f32 = 900.0;
    pub const NARROW_SIDE_INSET: f32 = 16.0;
    /// Abaixo desta largura a player bar aperta os vãos e o volume.
    pub const COMPACT_PLAYER_WIDTH: f32 = 1100.0;
}

#[allow(dead_code)] // catálogo da spec (ver o topo)
pub mod motion {
    //! Curvas de aceleração e durações de animação.

    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct Bezier(pub f32, pub f32, pub f32, pub f32);

    pub const ENTER: Bezier = Bezier(0.26, 0.1, 0.48, 1.0);
    pub const EXIT: Bezier = Bezier(0.52, 0.0, 0.74, 0.0);
    pub const MOVE: Bezier = Bezier(0.76, 0.0, 0.24, 1.0);
    pub const PANEL: Bezier = Bezier(0.32, 0.72, 0.0, 1.0);

    pub const ENTER_MS: [u64; 3] = [100, 240, 400];
    pub const EXIT_MS: [u64; 3] = [100, 160, 300];
    pub const PANEL_MS: u64 = 400;
    pub const HOVER_MS: u64 = 200;
    pub const CARD_OVERLAY_MS: u64 = 300;
}

/// Opacidade aplicada a controles desabilitados.
#[allow(dead_code)] // catálogo da spec (ver o topo)
pub const DISABLED_OPACITY: f32 = 0.4;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alpha_tokens_match_spec() {
        let close = |c: u32, a: f32| (color::alpha(c) - a).abs() <= 1.0 / 255.0;
        assert!(close(color::dark::TEXT_20, 0.55));
        assert!(close(color::dark::TEXT_30, 0.30));
        assert!(close(color::dark::DIVIDER_20, 0.08));
        assert!(close(color::dark::ROW_HOVER, 0.10));
        assert!(close(color::dark::FLOATING_SURFACE, 0.75));
        assert!(close(color::dark::TABLE_HEADER, 0.60));
    }

    #[test]
    fn layout_matches_spec() {
        assert_eq!(layout::SIDEBAR_WIDTH + 1200.0, 1440.0);
        assert_eq!(layout::PLAYER_BAR_HEIGHT, 88.0);
        assert_eq!(typography::BODY.size, 14.0);
    }
}
