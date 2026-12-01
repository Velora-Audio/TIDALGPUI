//! O My Activity (d-conta §40–44): os cards dos artistas do mês no TIDAL, a
//! página "Your Top Artists" com as abas por mês, e o que este computador
//! contou no mês (tempo, streams, sequências, horas e tops), lido da
//! biblioteca da conta.
//!
//! O Share copia a frase do destaque: o GPUI não fotografa a janela fora dos
//! testes, então não há imagem a copiar.

use std::rc::Rc;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, Div, Entity, InteractiveElement, IntoElement,
    ObjectFit, ParentElement, Render, ScrollHandle, StatefulInteractiveElement, Styled,
    StyledImage, Subscription, Window, div, img, linear_color_stop, linear_gradient, px, relative,
};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use tidalgpui_library::{Granularity, StatsQuery, StatsRange, StatsReport, TopEntry};
use tidalgpui_model as model;

use super::cards;
use crate::activity::{self, ActivityData, Load, Report};
use crate::error_text::api_error_text;
use crate::messages;
use crate::player::Player;
use crate::router::{Route, Router};
use crate::session::{AuthState, Session};
use crate::shared_library;
use crate::shell::item_menu::{self, ItemMenu, Subject};
use crate::shell::skeleton;
use crate::shell::{icon, offline, toast, with_text_style};
use crate::theme::ActiveTidalTheme;
use crate::theme::media;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};
use crate::theme::tracked_caps;

/// Teto da coluna da página.
const PAGE_CAP: f32 = 1500.0;
const CARD_RADIUS: f32 = 16.0;
const CARD_PAD: f32 = 28.0;
const CARD_HEIGHT: f32 = 540.0;
/// Cada card pede isto: dois lado a lado a partir de 880 de coluna.
const CARD_BASIS: f32 = 428.0;
/// O disco de um líder e o do destaque.
const LEADER_DISC: f32 = 168.0;
const SPOTLIGHT_DISC: f32 = 220.0;
/// A linha do ranking e a foto dela.
const RANK_ROW: f32 = 76.0;
const RANK_PICTURE: f32 = 56.0;
const TRACK_ROW: f32 = 48.0;
const HOURS_HEIGHT: f32 = 64.0;
/// Quantas músicas a seção local lista e quantos artistas viram card.
const LOCAL_TOP_TRACKS: usize = 20;
const LOCAL_TOP_ARTISTS: usize = 10;

const HERO_NAMES: typography::TextStyle = typography::TextStyle {
    size: 30.0,
    line_height: 38.0,
    weight: 700,
    uppercase: false,
    letter_spacing: 0.0,
};

const STAT: typography::TextStyle = typography::TextStyle {
    size: 24.0,
    line_height: 32.0,
    weight: 700,
    uppercase: false,
    letter_spacing: 0.0,
};

const CAPS: typography::TextStyle = typography::TextStyle {
    size: 12.0,
    line_height: 18.0,
    weight: 600,
    uppercase: false,
    letter_spacing: 0.0,
};

