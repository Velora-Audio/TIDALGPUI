//! Os artistas e as faixas bloqueados (Settings > Blocked, d-conta §33–34):
//! as duas listas, cada linha com *Unblock*. A linha some no clique; a
//! recusa a devolve (o aviso sai do [`Player`]).
//!
//! As listas são do player (otimistas); a página só busca os nomes dos ids.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::Button;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Subscription, Window, div, px,
};
use tidalgpui_model::UserId;
use tidalgpui_tidal::api::TidalApi;

use super::settings::{COLUMN_WIDTH, label_owned, note, section, setting};
use crate::blocks::BlockTarget;
use crate::messages::{self, Message};
use crate::player::Player;
use crate::router::{Route, Router};
use crate::session::{AuthState, Session};
use crate::shell::with_text_style;
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};

#[cfg(test)]
mod tests;

/// Quantos nomes são pedidos ao TIDAL de cada vez.
const NAMES_AT_ONCE: usize = 6;

/// O que uma linha mostra de um bloqueado.
#[derive(Clone)]
struct Name {
    title: String,
    /// Os artistas da faixa; vazio num artista.
    detail: String,
}

/// A página dos bloqueados.
pub struct BlockedView {
    player: Entity<Player>,
    session: Entity<Session>,
    /// Os nomes que chegaram; `None` = o TIDAL não o deu.
    names: HashMap<BlockTarget, Option<Name>>,
    /// O que já foi pedido (chegado ou a caminho).
    asked: HashSet<BlockTarget>,
    /// A conta dona dos nomes.
    user: Option<UserId>,
    /// Sobe a cada troca de conta: a resposta da anterior é descartada.
    era: u64,
    /// A página é a aberta.
    open: bool,
    _subscriptions: [Subscription; 3],
}

impl BlockedView {
    pub(crate) fn new(
        router: Entity<Router>,
        player: Entity<Player>,
        session: Entity<Session>,
        cx: &mut Context<Self>,
    ) -> Self {
        let _subscriptions = [
            cx.observe(&router, |this, router, cx| {
                let open = *router.read(cx).current() == Route::Blocked;
                if open && !this.open {
                    this.opened(cx);
                }
                this.open = open;
            }),
            cx.observe(&player, |this, _, cx| {
                if this.open {
                    this.load_names(cx);
                    cx.notify();
                }
            }),
            cx.observe(&session, |this, _, cx| this.account_changed(cx)),
        ];
        let user = signed_in(session.read(cx));
        Self {
            player,
            session,
            names: HashMap::new(),
            asked: HashSet::new(),
            user,
            era: 0,
            open: false,
            _subscriptions,
        }
    }

    /// Abrir relê as listas (podem ter mudado em outro aparelho) e pede de
    /// novo os nomes que falharam.
    fn opened(&mut self, cx: &mut Context<Self>) {
        self.names.retain(|_, name| name.is_some());
        self.asked.retain(|target| self.names.contains_key(target));
        self.player
            .update(cx, |player, cx| player.refresh_block_lists(cx));
        self.load_names(cx);
        cx.notify();
    }

    fn account_changed(&mut self, cx: &mut Context<Self>) {
        let user = signed_in(self.session.read(cx));
        if user != self.user {
            self.user = user;
            self.era += 1;
            self.names.clear();
            self.asked.clear();
            cx.notify();
        }
    }

    /// Pede os nomes que faltam, em levas.
    fn load_names(&mut self, cx: &mut Context<Self>) {
        let Some(api) = self.session.read(cx).api() else {
            return;
        };
        let lists = self.player.read(cx).block_lists();
        let missing: Vec<BlockTarget> = lists
            .artists
            .into_iter()
            .map(BlockTarget::Artist)
            .chain(lists.tracks.into_iter().map(BlockTarget::Track))
            .filter(|target| self.asked.insert(*target))
            .collect();
        if missing.is_empty() {
            return;
        }
        let era = self.era;
        cx.spawn(async move |this, cx| {
            for batch in missing.chunks(NAMES_AT_ONCE) {
                let reads: Vec<_> = batch
                    .iter()
                    .map(|&target| {
                        let api = Arc::clone(&api);
                        let read =
                            crate::runtime::spawn(async move { read_name(&api, target).await });
                        (target, read)
                    })
                    .collect();
                let mut names = Vec::with_capacity(reads.len());
                for (target, read) in reads {
                    names.push((target, read.await.ok().flatten()));
                }
                let current = this.update(cx, |view, cx| {
                    if view.era != era {
                        return false;
                    }
                    view.names.extend(names);
                    cx.notify();
                    true
                });
                if !matches!(current, Ok(true)) {
                    return;
                }
            }
        })
        .detach();
    }

