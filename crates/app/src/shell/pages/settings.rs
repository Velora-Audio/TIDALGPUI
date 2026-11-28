//! A tela de Ajustes: uma coluna de seções (Conta, Reprodução, Áudio,
//! Aparência, Idioma, Armazenamento e Sobre), cada uma num cartão.
//!
//! Os controles que já existiam são os mesmos aqui: a lista de saída é a do
//! popover da player bar ([`audio_output::device_list`]) e o modo offline
//! passa pelo [`OfflineSwitch`] do aviso e da página de Downloads. Os
//! textos vêm de [`crate::messages`].
//!
//! **Desvios do inventário** (d-conta §10–§23): sem as abas nem a busca; os
//! ajustes sem controle nesta tela chegam com as tarefas deles.

use desktop_platform::paths::AppDirs;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::Button;
use gpui_kit::component::radio::Radio;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, StatefulInteractiveElement, Styled, Subscription, Window, div, px,
};

use crate::blocks::ContentFilter;
use crate::i18n::{self, Locale};
use crate::messages::{self, Message};
use crate::player::Player;
use crate::router::{Route, Router};
use crate::session::AuthState;
use crate::settings::ThemeChoice;
use crate::shell::audio_output::{self, AudioOutputMenu};
use crate::shell::keys::ShowShortcuts;
use crate::shell::offline::OfflineSwitch;
use crate::shell::with_text_style;
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};

#[cfg(test)]
mod tests;

/// A largura máxima da coluna (d-conta §10).
pub(super) const COLUMN_WIDTH: f32 = 816.0;
/// O que o nome e a explicação de um ajuste pedem antes de o controle descer.
const LABEL_MIN_WIDTH: f32 = 240.0;
/// A largura da lista de saídas.
const OUTPUT_LIST_WIDTH: f32 = 360.0;
/// A miniatura de cada tema.
const PREVIEW_SIZE: (f32, f32) = (144.0, 88.0);

/// A tela de Ajustes.
pub struct SettingsView {
    router: Entity<Router>,
    offline: OfflineSwitch,
    dirs: Option<AppDirs>,
    output: Entity<AudioOutputMenu>,
    /// Os Ajustes são a página aberta (abrir relista as saídas).
    open: bool,
    _subscriptions: [Subscription; 4],
}

impl SettingsView {
    pub(crate) fn new(
        router: Entity<Router>,
        player: Entity<Player>,
        offline: OfflineSwitch,
        dirs: Option<AppDirs>,
        cx: &mut Context<Self>,
    ) -> Self {
        let output = cx
            .new(|_| AudioOutputMenu::new(player.clone(), offline.settings.clone(), dirs.clone()));
        let _subscriptions = [
            cx.observe(&router, |this, router, cx| {
                let open = *router.read(cx).current() == Route::Settings;
                if open && !this.open {
                    this.output.update(cx, |output, cx| output.refresh(cx));
                }
                this.open = open;
            }),
            cx.observe(&offline.settings, |_, _, cx| cx.notify()),
            cx.observe(&offline.session, |_, _, cx| cx.notify()),
            // O status da saída segue o que o motor relata.
            cx.observe(&player, |this, _, cx| {
                if this.open {
                    cx.notify();
                }
            }),
        ];
        Self {
            router,
            offline,
            dirs,
            output,
            open: false,
            _subscriptions,
        }
    }

