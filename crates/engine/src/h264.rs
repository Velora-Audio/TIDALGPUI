//! Decodificação H.264 das capas animadas e dos trechos de vídeo.
//!
//! Reescrita a partir do comportamento do TidalFast (`video_cover.rs` —
//! nunca copiada): no Linux e no macOS o decodificador é a OpenH264 da
//! Cisco aberta em tempo de execução; sem ela, quem chama segue pintando
//! a capa estática (o aviso traduzido mora no app, chave
//! `player.video.decoder-missing`).
//!
//! - [`split_annex_b`]: fatia o fluxo Annex B em NALs pelos códigos de
//!   início (`0x000001`, com ou sem o zero extra); nada aqui interpreta
//!   o conteúdo do NAL além do seu tipo.
//! - [`Decoder::load`]: abre a biblioteca por `libloading`, tentando cada
//!   nome de [`LIBRARY_NAMES`]; ausente, tudo vira
//!   [`H264Error::MissingLibrary`] e nada quebra.
//! - [`use_still_cover`]: qualquer erro deste módulo pede a capa estática.
//!
//! GAP: os símbolos de decodificação da OpenH264 (`Wels*`) ainda não estão
//! ligados — as assinaturas exatas do C não foram conferidas neste
//! sandbox, e a regra é não inventá-las. Com a biblioteca presente,
//! [`Decoder::decode`] valida os NALs e devolve [`H264Error::Unsupported`];
//! fechar o gap é ligar os símbolos e preencher [`Frame`]. O soname exato
//! do nixpkgs (`libopenh264.so.N`) também fica por conferir no sandbox com
//! rede: [`LIBRARY_NAMES`] tenta os prováveis em ordem.

/// Nomes tentados ao abrir a OpenH264, do mais específico ao genérico.
pub const LIBRARY_NAMES: &[&str] = &[
    "libopenh264.so.8",
    "libopenh264.so.7",
    "libopenh264.so.6",
    "libopenh264.so.2",
    "libopenh264.so",
];

/// Tipo de NAL de uma fatia sem IDR (quadro P/B).
pub const NAL_NON_IDR: u8 = 1;
/// Tipo de NAL de uma fatia IDR (quadro-chave).
pub const NAL_IDR: u8 = 5;
/// Tipo de NAL dos parâmetros da sequência.
pub const NAL_SPS: u8 = 7;
/// Tipo de NAL dos parâmetros da imagem.
pub const NAL_PPS: u8 = 8;

/// Um NAL do fluxo Annex B: só o tipo e o que veio depois do cabeçalho.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Nal<'a> {
    /// Os 5 bits baixos do cabeçalho (`1` fatia comum, `5` IDR…).
    pub kind: u8,
    /// O resto do NAL (cabeçalho fora).
    pub payload: &'a [u8],
}

impl<'a> Nal<'a> {
    /// Se carrega fatia de vídeo (tipos `1`–`5`, com ou sem IDR).
    pub fn is_slice(self) -> bool {
        (1..=5).contains(&self.kind)
    }
}

/// Um quadro decodificado, pronto para a textura (RGB, 3 bytes por pixel).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

/// Erro do H.264. Nunca carrega bytes do fluxo: só a razão — e toda razão
/// pede a capa estática (ver [`use_still_cover`]).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum H264Error {
    /// A OpenH264 não está instalada: segue a capa estática.
    #[error("biblioteca OpenH264 ausente; mostrando a capa estática")]
    MissingLibrary,
    /// A biblioteca abriu, mas os símbolos de decodificação ainda não estão
    /// ligados (gap documentado no topo): segue a capa estática.
    #[error("decodificação H.264 ainda não ligada; mostrando a capa estática")]
    Unsupported,
    /// O fluxo não é um Annex B com fatia de vídeo.
    #[error("fluxo H.264 inválido: {0}")]
    Invalid(&'static str),
}

/// Todo erro deste módulo pede a capa estática no lugar do quadro.
pub fn use_still_cover(_: &H264Error) -> bool {
    true
}

/// Fatia o fluxo Annex B em NALs. Aceita os dois códigos de início
/// (`0x000001` e `0x00000001`); bytes fora de sincronia antes do primeiro
/// código são pulados, e NALs vazios são ignorados.
pub fn split_annex_b(bytes: &[u8]) -> Vec<Nal<'_>> {
    let mut marcas: Vec<(usize, usize)> = Vec::new();
    let mut at = 0;
    while at + 3 <= bytes.len() {
        let codigo = if bytes[at] == 0 && bytes[at + 1] == 0 && bytes[at + 2] == 1 {
            Some(3)
        } else if at + 4 <= bytes.len()
            && bytes[at] == 0
            && bytes[at + 1] == 0
            && bytes[at + 2] == 0
            && bytes[at + 3] == 1
        {
            Some(4)
        } else {
            None
        };
        if let Some(tamanho) = codigo {
            marcas.push((at, tamanho));
            at += tamanho;
        } else {
            at += 1;
        }
    }
    let mut nals = Vec::new();
    for (posicao, marca) in marcas.iter().enumerate() {
        let comeco = marca.0 + marca.1;
        let fim = marcas
            .get(posicao + 1)
            .map(|proxima| proxima.0)
            .unwrap_or(bytes.len());
        let corpo = bytes.get(comeco..fim).unwrap_or(&[]);
        if let Some((cabecalho, resto)) = corpo.split_first() {
            nals.push(Nal {
                kind: cabecalho & 0x1f,
                payload: resto,
            });
        }
    }
    nals
}

