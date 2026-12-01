//! A página de créditos do álbum: o mesmo herói (com a data por
//! extenso e sem o botão Créditos), as abas Créditos e Info e um card por
//! faixa — mínimo 350, vão 24, a faixa de 72 com número, título, artistas
//! e o `…` (o menu da faixa). A Info traz a resenha com os créditos
//! gerais do lançamento.
//!
//! Os dados vêm de [`AlbumCreditsData`]: a resenha (`album_review`), os
//! créditos gerais (`album_credits`) e os por faixa (`album_track_credits`,
//! até mil). A resenha que falta (404) deixa a Info só com os créditos
//! gerais; a página segue viva.

use std::collections::HashMap;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, StatefulInteractiveElement, Styled, Subscription, Window, div, px,
};
use tidalgpui_model as model;

use super::album::long_date;
use super::header;
use super::hero::{self, Hero};
use super::track_table::{TableConfig, TableLayout, TableSource, TrackTable, format_duration};
use crate::favorites;
use crate::messages;
use crate::pages::store::{AlbumCreditsData, Loadable, PageData, Pages};
use crate::player::Player;
use crate::router::{Route, Router};
use crate::session::Session;
use crate::shell::item_menu::{ItemMenu, Subject};
use crate::shell::offline;
use crate::shell::skeleton;
use crate::shell::track_menu::{self, TrackMenu};
use crate::shell::{content_width, icon, like, with_text_style};
use crate::theme::ActiveTidalTheme;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};

/// Teto da coluna da página (como o álbum).
const PAGE_CAP: f32 = 1500.0;
/// A largura mínima do card e o vão entre eles (como o TIDAL).
pub const CREDIT_CARD_MIN: f32 = 350.0;
/// O vão entre os cards.
pub const CREDIT_CARD_GAP: f32 = 24.0;
/// A faixa do card com a música.
const CREDIT_BAND: f32 = 72.0;
/// O teto de colunas dos cards (pedido do autor: 3 por linha, no máximo).
pub const CREDIT_MAX_COLUMNS: usize = 3;
/// O recuo dos papéis sob o número da faixa.
const CREDIT_BODY_LEFT: f32 = 57.0;
/// O recuo dos papéis à direita.
const CREDIT_BODY_RIGHT: f32 = 24.0;

const HEADER_IDS: header::ActionIds = header::ActionIds {
    play: "album-credits-play",
    shuffle: "album-credits-shuffle",
    like: "album-credits-like",
    share: "album-credits-share",
    more: "album-credits-more",
    edit: "album-credits-edit",
    download: "album-credits-download",
};

/// A aba aberta da página de créditos.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum CreditsTab {
    /// Um card por faixa com os papéis dela.
    #[default]
    Credits,
    /// A resenha com os créditos gerais do lançamento.
    Info,
}

/// A página de créditos, despachada em `Route::AlbumCredits`.
pub struct AlbumCreditsView {
    router: Entity<Router>,
    pages: Entity<Pages>,
    /// A tabela que guarda as faixas para o play da página (nunca
    /// desenhada: só os pills tocam por ela).
    table: Entity<TrackTable>,
    /// A aba aberta.
    tab: CreditsTab,
    /// A rota e a geração que a tabela mostra.
    synced: Option<(Route, u64)>,
    _table: Subscription,
    _router: Subscription,
    _pages: Subscription,
    _session: Subscription,
    _favorites: Option<Subscription>,
}

impl AlbumCreditsView {
    pub fn new(
        session: Entity<Session>,
        router: Entity<Router>,
        pages: Entity<Pages>,
        player: Entity<Player>,
        cx: &mut Context<Self>,
    ) -> Self {
        let table = cx.new(|cx| {
            TrackTable::new(
                pages.clone(),
                player,
                router.clone(),
                TableSource::Owned,
                TableConfig {
                    prefix: "album-credits",
                    layout: TableLayout::Compact,
                    covers: false,
                    number_with_cover: false,
                    row_cap: None,
                },
                cx,
            )
        });
        let _table = cx.observe(&table, |_, _, cx| cx.notify());
        let _router = cx.observe(&router, |_, _, cx| cx.notify());
        let _pages = cx.observe(&pages, |_, _, cx| cx.notify());
        let _session = cx.observe(&session, |_, _, cx| cx.notify());
        Self {
            router,
            pages,
            table,
            tab: CreditsTab::Credits,
            synced: None,
            _table,
            _router,
            _pages,
            _session,
            _favorites: favorites::observe(cx),
        }
    }

