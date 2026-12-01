//! O diálogo What's New (as notas da versão que roda) e os controles da
//! checagem manual de update, que os Ajustes também usam. A regra de
//! quando abrir e a checagem moram em [`crate::updates`].
//!
//! Medidas do inventário (d-conta §58–59): cartão de 560 (margem 64),
//! raio 16, sombra (0,10) blur 40; corpo 15/23, título de bloco 18.
//! Desvio: as notas são só as da versão que roda (sem o acordeão das
//! anteriores) e o update é aviso + link, sem baixar nem instalar.

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Disableable, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, BoxShadow, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, StatefulInteractiveElement, Styled, Window, actions, div, point, px,
};

use super::Shell;
use crate::messages;
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::radius;
use crate::updates::{self, Block, Check, Updates};

actions!(whats_new, [ShowWhatsNew]);

const CARD_WIDTH: f32 = 560.0;
const CARD_MIN_WIDTH: f32 = 240.0;
const CARD_MARGIN: f32 = 64.0;
const CARD_PADDING: f32 = 24.0;
const CARD_RADIUS: f32 = 16.0;
const BODY_SIZE: f32 = 15.0;
const BODY_LINE: f32 = 23.0;
const HEADING_SIZE: f32 = 18.0;
const BLOCK_GAP: f32 = 9.0;
const BULLET_GUTTER: f32 = 20.0;
const BULLET_DOT: f32 = 3.0;

/// O botão "Check for updates" e o resultado da última checagem. `prefix`
/// separa os ids dos Ajustes (`settings-`/sem prefixo) dos do diálogo.
pub(crate) fn update_controls(
    check_id: &'static str,
    prefix: &'static str,
    updates: &Entity<Updates>,
    tidal: &Palette,
    cx: &App,
) -> AnyElement {
    let state = updates.read(cx).check_state().clone();
    let checking = state == Check::Checking;
    let check = {
        let updates = updates.clone();
        Button::new(check_id)
            .rounded(px(radius::PILL))
            .label(if checking {
                messages::CHECKING_FOR_UPDATES.text()
            } else {
                messages::CHECK_FOR_UPDATES.text()
            })
            .disabled(checking)
            .on_click(move |_, _, cx| updates.update(cx, |updates, cx| updates.check(cx)))
    };
    let status = |text: String, color| {
        div()
            .id(format!("{prefix}update-status"))
            .test_support()
            .aria_label(text.clone())
            .text_size(px(14.0))
            .text_color(color)
            .child(text)
    };
    let result: Option<AnyElement> = match state {
        Check::Idle => None,
        Check::Checking => Some(
            h_flex()
                .gap(px(8.0))
                .child(Spinner::new().with_size(px(16.0)))
                .child(status(
                    messages::CHECKING_FOR_UPDATES.text().into(),
                    tidal.text_20,
                ))
                .into_any_element(),
        ),
        Check::UpToDate => {
            Some(status(messages::UP_TO_DATE.text().into(), tidal.text_20).into_any_element())
        }
        Check::Available(release) => {
            let url = release.url.clone();
            Some(
                h_flex()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(status(
                        messages::UPDATE_AVAILABLE.fill(&[("version", &release.version)]),
                        tidal.text_10,
                    ))
                    .child(
                        Button::new(format!("{prefix}update-open"))
                            .rounded(px(radius::PILL))
                            .primary()
                            .label(messages::UPDATE_OPEN.text())
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                    )
                    .into_any_element(),
            )
        }
        Check::Failed => {
            let updates = updates.clone();
            Some(
                h_flex()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(status(
                        messages::UPDATE_CHECK_FAILED.text().into(),
                        tidal.danger,
                    ))
                    .child(
                        Button::new(format!("{prefix}update-retry"))
                            .rounded(px(radius::PILL))
                            .label(messages::UPDATE_RETRY.text())
                            .on_click(move |_, _, cx| {
                                updates.update(cx, |updates, cx| updates.check(cx))
                            }),
                    )
                    .into_any_element(),
            )
        }
    };
    v_flex()
        .items_end()
        .gap(px(8.0))
        .child(check)
        .children(result)
        .into_any_element()
}

fn body_text(text: String, tidal: &Palette) -> impl IntoElement {
    div()
        .min_w_0()
        .text_size(px(BODY_SIZE))
        .line_height(px(BODY_LINE))
        .text_color(tidal.text_20)
        .child(text)
}

