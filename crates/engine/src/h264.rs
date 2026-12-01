//! Decodificação H.264 das capas animadas e dos trechos de vídeo.
//!
//! Implementação própria (nada copiado de outro projeto): no Linux e no
//! macOS o decodificador é a OpenH264 da
//! Cisco aberta em tempo de execução; sem ela, quem chama segue pintando
//! a capa estática (o aviso traduzido mora no app, chave
//! `player.video.decoder-missing`).
//!
//! - [`split_annex_b`]: fatia o fluxo Annex B em NALs pelos códigos de
//!   início (`0x000001`, com ou sem o zero extra); nada aqui interpreta
//!   o conteúdo do NAL além do seu tipo.
//! - [`Decoder::load`]: abre a primeira OpenH264 utilizável por
//!   `libloading`, tentando cada nome de [`LIBRARY_NAMES`]; `None` se
//!   nenhuma prestar, e nada quebra.
//! - [`use_still_cover`]: qualquer erro deste módulo pede a capa estática.
//!
//! Decodificação ligada via `libloading`: `WelsCreateDecoder` abre o objeto,
//! a tabela virtual chama `Initialize` (posição 0) e `DecodeFrameNoDelay`
//! (posição 3), e `WelsDestroyDecoder` fecha — ordem e assinaturas copiadas
//! de `codec_api.h` da OpenH264 2.6. O quadro sai em YUV420 interno e vira
//! RGB aqui. O soname da 2.6 do nixpkgs (`libopenh264.so.7`) está entre os
//! tentados em [`LIBRARY_NAMES`], do mais específico ao genérico.

/// Nomes tentados ao abrir a OpenH264, do mais específico ao genérico
/// (o `.so.7` é o da 2.6 do nixpkgs).
pub const LIBRARY_NAMES: &[&str] = &[
    "libopenh264.so.8",
    "libopenh264.so.7",
    "libopenh264.so.6",
    "libopenh264.so",
];

/// A versão maior mínima da OpenH264 (a série 1.x tem outro layout de
/// `SDecodingParam`: a lib leria além da struct).
pub const MINIMA_VERSAO_MAIOR: u32 = 2;

/// Se a versão da OpenH264 serve (maior >= 2). Versão menor recusa sem
/// capa animada nem vídeo — sem crash.
pub fn versao_aceita(maior: u32, _menor: u32) -> bool {
    maior >= MINIMA_VERSAO_MAIOR
}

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
    /// A biblioteca abriu, mas nenhum quadro saiu dela (símbolo ausente,
    /// fluxo sem quadro completo ou erro interno): segue a capa estática.
    #[error("OpenH264 sem quadro decodificado; mostrando a capa estática")]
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

/// O decodificador: a primeira OpenH264 utilizável de [`LIBRARY_NAMES`],
/// com o objeto C criado uma vez e vivo entre os quadros (é nele que mora
/// a referência dos P-frames). Soltar fecha o objeto e a biblioteca.
pub struct Decoder {
    // Segura a abertura: soltar fecha a biblioteca.
    _biblioteca: libloading::Library,
    objeto: *mut std::ffi::c_void,
    sem_atraso: DecodificarSemAtrasoFn,
    destruir: DestruirDecodificadorFn,
}

impl Decoder {
    /// Abre a primeira OpenH264 utilizável (biblioteca + símbolos +
    /// inicialização); `None` se nenhuma prestar, e nada quebra.
    pub fn load() -> Option<Self> {
        for nome in LIBRARY_NAMES {
            // A abertura é insegura por natureza (símbolos vindos do fio):
            // o único efeito é mapear a biblioteca, sem chamar nada dela.
            let biblioteca = match unsafe { libloading::Library::new(nome) } {
                Ok(biblioteca) => biblioteca,
                Err(_) => continue,
            };
            if let Some(decodificador) = Self::abrir(biblioteca) {
                return Some(decodificador);
            }
        }
        None
    }

