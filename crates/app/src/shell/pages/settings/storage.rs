//! A seção Armazenamento dos Ajustes: as pastas, o tamanho do cache, o
//! espaço livre, a limpeza e a entrada dos Downloads.

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::Button;
use gpui_kit::component::{Disableable, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, div, px,
};

use crate::messages;
use crate::router::Route;
use crate::theme::palette::Palette;
use crate::theme::tokens::space;
use desktop_platform::diskspace::available_space;

use super::SettingsView;
use super::common::{label_owned, megabytes, setting};

/// As pastas do cache que se refazem sozinhas (letras e as cópias de Home
/// e da coleção); o resto do cache não é apagado por aqui.
pub(crate) const CLEARABLE_CACHE: [&str; 3] = ["lyrics", "home", "library"];

impl SettingsView {
    pub(super) fn storage(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let dirs = self.dirs.as_ref();
        let folders = [
            (messages::STORAGE_SETTINGS, dirs.map(|dirs| &dirs.config)),
            (messages::STORAGE_STATE, dirs.map(|dirs| &dirs.state)),
            (messages::STORAGE_CACHE, dirs.map(|dirs| &dirs.cache)),
        ]
        .map(|(name, folder)| {
            let folder = folder.map_or_else(
                || messages::STORAGE_UNKNOWN.text().to_string(),
                |folder| folder.display().to_string(),
            );
            label_owned(name.text().to_string(), Some(folder), tidal)
        });
        let router = self.router.clone();
        let free = dirs.and_then(|dirs| available_space(&dirs.cache));
        let size = |id: &'static str, name: crate::messages::Message, bytes: Option<u64>| {
            setting(
                name.text(),
                None,
                div().id(id).test_support().child(
                    crate::shell::with_text_style(
                        div().child(bytes.map_or_else(
                            || messages::STORAGE_UNKNOWN.text().to_string(),
                            megabytes,
                        )),
                        crate::theme::tokens::typography::PARAGRAPH_20,
                    )
                    .text_color(tidal.text_10),
                ),
                tidal,
            )
        };
        v_flex()
            .w_full()
            .items_start()
            .gap(px(space::SCALE[4]))
            .children(folders)
            .child(size(
                "settings-cache-size",
                messages::CACHE_SIZE,
                self.cache_bytes,
            ))
            .child(size("settings-free-space", messages::FREE_SPACE, free))
            .child(setting(
                messages::CLEAR_CACHE.text(),
                Some(messages::CLEAR_CACHE_HELP),
                Button::new("settings-clear-cache")
                    .label(messages::CLEAR_CACHE.text())
                    .disabled(self.cache_bytes.unwrap_or(0) == 0)
                    .on_click(cx.listener(|this, _, _, cx| this.clear_cache(cx))),
                tidal,
            ))
            .child(
                Button::new("settings-open-downloads")
                    .label(messages::OPEN_DOWNLOADS.text())
                    .on_click(move |_, _, cx| {
                        router.update(cx, |router, cx| router.open(Route::Downloads, cx))
                    }),
            )
            .into_any_element()
    }
}
