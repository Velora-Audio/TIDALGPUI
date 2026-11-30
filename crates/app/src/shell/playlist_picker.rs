//! "Add to playlist": o submenu do menu de faixa (Create new playlist, Show
//! all playlists, Recent) e o seletor filtrado que o "Show all playlists"
//! abre num diálogo, com o foco no filtro. Digitar escolhe o primeiro que
//! casa; as setas movem a escolha e Enter adiciona a ela.

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::input::{Input, InputEvent, InputState, MoveDown, MoveUp};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, InteractiveElement, IntoElement, ParentElement,
    Render, StatefulInteractiveElement, Styled, Subscription, Window, div, px,
};
use tidalgpui_model as model;
use tidalgpui_model::PlaylistId;

use super::dialogs::{self, Request};
use super::{icon, with_text_style};
use crate::messages;
use crate::playlists::{self, Playlists};
use crate::theme::ActiveTidalTheme;
use crate::theme::tokens::{space, typography};

/// Quantas playlists o "Recent" do submenu mostra: o pedido item 3 quer 10
/// (o TIDAL/TidalFast mostra 4).
const RECENT: usize = 10;
/// A altura da lista do seletor antes de rolar.
const LIST_HEIGHT: f32 = 320.0;
const ROW_HEIGHT: f32 = 42.0;
/// A largura do submenu.
const SUBMENU_WIDTH: f32 = 200.0;

/// Os itens do submenu "Add to playlist" para as faixas dadas.
pub(super) fn submenu(menu: PopupMenu, tracks: &[model::Track], cx: &App) -> PopupMenu {
    let create = tracks.to_vec();
    let all = tracks.to_vec();
    let mut menu = menu
        .min_w(px(SUBMENU_WIDTH))
        .max_w(px(SUBMENU_WIDTH))
        .item(
            PopupMenuItem::new(messages::CREATE_NEW_PLAYLIST.text())
                .icon(icon("note-plus", 16.0))
                .on_click(move |_, window, cx| {
                    let tracks = create.iter().map(|track| track.id).collect();
                    dialogs::show(
                        Request::Create {
                            name: String::new(),
                            tracks,
                        },
                        window,
                        cx,
                    );
                }),
        )
        .item(
            PopupMenuItem::new(messages::SHOW_ALL_PLAYLISTS.text()).on_click(
                move |_, window, cx| {
                    dialogs::show(Request::Picker(all.clone()), window, cx);
                },
            ),
        );
    let Some(playlists) = playlists::shared(cx) else {
        return menu;
    };
    let recent = playlists.read(cx).recent(RECENT);
    if recent.is_empty() {
        return menu;
    }
    menu = menu.separator().label(messages::RECENT.text());
    for (id, name) in recent {
        let tracks = tracks.to_vec();
        let playlists = playlists.clone();
        menu = menu.item(PopupMenuItem::new(name).on_click(move |_, _, cx| {
            playlists.update(cx, |playlists, cx| {
                playlists.add(id.clone(), tracks.clone(), cx)
            });
        }));
    }
    menu
}

/// As playlists cujo título contém o filtro (sem diferenciar maiúsculas).
fn matching<'a>(playlists: &'a [model::Playlist], query: &str) -> Vec<&'a model::Playlist> {
    let needle = query.trim().to_lowercase();
    playlists
        .iter()
        .filter(|playlist| playlist.title.to_lowercase().contains(&needle))
        .collect()
}

/// O seletor terminou: uma playlist foi escolhida.
pub(super) struct Chosen;

/// O seletor filtrado de playlists.
pub(super) struct PlaylistPicker {
    playlists: Entity<Playlists>,
    tracks: Vec<model::Track>,
    input: Entity<InputState>,
    /// A escolha do teclado entre as que casam.
    highlighted: Option<usize>,
    _input: Subscription,
    _playlists: Subscription,
}

impl EventEmitter<Chosen> for PlaylistPicker {}