/// A página do My Activity, despachada em `Route::MyActivity` e
/// `Route::TopArtists`.
pub struct ActivityView {
    session: Entity<Session>,
    router: Entity<Router>,
    player: Entity<Player>,
    data: ActivityData,
    /// O mês deste computador.
    local: Load<Rc<StatsReport>>,
    /// Cada leitura local é outra geração: a resposta atrasada é descartada.
    local_era: u64,
    account: Option<String>,
    online: bool,
    tabs: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

fn today() -> Date {
    jiff::Timestamp::now()
        .to_zoned_datetime(TimeZone::system())
        .date()
}

fn signed_in(session: &Entity<Session>, cx: &App) -> (Option<String>, bool) {
    match session.read(cx).state() {
        AuthState::SignedIn { user, offline } => (Some(user.id.to_string()), !offline),
        _ => (None, false),
    }
}

impl ActivityView {
    pub(crate) fn new(
        session: Entity<Session>,
        router: Entity<Router>,
        player: Entity<Player>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut subscriptions = vec![
            // Abrir a página relê: o que tocou desde a última vez entra.
            cx.observe(&router, |this, _, cx| this.visit(cx)),
            cx.observe(&session, |this, _, cx| this.session_changed(cx)),
        ];
        if let Some(library) = shared_library::shared(cx) {
            // Outra conta (ou a saída): o que era dela sai na hora.
            subscriptions.push(cx.observe(&library, |this, _, cx| {
                this.local = Load::Idle;
                this.local_era = this.local_era.wrapping_add(1);
                if *this.router.read(cx).current() == Route::MyActivity {
                    this.read_local(cx);
                }
                cx.notify();
            }));
        }
        let (account, online) = signed_in(&session, cx);
        Self {
            session,
            router,
            player,
            data: ActivityData::default(),
            local: Load::Idle,
            local_era: 0,
            account,
            online,
            tabs: ScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    fn is_open(&self, cx: &App) -> bool {
        matches!(
            self.router.read(cx).current(),
            Route::MyActivity | Route::TopArtists
        )
    }

    /// A sessão mudou: outra conta recomeça do zero; a rede que volta pede
    /// de novo o que falhou.
    fn session_changed(&mut self, cx: &mut Context<Self>) {
        let (account, online) = signed_in(&self.session, cx);
        let back = online && !self.online;
        self.online = online;
        if account != self.account {
            self.account = account;
            self.data.forget();
            self.local = Load::Idle;
            self.local_era = self.local_era.wrapping_add(1);
        } else if back {
            self.data.retry();
        } else {
            return;
        }
        self.visit(cx);
        cx.notify();
    }

    /// A página abriu (ou a sessão voltou com ela aberta).
    fn visit(&mut self, cx: &mut Context<Self>) {
        if !self.is_open(cx) {
            return;
        }
        let Some(account) = self.account.clone() else {
            return;
        };
        self.data.keep_for(&account, today());
        if *self.router.read(cx).current() == Route::MyActivity {
            self.read_local(cx);
        }
        self.fetch(cx);
        cx.notify();
    }

    /// Os meses que a página aberta mostra.
    fn wanted(&self, cx: &App) -> Vec<model::ActivityMonth> {
        let today = today();
        let current = activity::month_of(today);
        match self.router.read(cx).current() {
            Route::MyActivity => std::iter::once(current)
                .chain(self.data.past_months(today).first().copied())
                .collect(),
            Route::TopArtists => vec![self.data.selected().unwrap_or(current)],
            _ => Vec::new(),
        }
    }

    /// Pede ao TIDAL o que a página aberta mostra e ainda não veio.
    fn fetch(&mut self, cx: &mut Context<Self>) {
        if !self.is_open(cx) || self.account.is_none() {
            return;
        }
        let Some(api) = self.session.read(cx).api() else {
            return;
        };
        let era = self.data.era();
        if self.data.ask_timeline() {
            let api = api.clone();
            let read = crate::runtime::spawn(async move { api.activity_timeline().await });
            cx.spawn(async move |this, cx| {
                let result = match read.await {
                    Ok(result) => result.map_err(|error| api_error_text(&error)),
                    Err(error) => {
                        log::warn!("a leitura dos meses do My Activity caiu: {error}");
                        Err(messages::SOMETHING_WRONG.text().into())
                    }
                };
                let _ = this.update(cx, |this, cx| {
                    this.data.receive_timeline(era, result);
                    // O mês anterior só é conhecido agora.
                    this.fetch(cx);
                    cx.notify();
                });
            })
            .detach();
        }
        for month in self.wanted(cx) {
            if !self.data.ask_report(month) {
                continue;
            }
            let api = api.clone();
            let read = crate::runtime::spawn(async move { api.activity_top_artists(month).await });
            cx.spawn(async move |this, cx| {
                let result = match read.await {
                    Ok(result) => result.map_err(|error| api_error_text(&error)),
                    Err(error) => {
                        log::warn!("a leitura de um mês do My Activity caiu: {error}");
                        Err(messages::SOMETHING_WRONG.text().into())
                    }
                };
                let _ = this.update(cx, |this, cx| {
                    this.data.receive_report(era, month, result);
                    this.fetch(cx);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// O mês deste computador, da biblioteca da conta. O de antes fica até a
    /// resposta.
    fn read_local(&mut self, cx: &mut Context<Self>) {
        let Some(library) =
            shared_library::shared(cx).and_then(|library| library.read(cx).handle())
        else {
            return;
        };
        self.local_era = self.local_era.wrapping_add(1);
        let era = self.local_era;
        if self.local.ready().is_none() {
            self.local = Load::Loading;
        }
        let query = StatsQuery {
            range: StatsRange::ThisMonth,
            granularity: Granularity::Day,
            top: LOCAL_TOP_TRACKS,
        };
        let read = crate::runtime::spawn(async move { library.stats(query).await });
        cx.spawn(async move |this, cx| {
            let answer = read.await;
            let _ = this.update(cx, |this, cx| {
                if this.local_era != era {
                    return;
                }
                this.local = match answer {
                    Ok(Ok(report)) => Load::Ready(Rc::new(report)),
                    Ok(Err(error)) => {
                        log::warn!("as estatísticas não foram lidas: {error}");
                        Load::Failed(messages::ACTIVITY_LOCAL_FAILED.text().into())
                    }
                    Err(error) => {
                        log::warn!("a leitura das estatísticas caiu: {error}");
                        Load::Failed(messages::ACTIVITY_LOCAL_FAILED.text().into())
                    }
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn retry(&mut self, cx: &mut Context<Self>) {
        self.data.retry();
        self.visit(cx);
    }

    /// Abre "Your Top Artists" em `month` (`None`: This Month).
    fn open_top_artists(&mut self, month: Option<model::ActivityMonth>, cx: &mut Context<Self>) {
        self.select(month, cx);
        self.router
            .update(cx, |router, cx| router.open(Route::TopArtists, cx));
    }

    fn select(&mut self, month: Option<model::ActivityMonth>, cx: &mut Context<Self>) {
        let today = today();
        self.data.select(month, today);
        // A aba escolhida à vista.
        let past = self.data.past_months(today);
        let index = self
            .data
            .selected()
            .and_then(|month| past.iter().position(|past| *past == month))
            .map_or(0, |at| at + 1);
        self.tabs.scroll_to_item(index);
        self.fetch(cx);
        cx.notify();
    }

    /// O aviso do que o TIDAL não entregou, com a nova tentativa.
    fn error_row(
        &self,
        notice: String,
        tidal: &Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        h_flex()
            .id("activity-error")
            .w_full()
            .items_center()
            .justify_center()
            .gap(px(space::SCALE[3]))
            .child(
                with_text_style(div().child(notice), typography::PARAGRAPH_20)
                    .text_color(tidal.text_20),
            )
            .child(
                div().id("activity-retry").test_support().child(
                    Button::new("activity-retry-button")
                        .rounded(px(radius::PILL))
                        .ghost()
                        .label(messages::TRY_AGAIN.text())
                        .on_click(cx.listener(|this, _, _, cx| this.retry(cx))),
                ),
            )
            .test_support()
    }

    fn overview(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let today = today();
        let current = activity::month_of(today);
        let previous = self.data.past_months(today).first().copied();
        let current_report = self.data.report(current);
        let failure = [
            match self.data.timeline() {
                Load::Failed(notice) => Some(notice),
                _ => None,
            },
            failed(current_report),
            previous.and_then(|month| failed(self.data.report(month))),
        ]
        .into_iter()
        .flatten()
        .next()
        .cloned();
        let top = match current_report {
            Load::Ready(report) => Some(self.top_card(report, today, tidal, cx)),
            Load::Failed(_) => None,
            _ => Some(skeleton_card("activity-top-skeleton", tidal)),
        };
        let past = match previous {
            Some(month) => match self.data.report(month) {
                Load::Ready(report) => report
                    .artists
                    .first()
                    .map(|artist| self.previous_card(month, artist, tidal, cx)),
                Load::Failed(_) => None,
                _ => Some(skeleton_card("activity-previous-skeleton", tidal)),
            },
            None => matches!(self.data.timeline(), Load::Loading)
                .then(|| skeleton_card("activity-previous-skeleton", tidal)),
        };
        let local = self.local_section(tidal, cx);
        v_flex()
            .id("activity-page")
            .w_full()
            .max_w(px(PAGE_CAP))
            .mx_auto()
            .pt(px(space::SCALE[6]))
            .gap(px(space::SCALE[6]))
            .child(
                with_text_style(
                    div().child(messages::MY_ACTIVITY.text()),
                    typography::PAGE_TITLE,
                )
                .id("activity-title")
                .aria_label(messages::MY_ACTIVITY.text())
                .text_color(tidal.text_10)
                .test_support(),
            )
            .children(failure.map(|notice| self.error_row(notice, tidal, cx)))
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_stretch()
                    .gap(px(space::SCALE[6]))
                    .children(top)
                    .children(past),
            )
            .child(
                h_flex()
                    .id("activity-updated")
                    .w_full()
                    .py(px(space::SCALE[3]))
                    .items_center()
                    .justify_center()
                    .gap(px(space::SCALE[2]))
                    .child(icon("zap", 13.0).text_color(tidal.text_secondary))
                    .child(caps(messages::ACTIVITY_UPDATED.text()).text_color(tidal.text_secondary))
                    .test_support(),
            )
            .child(supports_note(tidal))
            .child(local)
            .test_support()
            .into_any_element()
    }

    /// O card dos líderes do mês que corre.
    fn top_card(
        &self,
        report: &model::ActivityReport,
        today: Date,
        tidal: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tint = media::artist_tint(
            report
                .artists
                .get(1)
                .or(report.artists.first())
                .and_then(|artist| artist.color),
        );
        card_shell("activity-top-card", tidal)
            .bg(linear_gradient(
                90.0,
                linear_color_stop(tidal.surface_10, 0.0),
                linear_color_stop(tidal.surface_10.blend(tint.opacity(0.45)), 1.0),
            ))
            .on_click(cx.listener(|this, _, _, cx| this.open_top_artists(None, cx)))
            .child(
                card_header("mic", messages::ACTIVITY_TOP_ARTISTS.text(), tidal).child(
                    Icon::new(IconName::ChevronRight)
                        .with_size(px(14.0))
                        .text_color(tidal.text_10),
                ),
            )
            .child(leaders(&report.artists, tidal))
            .child(trophy_sentence(
                "activity-top-sentence",
                activity::current_sentence(&report.artists),
                tidal,
            ))
            .child(div().flex_1())
            .child(month_footer("activity-top-days", report, today, tidal))
            .test_support()
            .into_any_element()
    }

    /// O destaque do mês anterior.
    fn previous_card(
        &self,
        month: model::ActivityMonth,
        artist: &model::ActivityArtist,
        tidal: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tint = media::artist_tint(artist.color);
        card_shell("activity-previous-card", tidal)
            .bg(linear_gradient(
                180.0,
                linear_color_stop(tidal.surface_10.blend(tint.opacity(0.8)), 0.0),
                linear_color_stop(tidal.surface_10, 1.0),
            ))
            .on_click(cx.listener(move |this, _, _, cx| this.open_top_artists(Some(month), cx)))
            .child(card_header(
                "calendar",
                messages::ACTIVITY_PREVIOUS_MONTH.text(),
                tidal,
            ))
            .child(
                h_flex()
                    .w_full()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .child(disc(artist.picture.as_ref(), SPOTLIGHT_DISC)),
            )
            .child(trophy_sentence(
                "activity-previous-sentence",
                activity::past_sentence(artist, month),
                tidal,
            ))
            .test_support()
            .into_any_element()
    }

    /// O que o TidalGPUI contou neste mês, à parte dos números do TIDAL.
    fn local_section(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let section = v_flex()
            .id("activity-local")
            .w_full()
            .pt(px(space::SCALE[6]))
            .gap(px(space::SCALE[4]))
            .child(
                v_flex()
                    .gap(px(space::SCALE[2]))
                    .child(
                        caps(messages::ACTIVITY_LOCAL_TITLE.text())
                            .text_color(tidal.text_secondary),
                    )
                    .child(
                        with_text_style(
                            div().child(messages::ACTIVITY_LOCAL_NOTE.text()),
                            typography::PARAGRAPH_20,
                        )
                        .text_color(tidal.text_dim),
                    ),
            );
        let report = match &self.local {
            Load::Ready(report) => report.clone(),
            Load::Failed(notice) => {
                return section
                    .child(
                        with_text_style(div().child(notice.clone()), typography::PARAGRAPH_20)
                            .id("activity-local-failed")
                            .text_color(tidal.text_20)
                            .test_support(),
                    )
                    .test_support()
                    .into_any_element();
            }
            _ => {
                return section
                    .child(
                        div()
                            .id("activity-local-loading")
                            .w(px(420.0))
                            .h(px(64.0))
                            .rounded(px(radius::SMALL))
                            .bg(tidal.surface_10)
                            .test_support(),
                    )
                    .test_support()
                    .into_any_element();
            }
        };
        let streaks = h_flex()
            .flex_wrap()
            .gap(px(space::SCALE[11]))
            .child(stat(
                "activity-streak-current",
                messages::DAYS.fill(u64::from(report.current_streak_days), &[]),
                messages::ACTIVITY_STREAK_CURRENT.text(),
                tidal,
            ))
            .child(stat(
                "activity-streak-longest",
                messages::DAYS.fill(u64::from(report.longest_streak_days), &[]),
                messages::ACTIVITY_STREAK_LONGEST.text(),
                tidal,
            ));
        if report.totals.listens == 0 {
            // No começo do mês a sequência de antes ainda vale.
            return section
                .child(
                    with_text_style(
                        div().child(messages::ACTIVITY_LOCAL_EMPTY.text()),
                        typography::PARAGRAPH_20,
                    )
                    .id("activity-local-empty")
                    .text_color(tidal.text_20)
                    .test_support(),
                )
                .when(report.longest_streak_days > 0, |section| {
                    section.child(streaks)
                })
                .test_support()
                .into_any_element();
        }
        let artists: Vec<cards::CardView> = report
            .top_artists_by_plays
            .iter()
            .filter_map(artist_card)
            .take(LOCAL_TOP_ARTISTS)
            .collect();
        section
            .child(
                h_flex()
                    .flex_wrap()
                    .gap(px(space::SCALE[11]))
                    .child(stat(
                        "activity-local-time",
                        activity::listening_time(report.totals.listened_ms),
                        messages::ACTIVITY_TIME_LABEL.text(),
                        tidal,
                    ))
                    .child(stat(
                        "activity-local-streams",
                        report.totals.streams.to_string(),
                        messages::ACTIVITY_STREAMS_LABEL.text(),
                        tidal,
                    )),
            )
            .child(streaks)
            .child(heading(messages::ACTIVITY_HOURS.text(), tidal))
            .child(hours(&report, tidal))
            .when(!artists.is_empty(), |section| {
                section
                    .child(heading(messages::ACTIVITY_LOCAL_ARTISTS.text(), tidal))
                    .child(cards::card_row(
                        "activity-local-artists",
                        &artists,
                        &self.router,
                        &self.player,
                        tidal,
                    ))
            })
            .child(heading(messages::ACTIVITY_LOCAL_TRACKS.text(), tidal))
            .child(
                v_flex().w_full().children(
                    report
                        .top_tracks_by_plays
                        .iter()
                        .enumerate()
                        .map(|(index, track)| self.track_row(index, track, tidal, cx)),
                ),
            )
            .test_support()
            .into_any_element()
    }

    fn track_row(
        &self,
        index: usize,
        track: &TopEntry,
        tidal: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rank = index + 1;
        let title = if track.name.is_empty() {
            messages::UNKNOWN_TRACK.text().to_string()
        } else {
            track.name.clone()
        };
        let plays = activity::streams(track.plays);
        let id = uri_id(&track.uri, "tidal:track:").map(model::TrackId);
        let hover = tidal.fill_30;
        h_flex()
            .id(format!("activity-track-{index}"))
            .aria_label(format!("{rank}. {title}, {}, {plays}", track.subtitle))
            .w_full()
            .h(px(TRACK_ROW))
            .flex_shrink_0()
            .px(px(space::SCALE[3]))
            .gap(px(space::SCALE[4]))
            .items_center()
            .rounded(px(radius::SMALL))
            .when_some(id, |row, id| {
                row.cursor_pointer()
                    .hover(move |style| style.bg(hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.player.read(cx).unplayable_offline(id, cx) {
                            return;
                        }
                        this.player
                            .update(cx, |player, cx| player.play_ids(&[id], cx));
                    }))
            })
            .child(
                with_text_style(div().child(rank.to_string()), typography::BODY)
                    .w(px(24.0))
                    .flex_shrink_0()
                    .text_color(tidal.text_dim),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        with_text_style(div().child(title), typography::BODY)
                            .truncate()
                            .text_color(tidal.text_10),
                    )
                    .child(
                        with_text_style(
                            div().child(track.subtitle.clone()),
                            typography::PARAGRAPH_10,
                        )
                        .truncate()
                        .text_color(tidal.text_secondary),
                    ),
            )
            .child(caps(&plays).text_color(tidal.text_dim))
            .test_support()
            .into_any_element()
    }

    /// A página "Your Top Artists".
    fn top_artists(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let today = today();
        let selected = self.data.selected();
        let month = selected.unwrap_or_else(|| activity::month_of(today));
        let report = self.data.report(month);
        let share = report.ready().and_then(|report| {
            let leader = report.artists.first()?;
            Some(match selected {
                Some(month) => activity::past_sentence(leader, month),
                None => activity::current_sentence(&report.artists),
            })
        });
        let body: AnyElement = match report {
            Load::Failed(notice) => self.error_row(notice.clone(), tidal, cx).into_any_element(),
            Load::Ready(report) if report.artists.is_empty() => offline::empty_state(
                "top-artists-empty",
                "mic",
                messages::ACTIVITY_NO_STREAMS.text(),
                messages::ACTIVITY_UPDATED.text(),
                None,
                tidal,
            ),
            Load::Ready(report) => v_flex()
                .w_full()
                .gap(px(space::SCALE[6]))
                .child(match selected {
                    Some(_) => past_hero(&report.artists[0], tidal),
                    None => current_hero(report, today, tidal),
                })
                .child(
                    v_flex().w_full().children(
                        report
                            .artists
                            .iter()
                            .enumerate()
                            .map(|(index, artist)| self.rank_row(index, artist, tidal, cx)),
                    ),
                )
                .child(disclaimer(report.disclaimer.as_ref(), tidal))
                .into_any_element(),
            _ => skeleton_ranking(tidal),
        };
        v_flex()
            .id("top-artists-page")
            .w_full()
            .max_w(px(PAGE_CAP))
            .mx_auto()
            .pt(px(space::SCALE[6]))
            .gap(px(space::SCALE[4]))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        with_text_style(
                            div().child(messages::ACTIVITY_TOP_ARTISTS.text()),
                            typography::PAGE_TITLE,
                        )
                        .id("top-artists-title")
                        .aria_label(messages::ACTIVITY_TOP_ARTISTS.text())
                        .text_color(tidal.text_10)
                        .test_support(),
                    )
                    .children(share.map(|sentence| {
                        div().id("top-artists-share").test_support().child(
                            Button::new("top-artists-share-button")
                                .rounded(px(radius::PILL))
                                .ghost()
                                .icon(icon("share-nodes", 20.0))
                                .label(messages::ACTIVITY_SHARE.text())
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        sentence.clone(),
                                    ));
                                    toast::info(messages::ACTIVITY_COPIED.text(), cx);
                                }),
                        )
                    })),
            )
            .child(self.month_tabs(today, tidal, cx))
            .child(body)
            .test_support()
            .into_any_element()
    }

    /// "This Month" e os meses passados com relatório.
    fn month_tabs(&self, today: Date, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let selected = self.data.selected();
        let tabs = std::iter::once(None)
            .chain(self.data.past_months(today).into_iter().map(Some))
            .map(|month| {
                let (id, label) = match month {
                    None => (
                        "activity-tab-current".to_string(),
                        messages::ACTIVITY_THIS_MONTH.text().to_string(),
                    ),
                    Some(month) => (
                        format!("activity-tab-{}-{}", month.year, month.month),
                        activity::tab_label(month),
                    ),
                };
                let on = month == selected;
                let underline = format!("{id}-underline");
                let ink = if on { tidal.text_10 } else { tidal.text_20 };
                v_flex()
                    .id(id)
                    .aria_label(label.clone())
                    .h(px(44.0))
                    .flex_shrink_0()
                    .px(px(space::SCALE[4]))
                    .justify_end()
                    .items_center()
                    .gap(px(space::SCALE[2]))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.select(month, cx)))
                    .child(
                        with_text_style(div().child(label), typography::PARAGRAPH_30)
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(ink),
                    )
                    .child(div().w_full().h(px(2.0)).children(on.then(|| {
                        div()
                            .id(underline)
                            .size_full()
                            .bg(tidal.text_10)
                            .test_support()
                    })))
                    .test_support()
            });
        h_flex()
            .id("activity-tabs")
            .w_full()
            .overflow_x_scroll()
            .track_scroll(&self.tabs)
            .border_b_1()
            .border_color(tidal.outline)
            .children(tabs)
            .into_any_element()
    }

    fn rank_row(
        &self,
        index: usize,
        artist: &model::ActivityArtist,
        tidal: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rank = index + 1;
        let streams = activity::streams(artist.streams);
        let id = artist.id;
        let hover = tidal.fill_30;
        let row = h_flex()
            .id(format!("activity-row-{index}"))
            .aria_label(format!("{rank}. {}, {streams}", artist.name))
            .w_full()
            .h(px(RANK_ROW))
            .flex_shrink_0()
            .px(px(CARD_PAD))
            .gap(px(space::SCALE[4]))
            .items_center()
            .rounded(px(radius::SMALL))
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.router
                    .update(cx, |router, cx| router.open(Route::Artist(id), cx));
            }))
            .child(
                with_text_style(div().child(rank.to_string()), typography::BODY)
                    .w(px(24.0))
                    .flex_shrink_0()
                    .text_color(tidal.text_10),
            )
            .child(disc(
                artist.picture.as_ref().or(artist.cover.as_ref()),
                RANK_PICTURE,
            ))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        with_text_style(div().child(artist.name.clone()), typography::HEADING_20)
                            .truncate()
                            .text_color(tidal.text_10),
                    )
                    .child(caps(&streams).text_color(tidal.text_secondary)),
            )
            .test_support();
        let subject = Subject::Artist {
            id,
            name: artist.name.clone(),
            cover: artist
                .picture
                .as_ref()
                .or(artist.cover.as_ref())
                .map(|image| image.url(80, 80)),
        };
        item_menu::on_right_click(row, ItemMenu::new(subject, &self.player, &self.router))
            .into_any_element()
    }
}

