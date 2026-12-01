//! A capa animada do now playing (`videoCover` do álbum): um clipe H.264
//! mudo em loop sobre a capa grande, só com "Capas animadas" ligada e um
//! decodificador por perto. Fora disso, só a capa fixa — como todo erro do
//! `h264` do motor pede a fixa (a T48). Tradução direta do `paint` da
//! referência (`video_cover.rs` — nunca copiada): o uuid vazio não pinta
//! nada e a fixa pinta por baixo de todo jeito.

use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, Ordering},
};

use gpui_kit::RenderImage;
use tidalgpui_engine::h264::{Frame, H264Error};
use tidalgpui_model::{video_cover_size, video_cover_url};

/// Os parâmetros do `avcC`: SPS, PPS e o tamanho do prefixo dos NALs.
type ParametrosAvcc = (Vec<Vec<u8>>, Vec<Vec<u8>>, usize);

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

/// Diz se os bytes são um MP4 ISO-BMFF (`ftyp` no lugar de sempre) e não
/// um Annex B cru: o loop do TIDAL baixa `…mp4`, que é o primeiro caso.
fn is_mp4(bytes: &[u8]) -> bool {
    bytes.len() >= 8 && bytes[4..8] == *b"ftyp"
}

/// Lê um inteiro sem sinal big-endian; fora do fim, `None`.
fn ler_u32(bytes: &[u8], pos: usize) -> Option<u32> {
    bytes
        .get(pos..pos + 4)
        .map(|janela| u32::from_be_bytes([janela[0], janela[1], janela[2], janela[3]]))
}

/// As caixas filhas de `bytes[inicio..fim]` como `(tipo, corpo)`: pula o
/// tamanho e, no `size == 1`, o tamanho largo de 64 bits.
fn caixas(bytes: &[u8], inicio: usize, fim: usize) -> Vec<([u8; 4], &[u8])> {
    let mut filhas = Vec::new();
    let mut pos = inicio;
    while pos + 8 <= fim.min(bytes.len()) {
        let mut tamanho = ler_u32(bytes, pos).unwrap_or(0) as usize;
        let mut cabeca = 8;
        if tamanho == 1 {
            let largo = bytes
                .get(pos + 8..pos + 16)
                .map(|janela| {
                    u64::from_be_bytes([
                        janela[0], janela[1], janela[2], janela[3], janela[4], janela[5],
                        janela[6], janela[7],
                    ])
                })
                .unwrap_or(0);
            tamanho = largo.min(usize::MAX as u64) as usize;
            cabeca = 16;
        }
        if tamanho < cabeca || pos + tamanho > fim.min(bytes.len()) {
            break;
        }
        let tipo: [u8; 4] = bytes[pos + 4..pos + 8].try_into().unwrap_or([0; 4]);
        filhas.push((tipo, &bytes[pos + cabeca..pos + tamanho]));
        if tamanho == 0 {
            break;
        }
        pos += tamanho;
    }
    filhas
}

/// O interior com caixas filhas de cada contêiner: o `stsd` carrega 8
/// bytes de preâmbulo antes das entradas (sem pular, o varredor genérico
/// lê tamanho zero e nunca desce até o `avc1`).
fn interior<'a>(tipo: &[u8; 4], corpo: &'a [u8]) -> Option<&'a [u8]> {
    match tipo {
        b"moov" | b"trak" | b"edts" | b"mdia" | b"minf" | b"dinf" | b"stbl" => Some(corpo),
        b"stsd" => corpo.get(8..),
        // A entrada de amostra visual: 78 bytes fixos antes das caixas
        // filhas (`avcC`, `pasp`…).
        b"avc1" | b"avc3" => corpo.get(78..),
        _ => None,
    }
}