    fn set_theme(&mut self, theme: ThemeChoice, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_theme(theme, dirs.as_ref()) {
                log::warn!("não foi possível gravar o tema: {error}");
            }
            cx.notify();
        });
    }

    /// Grava o idioma; a shell o aplica a todas as janelas.
    fn set_language(&mut self, language: Option<Locale>, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_language(language, dirs.as_ref()) {
                log::warn!("não foi possível gravar o idioma: {error}");
            }
            cx.notify();
        });
    }

    /// Um rádio por idioma com tradução (o nome no próprio idioma) e o do
    /// sistema.
    fn language(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let current = self.offline.settings.read(cx).language.clone();
        let current = current.as_deref().and_then(Locale::from_tag);
        let options = std::iter::once(None)
            .chain(i18n::OFFERED.iter().copied().map(Some))
            .map(|choice| {
                let (tag, name) = match choice {
                    Some(locale) => (locale.tag(), locale.native_name()),
                    None => ("system", messages::LANGUAGE_SYSTEM.text()),
                };
                Radio::new(format!("settings-language-{tag}"))
                    .label(name)
                    .checked(current == choice)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_language(choice, cx)))
            });
        v_flex()
            .w_full()
            .items_start()
            .gap(px(space::SCALE[3]))
            .child(label(
                messages::LANGUAGE.text(),
                Some(messages::LANGUAGE_HELP),
                tidal,
            ))
            .children(options)
            .into_any_element()
    }

    fn account(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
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

    /// Grava os filtros de conteúdo; a shell os leva ao player.
    fn set_content(&mut self, content: ContentFilter, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) =
                settings.set_content_filter(content.explicit, content.ai, dirs.as_ref())
            {
                log::warn!("não foi possível gravar o filtro de conteúdo: {error}");
            }
            cx.notify();
        });
    }

    fn playback(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let switch = self.offline.clone();
        let content = ContentFilter::from_settings(self.offline.settings.read(cx));
        let router = self.router.clone();
        v_flex()
            .w_full()
            .gap(px(space::SCALE[4]))
            .child(setting(
                messages::OFFLINE_MODE.text(),
                Some(messages::OFFLINE_MODE_HELP),
                Switch::new("settings-offline")
                    .accessibility_label(messages::OFFLINE_MODE.text())
                    .checked(self.offline.manual(cx))
                    .on_click(move |on, _, cx| switch.set(*on, cx)),
                tidal,
            ))
            .child(setting(
                messages::ALLOW_EXPLICIT.text(),
                Some(messages::ALLOW_EXPLICIT_HELP),
                Switch::new("settings-explicit")
                    .accessibility_label(messages::ALLOW_EXPLICIT.text())
                    .checked(content.explicit)
                    .on_click(cx.listener(move |this, on: &bool, _, cx| {
                        this.set_content(
                            ContentFilter {
                                explicit: *on,
                                ..content
                            },
                            cx,
                        )
                    })),
                tidal,
            ))
            .child(setting(
                messages::ALLOW_AI.text(),
                Some(messages::ALLOW_AI_HELP),
                Switch::new("settings-ai")
                    .accessibility_label(messages::ALLOW_AI.text())
                    .checked(content.ai)
                    .on_click(cx.listener(move |this, on: &bool, _, cx| {
                        this.set_content(ContentFilter { ai: *on, ..content }, cx)
                    })),
                tidal,
            ))
            .child(setting(
                messages::BLOCKED.text(),
                Some(messages::BLOCKED_HELP),
                Button::new("settings-open-blocked")
                    .label(messages::BLOCKED_OPEN.text())
                    .on_click(move |_, _, cx| {
                        router.update(cx, |router, cx| router.open(Route::Blocked, cx))
                    }),
                tidal,
            ))
            .into_any_element()
    }

    fn audio(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let router = self.router.clone();
        v_flex()
            .w_full()
            .gap(px(space::SCALE[4]))
            .child(label(
                messages::OUTPUT_DEVICE.text(),
                Some(messages::OUTPUT_DEVICE_HELP),
                tidal,
            ))
            .child(
                audio_output::device_list(&self.output, "settings-output", cx)
                    .w(px(OUTPUT_LIST_WIDTH))
                    .max_w_full(),
            )
            .child(setting(
                messages::EQUALIZER.text(),
                Some(messages::EQUALIZER_HELP),
                Button::new("settings-open-equalizer")
                    .label(messages::EQUALIZER_OPEN.text())
                    .on_click(move |_, _, cx| {
                        router.update(cx, |router, cx| router.open(Route::Equalizer, cx))
                    }),
                tidal,
            ))
            .into_any_element()
    }

    /// O tema: um rádio por opção, cada um sob a miniatura das cores dele.
    fn appearance(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let current = self.offline.settings.read(cx).theme;
        let options = [
            (
                "settings-theme-dark",
                ThemeChoice::Dark,
                messages::THEME_DARK,
                Palette::dark(),
            ),
            (
                "settings-theme-light",
                ThemeChoice::Light,
                messages::THEME_LIGHT,
                Palette::light(),
            ),
        ]
        .map(|(id, choice, name, colors)| {
            v_flex()
                .gap(px(space::SCALE[2]))
                .child(
                    div()
                        .id(format!("{id}-preview"))
                        .cursor_pointer()
                        .rounded(px(radius::SMALL))
                        .border_2()
                        .border_color(if current == choice {
                            tidal.accent
                        } else {
                            tidal.divider_20
                        })
                        .overflow_hidden()
                        .on_click(cx.listener(move |this, _, _, cx| this.set_theme(choice, cx)))
                        .child(preview(&colors)),
                )
                .child(
                    Radio::new(id)
                        .label(name.text())
                        .checked(current == choice)
                        .on_click(cx.listener(move |this, _, _, cx| this.set_theme(choice, cx))),
                )
        });
        v_flex()
            .w_full()
            .gap(px(space::SCALE[3]))
            .child(label(
                messages::THEME.text(),
                Some(messages::THEME_HELP),
                tidal,
            ))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap(px(space::SCALE[4]))
                    .children(options),
            )
            .into_any_element()
    }

    fn storage(&self, tidal: &Palette) -> AnyElement {
        let dirs = self.dirs.as_ref();
        let folders = [
            (messages::STORAGE_SETTINGS, dirs.map(|dirs| &dirs.config)),
            (messages::STORAGE_STATE, dirs.map(|dirs| &dirs.state)),
            (messages::STORAGE_CACHE, dirs.map(|dirs| &dirs.cache)),
        ]
        .map(|(name, folder)| {
            let folder = folder.map_or_else(
                || messages::STORAGE_UNKNOWN.text().to_string(),
                |folder| folder.display().to_string(),
            );
            label_owned(name.text().to_string(), Some(folder), tidal)
        });
        let router = self.router.clone();
        v_flex()
            .w_full()
            .items_start()
            .gap(px(space::SCALE[4]))
            .children(folders)
            .child(
                Button::new("settings-open-downloads")
                    .label(messages::OPEN_DOWNLOADS.text())
                    .on_click(move |_, _, cx| {
                        router.update(cx, |router, cx| router.open(Route::Downloads, cx))
                    }),
            )
            .into_any_element()
    }

    fn about(&self, tidal: &Palette) -> AnyElement {
        setting(
            format!("TidalGPUI {}", env!("CARGO_PKG_VERSION")),
            Some(messages::NOT_AFFILIATED),
            Button::new("settings-shortcuts")
                .label(messages::KEYBOARD_SHORTCUTS.text())
                .on_click(|_, window, cx| window.dispatch_action(Box::new(ShowShortcuts), cx)),
            tidal,
        )
    }
}

