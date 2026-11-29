//! O perfil da conta (d-conta §8): o avatar, o nome, o id da conta e as
//! playlists dela — a mesma lista da sidebar ([`crate::playlists`]), sem
//! pedido novo. Seguidores e seguindo ficam de fora: o app não tem esses
//! dados.

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, StyledImage, Subscription, Window, div, px,
};

use crate::messages;
use crate::playlists;
use crate::router::{Route, Router};
use crate::session::{AuthState, Session};
use crate::shell::pages::settings::{COLUMN_WIDTH, note};
use crate::shell::with_text_style;
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};
use tidalgpui_model as model;

#[cfg(test)]
mod tests;

/// O tamanho do avatar no topo.
const AVATAR: f32 = 96.0;

/// A página do perfil.
pub struct ProfileView {
    router: Entity<Router>,
    session: Entity<Session>,
    _subscriptions: Vec<Subscription>,
}

impl ProfileView {
    pub(crate) fn new(
        router: Entity<Router>,
        session: Entity<Session>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut _subscriptions = vec![cx.observe(&session, |_, _, cx| cx.notify())];
        _subscriptions.extend(playlists::observe(cx));
        Self {
            router,
            session,
            _subscriptions,
        }
    }

    fn header(&self, user: &model::User, tidal: &Palette) -> AnyElement {
        let avatar = match &user.picture {
            Some(picture) => gpui_kit::img(picture.url(320, 320))
                .size(px(AVATAR))
                .rounded_full()
                .object_fit(gpui_kit::ObjectFit::Cover)
                .into_any_element(),
            None => div()
                .size(px(AVATAR))
                .rounded_full()
                .bg(tidal.image_placeholder)
                .into_any_element(),
        };
        let id = messages::PROFILE_ACCOUNT_ID.fill(&[("id", &user.id)]);
        h_flex()
            .gap(px(space::SCALE[5]))
            .items_center()
            .child(avatar)
            .child(
                v_flex()
                    .min_w_0()
                    .gap(px(space::SCALE[2]))
                    .child(
                        div()
                            .id("profile-name")
                            .aria_label(user.name.clone())
                            .test_support()
                            .child(
                                with_text_style(
                                    div().child(user.name.clone()),
                                    typography::PAGE_TITLE,
                                )
                                .text_color(tidal.text_10),
                            ),
                    )
                    .child(
                        div()
                            .id("profile-account-id")
                            .aria_label(id.clone())
                            .test_support()
                            .child(note(id, tidal)),
                    ),
            )
            .into_any_element()
    }

    fn playlists(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let owned: Vec<model::Playlist> = playlists::shared(cx)
            .map(|store| store.read(cx).all().to_vec())
            .unwrap_or_default();
        let rows = owned.into_iter().map(|playlist| {
            let router = self.router.clone();
            let route = Route::Playlist(playlist.id.clone());
            let count = u64::from(playlist.number_of_tracks);
            h_flex()
                .id(format!("profile-playlist-{}", playlist.id.0))
                .test_support()
                .w_full()
                .justify_between()
                .gap(px(space::SCALE[4]))
                .px(px(space::SCALE[3]))
                .py(px(space::SCALE[2]))
                .rounded(px(radius::REGULAR))
                .hover(|style| style.bg(tidal.surface_10))
                .on_click(move |_, _, cx| {
                    let route = route.clone();
                    router.update(cx, |router, cx| router.open(route, cx))
                })
                .child(
                    with_text_style(div().child(playlist.title), typography::PARAGRAPH_20)
                        .truncate()
                        .text_color(tidal.text_10),
                )
                .child(note(messages::TRACKS.fill(count, &[]), tidal))
        });
        let rows: Vec<_> = rows.collect();
        let empty = rows.is_empty();
        v_flex()
            .w_full()
            .gap(px(space::SCALE[2]))
            .child(
                with_text_style(
                    div().child(messages::PROFILE_PLAYLISTS.text()),
                    typography::HEADING_20,
                )
                .text_color(tidal.text_10),
            )
            .children(rows)
            .children(empty.then(|| note(messages::PROFILE_NO_PLAYLISTS.text(), tidal)))
            .into_any_element()
    }
}

impl Render for ProfileView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        let user = match self.session.read(cx).state() {
            AuthState::SignedIn { user, .. } => Some(user.clone()),
            _ => None,
        };
        let body = match user {
            Some(user) => v_flex()
                .w_full()
                .gap(px(space::SCALE[7]))
                .child(self.header(&user, &tidal))
                .child(self.playlists(&tidal, cx))
                .into_any_element(),
            None => note(messages::PROFILE_SIGNED_OUT.text(), &tidal),
        };
        v_flex().w_full().items_center().child(
            v_flex()
                .w_full()
                .max_w(px(COLUMN_WIDTH))
                .pt(px(space::SCALE[5]))
                .child(body),
        )
    }
}
