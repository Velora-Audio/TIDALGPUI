//! Os temas escuro e claro: fonte empacotada, ícones próprios e o tema
//! derivado dos tokens de `tokens`.
//!
//! `init` deve rodar depois de `gpui_kit::init` e antes de abrir qualquer
//! janela: registra a Geist no sistema de texto e aplica o tema.

pub mod media;
pub mod palette;
pub mod tokens;

#[cfg(test)]
mod tests;

pub use palette::{ActiveTidalTheme, Palette};

use std::borrow::Cow;
use std::rc::Rc;

use gpui_kit::component::{Theme, ThemeConfig, ThemeMode};
use gpui_kit::{App, AssetSource, Hsla, Result, SharedString};

use crate::settings::ThemeChoice;

/// Cor `0xRRGGBBAA` como `#rrggbbaa` minúsculo.
pub fn hex(c: u32) -> SharedString {
    format!("#{c:08x}").into()
}

/// Cor `0xRRGGBBAA` como `Hsla`.
pub fn hsla(c: u32) -> Hsla {
    gpui_kit::rgba(c).into()
}

/// Maiúsculas com respiro: o GPUI não expõe tracking (`TextStyle` só tem
/// tamanho, altura e peso), então o espaçamento entra como hair space
/// (U+200A) entre letras vizinhas, nunca ao redor de espaços.
pub fn tracked_caps(text: &str) -> String {
    let upper = text.to_uppercase();
    let mut out = String::with_capacity(upper.len());
    let mut previous: Option<char> = None;
    for current in upper.chars() {
        if let Some(before) = previous
            && before != ' '
            && current != ' '
        {
            out.push('\u{200a}');
        }
        out.push(current);
        previous = Some(current);
    }
    out
}

/// O tema do kit para um módulo de tokens, igual nos dois temas.
macro_rules! theme_config {
    ($theme:ident, $name:literal, $mode:expr) => {{
        use tokens::color::$theme as color;

        let mut config = ThemeConfig::default();
        config.name = $name.into();
        config.mode = $mode;
        config.font_family = Some(tokens::typography::FAMILY.into());
        config.font_size = Some(tokens::typography::BODY.size);
        config.radius = Some(tokens::radius::SMALL as usize);

        let colors = &mut config.colors;
        colors.background = Some(hex(color::WINDOW_BG));
        colors.foreground = Some(hex(color::TEXT_10));
        colors.muted_foreground = Some(hex(color::TEXT_20));
        colors.muted = Some(hex(color::SURFACE_10));
        colors.border = Some(hex(color::DIVIDER_20));
        colors.primary = Some(hex(color::FILL_WHITE));
        colors.primary_foreground = Some(hex(color::BUTTON_PRIMARY_LABEL));
        colors.secondary = Some(hex(color::FILL_40));
        colors.secondary_hover = Some(hex(color::FILL_30));
        colors.accent = Some(hex(color::ROW_HOVER));
        colors.accent_foreground = Some(hex(color::TEXT_10));
        colors.link = Some(hex(color::ACCENT));
        colors.ring = Some(hex(color::FILL_WHITE));
        colors.danger = Some(hex(color::RED));
        colors.popover = Some(hex(color::SURFACE_30));
        colors.popover_foreground = Some(hex(color::TEXT_10));
        colors.list_hover = Some(hex(color::ROW_HOVER));
        colors.list_active = Some(hex(color::ROW_HOVER));
        colors.title_bar = Some(hex(color::WINDOW_BG));
        colors.title_bar_border = Some(hex(color::WINDOW_BG));
        colors.sidebar = Some(hex(color::WINDOW_BG));
        colors.scrollbar_thumb = Some(hex(color::FILL_30));
        colors.table_head_foreground = Some(hex(color::TABLE_HEADER));

        config
    }};
}

/// Tema escuro do TIDAL, derivado dos tokens de `tokens::color::dark`.
pub fn tidal_dark() -> ThemeConfig {
    theme_config!(dark, "TIDAL Dark", ThemeMode::Dark)
}

/// Tema claro, derivado dos tokens de `tokens::color::light`.
pub fn tidal_light() -> ThemeConfig {
    theme_config!(light, "TIDAL Light", ThemeMode::Light)
}

/// A Geist (OFL, `assets/fonts/Geist-OFL.txt`) em arquivos estáticos, um
/// por peso usado na interface: o GPUI 0.3.14 escolhe uma face por família
/// e desenha no peso dela, então uma fonte variável sairia toda em 400.
pub(crate) const EMBEDDED_FONTS: [&[u8]; 4] = [
    include_bytes!("../../assets/fonts/Geist-Regular.ttf"),
    include_bytes!("../../assets/fonts/Geist-Medium.ttf"),
    include_bytes!("../../assets/fonts/Geist-SemiBold.ttf"),
    include_bytes!("../../assets/fonts/Geist-Bold.ttf"),
];

/// Registra a fonte empacotada e aplica o tema escuro (o padrão; a shell
/// aplica o gravado nas configurações).
///
/// Deve rodar depois de `gpui_kit::init` e antes de abrir qualquer janela.
pub fn init(cx: &mut App) {
    cx.text_system()
        .add_fonts(EMBEDDED_FONTS.iter().copied().map(Cow::Borrowed).collect())
        .expect("falha ao registrar a fonte Geist");

    apply(ThemeChoice::Dark, cx);
}

/// Troca o tema do kit e a paleta global; as janelas se redesenham.
pub fn apply(choice: ThemeChoice, cx: &mut App) {
    let (config, palette) = match choice {
        ThemeChoice::Dark => (tidal_dark(), Palette::dark()),
        ThemeChoice::Light => (tidal_light(), Palette::light()),
    };
    cx.set_global(palette);
    let config = Rc::new(config);
    Theme::update(cx, |theme| theme.apply_config(&config));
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
