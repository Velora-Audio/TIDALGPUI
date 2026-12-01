//! A página do equalizador: bandas, presets e curvas AutoEq por modelo,
//! persistidos por conta.
//!
//! O dono do DSP é o motor (`tidalgpui_engine::eq`): esta tela só lê o
//! ajuste da conta em [`Settings`] e o empurra com [`Player::apply_eq`].
//! A troca de conta reaplica o EQ dela pelo observador da sessão. Os
//! textos vêm de [`crate::messages`] (o catálogo i18n é a F7/T4).
//!
//! O conteúdo é reutilizado embutido na seção Áudio dos Ajustes:
//! os construtores moram em [`Refs`] e a página só os compõe.

#[cfg(test)]
mod tests;

use desktop_platform::paths::AppDirs;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::Button;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    Styled, Subscription, Window, div, px,
};
use tidalgpui_engine::eq::{
    AUTOEQ_MODELS, BAND_COUNT, BAND_FREQS, EqSettings, GAIN_STEP_DB, PRESETS,
};

use crate::messages::{self, Message};
use crate::player::Player;
use crate::session::{AuthState, Session};
use crate::settings::Settings;
use crate::shell::with_text_style;
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};

/// A largura máxima da coluna (a mesma dos Ajustes).
const COLUMN_WIDTH: f32 = 816.0;
/// O que o nome e a explicação de um ajuste pedem antes de o controle descer.
const LABEL_MIN_WIDTH: f32 = 240.0;
/// A largura mínima do valor em dB (os −/+ não dançam).
const VALUE_MIN_WIDTH: f32 = 72.0;

/// O nome de cada preset embutido, pelo slug.
fn preset_name(slug: &str) -> Message {
    match slug {
        "bass-boost" => messages::EQ_PRESET_BASS_BOOST,
        "treble-boost" => messages::EQ_PRESET_TREBLE_BOOST,
        "vocal" => messages::EQ_PRESET_VOCAL,
        "loudness" => messages::EQ_PRESET_LOUDNESS,
        _ => messages::EQ_PRESET_FLAT,
    }
}

/// A página do equalizador.
pub struct EqualizerView {
    player: Entity<Player>,
    session: Entity<Session>,
    settings: Entity<Settings>,
    dirs: Option<AppDirs>,
    /// A conta cujo EQ já foi empurrado ao motor (a troca reaplica).
    pushed: Option<String>,
    _subscriptions: [Subscription; 2],
}

impl EqualizerView {
    pub(crate) fn new(
        player: Entity<Player>,
        session: Entity<Session>,
        settings: Entity<Settings>,
        dirs: Option<AppDirs>,
        cx: &mut Context<Self>,
    ) -> Self {
        let pushed = account_of(&session, cx);
        let _subscriptions = [
            cx.observe(&session, |this, session, cx| {
                let account = account_of(&session, cx);
                if account != this.pushed {
                    this.pushed = account.clone();
                    this.push_account(account, cx);
                }
            }),
            cx.observe(&settings, |_, _, cx| cx.notify()),
        ];
        Self {
            player,
            session,
            settings,
            dirs,
            pushed,
            _subscriptions,
        }
    }

    /// Empurra ao motor o EQ da conta dada (`None` = sem conta: desliga).
    fn push_account(&self, account: Option<String>, cx: &mut Context<Self>) {
        let eq = self.settings.read(cx).eq_of(account.as_deref());
        self.player.update(cx, |player, cx| player.apply_eq(eq, cx));
    }

    /// Os handles partilhados para os callbacks dos controles.
    fn clone_refs(&self) -> Refs {
        Refs::new(
            self.player.clone(),
            self.settings.clone(),
            self.dirs.clone(),
        )
    }
}

/// Os handles que os controles capturam, partilhados com o embutido nos
/// Ajustes: o mesmo conteúdo, a mesma conta, o mesmo motor.
#[derive(Clone)]
pub(crate) struct Refs {
    player: Entity<Player>,
    settings: Entity<Settings>,
    dirs: Option<AppDirs>,
}

impl Refs {
    /// Os handles partilhados para os controles.
    pub(crate) fn new(
        player: Entity<Player>,
        settings: Entity<Settings>,
        dirs: Option<AppDirs>,
    ) -> Self {
        Self {
            player,
            settings,
            dirs,
        }
    }

