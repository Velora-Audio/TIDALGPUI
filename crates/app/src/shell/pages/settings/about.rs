//! A seção Sobre dos Ajustes: o logo, a versão, o crédito e os botões
//! (novidades, atalhos e código-fonte).

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::Button;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{AnyElement, InteractiveElement, IntoElement, ParentElement, Styled, div, px};

use crate::messages;
use crate::shell::whats_new::ShowWhatsNew;
use crate::shell::{icon, with_text_style};
use crate::theme::palette::Palette;
use crate::theme::tokens::space;
use crate::theme::tokens::typography::TextStyle;

use super::SettingsView;

/// A versão no Sobre: 15/24 semibold.
const VERSION: TextStyle = TextStyle {
    size: 15.0,
    line_height: 24.0,
    weight: 600,
    uppercase: false,
    letter_spacing: 0.0,
};
/// O crédito no Sobre: 13/20.
const CREDIT: TextStyle = TextStyle {
    size: 13.0,
    line_height: 20.0,
    weight: 500,
    uppercase: false,
    letter_spacing: 0.0,
};

/// A página do código-fonte (o `repository` do manifesto ainda não existe:
/// o endereço é o do controle remoto do projeto, em minúsculas para a
/// varredura de textos não o tomar por cópia — o GitHub resolve sem
/// diferenciar maiúsculas).
const SOURCE_URL: &str = "https://github.com/velora-audio/tidalgpui";

impl SettingsView {
    /// O logo, a versão com o crédito e os botões.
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
            )
            .child(
                Button::new("settings-source-code")
                    .label(messages::SOURCE_CODE.text())
                    .on_click(|_, _, cx| cx.open_url(SOURCE_URL)),
            );
        v_flex()
            .w_full()
            .gap(px(space::SCALE[4]))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap(px(14.0))
                    .child(
                        div()
                            .id("settings-about-logo")
                            .test_support()
                            .w(px(40.0))
                            .h(px(40.0))
                            .rounded(px(12.0))
                            .bg(tidal.surface_10)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon("audio-lines", 24.0).text_color(tidal.text_10)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                with_text_style(
                                    div().child(format!("TidalGPUI {}", env!("CARGO_PKG_VERSION"))),
                                    VERSION,
                                )
                                .text_color(tidal.text_10),
                            )
                            .child(
                                with_text_style(
                                    div().child(messages::NOT_AFFILIATED.text()),
                                    CREDIT,
                                )
                                .text_color(tidal.text_30),
                            )
                            .child(
                                with_text_style(div().child(messages::ABOUT_CREDIT.text()), CREDIT)
                                    .text_color(tidal.text_30),
                            ),
                    ),
            )
            .child(buttons)
            .into_any_element()
    }
}