    /// Entrega à tabela as faixas da página pronta, uma vez por geração;
    /// outra rota volta a aba para Créditos.
    fn sync(&mut self, cx: &mut Context<Self>) {
        let route = self.router.read(cx).current().clone();
        if self.synced.as_ref().map(|(route, _)| route) != Some(&route) {
            self.tab = CreditsTab::Credits;
            self.synced = None;
        }
        let Route::AlbumCredits(_) = route else {
            return;
        };
        let (generation, tracks) = match self.pages.read(cx).page(&route) {
            Some(Loadable::Ready {
                data: PageData::AlbumCredits(data),
                generation,
            }) => (*generation, data.tracks.clone()),
            _ => return,
        };
        if self.synced.as_ref() == Some(&(route.clone(), generation)) {
            return;
        }
        self.table
            .update(cx, |table, cx| table.set_owned(tracks, cx));
        self.synced = Some((route, generation));
    }

    /// O "tentar de novo" do aviso de falha: re-emite a página da rota.
    fn retry(&mut self, cx: &mut Context<Self>) {
        let route = self.router.read(cx).current().clone();
        self.pages
            .update(cx, |pages, cx| pages.ensure_loaded(&route, cx));
    }

    /// Os botões do cabeçalho: pills à esquerda, Adicionar, Compartilhar
    /// e Mais à direita — sem o Créditos (esta É a página dele). No
    /// estreito, só o Reproduzir e o Mais.
    fn actions(
        &self,
        data: &AlbumCreditsData,
        ids: header::ActionIds,
        width: f32,
        cx: &App,
    ) -> gpui_kit::Div {
        let route = Route::AlbumCredits(data.album.id);
        let player = self.table.read(cx).player().clone();
        let more = header::more_button(
            ids.more,
            route.clone(),
            self.pages.clone(),
            ItemMenu::new(Subject::album(&data.album), &player, &self.router),
        );
        let spacer = div().flex_1();
        if header::is_narrow(width) {
            return h_flex()
                .items_center()
                .child(header::play_button(ids.play, &self.table, cx))
                .child(spacer)
                .child(more);
        }
        h_flex()
            .items_center()
            .child(
                h_flex()
                    .items_center()
                    .gap(px(space::SCALE[4]))
                    .child(header::play_button(ids.play, &self.table, cx))
                    .child(header::shuffle_button(ids.shuffle, &self.table, cx)),
            )
            .child(spacer)
            .child(
                h_flex()
                    .items_center()
                    .gap(px(space::SCALE[2]))
                    .child(self.add_button(&data.album, ids.like, cx))
                    .children(header::share_button(ids.share, &route))
                    .child(more),
            )
    }

    /// O Adicionar/Adicionado do álbum, como na página dele.
    fn add_button(&self, album: &model::Album, id: &'static str, cx: &App) -> AnyElement {
        let item = model::FavoriteItem::Album(album.id);
        let liked = like::is_liked(&item, cx);
        let button = header::captioned_button(
            id,
            like::heart_icon(liked, 20.0),
            if liked {
                messages::ADDED.text()
            } else {
                messages::ADD.text()
            },
        )
        .tooltip(like::heart_hint(liked))
        .on_click(move |_, _, cx| like::toggle(item.clone(), cx));
        like::labelled(id, like::heart_hint(liked), button).into_any_element()
    }

    /// A página pronta: herói (data por extenso) + ações + abas + a aba.
    fn page(
        &mut self,
        data: &AlbumCreditsData,
        tidal: &Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let album = &data.album;
        // A foto é a do primeiro artista (o `load_page` já a completou
        // com o artista buscado); sem foto, o vazio — o herói desenha o
        // círculo do placeholder nele.
        let avatar = Some(
            album
                .artists
                .first()
                .and_then(|artist| artist.picture.as_ref())
                .map(|picture| picture.url(80, 80))
                .unwrap_or_default(),
        );
        let byline = album
            .artists
            .iter()
            .map(|artist| (artist.name.clone(), Some(Route::Artist(artist.id))))
            .collect();
        let mut meta = vec![messages::TRACKS_DURATION.fill(
            u64::from(album.number_of_tracks),
            &[("duration", &format_duration(album.duration_secs))],
        )];
        if let Some(date) = album.release_date.as_deref() {
            meta.push(long_date(date));
        }
        let width = content_width(window);
        let hero = hero::hero(
            "album-credits-hero",
            Hero {
                cover: album.cover.as_ref().map(|image| image.url(320, 320)),
                title: album.title.clone(),
                kind: None,
                description: None,
                byline,
                avatar,
                meta,
                badge: model::quality_badge_of(&album.quality_tags, album.quality),
                title_color: None,
            },
            &self.router,
            width,
            tidal,
        );
        let actions = self
            .actions(data, HEADER_IDS, width, cx)
            .id("album-credits-actions")
            .test_support()
            .w_full()
            .flex_wrap()
            .pt(px(space::SCALE[4]));
        v_flex()
            .w_full()
            .gap(px(space::SCALE[4]))
            .child(hero)
            .child(actions)
            .child(self.tabs(tidal, cx))
            .child(match self.tab {
                CreditsTab::Credits => self.credits_cards(data, tidal, width, cx),
                CreditsTab::Info => info_tab(data, &self.router, tidal),
            })
            .into_any_element()
    }