    fn row(&self, target: BlockTarget, tidal: &Palette) -> AnyElement {
        let (kind, id, unknown) = match target {
            BlockTarget::Artist(id) => ("artist", id.0, messages::BLOCKED_UNKNOWN_ARTIST),
            BlockTarget::Track(id) => ("track", id.0, messages::BLOCKED_UNKNOWN_SONG),
        };
        let name = match self.names.get(&target) {
            Some(Some(name)) => name.clone(),
            Some(None) => Name {
                title: unknown.text().to_string(),
                detail: id.to_string(),
            },
            None => Name {
                title: messages::BLOCKED_LOADING.text().to_string(),
                detail: String::new(),
            },
        };
        let spoken = if name.detail.is_empty() {
            name.title.clone()
        } else {
            format!("{} · {}", name.title, name.detail)
        };
        let element = format!("blocked-{kind}-{id}");
        let player = self.player.clone();
        let detail = (!name.detail.is_empty()).then_some(name.detail);
        h_flex()
            .id(element.clone())
            .aria_label(spoken.clone())
            .test_support()
            .w_full()
            .items_center()
            .gap(px(space::SCALE[4]))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(label_owned(name.title, detail, tidal)),
            )
            .child(
                Button::new(format!("{element}-unblock"))
                    .rounded(px(radius::PILL))
                    .label(messages::UNBLOCK.text())
                    .accessibility_label(messages::UNBLOCK_NAMED.fill(&[("name", &spoken)]))
                    .on_click(move |_, _, cx| {
                        player.update(cx, |player, cx| match target {
                            BlockTarget::Artist(id) => player.unblock_artist(id, cx),
                            BlockTarget::Track(id) => player.unblock_track(id, cx),
                        })
                    }),
            )
            .into_any_element()
    }

    fn list(
        &self,
        slug: &'static str,
        title: Message,
        empty: (&'static str, Message),
        targets: Vec<BlockTarget>,
        tidal: &Palette,
    ) -> AnyElement {
        let body = if targets.is_empty() {
            div()
                .id(empty.0)
                .test_support()
                .child(note(empty.1.text(), tidal))
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .gap(px(space::SCALE[4]))
                .children(targets.into_iter().map(|target| self.row(target, tidal)))
                .into_any_element()
        };
        section(slug, title, body, tidal)
    }

    /// Antes de as listas chegarem: a espera, ou a falha com o *Retry*.
    fn unread(&self, tidal: &Palette, cx: &Context<Self>) -> AnyElement {
        if self.player.read(cx).block_lists_loading() {
            return note(messages::BLOCKED_LOADING.text(), tidal);
        }
        let player = self.player.clone();
        div()
            .id("blocked-retry")
            .test_support()
            .w_full()
            .child(setting(
                messages::BLOCKED_FAILED.text(),
                None,
                Button::new("blocked-retry-button")
                    .rounded(px(radius::PILL))
                    .label(messages::BLOCKED_RETRY.text())
                    .on_click(move |_, _, cx| {
                        player.update(cx, |player, cx| player.refresh_block_lists(cx))
                    }),
                tidal,
            ))
            .into_any_element()
    }
}

/// A conta logada, quando há.
fn signed_in(session: &Session) -> Option<UserId> {
    match session.state() {
        AuthState::SignedIn { user, .. } => Some(user.id),
        _ => None,
    }
}

async fn read_name(api: &TidalApi, target: BlockTarget) -> Option<Name> {
    match target {
        BlockTarget::Artist(id) => api.artist(id).await.ok().map(|artist| Name {
            title: artist.name,
            detail: String::new(),
        }),
        BlockTarget::Track(id) => api.track(id).await.ok().map(|track| Name {
            title: track.title,
            detail: track
                .artists
                .into_iter()
                .map(|artist| artist.name)
                .collect::<Vec<_>>()
                .join(", "),
        }),
    }
}

impl Render for BlockedView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        let player = self.player.read(cx);
        let body = if player.block_lists_loaded() {
            let lists = player.block_lists();
            vec![
                self.list(
                    "blocked-artists",
                    messages::BLOCKED_ARTISTS,
                    ("blocked-artists-empty", messages::BLOCKED_NO_ARTISTS),
                    lists.artists.into_iter().map(BlockTarget::Artist).collect(),
                    &tidal,
                ),
                self.list(
                    "blocked-tracks",
                    messages::BLOCKED_SONGS,
                    ("blocked-tracks-empty", messages::BLOCKED_NO_SONGS),
                    lists.tracks.into_iter().map(BlockTarget::Track).collect(),
                    &tidal,
                ),
            ]
        } else {
            vec![self.unread(&tidal, cx)]
        };
        v_flex().w_full().items_center().child(
            v_flex()
                .w_full()
                .max_w(px(COLUMN_WIDTH))
                .gap(px(space::SCALE[7]))
                .pt(px(space::SCALE[5]))
                .child(
                    v_flex()
                        .gap(px(space::SCALE[3]))
                        .child(
                            with_text_style(
                                div().child(messages::BLOCKED.text()),
                                typography::PAGE_TITLE,
                            )
                            .text_color(tidal.text_10),
                        )
                        .child(note(messages::BLOCKED_HELP.text(), &tidal)),
                )
                .children(body),
        )
    }
}
