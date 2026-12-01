//! O fundo do now playing, pré-renderizado FORA da thread da UI.
//!
//! O GPUI 0.3.14 não tem filtro de imagem (nada de `blur()`/`saturate()` no
//! estilo) nem transformação afim para `img`/`div` (só `svg()` tem
//! `with_transformation`). A abordagem escolhida: a capa 256 px é baixada e
//! decodificada no runtime, desfocada (raio 28, como o `blur(28px)` do
//! TIDAL), saturada (1.3) e virada numa TIRA de rotação — 120 quadros de
//! 128 px, um a cada 3°, com o mesmo enquadramento de cobertura. O render
//! escolhe o quadro pelo ângulo (360°/min tocando, +30° de costa na pausa,
//! escala 1.18→1.26 como tamanho do elemento) e o GPUI só desenha; a
//! rotação nunca custa um pixel de CPU na thread da UI.
//!
//! A cor da opção COLOR sai da média da capa desfocada, clareada sem mudar
//! o matiz (o "brightened keeping hue" da referência).

use std::sync::Arc;

use gpui_kit::RenderImage;
use image::{Rgba, RgbaImage};

/// O lado da capa usado para o backdrop.
pub(super) const COVER_SIZE: u32 = 256;
/// O raio do `blur(28px)` da referência, aplicado na capa de 256 px.
pub(super) const BLUR_RADIUS: f32 = 28.0;
/// A saturação do `saturate(1.3)` da referência.
pub(super) const SATURATION: f32 = 1.3;
/// O lado de cada quadro da tira (a capa desfocada não tem detalhe fino).
pub(super) const FRAME_SIZE: u32 = 128;
/// O passo angular entre quadros da tira.
pub(super) const FRAME_STEP_DEGREES: f32 = 3.0;
/// Quantos quadros fecham a volta (360° / 3°).
pub(super) const FRAME_COUNT: usize = (360.0 / FRAME_STEP_DEGREES) as usize;

/// A capa desfocada num quadro só, para a barra do player: o mesmo
/// desfoque do fundo do now playing, sem a tira de rotação (a barra não
/// gira).
pub(crate) struct BlurredImage {
    image: Arc<RenderImage>,
}

impl BlurredImage {
    /// O quadro pronto para pintar com `img`.
    pub(crate) fn image(&self) -> &Arc<RenderImage> {
        &self.image
    }
}

/// O fundo pronto: a tira de rotação e a cor média clareada para a opção
/// COLOR. Os quadros são `RenderImage`s independentes (o GPUI não cacheia
/// `ImageSource::Render`, e a entidade solta a tira velha quando troca).
pub(super) struct Backdrop {
    frames: Vec<Arc<RenderImage>>,
    /// A cor da opção COLOR, `0xRRGGBB`.
    pub(super) tint: u32,
}

impl Backdrop {
    /// O quadro mais próximo do ângulo `angle` (graus; qualquer sinal).
    pub(super) fn frame(&self, angle: f32) -> &Arc<RenderImage> {
        let index =
            ((angle.rem_euclid(360.0) / FRAME_STEP_DEGREES).round() as usize) % self.frames.len();
        &self.frames[index]
    }

    /// Os quadros, para a entidade soltar as texturas do atlas do GPUI
    /// quando a tira sai de cena.
    pub(super) fn frames(&self) -> &[Arc<RenderImage>] {
        &self.frames
    }
}

/// Vira RGBA em `RenderImage`: o GPUI lê os dados como BGRA (o `loader`
/// em `platform.rs` troca R↔B), então a troca acontece aqui, antes de
/// guardar. A tinta (`brightened_average`) sai do RGBA original, antes.
pub(crate) fn rgba_to_render_image(mut img: RgbaImage) -> Arc<RenderImage> {
    for pixel in img.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(img)]))
}

/// O miolo compartilhado do desfoque: decodifica, reduz para a capa,
/// desfoca no raio da referência, satura e reduz para o quadro. Roda numa
/// thread de bloqueio do runtime (nunca na UI); bytes inválidos devolvem
/// `None`.
fn blurred_small(bytes: &[u8]) -> Option<RgbaImage> {
    let decoded = image::load_from_memory(bytes).ok()?.to_rgba8();
    let cover = image::imageops::resize(
        &decoded,
        COVER_SIZE,
        COVER_SIZE,
        image::imageops::FilterType::Triangle,
    );
    let blurred = image::imageops::blur(&cover, BLUR_RADIUS);
    let saturated = saturate(&blurred, SATURATION);
    Some(image::imageops::resize(
        &saturated,
        FRAME_SIZE,
        FRAME_SIZE,
        image::imageops::FilterType::Triangle,
    ))
}

