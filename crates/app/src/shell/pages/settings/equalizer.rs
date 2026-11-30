//! O equalizador embutido na seção Áudio dos Ajustes (T40): o interruptor
//! e o conteúdo da página do equalizador, com os mesmos ids e o mesmo
//! commit; a rota do equalizador segue abrindo a página própria.

use gpui_kit::component::v_flex;
use gpui_kit::{AnyElement, App, Context, IntoElement, ParentElement, Styled, px};

use crate::messages;
use crate::session::AuthState;
use crate::shell::pages::equalizer as eq_page;
use crate::theme::palette::Palette;
use crate::theme::tokens::space;

use super::SettingsView;
use super::common::note;

impl SettingsView {
    /// A conta dona do EQ, quando há.
    fn eq_account(&self, cx: &App) -> Option<String> {
        match self.offline.session.read(cx).state() {
            AuthState::SignedIn { user, .. } => Some(user.id.to_string()),
            _ => None,
        }
    }

    /// O conteúdo da página embutido na seção Áudio: as bandas (com o
    /// interruptor), os presets e o AutoEq. Sem conta, o aviso de saída.
    pub(super) fn equalizer_embedded(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let Some(account) = self.eq_account(cx) else {
            return note(messages::ACCOUNT_SIGNED_OUT.text(), tidal);
        };
        let eq = self.offline.settings.read(cx).eq_of(Some(&account));
        let refs = eq_page::Refs::new(
            self.player.clone(),
            self.offline.settings.clone(),
            self.dirs.clone(),
        );
        v_flex()
            .w_full()
            .gap(px(space::SCALE[4]))
            .child(eq_page::section(
                "bands",
                messages::EQ_BANDS,
                refs.bands(&eq, &account, tidal),
                tidal,
            ))
            .child(eq_page::section(
                "presets",
                messages::EQ_PRESETS,
                refs.presets(&eq, &account, tidal),
                tidal,
            ))
            .child(eq_page::section(
                "autoeq",
                messages::EQ_AUTOEQ,
                v_flex()
                    .w_full()
                    .gap(px(space::SCALE[3]))
                    .child(note(messages::EQ_AUTOEQ_HELP.text(), tidal))
                    .child(refs.autoeq(&eq, &account, tidal))
                    .into_any_element(),
                tidal,
            ))
            .into_any_element()
    }
}
