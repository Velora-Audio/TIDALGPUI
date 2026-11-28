//! O que o app mostra sem rede (d-conta §35): o aviso sob a top bar e o
//! estado vazio das páginas que precisam do TIDAL, com a saída do modo
//! offline ligado à mão.

use desktop_platform::paths::AppDirs;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::Button;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px,
};

use crate::session::Session;
use crate::settings::Settings;
use crate::shell::{icon, with_text_style};
use crate::theme::palette::Palette;
use crate::theme::tokens::{space, typography};

const BANNER_MANUAL: &str =
    "Offline mode is on. Only your downloads play, and TidalGPUI makes no requests to TIDAL.";
const BANNER_LOST: &str = "You're offline. Only downloaded tracks play until you reconnect.";
const HINT_MANUAL: &str = "This needs a connection. Turn off offline mode to use TIDAL again.";
const HINT_LOST: &str = "TidalGPUI will reconnect automatically when your connection returns.";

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
        let switch = self.clone();
        div()
            .id(id)
            .test_support()
            .flex_shrink_0()
            .child(
                Button::new(format!("{id}-button"))
                    .label("Go online")
                    .on_click(move |_, _, cx| switch.set(false, cx)),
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
    let words = if manual { BANNER_MANUAL } else { BANNER_LOST };
    Some(
        h_flex()
            .id("offline-banner")
            .test_support()
            .w_full()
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
        ("Offline mode is on", HINT_MANUAL)
    } else {
        ("You're offline", HINT_LOST)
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
