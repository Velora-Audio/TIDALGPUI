//! A capa animada do now playing (`videoCover` do álbum): um clipe H.264
//! mudo em loop sobre a capa grande, só com "Capas animadas" ligada e um
//! decodificador por perto. Fora disso, só a capa fixa — como todo erro do
//! `h264` do motor pede a fixa (a T48). Tradução direta do `paint` da
//! referência (`video_cover.rs` — nunca copiada): o uuid vazio não pinta
//! nada e a fixa pinta por baixo de todo jeito.

use std::sync::{Arc, OnceLock};

use gpui_kit::RenderImage;
use tidalgpui_engine::h264::{Frame, H264Error, split_annex_b};
use tidalgpui_model::{video_cover_size, video_cover_url};

/// A capa grande que o loop mudo pede, em pixels (a fixa do now playing
/// pinta com 640).
pub(super) const COVER_LOOP_PX: u32 = 640;

/// A cadência do loop mudo, em quadros por segundo (o mp4 não carrega o
/// ritmo num campo lido aqui, então o passo do timer é fixo).
pub(super) const LOOP_FPS: f64 = 30.0;

/// Quantos quadros o loop guarda, no máximo (dois segundos a 30 fps; o
/// resto é descartado para a tira não estourar a RAM — cada quadro 640²
/// RGBA pesa ~1,6 MB).
pub(super) const MAX_LOOP_FRAMES: usize = 60;

/// Se o decodificador H.264 está por perto (a OpenH264 da T48, aberta em
/// tempo de execução): sem ele, só a capa fixa — como todo erro do `h264`
/// do motor pede a fixa. A falta avisa no log com o texto da T48 (que sem
/// este uso ficava órfão), como a referência avisa sem a OpenH264. A sonda
/// abre a biblioteca uma vez por processo (o `OnceLock`); a entidade ainda
/// guarda o resultado no `cover_decoder` para não sondar por faixa.
pub(super) fn decoder_present() -> bool {
    static CACHE: OnceLock<bool> = OnceLock::new();
    *CACHE.get_or_init(|| {
        if tidalgpui_engine::h264::Decoder::load().is_some() {
            true
        } else {
            log::warn!("{}", crate::messages::VIDEO_DECODER_MISSING.text());
            false
        }
    })
}

/// O loop mudo sobre a capa: a URL do mp4 da `videoCover` no menor tamanho
/// servido que cobre `pixels`. Só sai com "Capas animadas" ligada (`enabled`),
/// um uuid e um decodificador (`decoder`); fora disso, `None` — e quem
/// chama pinta só a capa fixa.
pub(super) fn loop_url(
    uuid: Option<&str>,
    enabled: bool,
    decoder: bool,
    pixels: u32,
) -> Option<String> {
    if !enabled || !decoder {
        return None;
    }
    let uuid = uuid.filter(|uuid| !uuid.is_empty())?;
    Some(video_cover_url(uuid, video_cover_size(pixels)))
}

/// A tira do loop mudo: os quadros prontos para o `img`, a URL que os
/// gerou (o gate pode mudar no meio da faixa) e o cursor do timer.
pub(super) struct CoverLoop {
    url: String,
    frames: Vec<Arc<RenderImage>>,
    /// O quadro pintado agora (só o timer da entidade mexe).
    pub(super) index: usize,
}

impl CoverLoop {
    /// Guarda os quadros do `url`; vazio aqui não acontece (quem chama
    /// descarta a resposta vazia e segue na fixa).
    pub(super) fn new(url: String, frames: Vec<Arc<RenderImage>>) -> Self {
        debug_assert!(!frames.is_empty());
        Self {
            url,
            frames,
            index: 0,
        }
    }

    /// A URL que gerou a tira (o gate do `render` só mostra o loop quando
    /// ela ainda é a pedida).
    pub(super) fn url(&self) -> &str {
        &self.url
    }