    /// Cria o objeto C e o inicializa; `None` se algo falhar (a biblioteca
    /// estranha no caminho não envenena as próximas tentativas). A versão
    /// é conferida antes de `Initialize`: série 1.x recusa (sem vídeo,
    /// sem crash).
    fn abrir(biblioteca: libloading::Library) -> Option<Self> {
        if !versao_da_biblioteca_ok(&biblioteca) {
            return None;
        }
        let criar: libloading::Symbol<CriarDecodificadorFn> =
            unsafe { biblioteca.get(b"WelsCreateDecoder") }.ok()?;
        // Copia o endereço para um local: o `Symbol` toma a biblioteca por
        // empréstimo, e ela é movida para o `Decoder` no fim.
        let destruir: DestruirDecodificadorFn =
            unsafe { *biblioteca.get(b"WelsDestroyDecoder").ok()? };

        let mut objeto: *mut std::ffi::c_void = std::ptr::null_mut();
        // Só o efeito é mapear o objeto; nada do fluxo é tocado aqui.
        if unsafe { criar(&mut objeto) } != 0 || objeto.is_null() {
            return None;
        }
        // A tabela virtual começa no próprio objeto; as posições seguem a
        // ordem de declaração da classe em `codec_api.h`.
        let tabela = unsafe { *(objeto as *const *const *const std::ffi::c_void) };
        let inicializar: InicializarFn = unsafe { std::mem::transmute(*tabela.add(0)) };
        let sem_atraso: DecodificarSemAtrasoFn = unsafe { std::mem::transmute(*tabela.add(3)) };

        let parametros = Parametros {
            nome_arquivo: std::ptr::null_mut(),
            carga_cpu: 0,
            camada_alvo: 0,
            metodo_erro: 0,
            so_analise: false,
            tamanho_propriedade: 0,
            tipo_fluxo: TIPO_FLUXO_AVC,
        };
        if unsafe { inicializar(objeto, &parametros) } != 0 {
            unsafe {
                destruir(objeto);
            }
            return None;
        }
        Some(Self {
            _biblioteca: biblioteca,
            objeto,
            sem_atraso,
            destruir,
        })
    }

    /// Alimenta o fluxo Annex B (com os códigos de início, como pede o
    /// exemplo do `codec_api.h`): `Some` com o primeiro quadro pronto,
    /// `None` quando o decodificador consumiu e precisa de mais dados.
    pub fn decode(&mut self, bytes: &[u8]) -> Result<Option<Frame>, H264Error> {
        validar_annex_b(bytes)?;
        let tamanho =
            i32::try_from(bytes.len()).map_err(|_| H264Error::Invalid("fluxo longo demais"))?;
        let mut saida: InfoSaida = unsafe { std::mem::zeroed() };
        let mut planos: [*mut std::ffi::c_uchar; 3] = [std::ptr::null_mut(); 3];
        let estado = unsafe {
            (self.sem_atraso)(
                self.objeto,
                bytes.as_ptr(),
                tamanho,
                planos.as_mut_ptr(),
                &mut saida,
            )
        };
        if estado != 0 {
            return Err(H264Error::Unsupported);
        }
        if saida.pronto != 1 {
            return Ok(None);
        }
        montar_quadro(&saida, &planos).map(Some)
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        if !self.objeto.is_null() {
            // O objeto veio da `WelsCreateDecoder`; o dono libera aqui.
            unsafe {
                (self.destruir)(self.objeto);
            }
        }
    }
}

/// Confere se o fluxo é um Annex B com ao menos uma fatia de vídeo.
fn validar_annex_b(bytes: &[u8]) -> Result<(), H264Error> {
    let nals = split_annex_b(bytes);
    if nals.is_empty() {
        return Err(H264Error::Invalid("sem NALs Annex B"));
    }
    if !nals.iter().any(|nal| nal.is_slice()) {
        return Err(H264Error::Invalid("sem fatia de vídeo (NAL 1–5)"));
    }
    Ok(())
}

/// `videoFormatI420` (`codec_def.h` da OpenH264): a única saída usada aqui.
const FORMATO_I420: std::ffi::c_int = 23;
/// `VIDEO_BITSTREAM_AVC` (`codec_app_def.h`): o fluxo é AVC, não SVC.
const TIPO_FLUXO_AVC: std::ffi::c_int = 0;
/// Lado maior aceito num quadro (protege a conta do RGB de fluxos ruins).
const LADO_MAXIMO_QUADRO: std::ffi::c_int = 4096;

/// Fábricas vindas da biblioteca (`codec_api.h` da OpenH264 2.6):
/// `long WelsCreateDecoder(ISVCDecoder**)` e `void WelsDestroyDecoder(...)`.
type CriarDecodificadorFn = unsafe extern "C" fn(*mut *mut std::ffi::c_void) -> std::ffi::c_long;
type DestruirDecodificadorFn = unsafe extern "C" fn(*mut std::ffi::c_void);
/// Métodos virtuais pela tabela do objeto, na ordem declarada em
/// `codec_api.h`: `Initialize` é a posição 0 e `DecodeFrameNoDelay`, a 3.
/// (`long` vira `c_long`; `DECODING_STATE` é um `enum` de C, ou seja, `int`.)
type InicializarFn =
    unsafe extern "C" fn(*mut std::ffi::c_void, *const Parametros) -> std::ffi::c_long;
