//! A página do Feed (d-conta §49): os lançamentos dos artistas seguidos e
//! os mixes novos, em "This week", "Last week", "This month" e "Older",
//! com o ponto nas linhas que a conta ainda não tinha visto. As linhas e
//! o "visto" são da [`FeedStore`].

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, Context, Entity, FontWeight, InteractiveElement, IntoElement, ObjectFit,
    ParentElement, Render, StatefulInteractiveElement, Styled, StyledImage, Subscription, Window,
    div, img, px,
};
use tidalgpui_model as model;

use super::cards;
use super::explore::{HEADING_GAP, HEADLINE};
use crate::feed::{Failure, FeedStore, feed_group};
use crate::messages;
use crate::player::Player;
use crate::router::{Route, Router};
use crate::shell::item_menu::{self, ItemMenu, Subject};
use crate::shell::offline::{self, OfflineSwitch};
use crate::shell::skeleton;
use crate::shell::with_text_style;
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};

/// Teto da coluna da página.
const PAGE_CAP: f32 = 1500.0;
const ROW: f32 = 64.0;
const COVER: f32 = 48.0;
const COVER_LEFT: f32 = 8.0;
const COVER_RADIUS: f32 = 3.0;
/// O ponto de não visto, sobre o canto de cima da capa.
const DOT: f32 = 8.0;
/// Entre um grupo e o seguinte.
const GROUP_GAP: f32 = 40.0;
const SKELETON_ROWS: usize = 8;

const GROUP: typography::TextStyle = typography::TextStyle {
    size: 16.0,
    line_height: 24.0,
    weight: 600,
    uppercase: false,
    letter_spacing: 0.0,
};

const TITLE: typography::TextStyle = typography::TextStyle {
    size: 14.0,
    line_height: 20.0,
    weight: 600,
    uppercase: false,
    letter_spacing: 0.0,
};

const SUBTITLE: typography::TextStyle = typography::TextStyle {
    size: 14.0,
    line_height: 20.0,
    weight: 400,
    uppercase: false,
    letter_spacing: 0.0,
};

/// A página do Feed, despachada em `Route::Feed`.
pub struct FeedView {
    feed: Entity<FeedStore>,
    router: Entity<Router>,
    player: Entity<Player>,
    offline: OfflineSwitch,
    _feed: Subscription,
}

impl FeedView {
    pub(crate) fn new(
        feed: Entity<FeedStore>,
        router: Entity<Router>,
        player: Entity<Player>,
        offline: OfflineSwitch,
        cx: &mut Context<Self>,
    ) -> Self {
        let _feed = cx.observe(&feed, |_, _, cx| cx.notify());
        Self {
            feed,
            router,
            player,
            offline,
            _feed,
        }
    }

    /// As linhas agrupadas por semana e mês, na ordem do TIDAL.
    fn groups(&self, feed: &model::Feed, tidal: &Palette) -> AnyElement {
        if feed.entries.is_empty() {
            return with_text_style(div().child(messages::FEED_EMPTY.text()), SUBTITLE)
                .id("feed-empty")
                .text_color(tidal.text_secondary)
                .test_support()
                .into_any_element();
        }
        let zone = jiff::tz::TimeZone::system();
        let today = jiff::Timestamp::now()
            .to_zoned_datetime(zone.clone())
            .date();
        let mut column = v_flex().w_full();
        let mut shown = None;
        for (index, entry) in feed.entries.iter().enumerate() {
            let group = feed_group(&entry.date, today, &zone);
            if shown != Some(group) {
                let title = match group {
                    0 => messages::FEED_THIS_WEEK.text(),
                    1 => messages::FEED_LAST_WEEK.text(),
                    2 => messages::FEED_THIS_MONTH.text(),
                    _ => messages::FEED_OLDER.text(),
                };
                column = column.child(
                    with_text_style(div().child(title), GROUP)
                        .id(format!("feed-group-{group}"))
                        .aria_label(title)
                        .when(shown.is_some(), |heading| heading.mt(px(GROUP_GAP)))
                        .mb(px(10.0))
                        .text_color(tidal.text_10)
                        .test_support(),
                );
                shown = Some(group);
            }
            column = column.child(self.row(index, entry, tidal));
        }
        column.into_any_element()
    }

