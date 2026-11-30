//! A tela de Ajustes: as abas General/Playback/Downloads/Account/About
//! (d-conta §10) com a busca à direita; cada aba é uma coluna de seções,
//! cada uma num cartão. Com texto na busca, as abas cedem lugar às seções
//! de qualquer aba que casam: o título da seção ou o nome ou a ajuda de
//! uma linha (nenhuma aba fica marcada); sem nada, o vazio cita o termo.
//!
//! Os controles que já existiam são os mesmos aqui: a lista de saída é a do
//! popover da player bar ([`audio_output::device_list`]) e o modo offline
//! passa pelo [`OfflineSwitch`] do aviso e da página de Downloads. Os
//! textos vêm de [`crate::messages`].
//!
//! **Desvios do inventário** (d-conta §10–§23): vídeo, proxy e client ids
//! são leitura (não há setter no motor nem nas configurações);
//! o equalizador é rota própria.

use desktop_platform::paths::AppDirs;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::radio::Radio;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{Disableable, Icon, IconName, Sizable, h_flex, v_flex};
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
use crate::settings::{
    AUDIO_BUFFER_MS_RANGE, MAX_CROSSFADE_SECS, PlayerBackground, ProxyMode, ThemeChoice,
};
use crate::shell::audio_output::{self, AudioOutputMenu};
use crate::shell::keys::ShowShortcuts;
use crate::shell::offline::OfflineSwitch;
use crate::shell::whats_new::{ShowWhatsNew, update_controls};
use crate::shell::with_text_style;
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};
use desktop_platform::diskspace::available_space;
use tidalgpui_engine::video::VideoQuality;
use tidalgpui_model::AudioQuality;

#[cfg(test)]
mod tests;

/// A largura máxima da coluna (d-conta §10).
pub(super) const COLUMN_WIDTH: f32 = 816.0;
/// O que o nome e a explicação de um ajuste pedem antes de o controle descer.
const LABEL_MIN_WIDTH: f32 = 240.0;
/// A largura mínima do valor (os −/+ não dançam).
const VALUE_MIN_WIDTH: f32 = 72.0;
/// A largura da lista de saídas.
const OUTPUT_LIST_WIDTH: f32 = 360.0;
/// A miniatura de cada tema.
const PREVIEW_SIZE: (f32, f32) = (144.0, 88.0);
/// A largura da busca, à direita das abas.
const FILTER_WIDTH: f32 = 240.0;
/// As pastas do cache que se refazem sozinhas (letras e as cópias de Home
/// e da coleção); o resto do cache não é apagado por aqui.
const CLEARABLE_CACHE: [&str; 3] = ["lyrics", "home", "library"];

/// As abas da tela, na ordem da barra.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SettingsTab {
    #[default]
    General,
    Playback,
    Downloads,
    Account,
    About,
}

impl SettingsTab {
    const ALL: [Self; 5] = [
        Self::General,
        Self::Playback,
        Self::Downloads,
        Self::Account,
        Self::About,
    ];

    fn slug(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Playback => "playback",
            Self::Downloads => "downloads",
            Self::Account => "account",
            Self::About => "about",
        }
    }

    fn title(self) -> Message {
        match self {
            Self::General => messages::SETTINGS_GENERAL,
            Self::Playback => messages::PLAYBACK,
            Self::Downloads => messages::DOWNLOADS,
            Self::Account => messages::ACCOUNT,
            Self::About => messages::ABOUT,
        }
    }
}

