//! O herói de coleção (T12): a capa (240, 192 empilhada em ≤600, raio 2
//! com sombra), o título (32 encolhendo até 18), a byline (foto redonda +
//! artista, foto = fonte do nome + 12), as metas em maiúsculas e o selo de
//! qualidade fechando a última meta.
//!
//! A referência é o `hero` de `labs/TidalFast/src/ui/collection.rs`: a
//! ordem é título, byline, metas; o TIDAL não imprime o tipo ("Álbum") —
//! ele só rotula a capa para leitor de tela. O selo segue o
//! [`model::quality_badge_of`]: hi-res é MAX, lossless é HIGH, só perda é
//! LOW; `DOLBY_ATMOS` sozinho não dá selo (como no TidalFast — o gap da
//! T10 fica decidido assim: sem tag que dê selo, vale a qualidade
//! declarada do álbum; sem ela, nenhum selo).

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, BoxShadow, Entity, Hsla, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    StatefulInteractiveElement, Styled, StyledImage, div, img, point, px,
};
use tidalgpui_model as model;

use crate::router::{Route, Router};
use crate::shell::quality_pill::quality_pill;
use crate::shell::with_text_style;
use crate::theme::media;
use crate::theme::palette::Palette;
use crate::theme::tokens::{radius, space, typography};

/// A capa do herói lado a lado (o 240 do TIDAL).
pub const HERO_COVER: f32 = 240.0;
/// A capa do herói empilhado (o 192 do TIDAL).
pub const STACKED_COVER: f32 = 192.0;
/// Abaixo desta largura o herói empilha e centraliza (TIDAL a 314).
pub const STACKED_BELOW: f32 = 600.0;
/// O raio da capa (o 2 do TIDAL).
pub const COVER_RADIUS: f32 = 2.0;
/// O título começa em 32 e encolhe até 18 (o loop do TidalFast).
pub const TITLE_MAX: f32 = 32.0;
/// O piso do título encolhido.
pub const TITLE_MIN: f32 = 18.0;
/// A fonte dos nomes da byline (o semibold 14 do TidalFast).
const BYLINE_SIZE: f32 = 14.0;
/// A foto da byline: a fonte do nome + 12 px, redonda, centralizada.
pub const HERO_AVATAR: f32 = BYLINE_SIZE + 12.0;

/// O herói de uma coleção (álbum, playlist, mix): capa, título, byline
/// clicável, metas e selo. `kind` só rotula a capa para leitor de tela
/// (o TIDAL não o imprime); `avatar` é o URL da foto (`None` mostra só o
/// nome); `badge` fecha a última meta, 8 px após o texto; `title_color` é
/// o `#rrggbb` em que o TIDAL imprime o título do mix (`None` é a cor do
/// tema).
#[derive(Debug, Clone)]
pub struct Hero {
    pub cover: Option<String>,
    pub title: String,
    pub kind: Option<String>,
    pub description: Option<String>,
    pub byline: Vec<(String, Option<Route>)>,
    pub avatar: Option<String>,
    pub meta: Vec<String>,
    pub badge: Option<model::AudioQuality>,
    pub title_color: Option<String>,
}

/// O tamanho do título: 32 encolhendo de 2 em 2 até 18 enquanto a largura
/// estimada passa de `available` (o loop do TidalFast; a estimativa é
/// 0.55em por caractere, pois o GPUI não mede o texto antes de desenhar).
pub fn hero_title_size(title: &str, available: f32) -> f32 {
    let mut size = TITLE_MAX;
    while size > TITLE_MIN {
        if title.chars().count() as f32 * size * 0.55 <= available {
            break;
        }
        size -= 2.0;
    }
    size
}

/// A meta em maiúsculas (o `with_text_style` não aplica o `uppercase` do
/// token, então o texto já sai alto).
pub fn hero_meta_text(meta: &str) -> String {
    meta.to_uppercase()
}

/// A cor do título: a que o TIDAL manda (`#rrggbb`, o mix), senão a do
/// tema. Dado sujo (sem `#`, tamanho errado, fora do hexadecimal) cai
/// fora e volta a cor do tema.
fn title_tint(color: Option<&str>, tidal: &Palette) -> Hsla {
    color.and_then(hex_color).unwrap_or(tidal.text_10)
}

/// Um `#rrggbb` do TIDAL como cor da tela (o `hex_color` do TidalFast).
fn hex_color(text: &str) -> Option<Hsla> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    let value = u32::from_str_radix(hex, 16).ok()?;
    Some(media::art(value))
}

/// A fonte dos nomes da byline (o semibold 14 do TidalFast).
const BYLINE: typography::TextStyle = typography::TextStyle {
    size: BYLINE_SIZE,
    line_height: 20.0,
    weight: 600,
    uppercase: false,
    letter_spacing: 0.0,
};