type DecodificarSemAtrasoFn = unsafe extern "C" fn(
    *mut std::ffi::c_void,
    *const std::ffi::c_uchar,
    std::ffi::c_int,
    *mut *mut std::ffi::c_uchar,
    *mut InfoSaida,
) -> std::ffi::c_int;

/// Espelha `OpenH264Version` (`codec_ver.h`): maior, menor e revisão.
#[repr(C)]
struct VersaoCodec {
    maior: std::ffi::c_uint,
    menor: std::ffi::c_uint,
    revisao: std::ffi::c_uint,
    _reservado: std::ffi::c_uint,
}

type VersaoFn = unsafe extern "C" fn() -> VersaoCodec;

/// Confere a versão da biblioteca aberta (`WelsGetCodecVersion`, antes de
/// qualquer `Initialize`): maior < 2 recusa. Sem o símbolo, segue como
/// antes (nada se prova).
fn versao_da_biblioteca_ok(biblioteca: &libloading::Library) -> bool {
    let simbolo: libloading::Symbol<VersaoFn> =
        match unsafe { biblioteca.get(b"WelsGetCodecVersion") } {
            Ok(simbolo) => simbolo,
            Err(_) => return true,
        };
    let versao = unsafe { simbolo() };
    versao_aceita(versao.maior, versao.menor)
}

/// Espelha `SDecodingParam` da OpenH264 2.6 (`codec_app_def.h`): zeros em
/// tudo e o tipo de fluxo em AVC, como o exemplo de uso do `codec_api.h`.
#[repr(C)]
struct Parametros {
    nome_arquivo: *mut std::ffi::c_char,
    carga_cpu: std::ffi::c_uint,
    camada_alvo: u8,
    metodo_erro: std::ffi::c_int,
    so_analise: bool,
    tamanho_propriedade: std::ffi::c_uint,
    tipo_fluxo: std::ffi::c_int,
}

/// Espelha `SBufferInfo` da OpenH264 2.6 (`codec_def.h`): o estado do quadro
/// mais as medidas do YUV420 (`sSystemBuffer` embutido) e os três planos.
#[repr(C)]
struct InfoSaida {
    pronto: std::ffi::c_int,
    carimbo_entrada: u64,
    carimbo_saida: u64,
    largura: std::ffi::c_int,
    altura: std::ffi::c_int,
    formato: std::ffi::c_int,
    passo: [std::ffi::c_int; 2],
    plano: [*mut std::ffi::c_uchar; 3],
}

/// Converte o YUV420 pronto em [`Frame`]: confere formato, dimensões e
/// passos antes de tocar nos planos (tudo que a lib devolve é suspeito).
fn montar_quadro(
    saida: &InfoSaida,
    planos: &[*mut std::ffi::c_uchar; 3],
) -> Result<Frame, H264Error> {
    if saida.formato != FORMATO_I420 || planos.iter().any(|plano| plano.is_null()) {
        return Err(H264Error::Unsupported);
    }
    let (largura, altura) = (saida.largura, saida.altura);
    if !(1..=LADO_MAXIMO_QUADRO).contains(&largura) || !(1..=LADO_MAXIMO_QUADRO).contains(&altura) {
        return Err(H264Error::Invalid("dimensões do quadro fora do limite"));
    }
    // Comparado com sinal: passo negativo embrulharia no `as usize` e a
    // guarda passaria, liberando leitura fora do plano.
    if saida.passo[0] <= 0
        || saida.passo[0] < largura
        || saida.passo[1] <= 0
        || (saida.passo[1] as usize) < (largura as usize).div_ceil(2)
    {
        return Err(H264Error::Unsupported);
    }
    let rgb = yuv420_para_rgb(
        planos,
        largura as usize,
        altura as usize,
        saida.passo[0] as usize,
        saida.passo[1] as usize,
    );
    Ok(Frame {
        width: largura as u32,
        height: altura as u32,
        rgb,
    })
}

