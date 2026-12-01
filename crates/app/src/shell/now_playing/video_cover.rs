//! A capa animada do now playing (`videoCover` do álbum): um clipe H.264
//! mudo em loop sobre a capa grande, só com "Capas animadas" ligada e um
//! decodificador por perto. Fora disso, só a capa fixa — como todo erro do
//! `h264` do motor pede a fixa (a T48). Tradução direta do `paint` da
//! referência (`video_cover.rs` — nunca copiada): o uuid vazio não pinta
//! nada e a fixa pinta por baixo de todo jeito.

use tidalgpui_model::{video_cover_size, video_cover_url};

/// A capa grande que o loop mudo pede, em pixels (a fixa do now playing
/// pinta com 640).
pub(super) const COVER_LOOP_PX: u32 = 640;

/// Se o decodificador H.264 está por perto (a OpenH264 da T48, aberta em
/// tempo de execução): sem ele, só a capa fixa — como todo erro do `h264`
/// do motor pede a fixa. A falta avisa no log com o texto da T48 (que sem
/// este uso ficava órfão), como a referência avisa sem a OpenH264.
pub(super) fn decoder_present() -> bool {
    if tidalgpui_engine::h264::Decoder::load().is_some() {
        true
    } else {
        log::warn!("{}", crate::messages::VIDEO_DECODER_MISSING.text());
        false
    }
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