fn notes(tidal: &Palette) -> AnyElement {
    let blocks = updates::blocks(updates::RELEASE_NOTES);
    v_flex()
        .id("whats-new-notes")
        .test_support()
        .gap(px(BLOCK_GAP))
        // O título de bloco ganha 12 acima, menos o primeiro.
        .children(blocks.into_iter().enumerate().map(|(at, block)| {
            match block {
                Block::Heading(text) => div()
                    .when(at > 0, |heading| heading.mt(px(12.0)))
                    .text_size(px(HEADING_SIZE))
                    .font_weight(FontWeight::BOLD)
                    .text_color(tidal.text_10)
                    .child(text)
                    .into_any_element(),
                Block::Paragraph(text) => body_text(text, tidal).into_any_element(),
                Block::Bullet(text) => h_flex()
                    .items_start()
                    .child(
                        div()
                            .w(px(BULLET_GUTTER))
                            .h(px(BODY_LINE))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(div().size(px(BULLET_DOT)).rounded_full().bg(tidal.text_20)),
                    )
                    .child(body_text(text, tidal))
                    .into_any_element(),
            }
        }))
        .into_any_element()
}

impl Shell {
    /// Abre ou fecha o What's New.
    pub(super) fn show_whats_new(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.whats_new_open != open {
            self.whats_new_open = open;
            cx.notify();
        }
    }

    /// O cartão: título, versão, as notas, a checagem e o "Close".
    pub(super) fn whats_new_card(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let tidal = cx.tidal().clone();
        let viewport = window.viewport_size();
        let width =
            (f32::from(viewport.width) - 2.0 * CARD_MARGIN).clamp(CARD_MIN_WIDTH, CARD_WIDTH);
        let height = (f32::from(viewport.height) * 0.6).max(140.0);
        let card = v_flex()
            .id("whats-new-card")
            .test_support()
            .occlude()
            .on_click(|_, _, cx| cx.stop_propagation())
            .w(px(width))
            .p(px(CARD_PADDING))
            .gap(px(16.0))
            .rounded(px(CARD_RADIUS))
            .border_1()
            .border_color(tidal.outline)
            .bg(tidal.overlay)
            .shadow(vec![BoxShadow {
                color: tidal.shadow,
                offset: point(px(0.0), px(10.0)),
                blur_radius: px(40.0),
                spread_radius: px(0.0),
                inset: false,
            }])
            .text_color(tidal.text_10)
            .child(
                h_flex()
                    .items_start()
                    .gap(px(14.0))
                    .child(
                        v_flex()
                            .flex_1()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(24.0))
                                    .font_weight(FontWeight::BOLD)
                                    .child(messages::WHATS_NEW.text()),
                            )
                            .child({
                                let version = messages::WHATS_NEW_VERSION
                                    .fill(&[("version", &updates::RUNNING)]);
                                div()
                                    .id("whats-new-version")
                                    .test_support()
                                    .aria_label(version.clone())
                                    .text_size(px(14.0))
                                    .text_color(tidal.text_20)
                                    .child(version)
                            }),
                    )
                    .child(
                        Button::new("whats-new-x")
                            .rounded(px(radius::PILL))
                            .ghost()
                            .tooltip(messages::CLOSE.text())
                            .icon(Icon::new(IconName::Close).with_size(px(18.0)))
                            .on_click(cx.listener(|this, _, _, cx| this.show_whats_new(false, cx))),
                    ),
            )
            .child(
                div()
                    .id("whats-new-scroll")
                    .max_h(px(height))
                    .overflow_y_scroll()
                    .child(notes(&tidal)),
            )
            .child(
                h_flex()
                    .items_end()
                    .justify_between()
                    .gap(px(16.0))
                    .children(updates::shared(cx).map(|updates| {
                        update_controls(
                            "whats-new-check-updates",
                            "whats-new-",
                            &updates,
                            &tidal,
                            cx,
                        )
                    }))
                    .child(
                        Button::new("whats-new-close")
                            .rounded(px(radius::PILL))
                            .primary()
                            .label(messages::CLOSE.text())
                            .on_click(cx.listener(|this, _, _, cx| this.show_whats_new(false, cx))),
                    ),
            );
        div()
            .id("whats-new-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(tidal.backdrop)
            .on_click(cx.listener(|this, _, _, cx| this.show_whats_new(false, cx)))
            .child(card)
            .into_any_element()
    }
}
