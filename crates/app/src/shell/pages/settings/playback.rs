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
use crate::settings::{CROSSFADE_STEP_SECS, MAX_CROSSFADE_SECS};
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
    pub(super) fn set_crossfade(&mut self, secs: f32, cx: &mut Context<Self>) {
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

    /// Liga/desliga o streaming adaptável: grava e manda ao motor na hora.
    pub(super) fn set_adaptive(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_adaptive_streaming(enabled, dirs.as_ref()) {
                log::warn!("não foi possível gravar o adaptável: {error}");
            }
            cx.notify();
        });
        self.player
            .update(cx, |player, cx| player.set_adaptive_streaming(enabled, cx));
    }

    /// Liga/desliga o normalizar volume: grava e manda ao motor na hora.
    pub(super) fn set_normalize(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_normalize_volume(enabled, dirs.as_ref()) {
                log::warn!("não foi possível gravar o normalizar: {error}");
            }
            cx.notify();
        });
        self.player
            .update(cx, |player, cx| player.set_normalize_volume(enabled, cx));
    }

    /// Liga/desliga o autoplay: grava e vale na próxima exaustão da fila.
    pub(super) fn set_autoplay(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_autoplay(enabled, dirs.as_ref()) {
                log::warn!("não foi possível gravar o autoplay: {error}");
            }
            cx.notify();
        });
        self.player
            .update(cx, |player, cx| player.set_autoplay(enabled, cx));
    }

    /// Liga/desliga o gapless: grava e manda ao motor na hora.
    pub(super) fn set_gapless(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_gapless(enabled, dirs.as_ref()) {
                log::warn!("não foi possível gravar o gapless: {error}");
            }
            cx.notify();
        });
        self.player
            .update(cx, |player, cx| player.set_gapless(enabled, cx));
    }

    /// O texto de segundos do crossfade (`0.5 s`, `2 s`).
    fn crossfade_text(secs: f32) -> String {
        if secs == 0.0 {
            return messages::CROSSFADE_OFF.text().to_string();
        }
        let shown = if secs.fract() == 0.0 {
            format!("{}", secs as u32)
        } else {
            format!("{secs:.1}")
        };
        messages::CROSSFADE_VALUE.fill(&[("secs", &shown)])
    }

    /// A qualidade do streaming: um rádio por opção, cada um com o
    /// detalhe do formato.
    pub(super) fn quality(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let current = self.offline.settings.read(cx).tidal_quality;
        let options = [
            (
                "settings-quality-low",
                AudioQuality::Low,
                messages::QUALITY_LOW,
                messages::QUALITY_LOW_DETAIL,
            ),
            (
                "settings-quality-high",
                AudioQuality::High,
                messages::QUALITY_HIGH,
                messages::QUALITY_HIGH_DETAIL,
            ),
            (
                "settings-quality-lossless",
                AudioQuality::Lossless,
                messages::QUALITY_LOSSLESS,
                messages::QUALITY_LOSSLESS_DETAIL,
            ),
            (
                "settings-quality-max",
                AudioQuality::HiResLossless,
                messages::QUALITY_MAX,
                messages::QUALITY_MAX_DETAIL,
            ),
        ]
        .map(|(id, quality, name, detail)| {
            v_flex()
                .gap(px(2.0))
                .child(
                    Radio::new(id)
                        .label(name.text())
                        .checked(current == quality)
                        .on_click(cx.listener(move |this, _, _, cx| this.set_quality(quality, cx))),
                )
                .child(
                    div()
                        .pl(px(28.0))
                        .child(super::common::note(detail.text(), tidal)),
                )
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

    /// O crossfade: −/+ em passos de 0,5 s (0 desliga), com o valor à vista.
    pub(super) fn crossfade(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let secs = self.offline.settings.read(cx).crossfade_secs;
        let value = Self::crossfade_text(secs);
        let down_name = if secs <= CROSSFADE_STEP_SECS {
            messages::CROSSFADE_OFF.text().to_string()
        } else {
            Self::crossfade_text(secs - CROSSFADE_STEP_SECS)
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
                        .disabled(secs <= 0.0)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_crossfade(secs - CROSSFADE_STEP_SECS, cx)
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
                        .accessibility_label(Self::crossfade_text(MAX_CROSSFADE_SECS))
                        .disabled(secs >= MAX_CROSSFADE_SECS)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_crossfade(secs + CROSSFADE_STEP_SECS, cx)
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
        let adaptive = self.offline.settings.read(cx).adaptive_streaming;
        let normalize = self.offline.settings.read(cx).normalize_volume;
        let autoplay = self.offline.settings.read(cx).autoplay;
        let gapless = self.offline.settings.read(cx).gapless;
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
                messages::ADAPTIVE_STREAMING.text(),
                Some(messages::ADAPTIVE_STREAMING_HELP),
                setting_frame(
                    "settings-adaptive",
                    setting_switch("settings-adaptive-track")
                        .accessibility_label(messages::ADAPTIVE_STREAMING.text())
                        .checked(adaptive)
                        .on_click(
                            cx.listener(move |this, on: &bool, _, cx| this.set_adaptive(*on, cx)),
                        ),
                ),
                tidal,
            ))
            .child(setting(
                messages::NORMALIZE_VOLUME.text(),
                Some(messages::NORMALIZE_VOLUME_HELP),
                setting_frame(
                    "settings-normalize",
                    setting_switch("settings-normalize-track")
                        .accessibility_label(messages::NORMALIZE_VOLUME.text())
                        .checked(normalize)
                        .on_click(
                            cx.listener(move |this, on: &bool, _, cx| this.set_normalize(*on, cx)),
                        ),
                ),
                tidal,
            ))
            .child(setting(
                messages::AUTOPLAY.text(),
                Some(messages::AUTOPLAY_HELP),
                setting_frame(
                    "settings-autoplay",
                    setting_switch("settings-autoplay-track")
                        .accessibility_label(messages::AUTOPLAY.text())
                        .checked(autoplay)
                        .on_click(
                            cx.listener(move |this, on: &bool, _, cx| this.set_autoplay(*on, cx)),
                        ),
                ),
                tidal,
            ))
            .child(setting(
                messages::GAPLESS.text(),
                Some(messages::GAPLESS_HELP),
                setting_frame(
                    "settings-gapless",
                    setting_switch("settings-gapless-track")
                        .accessibility_label(messages::GAPLESS.text())
                        .checked(gapless)
                        .on_click(
                            cx.listener(move |this, on: &bool, _, cx| this.set_gapless(*on, cx)),
                        ),
                ),
                tidal,
            ))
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