/// Decodifica, desfoca, satura e monta a tira de rotação. Roda numa thread
/// de bloqueio do runtime (nunca na UI); bytes inválidos devolvem `None`.
pub(super) fn prepare(bytes: &[u8]) -> Option<Backdrop> {
    blurred_small(bytes).map(assemble)
}

/// Monta a tira de rotação a partir da desfocada de 128 px — fresca ou
/// lida do cache de disco (o jpeg guardado decodifica para os mesmos
/// 128 px).
pub(super) fn assemble(pequena: RgbaImage) -> Backdrop {
    let tint = brightened_average(&pequena);
    let frames = (0..FRAME_COUNT)
        .map(|index| {
            let rotated = rotate_cover(&pequena, index as f32 * FRAME_STEP_DEGREES);
            rgba_to_render_image(rotated)
        })
        .collect();
    Backdrop { frames, tint }
}

/// O jpeg da desfocada de 128 px (o que o cache de disco guarda): o
/// próximo fundo sai do disco sem rede nem blur. Roda numa thread de
/// bloqueio; bytes inválidos devolvem `None`.
pub(super) fn desfocada_jpeg(bytes: &[u8]) -> Option<Vec<u8>> {
    let pequena = blurred_small(bytes)?;
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
        .encode_image(&image::DynamicImage::ImageRgba8(pequena))
        .ok()?;
    Some(jpeg)
}

/// O mesmo desfoque num quadro só, para a barra do player. Roda numa
/// thread de bloqueio do runtime (nunca na UI); bytes inválidos devolvem
/// `None`.
pub(crate) fn prepare_blur(bytes: &[u8]) -> Option<BlurredImage> {
    blurred_small(bytes).map(|small| BlurredImage {
        image: rgba_to_render_image(small),
    })
}

/// A saturação do TIDAL: mistura cada canal com a luminância; alfa fica.
fn saturate(image: &RgbaImage, factor: f32) -> RgbaImage {
    let mut out = image.clone();
    for pixel in out.pixels_mut() {
        let [r, g, b, a] = pixel.0;
        let luma = 0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b);
        let channel = |value: u8| {
            (luma + (f32::from(value) - luma) * factor)
                .round()
                .clamp(0.0, 255.0) as u8
        };
        *pixel = Rgba([channel(r), channel(g), channel(b), a]);
    }
    out
}

/// A cor média da capa, clareada mantendo o matiz: o valor máximo sobe até
/// 0.55 e um toque de branco aquece o tom (o "brightened keeping hue").
fn brightened_average(image: &RgbaImage) -> u32 {
    let mut sums = [0u64; 3];
    let mut count = 0u64;
    for pixel in image.pixels() {
        sums[0] += u64::from(pixel.0[0]);
        sums[1] += u64::from(pixel.0[1]);
        sums[2] += u64::from(pixel.0[2]);
        count += 1;
    }
    if count == 0 {
        return crate::theme::media::TINT_FALLBACK;
    }
    let mut rgb = [
        (sums[0] / count) as f32 / 255.0,
        (sums[1] / count) as f32 / 255.0,
        (sums[2] / count) as f32 / 255.0,
    ];
    let brightest = rgb.iter().copied().fold(0.0, f32::max);
    if brightest > f32::EPSILON && brightest < 0.55 {
        let gain = 0.55 / brightest;
        for channel in &mut rgb {
            *channel = (*channel * gain).min(1.0);
        }
    }
    for channel in &mut rgb {
        *channel = (*channel * 0.85 + 0.15).clamp(0.0, 1.0);
    }
    let channel = |value: f32| (value * 255.0).round() as u32;
    (channel(rgb[0]) << 16) | (channel(rgb[1]) << 8) | channel(rgb[2])
}

