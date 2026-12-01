//! A seção Aparência dos Ajustes: o tema, o fundo do now playing, o zoom,
//! a barra de título, as capas animadas, os metadados e o que a sidebar
//! mostra (Upload e Coleção).

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::Button;
use gpui_kit::component::radio::Radio;
use gpui_kit::component::{Disableable, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::i18n::{self, Locale};
use crate::messages;
use crate::settings::{ThemeChoice, UI_SCALE_RANGE, UI_SCALE_STEP};
use crate::shell::with_text_style;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};

use super::SettingsView;
use super::common::{VALUE_MIN_WIDTH, label, preview, setting, setting_frame, setting_switch};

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

    /// Grava o idioma; a shell o aplica a todas as janelas.
    pub(super) fn set_language(&mut self, language: Option<Locale>, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_language(language, dirs.as_ref()) {
                log::warn!("não foi possível gravar o idioma: {error}");
            }
            cx.notify();
        });
    }

    /// O idioma: um rádio por idioma com tradução (o nome no próprio
    /// idioma) e o do sistema.
    pub(super) fn language(
        &self,
        tidal: &crate::theme::palette::Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let current = self.offline.settings.read(cx).language.clone();
        let current = current.as_deref().and_then(Locale::from_tag);
        let options = std::iter::once(None)
            .chain(i18n::OFFERED.iter().copied().map(Some))
            .map(|choice| {
                let (tag, name) = match choice {
                    Some(locale) => (locale.tag(), locale.native_name()),
                    None => ("system", messages::LANGUAGE_SYSTEM.text()),
                };
                Radio::new(format!("settings-language-{tag}"))
                    .label(name)
                    .checked(current == choice)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_language(choice, cx)))
            });
        v_flex()
            .w_full()
            .items_start()
            .gap(px(space::SCALE[3]))
            .child(label(
                messages::LANGUAGE.text(),
                Some(messages::LANGUAGE_HELP),
                tidal,
            ))
            .children(options)
            .into_any_element()
    }

    /// O zoom: grava e aplica na janela na hora (o `rem` padrão é 16).
    pub(super) fn set_zoom(&mut self, scale: f32, window: &mut Window, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        let applied = self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_ui_scale(scale, dirs.as_ref()) {
                log::warn!("não foi possível gravar o zoom: {error}");
            }
            cx.notify();
            settings.ui_scale
        });
        // A `Shell` reaplica o `rem` a cada quadro; aqui vale na hora.
        window.set_rem_size(px(16.0 * applied));
    }

    /// A barra de título própria: grava (vale na próxima janela).
    pub(super) fn set_custom_titlebar(&mut self, custom: bool, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_custom_titlebar(custom, dirs.as_ref()) {
                log::warn!("não foi possível gravar a barra de título: {error}");
            }
            cx.notify();
        });
    }

    /// As capas animadas: grava (o now playing lê a cada quadro).
    pub(super) fn set_animated_covers(&mut self, animated: bool, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_animated_covers(animated, dirs.as_ref()) {
                log::warn!("não foi possível gravar as capas animadas: {error}");
            }
            cx.notify();
        });
    }

    /// Os metadados na barra do player: grava (a barra lê ao desenhar).
    pub(super) fn set_show_metadata(&mut self, show: bool, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_show_metadata(show, dirs.as_ref()) {
                log::warn!("não foi possível gravar os metadados: {error}");
            }
            cx.notify();
        });
    }

    /// A Coleção na sidebar: grava (a sidebar lê ao desenhar).
    pub(super) fn set_show_collection(&mut self, show: bool, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_show_collection(show, dirs.as_ref()) {
                log::warn!("não foi possível gravar a coleção: {error}");
            }
            cx.notify();
        });
    }

    /// O zoom em passos de 10 pontos, com o valor à vista.
    pub(super) fn zoom(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let scale = self.offline.settings.read(cx).ui_scale;
        let percent = |scale: f32| (scale * 100.0).round() as u32;
        let value = messages::ZOOM_VALUE.fill(&[("percent", &percent(scale))]);
        let low = *UI_SCALE_RANGE.start();
        let high = *UI_SCALE_RANGE.end();
        setting(
            messages::ZOOM.text(),
            Some(messages::ZOOM_HELP),
            h_flex()
                .gap(px(space::SCALE[2]))
                .child(
                    Button::new("settings-zoom-down")
                        .rounded(px(radius::PILL))
                        .label("-")
                        .accessibility_label(
                            messages::ZOOM_VALUE
                                .fill(&[("percent", &percent(scale - UI_SCALE_STEP))]),
                        )
                        .disabled(scale <= low)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.set_zoom(scale - UI_SCALE_STEP, window, cx)
                        })),
                )
                .child(
                    div()
                        .id("settings-zoom-value")
                        .test_support()
                        .min_w(px(VALUE_MIN_WIDTH))
                        .child(
                            with_text_style(div().child(value), typography::PARAGRAPH_20)
                                .text_color(tidal.text_10),
                        ),
                )
                .child(
                    Button::new("settings-zoom-up")
                        .rounded(px(radius::PILL))
                        .label("+")
                        .accessibility_label(
                            messages::ZOOM_VALUE
                                .fill(&[("percent", &percent(scale + UI_SCALE_STEP))]),
                        )
                        .disabled(scale >= high)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.set_zoom(scale + UI_SCALE_STEP, window, cx)
                        })),
                ),
            tidal,
        )
    }
}

