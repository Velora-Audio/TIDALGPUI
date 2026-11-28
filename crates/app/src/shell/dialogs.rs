//! Os diálogos de playlist (`dialogs.rs` do TidalFast): criar, editar,
//! apagar, a pergunta de duplicata, o seletor de playlists e o nome de
//! pasta.
//!
//! Um de cada vez, sobre um fundo escurecido. Enter envia, Esc fecha e o
//! clique fora do cartão fecha. Enquanto há um aberto os atalhos da shell
//! que usam teclas de texto ficam quietos ([`super::keys`]).
//!
//! Quem abre chama [`show`]; as escritas são de [`crate::playlists`].

use std::fmt::Display;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::base::TestSupportExt;
use gpui_kit::base::animation::cubic_bezier;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Animation, AnimationExt, AnyElement, App, AppContext, BoxShadow, Context, Entity, FocusHandle,
    Focusable, Global, Hsla, InteractiveElement, IntoElement, KeyBinding, ObjectFit, ParentElement,
    PathPromptOptions, Render, StatefulInteractiveElement, Styled, StyledImage, Subscription,
    Window, actions, div, img, point, px,
};
use tidalgpui_model as model;
use tidalgpui_model::{PlaylistId, TrackId};

use super::playlist_picker::{Chosen, PlaylistPicker};
use super::{icon, like, toast, with_text_style};
use crate::messages;
use crate::playlists::{Changes, Draft, Event, Playlists};
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::typography;

#[cfg(test)]
mod tests;

actions!(dialog, [Close, Submit]);

const CONTEXT: &str = "Dialog";

/// O limite da descrição, em caracteres.
const DESCRIPTION_LIMIT: usize = 500;
/// A capa escolhida: no máximo 20 MB (o limite da preparação no `tidal`).
const COVER_LIMIT: u64 = 20 * 1024 * 1024;

/// Os cartões do TIDAL e os demais.
const WIDE: f32 = 570.0;
const NARROW: f32 = 420.0;
const COVER: f32 = 150.0;
/// O respiro mínimo entre o cartão e a janela.
const MARGIN: f32 = 25.0;
const BACKDROP_FADE: std::time::Duration = std::time::Duration::from_millis(350);
const CARD_FADE: std::time::Duration = std::time::Duration::from_millis(200);

pub(super) fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("escape", Close, Some(CONTEXT)),
        KeyBinding::new("enter", Submit, Some(CONTEXT)),
    ]);
}

/// O diálogo pedido.
pub(super) enum Request {
    /// "Create playlist", com o título já preenchido e as faixas que entram.
    Create {
        name: String,
        tracks: Vec<TrackId>,
    },
    Edit(PlaylistId),
    ConfirmDelete(PlaylistId),
    /// "Show all playlists": o seletor filtrado.
    Picker(Vec<model::Track>),
    /// "New folder"; com `playlist`, ela vai para a pasta nova.
    NewFolder {
        playlist: Option<PlaylistId>,
    },
    RenameFolder {
        id: String,
    },
    /// Uma ação que não se desfaz: pergunta antes.
    Confirm(Confirm),
}

/// A pergunta antes de apagar algo: o botão vermelho roda `run`.
pub(super) struct Confirm {
    pub title: &'static str,
    pub body: &'static str,
    pub action: &'static str,
    pub run: Rc<dyn Fn(&mut App)>,
}

struct Shared(Entity<Dialogs>);

impl Global for Shared {}

/// Publica o anfitrião da shell para [`show`].
pub(super) fn install(dialogs: &Entity<Dialogs>, cx: &mut App) {
    cx.set_global(Shared(dialogs.clone()));
}

/// Abre o diálogo pedido (no lugar do que houver); sem shell, não faz nada.
pub(super) fn show(request: Request, window: &mut Window, cx: &mut App) {
    if let Some(shared) = cx.try_global::<Shared>().map(|shared| shared.0.clone()) {
        shared.update(cx, |dialogs, cx| dialogs.show(request, window, cx));
    }
}

