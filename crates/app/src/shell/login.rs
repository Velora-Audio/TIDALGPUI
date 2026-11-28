//! Tela de login do TidalGPUI: coluna centrada de 320 com o fluxo da sessão
//! (`AuthState`) — device code, PKCE com o endereço colado do navegador,
//! restauração na abertura e os avisos — mostrada na área de conteúdo
//! enquanto a sessão não está `SignedIn`.
//!
//! A estrutura segue `labs/TidalFast/src/ui/login.rs` (egui), portada para os
//! componentes do GPUI-KIT (`Button`, `Input`, `Spinner`) e os tokens do tema
//! TIDAL. Os textos são os mesmos do TidalFast em inglês.

use gpui_kit::AnyElement;
use gpui_kit::component::Disableable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Sizable, Size, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, Subscription, Window,
    div, px,
};

use crate::messages;
use crate::session::{AuthState, Session};
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{space, typography};

use super::with_text_style;

/// Largura da coluna de login (o TidalFast usa 340; aqui ~320).
const COLUMN_WIDTH: f32 = 320.0;

/// Altura do botão pílula principal (spec do TidalFast: 48).
const PILL_HEIGHT: f32 = 48.0;

/// Código do device code: 40/48 w700, como o TidalFast (`bold(40)`).
const USER_CODE: typography::TextStyle = typography::TextStyle {
    size: 40.0,
    line_height: 48.0,
    weight: 700,
    uppercase: false,
    letter_spacing: 0.0,
};

/// A tela de login, mostrada na área de conteúdo fora de `SignedIn`.
pub struct LoginView {
    session: Entity<Session>,
    /// O campo de "cola o endereço" do fluxo PKCE.
    redirect: Entity<InputState>,
    /// Re-renderiza a view quando a sessão muda de estado.
    _subscription: Subscription,
}

/// O que a tela mostra, copiado do `AuthState` (o estado não é `Clone` e o
/// borrow não pode ficar vivo enquanto os handlers usam o `cx`).
enum Screen {
    Restoring,
    SignedOut,
    Device {
        user_code: String,
        verification_uri: String,
    },
    Redirect {
        url: String,
    },
    Connecting,
    SignedIn,
}

impl LoginView {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let redirect = cx.new(|cx| {
            InputState::new(window, cx).placeholder("https://tidal.com/android/login/auth?code=…")
        });
        let subscription = cx.observe(&session, |_, _, cx| cx.notify());
        Self {
            session,
            redirect,
            _subscription: subscription,
        }
    }
}

impl Render for LoginView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        let screen = match self.session.read(cx).state() {
            AuthState::Restoring => Screen::Restoring,
            AuthState::SignedOut { .. } => Screen::SignedOut,
            AuthState::AwaitingDevice {
                user_code,
                verification_uri,
            } => Screen::Device {
                user_code: user_code.clone(),
                verification_uri: verification_uri.clone(),
            },
            AuthState::AwaitingRedirect { url } => Screen::Redirect { url: url.clone() },
            AuthState::Connecting => Screen::Connecting,
            AuthState::SignedIn { .. } => Screen::SignedIn,
        };
        // Aviso acima dos botões (texto de corpo, `TEXT_20`).
        let notice = self.session.read(cx).notice().map(str::to_string);

        v_flex().size_full().items_center().justify_center().child(
            v_flex()
                .w(px(COLUMN_WIDTH))
                .items_center()
                .gap(px(space::SCALE[3]))
                .child(heading(&screen, &tidal))
                .when_some(notice, |column, notice| {
                    column.child(
                        with_text_style(div().child(notice), typography::BODY)
                            .text_color(tidal.text_20)
                            .text_center(),
                    )
                })
                .child(body(self, &screen, &tidal, cx)),
        )
    }
}

/// O título da coluna: o estado do fluxo manda no texto (como no TidalFast).
fn heading(screen: &Screen, tidal: &Palette) -> impl IntoElement {
    let title = match screen {
        Screen::SignedOut | Screen::SignedIn => messages::LOGIN_TITLE.text(),
        Screen::Device { .. } => messages::LOGIN_WAITING.text(),
        Screen::Redirect { .. } => messages::LOGIN_PASTE.text(),
        Screen::Restoring | Screen::Connecting => messages::LOGIN_TITLE.text(),
    };
    with_text_style(div().child(title), typography::HEADING_30)
        .text_color(tidal.text_10)
        .text_center()
}

/// O corpo da coluna, por estado do fluxo.
fn body(
    view: &mut LoginView,
    screen: &Screen,
    tidal: &Palette,
    cx: &mut Context<LoginView>,
) -> AnyElement {
    match screen {
        Screen::SignedOut => signed_out_buttons(cx).into_any_element(),
        Screen::Device {
            user_code,
            verification_uri,
        } => device_waiting(view, user_code, verification_uri, tidal).into_any_element(),
        Screen::Redirect { url } => redirect_paste(view, url, cx).into_any_element(),
        Screen::Connecting => connecting(tidal).into_any_element(),
        // A shell não mostra a login view no SignedIn; spinner por segurança.
        Screen::Restoring | Screen::SignedIn => {
            Spinner::new().with_size(Size::Large).into_any_element()
        }
    }
}

