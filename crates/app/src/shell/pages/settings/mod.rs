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
//! **Desvios do inventário** (d-conta §10–§23): proxy e client ids valem
//! na hora (o Aplicar refaz os clientes HTTP da sessão; Desligado e
//! Sistema aplicam sem pedir endereço); a qualidade de vídeo é gravada
//! nas configurações e no player. O equalizador mora na seção Áudio e
//! segue como rota própria.
//!
//! Cada seção mora num módulo próprio, um por aba: a moldura comum
//! (coluna, cartão, linha,
//! faixa de controle) está em [`common`].

pub(crate) mod about;
pub(crate) mod account;
pub(crate) mod advanced;
pub(crate) mod appearance;
pub(crate) mod audio;
pub(crate) mod common;
pub(crate) mod downloads;
pub(crate) mod equalizer;
pub(crate) mod playback;
pub(crate) mod storage;
pub(crate) mod updates;
pub(crate) mod video;
pub(crate) mod window;

pub(crate) use common::{COLUMN_WIDTH, label_owned, note, section, setting};

use desktop_platform::paths::AppDirs;
use gpui_kit::base::TestSupportExt;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{Icon, IconName, Sizable, v_flex};
use gpui_kit::{
    AnyElement, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, Styled, Subscription, Task, Window, div, px,
};

use crate::messages::{self, Message};
use crate::player::Player;
use crate::router::{Route, Router};
use crate::shell::audio_output::AudioOutputMenu;
use crate::shell::offline::OfflineSwitch;
use crate::shell::with_text_style;
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{space, typography};

use common::{FILTER_WIDTH, SECTION_GAP, fold_search, folder_bytes};
use storage::{CLEARABLE_CACHE, Sizes};