/// "Create playlist" ou "Edit playlist".
struct Form {
    /// A playlist editada; `None` cria uma.
    edit: Option<PlaylistId>,
    tracks: Vec<TrackId>,
    title: Entity<InputState>,
    description: Entity<TextareaState>,
    /// O que os campos mostravam ao abrir: só a mudança é enviada.
    initial: (String, String),
    /// A escolha do usuário no "Make it public".
    public: Option<bool>,
    cover: Option<(PathBuf, Vec<u8>)>,
    /// O pedido no ar.
    busy: Option<u64>,
    _title: Subscription,
    _description: Subscription,
}

enum Open {
    Form(Box<Form>),
    Delete(PlaylistId),
    Confirm(Confirm),
    Duplicates {
        playlist: PlaylistId,
        name: String,
        tracks: Vec<model::Track>,
        duplicates: Vec<String>,
    },
    Picker {
        picker: Entity<PlaylistPicker>,
        _chosen: Subscription,
    },
    Folder {
        /// A pasta renomeada; `None` cria uma.
        rename: Option<String>,
        /// A playlist que vai para a pasta nova.
        playlist: Option<PlaylistId>,
        name: Entity<InputState>,
        _name: Subscription,
    },
}

/// O anfitrião dos diálogos: uma entidade da shell.
pub(super) struct Dialogs {
    playlists: Entity<Playlists>,
    open: Option<Open>,
    focus: FocusHandle,
    /// Um diálogo que nasceu sem janela pega o foco ao ser desenhado.
    wants_focus: bool,
    /// Numera as aberturas, para uma resposta de outra não entrar.
    serial: u64,
    _events: Subscription,
    _playlists: Subscription,
}

impl Dialogs {
    pub(super) fn new(playlists: Entity<Playlists>, cx: &mut Context<Self>) -> Self {
        let _events = cx.subscribe(&playlists, |this, _, event, cx| this.on_event(event, cx));
        let _playlists = cx.observe(&playlists, |this, playlists, cx| {
            // A playlist que sumir leva o diálogo dela.
            let gone = match &this.open {
                Some(Open::Delete(id)) => !playlists.read(cx).owns(id),
                Some(Open::Form(form)) => form
                    .edit
                    .as_ref()
                    .is_some_and(|id| !playlists.read(cx).owns(id)),
                _ => false,
            };
            if gone {
                this.close(cx);
            }
            cx.notify();
        });
        Self {
            playlists,
            open: None,
            focus: cx.focus_handle(),
            wants_focus: false,
            serial: 0,
            _events,
            _playlists,
        }
    }

    pub(super) fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub(super) fn close(&mut self, cx: &mut Context<Self>) {
        if self.open.take().is_some() {
            self.wants_focus = false;
            cx.notify();
        }
    }

    fn on_event(&mut self, event: &Event, cx: &mut Context<Self>) {
        match event {
            Event::Duplicates {
                playlist,
                name,
                tracks,
                duplicates,
            } => {
                self.replace(
                    Open::Duplicates {
                        playlist: playlist.clone(),
                        name: name.clone(),
                        tracks: tracks.clone(),
                        duplicates: duplicates.clone(),
                    },
                    cx,
                );
                self.wants_focus = true;
            }
            Event::Reset => self.close(cx),
            Event::Saved { request, ok } => {
                let Some(Open::Form(form)) = &mut self.open else {
                    return;
                };
                if form.busy != Some(*request) {
                    return;
                }
                if *ok {
                    self.close(cx);
                } else {
                    form.busy = None;
                    cx.notify();
                }
            }
        }
    }

    fn replace(&mut self, open: Open, cx: &mut Context<Self>) {
        self.serial += 1;
        self.open = Some(open);
        cx.notify();
    }

