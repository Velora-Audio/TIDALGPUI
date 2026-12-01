//! A seção Avançado dos Ajustes: os client ids do TIDAL e o proxy,
//! editáveis num bloco recolhível. Os ids vazios usam os embutidos; o
//! segredo vai para o cofre do sistema ([`Settings::save_client_secret`]) e
//! nunca para o `settings.json`, o log ou o `Debug`. O Aplicar grava tudo e
//! refaz os clientes HTTP da sessão.

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Styled, Subscription, Window, div, px,
};

use crate::messages::{self, Message};
use crate::settings::{ProxyMode, Settings};
use crate::shell::with_text_style;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};

use super::SettingsView;
use super::common::{note, setting, setting_frame, setting_switch, value_row};

/// Os campos do Avançado, criados ao abrir o bloco (preservam o digitado).
pub(super) struct AdvancedInputs {
    client_id: Entity<InputState>,
    client_secret: Entity<InputState>,
    pkce_id: Entity<InputState>,
    host: Entity<InputState>,
    port: Entity<InputState>,
    username: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl SettingsView {
    /// Abre/fecha o bloco; ao abrir, garante a leitura do segredo.
    fn toggle_advanced(&mut self, cx: &mut Context<Self>) {
        self.advanced_open = !self.advanced_open;
        if self.advanced_open {
            self.ensure_secret_load(cx);
        }
        cx.notify();
    }

    /// Lê o segredo do cofre uma vez (o campo nasce com ele, mascarado).
    fn ensure_secret_load(&mut self, cx: &mut Context<Self>) {
        if self.advanced_secret.is_some() || self.advanced_secret_task.is_some() {
            return;
        }
        let store = self.offline.session.read(cx).secret_store();
        self.advanced_secret_task = Some(cx.spawn(async move |this, cx| {
            let secret = crate::runtime::spawn(async move {
                tokio::task::spawn_blocking(move || Settings::load_client_secret(&*store))
                    .await
                    .ok()
                    .flatten()
            })
            .await
            .ok()
            .flatten();
            let _ = this.update(cx, |this, cx| {
                this.advanced_secret = Some(secret);
                this.advanced_secret_task = None;
                cx.notify();
            });
        }));
    }

    /// Cria os campos com os valores gravados (o segredo, se já lido).
    fn create_advanced_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.advanced_inputs.is_some() {
            return;
        }
        let settings = self.offline.settings.read(cx).clone();
        let secret = self.advanced_secret.clone().flatten().unwrap_or_default();
        let seeded = self.advanced_secret.is_some();
        let (client_id, client_secret, pkce_id, host, port, username) = {
            let mut field = |value: String, hint: &'static str, cx: &mut Context<Self>| {
                cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(hint)
                        .default_value(value)
                })
            };
            (
                field(
                    settings.tidal_client_id.unwrap_or_default(),
                    messages::CLIENT_ID.text(),
                    cx,
                ),
                field(secret, messages::ADVANCED_SECRET_EMPTY.text(), cx),
                field(
                    settings.tidal_pkce_client_id.unwrap_or_default(),
                    messages::PKCE_ID.text(),
                    cx,
                ),
                field(settings.proxy_host.unwrap_or_default(), "127.0.0.1", cx),
                field(
                    settings
                        .proxy_port
                        .map(|port| port.to_string())
                        .unwrap_or_default(),
                    "1080",
                    cx,
                ),
                field(
                    settings.proxy_username.unwrap_or_default(),
                    messages::PROXY_USERNAME.text(),
                    cx,
                ),
            )
        };
        client_secret.update(cx, |state, cx| state.set_masked(true, window, cx));
        let notify = cx.subscribe(&client_secret, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        self.advanced_inputs = Some(AdvancedInputs {
            client_id,
            client_secret,
            pkce_id,
            host,
            port,
            username,
            _subscriptions: vec![notify],
        });
        self.advanced_secret_seeded = seeded;
    }

    /// Marca o modo; sem endereço, vale na hora, como no login.
    fn choose_advanced_proxy(&mut self, mode: ProxyMode, cx: &mut Context<Self>) {
        self.advanced_proxy = Some(mode);
        if matches!(mode, ProxyMode::Off | ProxyMode::System) {
            self.apply_advanced(cx);
        } else {
            cx.notify();
        }
    }

    /// Grava ids (o segredo vai ao cofre), proxy e aplica na sessão.
    fn apply_advanced(&mut self, cx: &mut Context<Self>) {
        let draft = self.advanced_inputs.as_ref().map(|inputs| {
            let text = |input: &Entity<InputState>| input.read(cx).value().trim().to_string();
            (
                self.advanced_proxy
                    .unwrap_or_else(|| self.offline.settings.read(cx).proxy_mode),
                text(&inputs.client_id),
                text(&inputs.client_secret),
                text(&inputs.pkce_id),
                text(&inputs.host),
                text(&inputs.port),
                text(&inputs.username),
            )
        });
        let Some((mode, client_id, secret_typed, pkce_id, host, port, username)) = draft else {
            return;
        };
        let some = |text: String| (!text.is_empty()).then_some(text);
        // O segredo: vazio com nada guardado não toca o cofre; vazio com
        // segredo guardado volta ao embutido; preenchido grava nele.
        let known = self.advanced_secret.clone().flatten();
        let secret_changed = if secret_typed.is_empty() {
            known.is_some()
        } else {
            known.as_deref() != Some(secret_typed.as_str())
        };
        let store = self.offline.session.read(cx).secret_store();
        if secret_changed {
            let saved = if secret_typed.is_empty() {
                Settings::save_client_secret(&*store, None)
            } else {
                Settings::save_client_secret(&*store, Some(&secret_typed))
            };
            if let Err(error) = saved {
                log::warn!("segredo não gravado no cofre: {error}");
            } else {
                self.advanced_secret = Some(some(secret_typed.clone()));
            }
        }
        let secret_mem = self.advanced_secret.clone().flatten();
        let dirs = self.dirs.clone();
        let settings = self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) =
                settings.set_client_ids(some(client_id), some(pkce_id), secret_mem, dirs.as_ref())
            {
                log::warn!("ids não gravados: {error}");
            }
            let port = port.parse().ok();
            if let Err(error) =
                settings.set_proxy(mode, some(host), port, some(username), dirs.as_ref())
            {
                log::warn!("proxy não gravado: {error}");
            }
            cx.notify();
            settings.clone()
        });
        let secret_mem = settings.tidal_client_secret.clone();
        self.offline.session.update(cx, |session, cx| {
            session.apply_proxy(&settings, cx);
            session.apply_client_ids(&settings, secret_mem, cx);
        });
        cx.notify();
    }

    /// A GPU dedicada: grava (vale no próximo início, quando o app
    /// aplica o ambiente antes do init do GPUI).
    fn set_prefer_discrete_gpu(&mut self, prefer: bool, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_prefer_discrete_gpu(prefer, dirs.as_ref()) {
                log::warn!("não foi possível gravar a GPU dedicada: {error}");
            }
            cx.notify();
        });
    }

    /// O proxy e os client ids do TIDAL num bloco recolhível: fechado, só o
    /// resumo; aberto, os campos e o Aplicar.
    pub(super) fn advanced(
        &mut self,
        tidal: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let toggle = Button::new("settings-advanced-toggle")
            .rounded(px(radius::PILL))
            .label(if self.advanced_open {
                messages::ADVANCED_DONE.text()
            } else {
                messages::ADVANCED_EDIT.text()
            })
            .on_click(cx.listener(|this, _, _, cx| this.toggle_advanced(cx)));
        let column = v_flex()
            .w_full()
            .gap(px(space::SCALE[3]))
            .child(note(messages::ADVANCED_EDIT_HELP.text(), tidal))
            .child(toggle);
        if !self.advanced_open {
            return column.into_any_element();
        }
        self.ensure_secret_load(cx);
        self.create_advanced_inputs(window, cx);
        // O campo nasce com o segredo lido depois (mascarado).
        if !self.advanced_secret_seeded
            && let Some(known) = self.advanced_secret.clone()
        {
            let secret = known.unwrap_or_default();
            if let Some(inputs) = &self.advanced_inputs {
                inputs
                    .client_secret
                    .update(cx, |input, cx| input.set_value(&secret, window, cx));
            }
            self.advanced_secret_seeded = true;
        }
        let Some(inputs) = &self.advanced_inputs else {
            return column.into_any_element();
        };
        let settings = self.offline.settings.read(cx).clone();
        let mode = self.advanced_proxy.unwrap_or(settings.proxy_mode);
        let manual = matches!(mode, ProxyMode::Http | ProxyMode::Socks);
        let modes = [
            ("settings-proxy-off", ProxyMode::Off, messages::PROXY_OFF),
            (
                "settings-proxy-system",
                ProxyMode::System,
                messages::PROXY_SYSTEM,
            ),
            (
                "settings-proxy-http",
                ProxyMode::Http,
                messages::PROXY_MODE_HTTP,
            ),
            (
                "settings-proxy-socks",
                ProxyMode::Socks,
                messages::PROXY_MODE_SOCKS,
            ),
        ];
        let field = |id: &'static str, label: Message, state: &Entity<InputState>| {
            v_flex()
                .w_full()
                .gap(px(space::SCALE[1]))
                .child(
                    with_text_style(div().child(label.text()), typography::PARAGRAPH_10)
                        .text_color(tidal.text_20),
                )
                .child(Input::new(state).id(id).w_full())
        };
        // O resumo do proxy que o modo e o endereço formam.
        let host = inputs.host.read(cx).value().trim().to_string();
        let port = inputs.port.read(cx).value().trim().to_string();
        let proxy_summary = match mode {
            ProxyMode::Off => messages::PROXY_OFF.text().to_string(),
            ProxyMode::System => messages::PROXY_SYSTEM.text().to_string(),
            ProxyMode::Http => messages::PROXY_HTTP.fill(&[
                ("host", &host),
                ("port", &port.parse::<u16>().unwrap_or(8080)),
            ]),
            ProxyMode::Socks => messages::PROXY_SOCKS.fill(&[
                ("host", &host),
                ("port", &port.parse::<u16>().unwrap_or(1080)),
            ]),
        };
        let secret_note = match &self.advanced_secret {
            Some(Some(_)) => Some(messages::ADVANCED_SECRET_CHANGED.text().to_string()),
            _ => None,
        };
        column
            .child(
                v_flex()
                    .id("settings-advanced-form")
                    .test_support()
                    .w_full()
                    .gap(px(space::SCALE[3]))
                    .child(field(
                        "settings-client-id",
                        messages::CLIENT_ID,
                        &inputs.client_id,
                    ))
                    .child(
                        v_flex()
                            .w_full()
                            .gap(px(space::SCALE[1]))
                            .child(
                                with_text_style(
                                    div().child(messages::CLIENT_SECRET.text()),
                                    typography::PARAGRAPH_10,
                                )
                                .text_color(tidal.text_20),
                            )
                            .child(
                                Input::new(&inputs.client_secret)
                                    .id("settings-client-secret")
                                    .mask_toggle()
                                    .w_full(),
                            ),
                    )
                    .children(secret_note.map(|text| note(text, tidal)))
                    .child(field(
                        "settings-pkce-id",
                        messages::PKCE_ID,
                        &inputs.pkce_id,
                    ))
                    .child(value_row(
                        "settings-proxy-mode",
                        messages::PROXY.text(),
                        None,
                        proxy_summary,
                        tidal,
                    ))
                    .child(h_flex().gap(px(space::SCALE[2])).children(modes.map(
                        |(id, choice, label)| {
                            let button = Button::new(id)
                                .rounded(px(radius::PILL))
                                .label(label.text())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.choose_advanced_proxy(choice, cx)
                                }));
                            if choice == mode {
                                button.secondary()
                            } else {
                                button.ghost()
                            }
                        },
                    )))
                    .when(manual, |form| {
                        form.child(field(
                            "settings-proxy-host",
                            messages::PROXY_HOST,
                            &inputs.host,
                        ))
                        .child(field(
                            "settings-proxy-port",
                            messages::PROXY_PORT,
                            &inputs.port,
                        ))
                        .child(field(
                            "settings-proxy-username",
                            messages::PROXY_USERNAME,
                            &inputs.username,
                        ))
                    })
                    .child(setting(
                        messages::GPU_DISCRETE.text(),
                        Some(messages::GPU_DISCRETE_HELP),
                        setting_frame(
                            "settings-gpu-discrete",
                            setting_switch("settings-gpu-discrete-track")
                                .accessibility_label(messages::GPU_DISCRETE.text())
                                .checked(settings.prefer_discrete_gpu)
                                .on_click(cx.listener(move |this, on: &bool, _, cx| {
                                    this.set_prefer_discrete_gpu(*on, cx)
                                })),
                        ),
                        tidal,
                    ))
                    .child(
                        Button::new("settings-advanced-apply")
                            .rounded(px(radius::PILL))
                            .primary()
                            .label(messages::PROXY_APPLY.text())
                            .on_click(cx.listener(|this, _, _, cx| this.apply_advanced(cx))),
                    ),
            )
            .into_any_element()
    }
}
