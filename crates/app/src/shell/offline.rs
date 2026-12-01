//! O que o app mostra sem rede (d-conta §35): o aviso sob a top bar e o
//! estado vazio das páginas que precisam do TIDAL, com a saída do modo
//! offline ligado à mão.

use desktop_platform::paths::AppDirs;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::Button;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, ElementId, Entity, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};

use crate::messages;
use crate::session::Session;
use crate::settings::Settings;
use crate::shell::{icon, with_text_style};
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};

gpui_kit::actions!(offline, [GoOnline]);

/// A altura da faixa sob a top bar (a shell usa a mesma no recuo da
/// página, no topo da barra fixa e na régua da rolagem).
pub(crate) const OFFLINE_BANNER_HEIGHT: f32 = 40.0;

/// O "Go online" do estado vazio offline de uma página: a shell desliga
/// o modo offline, sonda a rede e pede a página da rota de novo.
pub(crate) fn page_go_online(id: impl Into<ElementId>) -> AnyElement {
    Button::new(id)
        .rounded(px(radius::PILL))
        .label(messages::GO_ONLINE.text())
        .on_click(|_, window, cx| window.dispatch_action(Box::new(GoOnline), cx))
        .into_any_element()
}

/// O que liga e desliga o modo offline: o ajuste (gravado) e a sessão.
#[derive(Clone)]
pub(crate) struct OfflineSwitch {
    pub session: Entity<Session>,
    pub settings: Entity<Settings>,
    pub dirs: Option<AppDirs>,
}

impl OfflineSwitch {
    /// O modo ligado à mão.
    pub fn manual(&self, cx: &App) -> bool {
        self.settings.read(cx).offline_mode
    }

    pub fn set(&self, offline: bool, cx: &mut App) {
        let dirs = self.dirs.clone();
        self.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_offline_mode(offline, dirs.as_ref()) {
                log::warn!("não foi possível gravar o modo offline: {error}");
            }
            cx.notify();
        });
        self.session
            .update(cx, |session, cx| session.set_offline_mode(offline, cx));
    }

    /// O botão que desliga o modo ligado à mão.
    fn go_online(&self, id: &'static str) -> AnyElement {
        div()
            .id(id)
            .test_support()
            .flex_shrink_0()
            .child(
                Button::new(format!("{id}-button"))
                    .rounded(px(radius::PILL))
                    .label(messages::GO_ONLINE.text())
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(GoOnline), cx)),
            )
            .into_any_element()
    }
}

/// A faixa sob a top bar enquanto a sessão está sem rede.
pub(crate) fn banner(switch: &OfflineSwitch, tidal: &Palette, cx: &App) -> Option<AnyElement> {
    if !switch.session.read(cx).is_offline() {
        return None;
    }
    let manual = switch.manual(cx);
    let words = if manual {
        messages::BANNER_MANUAL.text()
    } else {
        messages::BANNER_LOST.text()
    };
    Some(
        h_flex()
            .id("offline-banner")
            .test_support()
            .w_full()
            .h(px(OFFLINE_BANNER_HEIGHT))
            .flex_shrink_0()
            .px(px(16.0))
            .py(px(6.0))
            .gap(px(10.0))
            .items_center()
            .bg(tidal.surface_10)
            .child(icon("wifi-off", 14.0).text_color(tidal.text_30))
            .child(
                with_text_style(
                    div()
                        .id("offline-banner-text")
                        .aria_label(words)
                        .test_support()
                        .flex_1()
                        .min_w_0()
                        .child(words),
                    typography::PARAGRAPH_10,
                )
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(tidal.text_10),
            )
            .children(manual.then(|| switch.go_online("offline-go-online")))
            .into_any_element(),
    )
}

/// A página que precisa do TIDAL e não tem como ser lida agora.
pub(crate) fn blank(switch: &OfflineSwitch, tidal: &Palette, cx: &App) -> AnyElement {
    let manual = switch.manual(cx);
    let (title, hint) = if manual {
        (
            messages::OFFLINE_MODE_ON.text(),
            messages::HINT_MANUAL.text(),
        )
    } else {
        (messages::OFFLINE_TITLE.text(), messages::HINT_LOST.text())
    };
    let way_out = manual.then(|| switch.go_online("offline-blank-go-online"));
    empty_state("offline-blank", "wifi-off", title, hint, way_out, tidal)
}

/// O estado vazio das páginas da conta: ícone, título, explicação e, quando
/// há, o botão.
pub(crate) fn empty_state(
    id: &'static str,
    glyph: &str,
    title: &'static str,
    body: &'static str,
    action: Option<AnyElement>,
    tidal: &Palette,
) -> AnyElement {
    v_flex()
        .id(id)
        .test_support()
        .w_full()
        .items_center()
        .gap(px(space::SCALE[4]))
        .py(px(space::SCALE[11]))
        .child(icon(glyph, 48.0).text_color(tidal.text_30))
        .child(
            with_text_style(div().child(title), typography::HEADING_20).text_color(tidal.text_10),
        )
        .child(
            with_text_style(div().child(body), typography::PARAGRAPH_20).text_color(tidal.text_30),
        )
        .children(action)
        .into_any_element()
}