    fn show(&mut self, request: Request, window: &mut Window, cx: &mut Context<Self>) {
        let open = match request {
            Request::Create { name, tracks } => {
                self.form(None, tracks, name, String::new(), window, cx)
            }
            Request::Edit(id) => {
                let Some(playlist) = self.playlists.read(cx).get(&id) else {
                    return;
                };
                let title = playlist.title.clone();
                let description = playlist.description.clone().unwrap_or_default();
                self.playlists
                    .update(cx, |playlists, cx| playlists.ensure_visibility(&id, cx));
                self.form(Some(id), Vec::new(), title, description, window, cx)
            }
            Request::ConfirmDelete(id) => Open::Delete(id),
            Request::Confirm(confirm) => Open::Confirm(confirm),
            Request::Picker(tracks) => {
                let playlists = self.playlists.clone();
                let picker = cx.new(|cx| PlaylistPicker::new(playlists, tracks, window, cx));
                let _chosen = cx.subscribe(&picker, |this, _, _: &Chosen, cx| this.close(cx));
                Open::Picker { picker, _chosen }
            }
            Request::NewFolder { playlist } => {
                self.folder(None, playlist, String::new(), window, cx)
            }
            Request::RenameFolder { id } => {
                let Some(name) = self
                    .playlists
                    .read(cx)
                    .folders()
                    .find(|folder| folder.id == id)
                    .map(|folder| folder.name.clone())
                else {
                    return;
                };
                self.folder(Some(id), None, name, window, cx)
            }
        };
        // O campo de texto, se há, recebe o foco; senão o próprio diálogo.
        let focus = match &open {
            Open::Form(form) => form.title.read(cx).focus_handle(cx),
            Open::Folder { name, .. } => name.read(cx).focus_handle(cx),
            Open::Picker { picker, .. } => picker.read(cx).input().read(cx).focus_handle(cx),
            Open::Delete(_) | Open::Confirm(_) | Open::Duplicates { .. } => self.focus.clone(),
        };
        self.replace(open, cx);
        self.wants_focus = false;
        window.focus(&focus, cx);
    }