    /// Lê o ajuste da conta, edita, grava e empurra ao motor.
    pub(crate) fn commit(&self, cx: &mut App, account: &str, edit: impl FnOnce(&mut EqSettings)) {
        let eq = self.settings.update(cx, |settings, _| {
            if let Err(error) = settings.edit_eq(account, self.dirs.as_ref(), edit) {
                log::warn!("não foi possível gravar o equalizador: {error}");
            }
            settings.eq_of(Some(account))
        });
        self.player.update(cx, |player, cx| player.apply_eq(eq, cx));
    }

    /// A seção das bandas: liga/desliga, preamp, as 5 bandas e o reset.
    pub(crate) fn bands(&self, eq: &EqSettings, account: &str, tidal: &Palette) -> AnyElement {
        let mut rows = Vec::with_capacity(2);
        rows.push(self.enable_row(eq, account, tidal));
        if !eq.is_active() {
            rows.push(note(messages::EQ_ENABLE_HELP.text(), tidal));
        }
        rows.push(self.bands_body(eq, account, tidal));
        v_flex()
            .w_full()
            .gap(px(space::SCALE[4]))
            .children(rows)
            .into_any_element()
    }

    /// O corpo das bandas sem o liga/desliga: preamp, as 5 bandas e o
    /// reset.
    pub(crate) fn bands_body(&self, eq: &EqSettings, account: &str, tidal: &Palette) -> AnyElement {
        let mut rows = Vec::with_capacity(BAND_COUNT + 2);
        rows.push(self.gain_row(
            "eq-preamp",
            messages::EQ_PREAMP.text().to_string(),
            eq.preamp_db(),
            account,
            None,
            tidal,
        ));
        for (ix, freq) in BAND_FREQS.iter().enumerate() {
            rows.push(self.gain_row(
                &format!("eq-band-{}", *freq as u32),
                band_name(ix),
                eq.band(ix),
                account,
                Some(ix),
                tidal,
            ));
        }
        let this = self.clone();
        let account = account.to_string();
        let enabled = eq.enabled();
        rows.push(
            Button::new("eq-reset")
                .rounded(px(radius::PILL))
                .label(messages::EQ_RESET.text())
                .on_click(move |_, _, cx| {
                    this.commit(cx, &account, |eq| {
                        *eq = EqSettings::new().with_enabled(enabled);
                    });
                })
                .into_any_element(),
        );
        v_flex()
            .w_full()
            .gap(px(space::SCALE[4]))
            .children(rows)
            .into_any_element()
    }

    /// O liga/desliga do EQ.
    pub(crate) fn enable_row(&self, eq: &EqSettings, account: &str, tidal: &Palette) -> AnyElement {
        let this = self.clone();
        let account = account.to_string();
        setting(
            messages::EQ_ENABLE.text(),
            None,
            Switch::new("eq-enable")
                .accessibility_label(messages::EQ_ENABLE.text())
                .checked(eq.enabled())
                .on_click(move |on, _, cx| {
                    this.commit(cx, &account, |eq| {
                        *eq = eq.clone().with_enabled(*on);
                    });
                }),
            tidal,
        )
    }