    /// As duas abas: Créditos e Info, 40 apartadas, a aberta com a linha
    /// de destaque.
    fn tabs(&self, tidal: &Palette, cx: &mut Context<Self>) -> AnyElement {
        h_flex()
            .id("album-credits-tabs")
            .test_support()
            .w_full()
            .gap(px(40.0))
            .child(self.tab_button(
                "album-credits-tab-credits",
                messages::CREDITS.text().into(),
                CreditsTab::Credits,
                tidal,
                cx,
            ))
            .child(self.tab_button(
                "album-credits-tab-info",
                messages::ALBUM_INFO_TAB.text().into(),
                CreditsTab::Info,
                tidal,
                cx,
            ))
            .into_any_element()
    }

    /// Um botão de aba: o texto e a linha de 2 px da aberta.
    fn tab_button(
        &self,
        id: &'static str,
        text: String,
        tab: CreditsTab,
        tidal: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active = self.tab == tab;
        div()
            .id(id)
            .test_support()
            .cursor_pointer()
            .pb(px(6.0))
            .border_b_2()
            .border_color(if active {
                tidal.accent
            } else {
                tidal.divider_20
            })
            .child(
                with_text_style(div().child(text), typography::PARAGRAPH_20)
                    .text_color(if active { tidal.text_10 } else { tidal.text_30 }),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.tab = tab;
                cx.notify();
            }))
            .into_any_element()
    }

    /// A aba Créditos: um card por faixa, em fileiras que cabem na
    /// largura (mín. 350, vão 24).
    fn credits_cards(
        &self,
        data: &AlbumCreditsData,
        tidal: &Palette,
        width: f32,
        cx: &App,
    ) -> AnyElement {
        if data.tracks.is_empty() {
            return with_text_style(
                div()
                    .id("album-credits-empty")
                    .test_support()
                    .child(messages::ALBUM_NO_CREDITS.text()),
                typography::PARAGRAPH_20,
            )
            .text_color(tidal.text_30)
            .into_any_element();
        }
        let roles: HashMap<model::TrackId, Vec<&model::Credit>> = {
            let mut map: HashMap<model::TrackId, Vec<&model::Credit>> = HashMap::new();
            for entry in &data.track_credits {
                map.entry(entry.track_id)
                    .or_default()
                    .extend(entry.credits.iter());
            }
            map
        };
        let columns = credit_columns(width);
        let card_width = (width - (columns as f32 - 1.0) * CREDIT_CARD_GAP) / columns as f32;
        let player = self.table.read(cx).player().clone();
        let mut rows = v_flex()
            .id("album-credits-cards")
            .test_support()
            .w_full()
            .gap(px(CREDIT_CARD_GAP));
        for (row, chunk) in data.tracks.chunks(columns).enumerate() {
            let mut line = h_flex().w_full().gap(px(CREDIT_CARD_GAP)).items_start();
            for (at, track) in chunk.iter().enumerate() {
                let index = row * columns + at;
                line = line.child(self.track_card(
                    index,
                    track,
                    roles.get(&track.id).map(Vec::as_slice).unwrap_or(&[]),
                    card_width,
                    &player,
                    tidal,
                ));
            }
            rows = rows.child(line);
        }
        rows.into_any_element()
    }

    /// Um card de faixa: a faixa de 72 (número, título, artistas e `…`, o
    /// menu da faixa) e os papéis dela agrupados.
    fn track_card(
        &self,
        index: usize,
        track: &model::Track,
        roles: &[&model::Credit],
        width: f32,
        player: &Entity<Player>,
        tidal: &Palette,
    ) -> AnyElement {
        let menu = TrackMenu {
            track: track.clone(),
            queue_row: None,
            player: player.clone(),
            router: self.router.clone(),
            offer_block: false,
            playlist_row: None,
        };
        let card = v_flex()
            .id(format!("album-credit-card-{index}"))
            .test_support()
            .w(px(width))
            .rounded(px(radius::EXTRA_SMALL))
            .bg(tidal.surface_10)
            .overflow_hidden()
            .child(
                h_flex()
                    .w_full()
                    .h(px(CREDIT_BAND))
                    .items_center()
                    .gap(px(space::SCALE[3]))
                    .pl(px(24.0))
                    .pr(px(space::SCALE[4]))
                    .bg(tidal.fill_30)
                    .child(
                        with_text_style(
                            div().child(track.track_number.to_string()),
                            typography::PARAGRAPH_20,
                        )
                        .text_color(tidal.text_30),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap(px(space::SCALE[1]))
                                    .child(
                                        with_text_style(
                                            div().child(track.title.clone()),
                                            typography::PARAGRAPH_20,
                                        )
                                        .text_color(tidal.text_10)
                                        .overflow_hidden()
                                        .text_ellipsis(),
                                    )
                                    .when(track.explicit, |row| {
                                        row.child(
                                            icon("square-e", 14.0).text_color(tidal.text_secondary),
                                        )
                                    }),
                            )
                            .child(
                                with_text_style(
                                    div().child(artists_names(&track.artists)),
                                    typography::PARAGRAPH_10,
                                )
                                .text_color(tidal.text_30)
                                .overflow_hidden()
                                .text_ellipsis(),
                            ),
                    )
                    .child(track_menu::more_button(
                        track_menu::row_trigger(
                            format!("album-credit-card-{index}-menu"),
                            tidal,
                            16.0,
                        ),
                        menu.clone(),
                        |_, _| {},
                    )),
            )
            .child(credit_roles(
                roles,
                &self.router,
                tidal,
                &format!("album-credit-card-{index}"),
                true,
            ));
        track_menu::on_right_click(card, menu).into_any_element()
    }
}