    fn form(
        &mut self,
        edit: Option<PlaylistId>,
        tracks: Vec<TrackId>,
        title: String,
        description: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Open {
        let initial = (title.clone(), description.clone());
        let title = cx.new(|cx| InputState::new(window, cx).default_value(title));
        let description = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(messages::WRITE_DESCRIPTION.text())
                .default_value(description)
        });
        let _title = cx.subscribe_in(&title, window, |this, _, event, _, cx| match event {
            InputEvent::PressEnter { .. } => this.submit(cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        });
        let _description =
            cx.subscribe_in(&description, window, |_, description, event, window, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                let value = description.read(cx).value();
                if let Some((end, _)) = value.char_indices().nth(DESCRIPTION_LIMIT) {
                    let kept = value[..end].to_string();
                    description.update(cx, |state, cx| {
                        state.set_value(kept, window, cx);
                        // O cursor volta ao fim do que ficou.
                        state.set_cursor_position(
                            gpui_kit::component::input::Position::new(u32::MAX, u32::MAX),
                            window,
                            cx,
                        );
                    });
                }
                cx.notify();
            });
        Open::Form(Box::new(Form {
            edit,
            tracks,
            title,
            description,
            initial,
            public: None,
            cover: None,
            busy: None,
            _title,
            _description,
        }))
    }

    fn folder(
        &mut self,
        rename: Option<String>,
        playlist: Option<PlaylistId>,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Open {
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(messages::NAME_FOLDER.text())
                .default_value(name)
        });
        let _name = cx.subscribe(&name, |this, _, event, cx| match event {
            InputEvent::PressEnter { .. } => this.submit(cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        });
        Open::Folder {
            rename,
            playlist,
            name,
            _name,
        }
    }

    /// O botão principal e o Enter.
    fn submit(&mut self, cx: &mut Context<Self>) {
        let playlists = self.playlists.clone();
        match &mut self.open {
            None => {}
            Some(Open::Form(form)) => {
                let title = form.title.read(cx).value().trim().to_string();
                if title.is_empty() || form.busy.is_some() {
                    return;
                }
                let description = form.description.read(cx).value().to_string();
                let cover = form.cover.as_ref().map(|(_, bytes)| bytes.clone());
                match form.edit.clone() {
                    None => {
                        let draft = Draft {
                            title,
                            description: description.trim().to_string(),
                            public: form.public.unwrap_or(false),
                            tracks: form.tracks.clone(),
                            cover,
                        };
                        form.busy =
                            playlists.update(cx, |playlists, cx| playlists.create(draft, cx));
                        cx.notify();
                    }
                    Some(id) => {
                        let known = playlists.read(cx).visibility(&id);
                        let changes = Changes {
                            title: (title != form.initial.0).then_some(title),
                            description: (description != form.initial.1)
                                .then(|| description.trim().to_string()),
                            public: form.public.filter(|public| Some(*public) != known),
                        };
                        // Só a capa faz o diálogo esperar a resposta.
                        let uploading = cover.is_some();
                        let request = playlists
                            .update(cx, |playlists, cx| playlists.update(id, changes, cover, cx));
                        if uploading && request.is_some() {
                            form.busy = request;
                            cx.notify();
                        } else {
                            self.close(cx);
                        }
                    }
                }
            }
            Some(Open::Delete(id)) => {
                let id = id.clone();
                self.close(cx);
                playlists.update(cx, |playlists, cx| playlists.delete(id, cx));
            }
            Some(Open::Confirm(confirm)) => {
                let run = confirm.run.clone();
                self.close(cx);
                // A ação mexe em outras entidades: fora deste update.
                cx.defer(move |cx| run(cx));
            }
            Some(Open::Duplicates {
                playlist, tracks, ..
            }) => {
                let (id, tracks) = (playlist.clone(), std::mem::take(tracks));
                self.close(cx);
                playlists.update(cx, |playlists, cx| playlists.add_now(id, tracks, cx));
            }
            Some(Open::Picker { picker, .. }) => {
                let picker = picker.clone();
                // O seletor avisa de volta: fora deste update.
                cx.defer(move |cx| picker.update(cx, |picker, cx| picker.submit(cx)));
            }
            Some(Open::Folder {
                rename,
                playlist,
                name,
                ..
            }) => {
                let name = name.read(cx).value().trim().to_string();
                if name.is_empty() {
                    return;
                }
                let (rename, playlist) = (rename.clone(), playlist.clone());
                self.close(cx);
                playlists.update(cx, |playlists, cx| match rename {
                    Some(id) => playlists.rename_folder(id, name, cx),
                    None => playlists.create_folder(name, playlist, cx),
                });
            }
        }
    }

    /// Pede um arquivo ao sistema e o põe como capa do formulário.
    fn choose_cover(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(messages::CHOOSE.text().into()),
        });
        let serial = self.serial;
        cx.spawn(async move |this, cx| {
            let chosen = match paths.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Ok(None)) | Err(_) => None,
                Ok(Err(error)) => {
                    log::warn!("o seletor de arquivos falhou: {error}");
                    None
                }
            };
            let Some(path) = chosen else {
                return;
            };
            let read = cx
                .background_executor()
                .spawn(async move { read_cover(&path).map(|bytes| (path, bytes)) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.serial != serial {
                    return;
                }
                let Some(Open::Form(form)) = &mut this.open else {
                    return;
                };
                match read {
                    Some(cover) => form.cover = Some(cover),
                    None => toast::error(messages::CHOOSE_COVER_REFUSED.text(), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn form_body(&self, form: &Form, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let editing = form.edit.is_some();
        let heading = if editing {
            messages::EDIT_PLAYLIST.text()
        } else {
            messages::CREATE_PLAYLIST.text()
        };
        let title_empty = form.title.read(cx).value().trim().is_empty();
        let count = messages::DESCRIPTION_COUNT.fill(&[
            ("count", &form.description.read(cx).value().chars().count()),
            ("limit", &DESCRIPTION_LIMIT),
        ]);
        let public = form.public.unwrap_or_else(|| {
            form.edit
                .as_ref()
                .and_then(|id| self.playlists.read(cx).visibility(id))
                .unwrap_or(false)
        });
        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .child(heading_text(heading, typography::HEADING_10))
            .child(close_button(24.0, cx));
        let details = v_flex()
            .flex_1()
            .min_w_0()
            .gap(px(12.0))
            .child(
                v_flex()
                    .w_full()
                    .h(px(72.0))
                    .px(px(8.0))
                    .py(px(8.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(tidal.divider_20)
                    .child(
                        div()
                            .px(px(12.0))
                            .text_size(px(12.0))
                            .line_height(px(17.0))
                            .text_color(tidal.text_muted)
                            .child(messages::TITLE_LABEL.text()),
                    )
                    .child(
                        Input::new(&form.title)
                            .id("dialog-title-input")
                            .appearance(false),
                    ),
            )
            .child(
                div()
                    .id("dialog-description")
                    .test_support()
                    .w_full()
                    .h(px(140.0))
                    .py(px(8.0))
                    .rounded(px(8.0))
                    .border_1()
                    .border_color(tidal.divider_20)
                    .child(
                        Textarea::new(&form.description)
                            .appearance(false)
                            .h(px(122.0)),
                    ),
            )
            .child(
                text_line("dialog-count", count)
                    .px(px(12.0))
                    .text_size(px(12.0))
                    .text_color(tidal.text_muted),
            );
        let public_box = h_flex()
            .w_full()
            .min_h(px(76.0))
            .px(px(16.0))
            .py(px(12.0))
            .gap(px(16.0))
            .items_center()
            .rounded(px(8.0))
            .border_1()
            .border_color(tidal.divider_20)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(14.0))
                            .child(messages::MAKE_IT_PUBLIC.text()),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(tidal.text_30)
                            .child(messages::PUBLIC_HELP.text()),
                    ),
            )
            .child(
                Switch::new("dialog-public")
                    .checked(public)
                    .accessibility_label(messages::MAKE_IT_PUBLIC.text())
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        if let Some(Open::Form(form)) = &mut this.open {
                            form.public = Some(*checked);
                            cx.notify();
                        }
                    })),
            );
        let added = form.tracks.len();
        let note = (added > 0).then(|| {
            let note = messages::TRACKS_WILL_BE_ADDED.fill(added as u64, &[]);
            text_line("dialog-tracks-note", note)
                .text_size(px(13.0))
                .text_color(tidal.text_30)
        });
        let save: AnyElement = if form.busy.is_some() {
            div()
                .id("dialog-busy")
                .test_support()
                .h(px(34.0))
                .flex()
                .items_center()
                .child(Spinner::new().with_size(px(18.0)))
                .into_any_element()
        } else {
            save_pill(!title_empty, cx)
        };
        v_flex()
            .w_full()
            .child(header)
            .child(
                h_flex()
                    .w_full()
                    .mt(px(24.0))
                    .gap(px(20.0))
                    .items_start()
                    .child(self.cover(form, tidal, cx))
                    .child(details),
            )
            .child(div().mt(px(20.0)).w_full().child(public_box))
            .children(note.map(|note| div().mt(px(12.0)).child(note)))
            .child(h_flex().w_full().mt(px(20.0)).justify_end().child(save))
            .into_any_element()
    }

    /// A capa 150: a escolhida, a atual ou o espaço vazio; o clique escolhe
    /// um arquivo.
    fn cover(&self, form: &Form, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let current = form
            .edit
            .as_ref()
            .and_then(|id| self.playlists.read(cx).get(id))
            .and_then(|playlist| {
                playlist
                    .square_image
                    .as_ref()
                    .or(playlist.image.as_ref())
                    .map(|image| image.url(320, 320))
            });
        let (label, picture) = match (&form.cover, current) {
            (Some((path, _)), _) => (messages::SELECTED_COVER.text(), Some(img(path.clone()))),
            (None, Some(url)) => (messages::CURRENT_COVER.text(), Some(img(url))),
            (None, None) => (messages::PLAYLIST_COVER.text(), None),
        };
        div()
            .id("dialog-cover")
            .aria_label(label)
            .on_click(cx.listener(|this, _, _, cx| this.choose_cover(cx)))
            .test_support()
            .w(px(COVER))
            .h(px(COVER))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(2.0))
            .overflow_hidden()
            .cursor_pointer()
            .bg(tidal.field)
            .child(match picture {
                Some(picture) => picture
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .into_any_element(),
                None => icon("note-plus", 32.0)
                    .text_color(tidal.text_30)
                    .into_any_element(),
            })
            .into_any_element()
    }

    fn delete_body(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .w_full()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        heading_text(messages::DELETE_PLAYLIST.text(), typography::HEADING_20)
                            .text_size(px(25.0)),
                    )
                    .child(close_button(40.0, cx)),
            )
            .child(
                text_line(
                    "dialog-body",
                    messages::DELETE_PLAYLIST_BODY.text().to_string(),
                )
                .mt(px(16.0))
                .mb(px(24.0))
                .text_size(px(14.0))
                .line_height(px(22.0))
                .text_color(tidal.text_10.opacity(0.55)),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap(px(16.0))
                    .justify_end()
                    .child(pill(
                        "dialog-submit",
                        messages::DELETE.text(),
                        (tidal.delete, tidal.on_delete),
                        cx.listener(|this, _, _, cx| this.submit(cx)),
                        cx,
                    ))
                    .child(cancel_pill(tidal, cx)),
            )
            .into_any_element()
    }

    fn confirm_body(
        &self,
        confirm: &Confirm,
        tidal: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        v_flex()
            .w_full()
            .child(heading_text(confirm.title, typography::HEADING_20).text_size(px(20.0)))
            .child(
                text_line("dialog-body", confirm.body.to_string())
                    .mt(px(8.0))
                    .mb(px(20.0))
                    .text_size(px(14.0))
                    .line_height(px(22.0))
                    .text_color(tidal.text_30),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap(px(16.0))
                    .justify_end()
                    .child(pill(
                        "dialog-confirm",
                        confirm.action,
                        (tidal.delete, tidal.on_delete),
                        cx.listener(|this, _, _, cx| this.submit(cx)),
                        cx,
                    ))
                    .child(cancel_pill(tidal, cx)),
            )
            .into_any_element()
    }

    fn duplicates_body(
        &self,
        name: &str,
        tracks: usize,
        duplicates: &[String],
        tidal: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let heading = if tracks == 1 {
            messages::DUPLICATE_ONE_TITLE.text()
        } else {
            messages::DUPLICATE_MANY_TITLE.text()
        };
        v_flex()
            .w_full()
            .child(heading_text(heading, typography::HEADING_20).text_size(px(20.0)))
            .child(
                text_line("dialog-body", duplicate_message(name, duplicates, tracks))
                    .mt(px(8.0))
                    .mb(px(20.0))
                    .text_size(px(14.0))
                    .text_color(tidal.text_30),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap(px(16.0))
                    .justify_end()
                    .child(pill(
                        "dialog-submit",
                        messages::ADD_ANYWAY.text(),
                        (tidal.text_10, tidal.window_bg),
                        cx.listener(|this, _, _, cx| this.submit(cx)),
                        cx,
                    ))
                    .child(cancel_pill(tidal, cx)),
            )
            .into_any_element()
    }

    fn folder_body(
        &self,
        renaming: bool,
        name: &Entity<InputState>,
        tidal: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let heading = if renaming {
            messages::RENAME_FOLDER.text()
        } else {
            messages::NEW_FOLDER.text()
        };
        let empty = name.read(cx).value().trim().is_empty();
        v_flex()
            .w_full()
            .child(heading_text(heading, typography::HEADING_10))
            .child(
                v_flex()
                    .w_full()
                    .mt(px(24.0))
                    .px(px(8.0))
                    .py(px(8.0))
                    .rounded(px(16.0))
                    .border_1()
                    .border_color(tidal.divider_20)
                    .child(
                        div()
                            .px(px(12.0))
                            .text_size(px(12.0))
                            .text_color(tidal.text_muted)
                            .child(messages::TITLE_LABEL.text()),
                    )
                    .child(Input::new(name).id("dialog-title-input").appearance(false)),
            )
            .child(
                h_flex()
                    .w_full()
                    .mt(px(32.0))
                    .justify_end()
                    .child(save_pill(!empty, cx)),
            )
            .into_any_element()
    }

    fn picker_body(&self, picker: &Entity<PlaylistPicker>, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .w_full()
            .gap(px(16.0))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(heading_text(
                        messages::ADD_TO_PLAYLIST.text(),
                        typography::HEADING_10,
                    ))
                    .child(close_button(24.0, cx)),
            )
            .child(picker.clone())
            .into_any_element()
    }
}