impl PlaylistPicker {
    pub(super) fn new(
        playlists: Entity<Playlists>,
        tracks: Vec<model::Track>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder(messages::FILTER_PLAYLISTS.text()));
        let _input = cx.subscribe(&input, |this, input, event, cx| match event {
            InputEvent::Change => {
                let typed = !input.read(cx).value().trim().is_empty();
                this.highlighted = typed.then_some(0);
                cx.notify();
            }
            InputEvent::PressEnter { .. } => this.submit(cx),
            _ => {}
        });
        let _playlists = cx.observe(&playlists, |_, _, cx| cx.notify());
        Self {
            playlists,
            tracks,
            input,
            highlighted: None,
            _input,
            _playlists,
        }
    }

    pub(super) fn input(&self) -> &Entity<InputState> {
        &self.input
    }

    fn matches(&self, cx: &App) -> Vec<(PlaylistId, String)> {
        let query = self.input.read(cx).value();
        matching(self.playlists.read(cx).all(), &query)
            .into_iter()
            .map(|playlist| (playlist.id.clone(), playlist.title.clone()))
            .collect()
    }

    /// Enter: adiciona à escolhida, se há uma.
    pub(super) fn submit(&mut self, cx: &mut Context<Self>) {
        let matches = self.matches(cx);
        if let Some((id, _)) = self.highlighted.and_then(|index| matches.get(index)) {
            self.choose(id.clone(), cx);
        }
    }

    fn choose(&mut self, id: PlaylistId, cx: &mut Context<Self>) {
        let tracks = std::mem::take(&mut self.tracks);
        if tracks.is_empty() {
            return;
        }
        // Primeiro o diálogo fecha: a pergunta de duplicata abre outro.
        cx.emit(Chosen);
        let playlists = self.playlists.clone();
        cx.defer(move |cx| {
            playlists.update(cx, |playlists, cx| playlists.add(id, tracks, cx));
        });
    }

    fn step(&mut self, down: bool, cx: &mut Context<Self>) {
        let count = self.matches(cx).len();
        if count == 0 {
            return;
        }
        let last = count - 1;
        self.highlighted = Some(match (self.highlighted, down) {
            (None, true) => 0,
            (None, false) => last,
            (Some(index), true) => (index + 1).min(last),
            (Some(index), false) => index.saturating_sub(1),
        });
        cx.notify();
    }
}

impl Render for PlaylistPicker {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        let matches = self.matches(cx);
        let empty = if self.input.read(cx).value().trim().is_empty() {
            messages::NO_EDITABLE_PLAYLISTS.text()
        } else {
            messages::NO_MATCHING_PLAYLISTS.text()
        };
        let mut list = v_flex()
            .id("playlist-picker-list")
            .w_full()
            .max_h(px(LIST_HEIGHT))
            .overflow_y_scroll();
        if matches.is_empty() {
            list = list.child(
                with_text_style(
                    div()
                        .id("playlist-picker-empty")
                        .aria_label(empty)
                        .test_support()
                        .child(empty),
                    typography::PARAGRAPH_10,
                )
                .text_color(tidal.text_30),
            );
        }
        for (index, (id, name)) in matches.into_iter().enumerate() {
            let row = div()
                .id(format!("playlist-picker-row-{}", id.0))
                .aria_label(name.clone())
                .on_click(cx.listener(move |this, _, _, cx| this.choose(id.clone(), cx)))
                .test_support()
                .w_full()
                .flex_shrink_0()
                .h(px(ROW_HEIGHT))
                .px(px(space::SCALE[3]))
                .flex()
                .items_center()
                .rounded(px(4.0))
                .cursor_pointer()
                .hover(|style| style.bg(tidal.fill_30))
                .when(self.highlighted == Some(index), |row| row.bg(tidal.fill_30))
                .child(
                    with_text_style(div().child(name), typography::BODY)
                        .overflow_hidden()
                        .text_ellipsis(),
                );
            list = list.child(row);
        }
        v_flex()
            .w_full()
            .gap(px(space::SCALE[3]))
            .on_action(cx.listener(|this, _: &MoveDown, _, cx| this.step(true, cx)))
            .on_action(cx.listener(|this, _: &MoveUp, _, cx| this.step(false, cx)))
            .child(Input::new(&self.input).id("playlist-picker-input"))
            .child(list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn playlist(title: &str) -> model::Playlist {
        model::Playlist {
            id: PlaylistId(title.into()),
            title: title.into(),
            description: None,
            creator_name: None,
            image: None,
            square_image: None,
            number_of_tracks: 0,
            duration_secs: 0,
            last_updated: None,
            public: None,
            followers: None,
        }
    }

    /// O pedido item 3: o "RECENT" do submenu lista 10.
    #[test]
    fn recent_lists_ten() {
        assert_eq!(RECENT, 10);
    }

    #[test]
    fn filter_ignores_case_and_surrounding_spaces() {
        let all = [playlist("My Friday"), playlist("Road trip")];
        let titles: Vec<&str> = matching(&all, "  FRI ")
            .iter()
            .map(|playlist| playlist.title.as_str())
            .collect();
        assert_eq!(titles, ["My Friday"]);
        assert_eq!(matching(&all, "").len(), 2);
        assert!(matching(&all, "zzz").is_empty());
    }
}