/// Uma linha de interruptor da Aparência: os ids da moldura e do trilho
/// com o nome e a ajuda da linha.
struct AppearanceToggle {
    id: &'static str,
    track: &'static str,
    name: messages::Message,
    help: messages::Message,
}

impl SettingsView {
    /// Um interruptor da Aparência ligado a um campo das configurações.
    fn appearance_switch(
        &self,
        toggle: AppearanceToggle,
        checked: bool,
        apply: impl Fn(&mut Self, bool, &mut Context<Self>) + 'static,
        tidal: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        setting(
            toggle.name.text(),
            Some(toggle.help),
            setting_frame(
                toggle.id,
                setting_switch(toggle.track)
                    .accessibility_label(toggle.name.text())
                    .checked(checked)
                    .on_click(cx.listener(move |this, on: &bool, _, cx| apply(this, *on, cx))),
            ),
            tidal,
        )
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

    /// A aparência: o tema, o fundo do now playing, o zoom, o idioma, a
    /// barra de título, as capas animadas, os metadados e o que a sidebar
    /// mostra.
    pub(super) fn appearance_full(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let settings = self.offline.settings.read(cx);
        let hidden = settings.hide_uploads_tab;
        let titlebar = settings.custom_titlebar;
        let animated = settings.animated_covers;
        let metadata = settings.show_metadata;
        let collection = settings.show_collection;
        v_flex()
            .w_full()
            .gap(px(space::SCALE[4]))
            .child(self.appearance(tidal, cx))
            .child(self.background(tidal, cx))
            .child(self.zoom(tidal, cx))
            .child(self.language(tidal, cx))
            .child(self.appearance_switch(
                AppearanceToggle {
                    id: "settings-titlebar",
                    track: "settings-titlebar-track",
                    name: messages::CUSTOM_TITLEBAR,
                    help: messages::CUSTOM_TITLEBAR_HELP,
                },
                titlebar,
                Self::set_custom_titlebar,
                tidal,
                cx,
            ))
            .child(self.appearance_switch(
                AppearanceToggle {
                    id: "settings-animated-covers",
                    track: "settings-animated-covers-track",
                    name: messages::ANIMATED_COVERS,
                    help: messages::ANIMATED_COVERS_HELP,
                },
                animated,
                Self::set_animated_covers,
                tidal,
                cx,
            ))
            .child(self.appearance_switch(
                AppearanceToggle {
                    id: "settings-metadata",
                    track: "settings-metadata-track",
                    name: messages::SHOW_METADATA,
                    help: messages::SHOW_METADATA_HELP,
                },
                metadata,
                Self::set_show_metadata,
                tidal,
                cx,
            ))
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
            .child(self.appearance_switch(
                AppearanceToggle {
                    id: "settings-collection",
                    track: "settings-collection-track",
                    name: messages::SHOW_COLLECTION,
                    help: messages::SHOW_COLLECTION_HELP,
                },
                collection,
                Self::set_show_collection,
                tidal,
                cx,
            ))
            .into_any_element()
    }
}
