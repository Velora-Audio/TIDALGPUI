//! A seção Áudio dos Ajustes: a saída, o buffer, a liberação da placa e
//! o equalizador embutido (a rota do equalizador segue abrindo a página).

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::Button;
use gpui_kit::component::{Disableable, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, div, px,
};

use crate::messages;
use crate::router::Route;
use crate::settings::AUDIO_BUFFER_MS_RANGE;
use crate::shell::audio_output;
use crate::shell::with_text_style;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};

use super::SettingsView;
use super::common::{
    OUTPUT_LIST_WIDTH, VALUE_MIN_WIDTH, label, setting, setting_frame, setting_switch,
};

impl SettingsView {
    /// O bit-perfect: ligado, escolhe o primeiro dispositivo exclusivo (o
    /// seletor grava e reinicia o motor); desligado, volta ao
    /// compartilhado. Sem dispositivo exclusivo, nada a ligar.
    pub(super) fn set_bit_perfect(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let id = self.output.read(cx).first_exclusive_id();
        let id = if enabled {
            id
        } else {
            Some(crate::shell::audio_output::DEFAULT_ID.to_string())
        };
        if let Some(id) = id {
            self.output.update(cx, |menu, cx| menu.choose(&id, cx));
        }
    }

    /// A linha do bit-perfect: o estado atual e o interruptor (só liga
    /// com um dispositivo exclusivo na lista).
    pub(super) fn bit_perfect(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let bit_perfect = self.offline.settings.read(cx).bit_perfect;
        let available = self.output.read(cx).first_exclusive_id().is_some();
        let help = if available {
            Some(messages::BIT_PERFECT_HELP)
        } else {
            Some(messages::BIT_PERFECT_UNAVAILABLE)
        };
        setting(
            messages::BIT_PERFECT.text(),
            help,
            setting_frame(
                "settings-bit-perfect",
                setting_switch("settings-bit-perfect-track")
                    .accessibility_label(messages::BIT_PERFECT.text())
                    .checked(bit_perfect)
                    .disabled(!available && !bit_perfect)
                    .on_click(
                        cx.listener(move |this, on: &bool, _, cx| this.set_bit_perfect(*on, cx)),
                    ),
            ),
            tidal,
        )
    }

    /// O buffer da saída: grava e reinicia o motor com a fila preservada.
    pub(super) fn set_buffer(&mut self, ms: u32, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        let options = self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_audio_buffer_ms(ms, dirs.as_ref()) {
                log::warn!("não foi possível gravar o buffer: {error}");
            }
            cx.notify();
            settings.output_options()
        });
        self.player
            .update(cx, |player, cx| player.set_output_options(options, cx));
    }

    /// Soltar a placa exclusiva ao pausar: grava e reinicia o motor.
    pub(super) fn set_release(&mut self, release: bool, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        let options = self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_release_on_pause(release, dirs.as_ref()) {
                log::warn!("não foi possível gravar a liberação da placa: {error}");
            }
            cx.notify();
            settings.output_options()
        });
        self.player
            .update(cx, |player, cx| player.set_output_options(options, cx));
    }

    /// O buffer da saída: −/+ em passos de 10 ms, com o valor à vista.
    pub(super) fn buffer(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        const STEP_MS: u32 = 10;
        let ms = self.offline.settings.read(cx).audio_buffer_ms;
        setting(
            messages::BUFFER.text(),
            Some(messages::BUFFER_HELP),
            gpui_kit::component::h_flex()
                .gap(px(space::SCALE[2]))
                .child(
                    Button::new("settings-buffer-down")
                        .rounded(px(radius::PILL))
                        .label("-")
                        .accessibility_label(
                            messages::BUFFER_VALUE.fill(&[("ms", &ms.saturating_sub(STEP_MS))]),
                        )
                        .disabled(ms <= *AUDIO_BUFFER_MS_RANGE.start())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_buffer(ms.saturating_sub(STEP_MS), cx)
                        })),
                )
                .child(
                    div()
                        .id("settings-buffer-value")
                        .test_support()
                        .min_w(px(VALUE_MIN_WIDTH))
                        .child(
                            with_text_style(
                                div().child(messages::BUFFER_VALUE.fill(&[("ms", &ms)])),
                                typography::PARAGRAPH_20,
                            )
                            .text_color(tidal.text_10),
                        ),
                )
                .child(
                    Button::new("settings-buffer-up")
                        .rounded(px(radius::PILL))
                        .label("+")
                        .accessibility_label(
                            messages::BUFFER_VALUE.fill(&[("ms", &ms.saturating_add(STEP_MS))]),
                        )
                        .disabled(ms >= *AUDIO_BUFFER_MS_RANGE.end())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_buffer(ms.saturating_add(STEP_MS), cx)
                        })),
                ),
            tidal,
        )
    }

    pub(super) fn audio(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let router = self.router.clone();
        let release = self.offline.settings.read(cx).release_on_pause;
        v_flex()
            .w_full()
            .gap(px(space::SCALE[4]))
            .child(label(
                messages::OUTPUT_DEVICE.text(),
                Some(messages::OUTPUT_DEVICE_HELP),
                tidal,
            ))
            .child(
                audio_output::device_list(&self.output, "settings-output", cx)
                    .w(px(OUTPUT_LIST_WIDTH))
                    .max_w_full(),
            )
            .child(self.bit_perfect(tidal, cx))
            .child(self.buffer(tidal, cx))
            .child(setting(
                messages::RELEASE.text(),
                Some(messages::RELEASE_HELP),
                setting_frame(
                    "settings-release",
                    setting_switch("settings-release-track")
                        .accessibility_label(messages::RELEASE.text())
                        .checked(release)
                        .on_click(
                            cx.listener(move |this, on: &bool, _, cx| this.set_release(*on, cx)),
                        ),
                ),
                tidal,
            ))
            .child(setting(
                messages::EQUALIZER.text(),
                Some(messages::EQUALIZER_HELP),
                Button::new("settings-open-equalizer")
                    .rounded(px(radius::PILL))
                    .label(messages::EQUALIZER_OPEN.text())
                    .on_click(move |_, _, cx| {
                        router.update(cx, |router, cx| router.open(Route::Equalizer, cx))
                    }),
                tidal,
            ))
            .child(self.equalizer_embedded(tidal, cx))
            .into_any_element()
    }
}
