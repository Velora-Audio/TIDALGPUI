//! Tema TIDAL escuro: fonte empacotada, ícones próprios e o tema derivado
//! dos tokens de `tokens`.
//!
//! `init` deve rodar depois de `gpui_kit::init` e antes de abrir qualquer
//! janela: registra a Hanken Grotesk no sistema de texto e aplica o tema.

pub mod tokens;

#[cfg(test)]
mod tests;

use std::borrow::Cow;
use std::rc::Rc;

use gpui_kit::component::{Theme, ThemeConfig, ThemeMode};
use gpui_kit::{App, AssetSource, Hsla, Result, SharedString};

use tokens::color;

/// Cor `0xRRGGBBAA` como `#rrggbbaa` minúsculo.
#[cfg_attr(not(test), allow(dead_code))]
pub fn hex(c: u32) -> SharedString {
    format!("#{c:08x}").into()
}

/// Cor `0xRRGGBBAA` como `Hsla`.
#[cfg_attr(not(test), allow(dead_code))]
pub fn hsla(c: u32) -> Hsla {
    gpui_kit::rgba(c).into()
}

/// Tema escuro do TIDAL, derivado dos tokens de `tokens::color`.
#[cfg_attr(not(test), allow(dead_code))]
pub fn tidal_dark() -> ThemeConfig {
    let mut config = ThemeConfig::default();
    config.name = "TIDAL Dark".into();
    config.mode = ThemeMode::Dark;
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
}

/// Registra a fonte empacotada e aplica o tema TIDAL escuro.
///
/// Deve rodar antes de abrir qualquer janela.
#[cfg_attr(not(test), allow(dead_code))]
pub fn init(cx: &mut App) {
    cx.text_system()
        .add_fonts(vec![Cow::Borrowed(
            include_bytes!("../../assets/fonts/HankenGrotesk.ttf").as_slice(),
        )])
        .expect("falha ao registrar a fonte Hanken Grotesk");

    let config = Rc::new(tidal_dark());
    Theme::update(cx, |theme| theme.apply_config(&config));
}

macro_rules! icon_files {
    ($($name:literal),* $(,)?) => {
        /// Ícones próprios embutidos, servidos como `icons/<nome>.svg`.
        #[allow(dead_code)]
        const ICONS: &[(&str, &[u8])] = &[
            $((concat!("icons/", $name, ".svg"), include_bytes!(concat!("../../assets/icons/", $name, ".svg")))),*
        ];
    };
}

icon_files! {
    "arrow-down-to-line",
    "arrow-left-to-line",
    "arrow-right",
    "arrow-right-to-line",
    "arrow-up-down",
    "arrow-up-from-line",
    "arrow-up",
    "audio-lines",
    "badge-check",
    "ban",
    "bell",
    "bookmark-check",
    "bookmark-filled",
    "bookmark",
    "calendar",
    "car",
    "cast",
    "circle-play",
    "circle-plus-filled",
    "circle-plus",
    "code",
    "collection",
    "compass",
    "disc-3",
    "expand",
    "flame",
    "folder-plus",
    "gamepad-2",
    "globe",
    "grip-vertical",
    "headphones",
    "heart-filled",
    "heart",
    "house",
    "laptop",
    "layout-grid",
    "layout-list",
    "library",
    "link",
    "list-end",
    "list-music",
    "list-plus",
    "list-start",
    "list-video",
    "loader-circle",
    "lock-open",
    "lyrics-sync",
    "message-square-quote",
    "monitor-cog",
    "music",
    "note-plus",
    "pause-filled",
    "picture-in-picture",
    "player-compact",
    "player-next",
    "player-output",
    "player-pause",
    "player-play",
    "player-previous",
    "player-queue",
    "player-repeat-once",
    "player-repeat",
    "player-shuffle",
    "player-volume-mid",
    "player-volume-mute",
    "player-volume",
    "play-filled",
    "queue-lines",
    "radio",
    "repeat-1",
    "repeat",
    "row-add",
    "share-nodes",
    "share",
    "shrink",
    "shuffle",
    "sidebar-folder",
    "skip-back-filled",
    "skip-back",
    "skip-forward-filled",
    "skip-forward",
    "sparkles",
    "speaker",
    "square-e",
    "square-play",
    "square",
    "star",
    "tablet",
    "tag",
    "trending-up",
    "trophy",
    "tv",
    "videos",
    "volume-1",
    "volume",
    "watch",
    "wifi-off",
    "zap",
}

/// Fonte de assets do app: serve os ícones embutidos em `assets/icons` e
/// delega o restante ao `gpui_kit::assets::Assets` (ícones padrão dos
/// componentes).
#[allow(dead_code)]
pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, bytes)) = ICONS.iter().find(|(icon, _)| *icon == path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(
            ICONS
                .iter()
                .filter(|(icon, _)| icon.starts_with(path))
                .map(|(icon, _)| SharedString::from(*icon)),
        );
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}