/// A tela de Ajustes.
pub struct SettingsView {
    router: Entity<Router>,
    player: Entity<Player>,
    offline: OfflineSwitch,
    dirs: Option<AppDirs>,
    output: Entity<AudioOutputMenu>,
    /// Os Ajustes são a página aberta (abrir relista as saídas).
    open: bool,
    /// A aba aberta.
    tab: SettingsTab,
    /// A busca, criada no primeiro desenho (o campo pede a janela).
    filter: Option<(Entity<InputState>, &'static str, Subscription)>,
    /// Os bytes das pastas limpáveis do cache, medidos ao abrir a aba.
    cache_bytes: Option<u64>,
    _subscriptions: Vec<Subscription>,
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
        let mut _subscriptions = vec![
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
        // O resultado da checagem de update aparece no Sobre.
        if let Some(updates) = crate::updates::shared(cx) {
            _subscriptions.push(cx.observe(&updates, |_, _, cx| cx.notify()));
        }
        Self {
            router,
            player,
            offline,
            dirs,
            output,
            open: false,
            tab: SettingsTab::default(),
            filter: None,
            cache_bytes: None,
            _subscriptions,
        }
    }

    fn set_tab(&mut self, tab: SettingsTab, window: &mut Window, cx: &mut Context<Self>) {
        self.tab = tab;
        if tab == SettingsTab::Downloads {
            self.measure_cache();
        }
        if let Some((input, ..)) = &self.filter {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
        cx.notify();
    }

    /// O campo de busca (o texto de ajuda segue o idioma).
    fn filter_input(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        let hint = messages::SETTINGS_SEARCH.text();
        let filter = self.filter.get_or_insert_with(|| {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
            let changed = cx.subscribe(&input, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            });
            (input, hint, changed)
        });
        if filter.1 != hint {
            filter.1 = hint;
            filter
                .0
                .update(cx, |input, cx| input.set_placeholder(hint, window, cx));
        }
        filter.0.clone()
    }

    fn measure_cache(&mut self) {
        self.cache_bytes = self.dirs.as_ref().map(|dirs| {
            CLEARABLE_CACHE
                .iter()
                .map(|name| folder_bytes(&dirs.cache.join(name)))
                .sum()
        });
    }

    /// Apaga as pastas limpáveis do cache e mede de novo.
    fn clear_cache(&mut self, cx: &mut Context<Self>) {
        if let Some(dirs) = &self.dirs {
            for name in CLEARABLE_CACHE {
                let folder = dirs.cache.join(name);
                if let Err(error) = std::fs::remove_dir_all(&folder)
                    && error.kind() != std::io::ErrorKind::NotFound
                {
                    log::warn!("não foi possível limpar o cache {name}: {error}");
                }
            }
        }
        self.measure_cache();
        cx.notify();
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

    /// A qualidade do streaming: grava e o player resolve a próxima faixa
    /// já nela.
    fn set_quality(&mut self, quality: AudioQuality, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_tidal_quality(quality, dirs.as_ref()) {
                log::warn!("não foi possível gravar a qualidade: {error}");
            }
            cx.notify();
        });
        self.player
            .update(cx, |player, cx| player.set_quality(quality, cx));
    }

