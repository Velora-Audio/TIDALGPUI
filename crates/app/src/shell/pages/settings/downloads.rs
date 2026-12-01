//! A seção Downloads dos Ajustes: o modo offline, a qualidade, a rede
//! limitada, os simultâneos e o remover tudo (com confirmação).

use std::rc::Rc;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::Button;
use gpui_kit::component::radio::Radio;
use gpui_kit::component::{Disableable, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement, IntoElement, ParentElement, Styled, Window, div,
    px,
};
use tidalgpui_model::AudioQuality;

use crate::messages;
use crate::shell::dialogs::{self, Confirm, Request};
use crate::shell::with_text_style;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};

use super::SettingsView;
use super::common::{VALUE_MIN_WIDTH, label, setting, setting_frame, setting_switch};

impl SettingsView {
    /// A qualidade dos downloads: grava (`None` = a mesma do streaming); o
    /// motor resolve cada faixa nova já nela.
    pub(super) fn set_download_quality(
        &mut self,
        quality: Option<AudioQuality>,
        cx: &mut Context<Self>,
    ) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_download_quality(quality, dirs.as_ref()) {
                log::warn!("não foi possível gravar a qualidade dos downloads: {error}");
            }
            cx.notify();
        });
    }

    /// Quantos baixam ao mesmo tempo (1 a 6, segurado na faixa) e grava.
    pub(super) fn set_download_concurrency(&mut self, count: u32, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_download_concurrency(count, dirs.as_ref()) {
                log::warn!("não foi possível gravar os simultâneos: {error}");
            }
            cx.notify();
        });
    }

    /// Baixar em conexão limitada e grava (o motor segura o fundo: a
    /// sincronização não pede faixa nova, só o pedido manual parte).
    pub(super) fn set_download_metered(&mut self, metered: bool, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_download_metered(metered, dirs.as_ref()) {
                log::warn!("não foi possível gravar a rede limitada: {error}");
            }
            cx.notify();
        });
    }

    /// O remover tudo com a confirmação do aviso (só com o motor instalado;
    /// sem ele, o botão não faz nada).
    fn ask_remove_all_downloads(window: &mut Window, cx: &mut App) {
        let Some(downloads) = crate::downloads::shared(cx) else {
            return;
        };
        let confirm = Confirm {
            title: messages::REMOVE_ALL_TITLE.text(),
            body: messages::REMOVE_ALL_BODY.text(),
            action: messages::REMOVE_ALL.text(),
            run: Rc::new(move |cx| downloads.update(cx, |downloads, cx| downloads.remove_all(cx))),
        };
        dialogs::show(Request::Confirm(confirm), window, cx);
    }

    /// A qualidade dos downloads: a mesma do streaming ou uma fixa, cada
    /// uma com o detalhe do formato.
    fn download_quality(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let current = self.offline.settings.read(cx).download_quality;
        let options = [
            (
                "settings-download-quality-same",
                None,
                messages::DOWNLOAD_QUALITY_SAME.text().to_string(),
                None,
            ),
            (
                "settings-download-quality-low",
                Some(AudioQuality::Low),
                messages::QUALITY_LOW.text().to_string(),
                Some(messages::QUALITY_LOW_DETAIL),
            ),
            (
                "settings-download-quality-high",
                Some(AudioQuality::High),
                messages::QUALITY_HIGH.text().to_string(),
                Some(messages::QUALITY_HIGH_DETAIL),
            ),
            (
                "settings-download-quality-lossless",
                Some(AudioQuality::Lossless),
                messages::QUALITY_LOSSLESS.text().to_string(),
                Some(messages::QUALITY_LOSSLESS_DETAIL),
            ),
            (
                "settings-download-quality-max",
                Some(AudioQuality::HiResLossless),
                messages::QUALITY_MAX.text().to_string(),
                Some(messages::QUALITY_MAX_DETAIL),
            ),
        ]
        .map(|(id, quality, name, detail): (&str, _, String, _)| {
            let row = v_flex().gap(px(2.0)).child(
                Radio::new(id)
                    .label(name)
                    .checked(current == quality)
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.set_download_quality(quality, cx)),
                    ),
            );
            if let Some(detail) = detail {
                row.child(
                    div()
                        .pl(px(28.0))
                        .child(super::common::note(detail.text(), tidal)),
                )
            } else {
                row
            }
            .into_any_element()
        });
        v_flex()
            .w_full()
            .items_start()
            .gap(px(space::SCALE[3]))
            .child(label(
                messages::DOWNLOAD_QUALITY.text(),
                Some(messages::DOWNLOAD_QUALITY_HELP),
                tidal,
            ))
            .children(options)
            .into_any_element()
    }

    /// Quantos baixam ao mesmo tempo: −/+ de 1 em 1 (1 a 6).
    fn download_concurrency(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let count = self
            .offline
            .settings
            .read(cx)
            .download_concurrency
            .clamp(1, 6);
        setting(
            messages::DOWNLOADS_AT_ONCE.text(),
            Some(messages::DOWNLOADS_AT_ONCE_HELP),
            h_flex()
                .gap(px(space::SCALE[2]))
                .child(
                    Button::new("settings-downloads-concurrency-down")
                        .rounded(px(radius::PILL))
                        .label("-")
                        .accessibility_label(format!("{}", count.saturating_sub(1).max(1)))
                        .disabled(count <= 1)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_download_concurrency(count - 1, cx)
                        })),
                )
                .child(
                    div()
                        .id("settings-downloads-concurrency-value")
                        .test_support()
                        .min_w(px(VALUE_MIN_WIDTH))
                        .child(
                            with_text_style(
                                div().child(format!("{count}")),
                                typography::PARAGRAPH_20,
                            )
                            .text_color(tidal.text_10),
                        ),
                )
                .child(
                    Button::new("settings-downloads-concurrency-up")
                        .rounded(px(radius::PILL))
                        .label("+")
                        .accessibility_label(format!("{}", (count + 1).min(6)))
                        .disabled(count >= 6)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_download_concurrency(count + 1, cx)
                        })),
                ),
            tidal,
        )
    }

    pub(super) fn downloads(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let offline = self.offline.clone();
        let metered = self.offline.settings.read(cx).download_metered;
        v_flex()
            .w_full()
            .gap(px(space::SCALE[4]))
            .child(setting(
                messages::OFFLINE_MODE.text(),
                Some(messages::OFFLINE_MODE_HELP),
                setting_frame(
                    "settings-downloads-offline",
                    setting_switch("settings-downloads-offline-track")
                        .accessibility_label(messages::OFFLINE_MODE.text())
                        .checked(offline.manual(cx))
                        .on_click(move |on: &bool, _, cx| offline.set(*on, cx)),
                ),
                tidal,
            ))
            .child(self.download_quality(tidal, cx))
            .child(setting(
                messages::DOWNLOAD_METERED.text(),
                Some(messages::DOWNLOAD_METERED_HELP),
                setting_frame(
                    "settings-download-metered",
                    setting_switch("settings-download-metered-track")
                        .accessibility_label(messages::DOWNLOAD_METERED.text())
                        .checked(metered)
                        .on_click(cx.listener(move |this, on: &bool, _, cx| {
                            this.set_download_metered(*on, cx)
                        })),
                ),
                tidal,
            ))
            .child(self.download_concurrency(tidal, cx))
            .child(setting(
                messages::REMOVE_ALL_DOWNLOADS.text(),
                Some(messages::REMOVE_ALL_BODY),
                Button::new("settings-downloads-remove-all")
                    .rounded(px(radius::PILL))
                    .label(messages::REMOVE_ALL.text())
                    .on_click(move |_, window, cx| Self::ask_remove_all_downloads(window, cx)),
                tidal,
            ))
            .into_any_element()
    }
}
