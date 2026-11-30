//! A página de rádio (Task 12): a estação do TIDAL para uma faixa ou um
//! artista (`Route::Radio`).
//!
//! Como no TidalFast, a rádio é a mistura que o TIDAL faz na hora: a página
//! guarda as faixas que recebeu e o Play toca exatamente elas, com a estação
//! (`tidal:station:<seed>`) como contexto — a fila passa a nomear a rádio e
//! o fim natural continua nela (o motor já emenda estações). Recarregar pede
//! uma mistura nova, mas a página mostra as antigas até a nova chegar (uma
//! falha no refresh mantém as antigas e avisa em linha).
//!
//! Herói: kind "Radio", nome "{nome da semente} Radio", byline "Based on
//! this track/artist" ligando a página da semente (faixa não tem página: o
//! texto fica sem link), capa da semente, contagem + duração. "Save as
//! playlist" abre o diálogo de criar com o nome da estação e as faixas
//! mostradas, na ordem delas.

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Disableable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, AppContext, Context, Div, Entity, InteractiveElement, IntoElement,
    ParentElement, Render, StatefulInteractiveElement, Styled, Subscription, Task, Window, div, px,
};
use tidalgpui_model as model;

use super::cards::hero_image;
use super::header;
use super::track_table::{TableConfig, TableLayout, TableSource, TrackTable, format_duration};
use crate::error_text::api_error_text;
use crate::messages;
use crate::player::Player;
use crate::router::{RadioSeed, Route, Router};
use crate::session::Session;
use crate::shell::{dialogs, icon, with_text_style};
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{space, typography};

/// Teto da coluna da página (como a Home e o álbum).
const PAGE_CAP: f32 = 1500.0;
/// A capa do herói (tamanho válido do TIDAL).
const HERO_COVER: f32 = 320.0;
/// Quantas faixas a estação pede (`tracks/{id}/radio?limit`, artistas idem).
const STATION_LIMIT: u32 = 50;

/// O uri da estação para a semente (`tidal:station:<seed>`): é o contexto
/// que o Play entrega ao motor ("Playing from" nomeia a rádio).
pub fn station_uri(seed: &RadioSeed) -> String {
    format!("tidal:station:{}", seed.encode())
}

/// O nome da estação: "{nome da semente} Radio".
pub fn station_title(seed_name: &str) -> String {
    messages::STATION_TITLE.fill(&[("name", &seed_name)])
}

/// O estado puro da página (o seam dos testes): guarda as faixas que mostra
/// enquanto a mistura nova não chega.
#[derive(Debug, Clone, PartialEq)]
pub struct RadioPageState {
    pub tracks: Vec<model::Track>,
    pub refreshing: bool,
    pub generation: u64,
}

impl RadioPageState {
    pub fn fresh(tracks: Vec<model::Track>, generation: u64) -> Self {
        Self {
            tracks,
            refreshing: false,
            generation,
        }
    }

    /// Começa o refresh: mantém as faixas antigas na tela. Devolve `false`
    /// quando não há o que manter (a página carrega do zero).
    pub fn start_reload(&mut self) -> bool {
        if self.tracks.is_empty() {
            return false;
        }
        self.refreshing = true;
        true
    }

    /// A mistura nova chegou: só entra se for da geração pedida (resposta
    /// atrasada nunca desfaz a navegação). Devolve `true` quando aplicou.
    pub fn apply_new(&mut self, generation: u64, tracks: Vec<model::Track>) -> bool {
        if generation != self.generation {
            return false;
        }
        self.tracks = tracks;
        self.refreshing = false;
        true
    }

    /// O refresh falhou: as antigas ficam, o aviso é em linha.
    pub fn apply_failed(&mut self, generation: u64) -> bool {
        if generation != self.generation {
            return false;
        }
        self.refreshing = false;
        true
    }
}

/// O que a página mostra: carregando, pronta ou falhou (com o aviso legível;
/// falha de rede vira o estado vazio offline).
enum RadioData {
    Loading,
    Ready {
        seed_name: String,
        seed_cover: Option<String>,
        page: RadioPageState,
        refresh_error: Option<String>,
    },
    Failed {
        notice: String,
        offline: bool,
    },
}