impl Render for AlbumCreditsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync(cx);
        let tidal = cx.tidal().clone();
        let route = self.router.read(cx).current().clone();
        let state = self.pages.read(cx).page(&route).cloned();
        let body: AnyElement = match &state {
            None | Some(Loadable::Loading) => skeleton(&tidal),
            Some(Loadable::Failed {
                notice, offline, ..
            }) => {
                if *offline {
                    offline_blank(&tidal)
                } else {
                    v_flex()
                        .w_full()
                        .items_center()
                        .gap(px(space::SCALE[4]))
                        .py(px(space::SCALE[10]))
                        .child(
                            with_text_style(div().child(notice.clone()), typography::PARAGRAPH_20)
                                .text_color(tidal.text_20),
                        )
                        .child(
                            Button::new("album-credits-retry")
                                .rounded(px(radius::PILL))
                                .ghost()
                                .label(messages::TRY_AGAIN.text())
                                .on_click(cx.listener(|this, _, _, cx| this.retry(cx))),
                        )
                        .into_any_element()
                }
            }
            Some(Loadable::Ready { data, .. }) => match data {
                PageData::AlbumCredits(credits) => self.page(credits, &tidal, window, cx),
                // A rota de créditos só traz `PageData::AlbumCredits`.
                _ => skeleton(&tidal),
            },
        };
        v_flex().id("album-credits").test_support().w_full().child(
            div()
                .w_full()
                .max_w(px(PAGE_CAP))
                .mx_auto()
                .pt(px(space::SCALE[6]))
                .child(body),
        )
    }
}