/// O `avcC` do trak de vídeo: os SPS/PPS do `moov` e o tamanho do prefixo
/// de cada NAL nas amostras (`lengthSizeMinusOne + 1`).
fn avcc_do_moov(moov: &[u8]) -> Option<ParametrosAvcc> {
    for (tipo, trak) in caixas(moov, 0, moov.len()) {
        if &tipo != b"trak" {
            continue;
        }
        // Só o trak de vídeo interessa (o de áudio tem `stsz` própria).
        let mut video = false;
        let mut avcc: Option<&[u8]> = None;
        let mut pilha = vec![(tipo, trak)];
        while let Some((pai, corpo)) = pilha.pop() {
            let dentro = interior(&pai, corpo).unwrap_or(corpo);
            for (filho, neto) in caixas(dentro, 0, dentro.len()) {
                if &filho == b"hdlr" && neto.len() >= 12 && neto[8..12] == *b"vide" {
                    video = true;
                }
                if &filho == b"avcC" {
                    avcc = Some(neto);
                }
                if interior(&filho, neto).is_some() {
                    pilha.push((filho, neto));
                }
            }
        }
        let Some(avcc) = avcc.filter(|_| video) else {
            continue;
        };
        if avcc.len() < 7 || avcc[0] != 1 {
            continue;
        }
        let prefixo = (avcc[4] & 0x03) as usize + 1;
        let mut sps = Vec::new();
        let mut pps = Vec::new();
        let mut pos = 6;
        let quantos_sps = (avcc[5] & 0x1f) as usize;
        for _ in 0..quantos_sps {
            let tamanho = avcc
                .get(pos..pos + 2)
                .map(|j| u16::from_be_bytes([j[0], j[1]]))? as usize;
            pos += 2;
            sps.push(avcc.get(pos..pos + tamanho)?.to_vec());
            pos += tamanho;
        }
        let quantos_pps = *avcc.get(pos)? as usize;
        pos += 1;
        for _ in 0..quantos_pps {
            let tamanho = avcc
                .get(pos..pos + 2)
                .map(|j| u16::from_be_bytes([j[0], j[1]]))? as usize;
            pos += 2;
            pps.push(avcc.get(pos..pos + tamanho)?.to_vec());
            pos += tamanho;
        }
        if sps.is_empty() || pps.is_empty() {
            continue;
        }
        return Some((sps, pps, prefixo));
    }
    None
}

