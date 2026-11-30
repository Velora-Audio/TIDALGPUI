//! A seção Sobre dos Ajustes: a versão, as novidades, a checagem de
//! update e os atalhos.

use gpui_kit::component::button::Button;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{AnyElement, IntoElement, ParentElement, Styled, px};

use crate::messages;
use crate::shell::whats_new::ShowWhatsNew;
use crate::theme::palette::Palette;
use crate::theme::tokens::space;

use super::SettingsView;
use super::common::setting;

impl SettingsView {
    /// A versão, as novidades, a checagem manual de update e os atalhos.
    pub(super) fn about(&self, tidal: &Palette) -> AnyElement {
        let buttons = h_flex()
            .flex_wrap()
            .gap(px(space::SCALE[2]))
            .child(
                Button::new("settings-whats-new")
                    .label(messages::WHATS_NEW.text())
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(ShowWhatsNew), cx)),
            )
            .child(
                Button::new("settings-shortcuts")
                    .label(messages::KEYBOARD_SHORTCUTS.text())
                    .on_click(|_, window, cx| {
                        window.dispatch_action(Box::new(crate::shell::keys::ShowShortcuts), cx)
                    }),
            );
        v_flex()
            .w_full()
            .gap(px(space::SCALE[4]))
            .child(setting(
                format!("TidalGPUI {}", env!("CARGO_PKG_VERSION")),
                Some(messages::NOT_AFFILIATED),
                buttons,
                tidal,
            ))
            .into_any_element()
    }
}