/// As metas em maiúsculas (o semibold 10 do TidalFast; o maiúsculo sai do
/// [`hero_meta_text`], pois o `with_text_style` não aplica o `uppercase`).
const META: typography::TextStyle = typography::TextStyle {
    size: 10.0,
    line_height: 16.0,
    weight: 600,
    uppercase: true,
    letter_spacing: 1.2,
};

/// O título com o tamanho pedido (o 32 do [`typography::PAGE_TITLE`]
/// encolhendo até 18): altura de linha proporcional à do token.
fn title_style(size: f32) -> typography::TextStyle {
    typography::TextStyle {
        size,
        line_height: size * 40.0 / 32.0,
        weight: 700,
        uppercase: false,
        letter_spacing: -0.32,
    }
}

/// O herói com o id `id`: `width` é a largura da página (empilha e
/// centraliza em ≤600). A coluna de texto centraliza na capa no modo lado
/// a lado; o selo fecha a última meta, 8 px após o texto.
pub fn hero(
    id: &str,
    hero: Hero,
    router: &Entity<Router>,
    width: f32,
    tidal: &Palette,
) -> AnyElement {
    let stacked = width <= STACKED_BELOW;
    let cover_size = if stacked { STACKED_COVER } else { HERO_COVER };
    // O espaço do título: a capa e o vão saem no modo lado a lado.
    let chrome = if stacked { 64.0 } else { HERO_COVER + 64.0 };
    let title_size = hero_title_size(&hero.title, (width - chrome).max(200.0));
    let label = match &hero.kind {
        Some(kind) => format!("{kind}: {}", hero.title),
        None => hero.title.clone(),
    };
    let column = text_column(id, &hero, router, title_size, stacked, tidal);
    let body: AnyElement = if stacked {
        v_flex()
            .w_full()
            .items_center()
            .gap(px(20.0))
            .child(cover_element(
                &format!("{id}-cover"),
                hero.cover.as_deref(),
                cover_size,
                tidal,
            ))
            .child(column)
            .into_any_element()
    } else {
        h_flex()
            .w_full()
            .items_center()
            .gap(px(32.0))
            .child(cover_element(
                &format!("{id}-cover"),
                hero.cover.as_deref(),
                cover_size,
                tidal,
            ))
            .child(column)
            .into_any_element()
    };
    div()
        .id(id.to_string())
        .aria_label(label)
        .test_support()
        .w_full()
        .child(body)
        .into_any_element()
}

/// A capa do herói: o tamanho do modo, raio 2 e a sombra do TIDAL (0 16
/// 32 preto 40%). Sem capa, o bloco do placeholder.
fn cover_element(id: &str, cover: Option<&str>, size: f32, tidal: &Palette) -> AnyElement {
    let art: AnyElement = match cover {
        Some(url) => img(url.to_string())
            .w_full()
            .h_full()
            .object_fit(ObjectFit::Cover)
            .rounded(px(COVER_RADIUS))
            .into_any_element(),
        None => div()
            .w_full()
            .h_full()
            .rounded(px(COVER_RADIUS))
            .bg(tidal.image_placeholder)
            .into_any_element(),
    };
    div()
        .id(id.to_string())
        .test_support()
        .w(px(size))
        .h(px(size))
        .flex_shrink_0()
        .overflow_hidden()
        .shadow(vec![BoxShadow {
            color: media::black().opacity(0.4),
            offset: point(px(0.0), px(16.0)),
            blur_radius: px(32.0),
            spread_radius: px(0.0),
            inset: false,
        }])
        .child(art)
        .into_any_element()
}

/// A coluna de texto: título, byline (foto + artistas), descrição e metas.
/// No modo empilhado, tudo centraliza.
fn text_column(
    id: &str,
    hero: &Hero,
    router: &Entity<Router>,
    title_size: f32,
    stacked: bool,
    tidal: &Palette,
) -> AnyElement {
    let mut column = v_flex().flex_1().min_w_0().gap(px(space::SCALE[2])).child(
        with_text_style(
            div()
                .id(format!("{id}-title"))
                .aria_label(hero.title.clone())
                .test_support()
                .child(hero.title.clone()),
            title_style(title_size),
        )
        .text_color(title_tint(hero.title_color.as_deref(), tidal)),
    );
    // A byline some sem artista; sem foto, só os nomes.
    if !hero.byline.is_empty() {
        column = column.child(byline_element(id, hero, router, stacked, tidal));
    }
    if let Some(description) = hero.description.as_deref().filter(|text| !text.is_empty()) {
        column = column.child(
            with_text_style(
                div()
                    .id(format!("{id}-description"))
                    .test_support()
                    .child(description.to_string()),
                typography::PARAGRAPH_20,
            )
            .text_color(tidal.text_20),
        );
    }
    let last = hero.meta.len().saturating_sub(1);
    for (index, meta) in hero.meta.iter().enumerate() {
        let text = with_text_style(
            div()
                .id(format!("{id}-meta-{index}"))
                .test_support()
                .child(hero_meta_text(meta)),
            META,
        )
        .text_color(tidal.text_20);
        let row: AnyElement = if index == last {
            match hero.badge {
                Some(badge) => h_flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(text)
                    .child(quality_pill(format!("{id}-badge"), badge, tidal))
                    .into_any_element(),
                None => text.into_any_element(),
            }
        } else {
            text.into_any_element()
        };
        column = column.child(row);
    }
    if stacked {
        column.items_center()
    } else {
        column
    }
    .into_any_element()
}