fn failed(report: &Report) -> Option<&String> {
    match report {
        Load::Failed(notice) => Some(notice),
        _ => None,
    }
}

/// O id numérico de um `tidal:<tipo>:<id>`.
fn uri_id(uri: &str, prefix: &str) -> Option<u64> {
    uri.strip_prefix(prefix)?.parse().ok()
}

/// O card de um artista ouvido neste computador; sem id, não há para onde ir.
fn artist_card(entry: &TopEntry) -> Option<cards::CardView> {
    let id = uri_id(&entry.uri, "tidal:artist:").map(model::ArtistId)?;
    Some(cards::CardView {
        cover: None,
        round: true,
        title: entry.name.clone(),
        subtitle: activity::streams(entry.plays),
        route: Some(Route::Artist(id)),
        play: None,
        video: None,
        wide: false,
        subject: Some(Subject::Artist {
            id,
            name: entry.name.clone(),
            cover: None,
        }),
    })
}

/// Um rótulo em maiúsculas.
fn caps(text: &str) -> Div {
    with_text_style(div().child(tracked_caps(text)), CAPS)
}

fn heading(text: &'static str, tidal: &Palette) -> Div {
    with_text_style(div().child(text), typography::HEADING_20)
        .pt(px(space::SCALE[3]))
        .text_color(tidal.text_10)
}