    /// Uma linha de ganho: o nome e o valor à esquerda, −/+ à direita. Sem
    /// `band` é o preamp. No teto (±12 dB) o botão correspondente mostra
    /// `disabled` (não é um no-op silencioso).
    pub(crate) fn gain_row(
        &self,
        id: &str,
        name: String,
        gain: f32,
        account: &str,
        band: Option<usize>,
        tidal: &Palette,
    ) -> AnyElement {
        use tidalgpui_engine::eq::MAX_GAIN_DB;

        let down_id = format!("{id}-down");
        let up_id = format!("{id}-up");
        let down_account = account.to_string();
        let up_account = account.to_string();
        let down_refs = self.clone();
        let up_refs = self.clone();
        h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(space::SCALE[4]))
            .child(div().flex_1().min_w(px(LABEL_MIN_WIDTH)).child(label(
                &name,
                Some(gain_text(gain)),
                tidal,
            )))
            .child(
                h_flex()
                    .gap(px(space::SCALE[2]))
                    .child(
                        Button::new(down_id)
                            .rounded(px(radius::PILL))
                            .label("-")
                            .accessibility_label(
                                messages::EQ_DECREASE_NAMED.fill(&[("name", &name)]),
                            )
                            .disabled(gain <= -MAX_GAIN_DB)
                            .on_click(move |_, _, cx| {
                                down_refs.commit(cx, &down_account, |eq| {
                                    *eq = match band {
                                        Some(ix) => {
                                            eq.clone().with_band(ix, eq.band(ix) - GAIN_STEP_DB)
                                        }
                                        None => {
                                            eq.clone().with_preamp(eq.preamp_db() - GAIN_STEP_DB)
                                        }
                                    };
                                });
                            }),
                    )
                    .child(
                        div()
                            .id(format!("{id}-value"))
                            .test_support()
                            .min_w(px(VALUE_MIN_WIDTH))
                            .child(
                                with_text_style(
                                    div().child(gain_text(gain)),
                                    typography::PARAGRAPH_20,
                                )
                                .text_color(tidal.text_10),
                            ),
                    )
                    .child(
                        Button::new(up_id)
                            .rounded(px(radius::PILL))
                            .label("+")
                            .accessibility_label(
                                messages::EQ_INCREASE_NAMED.fill(&[("name", &name)]),
                            )
                            .disabled(gain >= MAX_GAIN_DB)
                            .on_click(move |_, _, cx| {
                                up_refs.commit(cx, &up_account, |eq| {
                                    *eq = match band {
                                        Some(ix) => {
                                            eq.clone().with_band(ix, eq.band(ix) + GAIN_STEP_DB)
                                        }
                                        None => {
                                            eq.clone().with_preamp(eq.preamp_db() + GAIN_STEP_DB)
                                        }
                                    };
                                });
                            }),
                    ),
            )
            .into_any_element()
    }

    /// A seção dos presets, com o ativo nomeado embaixo.
    pub(crate) fn presets(&self, eq: &EqSettings, account: &str, tidal: &Palette) -> AnyElement {
        let current = PRESETS.iter().find(|preset| {
            eq.enabled() && eq.preamp_db() == preset.preamp_db && eq.gains() == preset.gains
        });
        let mut rows: Vec<AnyElement> = PRESETS
            .iter()
            .map(|preset| {
                let this = self.clone();
                let account = account.to_string();
                let preset = *preset;
                Button::new(format!("eq-preset-{}", preset.slug))
                    .rounded(px(radius::PILL))
                    .label(preset_name(preset.slug).text())
                    .on_click(move |_, _, cx| {
                        this.commit(cx, &account, |eq| {
                            *eq = EqSettings::from_preset(&preset);
                        });
                    })
                    .into_any_element()
            })
            .collect();
        rows.push(note(
            current.map_or(messages::EQ_CUSTOM.text().to_string(), |preset| {
                preset_name(preset.slug).text().to_string()
            }),
            tidal,
        ));
        v_flex()
            .w_full()
            .gap(px(space::SCALE[3]))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap(px(space::SCALE[2]))
                    .children(rows)
                    .into_any_element(),
            )
            .into_any_element()
    }

    /// A seção do AutoEq, com o modelo ativo nomeado embaixo.
    pub(crate) fn autoeq(&self, eq: &EqSettings, account: &str, tidal: &Palette) -> AnyElement {
        let current = AUTOEQ_MODELS.iter().find(|model| {
            eq.enabled() && eq.preamp_db() == model.preamp_db && eq.gains() == model.gains
        });
        let mut rows: Vec<AnyElement> = AUTOEQ_MODELS
            .iter()
            .map(|model| {
                let this = self.clone();
                let account = account.to_string();
                let model = *model;
                Button::new(format!("eq-autoeq-{}", model.slug))
                    .rounded(px(radius::PILL))
                    .label(model.name)
                    .on_click(move |_, _, cx| {
                        this.commit(cx, &account, |eq| {
                            *eq = EqSettings::from_autoeq(&model);
                        });
                    })
                    .into_any_element()
            })
            .collect();
        rows.push(note(
            current.map_or(messages::EQ_CUSTOM.text().to_string(), |model| {
                model.name.to_string()
            }),
            tidal,
        ));
        v_flex()
            .w_full()
            .gap(px(space::SCALE[3]))
            .children(rows)
            .into_any_element()
    }
}