impl Render for Dialogs {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        let Some(open) = self.open.take() else {
            return gpui_kit::Empty.into_any_element();
        };
        let (body, wide) = match &open {
            Open::Form(form) => (self.form_body(form, &tidal, cx), true),
            Open::Delete(_) => (self.delete_body(&tidal, cx), true),
            Open::Confirm(confirm) => (self.confirm_body(confirm, &tidal, cx), false),
            Open::Duplicates {
                name,
                tracks,
                duplicates,
                ..
            } => (
                self.duplicates_body(name, tracks.len(), duplicates, &tidal, cx),
                false,
            ),
            Open::Folder { rename, name, .. } => {
                (self.folder_body(rename.is_some(), name, &tidal, cx), true)
            }
            Open::Picker { picker, .. } => (self.picker_body(picker, cx), false),
        };
        self.open = Some(open);
        if std::mem::take(&mut self.wants_focus) {
            window.focus(&self.focus, cx);
        }
        let viewport = window.viewport_size();
        let width =
            (if wide { WIDE } else { NARROW }).min(f32::from(viewport.width) - 2.0 * MARGIN);
        let height = f32::from(viewport.height) - 2.0 * MARGIN;
        let card = div()
            .id("dialog-card")
            .test_support()
            .occlude()
            .w(px(width))
            .max_h(px(height))
            .overflow_y_scroll()
            .p(px(if wide { MARGIN } else { 24.0 }))
            .rounded(px(if wide { 12.0 } else { 16.0 }))
            .bg(tidal.overlay)
            .shadow(vec![BoxShadow {
                color: tidal.shadow,
                offset: point(px(0.0), px(10.0)),
                blur_radius: px(40.0),
                spread_radius: px(0.0),
                inset: false,
            }])
            .text_color(tidal.text_10)
            .child(body);
        let reduced = cx.reduce_motion();
        let card = if reduced {
            card.into_any_element()
        } else {
            card.with_animation(
                ("dialog-card-fade", self.serial),
                fade(CARD_FADE),
                |card, progress| card.opacity(progress),
            )
            .into_any_element()
        };
        let backdrop = div()
            .id("dialog-backdrop")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Close, _, cx| this.close(cx)))
            .on_action(cx.listener(|this, _: &Submit, _, cx| this.submit(cx)))
            .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
            .test_support()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(tidal.backdrop)
            .child(card);
        if reduced {
            backdrop.into_any_element()
        } else {
            backdrop
                .with_animation(
                    ("dialog-fade", self.serial),
                    fade(BACKDROP_FADE),
                    |backdrop, progress| backdrop.opacity(progress),
                )
                .into_any_element()
        }
    }
}

