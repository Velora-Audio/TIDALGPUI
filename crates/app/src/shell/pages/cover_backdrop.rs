//! O fundo de capa das páginas de coleção: a capa em caixa cheia de
//! 450 px no topo da página, com véu e degradê até o fundo, só no tema
//! escuro.
//!
//! Como o GPUI 0.3.14 não tem filtro de imagem (ver `shell/now_playing`
//! `backdrop.rs`), o desfoque do [`BackdropStyle::Blurred`] é pré-renderizado
//! fora da thread da UI ([`prepare_blurred`], para chamar num `spawn_blocking`
//! como o now playing faz) e guardado no [`BlurredCover`] da página (um por
//! capa: o URL diz se o cache vale). Sem o borrado pronto, o Blurred cai para
//! a capa direta com o véu dele. A caixa rola com a página (filha normal da
//! coluna, sem `absolute`).

use std::sync::Arc;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    AnyElement, App, InteractiveElement, IntoElement, ObjectFit, ParentElement, RenderImage,
    Styled, StyledImage, div, img, linear_color_stop, linear_gradient, px,
};
use tidalgpui_model as model;

use crate::theme::ActiveTidalTheme;
use crate::theme::media;
use crate::theme::tokens::layout;

/// A altura da caixa do fundo de capa.
pub const BACKDROP_HEIGHT: f32 = 450.0;
// A playlist prepara o borrado ao carregar (a capa do 1.º disco); sem
// ele pronto, o `Blurred` usa a capa direta com o véu dele.
// O lado da capa que o Blurred desfoca (tamanho válido do TIDAL).
#[allow(dead_code)]
const BLUR_SOURCE: u32 = 320;
/// O lado da capa nítida do fundo (a maior servida: o fundo estica até
/// ~1500 px de largura, e a de 320 px sai borrada).
const SHARP_SOURCE: u32 = 1280;
/// O `blur(50px)` da referência, aplicado na capa de 320 px.
#[allow(dead_code)]
const BLUR_RADIUS: f32 = 50.0;
/// O véu do Sharp (a capa direta escurece mais).
const SHARP_VEIL: f32 = 0.6;
/// O véu do Blurred (o borrado já tira o contraste).
const BLURRED_VEIL: f32 = 0.4;

/// O estilo do fundo de capa: `Sharp` é a capa direta com véu 0.6,
/// `Blurred` é a capa desfocada (blur 50) com véu 0.4.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackdropStyle {
    Sharp,
    /// Sem o borrado em cache, vale a capa direta com o véu do Blurred.
    Blurred,
}

impl BackdropStyle {
    /// O véu preto sobre a capa em cada estilo.
    fn veil(self) -> f32 {
        match self {
            Self::Sharp => SHARP_VEIL,
            Self::Blurred => BLURRED_VEIL,
        }
    }
}

/// A capa desfocada pronta para o [`BackdropStyle::Blurred`]: o URL que a
/// gerou (o cache da página vale enquanto bater) e a imagem borrada.
pub struct BlurredCover {
    /// O URL da capa que gerou o borrado.
    pub url: String,
    image: Arc<RenderImage>,
}

impl BlurredCover {
    /// A imagem borrada, para desenhar com `img()`.
    pub fn image(&self) -> &Arc<RenderImage> {
        &self.image
    }
}

/// Troca R↔B de cada pixel: o GPUI lê o [`RenderImage`] como BGRA (ver
/// F2.4 do now playing), então o RGBA do crate `image` sairia com o
/// vermelho e o azul trocados.
fn rgba_to_bgra(image: &mut image::RgbaImage) {
    for pixel in image.pixels_mut() {
        pixel.0.swap(0, 2);
    }
}