/// A byline: a foto redonda (fonte + 12) e os nomes — cada um abre a rota
/// dele; sem rota, texto solto. Centraliza no modo empilhado.
fn byline_element(
    id: &str,
    hero: &Hero,
    router: &Entity<Router>,
    stacked: bool,
    tidal: &Palette,
) -> AnyElement {
    let mut row = h_flex()
        .id(format!("{id}-byline"))
        .test_support()
        .items_center()
        .gap(px(10.0));
    if stacked {
        row = row.justify_center();
    }
    if let Some(avatar) = hero.avatar.as_deref() {
        let photo: AnyElement = if avatar.is_empty() {
            div()
                .w_full()
                .h_full()
                .rounded(px(radius::FULL))
                .bg(tidal.image_placeholder)
                .into_any_element()
        } else {
            img(avatar.to_string())
                .w_full()
                .h_full()
                .object_fit(ObjectFit::Cover)
                .rounded(px(radius::FULL))
                .into_any_element()
        };
        row = row.child(
            div()
                .id(format!("{id}-avatar"))
                .test_support()
                .w(px(HERO_AVATAR))
                .h(px(HERO_AVATAR))
                .flex_shrink_0()
                .overflow_hidden()
                .rounded(px(radius::FULL))
                .child(photo),
        );
    }
    for (position, (name, route)) in hero.byline.iter().enumerate() {
        if position > 0 {
            row = row.child(
                with_text_style(div().child(", ".to_string()), BYLINE).text_color(tidal.text_20),
            );
        }
        let labeled = with_text_style(
            div()
                .id(format!("{id}-artist-{position}"))
                .aria_label(name.clone())
                .test_support()
                .child(name.clone()),
            BYLINE,
        );
        row = row.child(match route {
            Some(route) => {
                let router = router.clone();
                let route = route.clone();
                labeled
                    .text_color(tidal.text_20)
                    .cursor_pointer()
                    .hover(|style| style.text_color(tidal.text_10))
                    .on_click(move |_, _, cx| {
                        router.update(cx, |router, cx| router.open(route.clone(), cx))
                    })
            }
            None => labeled.text_color(tidal.text_30),
        });
    }
    row.into_any_element()
}

#[cfg(test)]
mod tests {
    //! O aceite da T12: ordem vertical título < artista < metas, avatar =
    //! fonte + 12, selo MAX, sem foto só o nome, capa 192 empilhada em ≤600
    //! e título 32 → 18.

    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{AppContext, Context, IntoElement, Render, TestAppContext, Window};

    use super::*;
    use crate::router::Route;
    use crate::theme::ActiveTidalTheme;

    /// O herói do teste: título, artista com foto, duas metas e selo MAX.
    fn sample() -> Hero {
        Hero {
            cover: Some("https://example.test/capa.jpg".to_string()),
            title: "Discovery".to_string(),
            kind: None,
            description: None,
            byline: vec![(
                "Daft Punk".to_string(),
                Some(Route::Artist(tidalgpui_model::ArtistId(8847))),
            )],
            avatar: Some("https://example.test/foto.jpg".to_string()),
            meta: vec!["9 músicas · 56:13".to_string(), "2013".to_string()],
            badge: Some(model::AudioQuality::HiResLossless),
            title_color: None,
        }
    }

    /// A vista mínima que desenha o herói (o teste lê os ids).
    struct Probe {
        id: String,
        hero: Hero,
        router: Entity<Router>,
        width: f32,
    }

