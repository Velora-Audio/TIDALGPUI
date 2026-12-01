//! As peças das páginas de módulos do TIDAL (d-conta §45–§48): o Explore e
//! as páginas de gênero, humor e década que ele abre — a fileira de pílulas
//! com as setas de paginar, a grade de links com ícone e o título de cada
//! módulo. Quem monta a página é a [`super::shelf::ShelfView`].

use std::rc::Rc;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Disableable, Icon, IconName, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, Entity, EntityId, InteractiveElement, IntoElement, ParentElement,
    ScrollHandle, StatefulInteractiveElement, Styled, Window, div, linear_color_stop,
    linear_gradient, point, px, relative,
};
use tidalgpui_model as model;

use crate::messages;
use crate::router::{Route, Router};
use crate::shell::{icon, with_text_style};
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};

/// O título das páginas de módulos e do Feed: 27 em negrito.
pub(super) const HEADLINE: typography::TextStyle = typography::TextStyle {
    size: 27.0,
    line_height: 32.0,
    weight: 700,
    uppercase: false,
    letter_spacing: 0.0,
};

const PILL: typography::TextStyle = typography::TextStyle {
    size: 15.0,
    line_height: 20.0,
    weight: 600,
    uppercase: false,
    letter_spacing: 0.0,
};

const LINK: typography::TextStyle = typography::TextStyle {
    size: 14.0,
    line_height: 20.0,
    weight: 600,
    uppercase: false,
    letter_spacing: 0.0,
};

/// Do título da página ao primeiro módulo.
pub(super) const HEADING_GAP: f32 = 24.0;
/// Entre um módulo e o seguinte.
pub(super) const MODULE_GAP: f32 = 40.0;
/// As linhas que a tabela de um módulo mostra antes do "View all".
pub(super) const TABLE_ROWS: u32 = 5;

const PILL_HEIGHT: f32 = 46.0;
const PILL_GAP: f32 = 20.0;
/// Do cabeçalho às pílulas, e delas ao módulo seguinte.
const PILL_ABOVE: f32 = 33.0;
const PILL_BELOW: f32 = 67.0;
/// O esmaecido da borda e o botão de paginar sobre ele.
const FADE: f32 = 96.0;
const ARROW: f32 = 32.0;
const LINK_COLUMNS: usize = 3;
const LINK_COLUMN: f32 = 303.0;
const LINK_ROW: f32 = 58.0;

/// Uma página de módulos (e não a lista única de um "View all").
pub(crate) fn is_module_page(path: &str) -> bool {
    path.starts_with("pages/")
        && !path.starts_with("pages/data")
        && !path.starts_with("pages/single-module-page")
}

/// A rota fica sob "Explore" na sidebar.
pub(crate) fn is_explore(route: &Route) -> bool {
    match route {
        Route::Explore => true,
        Route::Shelf { path, .. } => is_module_page(path),
        _ => false,
    }
}

/// Os links de um módulo: título, caminho e o ícone que o TIDAL nomeia.
fn links(shelf: &model::Shelf) -> impl Iterator<Item = (&str, &str, Option<&str>)> {
    shelf.items.iter().filter_map(|card| match &card.item {
        model::ShelfItem::PageLink { title, path, icon } => {
            Some((title.as_str(), path.as_str(), icon.as_deref()))
        }
        _ => None,
    })
}

fn open(router: &Entity<Router>, title: &str, path: &str, cx: &mut App) {
    let route = Route::Shelf {
        title: title.to_string(),
        path: path.to_string(),
    };
    router.update(cx, |router, cx| router.open(route, cx));
}

/// O cabeçalho de um módulo: o título e, com `more`, o "View all". O
/// cabeçalho inteiro abre a lista.
pub(super) fn module_header(
    id: String,
    shelf: &model::Shelf,
    router: &Entity<Router>,
    tidal: &Palette,
) -> AnyElement {
    let title = shelf.title.clone().unwrap_or_default();
    let header = h_flex()
        .id(id)
        .w_full()
        .items_center()
        .justify_between()
        .child(
            with_text_style(div().child(title.clone()), typography::HEADING_20)
                .text_color(tidal.text_10),
        )
        .when_some(shelf.more.clone(), |header, path| {
            let router = router.clone();
            header
                .cursor_pointer()
                .child(
                    with_text_style(div().child(messages::VIEW_ALL.text()), LINK)
                        .text_color(tidal.text_20),
                )
                .on_click(move |_, _, cx| open(&router, &title, &path, cx))
        });
    header.test_support().into_any_element()
}

/// As setas que a fileira de pílulas mostra: `(para trás, para a frente)`.
pub(super) fn arrows(handle: &ScrollHandle) -> (bool, bool) {
    let at = -f32::from(handle.offset().x);
    let end = f32::from(handle.max_offset().x);
    (at > 0.5, at < end - 0.5)
}