fn fade(duration: std::time::Duration) -> Animation {
    Animation::new(duration).with_easing(cubic_bezier(0.65, 0.0, 0.35, 1.0))
}

/// Uma linha de texto com o rótulo acessível dela.
fn text_line(id: &'static str, text: String) -> gpui_kit::Div {
    div().w_full().child(
        div()
            .id(id)
            .aria_label(text.clone())
            .test_support()
            .child(text),
    )
}

fn heading_text(text: &'static str, style: typography::TextStyle) -> gpui_kit::Div {
    with_text_style(
        div().child(
            div()
                .id("dialog-heading")
                .aria_label(text)
                .test_support()
                .child(text),
        ),
        style,
    )
}

fn close_button(size: f32, cx: &mut Context<Dialogs>) -> Button {
    Button::new("dialog-close")
        .ghost()
        .tooltip(messages::CLOSE.text())
        .icon(Icon::new(IconName::Close).with_size(px(18.0)))
        .h(px(size))
        .w(px(size))
        .p_0()
        .rounded_full()
        .on_click(cx.listener(|this, _, _, cx| this.close(cx)))
}

/// Um botão de 40 do rodapé; `colors` é (fundo, texto).
fn pill(
    id: &'static str,
    label: &'static str,
    colors: (Hsla, Hsla),
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
    cx: &mut Context<Dialogs>,
) -> gpui_kit::Div {
    let button = Button::new(id)
        .custom(pill_style(colors, cx))
        .label(label)
        .h(px(40.0))
        .px(px(24.0))
        .rounded_full()
        .on_click(on_click);
    like::labelled(id, label, button)
}