/// A página de rádio, despachada em `Route::Radio`.
pub struct RadioView {
    session: Entity<Session>,
    router: Entity<Router>,
    player: Entity<Player>,
    /// A tabela das faixas da estação (lista própria, forma virtualizada).
    table: Entity<TrackTable>,
    state: RadioData,
    /// A semente cujos dados estão na tela (ou em voo).
    seed_key: Option<String>,
    /// A geração da busca em voo (resposta atrasada é descartada).
    era: u64,
    _tasks: Vec<Task<()>>,
    _router: Subscription,
    _session: Subscription,
    _table: Subscription,
    /// Onde a linha de ações termina (a barra fixa depende dela).
    header_end: header::HeaderEnd,
}

/// Os ids dos botões da linha de ações: a do cabeçalho e a da barra fixa.
#[derive(Clone, Copy)]
struct RadioIds {
    play: &'static str,
    reload: &'static str,
    save: &'static str,
}

const HEADER_IDS: RadioIds = RadioIds {
    play: "radio-play",
    reload: "radio-reload",
    save: "radio-save",
};
const STICKY_IDS: RadioIds = RadioIds {
    play: "radio-sticky-play",
    reload: "radio-sticky-reload",
    save: "radio-sticky-save",
};

/// Os botões da página; sem faixas o Play fica desligado e não há o que
/// salvar.
fn action_row(view: Entity<RadioView>, loaded: bool, ids: RadioIds) -> Div {
    let (play, reload, save) = (view.clone(), view.clone(), view);
    h_flex()
        .items_center()
        .gap(px(space::SCALE[3]))
        .child(
            Button::new(ids.play)
                .primary()
                .label(messages::PLAY.text())
                .icon(icon("play-filled", 14.0))
                .disabled(!loaded)
                .on_click(move |_, _, cx| play.update(cx, |view, cx| view.play(cx))),
        )
        .child(
            Button::new(ids.reload)
                .ghost()
                .label(messages::RELOAD.text())
                .icon(icon("refresh", 14.0))
                .on_click(move |_, _, cx| reload.update(cx, |view, cx| view.reload(cx))),
        )
        .when(loaded, |actions| {
            actions.child(
                Button::new(ids.save)
                    .ghost()
                    .label(messages::SAVE_AS_PLAYLIST.text())
                    .icon(icon("circle-plus", 14.0))
                    .on_click(move |_, window, cx| {
                        save.update(cx, |view, cx| view.save(window, cx))
                    }),
            )
        })
}

impl RadioView {
    /// O fim medido da linha de ações.
    pub fn header_end(&self) -> &header::HeaderEnd {
        &self.header_end
    }

    /// A barra fixa da estação (o nome e as ações), com ela carregada.
    pub fn sticky(&self, view: Entity<Self>) -> Option<header::Sticky> {
        let RadioData::Ready {
            seed_name, page, ..
        } = &self.state
        else {
            return None;
        };
        Some(header::Sticky {
            title: station_title(seed_name),
            cover: None,
            byline: String::new(),
            actions: action_row(view, !page.tracks.is_empty(), STICKY_IDS).into_any_element(),
        })
    }

    pub fn new(
        session: Entity<Session>,
        router: Entity<Router>,
        pages: Entity<crate::pages::store::Pages>,
        player: Entity<Player>,
        cx: &mut Context<Self>,
    ) -> Self {
        let table = cx.new(|cx| {
            TrackTable::new(
                pages,
                player.clone(),
                router.clone(),
                TableSource::Owned,
                TableConfig {
                    prefix: "radio",
                    layout: TableLayout::Virtual,
                    covers: true,
                    number_with_cover: false,
                    row_cap: None,
                },
                cx,
            )
        });
        let _router = cx.observe(&router, |this, _, cx| this.route_changed(cx));
        let _session = cx.observe(&session, |this, _, cx| this.route_changed(cx));
        let _table = cx.observe(&table, |_, _, cx| cx.notify());
        let mut this = Self {
            session,
            router,
            player,
            table,
            state: RadioData::Loading,
            seed_key: None,
            era: 0,
            _tasks: Vec::new(),
            _router,
            _session,
            _table,
            header_end: header::HeaderEnd::default(),
        };
        this.route_changed(cx);
        this
    }

    /// A semente da rota corrente, quando a rota é a rádio.
    fn route_seed(&self, cx: &App) -> Option<RadioSeed> {
        match self.router.read(cx).current() {
            Route::Radio(seed) => Some(seed.clone()),
            _ => None,
        }
    }

    /// A rota mudou: a semente nova carrega; a corrente pronta fica.
    fn route_changed(&mut self, cx: &mut Context<Self>) {
        let Some(seed) = self.route_seed(cx) else {
            return;
        };
        if self.seed_key.as_deref() == Some(seed.encode().as_str()) {
            return;
        }
        self.seed_key = Some(seed.encode());
        self.load(seed, cx);
    }

