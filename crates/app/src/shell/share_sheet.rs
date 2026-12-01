//! O modal leve de compartilhar: o título, a nota que quebra linha e a
//! linha com o ícone do link e o botão Copiar (que copia e avisa).

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::WindowExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    App, ClipboardItem, InteractiveElement, IntoElement, ParentElement, Styled, Window, div, px,
};

use super::{icon, toast, with_text_style};
use crate::messages;
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, typography};

/// A largura do modal, a mesma do submenu Compartilhar da faixa.
const SHEET_WIDTH: f32 = 345.0;

/// Abre o modal de compartilhar do link: título, nota e a linha do Copiar.
pub(crate) fn open_share_sheet(link: String, window: &mut Window, cx: &mut App) {
    let tidal = cx.tidal().clone();
    window.open_dialog(cx, move |dialog, _, _| {
        dialog.width(px(SHEET_WIDTH)).child(sheet(&link, &tidal))
    });
}

/// O cartão do modal: título, nota e a linha do copiar.
fn sheet(link: &str, tidal: &Palette) -> impl IntoElement {
    let link = link.to_string();
    v_flex()
        .id("share-sheet")
        .test_support()
        .w_full()
        .gap(px(12.0))
        .child(
            with_text_style(
                div()
                    .id("share-sheet-title")
                    .test_support()
                    .w_full()
                    .child(messages::SHARE_WITH_ANYONE.text()),
                SHEET_TITLE,
            )
            .text_color(tidal.text_10),
        )
        .child(
            with_text_style(
                div()
                    .id("share-sheet-note")
                    .test_support()
                    .w_full()
                    .child(messages::SHARE_NOTE.text()),
                SHEET_NOTE,
            )
            .text_color(tidal.text_secondary),
        )
        .child(
            h_flex()
                .id("share-sheet-row")
                .test_support()
                .w_full()
                .items_center()
                .gap(px(8.0))
                .child(icon("link", 16.0).text_color(tidal.text_30))
                .child(
                    Button::new("share-sheet-copy")
                        .rounded(px(radius::PILL))
                        .primary()
                        .label(messages::COPY.text())
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(link.clone()));
                            toast::info(messages::LINK_COPIED.text(), cx);
                        }),
                ),
        )
}

/// O título do modal: 14 semibold.
const SHEET_TITLE: typography::TextStyle = typography::TextStyle {
    size: 14.0,
    line_height: 20.0,
    weight: 600,
    uppercase: false,
    letter_spacing: 0.0,
};

/// A nota do modal: 12 semibold, quebra linha no cartão.
const SHEET_NOTE: typography::TextStyle = typography::TextStyle {
    size: 12.0,
    line_height: 16.0,
    weight: 600,
    uppercase: false,
    letter_spacing: 0.0,
};
