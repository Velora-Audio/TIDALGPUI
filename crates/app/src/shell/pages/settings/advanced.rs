//! A seção Avançado dos Ajustes: o proxy e os client ids do TIDAL, só
//! leitura. Os ids aparecem só como "personalizado" ou "padrão": o valor
//! (o segredo, sobretudo) não vai para a tela.

use gpui_kit::component::v_flex;
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement, Styled, px};

use crate::messages;
use crate::settings::ProxyMode;
use crate::theme::palette::Palette;
use crate::theme::tokens::space;

use super::SettingsView;
use super::common::{note, value_row};

impl SettingsView {
    /// O proxy e os client ids do TIDAL, só leitura. Os ids aparecem só
    /// como "personalizado" ou "padrão": o valor (o segredo, sobretudo)
    /// não vai para a tela.
    pub(super) fn advanced(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let settings = self.offline.settings.read(cx);
        let host = settings.proxy_host.clone().unwrap_or_default();
        let proxy = match settings.proxy_mode {
            ProxyMode::Off => messages::PROXY_OFF.text().to_string(),
            ProxyMode::System => messages::PROXY_SYSTEM.text().to_string(),
            ProxyMode::Http => messages::PROXY_HTTP.fill(&[
                ("host", &host),
                ("port", &settings.proxy_port.unwrap_or(8080)),
            ]),
            ProxyMode::Socks => messages::PROXY_SOCKS.fill(&[
                ("host", &host),
                ("port", &settings.proxy_port.unwrap_or(1080)),
            ]),
        };
        let custom = |value: &Option<String>| {
            if value
                .as_deref()
                .is_some_and(|value| !value.trim().is_empty())
            {
                messages::VALUE_CUSTOM.text().to_string()
            } else {
                messages::VALUE_BUILT_IN.text().to_string()
            }
        };
        let ids = [
            (
                "settings-client-id",
                messages::CLIENT_ID,
                custom(&settings.tidal_client_id),
            ),
            (
                "settings-client-secret",
                messages::CLIENT_SECRET,
                custom(&settings.tidal_client_secret),
            ),
            (
                "settings-pkce-id",
                messages::PKCE_ID,
                custom(&settings.tidal_pkce_client_id),
            ),
        ];
        v_flex()
            .w_full()
            .gap(px(space::SCALE[4]))
            .child(note(messages::ADVANCED_HELP.text(), tidal))
            .child(value_row(
                "settings-proxy-mode",
                messages::PROXY.text(),
                None,
                proxy,
                tidal,
            ))
            .children(ids.map(|(id, name, value)| value_row(id, name.text(), None, value, tidal)))
            .into_any_element()
    }
}