    /// Carrega a semente do zero (nome, capa e as faixas da estação).
    fn load(&mut self, seed: RadioSeed, cx: &mut Context<Self>) {
        let Some(api) = self.session.read(cx).api() else {
            return;
        };
        self.era = self.era.wrapping_add(1);
        let era = self.era;
        self.state = RadioData::Loading;
        let task = cx.spawn(async move |this, cx| {
            let result = crate::runtime::spawn(async move {
                let (name, cover) = match &seed {
                    RadioSeed::Track(id) => {
                        let track = api.track(*id).await?;
                        let cover = track
                            .album
                            .as_ref()
                            .and_then(|album| album.cover.as_ref())
                            .map(super::cards::cover_url);
                        (track.title.clone(), cover)
                    }
                    RadioSeed::Artist(id) => {
                        let artist = api.artist(*id).await?;
                        let cover = artist.picture.as_ref().map(super::cards::cover_url);
                        (artist.name.clone(), cover)
                    }
                };
                let tracks = match &seed {
                    RadioSeed::Track(id) => api.track_radio(*id, STATION_LIMIT).await?,
                    RadioSeed::Artist(id) => api.artist_radio(*id, STATION_LIMIT).await?,
                };
                Ok::<_, tidalgpui_tidal::error::ApiError>((name, cover, tracks))
            })
            .await;
            let _ = this.update(cx, |view, cx| {
                if view.era != era {
                    return;
                }
                view.state = match result {
                    Ok(Ok((name, cover, tracks))) => {
                        view.table.update(cx, |table, cx| {
                            table.set_owned(tracks.clone(), cx);
                        });
                        RadioData::Ready {
                            seed_name: name,
                            seed_cover: cover,
                            page: RadioPageState::fresh(tracks, era),
                            refresh_error: None,
                        }
                    }
                    Ok(Err(error)) => RadioData::Failed {
                        offline: matches!(error, tidalgpui_tidal::error::ApiError::Network(_)),
                        notice: api_error_text(&error),
                    },
                    Err(_) => RadioData::Failed {
                        notice: messages::RADIO_CRASHED.text().into(),
                        offline: false,
                    },
                };
                cx.notify();
            });
        });
        self._tasks.push(task);
    }

    /// Recarrega a estação mantendo as antigas até a nova chegar.
    fn reload(&mut self, cx: &mut Context<Self>) {
        let ready = matches!(self.state, RadioData::Ready { .. });
        if !ready {
            let seed = self.route_seed(cx);
            if let Some(seed) = seed {
                self.load(seed, cx);
            }
            return;
        };
        let Some(seed) = self.route_seed(cx) else {
            return;
        };
        let Some(api) = self.session.read(cx).api() else {
            return;
        };
        // Marca o refresh e mantém as faixas na tela.
        let era = {
            self.era = self.era.wrapping_add(1);
            self.era
        };
        if let RadioData::Ready { page, .. } = &mut self.state {
            page.generation = era;
            page.start_reload();
        }
        let task = cx.spawn(async move |this, cx| {
            let result = crate::runtime::spawn(async move {
                match &seed {
                    RadioSeed::Track(id) => api.track_radio(*id, STATION_LIMIT).await,
                    RadioSeed::Artist(id) => api.artist_radio(*id, STATION_LIMIT).await,
                }
            })
            .await;
            let _ = this.update(cx, |view, cx| {
                if view.era != era {
                    return;
                }
                match result {
                    Ok(Ok(tracks)) => {
                        view.table.update(cx, |table, cx| {
                            table.set_owned(tracks.clone(), cx);
                        });
                        if let RadioData::Ready {
                            page,
                            refresh_error,
                            ..
                        } = &mut view.state
                        {
                            page.apply_new(era, tracks);
                            *refresh_error = None;
                        }
                    }
                    Ok(Err(error)) => {
                        if let RadioData::Ready {
                            page,
                            refresh_error,
                            ..
                        } = &mut view.state
                        {
                            page.apply_failed(era);
                            *refresh_error = Some(api_error_text(&error));
                        }
                    }
                    Err(_) => {
                        if let RadioData::Ready {
                            page,
                            refresh_error,
                            ..
                        } = &mut view.state
                        {
                            page.apply_failed(era);
                            *refresh_error = Some(messages::RADIO_CRASHED.text().into());
                        }
                    }
                }
                cx.notify();
            });
        });
        self._tasks.push(task);
    }