    /// Os quadros, para a entidade soltar as texturas do atlas do GPUI
    /// quando a tira sai de cena (como o backdrop).
    pub(super) fn frames(&self) -> &[Arc<RenderImage>] {
        &self.frames
    }

    /// O quadro pintado agora (`None` não acontece: vazio nem é guardado).
    pub(super) fn current(&self) -> Option<&Arc<RenderImage>> {
        self.frames.get(self.index % self.frames.len().max(1))
    }

    /// Avança um quadro com volta ao começo (não faz nada sem quadros).
    pub(super) fn advance(&mut self) {
        if !self.frames.is_empty() {
            self.index = (self.index + 1) % self.frames.len();
        }
    }
}

/// Decodifica o mp4 do loop em quadros: agrupa os NALs por access unit
/// (não fatiado + fatias até a primeira fatia, com os códigos de início
/// reemitidos) e alimenta o `decode` uma vez por unidade — o objeto do
/// decodificador junta as referências dos P-frames entre as chamadas.
/// Qualquer erro pede a fixa (`use_still_cover`), então a resposta é vazia;
/// o teto é o [`MAX_LOOP_FRAMES`].
pub(super) fn decode_loop_frames(
    mut decode: impl FnMut(&[u8]) -> Result<Option<Frame>, H264Error>,
    bytes: &[u8],
) -> Vec<Frame> {
    let mut frames = Vec::new();
    let mut unidade: Vec<u8> = Vec::new();
    for nal in split_annex_b(bytes) {
        unidade.extend_from_slice(&[0, 0, 0, 1]);
        // O cabeçalho com ref_idc alto genérico; decodificador ignora o
        // campo na hora de montar o quadro (o bit proibido segue zero).
        unidade.push(nal.kind | 0x60);
        unidade.extend_from_slice(nal.payload);
        if !nal.is_slice() {
            continue;
        }
        match decode(&unidade) {
            Ok(Some(quadro)) => {
                frames.push(quadro);
                if frames.len() >= MAX_LOOP_FRAMES {
                    break;
                }
            }
            Ok(None) => {}
            Err(_) => return Vec::new(),
        }
        unidade.clear();
    }
    frames
}