fn pill_style((background, text): (Hsla, Hsla), cx: &App) -> ButtonCustomVariant {
    ButtonCustomVariant::new(cx)
        .color(background)
        .foreground(text)
        .hover(background.opacity(0.85))
        .active(background.opacity(0.7))
}

fn cancel_pill(tidal: &Palette, cx: &mut Context<Dialogs>) -> gpui_kit::Div {
    pill(
        "dialog-cancel",
        messages::CANCEL.text(),
        (tidal.fill_30, tidal.text_10),
        cx.listener(|this, _, _, cx| this.close(cx)),
        cx,
    )
}

/// O "Save" dos formulários, desligado sem título.
fn save_pill(enabled: bool, cx: &mut Context<Dialogs>) -> AnyElement {
    let tidal = cx.tidal();
    let colors = if enabled {
        (tidal.pill_fill, tidal.pill_label)
    } else {
        (tidal.field, tidal.text_muted)
    };
    let button = Button::new("dialog-submit")
        .custom(pill_style(colors, cx))
        .label(messages::SAVE.text())
        .h(px(34.0))
        .px(px(20.0))
        .rounded(px(12.0))
        .when(!enabled, |button| button.disabled(true))
        .on_click(cx.listener(|this, _, _, cx| this.submit(cx)));
    like::labelled("dialog-submit", messages::SAVE.text(), button).into_any_element()
}

