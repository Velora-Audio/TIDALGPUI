//! A seção Armazenamento dos Ajustes: as pastas com o tamanho de cada
//! uma, o espaço livre, a limpeza e a entrada dos Downloads.
//!
//! Os tamanhos são medidos fora da thread da UI (um `spawn_blocking` no
//! runtime, como as capas): a página abre com os lugares vazios e os
//! números caem quando a conta termina.

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::Button;
use gpui_kit::component::radio::Radio;
use gpui_kit::component::{Disableable, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};

use crate::messages;
use crate::router::Route;
use crate::settings::AUDIO_CACHE_SIZES;
use crate::shell::with_text_style;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};
use desktop_platform::diskspace::available_space;

use super::SettingsView;
use super::common::{CONTROL_WIDTH, TEXT_MIN_WIDTH, label, label_owned, megabytes, setting};
use super::common::{setting_frame, setting_switch};

/// Os tamanhos medidos fora da UI; `None` = ainda medindo.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Sizes {
    pub config: Option<u64>,
    pub state: Option<u64>,
    pub cache: Option<u64>,
    /// A soma das pastas que a limpeza apaga.
    pub clearable: Option<u64>,
    /// As capas guardadas (parte do `clearable`).
    pub covers: Option<u64>,
}

/// As pastas do cache que se refazem sozinhas (o áudio guardado, as
/// letras, as capas e as cópias de Home e da coleção); o resto do cache
/// não é apagado por aqui.
pub(crate) const CLEARABLE_CACHE: [&str; 5] = [
    "audio",
    "lyrics",
    "home",
    "library",
    crate::image_cache::COVER_CACHE_DIR,
];