/// O nome de um ajuste com a explicação embaixo.
fn label(name: &str, help: Option<Message>, tidal: &Palette) -> AnyElement {
    label_owned(
        name.to_string(),
        help.map(|help| help.text().to_string()),
        tidal,
    )
}

pub(super) fn label_owned(name: String, help: Option<String>, tidal: &Palette) -> AnyElement {
    v_flex()
        .min_w_0()
        .child(with_text_style(div().child(name), typography::HEADING_10).text_color(tidal.text_10))
        .children(help.map(|help| note(help, tidal)))
        .into_any_element()
}

pub(super) fn note(text: impl Into<gpui_kit::SharedString>, tidal: &Palette) -> AnyElement {
    with_text_style(div().child(text.into()), typography::PARAGRAPH_20)
        .text_color(tidal.text_20)
        .into_any_element()
}

/// Uma linha: o nome à esquerda e o controle à direita; sem largura, o
/// controle desce.
pub(super) fn setting(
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
        .child(
            div()
                .flex_1()
                .min_w(px(LABEL_MIN_WIDTH))
                .child(label(&name.into(), help, tidal)),
        )
        .child(control)
        .into_any_element()
}

/// A miniatura de um tema: o fundo, a barra lateral, duas linhas de texto e
/// o destaque, nas cores dele.
fn preview(colors: &Palette) -> impl IntoElement {
    let line = |width: f32, color| div().w(px(width)).h(px(6.0)).rounded_full().bg(color);
    h_flex()
        .w(px(PREVIEW_SIZE.0))
        .h(px(PREVIEW_SIZE.1))
        .items_start()
        .bg(colors.window_bg)
        .child(div().w(px(32.0)).h_full().bg(colors.surface_10))
        .child(
            v_flex()
                .p(px(space::SCALE[3]))
                .gap(px(space::SCALE[2]))
                .child(line(72.0, colors.text_10))
                .child(line(56.0, colors.text_20))
                .child(line(32.0, colors.accent)),
        )
}

/// Uma seção: o título e o cartão com o conteúdo.
pub(super) fn section(
    slug: &'static str,
    title: Message,
    body: AnyElement,
    tidal: &Palette,
) -> AnyElement {
    v_flex()
        .id(format!("settings-section-{slug}"))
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

impl Render for SettingsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        let sections = [
            ("account", messages::ACCOUNT, self.account(&tidal, cx)),
            ("playback", messages::PLAYBACK, self.playback(&tidal, cx)),
            ("audio", messages::AUDIO, self.audio(&tidal, cx)),
            (
                "appearance",
                messages::APPEARANCE,
                self.appearance(&tidal, cx),
            ),
            ("language", messages::LANGUAGE, self.language(&tidal, cx)),
            ("storage", messages::STORAGE, self.storage(&tidal)),
            ("about", messages::ABOUT, self.about(&tidal)),
        ];
        v_flex().w_full().items_center().child(
            v_flex()
                .w_full()
                .max_w(px(COLUMN_WIDTH))
                .gap(px(space::SCALE[7]))
                .pt(px(space::SCALE[5]))
                .child(
                    with_text_style(
                        div().child(messages::SETTINGS.text()),
                        typography::PAGE_TITLE,
                    )
                    .text_color(tidal.text_10),
                )
                .children(
                    sections
                        .into_iter()
                        .map(|(slug, title, body)| section(slug, title, body, &tidal)),
                ),
        )
    }
}
