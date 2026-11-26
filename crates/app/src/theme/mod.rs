//! Tema TIDAL escuro: fonte empacotada, ícones próprios e o tema derivado
//! dos tokens de `tokens`.
//!
//! `init` deve rodar depois de `gpui_kit::init` e antes de abrir qualquer
//! janela: registra a Hanken Grotesk no sistema de texto e aplica o tema.

pub mod palette;
pub mod tokens;

#[cfg(test)]
mod tests;

pub use palette::{ActiveTidalTheme, Palette};

use std::borrow::Cow;
use std::rc::Rc;

use gpui_kit::component::{Theme, ThemeConfig, ThemeMode};
use gpui_kit::{App, AssetSource, Hsla, Result, SharedString};

use tokens::color;

/// Cor `0xRRGGBBAA` como `#rrggbbaa` minúsculo.
pub fn hex(c: u32) -> SharedString {
    format!("#{c:08x}").into()
}

/// Cor `0xRRGGBBAA` como `Hsla`.
pub fn hsla(c: u32) -> Hsla {
    gpui_kit::rgba(c).into()
}

/// Tema escuro do TIDAL, derivado dos tokens de `tokens::color::dark`.
pub fn tidal_dark() -> ThemeConfig {
    let mut config = ThemeConfig::default();
    config.name = "TIDAL Dark".into();
    config.mode = ThemeMode::Dark;
    config.font_family = Some(tokens::typography::FAMILY.into());
    config.font_size = Some(tokens::typography::BODY.size);
    config.radius = Some(tokens::radius::SMALL as usize);

    let colors = &mut config.colors;
    colors.background = Some(hex(color::dark::WINDOW_BG));
    colors.foreground = Some(hex(color::dark::TEXT_10));
    colors.muted_foreground = Some(hex(color::dark::TEXT_20));
    colors.muted = Some(hex(color::dark::SURFACE_10));
    colors.border = Some(hex(color::dark::DIVIDER_20));
    colors.primary = Some(hex(color::dark::FILL_WHITE));
    colors.primary_foreground = Some(hex(color::dark::BUTTON_PRIMARY_LABEL));
    colors.secondary = Some(hex(color::dark::FILL_40));
    colors.secondary_hover = Some(hex(color::dark::FILL_30));
    colors.accent = Some(hex(color::dark::ROW_HOVER));
    colors.accent_foreground = Some(hex(color::dark::TEXT_10));
    colors.link = Some(hex(color::dark::ACCENT));
    colors.ring = Some(hex(color::dark::FILL_WHITE));
    colors.danger = Some(hex(color::dark::RED));
    colors.popover = Some(hex(color::dark::SURFACE_30));
    colors.popover_foreground = Some(hex(color::dark::TEXT_10));
    colors.list_hover = Some(hex(color::dark::ROW_HOVER));
    colors.list_active = Some(hex(color::dark::ROW_HOVER));
    colors.title_bar = Some(hex(color::dark::WINDOW_BG));
    colors.title_bar_border = Some(hex(color::dark::WINDOW_BG));
    colors.sidebar = Some(hex(color::dark::WINDOW_BG));
    colors.scrollbar_thumb = Some(hex(color::dark::FILL_30));
    colors.table_head_foreground = Some(hex(color::dark::TABLE_HEADER));

    config
}

/// Registra a fonte empacotada, aplica o tema TIDAL escuro e instala a
/// paleta global do tema ativo.
///
/// Deve rodar depois de `gpui_kit::init` e antes de abrir qualquer janela.
pub fn init(cx: &mut App) {
    cx.text_system()
        .add_fonts(vec![Cow::Borrowed(
            include_bytes!("../../assets/fonts/HankenGrotesk.ttf").as_slice(),
        )])
        .expect("falha ao registrar a fonte Hanken Grotesk");

    let config = Rc::new(tidal_dark());
    Theme::update(cx, |theme| theme.apply_config(&config));
    cx.set_global(Palette::dark());
}

/// Arquivos próprios do app embutidos de `crates/app/assets` (os ícones em
/// `assets/icons/*.svg`), servidos sob o prefixo próprio `tidal/` como
/// `tidal/icons/<nome>.svg`, para não sombrear os ícones de mesmo nome do
/// GPUI-KIT.
#[derive(rust_embed::RustEmbed)]
#[folder = "assets"]
#[include = "icons/*.svg"]
#[prefix = "tidal/"]
struct AppFiles;

/// Fonte de assets do app: serve os ícones embutidos em `assets/icons` sob
/// `tidal/icons/<nome>.svg` e delega o restante ao
/// `gpui_kit::assets::Assets` (ícones padrão dos componentes).
pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path.is_empty() {
            return Ok(None);
        }

        if let Some(file) = AppFiles::get(path) {
            return Ok(Some(file.data));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(AppFiles::iter().filter_map(|p| p.starts_with(path).then(|| p.into())));
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}
