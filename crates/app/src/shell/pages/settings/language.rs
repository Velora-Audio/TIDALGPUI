//! A seção Idioma dos Ajustes: um rádio por idioma com tradução.

use gpui_kit::component::radio::Radio;
use gpui_kit::component::v_flex;
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement, Styled, px};

use crate::i18n::{self, Locale};
use crate::messages;

use super::SettingsView;
use super::common::label;

impl SettingsView {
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

    /// Um rádio por idioma com tradução (o nome no próprio idioma) e o do
    /// sistema.
    pub(super) fn language(
        &self,
        tidal: &crate::theme::palette::Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use crate::theme::tokens::space;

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
}