/// Os deslocamentos e tamanhos das amostras do trak de vídeo, na ordem de
/// apresentação (`stsc` + `stsz` + `stco`/`co64` do `stbl`).
fn amostras_do_moov(moov: &[u8]) -> Option<Vec<(usize, usize)>> {
    for (tipo, trak) in caixas(moov, 0, moov.len()) {
        if &tipo != b"trak" {
            continue;
        }
        let mut video = false;
        let mut tabelas: Option<(&[u8], &[u8], &[u8])> = None;
        let mut pilha = vec![(tipo, trak)];
        while let Some((pai, corpo)) = pilha.pop() {
            // Guarda as três tabelas do primeiro `stbl` achado no trak.
            let dentro = interior(&pai, corpo).unwrap_or(corpo);
            let mut desta = (None, None, None);
            for (filho, neto) in caixas(dentro, 0, dentro.len()) {
                if &filho == b"hdlr" && neto.len() >= 12 && neto[8..12] == *b"vide" {
                    video = true;
                }
                match &filho {
                    b"stsc" => desta.0 = Some(neto),
                    b"stsz" => desta.1 = Some(neto),
                    b"stco" => {
                        if desta.2.is_none() {
                            desta.2 = Some(neto);
                        }
                    }
                    b"co64" => desta.2 = Some(neto),
                    _ => {}
                }
                if interior(&filho, neto).is_some() {
                    pilha.push((filho, neto));
                }
            }
            if tabelas.is_none()
                && let (Some(stsc), Some(stsz), Some(pontos)) = desta
            {
                tabelas = Some((stsc, stsz, pontos));
            }
        }
        if !video {
            continue;
        }
        let Some((stsc, stsz, pontos)) = tabelas else {
            continue;
        };
        // `stsc`: quantas amostras cada chunk carrega.
        let entradas = ler_u32(stsc, 4).unwrap_or(0) as usize;
        let mut por_chunk: Vec<(u32, u32)> = Vec::new();
        for i in 0..entradas {
            let base = 8 + i * 12;
            por_chunk.push((
                ler_u32(stsc, base).unwrap_or(1),
                ler_u32(stsc, base + 4).unwrap_or(0),
            ));
        }
        if por_chunk.is_empty() {
            continue;
        }
        // `stco`/`co64`: o deslocamento absoluto de cada chunk.
        let largo = pontos.len() >= 8 && {
            // Distingue pelo tamanho da entrada: 4 (`stco`) ou 8 (`co64`).
            let entradas = ler_u32(pontos, 4).unwrap_or(0) as usize;
            pontos.len() >= 8 + entradas * 8
        };
        let chunks = ler_u32(pontos, 4).unwrap_or(0) as usize;
        let mut deslocamentos = Vec::with_capacity(chunks);
        for i in 0..chunks {
            let deslocamento = if largo {
                pontos
                    .get(8 + i * 8..8 + i * 8 + 8)
                    .map(|j| u64::from_be_bytes([j[0], j[1], j[2], j[3], j[4], j[5], j[6], j[7]]))
                    .unwrap_or(0)
            } else {
                ler_u32(pontos, 8 + i * 4).unwrap_or(0) as u64
            };
            deslocamentos.push(deslocamento);
        }
        // `stsz`: o tamanho de cada amostra.
        let uniforme = ler_u32(stsz, 4).unwrap_or(0) as usize;
        let quantas = ler_u32(stsz, 8).unwrap_or(0) as usize;
        let mut tamanhos = Vec::with_capacity(quantas);
        if uniforme != 0 {
            tamanhos.resize(quantas, uniforme);
        } else {
            for i in 0..quantas {
                tamanhos.push(ler_u32(stsz, 12 + i * 4).unwrap_or(0) as usize);
            }
        }
        // Distribui as amostras pelos chunks na ordem do arquivo.
        let mut amostras = Vec::new();
        let mut amostra = 0;
        for (chunk, deslocamento) in deslocamentos.iter().enumerate() {
            let numero = (chunk + 1) as u32;
            let mut por_este = 0;
            for (primeiro, quantos) in &por_chunk {
                if *primeiro <= numero {
                    por_este = *quantos;
                }
            }
            let mut pos = *deslocamento as usize;
            for _ in 0..por_este {
                let Some(tamanho) = tamanhos.get(amostra).copied() else {
                    break;
                };
                amostras.push((pos, tamanho));
                pos = pos.saturating_add(tamanho);
                amostra += 1;
            }
        }
        if amostras.is_empty() {
            continue;
        }
        return Some(amostras);
    }
    None
}

/// Demuxa o MP4 ISO-BMFF do loop para Annex B: SPS/PPS do `avcC` na frente
/// e cada NAL AVCC das amostras com o código de início e o cabeçalho
/// original. Sem `moov` de vídeo íntegro (ou fragmentado, com `moof`),
/// `None` — quem chama segue na fixa.
fn demux_mp4_para_annex_b(bytes: &[u8]) -> Option<Vec<u8>> {
    let topo = caixas(bytes, 0, bytes.len());
    if topo.iter().any(|(tipo, _)| tipo == b"moof") {
        return None;
    }
    let moov = topo.iter().find(|(tipo, _)| tipo == b"moov")?.1;
    let (sps, pps, prefixo) = avcc_do_moov(moov)?;
    let amostras = amostras_do_moov(moov)?;
    let mut saida = Vec::new();
    for parametros in sps.iter().chain(&pps) {
        saida.extend_from_slice(&[0, 0, 0, 1]);
        saida.extend_from_slice(parametros);
    }
    let mut viu_fatia = false;
    for (deslocamento, tamanho) in amostras {
        let fim = deslocamento.checked_add(tamanho)?;
        let amostra = bytes.get(deslocamento..fim)?;
        let mut pos = 0;
        while pos + prefixo <= amostra.len() {
            let mut tamanho_nal = 0usize;
            for i in 0..prefixo {
                tamanho_nal = (tamanho_nal << 8) | amostra[pos + i] as usize;
            }
            pos += prefixo;
            let nal = amostra.get(pos..pos + tamanho_nal)?;
            pos += tamanho_nal;
            if nal.is_empty() {
                continue;
            }
            viu_fatia = viu_fatia || (1..=5).contains(&(nal[0] & 0x1f));
            saida.extend_from_slice(&[0, 0, 0, 1]);
            saida.extend_from_slice(nal);
        }
    }
    if !viu_fatia {
        return None;
    }
    Some(saida)
}

