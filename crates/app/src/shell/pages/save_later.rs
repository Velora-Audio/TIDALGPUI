//! A página Save for Later (d-conta §38–§39): as abas e os cards do que a
//! conta guardou para depois. A lista é da entidade [`SaveLater`] (só ids);
//! o catálogo de cada item é pedido quando o card dele entra na vista.
//!
//! A aba de vídeos fica para a F8 (não há card nem reprodução de vídeo), e
//! na aba "All" os vídeos ficam de fora.

use std::collections::HashMap;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Subscription, Window, div, px, size,
};
use tidalgpui_model as model;
use tidalgpui_tidal::error::ApiError;
use tidalgpui_tidal::save_later::SaveKind;

use super::cards::{self, CardExtra, CollectionCard};
use super::collection::{album_card, artist_card, playlist_card};
use super::grid::page_grid;
use crate::player::{PlayContext, Player};
use crate::router::{Route, Router};
use crate::save_later::{self, SaveKey, SaveLater};
use crate::session::{AuthState, Session};
use crate::shell::offline::{self, OfflineSwitch};
use crate::shell::with_text_style;
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};

/// O texto sob a capa: título, subtítulo e a linha miúda.
const CARD_TEXT: f32 = 102.0;

/// As abas da página.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    All,
    Albums,
    Tracks,
    Artists,
    Playlists,
}

impl Tab {
    const ALL: [Self; 5] = [
        Self::All,
        Self::Albums,
        Self::Tracks,
        Self::Artists,
        Self::Playlists,
    ];

    fn slug(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Albums => "albums",
            Self::Tracks => "tracks",
            Self::Artists => "artists",
            Self::Playlists => "playlists",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Albums => "Albums",
            Self::Tracks => "Tracks",
            Self::Artists => "Artists",
            Self::Playlists => "Playlists",
        }
    }

    fn shows(self, kind: SaveKind) -> bool {
        match self {
            Self::All => kind != SaveKind::Video,
            Self::Albums => kind == SaveKind::Album,
            Self::Tracks => kind == SaveKind::Track,
            Self::Artists => kind == SaveKind::Artist,
            Self::Playlists => kind == SaveKind::Playlist,
        }
    }

    /// O que uma aba vazia diz.
    fn empty(self) -> &'static str {
        match self {
            Self::All => {
                "You haven't saved anything for later yet. Choose Save for Later on an album, song, artist, playlist or video."
            }
            Self::Albums => {
                "You haven't saved any albums for later yet. Choose Save for Later on an album."
            }
            Self::Tracks => {
                "You haven't saved any tracks for later yet. Choose Save for Later on a song."
            }
            Self::Artists => {
                "You haven't saved any artists for later yet. Choose Save for Later on an artist."
            }
            Self::Playlists => {
                "You haven't saved any playlists for later yet. Choose Save for Later on a playlist."
            }
        }
    }
}

/// O que se sabe de um item da lista.
enum Detail {
    Asked,
    Ready(Box<Item>),
    /// A rede falhou: pede-se de novo na próxima visita.
    Unreachable,
    /// O TIDAL não o tem mais: sai da página.
    Gone,
}

#[derive(Clone)]
enum Item {
    Album(model::Album),
    Track(model::Track),
    Artist(model::Artist),
    Playlist(model::Playlist),
}

pub struct SaveLaterView {
    session: Entity<Session>,
    router: Entity<Router>,
    player: Entity<Player>,
    offline: OfflineSwitch,
    list: Option<Entity<SaveLater>>,
    tab: Tab,
    details: HashMap<SaveKey, Detail>,
    account: Option<u64>,
    _subscriptions: Vec<Subscription>,
}

