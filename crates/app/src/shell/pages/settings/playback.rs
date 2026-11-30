//! A seção Reprodução dos Ajustes: o modo offline, o conteúdo, a
//! qualidade, o play report, o crossfade, o autostart e o bloqueado.

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::Button;
use gpui_kit::component::radio::Radio;
use gpui_kit::component::{Disableable, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, div, px,
};

use crate::blocks::ContentFilter;
use crate::messages;
use crate::router::Route;
use crate::settings::MAX_CROSSFADE_SECS;
use crate::shell::with_text_style;
use crate::theme::palette::Palette;
use crate::theme::tokens::{space, typography};
use tidalgpui_model::AudioQuality;

use super::SettingsView;
use super::common::{VALUE_MIN_WIDTH, label, setting, setting_frame, setting_switch};

impl SettingsView {
    /// Grava os filtros de conteúdo; a shell os leva ao player.
    pub(super) fn set_content(&mut self, content: ContentFilter, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) =
                settings.set_content_filter(content.explicit, content.ai, dirs.as_ref())
            {
                log::warn!("não foi possível gravar o filtro de conteúdo: {error}");
            }
            cx.notify();
        });
    }

    /// A qualidade do streaming: grava e o player resolve a próxima faixa
    /// já nela.
    pub(super) fn set_quality(&mut self, quality: AudioQuality, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_tidal_quality(quality, dirs.as_ref()) {
                log::warn!("não foi possível gravar a qualidade: {error}");
            }
            cx.notify();
        });
        self.player
            .update(cx, |player, cx| player.set_quality(quality, cx));
    }

    /// O play report: grava e liga/desliga o envio no reporter.
    pub(super) fn set_report(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_report_plays(enabled, dirs.as_ref()) {
                log::warn!("não foi possível gravar o play report: {error}");
            }
            cx.notify();
        });
        self.player
            .update(cx, |player, cx| player.set_report_plays(enabled, cx));
    }

    /// O crossfade em segundos: grava e manda ao motor na hora.
    pub(super) fn set_crossfade(&mut self, secs: u32, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_crossfade_secs(secs, dirs.as_ref()) {
                log::warn!("não foi possível gravar o crossfade: {error}");
            }
            cx.notify();
        });
        self.player
            .update(cx, |player, cx| player.set_crossfade_secs(secs, cx));
    }

    /// O início com o sistema: grava e aplica na entrada XDG.
    pub(super) fn set_autostart(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_autostart(enabled, dirs.as_ref()) {
                log::warn!("não foi possível gravar o autostart: {error}");
            }
            cx.notify();
        });
        // Nos testes a sincronização é pulada: ela escreveria a entrada
        // real de autostart da máquina (a persistência é o que se testa).
        #[cfg(not(test))]
        #[cfg(target_os = "linux")]
        if let Err(error) = desktop_platform::autostart::sync(enabled, true, "") {
            log::warn!("não foi possível aplicar o autostart: {error}");
        }
    }

    /// A qualidade do streaming: um rádio por opção.
    pub(super) fn quality(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let current = self.offline.settings.read(cx).tidal_quality;
        let options = [
            (
                "settings-quality-low",
                AudioQuality::Low,
                messages::QUALITY_LOW,
            ),
            (
                "settings-quality-high",
                AudioQuality::High,
                messages::QUALITY_HIGH,
            ),
            (
                "settings-quality-lossless",
                AudioQuality::Lossless,
                messages::QUALITY_LOSSLESS,
            ),
            (
                "settings-quality-max",
                AudioQuality::HiResLossless,
                messages::QUALITY_MAX,
            ),
        ]
        .map(|(id, quality, name)| {
            Radio::new(id)
                .label(name.text())
                .checked(current == quality)
                .on_click(cx.listener(move |this, _, _, cx| this.set_quality(quality, cx)))
        });
        v_flex()
            .w_full()
            .items_start()
            .gap(px(space::SCALE[3]))
            .child(label(
                messages::QUALITY.text(),
                Some(messages::QUALITY_HELP),
                tidal,
            ))
            .children(options)
            .into_any_element()
    }

    /// O crossfade: −/+ em passos de 1 s (0 desliga), com o valor à vista.
    pub(super) fn crossfade(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let secs = self.offline.settings.read(cx).crossfade_secs;
        let value = if secs == 0 {
            messages::CROSSFADE_OFF.text().to_string()
        } else {
            messages::CROSSFADE_VALUE.fill(&[("secs", &secs)])
        };
        let down_name = if secs <= 1 {
            messages::CROSSFADE_OFF.text().to_string()
        } else {
            messages::CROSSFADE_VALUE.fill(&[("secs", &secs.saturating_sub(1))])
        };
        setting(
            messages::CROSSFADE.text(),
            Some(messages::CROSSFADE_HELP),
            h_flex()
                .gap(px(space::SCALE[2]))
                .child(
                    Button::new("settings-crossfade-down")
                        .label("-")
                        .accessibility_label(down_name)
                        .disabled(secs == 0)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_crossfade(secs.saturating_sub(1), cx)
                        })),
                )
                .child(
                    div()
                        .id("settings-crossfade-value")
                        .test_support()
                        .min_w(px(VALUE_MIN_WIDTH))
                        .child(
                            with_text_style(div().child(value), typography::PARAGRAPH_20)
                                .text_color(tidal.text_10),
                        ),
                )
                .child(
                    Button::new("settings-crossfade-up")
                        .label("+")
                        .accessibility_label(
                            messages::CROSSFADE_VALUE.fill(&[("secs", &MAX_CROSSFADE_SECS)]),
                        )
                        .disabled(secs >= MAX_CROSSFADE_SECS)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_crossfade(secs.saturating_add(1), cx)
                        })),
                ),
            tidal,
        )
    }

    pub(super) fn playback(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let switch = self.offline.clone();
        let content = ContentFilter::from_settings(self.offline.settings.read(cx));
        let report = self.offline.settings.read(cx).report_plays;
        let autostart = self.offline.settings.read(cx).autostart;
        let router = self.router.clone();
        v_flex()
            .w_full()
            .gap(px(space::SCALE[4]))
            .child(setting(
                messages::OFFLINE_MODE.text(),
                Some(messages::OFFLINE_MODE_HELP),
                setting_frame(
                    "settings-offline",
                    setting_switch("settings-offline-track")
                        .accessibility_label(messages::OFFLINE_MODE.text())
                        .checked(self.offline.manual(cx))
                        .on_click(move |on, _, cx| switch.set(*on, cx)),
                ),
                tidal,
            ))
            .child(setting(
                messages::ALLOW_EXPLICIT.text(),
                Some(messages::ALLOW_EXPLICIT_HELP),
                setting_frame(
                    "settings-explicit",
                    setting_switch("settings-explicit-track")
                        .accessibility_label(messages::ALLOW_EXPLICIT.text())
                        .checked(content.explicit)
                        .on_click(cx.listener(move |this, on: &bool, _, cx| {
                            this.set_content(
                                ContentFilter {
                                    explicit: *on,
                                    ..content
                                },
                                cx,
                            )
                        })),
                ),
                tidal,
            ))
            .child(setting(
                messages::ALLOW_AI.text(),
                Some(messages::ALLOW_AI_HELP),
                setting_frame(
                    "settings-ai",
                    setting_switch("settings-ai-track")
                        .accessibility_label(messages::ALLOW_AI.text())
                        .checked(content.ai)
                        .on_click(cx.listener(move |this, on: &bool, _, cx| {
                            this.set_content(ContentFilter { ai: *on, ..content }, cx)
                        })),
                ),
                tidal,
            ))
            .child(self.quality(tidal, cx))
            .child(setting(
                messages::REPORT_PLAYS.text(),
                Some(messages::REPORT_PLAYS_HELP),
                setting_frame(
                    "settings-report",
                    setting_switch("settings-report-track")
                        .accessibility_label(messages::REPORT_PLAYS.text())
                        .checked(report)
                        .on_click(
                            cx.listener(move |this, on: &bool, _, cx| this.set_report(*on, cx)),
                        ),
                ),
                tidal,
            ))
            .child(self.crossfade(tidal, cx))
            .child(setting(
                messages::AUTOSTART.text(),
                Some(messages::AUTOSTART_HELP),
                setting_frame(
                    "settings-autostart",
                    setting_switch("settings-autostart-track")
                        .accessibility_label(messages::AUTOSTART.text())
                        .checked(autostart)
                        .on_click(
                            cx.listener(move |this, on: &bool, _, cx| this.set_autostart(*on, cx)),
                        ),
                ),
                tidal,
            ))
            .child(setting(
                messages::BLOCKED.text(),
                Some(messages::BLOCKED_HELP),
                Button::new("settings-open-blocked")
                    .label(messages::BLOCKED_OPEN.text())
                    .on_click(move |_, _, cx| {
                        router.update(cx, |router, cx| router.open(Route::Blocked, cx))
                    }),
                tidal,
            ))
            .into_any_element()
    }
}