/// Se há ao menos um quadro-chave (fatia IDR) entre os NALs.
pub fn has_keyframe(nals: &[Nal<'_>]) -> bool {
    nals.iter().any(|nal| nal.kind == NAL_IDR)
}

/// O decodificador: a biblioteca aberta, quando ela existe.
pub struct Decoder {
    // Segura a abertura: soltar fecha a biblioteca.
    _biblioteca: libloading::Library,
}

impl Decoder {
    /// Abre a primeira OpenH264 encontrada em [`LIBRARY_NAMES`].
    pub fn load() -> Result<Self, H264Error> {
        for nome in LIBRARY_NAMES {
            // A abertura é insegura por natureza (símbolos vindos do fio):
            // o único efeito é mapear a biblioteca, sem chamar nada dela.
            if let Ok(biblioteca) = unsafe { libloading::Library::new(nome) } {
                return Ok(Self {
                    _biblioteca: biblioteca,
                });
            }
        }
        Err(H264Error::MissingLibrary)
    }

    /// Decodifica o primeiro quadro do fluxo Annex B.
    pub fn decode(&self, bytes: &[u8]) -> Result<Frame, H264Error> {
        decode_impl(bytes)
    }
}

/// O coração sem a biblioteca: valida os NALs e para no gap documentado.
fn decode_impl(bytes: &[u8]) -> Result<Frame, H264Error> {
    let nals = split_annex_b(bytes);
    if nals.is_empty() {
        return Err(H264Error::Invalid("sem NALs Annex B"));
    }
    if !nals.iter().any(|nal| nal.is_slice()) {
        return Err(H264Error::Invalid("sem fatia de vídeo (NAL 1–5)"));
    }
    // Gap: os símbolos `Wels*` ainda não estão ligados (ver o topo).
    Err(H264Error::Unsupported)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Uma sequência Annex B mínima: AUD, SPS, PPS e uma fatia IDR.
    fn fixture() -> Vec<u8> {
        let mut saida = Vec::new();
        // (cabeçalho com ref_idc alto, carga qualquer: só a estrutura importa)
        for (cabecalho, carga) in [
            (0x09u8, &[0x10][..]),
            (0x67, &[0x64, 0x00, 0x1f][..]),
            (0x68, &[0xef, 0x06][..]),
            (0x65, &[0xaa, 0xbb, 0xcc][..]),
        ] {
            saida.extend_from_slice(&[0, 0, 0, 1, cabecalho]);
            saida.extend_from_slice(carga);
        }
        saida
    }

    #[test]
    fn annex_b_da_fixture_separa_sps_pps_e_idr() {
        let bytes = fixture();
        let nals = split_annex_b(&bytes);
        let tipos: Vec<u8> = nals.iter().map(|nal| nal.kind).collect();
        assert_eq!(tipos, [9, NAL_SPS, NAL_PPS, NAL_IDR]);
        assert_eq!(nals[1].payload, [0x64, 0x00, 0x1f]);
        assert!(has_keyframe(&nals));
        assert!(nals[3].is_slice());
        assert!(!nals[0].is_slice());
    }

    #[test]
    fn codigo_curto_e_lixo_antes_da_sincronia_nao_quebram() {
        let mut bytes = vec![0xff, 0x00, 0x13, 0x00];
        bytes.extend_from_slice(&[0, 0, 1, 0x67, 0x42]);
        bytes.extend_from_slice(&[0, 0, 0, 1, 0x65, 0x01]);
        let nals = split_annex_b(&bytes);
        assert_eq!(nals.len(), 2);
        assert_eq!(nals[0].kind, NAL_SPS);
        assert_eq!(nals[1].payload, [0x01]);
        assert!(has_keyframe(&nals));
    }

    #[test]
    fn fluxo_sem_nal_ou_sem_fatia_e_invalido() {
        assert_eq!(
            decode_impl(&[]),
            Err(H264Error::Invalid("sem NALs Annex B"))
        );
        assert_eq!(
            decode_impl(&[0x99, 0x88, 0x77]),
            Err(H264Error::Invalid("sem NALs Annex B"))
        );
        let so_sps = [0u8, 0, 0, 1, 0x67, 0x42];
        assert_eq!(
            decode_impl(&so_sps),
            Err(H264Error::Invalid("sem fatia de vídeo (NAL 1–5)"))
        );
    }

    #[test]
    fn quadro_da_fixture_para_no_gap_sem_quebrar() {
        // Com ou sem a biblioteca, o fluxo válido chega ao gap documentado.
        assert_eq!(decode_impl(&fixture()), Err(H264Error::Unsupported));
        assert!(use_still_cover(&H264Error::Unsupported));
    }

    #[test]
    fn biblioteca_ausente_mostra_a_capa_estatica() {
        match Decoder::load() {
            Ok(decodificador) => {
                // Com a biblioteca presente, decodificar não pode quebrar:
                // ou sai o quadro ou o erro que pede a capa estática.
                let saida = decodificador.decode(&fixture());
                assert!(matches!(
                    saida,
                    Ok(_) | Err(H264Error::Unsupported) | Err(H264Error::Invalid(_))
                ));
            }
            Err(erro) => {
                assert_eq!(erro, H264Error::MissingLibrary);
                assert!(use_still_cover(&erro));
            }
        }
    }
}