/// Gira a capa com zoom de cobertura (1/√2) e amostragem bilinear: o
/// quadro inteiro continua preenchido em qualquer ângulo, como o quadrado
/// 160vmax da referência.
fn rotate_cover(source: &RgbaImage, degrees: f32) -> RgbaImage {
    let side = source.width();
    let center = (side as f32 - 1.0) / 2.0;
    let radians = degrees.to_radians();
    let (sin, cos) = radians.sin_cos();
    let inv_zoom = std::f32::consts::FRAC_1_SQRT_2;
    let mut out = RgbaImage::new(side, side);
    for y in 0..side {
        for x in 0..side {
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            let sx = center + (cos * dx + sin * dy) * inv_zoom;
            let sy = center + (-sin * dx + cos * dy) * inv_zoom;
            out.put_pixel(x, y, sample(source, sx, sy));
        }
    }
    out
}

/// Amostra bilinear; fora da imagem vira transparente (a tira é quadrada e
/// o zoom de cobertura evita a borda).
fn sample(source: &RgbaImage, x: f32, y: f32) -> Rgba<u8> {
    let max_x = source.width() as f32 - 1.0;
    let max_y = source.height() as f32 - 1.0;
    if x < 0.0 || y < 0.0 || x > max_x || y > max_y {
        return Rgba([0, 0, 0, 0]);
    }
    let x0 = x.floor() as u32;
    let y0 = y.floor() as u32;
    let x1 = (x0 + 1).min(source.width() - 1);
    let y1 = (y0 + 1).min(source.height() - 1);
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let p00 = source.get_pixel(x0, y0).0;
    let p10 = source.get_pixel(x1, y0).0;
    let p01 = source.get_pixel(x0, y1).0;
    let p11 = source.get_pixel(x1, y1).0;
    let mut out = [0u8; 4];
    for channel in 0..4 {
        let top = f32::from(p00[channel]) * (1.0 - fx) + f32::from(p10[channel]) * fx;
        let bottom = f32::from(p01[channel]) * (1.0 - fx) + f32::from(p11[channel]) * fx;
        out[channel] = (top * (1.0 - fy) + bottom * fy).round() as u8;
    }
    Rgba(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Uma capa sintética: metade vermelha, metade azul, com um gradiente
    /// (o suficiente para o blur/tinta não serem um valor só).
    fn cover_bytes() -> Vec<u8> {
        let mut image = RgbaImage::from_pixel(64, 64, Rgba([255, 0, 0, 255]));
        for y in 0..64 {
            for x in 0..64 {
                if x > 32 {
                    image.put_pixel(x, y, Rgba([0, 0, 255, 255]));
                } else if y > 32 {
                    image.put_pixel(x, y, Rgba([255, 120, 0, 255]));
                }
            }
        }
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image)
            .write_to(&mut png, image::ImageFormat::Png)
            .expect("png");
        png.into_inner()
    }

    #[test]
    fn prepare_builds_a_full_turn_of_frames_with_a_bright_tint() {
        let backdrop = prepare(&cover_bytes()).expect("backdrop");
        assert_eq!(backdrop.frames.len(), FRAME_COUNT);
        assert_eq!(backdrop.frames[0].frame_count(), 1);
        assert_eq!(backdrop.frames[0].size(0).width.0, FRAME_SIZE as i32);
        // Qualquer ângulo acha um quadro; voltas completas repetem a tira.
        let a = backdrop.frame(0.0).id;
        let b = backdrop.frame(360.0).id;
        assert_eq!(a, b);
        // A tinta clareada mantém o matiz dominante (vermelho/azul).
        let red = (backdrop.tint >> 16) & 0xff;
        let blue = backdrop.tint & 0xff;
        assert!(red.max(blue) > 90, "tinta escura: {:#06x}", backdrop.tint);
    }

    #[test]
    fn invalid_bytes_are_not_a_backdrop() {
        assert!(prepare(b"not an image").is_none());
    }

    #[test]
    fn rotation_keeps_the_frame_filled() {
        let source = RgbaImage::from_pixel(FRAME_SIZE, FRAME_SIZE, Rgba([10, 20, 30, 255]));
        for angle in [0.0, 45.0, 90.0, 225.0, 359.0] {
            let rotated = rotate_cover(&source, angle);
            assert_eq!(rotated.dimensions(), source.dimensions());
            // O canto da esquerda em 0° é a borda; ele continua opaco
            // porque o zoom de cobertura amostra dentro da fonte.
            assert!(rotated.pixels().all(|pixel| pixel.0[3] == 255));
        }
    }
}
