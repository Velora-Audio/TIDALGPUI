//! A seção Aparência dos Ajustes: o tema, o fundo do now playing e o
//! Upload da sidebar.

use gpui_kit::component::radio::Radio;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};

use crate::messages;
use crate::settings::ThemeChoice;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space};

use super::SettingsView;
use super::common::{label, preview, setting, setting_frame, setting_switch};

impl SettingsView {
    pub(super) fn set_theme(&mut self, theme: ThemeChoice, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_theme(theme, dirs.as_ref()) {
                log::warn!("não foi possível gravar o tema: {error}");
            }
            cx.notify();
        });
    }

    /// O fundo do now playing: grava (a tela lê das configurações).
    pub(super) fn set_background(
        &mut self,
        background: crate::settings::PlayerBackground,
        cx: &mut Context<Self>,
    ) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_player_background(background, dirs.as_ref()) {
                log::warn!("não foi possível gravar o fundo: {error}");
            }
            cx.notify();
        });
    }

    /// O "Hide Uploads tab": escondido, a linha Upload sai da sidebar.
    pub(super) fn set_hide_uploads(&mut self, hidden: bool, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_hide_uploads_tab(hidden, dirs.as_ref()) {
                log::warn!("não foi possível gravar o hide uploads: {error}");
            }
            cx.notify();
        });
    }

    /// O tema: um rádio por opção, cada um sob a miniatura das cores dele.
    pub(super) fn appearance(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let current = self.offline.settings.read(cx).theme;
        let options = [
            (
                "settings-theme-dark",
                ThemeChoice::Dark,
                messages::THEME_DARK,
                Palette::dark(),
            ),
            (
                "settings-theme-light",
                ThemeChoice::Light,
                messages::THEME_LIGHT,
                Palette::light(),
            ),
        ]
        .map(|(id, choice, name, colors)| {
            v_flex()
                .gap(px(space::SCALE[2]))
                .child(
                    div()
                        .id(format!("{id}-preview"))
                        .cursor_pointer()
                        .rounded(px(radius::SMALL))
                        .border_2()
                        .border_color(if current == choice {
                            tidal.accent
                        } else {
                            tidal.divider_20
                        })
                        .overflow_hidden()
                        .on_click(cx.listener(move |this, _, _, cx| this.set_theme(choice, cx)))
                        .child(preview(&colors)),
                )
                .child(
                    Radio::new(id)
                        .label(name.text())
                        .checked(current == choice)
                        .on_click(cx.listener(move |this, _, _, cx| this.set_theme(choice, cx))),
                )
        });
        v_flex()
            .w_full()
            .gap(px(space::SCALE[3]))
            .child(label(
                messages::THEME.text(),
                Some(messages::THEME_HELP),
                tidal,
            ))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap(px(space::SCALE[4]))
                    .children(options),
            )
            .into_any_element()
    }

    /// O fundo do now playing: um rádio por opção.
    pub(super) fn background(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let current = self.offline.settings.read(cx).player_background;
        let options = [
            (
                "settings-background-blur",
                crate::settings::PlayerBackground::Blur,
                messages::BACKGROUND_BLUR,
            ),
            (
                "settings-background-color",
                crate::settings::PlayerBackground::Color,
                messages::BACKGROUND_COLOR,
            ),
        ]
        .map(|(id, background, name)| {
            Radio::new(id)
                .label(name.text())
                .checked(current == background)
                .on_click(cx.listener(move |this, _, _, cx| this.set_background(background, cx)))
        });
        v_flex()
            .w_full()
            .items_start()
            .gap(px(space::SCALE[3]))
            .child(label(
                messages::BACKGROUND.text(),
                Some(messages::BACKGROUND_HELP),
                tidal,
            ))
            .children(options)
            .into_any_element()
    }

    /// A aparência: o tema, o fundo do now playing e o Upload da sidebar.
    pub(super) fn appearance_full(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let hidden = self.offline.settings.read(cx).hide_uploads_tab;
        v_flex()
            .w_full()
            .gap(px(space::SCALE[4]))
            .child(self.appearance(tidal, cx))
            .child(self.background(tidal, cx))
            .child(setting(
                messages::HIDE_UPLOADS.text(),
                Some(messages::HIDE_UPLOADS_HELP),
                setting_frame(
                    "settings-hide-uploads",
                    setting_switch("settings-hide-uploads-track")
                        .accessibility_label(messages::HIDE_UPLOADS.text())
                        .checked(hidden)
                        .on_click(cx.listener(move |this, on: &bool, _, cx| {
                            this.set_hide_uploads(*on, cx)
                        })),
                ),
                tidal,
            ))
            .into_any_element()
    }
}