/// Converte o YUV420 da OpenH264 para RGB entrelaçado (BT.601 inteiro).
///
/// Cada plano é lido pelo seu passo (a largura pode ser menor que ele);
/// o chroma tem metade da resolução em cada eixo.
fn yuv420_para_rgb(
    planos: &[*mut std::ffi::c_uchar; 3],
    largura: usize,
    altura: usize,
    passo_y: usize,
    passo_uv: usize,
) -> Vec<u8> {
    fn prender(valor: i32) -> u8 {
        valor.clamp(0, 255) as u8
    }
    let mut rgb = Vec::with_capacity(largura * altura * 3);
    for linha in 0..altura {
        for coluna in 0..largura {
            // Os planos vivem na biblioteca e valem durante a chamada.
            let y = unsafe { *planos[0].add(linha * passo_y + coluna) } as i32;
            let u = unsafe { *planos[1].add((linha / 2) * passo_uv + coluna / 2) } as i32;
            let v = unsafe { *planos[2].add((linha / 2) * passo_uv + coluna / 2) } as i32;
            let diferenca_y = y - 16;
            let diferenca_u = u - 128;
            let diferenca_v = v - 128;
            rgb.push(prender((298 * diferenca_y + 409 * diferenca_v + 128) >> 8));
            rgb.push(prender(
                (298 * diferenca_y - 100 * diferenca_u - 208 * diferenca_v + 128) >> 8,
            ));
            rgb.push(prender((298 * diferenca_y + 516 * diferenca_u + 128) >> 8));
        }
    }
    rgb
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
    fn versao_serie_1_recusa_e_serie_2_aceita() {
        assert!(!versao_aceita(1, 8), "série 1.x tem outro layout: recusa");
        assert!(!versao_aceita(0, 9));
        assert!(versao_aceita(2, 0));
        assert!(versao_aceita(2, 6));
        assert!(versao_aceita(3, 0));
    }

    #[test]
    fn nomes_tentados_sem_serie_1() {
        assert!(
            !LIBRARY_NAMES.contains(&"libopenh264.so.2"),
            "a 1.x tem outro layout de SDecodingParam"
        );
        assert!(LIBRARY_NAMES.contains(&"libopenh264.so"));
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
            validar_annex_b(&[]),
            Err(H264Error::Invalid("sem NALs Annex B"))
        );
        assert_eq!(
            validar_annex_b(&[0x99, 0x88, 0x77]),
            Err(H264Error::Invalid("sem NALs Annex B"))
        );
        let so_sps = [0u8, 0, 0, 1, 0x67, 0x42];
        assert_eq!(
            validar_annex_b(&so_sps),
            Err(H264Error::Invalid("sem fatia de vídeo (NAL 1–5)"))
        );
    }

    #[test]
    fn fluxo_valido_passa_na_validacao() {
        // A validação é pura (não toca na biblioteca); o decode real mora no
        // `decodifica_quadro_h264_real` com a fixture de 1 KB.
        assert_eq!(validar_annex_b(&fixture()), Ok(()));
        assert!(use_still_cover(&H264Error::Unsupported));
    }

    /// Access unit IDR real (gerado com ffmpeg + libopenh264, 64×64; ver
    /// `tests/fixtures/NOTICE.md`): com a biblioteca presente, decodifica de
    /// verdade — dimensões e RGB íntegro. Sem ela, pula (não falha).
    #[test]
    fn decodifica_quadro_h264_real() {
        let caminho = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/h264_idr.264");
        let bytes = std::fs::read(&caminho).expect("lê a fixture h264_idr.264");
        let mut decodificador = match Decoder::load() {
            Some(decodificador) => decodificador,
            None => {
                eprintln!("SKIP decodifica_quadro_h264_real: OpenH264 ausente");
                return;
            }
        };
        let quadro = decodificador
            .decode(&bytes)
            .expect("decodifica o IDR")
            .expect("o access unit IDR sai num quadro só");
        assert_eq!((quadro.width, quadro.height), (64, 64));
        assert_eq!(quadro.rgb.len(), 64 * 64 * 3);
        assert!(
            quadro.rgb.iter().any(|amostra| *amostra != 0),
            "quadro todo preto: nada foi decodificado"
        );
    }

    #[test]
    fn biblioteca_ausente_mostra_a_capa_estatica() {
        match Decoder::load() {
            Some(mut decodificador) => {
                // Com a biblioteca presente, decodificar não pode quebrar:
                // ou sai um quadro íntegro, ou o `None`/erro que pede a fixa.
                if let Ok(Some(quadro)) = decodificador.decode(&fixture()) {
                    assert!(quadro.width > 0 && quadro.height > 0);
                    assert_eq!(
                        quadro.rgb.len(),
                        quadro.width as usize * quadro.height as usize * 3
                    );
                }
                assert!(use_still_cover(&H264Error::Unsupported));
            }
            None => {
                assert!(use_still_cover(&H264Error::MissingLibrary));
            }
        }
    }
}
