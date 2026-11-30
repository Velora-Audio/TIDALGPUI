//! A seção Conta dos Ajustes: o nome de quem entrou e a saída.

use gpui_kit::component::button::Button;
use gpui_kit::{AnyElement, Context};

use crate::messages;
use crate::session::AuthState;
use crate::theme::palette::Palette;

use super::SettingsView;
use super::common::{note, setting};

impl SettingsView {
    pub(super) fn account(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let session = self.offline.session.clone();
        let name = match session.read(cx).state() {
            AuthState::SignedIn { user, .. } => Some(user.name.clone()),
            _ => None,
        };
        let Some(name) = name else {
            return note(messages::ACCOUNT_SIGNED_OUT.text(), tidal);
        };
        setting(
            name,
            None,
            Button::new("settings-log-out")
                .label(messages::LOG_OUT.text())
                .on_click(move |_, _, cx| session.update(cx, |session, cx| session.sign_out(cx))),
            tidal,
        )
    }
}