/// Fati­a o Annex B em NALs com o cabeçalho original intacto (sem o
/// `| 0x60` que forçava referência em todo NAL): cada item é o NAL
/// inteiro, do byte de cabeçalho ao fim, sem o código de início.
fn fatiar(fluxo: &[u8]) -> Vec<&[u8]> {
    let mut marcas: Vec<usize> = Vec::new();
    let mut at = 0;
    while at + 3 <= fluxo.len() {
        if fluxo[at] == 0 && fluxo[at + 1] == 0 && fluxo[at + 2] == 1 {
            marcas.push(at);
            at += 3;
        } else if at + 4 <= fluxo.len()
            && fluxo[at] == 0
            && fluxo[at + 1] == 0
            && fluxo[at + 2] == 0
            && fluxo[at + 3] == 1
        {
            marcas.push(at);
            at += 4;
        } else {
            at += 1;
        }
    }
    let mut nals = Vec::new();
    for (posicao, marca) in marcas.iter().enumerate() {
        let codigo = if fluxo[*marca + 2] == 1 { 3 } else { 4 };
        let comeco = marca + codigo;
        let fim = marcas.get(posicao + 1).copied().unwrap_or(fluxo.len());
        if comeco < fim {
            nals.push(&fluxo[comeco..fim]);
        }
    }
    nals
}

/// Decodifica o mp4 do loop em quadros: com ISO-BMFF (`ftyp`), demuxa
/// antes (H.264 em AVCC com SPS/PPS no `moov`, não em Annex B); com Annex
/// B cru, agrupa os NALs por access unit (não fatiado + fatias até a
/// primeira fatia, com os códigos de início reemitidos) e alimenta o
/// `decode` uma vez por unidade — o objeto do decodificador junta as
/// referências dos P-frames entre as chamadas. Atalho de teste sobre o
/// [`decode_loop_frames_cancelavel`] sem cancelamento.
/// Qualquer erro pede a fixa (`use_still_cover`), então a resposta é vazia;
/// o teto é o [`MAX_LOOP_FRAMES`].
#[cfg(test)]
pub(super) fn decode_loop_frames(
    decode: impl FnMut(&[u8]) -> Result<Option<Frame>, H264Error>,
    bytes: &[u8],
) -> Vec<Frame> {
    static LIVRE: AtomicBool = AtomicBool::new(false);
    decode_loop_frames_cancelavel(decode, bytes, &LIVRE)
}