    /// O play report: grava e liga/desliga o envio no reporter.
    fn set_report(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_report_plays(enabled, dirs.as_ref()) {
                log::warn!("não foi possível gravar o play report: {error}");
            }
            cx.notify();
        });
        self.player
            .update(cx, |player, cx| player.set_report_plays(enabled, cx));
    }

    /// O crossfade em segundos: grava e manda ao motor na hora.
    fn set_crossfade(&mut self, secs: u32, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_crossfade_secs(secs, dirs.as_ref()) {
                log::warn!("não foi possível gravar o crossfade: {error}");
            }
            cx.notify();
        });
        self.player
            .update(cx, |player, cx| player.set_crossfade_secs(secs, cx));
    }

    /// O início com o sistema: grava e aplica na entrada XDG.
    fn set_autostart(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_autostart(enabled, dirs.as_ref()) {
                log::warn!("não foi possível gravar o autostart: {error}");
            }
            cx.notify();
        });
        // Nos testes a sincronização é pulada: ela escreveria a entrada
        // real de autostart da máquina (a persistência é o que se testa).
        #[cfg(not(test))]
        #[cfg(target_os = "linux")]
        if let Err(error) = desktop_platform::autostart::sync(enabled, true, "") {
            log::warn!("não foi possível aplicar o autostart: {error}");
        }
    }

    /// O buffer da saída: grava e reinicia o motor com a fila preservada.
    fn set_buffer(&mut self, ms: u32, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        let options = self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_audio_buffer_ms(ms, dirs.as_ref()) {
                log::warn!("não foi possível gravar o buffer: {error}");
            }
            cx.notify();
            settings.output_options()
        });
        self.player
            .update(cx, |player, cx| player.set_output_options(options, cx));
    }

    /// Soltar a placa exclusiva ao pausar: grava e reinicia o motor.
    fn set_release(&mut self, release: bool, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        let options = self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_release_on_pause(release, dirs.as_ref()) {
                log::warn!("não foi possível gravar a liberação da placa: {error}");
            }
            cx.notify();
            settings.output_options()
        });
        self.player
            .update(cx, |player, cx| player.set_output_options(options, cx));
    }

    /// O fundo do now playing: grava (a tela lê das configurações).
    fn set_background(&mut self, background: PlayerBackground, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_player_background(background, dirs.as_ref()) {
                log::warn!("não foi possível gravar o fundo: {error}");
            }
            cx.notify();
        });
    }

    /// A qualidade do streaming: um rádio por opção.
    fn quality(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let current = self.offline.settings.read(cx).tidal_quality;
        let options = [
            (
                "settings-quality-low",
                AudioQuality::Low,
                messages::QUALITY_LOW,
            ),
            (
                "settings-quality-high",
                AudioQuality::High,
                messages::QUALITY_HIGH,
            ),
            (
                "settings-quality-lossless",
                AudioQuality::Lossless,
                messages::QUALITY_LOSSLESS,
            ),
            (
                "settings-quality-max",
                AudioQuality::HiResLossless,
                messages::QUALITY_MAX,
            ),
        ]
        .map(|(id, quality, name)| {
            Radio::new(id)
                .label(name.text())
                .checked(current == quality)
                .on_click(cx.listener(move |this, _, _, cx| this.set_quality(quality, cx)))
        });
        v_flex()
            .w_full()
            .items_start()
            .gap(px(space::SCALE[3]))
            .child(label(
                messages::QUALITY.text(),
                Some(messages::QUALITY_HELP),
                tidal,
            ))
            .children(options)
            .into_any_element()
    }

    /// O crossfade: −/+ em passos de 1 s (0 desliga), com o valor à vista.
    fn crossfade(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let secs = self.offline.settings.read(cx).crossfade_secs;
        let value = if secs == 0 {
            messages::CROSSFADE_OFF.text().to_string()
        } else {
            messages::CROSSFADE_VALUE.fill(&[("secs", &secs)])
        };
        let down_name = if secs <= 1 {
            messages::CROSSFADE_OFF.text().to_string()
        } else {
            messages::CROSSFADE_VALUE.fill(&[("secs", &secs.saturating_sub(1))])
        };
        setting(
            messages::CROSSFADE.text(),
            Some(messages::CROSSFADE_HELP),
            h_flex()
                .gap(px(space::SCALE[2]))
                .child(
                    Button::new("settings-crossfade-down")
                        .label("-")
                        .accessibility_label(down_name)
                        .disabled(secs == 0)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_crossfade(secs.saturating_sub(1), cx)
                        })),
                )
                .child(
                    div()
                        .id("settings-crossfade-value")
                        .test_support()
                        .min_w(px(VALUE_MIN_WIDTH))
                        .child(
                            with_text_style(div().child(value), typography::PARAGRAPH_20)
                                .text_color(tidal.text_10),
                        ),
                )
                .child(
                    Button::new("settings-crossfade-up")
                        .label("+")
                        .accessibility_label(
                            messages::CROSSFADE_VALUE.fill(&[("secs", &MAX_CROSSFADE_SECS)]),
                        )
                        .disabled(secs >= MAX_CROSSFADE_SECS)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_crossfade(secs.saturating_add(1), cx)
                        })),
                ),
            tidal,
        )
    }

    /// O buffer da saída: −/+ em passos de 10 ms, com o valor à vista.
    fn buffer(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        const STEP_MS: u32 = 10;
        let ms = self.offline.settings.read(cx).audio_buffer_ms;
        setting(
            messages::BUFFER.text(),
            Some(messages::BUFFER_HELP),
            h_flex()
                .gap(px(space::SCALE[2]))
                .child(
                    Button::new("settings-buffer-down")
                        .label("-")
                        .accessibility_label(
                            messages::BUFFER_VALUE.fill(&[("ms", &ms.saturating_sub(STEP_MS))]),
                        )
                        .disabled(ms <= *AUDIO_BUFFER_MS_RANGE.start())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_buffer(ms.saturating_sub(STEP_MS), cx)
                        })),
                )
                .child(
                    div()
                        .id("settings-buffer-value")
                        .test_support()
                        .min_w(px(VALUE_MIN_WIDTH))
                        .child(
                            with_text_style(
                                div().child(messages::BUFFER_VALUE.fill(&[("ms", &ms)])),
                                typography::PARAGRAPH_20,
                            )
                            .text_color(tidal.text_10),
                        ),
                )
                .child(
                    Button::new("settings-buffer-up")
                        .label("+")
                        .accessibility_label(
                            messages::BUFFER_VALUE.fill(&[("ms", &ms.saturating_add(STEP_MS))]),
                        )
                        .disabled(ms >= *AUDIO_BUFFER_MS_RANGE.end())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_buffer(ms.saturating_add(STEP_MS), cx)
                        })),
                ),
            tidal,
        )
    }

    /// O fundo do now playing: um rádio por opção.
    fn background(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let current = self.offline.settings.read(cx).player_background;
        let options = [
            (
                "settings-background-blur",
                PlayerBackground::Blur,
                messages::BACKGROUND_BLUR,
            ),
            (
                "settings-background-color",
                PlayerBackground::Color,
                messages::BACKGROUND_COLOR,
            ),
        ]
        .map(|(id, background, name)| {
            Radio::new(id)
                .label(name.text())
                .checked(current == background)
                .on_click(cx.listener(move |this, _, _, cx| this.set_background(background, cx)))
        });
        v_flex()
            .w_full()
            .items_start()
            .gap(px(space::SCALE[3]))
            .child(label(
                messages::BACKGROUND.text(),
                Some(messages::BACKGROUND_HELP),
                tidal,
            ))
            .children(options)
            .into_any_element()
    }

    fn playback(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let switch = self.offline.clone();
        let content = ContentFilter::from_settings(self.offline.settings.read(cx));
        let report = self.offline.settings.read(cx).report_plays;
        let autostart = self.offline.settings.read(cx).autostart;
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
            .child(self.quality(tidal, cx))
            .child(setting(
                messages::REPORT_PLAYS.text(),
                Some(messages::REPORT_PLAYS_HELP),
                Switch::new("settings-report")
                    .accessibility_label(messages::REPORT_PLAYS.text())
                    .checked(report)
                    .on_click(cx.listener(move |this, on: &bool, _, cx| this.set_report(*on, cx))),
                tidal,
            ))
            .child(self.crossfade(tidal, cx))
            .child(setting(
                messages::AUTOSTART.text(),
                Some(messages::AUTOSTART_HELP),
                Switch::new("settings-autostart")
                    .accessibility_label(messages::AUTOSTART.text())
                    .checked(autostart)
                    .on_click(
                        cx.listener(move |this, on: &bool, _, cx| this.set_autostart(*on, cx)),
                    ),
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
        let release = self.offline.settings.read(cx).release_on_pause;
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
            .child(self.buffer(tidal, cx))
            .child(setting(
                messages::RELEASE.text(),
                Some(messages::RELEASE_HELP),
                Switch::new("settings-release")
                    .accessibility_label(messages::RELEASE.text())
                    .checked(release)
                    .on_click(cx.listener(move |this, on: &bool, _, cx| this.set_release(*on, cx))),
                tidal,
            ))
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

    /// O "Hide Uploads tab": escondido, a linha Upload sai da sidebar.
    fn set_hide_uploads(&mut self, hidden: bool, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        self.offline.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_hide_uploads_tab(hidden, dirs.as_ref()) {
                log::warn!("não foi possível gravar o hide uploads: {error}");
            }
            cx.notify();
        });
    }

    /// A aparência: o tema, o fundo do now playing e o Upload da sidebar.
    fn appearance_full(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let hidden = self.offline.settings.read(cx).hide_uploads_tab;
        v_flex()
            .w_full()
            .gap(px(space::SCALE[4]))
            .child(self.appearance(tidal, cx))
            .child(self.background(tidal, cx))
            .child(setting(
                messages::HIDE_UPLOADS.text(),
                Some(messages::HIDE_UPLOADS_HELP),
                Switch::new("settings-hide-uploads")
                    .accessibility_label(messages::HIDE_UPLOADS.text())
                    .checked(hidden)
                    .on_click(
                        cx.listener(move |this, on: &bool, _, cx| this.set_hide_uploads(*on, cx)),
                    ),
                tidal,
            ))
            .into_any_element()
    }

    fn storage(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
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
        let free = dirs.and_then(|dirs| available_space(&dirs.cache));
        let size = |id: &'static str, name: Message, bytes: Option<u64>| {
            setting(
                name.text(),
                None,
                div().id(id).test_support().child(
                    with_text_style(
                        div().child(bytes.map_or_else(
                            || messages::STORAGE_UNKNOWN.text().to_string(),
                            megabytes,
                        )),
                        typography::PARAGRAPH_20,
                    )
                    .text_color(tidal.text_10),
                ),
                tidal,
            )
        };
        v_flex()
            .w_full()
            .items_start()
            .gap(px(space::SCALE[4]))
            .children(folders)
            .child(size(
                "settings-cache-size",
                messages::CACHE_SIZE,
                self.cache_bytes,
            ))
            .child(size("settings-free-space", messages::FREE_SPACE, free))
            .child(setting(
                messages::CLEAR_CACHE.text(),
                Some(messages::CLEAR_CACHE_HELP),
                Button::new("settings-clear-cache")
                    .label(messages::CLEAR_CACHE.text())
                    .disabled(self.cache_bytes.unwrap_or(0) == 0)
                    .on_click(cx.listener(|this, _, _, cx| this.clear_cache(cx))),
                tidal,
            ))
            .child(
                Button::new("settings-open-downloads")
                    .label(messages::OPEN_DOWNLOADS.text())
                    .on_click(move |_, _, cx| {
                        router.update(cx, |router, cx| router.open(Route::Downloads, cx))
                    }),
            )
            .into_any_element()
    }

    /// A versão, as novidades, a checagem manual de update e os atalhos.
    fn about(&self, tidal: &Palette) -> AnyElement {
        let buttons = h_flex()
            .flex_wrap()
            .gap(px(space::SCALE[2]))
            .child(
                Button::new("settings-whats-new")
                    .label(messages::WHATS_NEW.text())
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(ShowWhatsNew), cx)),
            )
            .child(
                Button::new("settings-shortcuts")
                    .label(messages::KEYBOARD_SHORTCUTS.text())
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(ShowShortcuts), cx)),
            );
        v_flex()
            .w_full()
            .gap(px(space::SCALE[4]))
            .child(setting(
                format!("TidalGPUI {}", env!("CARGO_PKG_VERSION")),
                Some(messages::NOT_AFFILIATED),
                buttons,
                tidal,
            ))
            .into_any_element()
    }

    /// A origem das atualizações e a checagem manual (o módulo de updates
    /// não tem canal nem checagem automática).
    fn updates(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let source = self.offline.settings.read(cx).update_url.clone();
        v_flex()
            .w_full()
            .gap(px(space::SCALE[4]))
            .child(value_row(
                "settings-update-source",
                messages::UPDATE_SOURCE.text(),
                Some(messages::UPDATES_HELP),
                source.unwrap_or_else(|| messages::UPDATE_SOURCE_NONE.text().to_string()),
                tidal,
            ))
            .children(crate::updates::shared(cx).map(|updates| {
                h_flex().w_full().justify_end().child(update_controls(
                    "settings-check-updates",
                    "",
                    &updates,
                    tidal,
                    cx,
                ))
            }))
            .into_any_element()
    }

    /// A qualidade de vídeo: as opções do motor, só leitura (o player
    /// escolhe a que cabe na janela; não há ajuste para gravar).
    fn video(&self, tidal: &Palette) -> AnyElement {
        let options = VideoQuality::ALL.map(|quality| {
            Radio::new(format!("settings-video-{}", quality.label().to_lowercase()))
                .label(quality.label())
                .checked(quality == VideoQuality::default())
                .disabled(true)
        });
        v_flex()
            .w_full()
            .items_start()
            .gap(px(space::SCALE[3]))
            .child(label(
                messages::VIDEO_QUALITY.text(),
                Some(messages::VIDEO_QUALITY_HELP),
                tidal,
            ))
            .children(options)
            .into_any_element()
    }

    /// O proxy e os client ids do TIDAL, só leitura. Os ids aparecem só
    /// como "personalizado" ou "padrão": o valor (o segredo, sobretudo)
    /// não vai para a tela.
    fn advanced(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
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

    /// As seções de uma aba: o slug, o título e o conteúdo.
    fn sections_of(
        &self,
        tab: SettingsTab,
        tidal: &Palette,
        cx: &mut Context<Self>,
    ) -> Vec<(&'static str, Message, AnyElement)> {
        match tab {
            SettingsTab::General => vec![
                (
                    "appearance",
                    messages::APPEARANCE,
                    self.appearance_full(tidal, cx),
                ),
                ("language", messages::LANGUAGE, self.language(tidal, cx)),
                ("advanced", messages::ADVANCED, self.advanced(tidal, cx)),
            ],
            SettingsTab::Playback => vec![
                ("playback", messages::PLAYBACK, self.playback(tidal, cx)),
                ("audio", messages::AUDIO, self.audio(tidal, cx)),
                ("video", messages::VIDEO_QUALITY, self.video(tidal)),
            ],
            SettingsTab::Downloads => {
                vec![("storage", messages::STORAGE, self.storage(tidal, cx))]
            }
            SettingsTab::Account => vec![("account", messages::ACCOUNT, self.account(tidal, cx))],
            SettingsTab::About => vec![
                ("updates", messages::UPDATES, self.updates(tidal, cx)),
                ("about", messages::ABOUT, self.about(tidal)),
            ],
        }
    }

    /// A barra de abas com a busca à direita.
    fn tab_bar(
        &mut self,
        tidal: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let filter = self.filter_input(window, cx);
        let searching = !filter.read(cx).value().trim().is_empty();
        let selected = SettingsTab::ALL
            .iter()
            .position(|tab| *tab == self.tab)
            .filter(|_| !searching)
            .unwrap_or(usize::MAX);
        let tabs = SettingsTab::ALL.map(|tab| {
            Tab::new().child(
                div()
                    .id(format!("settings-tab-{}", tab.slug()))
                    .test_support()
                    .child(tab.title().text()),
            )
        });
        let view = cx.entity().downgrade();
        TabBar::new("settings-tabs")
            .underline()
            .selected_index(selected)
            .children(tabs)
            .on_click(move |index, window, cx| {
                if let Some(tab) = SettingsTab::ALL.get(*index).copied() {
                    let _ = view.update(cx, |view, cx| view.set_tab(tab, window, cx));
                }
            })
            .suffix(
                div()
                    .id("settings-filter")
                    .test_support()
                    .w(px(FILTER_WIDTH))
                    .child(
                        Input::new(&filter)
                            .id("settings-filter-input")
                            .prefix(
                                Icon::new(IconName::Search)
                                    .with_size(px(16.0))
                                    .text_color(tidal.text_30),
                            )
                            .cleanable(true),
                    ),
            )
            .into_any_element()
    }
}

