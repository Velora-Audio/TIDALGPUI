//! A página History: as escutas guardadas neste computador (a tabela
//! `listens` da biblioteca da conta), a mais nova primeiro, lidas em páginas
//! e montadas só no trecho à vista. "Clear history" apaga a tabela,
//! depois de confirmar.

use std::rc::Rc;

use gpui_kit::base::{InteractiveElementExt, TestSupportExt};
use gpui_kit::component::button::Button;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    Styled, Subscription, Window, div, px,
};
use tidalgpui_library::{HistoryCursor, Listen, TimeZone};
use tidalgpui_model as model;

use super::page_list::page_list;
use super::track_table::format_duration;
use crate::messages;
use crate::player::Player;
use crate::router::{Route, Router};
use crate::shared_library;
use crate::shell::dialogs::{self, Confirm, Request};
use crate::shell::track_menu::{self, TrackMenu};
use crate::shell::{offline, toast, with_text_style};
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};

/// Quantas escutas cada leitura traz.
const PAGE: usize = 100;
/// A quantas linhas do fim a página seguinte é pedida.
const NEAR_END: usize = 20;
/// A altura de uma linha.
const ROW_HEIGHT: f32 = 48.0;
pub struct HistoryView {
    router: Entity<Router>,
    player: Entity<Player>,
    rows: Rc<Vec<Listen>>,
    /// Onde a próxima página recomeça.
    next: Option<HistoryCursor>,
    /// A primeira página já respondeu.
    loaded: bool,
    loading: bool,
    failed: Option<String>,
    /// Cada releitura é outra geração: a resposta atrasada é descartada.
    era: u64,
    _subscriptions: Vec<Subscription>,
}

impl HistoryView {
    pub fn new(router: Entity<Router>, player: Entity<Player>, cx: &mut Context<Self>) -> Self {
        let mut subscriptions = vec![
            // Abrir a página relê: o que tocou desde a última vez entra.
            cx.observe(&router, |this, _, cx| {
                if this.is_open(cx) {
                    this.reload(cx);
                }
            }),
            cx.observe(&player, |_, _, cx| cx.notify()),
        ];
        if let Some(library) = shared_library::shared(cx) {
            // Outra conta (ou a saída): o que era dela sai na hora.
            subscriptions.push(cx.observe(&library, |this, _, cx| {
                this.forget();
                if this.is_open(cx) {
                    this.reload(cx);
                }
                cx.notify();
            }));
        }
        Self {
            router,
            player,
            rows: Rc::default(),
            next: None,
            loaded: false,
            loading: false,
            failed: None,
            era: 0,
            _subscriptions: subscriptions,
        }
    }

    #[cfg(test)]
    pub(crate) fn titles(&self) -> Vec<String> {
        self.rows.iter().map(|row| row.title.clone()).collect()
    }

    fn is_open(&self, cx: &App) -> bool {
        *self.router.read(cx).current() == Route::History
    }

    fn forget(&mut self) {
        self.era = self.era.wrapping_add(1);
        self.rows = Rc::default();
        self.next = None;
        self.loaded = false;
        self.loading = false;
        self.failed = None;
    }

    /// Lê do começo; as linhas de antes ficam até a resposta.
    fn reload(&mut self, cx: &mut Context<Self>) {
        self.era = self.era.wrapping_add(1);
        self.loading = false;
        self.read(None, cx);
    }

