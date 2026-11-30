//! A seção Conta dos Ajustes: quem entrou, o estado da conexão (com
//! Reconectar) e a saída.

use gpui_kit::component::button::Button;
use gpui_kit::component::v_flex;
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement, Styled, px};

use crate::messages;
use crate::session::AuthState;
use crate::theme::palette::Palette;
use crate::theme::tokens::space;

use super::SettingsView;
use super::common::{note, setting};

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

    pub(super) fn account(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let session = self.offline.session.clone();
        let signed_in = match session.read(cx).state() {
            AuthState::SignedIn { user, offline } => Some((user.name.clone(), *offline)),
            _ => None,
        };
        let Some((name, offline)) = signed_in else {
            return note(messages::ACCOUNT_SIGNED_OUT.text(), tidal);
        };
        let status = if offline {
            messages::STATUS_OFFLINE.text()
        } else {
            messages::STATUS_ONLINE.text()
        };
        let name_row = setting(
            name,
            None,
            Button::new("settings-log-out")
                .label(messages::LOG_OUT.text())
                .on_click(move |_, _, cx| session.update(cx, |session, cx| session.sign_out(cx))),
            tidal,
        );
        v_flex()
            .w_full()
            .gap(px(space::SCALE[4]))
            .child(setting(
                status,
                None,
                Button::new("settings-reconnect")
                    .label(messages::RECONNECT.text())
                    .on_click(cx.listener(|this, _, _, cx| this.reconnect(cx))),
                tidal,
            ))
            .child(name_row)
            .into_any_element()
    }
}