    fn row(&self, index: usize, entry: &model::FeedEntry, tidal: &Palette) -> AnyElement {
        let (title, subtitle, cover, route, subject, explicit) = match &entry.item {
            model::FeedItem::Release { album, kind } => {
                let artists = cards::artists_names(&album.artists);
                let subtitle = match kind {
                    model::ReleaseKind::Single => messages::FEED_SINGLE_BY,
                    model::ReleaseKind::Ep => messages::FEED_EP_BY,
                    model::ReleaseKind::Album => messages::FEED_ALBUM_BY,
                }
                .fill(&[("artists", &artists)]);
                (
                    album.title.clone(),
                    subtitle,
                    album.cover.as_ref().map(cards::cover_url),
                    Route::Album(album.id),
                    Subject::album(album),
                    album.explicit,
                )
            }
            model::FeedItem::Mix(mix) => (
                mix.title.clone(),
                mix.subtitle.clone().unwrap_or_default(),
                mix.image_url.clone(),
                Route::Mix(mix.id.clone()),
                Subject::mix(mix),
                false,
            ),
        };
        let id = format!("feed-row-{index}");
        let art = match cover {
            Some(url) => img(url)
                .size(px(COVER))
                .rounded(px(COVER_RADIUS))
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            None => div()
                .size(px(COVER))
                .rounded(px(COVER_RADIUS))
                .bg(tidal.image_placeholder)
                .into_any_element(),
        };
        let router = self.router.clone();
        let hover = tidal.surface_10;
        let row = div()
            .id(id.clone())
            .aria_label(format!("{title}, {subtitle}"))
            .relative()
            .w_full()
            .h(px(ROW))
            .flex_shrink_0()
            .rounded(px(radius::SMALL))
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .on_click(move |_, _, cx| {
                router.update(cx, |router, cx| router.open(route.clone(), cx))
            })
            .child(
                div()
                    .absolute()
                    .left(px(COVER_LEFT))
                    .top(px((ROW - COVER) / 2.0))
                    .child(art),
            )
            .when(!entry.seen, |row| {
                row.child(
                    div()
                        .id(format!("{id}-unseen"))
                        .absolute()
                        .left(px(COVER_LEFT + COVER - 1.0 - DOT / 2.0))
                        .top(px((ROW - COVER) / 2.0 + 1.0 - DOT / 2.0))
                        .size(px(DOT))
                        .rounded_full()
                        .bg(tidal.accent)
                        .test_support(),
                )
            })
            .child(
                v_flex()
                    .absolute()
                    .left(px(COVER_LEFT + COVER + 15.0))
                    .right(px(space::SCALE[3]))
                    .top(px(12.0))
                    .child(
                        gpui_kit::component::h_flex()
                            .w_full()
                            .gap(px(space::SCALE[3]))
                            .items_center()
                            .child(
                                with_text_style(div().child(title), TITLE)
                                    .min_w_0()
                                    .truncate()
                                    .text_color(tidal.text_10),
                            )
                            .when(explicit, |line| {
                                line.child(explicit_badge(format!("{id}-explicit"), tidal))
                            }),
                    )
                    .child(
                        with_text_style(div().child(subtitle), SUBTITLE)
                            .w_full()
                            .truncate()
                            .text_color(tidal.text_secondary),
                    ),
            )
            .test_support();
        item_menu::on_right_click(row, ItemMenu::new(subject, &self.player, &self.router))
            .into_any_element()
    }
}

/// O selo "E" depois do título.
pub(crate) fn explicit_badge(id: String, tidal: &Palette) -> impl IntoElement {
    div()
        .id(id)
        .flex()
        .size(px(16.0))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(px(radius::EXTRA_SMALL))
        .bg(tidal.explicit_fill)
        .text_size(px(10.0))
        .line_height(px(16.0))
        .font_weight(FontWeight::BOLD)
        .text_color(tidal.explicit_ink)
        .child("E")
        .test_support()
}

impl Render for FeedView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        let (rows, failure) = {
            let feed = self.feed.read(cx);
            (feed.rows().cloned(), feed.failure().cloned())
        };
        let body: AnyElement = match (rows, failure) {
            (Some(feed), _) => self.groups(&feed, &tidal),
            (None, Some(Failure { offline: true, .. })) => {
                let blank = if self.offline.manual(cx) {
                    offline::blank(&self.offline, &tidal, cx)
                } else {
                    offline::empty_state(
                        "feed-offline-lost",
                        "wifi-off",
                        messages::OFFLINE_TITLE.text(),
                        messages::PAGE_OFFLINE.text(),
                        None,
                        &tidal,
                    )
                };
                div()
                    .id("feed-offline")
                    .w_full()
                    .child(blank)
                    .test_support()
                    .into_any_element()
            }
            (None, Some(Failure { notice, .. })) => v_flex()
                .id("feed-failed")
                .w_full()
                .items_center()
                .gap(px(space::SCALE[3]))
                .py(px(space::SCALE[10]))
                .child(
                    with_text_style(div().child(notice), typography::PARAGRAPH_20)
                        .text_color(tidal.text_20),
                )
                .child(
                    Button::new("feed-retry")
                        .rounded(px(radius::PILL))
                        .ghost()
                        .label(messages::TRY_AGAIN.text())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.feed.update(cx, |feed, cx| feed.load(cx))
                        })),
                )
                .test_support()
                .into_any_element(),
            (None, None) => skeleton(&tidal),
        };
        v_flex()
            .id("feed-page")
            .w_full()
            .max_w(px(PAGE_CAP))
            .mx_auto()
            .pt(px(space::SCALE[6]))
            .gap(px(HEADING_GAP))
            .child(
                with_text_style(div().child(messages::NAV_FEED.text()), HEADLINE)
                    .id("feed-title")
                    .aria_label(messages::NAV_FEED.text())
                    .text_color(tidal.text_10)
                    .test_support(),
            )
            .child(body)
            .test_support()
    }
}

/// A barra do grupo e oito linhas enquanto o Feed vem.
fn skeleton(tidal: &Palette) -> AnyElement {
    let block = |width: f32, height: f32| {
        skeleton::block(tidal)
            .w(px(width))
            .h(px(height))
            .flex_shrink_0()
            .rounded(px(radius::EXTRA_SMALL))
    };
    v_flex()
        .id("feed-skeleton")
        .w_full()
        .child(block(96.0, 24.0).mb(px(10.0)))
        .children((0..SKELETON_ROWS).map(|_| {
            gpui_kit::component::h_flex()
                .h(px(ROW))
                .items_center()
                .pl(px(COVER_LEFT))
                .gap(px(15.0))
                .child(block(COVER, COVER))
                .child(
                    v_flex()
                        .gap(px(space::SCALE[2]))
                        .child(block(220.0, 12.0))
                        .child(block(140.0, 12.0)),
                )
        }))
        .into_any_element()
}