/// Os nomes dos artistas, separados por vírgula.
fn artists_names(artists: &[model::ArtistRef]) -> String {
    artists
        .iter()
        .map(|artist| artist.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// "AdditionalProducer" vira "Additional Producer": o TIDAL arquiva
/// alguns papéis sob o nome de código.
fn role_label(role: &str) -> String {
    let mut label = String::with_capacity(role.len() + 2);
    let mut previous: Option<char> = None;
    for c in role.chars() {
        if c.is_uppercase() && previous.is_some_and(|p| p.is_lowercase()) {
            label.push(' ');
        }
        label.push(c);
        previous = Some(c);
    }
    label
}

/// Quantas colunas de cards cabem na largura: ao menos 1, no máximo
/// `CREDIT_MAX_COLUMNS`.
fn credit_columns(width: f32) -> usize {
    (((width + CREDIT_CARD_GAP) / (CREDIT_CARD_MIN + CREDIT_CARD_GAP)).floor() as usize)
        .clamp(1, CREDIT_MAX_COLUMNS)
}

/// Os papéis agrupados com a gente de cada um (na ordem da API): o papel
/// como título e os nomes embaixo, o do artista do TIDAL abrindo a rota
/// dele. `prefix` identifica os nomes clicáveis nos ids; `indented`
/// mantém o recuo dos cards (sob o número da faixa) e a Info passa
/// `false`, sem recuo.
fn credit_roles(
    roles: &[&model::Credit],
    router: &Entity<Router>,
    tidal: &Palette,
    prefix: &str,
    indented: bool,
) -> AnyElement {
    let mut order: Vec<String> = Vec::new();
    let mut groups: HashMap<String, Vec<&&model::Credit>> = HashMap::new();
    for credit in roles {
        let key = credit.role.clone().unwrap_or_default();
        groups.entry(key.clone()).or_default().push(credit);
        if !order.contains(&key) {
            order.push(key);
        }
    }
    let mut body = v_flex()
        .w_full()
        .py(px(18.0))
        .when(indented, |body| {
            body.pl(px(CREDIT_BODY_LEFT)).pr(px(CREDIT_BODY_RIGHT))
        })
        .gap(px(space::SCALE[3]));
    for key in order {
        let Some(members) = groups.remove(&key) else {
            continue;
        };
        let mut group = v_flex().w_full().gap(px(space::SCALE[1]));
        if !key.is_empty() {
            group = group.child(
                with_text_style(div().child(role_label(&key)), typography::CAPITAL_DEMI)
                    .text_color(tidal.text_20),
            );
        }
        for (at, credit) in members.into_iter().enumerate() {
            group = group.child(person_name(
                router,
                credit,
                &format!("{prefix}-person-{at}"),
                tidal,
            ));
        }
        body = body.child(group);
    }
    body.into_any_element()
}

/// O nome de um creditado: com id de artista, abre a rota dele.
fn person_name(
    router: &Entity<Router>,
    credit: &model::Credit,
    id: &str,
    tidal: &Palette,
) -> AnyElement {
    let name = with_text_style(div().child(credit.name.clone()), typography::PARAGRAPH_20)
        .text_color(tidal.text_10);
    match credit.artist_id {
        Some(artist) => {
            let router = router.clone();
            div()
                .id(format!("{id}-{artist}"))
                .test_support()
                .cursor_pointer()
                .child(name)
                .on_click(move |_, _, cx| {
                    router.update(cx, |router, cx| router.open(Route::Artist(artist), cx));
                })
                .into_any_element()
        }
        None => name.into_any_element(),
    }
}

/// A aba Info: a resenha (quando o TIDAL tem) e os créditos gerais do
/// lançamento.
fn info_tab(data: &AlbumCreditsData, router: &Entity<Router>, tidal: &Palette) -> AnyElement {
    if data.review.is_none() && data.credits.is_empty() {
        return with_text_style(
            div()
                .id("album-credits-empty")
                .test_support()
                .child(messages::ALBUM_NO_CREDITS.text()),
            typography::PARAGRAPH_20,
        )
        .text_color(tidal.text_30)
        .into_any_element();
    }
    let mut column = v_flex()
        .id("album-credits-info")
        .test_support()
        .w_full()
        .gap(px(space::SCALE[6]));
    if let Some(review) = data.review.as_deref() {
        column = column.child(
            v_flex()
                .w_full()
                .gap(px(space::SCALE[2]))
                .child(
                    with_text_style(
                        div().child(messages::ALBUM_REVIEW_TITLE.text()),
                        typography::HEADING_10,
                    )
                    .text_color(tidal.text_10),
                )
                .child(
                    with_text_style(
                        div()
                            .id("album-credits-review")
                            .test_support()
                            .child(review.to_string()),
                        typography::PARAGRAPH_20,
                    )
                    .text_color(tidal.text_20),
                ),
        );
    }
    if !data.credits.is_empty() {
        column = column.child(
            v_flex()
                .w_full()
                .gap(px(space::SCALE[2]))
                .child(
                    with_text_style(
                        div().child(messages::ALBUM_ADDITIONAL_CREDITS.text()),
                        typography::HEADING_10,
                    )
                    .text_color(tidal.text_10),
                )
                .child(credit_roles(
                    &data.credits.iter().collect::<Vec<_>>(),
                    router,
                    tidal,
                    "album-credits-info",
                    false,
                )),
        );
    }
    column.into_any_element()
}

/// O esqueleto enquanto a página carrega: cinco linhas no lugar dos cards.
fn skeleton(tidal: &Palette) -> AnyElement {
    v_flex()
        .w_full()
        .gap(px(space::SCALE[4]))
        .children((0..5).map(|_| {
            skeleton::block(tidal)
                .w_full()
                .h(px(48.0))
                .rounded(px(radius::EXTRA_SMALL))
        }))
        .into_any_element()
}

/// O estado vazio offline (sem cache de página): texto curto, sem spinner.
fn offline_blank(tidal: &Palette) -> AnyElement {
    v_flex()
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
                div().child(messages::ALBUM_OFFLINE.text()),
                typography::PARAGRAPH_20,
            )
            .text_color(tidal.text_30),
        )
        .child(offline::page_go_online("album-credits-offline-go-online"))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    //! A T19 numa janela real, contra o servidor HTTP local do `tidal`:
    //! três cards na fixture, a Info com a resenha e os créditos gerais (o
    //! 404 da resenha deixa só os gerais) e o `…` abrindo o menu da faixa.

    use std::time::Duration;

    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{AnyWindowHandle, AppContext, Entity, TestAppContext};
    use tidalgpui_model as model;
    use tidalgpui_tidal::test_server::{ScriptedResponse, TestServer};

    use crate::router::Route;
    use crate::session::tests::{USER_JSON, local_server};
    use crate::shell::Shell;
    use crate::shell::tests::{gated_player, open_shell, signed_in_session};

    /// As três faixas do álbum 21, com os ids dos créditos por faixa.
    fn tracks_json() -> String {
        let items: Vec<String> = [101u64, 102, 103]
            .iter()
            .enumerate()
            .map(|(index, id)| {
                format!(
                    r#"{{"id":{id},"title":"Faixa {}","duration":200,"trackNumber":{},"volumeNumber":1,"allowStreaming":true,"artists":[{{"id":8847,"name":"Ana"}}],"album":{{"id":21,"title":"Vinte Um"}}}}"#,
                    index + 1,
                    index + 1,
                )
            })
            .collect();
        format!(
            r#"{{"limit":100,"offset":0,"totalNumberOfItems":3,"items":[{}]}}"#,
            items.join(",")
        )
    }

    /// O servidor com o álbum 21, a resenha dada e três cards de créditos.
    fn credits_server(review: ScriptedResponse) -> TestServer {
        let server = local_server();
        server.on(
            "GET",
            "/v1/users/12345678",
            ScriptedResponse::json(200, USER_JSON),
        );
        server.on(
            "GET",
            "/v1/users/12345678/favorites/ids",
            ScriptedResponse::json(200, r#"{"TRACK":[],"ALBUM":[],"ARTIST":[]}"#),
        );
        server.on(
            "GET",
            "/v1/albums/21",
            ScriptedResponse::json(
                200,
                r#"{"id":21,"title":"Vinte Um","artists":[{"id":8847,"name":"Ana"}],"numberOfTracks":3,"duration":600,"releaseDate":"2026-02-05"}"#,
            ),
        );
        server.on(
            "GET",
            "/v1/albums/21/tracks",
            ScriptedResponse::json(200, &tracks_json()),
        );
        server.on("GET", "/v1/albums/21/review", review);
        server.on(
            "GET",
            "/v1/albums/21/credits",
            ScriptedResponse::json(
                200,
                r#"[{"type":"Producer","contributors":[{"id":8847,"name":"Ana"}]}]"#,
            ),
        );
        server.on(
            "GET",
            "/v1/albums/21/items/credits",
            ScriptedResponse::json(
                200,
                r#"{"limit":100,"offset":0,"totalNumberOfItems":3,"items":[
                    {"type":"track","credits":[{"type":"Producer","contributors":[{"id":8847,"name":"Ana"}]}],"item":{"id":101,"title":"Faixa 1"}},
                    {"type":"track","credits":[{"type":"Composer","contributors":[{"name":"Bo"}]}],"item":{"id":102,"title":"Faixa 2"}},
                    {"type":"track","credits":[],"item":{"id":103,"title":"Faixa 3"}}
                ]}"#,
            ),
        );
        server
    }

    struct Harness {
        server: TestServer,
        window: AnyWindowHandle,
        shell: Entity<Shell>,
        _gate: std::sync::mpsc::Sender<()>,
    }

    /// A shell logada na página de créditos do álbum 21, com os cards.
    async fn on_credits_page(cx: &mut TestAppContext, review: ScriptedResponse) -> Harness {
        cx.executor().allow_parking();
        let server = credits_server(review);
        let session = signed_in_session(cx, &server).await;
        let (player, gate) = gated_player(cx, &session);
        let (window, shell) = open_shell(cx, session, player);
        let router = shell.read_with(cx, |shell, _| shell.router().clone());
        router.update(cx, |router, cx| {
            router.open(Route::AlbumCredits(model::AlbumId(21)), cx)
        });
        for _ in 0..500 {
            cx.run_until_parked();
            let found = cx
                .update_window(window, |_, window, cx| {
                    window.render_frame(cx);
                    window.try_find("album-credit-card-2").is_some()
                })
                .unwrap();
            if found {
                return Harness {
                    server,
                    window,
                    shell,
                    _gate: gate,
                };
            }
            cx.executor().timer(Duration::from_millis(10)).await;
        }
        panic!("os cards de créditos não apareceram");
    }

    fn found(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> bool {
        let id = id.to_string();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.try_find(id).is_some()
        })
        .unwrap()
    }

    /// `credits_hero_avatar_placeholder` (D3): sem foto no 1.º artista, o
    /// avatar do herói segue presente (o círculo do placeholder); com a
    /// resposta do artista, a foto completa no armazenamento.
    #[gpui_kit::test]
    async fn credits_hero_avatar_placeholder(cx: &mut TestAppContext) {
        // Sem foto em lugar nenhum: o avatar presente (placeholder).
        let harness = on_credits_page(cx, ScriptedResponse::json(404, r#"{"status":404}"#)).await;
        assert!(
            found(cx, harness.window, "album-credits-hero-avatar"),
            "sem foto, o avatar segue no herói (placeholder)"
        );

        // Com a resposta do artista, a foto completa no armazenamento.
        let server = credits_server(ScriptedResponse::json(404, r#"{"status":404}"#));
        server.on(
            "GET",
            "/v1/artists/8847",
            ScriptedResponse::json(
                200,
                r#"{"id":8847,"name":"Ana","picture":"aaaaaaaa-1111-4222-8333-444444444444"}"#,
            ),
        );
        let session = signed_in_session(cx, &server).await;
        let (player, gate) = gated_player(cx, &session);
        let (window, shell) = open_shell(cx, session, player);
        let router = shell.read_with(cx, |shell, _| shell.router().clone());
        router.update(cx, |router, cx| {
            router.open(Route::AlbumCredits(model::AlbumId(21)), cx)
        });
        for _ in 0..500 {
            cx.run_until_parked();
            let done = shell.read_with(cx, |shell, cx| {
                matches!(
                    shell
                        .pages()
                        .read(cx)
                        .page(&Route::AlbumCredits(model::AlbumId(21))),
                    Some(crate::pages::store::Loadable::Ready { .. })
                )
            });
            if done {
                break;
            }
            cx.executor().timer(Duration::from_millis(10)).await;
        }
        let picture =
            shell.read_with(cx, |shell, cx| {
                match shell
                    .pages()
                    .read(cx)
                    .page(&Route::AlbumCredits(model::AlbumId(21)))
                {
                    Some(crate::pages::store::Loadable::Ready {
                        data: crate::pages::store::PageData::AlbumCredits(data),
                        ..
                    }) => data.album.artists.first().and_then(|artist| {
                        artist.picture.as_ref().map(|picture| picture.0.clone())
                    }),
                    _ => None,
                }
            });
        assert_eq!(
            picture.as_deref(),
            Some("aaaaaaaa-1111-4222-8333-444444444444"),
            "a resposta do artista completa a foto"
        );
        assert!(
            found(cx, window, "album-credits-hero-avatar"),
            "com foto, o avatar segue no herói"
        );
        drop(gate);
    }

    /// Os três cards da fixture, o herói e as ações sem o botão Créditos.
    #[gpui_kit::test]
    async fn credits_page_shows_three_track_cards(cx: &mut TestAppContext) {
        let app = on_credits_page(
            cx,
            ScriptedResponse::json(200, r#"{"text":"Um disco diário.","source":"TiVo"}"#),
        )
        .await;
        for id in [
            "album-credits-hero",
            "album-credits-tab-credits",
            "album-credits-tab-info",
            "album-credit-card-0",
            "album-credit-card-1",
            "album-credit-card-2",
            "album-credits-play",
        ] {
            assert!(found(cx, app.window, id), "falta {id}");
        }
        // O `…` de cada card abre o menu da faixa.
        assert!(
            found(cx, app.window, "album-credit-card-0-menu"),
            "falta o menu da faixa"
        );
        // O cabeçalho daqui não tem o botão Créditos.
        assert!(
            !found(cx, app.window, "album-show-credits"),
            "a página de créditos não tem botão Créditos"
        );
        assert!(
            !found(cx, app.window, "album-credits-review"),
            "a resenha mora na Info"
        );
        let _ = app.server;
        let _ = app.shell;
    }

    /// A Info traz a resenha com os créditos gerais; voltar mostra os cards.
    #[gpui_kit::test]
    async fn info_tab_shows_review_and_general_credits(cx: &mut TestAppContext) {
        let app = on_credits_page(
            cx,
            ScriptedResponse::json(200, r#"{"text":"Um disco diário.","source":"TiVo"}"#),
        )
        .await;
        cx.update_window(app.window, |_, window, cx| {
            window.render_frame(cx);
            window.click("album-credits-tab-info", cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert!(found(cx, app.window, "album-credits-info"));
        assert!(found(cx, app.window, "album-credits-review"));
        assert!(
            !found(cx, app.window, "album-credit-card-0"),
            "a Info esconde os cards"
        );
        cx.update_window(app.window, |_, window, cx| {
            window.render_frame(cx);
            window.click("album-credits-tab-credits", cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert!(found(cx, app.window, "album-credit-card-0"));
        assert!(
            !found(cx, app.window, "album-credits-review"),
            "os cards escondem a Info"
        );
        let _ = app.server;
        let _ = app.shell;
    }

    /// A resenha que falta (404) deixa a Info só com os créditos gerais.
    #[gpui_kit::test]
    async fn info_tab_without_review_shows_general_credits(cx: &mut TestAppContext) {
        let app = on_credits_page(cx, ScriptedResponse::json(404, "{}")).await;
        cx.update_window(app.window, |_, window, cx| {
            window.render_frame(cx);
            window.click("album-credits-tab-info", cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert!(found(cx, app.window, "album-credits-info"));
        assert!(
            !found(cx, app.window, "album-credits-review"),
            "sem resenha, sem seção dela"
        );
        let _ = app.server;
        let _ = app.shell;
    }

    /// O teto de 3 colunas: em 1500 px caberiam 4 pelo vão, mas a página
    /// mostra 3; no estreito, ao menos 1.
    #[test]
    fn credit_columns_capped_at_three() {
        assert_eq!(super::credit_columns(1500.0), super::CREDIT_MAX_COLUMNS);
        assert_eq!(super::credit_columns(1500.0), 3);
        let card = (1500.0 - (super::CREDIT_MAX_COLUMNS as f32 - 1.0) * super::CREDIT_CARD_GAP)
            / super::CREDIT_MAX_COLUMNS as f32;
        assert_eq!(card, 484.0);
        assert_eq!(super::credit_columns(300.0), 1);
    }

    /// A Info mostra os créditos gerais sem o recuo dos cards: a pessoa
    /// cola na borda da seção, sem os 57 px que só fazem sentido sob o
    /// número da faixa.
    #[gpui_kit::test]
    async fn info_additional_credits_have_no_indent(cx: &mut TestAppContext) {
        let app = on_credits_page(
            cx,
            ScriptedResponse::json(200, r#"{"text":"Um disco diário.","source":"TiVo"}"#),
        )
        .await;
        cx.update_window(app.window, |_, window, cx| {
            window.render_frame(cx);
            window.click("album-credits-tab-info", cx);
        })
        .unwrap();
        cx.run_until_parked();
        let (info_x, person_x) = cx
            .update_window(app.window, |_, window, cx| {
                window.render_frame(cx);
                let info = window.find("album-credits-info").bounds();
                let person = window.find("album-credits-info-person-0-8847").bounds();
                (info.origin.x, person.origin.x)
            })
            .unwrap();
        let shift: f32 = (person_x - info_x).into();
        assert!(
            shift.abs() < 0.5,
            "a pessoa da Info cola na borda (deslocamento de {shift} px)"
        );
        let _ = app.server;
        let _ = app.shell;
    }

    /// O `…` do card abre o menu da faixa.
    #[gpui_kit::test]
    async fn track_card_menu_opens(cx: &mut TestAppContext) {
        let app = on_credits_page(
            cx,
            ScriptedResponse::json(200, r#"{"text":"Um disco diário.","source":"TiVo"}"#),
        )
        .await;
        cx.update_window(app.window, |_, window, cx| {
            window.render_frame(cx);
            window.click("album-credit-card-0-menu", cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert!(found(cx, app.window, "popup-menu"), "o menu da faixa abriu");
        let _ = app.server;
        let _ = app.shell;
    }
}