#[cfg(test)]
mod tests;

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
    /// Os tamanhos do Armazenamento, medidos fora da thread da UI (`None`
    /// = nunca medidos); cada campo `None` dentro ainda mede.
    sizes: Option<Sizes>,
    /// Cada medição é outra geração: a resposta atrasada é descartada.
    sizes_era: u64,
    /// A medição no ar.
    sizes_task: Option<Task<()>>,
    /// O plano da conta (o id do usuário e o tipo): `None` = ainda não
    /// pedido; `None` dentro = pedido sem resposta (offline ou falha).
    plan: Option<(u64, Option<String>)>,
    /// A leitura do plano no ar.
    plan_task: Option<Task<()>>,
    /// O Avançado aberto (o bloco recolhível) e o modo de proxy dele.
    advanced_open: bool,
    advanced_proxy: Option<crate::settings::ProxyMode>,
    /// Os campos do Avançado, criados ao abrir o bloco (preservam o
    /// digitado).
    advanced_inputs: Option<advanced::AdvancedInputs>,
    /// O segredo do cofre já lido (`None` = ainda não lido), se ele já foi
    /// para o campo e a tarefa que o lê.
    advanced_secret: Option<Option<String>>,
    advanced_secret_seeded: bool,
    advanced_secret_task: Option<Task<()>>,
    /// Os campos do last.fm (chave pública e segredo), criados no
    /// primeiro desenho da seção; o segredo nunca nasce preenchido.
    lastfm_key_input: Option<(Entity<InputState>, Subscription)>,
    lastfm_secret_input: Option<(Entity<InputState>, Subscription)>,
    /// O clique de Conectar sem chave/segredo pediu o aviso uma vez.
    lastfm_need_key: bool,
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
            sizes: None,
            sizes_era: 0,
            sizes_task: None,
            plan: None,
            plan_task: None,
            advanced_open: false,
            advanced_proxy: None,
            advanced_inputs: None,
            advanced_secret: None,
            advanced_secret_seeded: false,
            advanced_secret_task: None,
            lastfm_key_input: None,
            lastfm_secret_input: None,
            lastfm_need_key: false,
            _subscriptions,
        }
    }

    fn set_tab(&mut self, tab: SettingsTab, window: &mut Window, cx: &mut Context<Self>) {
        self.tab = tab;
        if tab == SettingsTab::Downloads && self.sizes.is_none() {
            self.measure_sizes(cx);
        }
        if let Some((input, ..)) = &self.filter {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
        cx.notify();
    }

    /// Abre os Ajustes na aba pedida (a pílula de qualidade da barra usa
    /// a Reprodução) e limpa a busca, como a troca de aba: um filtro velho
    /// não pode esconder a seção pedida.
    pub(crate) fn open_settings_tab(
        &mut self,
        tab: SettingsTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.router
            .update(cx, |router, cx| router.open(Route::Settings, cx));
        self.set_tab(tab, window, cx);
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

    /// Mede os tamanhos fora da thread da UI: a página abre com os lugares
    /// vazios e os números caem quando a conta termina.
    fn measure_sizes(&mut self, cx: &mut Context<Self>) {
        let Some(dirs) = self.dirs.clone() else {
            return;
        };
        self.sizes_era += 1;
        let era = self.sizes_era;
        self.sizes = Some(Sizes::default());
        let read = crate::runtime::spawn(async move {
            tokio::task::spawn_blocking(move || {
                let clearable = CLEARABLE_CACHE
                    .iter()
                    .map(|name| folder_bytes(&dirs.cache.join(name)))
                    .sum();
                // As capas vêm do próprio cache (bytes completos por
                // tipo); sem o global, mede a pasta como as outras.
                let covers = crate::image_cache::global()
                    .map(|cache| cache.usage().total_bytes())
                    .or_else(|| {
                        Some(folder_bytes(
                            &dirs.cache.join(crate::image_cache::COVER_CACHE_DIR),
                        ))
                    });
                Sizes {
                    config: Some(folder_bytes(&dirs.config)),
                    state: Some(folder_bytes(&dirs.state)),
                    cache: Some(folder_bytes(&dirs.cache)),
                    clearable: Some(clearable),
                    covers,
                }
            })
            .await
            .ok()
        });
        self.sizes_task = Some(cx.spawn(async move |this, cx| {
            let sizes = read.await.ok().flatten();
            let _ = this.update(cx, |this, cx| {
                this.sizes_task = None;
                if this.sizes_era == era
                    && let Some(sizes) = sizes
                {
                    this.sizes = Some(sizes);
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    /// Apaga as pastas limpáveis do cache e mede de novo (fora da UI: os
    /// lugares esvaziam até a conta terminar). As capas saem pelo cache
    /// (que leva os `.part` órfãos junto); sem o global, a pasta cai como
    /// as outras.
    fn clear_cache(&mut self, cx: &mut Context<Self>) {
        if let Some(dirs) = &self.dirs {
            for name in CLEARABLE_CACHE {
                if name == crate::image_cache::COVER_CACHE_DIR
                    && let Some(cache) = crate::image_cache::global()
                {
                    cache.clear();
                    continue;
                }
                let folder = dirs.cache.join(name);
                if let Err(error) = std::fs::remove_dir_all(&folder)
                    && error.kind() != std::io::ErrorKind::NotFound
                {
                    log::warn!("não foi possível limpar o cache {name}: {error}");
                }
            }
        }
        self.measure_sizes(cx);
    }

    /// As seções de uma aba: o slug, o título e o conteúdo.
    fn sections_of(
        &mut self,
        tab: SettingsTab,
        tidal: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<(&'static str, Message, AnyElement)> {
        match tab {
            SettingsTab::General => vec![
                (
                    "appearance",
                    messages::APPEARANCE,
                    self.appearance_full(tidal, cx),
                ),
                ("window", messages::WINDOW, self.window(tidal, cx)),
                (
                    "advanced",
                    messages::ADVANCED,
                    self.advanced(tidal, window, cx),
                ),
            ],
            SettingsTab::Playback => vec![
                (
                    "quality",
                    messages::QUALITY_SECTION,
                    self.quality(tidal, cx),
                ),
                ("content", messages::CONTENT, self.content(tidal, cx)),
                ("video", messages::VIDEO_QUALITY, self.video(tidal, cx)),
                (
                    "playback",
                    messages::PLAYBACK_COMPUTER,
                    self.playback(tidal, cx),
                ),
                ("lastfm", messages::LASTFM, self.lastfm(tidal, window, cx)),
                ("audio", messages::AUDIO, self.audio(tidal, cx)),
            ],
            SettingsTab::Downloads => vec![
                ("downloads", messages::DOWNLOADS, self.downloads(tidal, cx)),
                ("storage", messages::STORAGE, self.storage(tidal, cx)),
            ],
            SettingsTab::Account => vec![("account", messages::ACCOUNT, self.account(tidal, cx))],
            SettingsTab::About => vec![
                ("about", messages::ABOUT, self.about(tidal)),
                ("updates", messages::UPDATES, self.updates(tidal, cx)),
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
            messages::ZOOM,
            messages::ZOOM_HELP,
            messages::LANGUAGE,
            messages::LANGUAGE_HELP,
            messages::CUSTOM_TITLEBAR,
            messages::CUSTOM_TITLEBAR_HELP,
            messages::ANIMATED_COVERS,
            messages::ANIMATED_COVERS_HELP,
            messages::SHOW_METADATA,
            messages::SHOW_METADATA_HELP,
            messages::HIDE_UPLOADS,
            messages::HIDE_UPLOADS_HELP,
            messages::SHOW_COLLECTION,
            messages::SHOW_COLLECTION_HELP,
        ],
        (SettingsTab::General, "window") => &[
            messages::KEEP_PLAYING,
            messages::KEEP_PLAYING_HELP,
            messages::AUTOSTART,
            messages::AUTOSTART_HELP,
            messages::START_MINIMIZED,
            messages::START_MINIMIZED_HELP,
        ],
        (SettingsTab::General, "advanced") => &[
            messages::ADVANCED_EDIT_HELP,
            messages::ADVANCED_EDIT,
            messages::ADVANCED_DONE,
            messages::PROXY,
            messages::PROXY_OFF,
            messages::PROXY_SYSTEM,
            messages::PROXY_MODE_HTTP,
            messages::PROXY_MODE_SOCKS,
            messages::PROXY_HOST,
            messages::PROXY_PORT,
            messages::PROXY_USERNAME,
            messages::PROXY_APPLY,
            messages::CLIENT_ID,
            messages::CLIENT_SECRET,
            messages::ADVANCED_SECRET_CHANGED,
            messages::ADVANCED_SECRET_EMPTY,
            messages::PKCE_ID,
            messages::VALUE_CUSTOM,
            messages::VALUE_BUILT_IN,
            messages::GPU_DISCRETE,
            messages::GPU_DISCRETE_HELP,
        ],
        (SettingsTab::Playback, "quality") => &[
            messages::QUALITY,
            messages::QUALITY_HELP,
            messages::QUALITY_LOW_DETAIL,
            messages::QUALITY_HIGH_DETAIL,
            messages::QUALITY_LOSSLESS_DETAIL,
            messages::QUALITY_MAX_DETAIL,
            messages::ADAPTIVE_STREAMING,
            messages::ADAPTIVE_STREAMING_HELP,
        ],
        (SettingsTab::Playback, "content") => &[
            messages::ALLOW_EXPLICIT,
            messages::ALLOW_EXPLICIT_HELP,
            messages::ALLOW_AI,
            messages::ALLOW_AI_HELP,
            messages::BLOCKED,
            messages::BLOCKED_HELP,
        ],
        (SettingsTab::Playback, "playback") => &[
            messages::NORMALIZE_VOLUME,
            messages::NORMALIZE_VOLUME_HELP,
            messages::AUTOPLAY,
            messages::AUTOPLAY_HELP,
            messages::GAPLESS,
            messages::GAPLESS_HELP,
            messages::REPORT_PLAYS,
            messages::REPORT_PLAYS_HELP,
            messages::CROSSFADE,
            messages::CROSSFADE_HELP,
        ],
        (SettingsTab::Playback, "lastfm") => &[
            messages::LASTFM,
            messages::LASTFM_HELP,
            messages::LASTFM_ENABLE,
            messages::LASTFM_ENABLE_HELP,
            messages::LASTFM_KEY,
            messages::LASTFM_KEY_HELP,
            messages::LASTFM_SECRET,
            messages::LASTFM_SECRET_HELP,
            messages::LASTFM_SECRET_SET,
            messages::LASTFM_PASTE,
            messages::LASTFM_CLEAR,
            messages::LASTFM_CONNECT,
            messages::LASTFM_DISCONNECT,
            messages::LASTFM_CONNECTED,
            messages::LASTFM_NEED_KEY,
            messages::LASTFM_FAILED,
        ],
        (SettingsTab::Playback, "audio") => &[
            messages::OUTPUT_DEVICE,
            messages::OUTPUT_DEVICE_HELP,
            messages::BIT_PERFECT,
            messages::BIT_PERFECT_HELP,
            messages::BUFFER,
            messages::BUFFER_HELP,
            messages::RELEASE,
            messages::RELEASE_HELP,
            messages::EQUALIZER,
            messages::EQUALIZER_HELP,
            messages::EQ_BANDS,
            messages::EQ_PREAMP,
            messages::EQ_PRESETS,
            messages::EQ_PRESET_FLAT,
            messages::EQ_PRESET_BASS_BOOST,
            messages::EQ_PRESET_TREBLE_BOOST,
            messages::EQ_PRESET_VOCAL,
            messages::EQ_PRESET_LOUDNESS,
            messages::EQ_AUTOEQ,
            messages::EQ_AUTOEQ_HELP,
            messages::EQ_CUSTOM,
            messages::EQ_RESET,
        ],
        (SettingsTab::Playback, "video") => {
            &[messages::VIDEO_QUALITY, messages::VIDEO_QUALITY_HELP]
        }
        (SettingsTab::Downloads, "downloads") => &[
            messages::OFFLINE_MODE,
            messages::OFFLINE_MODE_HELP,
            messages::DOWNLOAD_QUALITY,
            messages::DOWNLOAD_QUALITY_HELP,
            messages::DOWNLOAD_QUALITY_SAME,
            messages::DOWNLOAD_METERED,
            messages::DOWNLOAD_METERED_HELP,
            messages::DOWNLOADS_AT_ONCE,
            messages::DOWNLOADS_AT_ONCE_HELP,
            messages::REMOVE_ALL_DOWNLOADS,
            messages::REMOVE_ALL,
        ],
        (SettingsTab::Downloads, "storage") => &[
            messages::STORAGE_SETTINGS,
            messages::STORAGE_STATE,
            messages::STORAGE_CACHE,
            messages::CACHE_SIZE,
            messages::FREE_SPACE,
            messages::AUDIO_CACHE,
            messages::AUDIO_CACHE_HELP,
            messages::AUDIO_CACHE_SIZE,
            messages::AUDIO_CACHE_SIZE_HELP,
            messages::AUDIO_CACHE_4GB,
            messages::AUDIO_CACHE_1GB,
            messages::AUDIO_CACHE_512MB,
            messages::CLEAR_CACHE,
            messages::CLEAR_CACHE_HELP,
            messages::OPEN_DOWNLOADS,
        ],
        (SettingsTab::Account, "account") => &[
            messages::STATUS_ONLINE,
            messages::STATUS_OFFLINE,
            messages::RECONNECT,
            messages::ACCOUNT_SIGNED_OUT,
            messages::ACCOUNT_PLAN_HIFI,
            messages::ACCOUNT_PLAN_HIFI_PLUS,
            messages::ACCOUNT_PLAN_PREMIUM,
            messages::ACCOUNT_PLAN_FREE,
            messages::ACCOUNT_PLAN_OTHER,
            messages::LOG_OUT,
        ],
        (SettingsTab::About, "updates") => &[
            messages::UPDATE_SOURCE,
            messages::UPDATES_HELP,
            messages::CHECK_FOR_UPDATES,
        ],
        (SettingsTab::About, "about") => &[
            messages::NOT_AFFILIATED,
            messages::WHATS_NEW,
            messages::KEYBOARD_SHORTCUTS,
            messages::SOURCE_CODE,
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
            self.sections_of(self.tab, &tidal, window, cx)
        } else {
            let mut found = Vec::new();
            for tab in SettingsTab::ALL {
                found.extend(
                    self.sections_of(tab, &tidal, window, cx)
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
                .child(
                    v_flex().w_full().gap(px(SECTION_GAP)).children(
                        sections
                            .into_iter()
                            .map(|(slug, title, body)| section(slug, title, body, &tidal)),
                    ),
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