/// O texto da pergunta de duplicata: `names` são as faixas que já estão lá,
/// de `tracks` pedidas.
fn duplicate_message(playlist: &str, names: &[String], tracks: usize) -> String {
    let question = if tracks == 1 {
        messages::ADD_IT_AGAIN.text()
    } else {
        messages::ADD_THEM_ANYWAY.text()
    };
    let playlist = ("playlist", &playlist as &dyn Display);
    let subject = match names {
        [] => messages::DUPLICATE_UNNAMED.fill(&[playlist]),
        [first] => messages::DUPLICATE_ONE.fill(&[("first", first), playlist]),
        [first, second] => {
            messages::DUPLICATE_TWO.fill(&[("first", first), ("second", second), playlist])
        }
        [first, second, rest @ ..] => messages::DUPLICATE_MORE.fill(&[
            ("first", first),
            ("second", second),
            ("count", &rest.len()),
            playlist,
        ]),
    };
    format!("{subject} {question}")
}

/// Os bytes de uma capa JPEG ou PNG de até [`COVER_LIMIT`]; `None` quando o
/// arquivo não serve.
fn read_cover(path: &Path) -> Option<Vec<u8>> {
    let file = std::fs::File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(COVER_LIMIT + 1).read_to_end(&mut bytes).ok()?;
    let image = bytes.starts_with(&[0xFF, 0xD8, 0xFF]) || bytes.starts_with(b"\x89PNG\r\n\x1a\n");
    (image && bytes.len() as u64 <= COVER_LIMIT).then_some(bytes)
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn duplicate_copy_has_one_two_and_many_variants() {
        assert_eq!(
            duplicate_message("Mix", &names(&["A"]), 1),
            "“A” is already in “Mix”. Add it again?"
        );
        assert_eq!(
            duplicate_message("Mix", &names(&["A"]), 3),
            "“A” is already in “Mix”. Add them anyway?"
        );
        assert_eq!(
            duplicate_message("Mix", &names(&["A", "B"]), 3),
            "“A” and “B” are already in “Mix”. Add them anyway?"
        );
        assert_eq!(
            duplicate_message("Mix", &names(&["A", "B", "C", "D"]), 5),
            "“A”, “B”, and 2 more are already in “Mix”. Add them anyway?"
        );
    }

    #[test]
    fn cover_must_be_a_small_jpeg_or_png() {
        let dir = tempfile::tempdir().expect("diretório temporário");
        let file = |name: &str, bytes: &[u8]| {
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).expect("arquivo de teste");
            path
        };
        assert!(read_cover(&file("a.jpg", &[0xFF, 0xD8, 0xFF, 0xE0])).is_some());
        assert!(read_cover(&file("a.png", b"\x89PNG\r\n\x1a\nrest")).is_some());
        assert!(read_cover(&file("a.txt", b"not an image")).is_none());
        assert!(read_cover(dir.path()).is_none());
        let mut huge = vec![0xFF, 0xD8, 0xFF];
        huge.resize(COVER_LIMIT as usize + 1, 0);
        assert!(read_cover(&file("huge.jpg", &huge)).is_none());
    }
}
