//! A seção Conta dos Ajustes: quem entrou (o avatar, o nome e o plano), o
//! estado da conexão (com Reconectar) e a saída.
//!
//! O plano vem da assinatura do TIDAL, lida fora da thread da UI quando a
//! seção abre; sem rede ou sem resposta, a linha fica vazia.

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::Button;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    StatefulInteractiveElement, Styled, StyledImage, div, img, px,
};
use tidalgpui_model as model;

use crate::messages;
use crate::session::AuthState;
use crate::shell::with_text_style;
use crate::theme::palette::Palette;
use crate::theme::tokens::typography::TextStyle;
use crate::theme::tokens::{radius, space};

use super::SettingsView;
use super::common::{note, setting};

/// O nome na Conta: 16/24 semibold.
const NAME: TextStyle = TextStyle {
    size: 16.0,
    line_height: 24.0,
    weight: 600,
    uppercase: false,
    letter_spacing: 0.0,
};
/// O plano na Conta: 13/20.
const PLAN: TextStyle = TextStyle {
    size: 13.0,
    line_height: 20.0,
    weight: 500,
    uppercase: false,
    letter_spacing: 0.0,
};

impl SettingsView {
    /// Tenta sair do offline: desliga o modo manual (que sonda a rede
    /// antes de voltar) e sonda de novo o automático.
    fn reconnect(&self, cx: &mut Context<Self>) {
        let session = self.offline.session.clone();
        session.update(cx, |session, cx| {
            session.set_offline_mode(false, cx);
            session.reconnect(cx);
        });
    }

    /// O plano (`subscription` do backend).
    fn plan_text(kind: &str) -> String {
        match kind {
            "HIFI" => messages::ACCOUNT_PLAN_HIFI.text().to_string(),
            "HIFI_PLUS" => messages::ACCOUNT_PLAN_HIFI_PLUS.text().to_string(),
            "PREMIUM" => messages::ACCOUNT_PLAN_PREMIUM.text().to_string(),
            "FREE" => messages::ACCOUNT_PLAN_FREE.text().to_string(),
            plan => messages::ACCOUNT_PLAN_OTHER.fill(&[("plan", &plan)]),
        }
    }

    /// Lê a assinatura fora da thread da UI; a resposta atrasada de outra
    /// conta é descartada.
    fn fetch_plan(&mut self, user_id: u64, cx: &mut Context<Self>) {
        let api = self.offline.session.read(cx).api();
        let Some(api) = api else {
            return;
        };
        self.plan = Some((user_id, None));
        let read = crate::runtime::spawn(async move { api.subscription().await.ok() });
        self.plan_task = Some(cx.spawn(async move |this, cx| {
            let kind = read
                .await
                .ok()
                .flatten()
                .map(|subscription| subscription.kind);
            let _ = this.update(cx, |this, cx| {
                this.plan_task = None;
                if this.plan.as_ref().is_some_and(|(id, _)| *id == user_id) {
                    this.plan = Some((user_id, kind));
                    cx.notify();
                }
            });
        }));
    }

    /// O avatar 56: a foto do usuário ou a inicial do nome.
    fn avatar(picture: Option<model::Image>, name: &str, tidal: &Palette) -> AnyElement {
        match picture {
            Some(picture) => img(picture.url(80, 80))
                .w(px(56.0))
                .h(px(56.0))
                .rounded_full()
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            None => div()
                .w(px(56.0))
                .h(px(56.0))
                .flex_shrink_0()
                .rounded_full()
                .bg(tidal.image_placeholder)
                .flex()
                .items_center()
                .justify_center()
                .child(with_text_style(div().child(initial(name)), NAME).text_color(tidal.text_10))
                .into_any_element(),
        }
    }

    pub(super) fn account(&mut self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let session = self.offline.session.clone();
        let signed_in = match session.read(cx).state() {
            AuthState::SignedIn { user, offline } => {
                Some((user.id.0, user.name.clone(), user.picture.clone(), *offline))
            }
            _ => None,
        };
        let Some((user_id, name, picture, offline)) = signed_in else {
            return note(messages::ACCOUNT_SIGNED_OUT.text(), tidal);
        };
        // O plano é lido uma vez por conta, fora da thread da UI.
        if self.plan.as_ref().is_none_or(|(id, _)| *id != user_id) && self.plan_task.is_none() {
            self.fetch_plan(user_id, cx);
        }
        let plan = self
            .plan
            .clone()
            .and_then(|(_, kind)| kind)
            .map(|kind| Self::plan_text(&kind))
            .unwrap_or_default();
        let status = if offline {
            messages::STATUS_OFFLINE.text()
        } else {
            messages::STATUS_ONLINE.text()
        };
        let plan_row = div().id("settings-account-plan").test_support();
        let plan_row = if plan.is_empty() {
            plan_row
        } else {
            plan_row.aria_label(plan.clone())
        };
        let plan_row =
            plan_row.child(with_text_style(div().child(plan), PLAN).text_color(tidal.text_30));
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
                            .id("settings-account-avatar")
                            .test_support()
                            .child(Self::avatar(picture, &name, tidal)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .id("settings-account-name")
                                    .test_support()
                                    .aria_label(name.clone())
                                    .child(
                                        with_text_style(div().child(name), NAME)
                                            .text_color(tidal.text_10),
                                    ),
                            )
                            .child(plan_row),
                    )
                    .child(
                        Button::new("settings-log-out")
                            .rounded(px(radius::PILL))
                            .label(messages::LOG_OUT.text())
                            .on_click(move |_, _, cx| {
                                session.update(cx, |session, cx| session.sign_out(cx))
                            }),
                    ),
            )
            .child(setting(
                status,
                None,
                Button::new("settings-reconnect")
                    .rounded(px(radius::PILL))
                    .label(messages::RECONNECT.text())
                    .on_click(cx.listener(|this, _, _, cx| this.reconnect(cx))),
                tidal,
            ))
            .into_any_element()
    }
}

/// A inicial do nome do usuário (maiúscula), ou vazio se o nome é vazio.
fn initial(name: &str) -> String {
    name.chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_default()
}