/// A conta logada (a dona do EQ), quando há.
fn account_of(session: &Entity<Session>, cx: &App) -> Option<String> {
    match session.read(cx).state() {
        AuthState::SignedIn { user, .. } => Some(user.id.to_string()),
        _ => None,
    }
}

/// O nome da banda: "60 Hz" … "3.6 kHz", "14 kHz".
fn band_name(ix: usize) -> String {
    let freq = BAND_FREQS[ix];
    if freq >= 1000.0 {
        format!(
            "{} kHz",
            format!("{:.1}", freq / 1000.0).trim_end_matches(".0")
        )
    } else {
        format!("{} Hz", freq as u32)
    }
}

/// "+4.5 dB", "-1.0 dB", "0.0 dB".
fn gain_text(gain: f32) -> String {
    if gain == 0.0 {
        "0.0 dB".to_string()
    } else {
        format!("{gain:+.1} dB")
    }
}

/// O nome de um ajuste com a explicação embaixo.
fn label(name: &str, help: Option<String>, tidal: &Palette) -> AnyElement {
    v_flex()
        .min_w_0()
        .child(
            with_text_style(div().child(name.to_string()), typography::HEADING_10)
                .text_color(tidal.text_10),
        )
        .children(help.map(|help| note(help, tidal)))
        .into_any_element()
}

fn note(text: impl Into<gpui_kit::SharedString>, tidal: &Palette) -> AnyElement {
    with_text_style(div().child(text.into()), typography::PARAGRAPH_20)
        .text_color(tidal.text_20)
        .into_any_element()
}

/// Uma linha: o nome à esquerda e o controle à direita; sem largura, o
/// controle desce.
fn setting(
    name: impl Into<String>,
    help: Option<Message>,
    control: impl IntoElement,
    tidal: &Palette,
) -> AnyElement {
    h_flex()
        .w_full()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(space::SCALE[4]))
        .child(div().flex_1().min_w(px(LABEL_MIN_WIDTH)).child(label(
            &name.into(),
            help.map(|help| help.text().to_string()),
            tidal,
        )))
        .child(control)
        .into_any_element()
}

/// Uma seção: o título e o cartão com o conteúdo (reutilizada no
/// embutido dos Ajustes, com os mesmos ids).
pub(crate) fn section(slug: &str, title: Message, body: AnyElement, tidal: &Palette) -> AnyElement {
    v_flex()
        .id(format!("eq-section-{slug}"))
        .test_support()
        .w_full()
        .gap(px(space::SCALE[3]))
        .child(
            with_text_style(div().child(title.text()), typography::HEADING_20)
                .text_color(tidal.text_10),
        )
        .child(
            div()
                .w_full()
                .p(px(space::SCALE[4]))
                .rounded(px(radius::FLOATING_PANEL))
                .border_1()
                .border_color(tidal.divider_20)
                .child(body),
        )
        .into_any_element()
}

impl Render for EqualizerView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        let Some(account) = account_of(&self.session, cx) else {
            return v_flex()
                .w_full()
                .items_center()
                .child(note(messages::ACCOUNT_SIGNED_OUT.text(), &tidal));
        };
        let eq = self.settings.read(cx).eq_of(Some(&account));
        let refs = self.clone_refs();
        let body = [
            (
                "bands",
                messages::EQ_BANDS,
                refs.bands(&eq, &account, &tidal),
            ),
            (
                "presets",
                messages::EQ_PRESETS,
                refs.presets(&eq, &account, &tidal),
            ),
            (
                "autoeq",
                messages::EQ_AUTOEQ,
                v_flex()
                    .w_full()
                    .gap(px(space::SCALE[3]))
                    .child(note(messages::EQ_AUTOEQ_HELP.text(), &tidal))
                    .child(refs.autoeq(&eq, &account, &tidal))
                    .into_any_element(),
            ),
        ];
        v_flex().w_full().items_center().child(
            v_flex()
                .w_full()
                .max_w(px(COLUMN_WIDTH))
                .gap(px(space::SCALE[7]))
                .pt(px(space::SCALE[5]))
                .child(
                    with_text_style(
                        div().child(messages::EQUALIZER.text()),
                        typography::PAGE_TITLE,
                    )
                    .text_color(tidal.text_10),
                )
                .children(
                    body.into_iter().map(|(slug, title, section_body)| {
                        section(slug, title, section_body, &tidal)
                    }),
                ),
        )
    }
}