/// Uma linha de leitura: o nome à esquerda e o valor à direita.
fn value_row(
    id: &'static str,
    name: &str,
    help: Option<Message>,
    value: String,
    tidal: &Palette,
) -> AnyElement {
    setting(
        name,
        help,
        div().id(id).test_support().child(
            with_text_style(div().child(value), typography::PARAGRAPH_20).text_color(tidal.text_10),
        ),
        tidal,
    )
}

/// Os bytes dos arquivos sob `folder` (0 se não existe).
fn folder_bytes(folder: &std::path::Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => folder_bytes(&entry.path()),
            Ok(kind) if kind.is_file() => entry.metadata().map_or(0, |meta| meta.len()),
            _ => 0,
        })
        .sum()
}

/// Um tamanho em MB com uma casa.
fn megabytes(bytes: u64) -> String {
    let size = format!("{:.1}", bytes as f64 / 1_000_000.0);
    messages::SIZE_MB.fill(&[("size", &size)])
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

/// O texto dobrado para a busca: minúsculo e sem acento, para "explicito"
/// casar "explícito".
fn fold_search(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ý' | 'ÿ' => 'y',
            'ç' => 'c',
            'ñ' => 'n',
            c => c,
        })
        .collect()
}

/// Os nomes e as ajudas das linhas de uma seção; espelha o que cada
/// construtor passa a `label`, `setting` e `value_row` (nomes de botão
/// contam como o nome da linha).
fn section_rows(tab: SettingsTab, slug: &str) -> &'static [Message] {
    match (tab, slug) {
        (SettingsTab::General, "appearance") => &[
            messages::THEME,
            messages::THEME_HELP,
            messages::BACKGROUND,
            messages::BACKGROUND_HELP,
            messages::HIDE_UPLOADS,
            messages::HIDE_UPLOADS_HELP,
        ],
        (SettingsTab::General, "language") => &[messages::LANGUAGE, messages::LANGUAGE_HELP],
        (SettingsTab::General, "advanced") => &[
            messages::ADVANCED_HELP,
            messages::PROXY,
            messages::CLIENT_ID,
            messages::CLIENT_SECRET,
            messages::PKCE_ID,
        ],
        (SettingsTab::Playback, "playback") => &[
            messages::OFFLINE_MODE,
            messages::OFFLINE_MODE_HELP,
            messages::ALLOW_EXPLICIT,
            messages::ALLOW_EXPLICIT_HELP,
            messages::ALLOW_AI,
            messages::ALLOW_AI_HELP,
            messages::QUALITY,
            messages::QUALITY_HELP,
            messages::REPORT_PLAYS,
            messages::REPORT_PLAYS_HELP,
            messages::CROSSFADE,
            messages::CROSSFADE_HELP,
            messages::AUTOSTART,
            messages::AUTOSTART_HELP,
            messages::BLOCKED,
            messages::BLOCKED_HELP,
        ],
        (SettingsTab::Playback, "audio") => &[
            messages::OUTPUT_DEVICE,
            messages::OUTPUT_DEVICE_HELP,
            messages::BUFFER,
            messages::BUFFER_HELP,
            messages::RELEASE,
            messages::RELEASE_HELP,
            messages::EQUALIZER,
            messages::EQUALIZER_HELP,
        ],
        (SettingsTab::Playback, "video") => {
            &[messages::VIDEO_QUALITY, messages::VIDEO_QUALITY_HELP]
        }
        (SettingsTab::Downloads, "storage") => &[
            messages::STORAGE_SETTINGS,
            messages::STORAGE_STATE,
            messages::STORAGE_CACHE,
            messages::CACHE_SIZE,
            messages::FREE_SPACE,
            messages::CLEAR_CACHE,
            messages::CLEAR_CACHE_HELP,
            messages::OPEN_DOWNLOADS,
        ],
        (SettingsTab::Account, "account") => &[messages::ACCOUNT_SIGNED_OUT, messages::LOG_OUT],
        (SettingsTab::About, "updates") => &[
            messages::UPDATE_SOURCE,
            messages::UPDATES_HELP,
            messages::CHECK_FOR_UPDATES,
        ],
        (SettingsTab::About, "about") => &[
            messages::NOT_AFFILIATED,
            messages::WHATS_NEW,
            messages::KEYBOARD_SHORTCUTS,
        ],
        _ => &[],
    }
}