impl SaveLaterView {
    pub(crate) fn new(
        router: Entity<Router>,
        player: Entity<Player>,
        offline: OfflineSwitch,
        cx: &mut Context<Self>,
    ) -> Self {
        let session = offline.session.clone();
        let list = save_later::shared(cx);
        let mut subscriptions = vec![
            cx.observe(&router, |this, router, cx| {
                if *router.read(cx).current() != Route::SaveForLater {
                    return;
                }
                this.try_again(cx);
            }),
            cx.observe(&session, |this, session, cx| {
                this.follow_account(cx);
                // A rede voltou: o que ela não entregou se pede de novo.
                if !session.read(cx).is_offline() {
                    this.forget_unreachable();
                }
                cx.notify();
            }),
            cx.observe(&player, |_, _, cx| cx.notify()),
        ];
        if let Some(list) = &list {
            subscriptions.push(cx.observe(list, |_, _, cx| cx.notify()));
        }
        let mut this = Self {
            session,
            router,
            player,
            offline,
            list,
            tab: Tab::All,
            details: HashMap::new(),
            account: None,
            _subscriptions: subscriptions,
        };
        this.follow_account(cx);
        this
    }

    /// O catálogo lido é de uma conta (o país muda a resposta).
    fn follow_account(&mut self, cx: &App) {
        let account = match self.session.read(cx).state() {
            AuthState::SignedIn { user, .. } => Some(user.id.0),
            _ => None,
        };
        if account != self.account {
            self.account = account;
            self.details.clear();
        }
    }

    fn forget_unreachable(&mut self) {
        self.details
            .retain(|_, detail| !matches!(detail, Detail::Unreachable));
    }

    /// Pede de novo o que a rede não entregou: a lista e os itens.
    fn try_again(&mut self, cx: &mut Context<Self>) {
        self.forget_unreachable();
        if let Some(list) = &self.list {
            list.update(cx, |list, cx| list.refresh(cx));
        }
        cx.notify();
    }

    /// Pede o catálogo de um item, uma vez.
    fn ask(&mut self, key: &SaveKey, cx: &mut Context<Self>) {
        if self.details.contains_key(key) {
            return;
        }
        let Some(api) = self.session.read(cx).api() else {
            return;
        };
        self.details.insert(key.clone(), Detail::Asked);
        let (kind, id) = key.clone();
        let read = crate::runtime::spawn(async move {
            let number = || {
                id.parse::<u64>()
                    .map_err(|_| ApiError::Decode("id que não é número".into()))
            };
            Ok::<_, ApiError>(match kind {
                SaveKind::Album => Item::Album(api.album(model::AlbumId(number()?)).await?),
                SaveKind::Track => Item::Track(api.track(model::TrackId(number()?)).await?),
                SaveKind::Artist => Item::Artist(api.artist(model::ArtistId(number()?)).await?),
                SaveKind::Playlist => {
                    Item::Playlist(api.playlist(&model::PlaylistId(id.clone())).await?)
                }
                SaveKind::Video => return Err(ApiError::Decode("vídeo é da F8".into())),
            })
        });
        let (key, account) = (key.clone(), self.account);
        cx.spawn(async move |this, cx| {
            let answer = read.await;
            let _ = this.update(cx, |this, cx| {
                if this.account != account {
                    return;
                }
                let detail = match answer {
                    Ok(Ok(item)) => Detail::Ready(Box::new(item)),
                    Ok(Err(ApiError::Status { status: 404, .. } | ApiError::Decode(_))) => {
                        Detail::Gone
                    }
                    _ => Detail::Unreachable,
                };
                this.details.insert(key, detail);
                cx.notify();
            });
        })
        .detach();
    }

    /// Os itens da aba, na ordem da lista.
    fn keys(&self, cx: &App) -> Vec<SaveKey> {
        let Some(list) = &self.list else {
            return Vec::new();
        };
        list.read(cx)
            .items()
            .iter()
            .filter(|key| self.tab.shows(key.0))
            .filter(|key| !matches!(self.details.get(*key), Some(Detail::Gone)))
            .cloned()
            .collect()
    }

    fn card_of(&self, item: &Item) -> CollectionCard {
        match item {
            Item::Album(album) => album_card(album),
            Item::Artist(artist) => artist_card(artist),
            Item::Playlist(playlist) => playlist_card(playlist, ""),
            Item::Track(track) => CollectionCard {
                cover: track
                    .album
                    .as_ref()
                    .and_then(|album| album.cover.as_ref())
                    .map(cards::cover_url),
                round: false,
                title: track.title.clone(),
                subtitle: cards::artists_names(&track.artists),
                subtitle_lines: 1,
                meta: String::new(),
                explicit: track.explicit,
                text_height: CARD_TEXT,
                route: Route::SaveForLater,
                play: PlayContext::List,
                subject: None,
                extra: Some(CardExtra::Track(Box::new(track.clone()))),
            },
        }
    }

