//! As seções de Reprodução dos Ajustes: a qualidade (com o adaptável),
//! o conteúdo (explícito, IA e bloqueados) e a reprodução neste
//! computador (o play report e o crossfade; o início com o sistema mora
//! na seção Janela).

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::radio::Radio;
use gpui_kit::component::{Disableable, h_flex, v_flex};
use gpui_kit::{
    AnyElement, AppContext, Context, InteractiveElement, IntoElement, ParentElement, Styled,
    Window, div, px,
};

use crate::blocks::ContentFilter;
use crate::messages;
use crate::router::Route;
use crate::settings::{CROSSFADE_STEP_SECS, MAX_CROSSFADE_SECS};
use crate::shell::with_text_style;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};
use tidalgpui_model::AudioQuality;

use super::SettingsView;
use super::common::{VALUE_MIN_WIDTH, label, note, setting, setting_frame, setting_switch};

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

    /// O scrobble do last.fm: grava e liga/desliga no reporter.
    pub(super) fn set_lastfm(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_lastfm_enabled(enabled, dirs.as_ref()) {
                log::warn!("não foi possível gravar o scrobble: {error}");
            }
            cx.notify();
        });
        self.player
            .update(cx, |player, cx| player.set_lastfm_enabled(enabled, cx));
    }

    /// A chave pública colada/digitada: grava e o player remonta a
    /// conta do reporter com ela.
    pub(super) fn apply_lastfm_key(&mut self, key: String, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_lastfm_key(key.clone(), dirs.as_ref()) {
                log::warn!("não foi possível gravar a chave do last.fm: {error}");
            }
            cx.notify();
        });
        self.player
            .update(cx, |player, cx| player.set_lastfm_key(key, cx));
    }

    /// Aplica a chave digitada no campo (Enter) — vazia limpa.
    fn apply_lastfm_key_field(&mut self, cx: &mut Context<Self>) {
        let Some((input, _)) = &self.lastfm_key_input else {
            return;
        };
        let key = input.read(cx).value().trim().to_string();
        self.apply_lastfm_key(key, cx);
    }

    /// Cola a chave da área de transferência no campo e aplica.
    fn paste_lastfm_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        let key = text.trim().to_string();
        if key.is_empty() {
            return;
        }
        if let Some((input, _)) = &self.lastfm_key_input {
            input.update(cx, |state, cx| state.set_value(&key, window, cx));
        }
        self.apply_lastfm_key(key, cx);
    }

    /// Limpa a chave do campo e das configurações.
    fn clear_lastfm_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((input, _)) = &self.lastfm_key_input {
            input.update(cx, |state, cx| state.set_value("", window, cx));
        }
        self.apply_lastfm_key(String::new(), cx);
    }

    /// O segredo digitado (Enter) ou colado vai ao cofre pelo player;
    /// o campo limpa em seguida (ele nunca fica à vista).
    fn save_lastfm_secret_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((input, _)) = &self.lastfm_secret_input else {
            return;
        };
        let secret = input.read(cx).value().trim().to_string();
        if secret.is_empty() {
            return;
        }
        input.update(cx, |state, cx| state.set_value("", window, cx));
        self.player
            .update(cx, |player, cx| player.save_lastfm_secret(secret, cx));
    }

    /// Cola o segredo da área de transferência direto no cofre.
    fn paste_lastfm_secret(&mut self, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        let secret = text.trim().to_string();
        if secret.is_empty() {
            return;
        }
        self.player
            .update(cx, |player, cx| player.save_lastfm_secret(secret, cx));
    }

    /// Apaga o segredo do cofre pelo player.
    fn clear_lastfm_secret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((input, _)) = &self.lastfm_secret_input {
            input.update(cx, |state, cx| state.set_value("", window, cx));
        }
        self.player
            .update(cx, |player, cx| player.clear_lastfm_secret(cx));
    }

    /// Conectar: sem chave aplicada ou sem segredo no cofre, o aviso
    /// diz o que falta; com os dois, o player pede o token e abre a
    /// página de autorização no navegador.
    fn connect_lastfm(&mut self, cx: &mut Context<Self>) {
        // O campo pode ter chave digitada ainda não aplicada (sem Enter).
        let typed = self
            .lastfm_key_input
            .as_ref()
            .map(|(input, _)| input.read(cx).value().trim().to_string());
        let applied = self.offline.settings.read(cx).lastfm_key.trim().to_string();
        let key = typed.filter(|key| !key.is_empty()).unwrap_or(applied);
        let secret_set = self.player.read(cx).lastfm_secret_set();
        if key.is_empty() || !secret_set {
            self.lastfm_need_key = true;
            if key != self.offline.settings.read(cx).lastfm_key.trim() {
                self.apply_lastfm_key(key, cx);
            }
            cx.notify();
            return;
        }
        self.lastfm_need_key = false;
        if key != self.offline.settings.read(cx).lastfm_key.trim() {
            self.apply_lastfm_key(key, cx);
        }
        self.player.update(cx, |player, cx| player.lastfm_login(cx));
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
    /// detalhe do formato, e o adaptável logo abaixo (o teto dele é a
    /// qualidade escolhida aqui).
    pub(super) fn quality(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let current = self.offline.settings.read(cx).tidal_quality;
        let adaptive = self.offline.settings.read(cx).adaptive_streaming;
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
                        .rounded(px(radius::PILL))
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
                        .rounded(px(radius::PILL))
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

    /// O conteúdo: o explícito, a IA e a entrada dos bloqueados.
    pub(super) fn content(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let content = ContentFilter::from_settings(self.offline.settings.read(cx));
        let router = self.router.clone();
        v_flex()
            .w_full()
            .gap(px(space::SCALE[4]))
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
            .child(setting(
                messages::BLOCKED.text(),
                Some(messages::BLOCKED_HELP),
                Button::new("settings-open-blocked")
                    .rounded(px(radius::PILL))
                    .label(messages::BLOCKED_OPEN.text())
                    .on_click(move |_, _, cx| {
                        router.update(cx, |router, cx| router.open(Route::Blocked, cx))
                    }),
                tidal,
            ))
            .into_any_element()
    }

    /// Cria os campos da chave e do segredo uma vez (o segredo nasce
    /// mascarado e vazio; o Enter guarda/aplica).
    fn ensure_lastfm_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.lastfm_key_input.is_none() {
            let key = self.offline.settings.read(cx).lastfm_key.clone();
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(messages::LASTFM_KEY.text())
                    .default_value(key)
            });
            let changed = cx.subscribe_in(&input, window, |this, _, event, _, cx| match event {
                InputEvent::PressEnter { .. } => this.apply_lastfm_key_field(cx),
                InputEvent::Change => cx.notify(),
                _ => {}
            });
            self.lastfm_key_input = Some((input, changed));
        }
        if self.lastfm_secret_input.is_none() {
            let input = cx
                .new(|cx| InputState::new(window, cx).placeholder(messages::LASTFM_SECRET.text()));
            input.update(cx, |state, cx| state.set_masked(true, window, cx));
            let changed =
                cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
                    InputEvent::PressEnter { .. } => this.save_lastfm_secret_field(window, cx),
                    InputEvent::Change => cx.notify(),
                    _ => {}
                });
            self.lastfm_secret_input = Some((input, changed));
        }
    }

    /// A seção Last.fm: o interruptor do scrobble, a chave pública, o
    /// segredo mascarado (só no cofre) e o Conectar/Desconectar da
    /// conta. O login abre a autorização no navegador (`open::that`
    /// no player) e sonda a sessão até ela chegar.
    pub(super) fn lastfm(
        &mut self,
        tidal: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.ensure_lastfm_inputs(window, cx);
        let enabled = self.offline.settings.read(cx).lastfm_enabled;
        let (user, secret_set, busy, error) = {
            let player = self.player.read(cx);
            (
                player.lastfm_user().map(str::to_string),
                player.lastfm_secret_set(),
                player.lastfm_busy(),
                player.lastfm_error().map(str::to_string),
            )
        };
        let key_input = self
            .lastfm_key_input
            .as_ref()
            .expect("campo da chave criado acima")
            .0
            .clone();
        let secret_input = self
            .lastfm_secret_input
            .as_ref()
            .expect("campo do segredo criado acima")
            .0
            .clone();
        let field_label = |text: &'static str, help: Option<messages::Message>| {
            v_flex()
                .gap(px(space::SCALE[0]))
                .child(
                    with_text_style(div().child(text), typography::PARAGRAPH_10)
                        .text_color(tidal.text_20),
                )
                .children(help.map(|help| note(help.text(), tidal)))
        };
        let status = match &user {
            Some(user) => messages::LASTFM_CONNECTED.fill(&[("user", user)]),
            None => messages::LASTFM.text().to_string(),
        };
        let action = if user.is_some() {
            Button::new("settings-lastfm-disconnect")
                .rounded(px(radius::PILL))
                .label(messages::LASTFM_DISCONNECT.text())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.player
                        .update(cx, |player, cx| player.lastfm_logout(cx));
                    cx.notify();
                }))
        } else {
            Button::new("settings-lastfm-connect")
                .rounded(px(radius::PILL))
                .primary()
                .label(messages::LASTFM_CONNECT.text())
                .disabled(busy)
                .accessibility_label(messages::LASTFM_CONNECT.text())
                .on_click(cx.listener(|this, _, _, cx| this.connect_lastfm(cx)))
        };
        let status_note = if self.lastfm_need_key {
            Some(messages::LASTFM_NEED_KEY.text().to_string())
        } else {
            error
        };
        v_flex()
            .w_full()
            .gap(px(space::SCALE[4]))
            .child(setting(
                messages::LASTFM_ENABLE.text(),
                Some(messages::LASTFM_ENABLE_HELP),
                setting_frame(
                    "settings-lastfm",
                    setting_switch("settings-lastfm-track")
                        .accessibility_label(messages::LASTFM_ENABLE.text())
                        .checked(enabled)
                        .on_click(
                            cx.listener(move |this, on: &bool, _, cx| this.set_lastfm(*on, cx)),
                        ),
                ),
                tidal,
            ))
            .child(label(messages::LASTFM_HELP.text(), None, tidal))
            .child(
                v_flex()
                    .w_full()
                    .gap(px(space::SCALE[1]))
                    .child(field_label(
                        messages::LASTFM_KEY.text(),
                        Some(messages::LASTFM_KEY_HELP),
                    ))
                    .child(
                        h_flex()
                            .w_full()
                            .gap(px(space::SCALE[2]))
                            .child(Input::new(&key_input).id("settings-lastfm-key").flex_1())
                            .child(
                                Button::new("settings-lastfm-paste-key")
                                    .rounded(px(radius::PILL))
                                    .label(messages::LASTFM_PASTE.text())
                                    .accessibility_label(messages::LASTFM_PASTE.text())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.paste_lastfm_key(window, cx)
                                    })),
                            )
                            .child(
                                Button::new("settings-lastfm-clear-key")
                                    .rounded(px(radius::PILL))
                                    .label(messages::LASTFM_CLEAR.text())
                                    .accessibility_label(messages::LASTFM_CLEAR.text())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.clear_lastfm_key(window, cx)
                                    })),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap(px(space::SCALE[1]))
                    .child(field_label(
                        messages::LASTFM_SECRET.text(),
                        Some(messages::LASTFM_SECRET_HELP),
                    ))
                    .child(
                        h_flex()
                            .w_full()
                            .gap(px(space::SCALE[2]))
                            .child(
                                Input::new(&secret_input)
                                    .id("settings-lastfm-secret")
                                    .mask_toggle()
                                    .flex_1(),
                            )
                            .child(
                                Button::new("settings-lastfm-paste-secret")
                                    .rounded(px(radius::PILL))
                                    .label(messages::LASTFM_PASTE.text())
                                    .accessibility_label(messages::LASTFM_PASTE.text())
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.paste_lastfm_secret(cx)),
                                    ),
                            )
                            .child(
                                Button::new("settings-lastfm-clear-secret")
                                    .rounded(px(radius::PILL))
                                    .label(messages::LASTFM_CLEAR.text())
                                    .accessibility_label(messages::LASTFM_CLEAR.text())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.clear_lastfm_secret(window, cx)
                                    })),
                            ),
                    )
                    .children(secret_set.then(|| note(messages::LASTFM_SECRET_SET.text(), tidal))),
            )
            .child(setting(status, None, action, tidal))
            .children(status_note.map(|text| note(text, tidal)))
            .into_any_element()
    }

    /// A reprodução neste computador: o normalizar, o autoplay, o
    /// gapless, o play report e o crossfade (o offline mora só nos
    /// Downloads; o adaptável, na qualidade acima).
    pub(super) fn playback(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let report = self.offline.settings.read(cx).report_plays;
        let normalize = self.offline.settings.read(cx).normalize_volume;
        let autoplay = self.offline.settings.read(cx).autoplay;
        let gapless = self.offline.settings.read(cx).gapless;
        v_flex()
            .w_full()
            .gap(px(space::SCALE[4]))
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
            .into_any_element()
    }
}