    fn read(&mut self, after: Option<HistoryCursor>, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let Some(library) =
            shared_library::shared(cx).and_then(|library| library.read(cx).handle())
        else {
            return;
        };
        self.loading = true;
        let era = self.era;
        let read = crate::runtime::spawn(async move { library.history(after, PAGE).await });
        cx.spawn(async move |this, cx| {
            let answer = read.await;
            let _ = this.update(cx, |this, cx| {
                if this.era != era {
                    return;
                }
                this.loading = false;
                this.loaded = true;
                match answer {
                    Ok(Ok(page)) => {
                        this.failed = None;
                        let mut rows = match after {
                            Some(_) => this.rows.as_ref().clone(),
                            None => Vec::new(),
                        };
                        rows.extend(page.items);
                        this.rows = Rc::new(rows);
                        this.next = page.next;
                    }
                    Ok(Err(error)) => {
                        log::warn!("o histórico não foi lido: {error}");
                        this.failed = Some(messages::HISTORY_LOAD_FAILED.text().into());
                        this.next = None;
                    }
                    Err(_) => this.next = None,
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Apaga todas as escutas da conta e relê.
    fn clear(&mut self, cx: &mut Context<Self>) {
        let Some(library) =
            shared_library::shared(cx).and_then(|library| library.read(cx).handle())
        else {
            return;
        };
        self.forget();
        // Nada é lido antes de o apagamento responder.
        self.loading = true;
        let era = self.era;
        let clear = crate::runtime::spawn(async move { library.clear_listens().await });
        cx.spawn(async move |this, cx| {
            let cleared = matches!(clear.await, Ok(Ok(())));
            let _ = this.update(cx, |this, cx| {
                if cleared {
                    toast::info(messages::HISTORY_CLEARED.text(), cx);
                } else {
                    toast::error(messages::HISTORY_CLEAR_FAILED.text(), cx);
                }
                if this.era == era {
                    this.loading = false;
                    this.reload(cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn ask_to_clear(view: Entity<Self>, window: &mut Window, cx: &mut App) {
        let confirm = Confirm {
            title: messages::HISTORY_CLEAR_TITLE.text(),
            body: messages::HISTORY_CLEAR_BODY.text(),
            action: messages::CLEAR_HISTORY.text(),
            run: Rc::new(move |cx| view.update(cx, |view, cx| view.clear(cx))),
        };
        dialogs::show(Request::Confirm(confirm), window, cx);
    }

    fn play(&mut self, id: model::TrackId, cx: &mut Context<Self>) {
        if self.player.read(cx).unplayable_offline(id, cx) {
            return;
        }
        self.player
            .update(cx, |player, cx| player.play_ids(&[id], cx));
    }

    fn row(&self, index: usize, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let id = format!("history-row-{index}");
        let Some(listen) = self.rows.get(index) else {
            return div().into_any_element();
        };
        let track = track_of(listen);
        let greyed = track
            .as_ref()
            .is_some_and(|track| self.player.read(cx).row_greyed(track, cx));
        let artists = listen
            .artists
            .iter()
            .map(|(_, name)| name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let title = if listen.title.is_empty() {
            messages::UNKNOWN_TRACK.text().to_string()
        } else {
            listen.title.clone()
        };
        let secondary = |text: String| {
            with_text_style(div().child(text), typography::PARAGRAPH_10)
                .text_color(tidal.text_30)
                .overflow_hidden()
                .text_ellipsis()
        };
        let view = cx.entity();
        let play = track.as_ref().map(|track| track.id);
        let row = h_flex()
            .id(id.clone())
            .on_double_click(move |_, _, cx| {
                if let Some(track) = play {
                    view.update(cx, |view, cx| view.play(track, cx));
                }
            })
            .test_support()
            .w_full()
            .h(px(ROW_HEIGHT))
            .items_center()
            .px(px(space::SCALE[2]))
            .gap(px(space::SCALE[4]))
            .cursor_pointer()
            .hover(|style| style.bg(tidal.fill_30))
            .when(greyed, |row| row.opacity(0.5))
            .child(
                with_text_style(div().child(title), typography::BODY)
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .text_color(tidal.text_10),
            )
            .child(secondary(artists).w(px(220.0)).flex_shrink_0())
            .child(secondary(listen.album_title.clone()).flex_1().min_w_0())
            .child(
                secondary(listen.started_on(&TimeZone::system()))
                    .w(px(110.0))
                    .flex_shrink_0(),
            )
            .child(
                secondary(format_duration(listen.duration_ms / 1000))
                    .w(px(56.0))
                    .flex_shrink_0(),
            );
        match track {
            Some(track) => track_menu::on_right_click(
                row,
                TrackMenu {
                    track,
                    queue_row: None,
                    player: self.player.clone(),
                    router: self.router.clone(),
                    offer_block: false,
                    playlist_row: None,
                },
            )
            .into_any_element(),
            None => row.into_any_element(),
        }
    }
}

/// A escuta como faixa (para tocar e abrir o menu); `None` quando o id não é
/// de faixa do catálogo.
fn track_of(listen: &Listen) -> Option<model::Track> {
    Some(model::Track {
        id: model::TrackId(listen.track_id.parse().ok()?),
        title: listen.title.clone(),
        version: None,
        duration_secs: listen.duration_ms / 1000,
        track_number: 0,
        volume_number: 0,
        explicit: false,
        ai: false,
        artists: listen
            .artists
            .iter()
            .map(|(id, name)| model::ArtistRef {
                id: model::ArtistId(id.parse().unwrap_or(0)),
                name: name.clone(),
                picture: None,
            })
            .collect(),
        album: listen.album_id.parse().ok().map(|id| model::AlbumRef {
            id: model::AlbumId(id),
            title: listen.album_title.clone(),
            cover: None,
        }),
        quality: None,
        streamable: true,
        isrc: None,
        date_added: None,
        added_by: None,
    })
}

impl Render for HistoryView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        // A biblioteca que abriu depois da navegação: lê agora.
        if !self.loaded && !self.loading {
            self.read(None, cx);
        }
        let view = cx.entity();
        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .child(
                with_text_style(
                    div().child(messages::HISTORY.text()),
                    typography::PAGE_TITLE,
                )
                .text_color(tidal.text_10),
            )
            .when(!self.rows.is_empty(), |header| {
                let view = view.clone();
                header.child(
                    div().id("history-clear").test_support().child(
                        Button::new("history-clear-button")
                            .rounded(px(radius::PILL))
                            .label(messages::CLEAR_HISTORY.text())
                            .on_click(move |_, window, cx| {
                                Self::ask_to_clear(view.clone(), window, cx)
                            }),
                    ),
                )
            });
        let body: AnyElement = if !self.rows.is_empty() {
            let count = self.rows.len();
            let tidal = tidal.clone();
            page_list(
                "history-table",
                count,
                px(ROW_HEIGHT),
                move |range, _, cx| {
                    view.update(cx, |this, cx| {
                        if range.end + NEAR_END >= this.rows.len()
                            && let Some(next) = this.next
                        {
                            this.read(Some(next), cx);
                        }
                        range.map(|index| this.row(index, &tidal, cx)).collect()
                    })
                },
            )
            .into_any_element()
        } else if let Some(notice) = &self.failed {
            with_text_style(div().child(notice.clone()), typography::PARAGRAPH_20)
                .text_color(tidal.text_20)
                .py(px(space::SCALE[10]))
                .into_any_element()
        } else if self.loaded && !self.loading {
            offline::empty_state(
                "history-empty",
                "clock",
                messages::NO_RECENT_PLAYS.text(),
                messages::PLAYED_TRACKS_HERE.text(),
                None,
                &tidal,
            )
        } else {
            div()
                .id("history-loading")
                .test_support()
                .into_any_element()
        };
        v_flex()
            .id("history-page")
            .test_support()
            .w_full()
            .pt(px(space::SCALE[6]))
            .gap(px(space::SCALE[4]))
            .child(header)
            .child(body)
    }
}