/// Um número grande e o que ele conta.
fn stat(id: &'static str, value: String, label: &'static str, tidal: &Palette) -> AnyElement {
    v_flex()
        .id(id)
        .aria_label(format!("{value}, {label}"))
        .child(with_text_style(div().child(value), STAT).text_color(tidal.text_10))
        .child(caps(label).text_color(tidal.text_dim))
        .test_support()
        .into_any_element()
}

/// O tempo ouvido por hora local do dia: uma barra por hora, a mais ouvida
/// na altura toda.
fn hours(report: &StatsReport, tidal: &Palette) -> AnyElement {
    let most = report
        .hours
        .iter()
        .map(|hour| hour.listened_ms)
        .max()
        .unwrap_or(0)
        .max(1);
    let bars = report.hours.iter().enumerate().map(|(hour, totals)| {
        let share = totals.listened_ms as f32 / most as f32;
        let at = format!("{hour:02}");
        let minutes = totals.listened_ms / 60_000;
        v_flex()
            .id(format!("activity-hour-{hour}"))
            .aria_label(messages::ACTIVITY_HOUR.fill(&[("hour", &at), ("minutes", &minutes)]))
            .flex_1()
            .min_w_0()
            .gap(px(space::SCALE[2]))
            .child(
                v_flex().h(px(HOURS_HEIGHT)).justify_end().child(
                    div()
                        .w_full()
                        .h(px((HOURS_HEIGHT * share).max(2.0)))
                        .rounded(px(2.0))
                        .bg(if totals.listened_ms > 0 {
                            tidal.accent
                        } else {
                            tidal.progress_track
                        }),
                ),
            )
            .child(caps(if hour % 6 == 0 { &at } else { " " }).text_color(tidal.text_dim))
            .test_support()
    });
    h_flex()
        .id("activity-hours")
        .w_full()
        .max_w(px(720.0))
        .gap(px(4.0))
        .children(bars)
        .into_any_element()
}