impl SettingsView {
    /// Liga/desliga o cache de áudio: grava e move o player na hora (o
    /// guardado fica no disco e volta ao religar).
    pub(super) fn set_audio_cache(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_audio_cache_enabled(enabled, dirs.as_ref()) {
                log::warn!("não foi possível gravar o cache de áudio: {error}");
            }
            cx.notify();
        });
        self.player
            .update(cx, |player, cx| player.set_audio_cache_enabled(enabled, cx));
    }

    /// O teto do cache de áudio: grava (baixar o teto apaga o excedente
    /// na hora) e move o player na hora.
    pub(super) fn set_audio_cache_max(&mut self, max: u64, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_audio_cache_max_bytes(max, dirs.as_ref()) {
                log::warn!("não foi possível gravar o teto do cache: {error}");
            }
            cx.notify();
        });
        self.player
            .update(cx, |player, cx| player.set_audio_cache_max_bytes(max, cx));
    }

    /// O teto do cache de capas: grava (baixar o teto apaga o excedente
    /// na hora) e aplica no global sem recriar.
    pub(super) fn set_cover_cache_max(&mut self, max: u64, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_cover_cache_max_bytes(max, dirs.as_ref()) {
                log::warn!("não foi possível gravar o teto do cache de capas: {error}");
            }
            cx.notify();
        });
    }

    /// O cache de capas: o uso em disco com os três tetos (1 GiB,
    /// 512 MiB, 256 MiB), com o Limpar abaixo apagando tudo o que foi
    /// guardado.
    fn cover_cache(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let max = { self.offline.settings.read(cx).cover_cache_max_bytes };
        let sizes = [
            (
                "settings-cover-cache-1gb",
                crate::image_cache::COVER_CACHE_SIZES[0],
                messages::COVER_CACHE_1GB,
            ),
            (
                "settings-cover-cache-512mb",
                crate::image_cache::COVER_CACHE_SIZES[1],
                messages::COVER_CACHE_512MB,
            ),
            (
                "settings-cover-cache-256mb",
                crate::image_cache::COVER_CACHE_SIZES[2],
                messages::COVER_CACHE_256MB,
            ),
        ]
        .map(|(id, size, name)| {
            Radio::new(id)
                .label(name.text())
                .checked(max == size)
                .on_click(cx.listener(move |this, _, _, cx| this.set_cover_cache_max(size, cx)))
                .into_any_element()
        });
        let stored = self.sizes.unwrap_or_default().covers;
        let usage = div().id("settings-cover-cache-usage").test_support();
        let usage = match stored {
            Some(bytes) => usage.aria_label(megabytes(bytes)),
            None => usage,
        };
        let usage = usage.child(
            with_text_style(
                div().child(stored.map_or_else(String::new, megabytes)),
                typography::PARAGRAPH_20,
            )
            .text_color(tidal.text_10),
        );
        v_flex()
            .w_full()
            .gap(px(space::SCALE[4]))
            .child(setting(
                messages::COVER_CACHE.text(),
                Some(messages::COVER_CACHE_HELP),
                usage,
                tidal,
            ))
            .child(
                v_flex()
                    .w_full()
                    .items_start()
                    .gap(px(space::SCALE[3]))
                    .child(label(
                        messages::COVER_CACHE_SIZE.text(),
                        Some(messages::COVER_CACHE_SIZE_HELP),
                        tidal,
                    ))
                    .children(sizes),
            )
            .into_any_element()
    }

    /// O cache de áudio: o liga/desliga e os três tetos (4 GiB, 1 GiB,
    /// 512 MiB), com o Limpar abaixo apagando tudo o que foi guardado.
    fn audio_cache(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let (enabled, max) = {
            let settings = self.offline.settings.read(cx);
            (settings.audio_cache_enabled, settings.audio_cache_max_bytes)
        };
        let sizes = [
            (
                "settings-audio-cache-4gb",
                AUDIO_CACHE_SIZES[0],
                messages::AUDIO_CACHE_4GB,
            ),
            (
                "settings-audio-cache-1gb",
                AUDIO_CACHE_SIZES[1],
                messages::AUDIO_CACHE_1GB,
            ),
            (
                "settings-audio-cache-512mb",
                AUDIO_CACHE_SIZES[2],
                messages::AUDIO_CACHE_512MB,
            ),
        ]
        .map(|(id, size, name)| {
            Radio::new(id)
                .label(name.text())
                .checked(max == size)
                .disabled(!enabled)
                .on_click(cx.listener(move |this, _, _, cx| this.set_audio_cache_max(size, cx)))
                .into_any_element()
        });
        v_flex()
            .w_full()
            .gap(px(space::SCALE[4]))
            .child(setting(
                messages::AUDIO_CACHE.text(),
                Some(messages::AUDIO_CACHE_HELP),
                setting_frame(
                    "settings-audio-cache",
                    setting_switch("settings-audio-cache-track")
                        .accessibility_label(messages::AUDIO_CACHE.text())
                        .checked(enabled)
                        .on_click(
                            cx.listener(move |this, on: &bool, _, cx| {
                                this.set_audio_cache(*on, cx)
                            }),
                        ),
                ),
                tidal,
            ))
            .child(
                v_flex()
                    .w_full()
                    .items_start()
                    .gap(px(space::SCALE[3]))
                    .child(label(
                        messages::AUDIO_CACHE_SIZE.text(),
                        Some(messages::AUDIO_CACHE_SIZE_HELP),
                        tidal,
                    ))
                    .children(sizes),
            )
            .into_any_element()
    }

    /// Uma pasta: o nome com o caminho à esquerda e o tamanho à direita
    /// (vazio enquanto mede, fora da thread da UI).
    fn folder_row(
        id: &'static str,
        name: crate::messages::Message,
        path: String,
        bytes: Option<u64>,
        tidal: &Palette,
    ) -> AnyElement {
        let size = div().id(id).test_support();
        let size = match bytes {
            Some(bytes) => size.aria_label(megabytes(bytes)),
            None => size,
        };
        let size = size.child(
            with_text_style(
                div().child(bytes.map_or_else(String::new, megabytes)),
                typography::PARAGRAPH_20,
            )
            .text_color(tidal.text_10),
        );
        h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(16.0))
            .child(div().flex_1().min_w(px(TEXT_MIN_WIDTH)).child(label_owned(
                name.text().to_string(),
                Some(path),
                tidal,
            )))
            .child(
                div()
                    .flex_shrink_0()
                    .min_w(px(CONTROL_WIDTH))
                    .max_w_full()
                    .flex()
                    .justify_end()
                    .child(size),
            )
            .into_any_element()
    }

    pub(super) fn storage(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let sizes = self.sizes.unwrap_or_default();
        let folders = [
            (
                "settings-size-settings",
                messages::STORAGE_SETTINGS,
                self.dirs.as_ref().map(|dirs| dirs.config.clone()),
                sizes.config,
            ),
            (
                "settings-size-state",
                messages::STORAGE_STATE,
                self.dirs.as_ref().map(|dirs| dirs.state.clone()),
                sizes.state,
            ),
            (
                "settings-size-cache",
                messages::STORAGE_CACHE,
                self.dirs.as_ref().map(|dirs| dirs.cache.clone()),
                sizes.cache,
            ),
        ]
        .map(|(id, name, folder, bytes)| {
            let folder = folder.map_or_else(
                || messages::STORAGE_UNKNOWN.text().to_string(),
                |folder| folder.display().to_string(),
            );
            Self::folder_row(id, name, folder, bytes, tidal)
        });
        let router = self.router.clone();
        let free = self
            .dirs
            .as_ref()
            .and_then(|dirs| available_space(&dirs.cache));
        let size = |id: &'static str, name: crate::messages::Message, bytes: Option<u64>| {
            let value = div().id(id).test_support();
            let value = match bytes {
                Some(bytes) => value.aria_label(megabytes(bytes)),
                None => value,
            };
            let value = value.child(
                with_text_style(
                    div().child(bytes.map_or_else(String::new, megabytes)),
                    typography::PARAGRAPH_20,
                )
                .text_color(tidal.text_10),
            );
            setting(name.text(), None, value, tidal)
        };
        v_flex()
            .w_full()
            .items_start()
            .gap(px(space::SCALE[4]))
            .children(folders)
            .child(size(
                "settings-cache-size",
                messages::CACHE_SIZE,
                sizes.clearable,
            ))
            .child(size("settings-free-space", messages::FREE_SPACE, free))
            .child(self.audio_cache(tidal, cx))
            .child(self.cover_cache(tidal, cx))
            .child(setting(
                messages::CLEAR_CACHE.text(),
                Some(messages::CLEAR_CACHE_HELP),
                Button::new("settings-clear-cache")
                    .rounded(px(radius::PILL))
                    .label(messages::CLEAR_CACHE.text())
                    .disabled(sizes.clearable.unwrap_or(0) == 0)
                    .on_click(cx.listener(|this, _, _, cx| this.clear_cache(cx))),
                tidal,
            ))
            .child(
                Button::new("settings-open-downloads")
                    .rounded(px(radius::PILL))
                    .label(messages::OPEN_DOWNLOADS.text())
                    .on_click(move |_, _, cx| {
                        router.update(cx, |router, cx| router.open(Route::Downloads, cx))
                    }),
            )
            .into_any_element()
    }
}