/// Desfoca a capa (raio 50) fora da thread da UI: o chamador baixa os bytes
/// e roda isto num `spawn_blocking` (como o now playing faz), guardando o
/// [`BlurredCover`] na página; bytes inválidos devolvem `None`.
#[allow(dead_code)]
pub fn prepare_blurred(url: String, bytes: &[u8]) -> Option<BlurredCover> {
    let decoded = image::load_from_memory(bytes).ok()?.to_rgba8();
    let cover = image::imageops::resize(
        &decoded,
        BLUR_SOURCE,
        BLUR_SOURCE,
        image::imageops::FilterType::Triangle,
    );
    let mut blurred = image::imageops::blur(&cover, BLUR_RADIUS);
    rgba_to_bgra(&mut blurred);
    let image = Arc::new(RenderImage::new(vec![image::Frame::new(blurred)]));
    Some(BlurredCover { url, image })
}

/// O fundo de capa no topo da página: enche o contêiner do
/// [`over_backdrop`] (a altura fica nele) com a capa centralizada
/// (`ObjectFit::Cover`), o véu do estilo e o degradê até o fundo. Rola
/// com a página (filha normal, sem `absolute`). `None` sem capa ou no
/// tema claro. O nítido puxa a maior capa servida; o `Blurred` usa o
/// borrado do cache quando ele é da capa, e sem ele pinta só o fundo
/// (sem a capa nítida, que piscaria a cada abertura).
pub fn cover_backdrop(
    cover: Option<&model::Image>,
    style: BackdropStyle,
    blurred: Option<&BlurredCover>,
    cx: &App,
) -> Option<AnyElement> {
    let cover = cover?;
    let url = match style {
        BackdropStyle::Sharp => sharp_cover_url(cover),
        BackdropStyle::Blurred => cover.url(BLUR_SOURCE, BLUR_SOURCE),
    };
    cover_backdrop_url(Some(&url), style, blurred, cx)
}

/// A URL da capa nítida do fundo (a maior servida, não a de 320 px do
/// borrado).
fn sharp_cover_url(cover: &model::Image) -> String {
    cover.url(SHARP_SOURCE, SHARP_SOURCE)
}

/// O corpo sobre o fundo: o contêiner relativo com o fundo em absoluto
/// no topo e o conteúdo por cima — o fundo não ocupa altura de layout e
/// não empurra a página para baixo. O fundo sobe `HEADER_HEIGHT` acima
/// do corpo, até o topo da coluna, para ficar atrás do overlay da barra;
/// a altura soma o recuo para manter a cobertura. Sem fundo, só o conteúdo.
pub fn over_backdrop(backdrop: Option<AnyElement>, content: AnyElement) -> AnyElement {
    let mut stack = div().relative().w_full();
    if let Some(backdrop) = backdrop {
        stack = stack.child(
            div()
                .absolute()
                .top(px(-layout::HEADER_HEIGHT))
                .left_0()
                .right_0()
                .h(px(BACKDROP_HEIGHT + layout::HEADER_HEIGHT))
                .child(backdrop),
        );
    }
    stack.child(content).into_any_element()
}