    /// Toca a estação como contexto: as faixas que a página mostra, com o
    /// `station` como `context_uri` (a fila nomeia a rádio e continua nela).
    fn play(&mut self, cx: &mut Context<Self>) {
        let Some(seed) = self.route_seed(cx) else {
            return;
        };
        let tracks = match &self.state {
            RadioData::Ready { page, .. } => page.tracks.clone(),
            _ => Vec::new(),
        };
        if tracks.is_empty() {
            return;
        }
        let station = station_uri(&seed);
        self.player
            .update(cx, |player, cx| player.play_station(station, &tracks, cx));
    }

    /// Abre "Create playlist" com a estação que a página mostra.
    fn save(&self, window: &mut Window, cx: &mut Context<Self>) {
        let RadioData::Ready {
            seed_name, page, ..
        } = &self.state
        else {
            return;
        };
        let name = station_title(seed_name);
        let tracks = page.tracks.iter().map(|track| track.id).collect();
        dialogs::show(dialogs::Request::Create { name, tracks }, window, cx);
    }

    /// O "tentar de novo" do aviso de falha.
    fn retry(&mut self, cx: &mut Context<Self>) {
        if let Some(seed) = self.route_seed(cx) {
            self.load(seed, cx);
        }
    }

    fn hero(
        &self,
        seed_name: Option<&str>,
        seed_cover: Option<&str>,
        count: usize,
        duration_secs: u32,
        tidal: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let title = seed_name
            .map(station_title)
            .unwrap_or_else(|| messages::RADIO.text().to_string());
        let seed = self.route_seed(cx);
        let mut byline = h_flex().items_center().gap(px(space::SCALE[1]));
        if let Some(seed) = seed {
            let (label, route) = match &seed {
                RadioSeed::Track(_) => (messages::BASED_ON_TRACK.text().to_string(), None),
                RadioSeed::Artist(id) => (
                    messages::BASED_ON_ARTIST.text().to_string(),
                    Some(Route::Artist(*id)),
                ),
            };
            if let Some(route) = route {
                let router = self.router.clone();
                byline = byline.child(
                    div()
                        .id("radio-byline")
                        .test_support()
                        .cursor_pointer()
                        .text_color(tidal.accent)
                        .hover(|style| style.underline())
                        .on_click(move |_, _, cx| {
                            router.update(cx, |router, cx| router.open(route.clone(), cx));
                        })
                        .child(with_text_style(
                            div().child(label),
                            typography::PARAGRAPH_20,
                        )),
                );
            } else {
                byline = byline.child(
                    div()
                        .id("radio-byline")
                        .test_support()
                        .child(with_text_style(
                            div().child(label),
                            typography::PARAGRAPH_20,
                        ))
                        .text_color(tidal.text_30),
                );
            }
        }
        h_flex()
            .id("radio-hero")
            .test_support()
            .w_full()
            .items_end()
            .gap(px(space::SCALE[6]))
            .child(hero_image(
                &seed_cover.map(str::to_string),
                HERO_COVER,
                false,
                tidal,
            ))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(space::SCALE[2]))
                    .child(
                        with_text_style(
                            div().child(messages::RADIO.text()),
                            typography::PARAGRAPH_20,
                        )
                        .text_color(tidal.text_30),
                    )
                    .child(
                        with_text_style(div().child(title), typography::PAGE_TITLE)
                            .text_color(tidal.text_10),
                    )
                    .child(byline)
                    .child(
                        with_text_style(
                            div().child(messages::TRACKS_DURATION.fill(
                                count as u64,
                                &[("duration", &format_duration(duration_secs))],
                            )),
                            typography::PARAGRAPH_20,
                        )
                        .text_color(tidal.text_30),
                    ),
            )
            .into_any_element()
    }

    fn actions(&self, loaded: bool, cx: &mut Context<Self>) -> AnyElement {
        let row = action_row(cx.entity(), loaded, HEADER_IDS)
            .id("radio-actions")
            .test_support()
            .w_full()
            .flex_wrap()
            .pt(px(space::SCALE[4]));
        header::measured(row, &self.header_end).into_any_element()
    }
}