    fn grid(&self, keys: Vec<SaveKey>, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let width = cards::COLLECTION_CARD_WIDTH;
        let view = cx.entity();
        let tidal = tidal.clone();
        page_grid(
            "save-later-grid",
            keys.len(),
            size(px(width), px(width + CARD_TEXT)),
            px(cards::CARD_GAP),
            move |index, _, cx| {
                let key = &keys[index];
                view.update(cx, |this, cx| {
                    this.ask(key, cx);
                    let id = format!("save-later-card-{index}");
                    match this.details.get(key) {
                        Some(Detail::Ready(item)) => cards::grid_card(
                            &id,
                            &this.card_of(item),
                            &this.router,
                            &this.player,
                            &tidal,
                            cx,
                        ),
                        _ => div()
                            .id(format!("{id}-skeleton"))
                            .test_support()
                            .size(px(width))
                            .rounded(px(radius::EXTRA_SMALL))
                            .bg(tidal.surface_10)
                            .into_any_element(),
                    }
                })
            },
        )
        .into_any_element()
    }

    fn tabs(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        h_flex()
            .w_full()
            .flex_wrap()
            .gap(px(8.0))
            .children(Tab::ALL.map(|tab| {
                let active = tab == self.tab;
                h_flex()
                    .id(format!("save-later-tab-{}", tab.slug()))
                    .test_support()
                    .h(px(36.0))
                    .px(px(space::SCALE[3]))
                    .items_center()
                    .cursor_pointer()
                    .rounded_full()
                    .bg(if active {
                        tidal.fill_30
                    } else {
                        tidal.window_bg
                    })
                    .text_color(if active { tidal.text_10 } else { tidal.text_20 })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tab = tab;
                        cx.notify();
                    }))
                    .child(with_text_style(div().child(tab.label()), typography::BODY))
            }))
            .into_any_element()
    }
}

impl Render for SaveLaterView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        let (loaded, failed) = self.list.as_ref().map_or((false, false), |list| {
            let list = list.read(cx);
            (list.loaded(), list.failed())
        });
        let keys = self.keys(cx);
        let body: AnyElement = if !keys.is_empty() {
            self.grid(keys, &tidal, cx)
        } else if loaded {
            offline::empty_state(
                "save-later-empty",
                "bookmark",
                "Nothing saved for later",
                self.tab.empty(),
                None,
                &tidal,
            )
        } else if self.session.read(cx).is_offline() {
            offline::blank(&self.offline, &tidal, cx)
        } else if failed {
            v_flex()
                .id("save-later-failed")
                .test_support()
                .w_full()
                .items_center()
                .gap(px(space::SCALE[3]))
                .py(px(space::SCALE[10]))
                .child(
                    with_text_style(
                        div().child("Couldn't load Save for Later"),
                        typography::PARAGRAPH_20,
                    )
                    .text_color(tidal.text_20),
                )
                .child(
                    Button::new("save-later-retry")
                        .ghost()
                        .label("Try again")
                        .on_click(cx.listener(|this, _, _, cx| this.try_again(cx))),
                )
                .into_any_element()
        } else {
            h_flex()
                .id("save-later-skeleton")
                .test_support()
                .w_full()
                .flex_wrap()
                .gap(px(cards::CARD_GAP))
                .children((0..5).map(|_| {
                    div()
                        .size(px(cards::COLLECTION_CARD_WIDTH))
                        .flex_shrink_0()
                        .rounded(px(radius::EXTRA_SMALL))
                        .bg(tidal.surface_10)
                }))
                .into_any_element()
        };
        v_flex()
            .id("save-later-page")
            .test_support()
            .w_full()
            .pt(px(space::SCALE[6]))
            .child(
                with_text_style(div().child("Save for Later"), typography::PAGE_TITLE)
                    .text_color(tidal.text_10),
            )
            .child(div().w_full().mt(px(24.0)).child(self.tabs(&tidal, cx)))
            .child(v_flex().w_full().mt(px(32.0)).child(body))
    }
}