fn card_shell(id: &'static str, tidal: &Palette) -> gpui_kit::Stateful<Div> {
    let outline = tidal.outline;
    let hover = tidal.text_30;
    v_flex()
        .id(id)
        .flex_grow(1.0)
        .flex_basis(px(CARD_BASIS))
        .min_w_0()
        .h(px(CARD_HEIGHT))
        .p(px(CARD_PAD))
        .gap(px(space::SCALE[4]))
        .overflow_hidden()
        .rounded(px(CARD_RADIUS))
        .border_1()
        .border_color(outline)
        .cursor_pointer()
        .hover(move |style| style.border_color(hover))
}

fn card_header(glyph: &str, title: &'static str, tidal: &Palette) -> Div {
    h_flex()
        .w_full()
        .items_center()
        .gap(px(space::SCALE[3]))
        .child(icon(glyph, 20.0).text_color(tidal.text_10))
        .child(caps(title).flex_1().text_color(tidal.text_10))
}

fn skeleton_card(id: &'static str, tidal: &Palette) -> AnyElement {
    div()
        .id(id)
        .flex_grow(1.0)
        .flex_basis(px(CARD_BASIS))
        .min_w_0()
        .h(px(CARD_HEIGHT))
        .rounded(px(CARD_RADIUS))
        .bg(tidal.surface_10)
        .test_support()
        .into_any_element()
}