/// `SignedOut`: pílula branca "Log in" (device) e secundário
/// "Log in with Max (hi-res)" (PKCE).
fn signed_out_buttons(cx: &mut Context<LoginView>) -> impl IntoElement {
    v_flex()
        .w_full()
        .items_center()
        .gap(px(space::SCALE[3]))
        .child(
            Button::new("login-device")
                .primary()
                .label(messages::LOG_IN.text())
                .h(px(PILL_HEIGHT))
                .w_full()
                .rounded_full()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.session
                        .update(cx, |session, cx| session.sign_in_device(cx));
                })),
        )
        .child(
            Button::new("login-pkce")
                .secondary()
                .label(messages::LOG_IN_MAX.text())
                .h(px(PILL_HEIGHT))
                .w_full()
                .rounded_full()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.session
                        .update(cx, |session, cx| session.sign_in_pkce(cx));
                })),
        )
}

/// `AwaitingDevice`: o código grande, o endereço de verificação e "Cancel".
fn device_waiting(
    view: &mut LoginView,
    user_code: &str,
    verification_uri: &str,
    tidal: &Palette,
) -> impl IntoElement {
    v_flex()
        .w_full()
        .items_center()
        .gap(px(space::SCALE[3]))
        .child(
            with_text_style(div().child(user_code.to_string()), USER_CODE)
                .text_color(tidal.text_10)
                .text_center(),
        )
        .child(
            with_text_style(
                div().child(verification_uri.to_string()),
                typography::PARAGRAPH_20,
            )
            .text_color(tidal.text_20)
            .text_center(),
        )
        .child(cancel_button(view))
}

/// `AwaitingRedirect`: o input para colar o endereço, "Continue", "Cancel" e
/// o link para reabrir a página de login no navegador.
fn redirect_paste(
    view: &mut LoginView,
    url: &str,
    cx: &mut Context<LoginView>,
) -> impl IntoElement {
    let empty = view.redirect.read(cx).value().trim().is_empty();
    v_flex()
        .w_full()
        .items_center()
        .gap(px(space::SCALE[3]))
        .child(
            Input::new(&view.redirect)
                .id("login-redirect-input")
                .w_full(),
        )
        .child(
            Button::new("login-continue")
                .primary()
                .label(messages::CONTINUE.text())
                .h(px(PILL_HEIGHT))
                .w_full()
                .rounded_full()
                .disabled(empty)
                .on_click(cx.listener(move |this, _, _, cx| {
                    let input = this.redirect.read(cx).value().to_string();
                    this.session
                        .update(cx, |session, cx| session.submit_redirect(input, cx));
                })),
        )
        .child(cancel_button(view))
        .child(
            Button::new("login-reopen")
                .link()
                .label(messages::LOGIN_REOPEN.text())
                .on_click({
                    let url = url.to_string();
                    move |_, _, cx| cx.open_url(&url)
                }),
        )
}

/// `Connecting`: spinner + "Connecting to TIDAL…".
fn connecting(tidal: &Palette) -> impl IntoElement {
    v_flex()
        .w_full()
        .items_center()
        .gap(px(space::SCALE[2]))
        .child(Spinner::new().with_size(Size::Large).color(tidal.text_10))
        .child(
            with_text_style(
                div().child(messages::CONNECTING.text()),
                typography::PARAGRAPH_30,
            )
            .text_color(tidal.text_20)
            .text_center(),
        )
}

/// Botão "Cancel" dos fluxos em andamento.
fn cancel_button(view: &LoginView) -> impl IntoElement {
    let session = view.session.clone();
    Button::new("login-cancel")
        .ghost()
        .label(messages::CANCEL.text())
        .h(px(40.0))
        .rounded_full()
        .on_click(move |_, _, cx| {
            session.update(cx, |session, cx| session.cancel(cx));
        })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use desktop_platform::secrets::MemoryStore;
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{
        AppContext, Bounds, TestAppContext, WindowBounds, WindowOptions, point, px, size,
    };
    use tidalgpui_tidal::test_server::ScriptedResponse;

    use super::LoginView;
    use crate::session::tests::{
        PKCE_TOKEN, REDIRECT, USER_JSON, endpoints, local_server, new_session, until,
    };

    /// Digitar no input e clicar "Continue" chama `submit_redirect` com o
    /// texto digitado: o código colado chega no corpo do POST do `/token`.
    #[gpui_kit::test]
    async fn continue_submits_pasted_address(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
        });
        let store = Arc::new(MemoryStore::default());
        let server = local_server();
        server.on(
            "POST",
            "/oauth2/token",
            ScriptedResponse::json(200, PKCE_TOKEN),
        );
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        let session = new_session(cx, store, endpoints(&server));

        let (window, _view) = cx.update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: point(px(0.), px(0.)),
                        size: size(px(960.), px(600.)),
                    })),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| LoginView::new(session.clone(), window, cx)),
            )
            .expect("janela de teste")
        });

        // Entra no estado de "cola o endereço do navegador".
        session.update(cx, |session, cx| session.sign_in_pkce(cx));
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
        })
        .unwrap();

        // Digita o endereço no input e clica "Continue".
        cx.update_window(window, |_, window, cx| {
            window.click("login-redirect-input", cx);
            window.input(REDIRECT, cx);
            assert_eq!(
                window.find("login-redirect-input").value(),
                Some(REDIRECT),
                "o input mostra o endereço digitado"
            );
            window.click("login-continue", cx);
        })
        .unwrap();

        // O submit_redirect foi chamado com o texto digitado: o código vai
        // no corpo do POST do /token.
        until(cx, Duration::from_secs(2), || {
            !server.requests_to("POST", "/oauth2/token").is_empty()
        })
        .await;
        let posts = server.requests_to("POST", "/oauth2/token");
        let body = String::from_utf8_lossy(&posts[0].body);
        assert!(
            body.contains("code=abc-123"),
            "o código digitado no input chegou no /token; corpo: {body}"
        );
    }
}
