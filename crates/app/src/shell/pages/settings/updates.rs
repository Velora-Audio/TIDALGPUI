//! A seção Atualizações dos Ajustes: a origem e a checagem manual.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement, Styled, px};

use crate::messages;
use crate::shell::whats_new::update_controls;
use crate::theme::palette::Palette;
use crate::theme::tokens::space;

use super::SettingsView;
use super::common::value_row;

impl SettingsView {
    /// A origem das atualizações e a checagem manual (o módulo de updates
    /// não tem canal nem checagem automática).
    pub(super) fn updates(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let source = self.offline.settings.read(cx).update_url.clone();
        v_flex()
            .w_full()
            .gap(px(space::SCALE[4]))
            .child(value_row(
                "settings-update-source",
                messages::UPDATE_SOURCE.text(),
                Some(messages::UPDATES_HELP),
                source.unwrap_or_else(|| messages::UPDATE_SOURCE_NONE.text().to_string()),
                tidal,
            ))
            .children(crate::updates::shared(cx).map(|updates| {
                h_flex().w_full().justify_end().child(update_controls(
                    "settings-check-updates",
                    "",
                    &updates,
                    tidal,
                    cx,
                ))
            }))
            .into_any_element()
    }
}