/// A foto redonda de um artista; sem ela, o disco com o microfone.
fn disc(picture: Option<&model::Image>, size: f32) -> AnyElement {
    match picture {
        Some(picture) => img(cards::cover_url(picture))
            .size(px(size))
            .flex_shrink_0()
            .rounded_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        None => {
            let (top, bottom) = media::mic_disc();
            div()
                .flex()
                .size(px(size))
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(linear_gradient(
                    180.0,
                    linear_color_stop(top, 0.0),
                    linear_color_stop(bottom, 1.0),
                ))
                .child(icon("mic", size * 0.35).text_color(media::ink()))
                .into_any_element()
        }
    }
}

/// Os dois líderes lado a lado, o segundo um pouco mais baixo.
fn leaders(artists: &[model::ActivityArtist], tidal: &Palette) -> AnyElement {
    h_flex()
        .w_full()
        .justify_center()
        .items_start()
        .gap(px(space::SCALE[4]))
        .children(artists.iter().take(2).enumerate().map(|(index, artist)| {
            div()
                .when(index == 1, |second| second.mt(px(LEADER_DISC * 0.15)))
                .child(disc(artist.picture.as_ref(), LEADER_DISC))
        }))
        .when(artists.is_empty(), |duo| {
            duo.child(icon("mic", 48.0).text_color(tidal.text_30))
        })
        .into_any_element()
}