/// Vira os quadros decodificados em imagens de 640 px prontas para o `img`:
/// RGB vira RGBA opaco e o que não tem dimensão ou tamanho íntegro cai
/// fora (bytes ruins não derrubam o loop, só encurtam a tira).
pub(super) fn loop_images(frames: Vec<Frame>) -> Vec<Arc<RenderImage>> {
    frames
        .into_iter()
        .filter_map(|frame| {
            if frame.width == 0 || frame.height == 0 {
                return None;
            }
            if frame.rgb.len() != frame.width as usize * frame.height as usize * 3 {
                return None;
            }
            let mut rgba = image::RgbaImage::new(frame.width, frame.height);
            // O tamanho íntegro foi conferido acima: não sobra resto.
            let (trios, _) = frame.rgb.as_chunks::<3>();
            for (pixel, rgb) in rgba.pixels_mut().zip(trios) {
                pixel.0 = [rgb[0], rgb[1], rgb[2], 255];
            }
            let pronto = if frame.width == COVER_LOOP_PX && frame.height == COVER_LOOP_PX {
                rgba
            } else {
                image::imageops::resize(
                    &rgba,
                    COVER_LOOP_PX,
                    COVER_LOOP_PX,
                    image::imageops::FilterType::Triangle,
                )
            };
            Some(Arc::new(RenderImage::new(vec![image::Frame::new(pronto)])))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// O uuid da fixture, com os traços que viram barras na URL.
    const UUID: &str = "6878308-7758431-95eb42915fdd9c";

    #[test]
    fn desligada_ou_sem_decodificador_e_so_a_fixa() {
        // Desligada: nem com uuid e decodificador o loop sai.
        assert_eq!(loop_url(Some(UUID), false, true, 640), None);
        // Sem decodificador: nem ligada com uuid o loop sai.
        assert_eq!(loop_url(Some(UUID), true, false, 640), None);
        // Sem uuid: nem ligada com decodificador o loop sai.
        assert_eq!(loop_url(None, true, true, 640), None);
        assert_eq!(loop_url(Some(""), true, true, 640), None);
    }

    /// Um quadro 2x2 de cor sólida para o decodificador falso.
    fn solid_frame(cor: [u8; 3]) -> Frame {
        Frame {
            width: 2,
            height: 2,
            rgb: vec![
                cor[0], cor[1], cor[2], cor[0], cor[1], cor[2], cor[0], cor[1], cor[2], cor[0],
                cor[1], cor[2],
            ],
        }
    }

    #[test]
    fn loop_agrupa_por_access_unit_e_para_no_erro() {
        // Três fatias (a última em código curto): uma chamada por unidade.
        let bytes = [
            [0u8, 0, 0, 1, 0x65, 0xaa].as_slice(),
            [0, 0, 0, 1, 0x67, 0x42].as_slice(),
            [0, 0, 0, 1, 0x61, 0xbb].as_slice(),
            [0, 0, 1, 0x65, 0xcc].as_slice(),
        ]
        .concat();
        let mut chamadas = 0;
        let quadros = decode_loop_frames(
            |_: &[u8]| {
                chamadas += 1;
                Ok::<Option<Frame>, H264Error>(Some(solid_frame([1, 2, 3])))
            },
            &bytes,
        );
        // A segunda unidade (SPS + fatia) chega inteira; a AUD não existe
        // aqui, então são três unidades de fatia.
        assert_eq!(chamadas, 3);
        assert_eq!(quadros.len(), 3);

        // O erro no meio pede a fixa: a resposta é vazia.
        let quadros = decode_loop_frames(
            |_: &[u8]| Err::<Option<Frame>, H264Error>(H264Error::Unsupported),
            &bytes,
        );
        assert!(quadros.is_empty());
    }

    #[test]
    fn loop_limita_os_quadros_guardados() {
        let mut bytes = Vec::new();
        for _ in 0..(MAX_LOOP_FRAMES + 10) {
            bytes.extend_from_slice(&[0, 0, 0, 1, 0x65, 0x01]);
        }
        let quadros = decode_loop_frames(
            |_: &[u8]| Ok::<Option<Frame>, H264Error>(Some(solid_frame([9, 9, 9]))),
            &bytes,
        );
        assert_eq!(quadros.len(), MAX_LOOP_FRAMES);
    }

    #[test]
    fn quadro_ruim_nao_vira_imagem_e_bom_vira_640() {
        let imagens = loop_images(vec![
            Frame {
                width: 0,
                height: 0,
                rgb: Vec::new(),
            },
            Frame {
                width: 2,
                height: 2,
                rgb: vec![0; 5],
            },
            solid_frame([10, 20, 30]),
        ]);
        assert_eq!(imagens.len(), 1);
        let imagem = &imagens[0];
        assert_eq!(imagem.frame_count(), 1);
        assert_eq!(imagem.size(0).width.0, COVER_LOOP_PX as i32);
        // O tira-e-põe do cursor dá a volta na tira de um quadro só.
        let mut tira = CoverLoop::new("url".into(), imagens);
        assert!(tira.current().is_some());
        tira.advance();
        assert_eq!(tira.index, 0);
    }

    #[test]
    fn ligada_com_tudo_pede_o_mp4_no_tamanho_que_cobre() {
        assert_eq!(
            loop_url(Some(UUID), true, true, 640),
            Some(
                "https://resources.tidal.com/videos/6878308/7758431/95eb42915fdd9c/640x640.mp4"
                    .to_string()
            )
        );
        // 500 px pedem o menor que cobre: 640; 641 px sobem para 750.
        assert!(
            loop_url(Some(UUID), true, true, 500)
                .expect("loop")
                .contains("/640x640.mp4")
        );
        assert!(
            loop_url(Some(UUID), true, true, 641)
                .expect("loop")
                .contains("/750x750.mp4")
        );
    }
}