    impl Render for Probe {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let tidal = cx.tidal().clone();
            hero(
                &self.id,
                self.hero.clone(),
                &self.router,
                self.width,
                &tidal,
            )
        }
    }

    /// A janela de teste com o herói, na largura pedida.
    fn probe_window(
        cx: &mut TestAppContext,
        hero: Hero,
        width: f32,
    ) -> (gpui_kit::AnyWindowHandle, Entity<Router>) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
        });
        let router = cx.update(|cx| cx.new(|cx| Router::new(Route::Home, cx)));
        let width_copy = width;
        let hero_copy = hero.clone();
        let router_copy = router.clone();
        let (window, _) = cx.update(|cx| {
            gpui_kit::open_window(gpui_kit::WindowOptions::default(), cx, |_, cx| {
                cx.new(|_| Probe {
                    id: "probe".to_string(),
                    hero: hero_copy,
                    router: router_copy,
                    width: width_copy,
                })
            })
            .expect("janela de teste")
        });
        (window, router)
    }

    /// A ordem vertical: título < artista < faixas < ano (+ selo MAX).
    #[gpui_kit::test]
    fn hero_orders_title_byline_meta(cx: &mut TestAppContext) {
        let (window, _) = probe_window(cx, sample(), 1000.0);
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let y = |id: &str| {
                window
                    .try_find(id.to_string())
                    .unwrap_or_else(|| panic!("o herói tem {id}"))
                    .bounds()
                    .origin
                    .y
            };
            let title = f32::from(y("probe-title"));
            let artist = f32::from(y("probe-artist-0"));
            let tracks = f32::from(y("probe-meta-0"));
            let year = f32::from(y("probe-meta-1"));
            assert!(
                title < artist && artist < tracks && tracks < year,
                "ordem título {title:?} < artista {artist:?} < faixas {tracks:?} < ano {year:?}"
            );
            assert!(
                window.try_find("probe-badge").is_some(),
                "o selo MAX fecha a última meta"
            );
        })
        .unwrap();
    }

    /// O avatar mede a fonte do nome + 12 px.
    #[gpui_kit::test]
    fn hero_avatar_is_font_plus_12(cx: &mut TestAppContext) {
        let (window, _) = probe_window(cx, sample(), 1000.0);
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let avatar = window
                .try_find("probe-avatar")
                .expect("o herói tem foto")
                .bounds()
                .size;
            let side = f32::from(avatar.height);
            assert!(
                (side - HERO_AVATAR).abs() < 1.0,
                "avatar {side:?}, esperado {HERO_AVATAR:?} (fonte + 12)"
            );
        })
        .unwrap();
    }

    /// O avatar é um círculo recortado: mede HERO_AVATAR nos dois eixos
    /// (quadrado com o raio total, o recorte da foto).
    #[gpui_kit::test]
    fn byline_avatar_is_cropped_circle(cx: &mut TestAppContext) {
        let (window, _) = probe_window(cx, sample(), 1000.0);
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let size = window
                .try_find("probe-avatar")
                .expect("o herói tem foto")
                .bounds()
                .size;
            let (wide, high) = (f32::from(size.width), f32::from(size.height));
            assert!(
                (wide - HERO_AVATAR).abs() < 1.0
                    && (high - HERO_AVATAR).abs() < 1.0
                    && (wide - high).abs() < 1.0,
                "avatar {wide:?}x{high:?}, esperado {HERO_AVATAR:?}x{HERO_AVATAR:?} (quadrado)"
            );
        })
        .unwrap();
    }

    /// Sem foto, só o nome (sem avatar, sem quebrar).
    #[gpui_kit::test]
    fn hero_without_avatar_shows_name_only(cx: &mut TestAppContext) {
        let mut hero = sample();
        hero.avatar = None;
        let (window, _) = probe_window(cx, hero, 1000.0);
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window.try_find("probe-avatar").is_none(),
                "sem foto não há avatar"
            );
            assert!(
                window.try_find("probe-artist-0").is_some(),
                "sem foto o nome continua"
            );
        })
        .unwrap();
    }

    /// Empilhado em ≤600: capa 192.
    #[gpui_kit::test]
    fn hero_stacks_below_600(cx: &mut TestAppContext) {
        for (width, cover) in [(1000.0, HERO_COVER), (500.0, STACKED_COVER)] {
            let (window, _) = probe_window(cx, sample(), width);
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                let found = window.try_find("probe-cover").expect("o herói tem capa");
                let side = f32::from(found.bounds().size.width);
                assert!(
                    (side - cover).abs() < 1.0,
                    "capa {side:?} a {width:?} px, esperada {cover:?}"
                );
            })
            .unwrap();
        }
    }

    /// O título encolhe de 32 até 18.
    #[test]
    fn hero_title_shrinks_32_to_18() {
        assert_eq!(hero_title_size("Oi", 2000.0), TITLE_MAX);
        assert_eq!(hero_title_size(&"M".repeat(200), 300.0), TITLE_MIN);
    }

    /// As metas saem em maiúsculas.
    #[test]
    fn hero_meta_is_uppercase() {
        assert_eq!(hero_meta_text("9 músicas · 56:13"), "9 MÚSICAS · 56:13");
    }
}