/// O miolo cancelável: `cancelado` sai antes do próximo NAL (a produção
/// aposenta a baixa em voo na troca de faixa; o teste injeta o seu).
pub(super) fn decode_loop_frames_cancelavel(
    mut decode: impl FnMut(&[u8]) -> Result<Option<Frame>, H264Error>,
    bytes: &[u8],
    cancelado: &AtomicBool,
) -> Vec<Frame> {
    let annex_b;
    let fluxo: &[u8] = if is_mp4(bytes) {
        let Some(demuxado) = demux_mp4_para_annex_b(bytes) else {
            return Vec::new();
        };
        annex_b = demuxado;
        &annex_b
    } else {
        bytes
    };
    let mut frames = Vec::new();
    let mut unidade: Vec<u8> = Vec::new();
    for nal in fatiar(fluxo) {
        if cancelado.load(Ordering::Relaxed) {
            return Vec::new();
        }
        let Some((cabeca, _)) = nal.split_first() else {
            continue;
        };
        let kind = cabeca & 0x1f;
        unidade.extend_from_slice(&[0, 0, 0, 1]);
        // O NAL segue intocado, com o cabeçalho original: sem o `| 0x60`
        // que forçava referência em todo NAL (fatias P de referência com
        // `ref_idc` zerado eram rejeitadas pelo decodificador).
        unidade.extend_from_slice(nal);
        if !(1..=5).contains(&kind) {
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
    use tidalgpui_engine::h264::split_annex_b;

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
    fn decode_cancelado_para_antes_do_fim() {
        use std::sync::atomic::Ordering;
        // Três fatias: o falso conta e se aposenta na segunda — o decode
        // para ali (a troca de faixa aposenta a baixa em voo).
        let bytes = [
            [0u8, 0, 0, 1, 0x65, 0xaa].as_slice(),
            [0, 0, 0, 1, 0x61, 0xbb].as_slice(),
            [0, 0, 1, 0x65, 0xcc].as_slice(),
        ]
        .concat();
        let cancel = AtomicBool::new(false);
        let mut chamadas = 0;
        let quadros = decode_loop_frames_cancelavel(
            |_: &[u8]| {
                chamadas += 1;
                if chamadas >= 2 {
                    cancel.store(true, Ordering::Relaxed);
                }
                Ok::<Option<Frame>, H264Error>(Some(solid_frame([1, 2, 3])))
            },
            &bytes,
            &cancel,
        );
        assert!(quadros.is_empty());
        assert_eq!(chamadas, 2, "o decode passou do cancelamento");
        // Já cancelado de saída: nem chama o decode.
        cancel.store(true, Ordering::Relaxed);
        let mut chamadas = 0;
        let quadros = decode_loop_frames_cancelavel(
            |_: &[u8]| {
                chamadas += 1;
                Ok::<Option<Frame>, H264Error>(Some(solid_frame([1, 2, 3])))
            },
            &bytes,
            &cancel,
        );
        assert!(quadros.is_empty());
        assert_eq!(chamadas, 0);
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
    fn capa_animada_demuxa_mp4_real() {
        // Gerada com: ffmpeg -f lavfi -i testsrc=size=64x64:rate=10:duration=1
        // -c:v libx264 -profile:v baseline -pix_fmt yuv420p
        // -movflags +faststart crates/app/tests/fixtures/capa_animada.mp4
        let caminho = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/capa_animada.mp4");
        let bytes = std::fs::read(&caminho).expect("lê a fixture capa_animada.mp4");
        // É um ISO-BMFF de verdade (ftyp), não um Annex B renomeado.
        assert_eq!(&bytes[4..8], b"ftyp");
        let mut unidades: Vec<Vec<u8>> = Vec::new();
        let _ = decode_loop_frames(
            |unidade: &[u8]| {
                unidades.push(unidade.to_vec());
                Ok::<Option<Frame>, H264Error>(None)
            },
            &bytes,
        );
        assert!(!unidades.is_empty(), "o mp4 rende ao menos uma unidade");
        let mut tipos: Vec<u8> = Vec::new();
        for unidade in &unidades {
            // Toda unidade sai com o código longo de início.
            assert!(
                unidade.starts_with(&[0, 0, 0, 1]),
                "unidade sem 00 00 00 01: {unidade:02x?}"
            );
            tipos.extend(split_annex_b(unidade).iter().map(|nal| nal.kind));
        }
        // O fluxo abre com SPS e PPS e tem ao menos um IDR.
        assert!(tipos.len() >= 3, "tipos: {tipos:?}");
        assert_eq!(tipos[0], 7, "o 1º NAL é SPS: {tipos:?}");
        assert_eq!(tipos[1], 8, "o 2º NAL é PPS: {tipos:?}");
        assert!(tipos.contains(&5), "sem IDR: {tipos:?}");

        // Com a OpenH264 por perto, o mp4 rende quadros de verdade; sem
        // ela, o teste pula (não falha).
        let mut decodificador = match tidalgpui_engine::h264::Decoder::load() {
            Some(decodificador) => decodificador,
            None => {
                eprintln!("SKIP capa_animada_demuxa_mp4_real: OpenH264 ausente");
                return;
            }
        };
        let quadros = decode_loop_frames(|chunk| decodificador.decode(chunk), &bytes);
        assert!(!quadros.is_empty(), "o mp4 real rende ao menos 1 quadro");
        assert_eq!(
            quadros[0].rgb.len(),
            quadros[0].width as usize * quadros[0].height as usize * 3
        );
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