/// A frase com o troféu na frente.
fn trophy_sentence(id: &'static str, sentence: String, tidal: &Palette) -> AnyElement {
    h_flex()
        .id(id)
        .aria_label(sentence.clone())
        .w_full()
        .items_start()
        .justify_center()
        .gap(px(space::SCALE[3]))
        .child(icon("trophy", 17.0).text_color(media::trophy_gold()))
        .child(
            with_text_style(div().child(sentence), typography::PARAGRAPH_30)
                .min_w_0()
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_center()
                .text_color(tidal.text_10),
        )
        .test_support()
        .into_any_element()
}

/// Os dias que faltam no mês e a barra de quanto passou.
fn month_footer(
    id: &'static str,
    report: &model::ActivityReport,
    today: Date,
    tidal: &Palette,
) -> AnyElement {
    let (calendar, progress) = activity::month_progress(today);
    let left = messages::DAYS_LEFT.fill(u64::from(report.days_left.unwrap_or(calendar)), &[]);
    v_flex()
        .id(id)
        .aria_label(left.clone())
        .w_full()
        .pt(px(space::SCALE[4]))
        .gap(px(space::SCALE[3]))
        .items_center()
        .border_t_1()
        .border_color(tidal.outline)
        .child(caps(&left).text_color(tidal.text_secondary))
        .child(
            div()
                .w_full()
                .max_w(px(420.0))
                .h(px(4.0))
                .rounded(px(2.0))
                .bg(tidal.progress_track)
                .child(
                    div()
                        .h_full()
                        .w(relative(progress))
                        .rounded(px(2.0))
                        .bg(tidal.accent),
                ),
        )
        .test_support()
        .into_any_element()
}