/// Se a seção casa a busca: o título ou o nome ou a ajuda de uma linha.
fn section_matches(tab: SettingsTab, slug: &str, title: Message, needle: &str) -> bool {
    fold_search(title.text()).contains(needle)
        || section_rows(tab, slug)
            .iter()
            .any(|row| fold_search(row.text()).contains(needle))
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        let tab_bar = self.tab_bar(&tidal, window, cx);
        let query = self
            .filter
            .as_ref()
            .map(|(input, ..)| input.read(cx).value().trim().to_string())
            .unwrap_or_default();
        let needle = fold_search(&query);
        let sections: Vec<_> = if needle.is_empty() {
            self.sections_of(self.tab, &tidal, cx)
        } else {
            let mut found = Vec::new();
            for tab in SettingsTab::ALL {
                found.extend(
                    self.sections_of(tab, &tidal, cx)
                        .into_iter()
                        .filter(|(slug, title, _)| section_matches(tab, slug, *title, &needle)),
                );
            }
            found
        };
        let empty = sections.is_empty();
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
                .child(tab_bar)
                .children(
                    sections
                        .into_iter()
                        .map(|(slug, title, body)| section(slug, title, body, &tidal)),
                )
                .children(empty.then(|| {
                    div()
                        .id("settings-no-match")
                        .test_support()
                        .child(note(
                            messages::SETTINGS_NO_MATCH.fill(&[("term", &query)]),
                            &tidal,
                        ))
                        .into_any_element()
                })),
        )
    }
}