/// O fundo de capa a partir de um URL pronto (mix e rádio: a capa do
/// TIDAL já vem em URL, sem uuid de `model::Image`). Vale o mesmo que o
/// [`cover_backdrop`]: `None` sem capa ou no tema claro.
pub fn cover_backdrop_url(
    url: Option<&str>,
    style: BackdropStyle,
    blurred: Option<&BlurredCover>,
    cx: &App,
) -> Option<AnyElement> {
    let url = url?;
    // O fundo de capa é um recurso do tema escuro.
    if !cx.theme().is_dark() {
        return None;
    }
    let tidal = cx.tidal().clone();
    let art: AnyElement = match style {
        BackdropStyle::Blurred if blurred.is_some_and(|cached| cached.url == url) => {
            let cached = blurred.expect("o cache bate com a capa");
            img(cached.image().clone())
                .size_full()
                .object_fit(ObjectFit::Cover)
                .into_any_element()
        }
        // Sem o borrado pronto, só o fundo (sem a capa nítida).
        BackdropStyle::Blurred => div().size_full().bg(tidal.window_bg).into_any_element(),
        BackdropStyle::Sharp => crate::image_cache::cover_img(url)
            .size_full()
            .object_fit(ObjectFit::Cover)
            .id("cover-backdrop-sharp")
            .test_support()
            .into_any_element(),
    };
    Some(
        div()
            .id("cover-backdrop")
            .test_support()
            .size_full()
            .relative()
            .overflow_hidden()
            .child(div().absolute().inset_0().child(art))
            .child(div().absolute().inset_0().bg(media::scrim(style.veil())))
            .child(div().absolute().inset_0().bg(linear_gradient(
                180.0,
                linear_color_stop(media::scrim(0.0), 0.0),
                linear_color_stop(tidal.window_bg, 1.0),
            )))
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    //! O aceite do fundo: `cover-backdrop` com altura 450; ausente sem capa e
    //! no tema claro. O borrado sai do `prepare_blurred` (raio 50, 320 px).

    use super::*;
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{
        AppContext, Context, IntoElement, Render, TestAppContext, Window, WindowOptions, div,
    };

    /// A vista mínima que desenha o corpo sobre o fundo (o teste lê os
    /// dois ids e compara as alturas).
    struct OverProbe {
        cover: Option<model::Image>,
    }

    impl Render for OverProbe {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let backdrop = cover_backdrop(self.cover.as_ref(), BackdropStyle::Sharp, None, cx);
            over_backdrop(
                backdrop,
                div()
                    .id("over-body")
                    .test_support()
                    .w_full()
                    .h(px(100.0))
                    .into_any_element(),
            )
        }
    }

    /// A vista mínima que desenha o corpo sobre o fundo dentro de uma
    /// coluna com o recuo da barra (como a `page-column` do shell).
    struct ColumnProbe {
        cover: Option<model::Image>,
        style: BackdropStyle,
    }

    impl Render for ColumnProbe {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let backdrop = cover_backdrop(self.cover.as_ref(), self.style, None, cx);
            div()
                .id("probe-column")
                .test_support()
                .w_full()
                .pt(px(layout::HEADER_HEIGHT))
                .child(over_backdrop(
                    backdrop,
                    div()
                        .id("probe-body")
                        .test_support()
                        .w_full()
                        .h(px(100.0))
                        .into_any_element(),
                ))
                .into_any_element()
        }
    }

    /// A vista mínima que desenha o fundo de capa (o teste lê o id).
    struct Probe {
        cover: Option<model::Image>,
        style: BackdropStyle,
    }

    impl Render for Probe {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            if let Some(backdrop) = cover_backdrop(self.cover.as_ref(), self.style, None, cx) {
                backdrop
            } else {
                div().into_any_element()
            }
        }
    }

    /// A janela de teste com o fundo de capa dentro da coluna com o recuo
    /// da barra (como a `page-column` do shell).
    fn column_window(
        cx: &mut TestAppContext,
        cover: Option<model::Image>,
        style: BackdropStyle,
    ) -> gpui_kit::AnyWindowHandle {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
        });
        let (window, _) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|_| ColumnProbe { cover, style })
            })
            .expect("janela de teste")
        });
        window
    }

    /// A janela de teste com o fundo de capa, no tema pedido.
    fn probe_window(
        cx: &mut TestAppContext,
        cover: Option<model::Image>,
        style: BackdropStyle,
        light: bool,
    ) -> gpui_kit::AnyWindowHandle {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
            if light {
                crate::theme::apply(crate::settings::ThemeChoice::Light, cx);
            }
        });
        let (window, _) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|_| Probe { cover, style })
            })
            .expect("janela de teste")
        });
        window
    }

    /// O corpo começa um recuo abaixo do topo do fundo (o fundo sobe
    /// atrás da barra), não 450 px abaixo dele.
    #[gpui_kit::test]
    fn content_renders_over_backdrop(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
        });
        let (window, _) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|_| OverProbe {
                    cover: Some(model::Image("aaaaaaaa-1111-4222-8333-444444444444".into())),
                })
            })
            .expect("janela de teste")
        });
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let top = window
                .try_find("cover-backdrop")
                .expect("o fundo existe")
                .bounds()
                .origin
                .y;
            let body = window
                .try_find("over-body")
                .expect("o corpo existe")
                .bounds()
                .origin
                .y;
            assert!(
                (f32::from(body) - f32::from(top) - layout::HEADER_HEIGHT).abs() < 1.0,
                "o corpo começa um recuo abaixo do topo do fundo, não 450 px: fundo {top:?}, corpo {body:?}"
            );
        })
        .unwrap();
    }

    /// O fundo sobe até o topo da coluna, atrás do overlay da barra; o
    /// corpo segue abaixo do recuo e o fundo não sai da coluna.
    #[gpui_kit::test]
    fn backdrop_extends_under_top_bar(cx: &mut TestAppContext) {
        // O álbum usa `Sharp`, a playlist usa `Blurred`: o empilhamento
        // é o mesmo `over_backdrop` nos dois.
        for style in [BackdropStyle::Sharp, BackdropStyle::Blurred] {
            cx.update(|cx| {
                gpui_kit::init(cx);
                crate::theme::init(cx);
            });
            let (window, _) = cx.update(|cx| {
                gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                    cx.new(|_| ColumnProbe {
                        cover: Some(model::Image("aaaaaaaa-1112-4222-8333-444444444444".into())),
                        style,
                    })
                })
                .expect("janela de teste")
            });
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                let column = window
                    .try_find("probe-column")
                    .expect("a coluna existe")
                    .bounds();
                let backdrop = window
                    .try_find("cover-backdrop")
                    .expect("o fundo existe")
                    .bounds();
                let body = window
                    .try_find("probe-body")
                    .expect("o corpo existe")
                    .bounds();
                assert!(
                    (f32::from(backdrop.origin.y) - f32::from(column.origin.y)).abs() < 1.0,
                    "o topo do fundo coincide com o da coluna com {style:?}: fundo {backdrop:?}, coluna {column:?}"
                );
                assert!(
                    (f32::from(body.origin.y)
                        - f32::from(column.origin.y)
                        - layout::HEADER_HEIGHT)
                        .abs()
                        < 1.0,
                    "o corpo segue abaixo do recuo com {style:?}: corpo {body:?}, coluna {column:?}"
                );
                assert!(
                    f32::from(backdrop.origin.x) >= f32::from(column.origin.x) - 1.0
                        && f32::from(backdrop.origin.x) + f32::from(backdrop.size.width)
                            <= f32::from(column.origin.x) + f32::from(column.size.width) + 1.0,
                    "o fundo não sai da coluna com {style:?}: fundo {backdrop:?}, coluna {column:?}"
                );
            })
            .unwrap();
        }
    }

    /// O fundo enche o contêiner: a altura é `BACKDROP_HEIGHT +
    /// HEADER_HEIGHT` e a largura é a da coluna, nos dois estilos.
    #[gpui_kit::test]
    fn cover_backdrop_fills_container(cx: &mut TestAppContext) {
        for style in [BackdropStyle::Sharp, BackdropStyle::Blurred] {
            let window = column_window(
                cx,
                Some(model::Image("aaaaaaaa-1111-4222-8333-444444444444".into())),
                style,
            );
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                let column = window
                    .try_find("probe-column")
                    .expect("a coluna existe")
                    .bounds();
                let backdrop = window
                    .try_find("cover-backdrop")
                    .expect("o fundo existe com capa no escuro")
                    .bounds();
                assert!(
                    (f32::from(backdrop.size.height) - (BACKDROP_HEIGHT + layout::HEADER_HEIGHT))
                        .abs()
                        < 1.0,
                    "o fundo tem a altura do contêiner com {style:?}: {backdrop:?}"
                );
                assert!(
                    (f32::from(backdrop.size.width) - f32::from(column.size.width)).abs() < 1.0,
                    "o fundo enche a largura da coluna com {style:?}: {backdrop:?}"
                );
            })
            .unwrap();
        }
    }

    /// Sem o borrado pronto, o `Blurred` não mostra a capa nítida (só o
    /// fundo); o `Sharp` segue com a capa.
    #[gpui_kit::test]
    fn blurred_style_without_cache_has_no_sharp_cover(cx: &mut TestAppContext) {
        let cover = Some(model::Image("aaaaaaaa-1111-4222-8333-444444444444".into()));
        let blurred = probe_window(cx, cover.clone(), BackdropStyle::Blurred, false);
        cx.update_window(blurred, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window.try_find("cover-backdrop").is_some(),
                "o fundo existe sem o borrado pronto"
            );
            assert!(
                window.try_find("cover-backdrop-sharp").is_none(),
                "sem borrado, nenhuma capa nítida no Blurred"
            );
        })
        .unwrap();
        let sharp = probe_window(cx, cover, BackdropStyle::Sharp, false);
        cx.update_window(sharp, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window.try_find("cover-backdrop-sharp").is_some(),
                "o Sharp segue com a capa"
            );
        })
        .unwrap();
    }

    /// A capa nítida do fundo puxa a maior servida (1280), não a de 320
    /// px do borrado.
    #[test]
    fn sharp_backdrop_requests_large_cover() {
        let url = sharp_cover_url(&model::Image("aaaaaaaa-1111-4222-8333-444444444444".into()));
        assert!(url.contains("1280x1280"), "o fundo nítido puxa 1280: {url}");
    }

    /// O borrado sai em BGRA: PNG vermelho puro vira pixel com o azul
    /// na frente (`data[2] > data[0]`), como o GPUI lê o `RenderImage`.
    #[test]
    fn prepare_blurred_is_bgra() {
        let red = image::RgbaImage::from_pixel(8, 8, image::Rgba([255, 0, 0, 255]));
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(red)
            .write_to(&mut png, image::ImageFormat::Png)
            .expect("png vermelho");
        let blurred = prepare_blurred("url".to_string(), &png.into_inner()).expect("o borrado");
        let bytes = blurred.image().as_bytes(0).expect("os bytes do borrado");
        assert!(
            bytes.len() >= 4 && bytes[2] > bytes[0],
            "o vermelho foi para o canal azul: {:?}",
            &bytes[..4]
        );
        assert_eq!(bytes[3], 255, "o alfa segue opaco");
    }

    /// Sem capa, não há fundo (nem rede para buscar).
    #[gpui_kit::test]
    fn backdrop_absent_without_cover(cx: &mut TestAppContext) {
        let window = probe_window(cx, None, BackdropStyle::Sharp, false);
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window.try_find("cover-backdrop").is_none(),
                "sem capa não há fundo"
            );
        })
        .unwrap();
    }

    /// No tema claro, não há fundo de capa.
    #[gpui_kit::test]
    fn backdrop_absent_in_light_theme(cx: &mut TestAppContext) {
        let window = probe_window(
            cx,
            Some(model::Image("aaaaaaaa-1111-4222-8333-444444444444".into())),
            BackdropStyle::Sharp,
            true,
        );
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window.try_find("cover-backdrop").is_none(),
                "no claro não há fundo"
            );
        })
        .unwrap();
    }

    /// O véu de cada estilo (o Sharp escurece mais que o Blurred).
    #[test]
    fn each_style_has_its_own_veil() {
        assert_eq!(BackdropStyle::Sharp.veil(), 0.6);
        assert_eq!(BackdropStyle::Blurred.veil(), 0.4);
    }

    /// Uma capa sintética: metade vermelha, metade azul.
    fn cover_bytes() -> Vec<u8> {
        let mut image = image::RgbaImage::from_pixel(64, 64, image::Rgba([255, 0, 0, 255]));
        for y in 0..64 {
            for x in 0..64 {
                if x > 32 {
                    image.put_pixel(x, y, image::Rgba([0, 0, 255, 255]));
                }
            }
        }
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image)
            .write_to(&mut png, image::ImageFormat::Png)
            .expect("png");
        png.into_inner()
    }

    /// O borrado sai em 320 px com o URL; lixo não é capa.
    #[test]
    fn blurred_cover_is_ready_off_thread() {
        let blurred = prepare_blurred("capa".into(), &cover_bytes()).expect("o borrado");
        assert_eq!(blurred.url, "capa");
        assert_eq!(blurred.image().frame_count(), 1);
        assert_eq!(blurred.image().size(0).width.0, BLUR_SOURCE as i32);
        assert!(prepare_blurred("capa".into(), b"not an image").is_none());
    }
}