/// O destaque do mês que corre.
fn current_hero(report: &model::ActivityReport, today: Date, tidal: &Palette) -> AnyElement {
    let names = match report.artists.as_slice() {
        [first, second, ..] => {
            messages::ACTIVITY_NAMES.fill(&[("first", &first.name), ("second", &second.name)])
        }
        [only] => only.name.clone(),
        [] => String::new(),
    };
    v_flex()
        .id("activity-hero")
        .aria_label(names.clone())
        .w_full()
        .items_center()
        .p(px(CARD_PAD))
        .gap(px(space::SCALE[4]))
        .rounded(px(CARD_RADIUS))
        .bg(tidal.surface_10)
        .child(leaders(&report.artists, tidal))
        .child(
            with_text_style(div().child(names), HERO_NAMES)
                .text_center()
                .text_color(tidal.text_10),
        )
        .child(trophy_sentence(
            "activity-hero-sentence",
            activity::current_sentence(&report.artists),
            tidal,
        ))
        .child(month_footer("activity-hero-days", report, today, tidal))
        .test_support()
        .into_any_element()
}

/// O destaque de um mês que fechou.
fn past_hero(artist: &model::ActivityArtist, tidal: &Palette) -> AnyElement {
    let caption = messages::ACTIVITY_MOST_STREAMED.text();
    v_flex()
        .id("activity-hero")
        .aria_label(format!("{caption}: {}", artist.name))
        .w_full()
        .items_center()
        .p(px(CARD_PAD))
        .gap(px(space::SCALE[4]))
        .rounded(px(CARD_RADIUS))
        .bg(linear_gradient(
            180.0,
            linear_color_stop(
                tidal
                    .surface_10
                    .blend(media::artist_tint(artist.color).opacity(0.8)),
                0.0,
            ),
            linear_color_stop(tidal.surface_10, 1.0),
        ))
        .child(disc(artist.picture.as_ref(), SPOTLIGHT_DISC))
        .child(
            v_flex()
                .w_full()
                .child(caps(caption).text_color(tidal.text_secondary))
                .child(
                    with_text_style(div().child(artist.name.clone()), HERO_NAMES)
                        .truncate()
                        .text_color(tidal.text_10),
                ),
        )
        .test_support()
        .into_any_element()
}

/// A nota do TIDAL sob o ranking, com o "Learn more" quando há página.
fn disclaimer(note: Option<&model::ActivityDisclaimer>, tidal: &Palette) -> AnyElement {
    let text = note.map_or_else(
        || messages::ACTIVITY_DISCLAIMER.text().to_string(),
        |note| note.text.clone(),
    );
    let link = note.and_then(|note| note.url.clone());
    v_flex()
        .w_full()
        .items_center()
        .gap(px(space::SCALE[2]))
        .child(
            with_text_style(div().child(text.clone()), typography::PARAGRAPH_20)
                .id("activity-disclaimer")
                .aria_label(text)
                .text_center()
                .text_color(tidal.text_dim)
                .test_support(),
        )
        .children(link.map(|url| {
            div().id("activity-learn-more").test_support().child(
                Button::new("activity-learn-more-button")
                    .ghost()
                    .label(messages::ACTIVITY_LEARN_MORE.text())
                    .on_click(move |_, _, cx| cx.open_url(&url)),
            )
        }))
        .into_any_element()
}

/// Os três traços e o texto do TIDAL RISING.
fn supports_note(tidal: &Palette) -> AnyElement {
    v_flex()
        .id("activity-supports")
        .w_full()
        .items_center()
        .p(px(CARD_PAD))
        .gap(px(space::SCALE[3]))
        .rounded(px(CARD_RADIUS))
        .bg(tidal.surface_10)
        .child(
            h_flex()
                .items_end()
                .gap(px(space::SCALE[2]))
                .children([26.0, 48.0, 34.0].map(|height| {
                    div()
                        .w(px(5.0))
                        .h(px(height))
                        .rounded_full()
                        .bg(tidal.accent)
                })),
        )
        .child(
            with_text_style(div().child(messages::ACTIVITY_SUPPORTS_TITLE.text()), STAT)
                .text_center()
                .text_color(tidal.text_10),
        )
        .child(
            with_text_style(
                div().child(messages::ACTIVITY_SUPPORTS_BODY.text()),
                typography::PARAGRAPH_30,
            )
            .max_w(px(560.0))
            .text_center()
            .text_color(tidal.text_secondary),
        )
        .test_support()
        .into_any_element()
}

/// O destaque e seis linhas enquanto o mês vem.
fn skeleton_ranking(tidal: &Palette) -> AnyElement {
    let block = |height: f32| {
        skeleton::block(tidal)
            .w_full()
            .h(px(height))
            .flex_shrink_0()
            .rounded(px(radius::SMALL))
    };
    v_flex()
        .id("top-artists-skeleton")
        .w_full()
        .gap(px(space::SCALE[3]))
        .child(block(440.0))
        .children((0..6).map(|_| block(RANK_ROW)))
        .test_support()
        .into_any_element()
}

impl Render for ActivityView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        match self.router.read(cx).current() {
            Route::TopArtists => self.top_artists(&tidal, cx),
            _ => self.overview(&tidal, cx),
        }
    }
}