impl Render for RadioView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        let body: AnyElement = match &self.state {
            RadioData::Loading => v_flex()
                .id("radio-loading")
                .test_support()
                .w_full()
                .gap(px(space::SCALE[4]))
                .child(self.hero(None, None, 0, 0, &tidal, cx))
                .child(self.actions(false, cx))
                .child(
                    with_text_style(
                        div().child(messages::LOADING_STATION.text()),
                        typography::PARAGRAPH_20,
                    )
                    .text_color(tidal.text_30),
                )
                .into_any_element(),
            RadioData::Failed { notice, offline } => {
                if *offline {
                    v_flex()
                        .id("radio-offline")
                        .test_support()
                        .w_full()
                        .items_center()
                        .gap(px(space::SCALE[4]))
                        .py(px(space::SCALE[11]))
                        .child(icon("wifi-off", 48.0).text_color(tidal.text_30))
                        .child(
                            with_text_style(
                                div().child(messages::OFFLINE_TITLE.text()),
                                typography::HEADING_20,
                            )
                            .text_color(tidal.text_10),
                        )
                        .child(
                            with_text_style(
                                div().child(messages::STATION_OFFLINE.text()),
                                typography::PARAGRAPH_20,
                            )
                            .text_color(tidal.text_30),
                        )
                        .into_any_element()
                } else {
                    v_flex()
                        .id("radio-failed")
                        .test_support()
                        .w_full()
                        .items_center()
                        .gap(px(space::SCALE[3]))
                        .py(px(space::SCALE[10]))
                        .child(
                            with_text_style(div().child(notice.clone()), typography::PARAGRAPH_20)
                                .text_color(tidal.text_20),
                        )
                        .child(
                            Button::new("radio-retry")
                                .ghost()
                                .label(messages::TRY_AGAIN.text())
                                .on_click(cx.listener(|this, _, _, cx| this.retry(cx))),
                        )
                        .into_any_element()
                }
            }
            RadioData::Ready {
                seed_name,
                seed_cover,
                page,
                refresh_error,
            } => {
                let duration: u32 = page.tracks.iter().map(|track| track.duration_secs).sum();
                let mut column = v_flex()
                    .id("radio-page-body")
                    .w_full()
                    .gap(px(space::SCALE[4]))
                    .child(self.hero(
                        Some(seed_name),
                        seed_cover.as_deref(),
                        page.tracks.len(),
                        duration,
                        &tidal,
                        cx,
                    ))
                    .child(self.actions(!page.tracks.is_empty(), cx));
                if page.refreshing {
                    column = column.child(
                        with_text_style(
                            div()
                                .id("radio-refreshing")
                                .test_support()
                                .child(messages::REFRESHING_STATION.text()),
                            typography::PARAGRAPH_20,
                        )
                        .text_color(tidal.text_30),
                    );
                }
                if let Some(error) = refresh_error {
                    column = column.child(
                        with_text_style(
                            div()
                                .id("radio-refresh-failed")
                                .test_support()
                                .child(error.clone()),
                            typography::PARAGRAPH_20,
                        )
                        .text_color(tidal.text_20),
                    );
                }
                column = column.child(self.table.clone());
                column.into_any_element()
            }
        };
        v_flex()
            .id("radio-page")
            .test_support()
            .w_full()
            .max_w(px(PAGE_CAP))
            .mx_auto()
            .pt(px(space::SCALE[6]))
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Duration;

    use audio_out::{Output, OutputError, OutputFactory};
    use desktop_platform::secrets::{MemoryStore, SecretStore};
    use gpui_kit::{AppContext, TestAppContext};
    use tidalgpui_engine::{Fetch, FetchError};
    use tidalgpui_model::{ArtistId, ArtistRef, TrackId};

    fn track(id: u64, title: &str) -> model::Track {
        model::Track {
            id: TrackId(id),
            title: title.into(),
            version: None,
            duration_secs: 200,
            track_number: 1,
            volume_number: 1,
            explicit: false,
            ai: false,
            artists: vec![ArtistRef {
                id: ArtistId(8847),
                name: "Daft Punk".into(),
                picture: None,
            }],
            album: None,
            quality: None,
            streamable: true,
            isrc: None,
        }
    }

    #[test]
    fn station_naming_and_uri() {
        assert_eq!(station_title("Discovery"), "Discovery Radio");
        assert_eq!(
            station_uri(&RadioSeed::Track(TrackId(7))),
            "tidal:station:track:7"
        );
        assert_eq!(
            station_uri(&RadioSeed::Artist(ArtistId(8847))),
            "tidal:station:artist:8847"
        );
    }

    /// O reload mantém as antigas até a nova chegar; geração velha não entra;
    /// falha no refresh mantém as antigas.
    #[test]
    fn radio_reload_keeps_old_until_new() {
        let old = vec![track(1, "Old A"), track(2, "Old B")];
        let new = vec![track(3, "New A")];
        let mut page = RadioPageState::fresh(old.clone(), 1);
        assert!(page.start_reload());
        assert!(page.refreshing);
        assert_eq!(page.tracks, old);
        // Resposta atrasada de outra geração não desfaz nada.
        assert!(!page.apply_new(0, new.clone()));
        assert_eq!(page.tracks, old);
        assert!(page.refreshing);
        // A nova entra e o refresh termina.
        assert!(page.apply_new(1, new.clone()));
        assert_eq!(page.tracks, new);
        assert!(!page.refreshing);
        // Falha no refresh mantém as antigas.
        page.start_reload();
        assert!(page.apply_failed(1));
        assert_eq!(page.tracks, new);
        assert!(!page.refreshing);
        // Sem faixas não há o que manter: carrega do zero.
        let mut empty = RadioPageState::fresh(Vec::new(), 2);
        assert!(!empty.start_reload());
    }

    struct FakeFactory;

    impl OutputFactory for FakeFactory {
        fn open(&self) -> Result<Box<dyn Output>, OutputError> {
            let (output, _stats) = audio_out::fake::FakeOutput::shared();
            Ok(output)
        }

        fn name(&self) -> &'static str {
            "teste"
        }
    }

    struct NoFetch;

    impl Fetch for NoFetch {
        fn get_bytes(&self, _url: &str) -> Result<Vec<u8>, FetchError> {
            Err(FetchError::Permanent("sem stream nos testes".into()))
        }
    }

    fn now_secs() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("relógio do sistema")
            .as_secs()
    }

    fn grant_json() -> String {
        format!(
            r#"{{"version":1,"grant":{{"flow":"device","client_id":"dev-client","client_secret":"dev-secret","access_token":"at-teste","refresh_token":"rt-teste","expires_at":{},"user_id":12345678,"country_code":"BR","scope":"r_usr"}}}}"#,
            now_secs() + 3600
        )
    }

    async fn signed_in_session(
        cx: &mut TestAppContext,
        server: &tidalgpui_tidal::test_server::TestServer,
    ) -> Entity<crate::session::Session> {
        let store = Arc::new(MemoryStore::default());
        store
            .save(crate::session::VAULT_KEY, &grant_json())
            .expect("grant no cofre de teste");
        let session = cx.update(|cx| {
            cx.new(|cx| {
                crate::session::Session::new(
                    crate::session::SessionDeps {
                        store,
                        settings: crate::settings::Settings {
                            proxy_mode: crate::settings::ProxyMode::Off,
                            ..crate::settings::Settings::default()
                        },
                        endpoints: crate::session::tests::endpoints(server),
                        user_agent: "TidalGPUI-teste/0.1".into(),
                    },
                    cx,
                )
            })
        });
        session.update(cx, |session, cx| session.restore(cx));
        cx.condition(&session, |session, _| {
            matches!(session.state(), crate::session::AuthState::SignedIn { .. })
        })
        .await;
        session
    }

    /// O Play da rádio toca a estação como contexto (o `station` vira o
    /// `context_uri` da fila, e a fila continua nela).
    #[gpui_kit::test]
    async fn radio_page_plays_station_context(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let server = crate::session::tests::local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            tidalgpui_tidal::test_server::ScriptedResponse::json(
                200,
                crate::session::tests::USER_JSON,
            ),
        );
        let session = signed_in_session(cx, &server).await;
        let player = cx.update(|cx| {
            cx.new(|cx| {
                crate::player::Player::with_parts(
                    Box::new(FakeFactory),
                    Arc::new(NoFetch),
                    session,
                    model::AudioQuality::Lossless,
                    cx,
                )
            })
        });
        let tracks = vec![track(11, "Station A"), track(12, "Station B")];
        let station = station_uri(&RadioSeed::Track(TrackId(7)));
        player.update(cx, |player, cx| {
            player.play_station(station.clone(), &tracks, cx);
        });
        // O motor anuncia a fila com a estação como contexto.
        let mut last = String::new();
        for _ in 0..400 {
            let current = player.read_with(cx, |player, _| player.queue_view().context_uri.clone());
            if current == station {
                return;
            }
            last = current;
            cx.executor().timer(Duration::from_millis(10)).await;
        }
        panic!("a estação não virou o contexto: {last:?}");
    }
}