/// Um módulo de pílulas: a fileira rolada de lado com o esmaecido e a
/// seta que a pagina — a seta desliga sem para onde rolar, em vez de
/// sumir.
pub(super) fn pill_module(
    index: usize,
    shelf: &model::Shelf,
    handle: &ScrollHandle,
    view: EntityId,
    router: &Entity<Router>,
    tidal: &Palette,
) -> AnyElement {
    let pills = links(shelf).enumerate().map(|(at, (title, path, _))| {
        let (router, title, path) = (router.clone(), title.to_string(), path.to_string());
        let (hover, ink) = (tidal.link_pill_hover, tidal.link_pill_ink);
        with_text_style(div(), PILL)
            .id(format!("explore-pill-{index}-{at}"))
            .aria_label(title.clone())
            .flex()
            .h(px(PILL_HEIGHT))
            .px(px(20.0))
            .flex_shrink_0()
            .items_center()
            .rounded(px(radius::REGULAR))
            .cursor_pointer()
            .bg(tidal.link_pill)
            .text_color(ink)
            .hover(move |style| style.bg(hover))
            .child(title.clone())
            .on_click(move |_, _, cx| open(&router, &title, &path, cx))
            .test_support()
    });
    let shown = arrows(handle);
    let watched = handle.clone();
    let mut row = div()
        // As medidas da rolagem só existem depois do layout: se mudam o que
        // as setas mostram, a tela se redesenha.
        .on_children_prepainted(move |_, _, cx| {
            if arrows(&watched) != shown {
                cx.defer(move |cx| cx.notify(view));
            }
        })
        .relative()
        .w_full()
        .h(px(PILL_HEIGHT))
        .child(
            h_flex()
                .id(format!("explore-pills-{index}"))
                .w_full()
                .gap(px(PILL_GAP))
                .overflow_x_scroll()
                .track_scroll(handle)
                .children(pills),
        );
    for (back, visible) in [(true, shown.0), (false, shown.1)] {
        row = row.child(arrow(
            &format!("explore-pills-{index}"),
            back,
            handle,
            tidal,
            visible,
        ));
    }
    v_flex()
        .w_full()
        .pb(px(PILL_BELOW))
        .when(shelf.title.is_some(), |module| {
            module.gap(px(PILL_ABOVE)).child(module_header(
                format!("explore-pills-header-{index}"),
                shelf,
                router,
                tidal,
            ))
        })
        .child(row)
        .into_any_element()
}

/// Pagina a fileira rolada por `handle` para trás ou para a frente: o
/// passo é 80% da largura à vista, nunca menos que 200.
pub(super) fn page_row(handle: &ScrollHandle, back: bool, window: &mut Window) {
    let page = (f32::from(handle.bounds().size.width) * 0.8).max(200.0);
    let at = -f32::from(handle.offset().x);
    let end = f32::from(handle.max_offset().x);
    let target = (at + if back { -page } else { page }).clamp(0.0, end);
    handle.set_offset(point(px(-target), handle.offset().y));
    window.refresh();
}

/// A seta (com o esmaecido) que pagina a fileira rolada por `handle`; o id
/// é `{id}-previous` ou `{id}-next`. Ocupa a altura toda da fileira.
/// Botão de verdade: Tab alcança, Enter/Espaço pagina e o foco desenha
/// o anel. Desligada sem para onde rolar, em vez de sumir — e desligada
/// não pinta o esmaecido nem segura o clique: é só o glifo, sem área de
/// clique sobre o conteúdo.
pub(super) fn arrow(
    id: &str,
    back: bool,
    handle: &ScrollHandle,
    tidal: &Palette,
    enabled: bool,
) -> AnyElement {
    let (name, label, glyph) = if back {
        ("previous", messages::PREVIOUS.text(), IconName::ChevronLeft)
    } else {
        ("next", messages::NEXT.text(), IconName::ChevronRight)
    };
    let handle = handle.clone();
    // Desligada, o botão segue desabilitado (semântica e rótulo), mas fora
    // da fileira: sem degradê e sem cobrir o conteúdo — o clique atravessa
    // para os cards, e a seta segue visível na borda. O `Button` sempre
    // tem hitbox (foco, cursor, hover), então sobre os cards ele seguraria
    // o clique mesmo sem `occlude`.
    if !enabled {
        return div()
            .absolute()
            .top_0()
            .bottom_0()
            .w(px(ARROW))
            .flex()
            .items_center()
            .justify_center()
            .map(|slot| {
                if back {
                    slot.left(px(-ARROW))
                } else {
                    slot.right(px(-ARROW))
                }
            })
            .child(
                Button::new(format!("{id}-{name}"))
                    .rounded(px(radius::PILL))
                    .ghost()
                    .disabled(true)
                    .icon(
                        Icon::new(glyph)
                            .with_size(px(24.0))
                            .text_color(tidal.text_10),
                    )
                    .accessibility_label(label)
                    .tooltip(label)
                    .w(px(ARROW))
                    .h_full(),
            )
            .into_any_element();
    }
    let mut button = Button::new(format!("{id}-{name}"))
        .rounded(px(radius::PILL))
        .ghost()
        .icon(
            Icon::new(glyph)
                .with_size(px(24.0))
                .text_color(tidal.text_10),
        )
        .accessibility_label(label)
        .w(px(ARROW))
        .h_full();
    button = button
        .tooltip(label)
        .cursor_pointer()
        // O clique na seta não chega à pílula debaixo dela.
        .occlude()
        .on_click(move |_, window, _| page_row(&handle, back, window));
    let mut fade = div().absolute().top_0().bottom_0().w(px(FADE)).flex();
    if enabled {
        let solid = tidal.window_bg;
        let clear = solid.opacity(0.0);
        let (from, to) = if back { (solid, clear) } else { (clear, solid) };
        fade = fade.bg(linear_gradient(
            90.0,
            linear_color_stop(from, 0.0),
            linear_color_stop(to, 1.0),
        ));
    }
    fade.map(|fade| {
        if back {
            fade.left_0().justify_start()
        } else {
            fade.right_0().justify_end()
        }
    })
    .child(button)
    .into_any_element()
}

/// O ícone de um link: pelo nome que o TIDAL manda, senão pelo caminho e
/// título.
fn link_icon(title: &str, path: &str, named: Option<&str>) -> &'static str {
    let key = format!("{} {path} {title}", named.unwrap_or_default()).to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| key.contains(word));
    if has(&["clean", "explicit"]) {
        "square-e"
    } else if has(&["hires", "hi-res", "master"]) {
        "audio-lines"
    } else if has(&["video"]) {
        "square-play"
    } else if has(&["top", "chart"]) {
        "trophy"
    } else if has(&["new"]) {
        "calendar"
    } else if has(&["mood"]) {
        "sparkles"
    } else {
        "compass"
    }
}

/// Um módulo de links com ícone: três colunas.
pub(super) fn link_module(
    index: usize,
    shelf: &model::Shelf,
    router: &Entity<Router>,
    tidal: &Palette,
) -> AnyElement {
    let cells = links(shelf).enumerate().map(|(at, (title, path, named))| {
        let glyph = link_icon(title, path, named);
        let (router, title, path) = (Rc::new(router.clone()), title.to_string(), path.to_string());
        let hover = tidal.surface_10;
        h_flex()
            .w(relative(1.0 / LINK_COLUMNS as f32))
            .h(px(LINK_ROW))
            .items_center()
            .px(px(space::SCALE[3]))
            .child(
                h_flex()
                    .id(format!("explore-link-{index}-{at}"))
                    .aria_label(title.clone())
                    .h(px(36.0))
                    .max_w_full()
                    .px(px(space::SCALE[3]))
                    .gap(px(11.0))
                    .items_center()
                    .rounded(px(radius::SMALL))
                    .cursor_pointer()
                    .text_color(tidal.text_10)
                    .hover(move |style| style.bg(hover))
                    .child(icon(glyph, 20.0))
                    .child(with_text_style(div().truncate().child(title.clone()), LINK))
                    .on_click(move |_, _, cx| open(&router, &title, &path, cx))
                    .test_support(),
            )
    });
    v_flex()
        .w_full()
        .pb(px(MODULE_GAP))
        .gap(px(space::SCALE[4]))
        .when(shelf.title.is_some(), |module| {
            module.child(module_header(
                format!("explore-links-header-{index}"),
                shelf,
                router,
                tidal,
            ))
        })
        .child(
            h_flex()
                .w_full()
                .max_w(px(LINK_COLUMN * LINK_COLUMNS as f32))
                .flex_wrap()
                .children(cells),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_wear_tidal_s_icons() {
        for (title, path, icon) in [
            ("New", "pages/new", "calendar"),
            ("Top", "pages/top", "trophy"),
            ("Videos", "pages/videos", "square-play"),
            ("HiRes", "pages/hires", "audio-lines"),
            ("Clean Content", "pages/clean_content", "square-e"),
            ("Pop", "pages/genre_pop", "compass"),
        ] {
            assert_eq!(link_icon(title, path, None), icon, "{title}");
        }
    }

    #[test]
    fn module_pages_sit_under_explore_and_view_all_pages_do_not() {
        let shelf = |path: &str| Route::Shelf {
            title: String::new(),
            path: path.into(),
        };
        assert!(is_explore(&Route::Explore));
        assert!(is_explore(&shelf("pages/genre_hip_hop")));
        assert!(!is_explore(&shelf("pages/data/abc")));
        assert!(!is_explore(&shelf(
            "pages/single-module-page/x/1?albumId=1"
        )));
        assert!(!is_explore(&shelf("v2/home/pages/x")));
        assert!(!is_explore(&Route::Home));
    }
}
