//! Decodificação com fixtures reais — sem dispositivo, sem rede.

use std::fs::File;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use audio_out::PcmFormat;
use tidalgpui_engine::decode::{Container, DecodedStream, decode};
use tidalgpui_engine::source::{Fetch, FetchError, RangeDone, RangeReader};

fn fixture(name: &str) -> File {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    File::open(&path).unwrap_or_else(|error| panic!("fixture {name}: {error}"))
}

fn fixture_bytes(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|error| panic!("fixture {name}: {error}"))
}

/// Consome o restante do fluxo e devolve o total de frames entregues.
fn drain(stream: &mut DecodedStream) -> u64 {
    let params = stream.params();
    let frame_size = params.frame_size();
    let mut frames = 0;
    while let Some(chunk) = stream.next_pcm().expect("next_pcm") {
        assert_eq!(chunk.params, params, "params mudaram no meio do fluxo");
        assert_eq!(
            chunk.bytes.len() % frame_size,
            0,
            "chunk fora do alinhamento de frame"
        );
        frames += (chunk.bytes.len() / frame_size) as u64;
    }
    frames
}

#[test]
fn flac_hires_decodes_s32le() {
    let mut stream =
        decode(fixture("hires.flac"), Container::Flac).expect("decodifica FLAC hi-res");
    let params = stream.params();
    assert_eq!(params.sample_rate, 96_000);
    assert_eq!(params.channels, 2);
    assert_eq!(params.format, PcmFormat::S32Le);

    let chunk = stream
        .next_pcm()
        .expect("next_pcm")
        .expect("primeiro chunk não vazio");
    let frames = chunk.bytes.len() / params.frame_size();
    assert!(frames > 0, "chunk vazio");
    assert!(
        frames <= params.sample_rate as usize,
        "chunk de {frames} frames: muito grande"
    );
    // Hi-res 24 bits em S32: os 8 bits baixos de cada amostra são zero.
    for sample in chunk.bytes.as_chunks::<4>().0 {
        let value = i32::from_le_bytes(*sample);
        assert_eq!(
            value & 0xFF,
            0,
            "amostra de 24 bits mal expandida: {value:#x}"
        );
    }
}

#[test]
fn aac_adts_decodes() {
    let mut stream = decode(fixture("tone.aac"), Container::Adts).expect("decodifica ADTS");
    let params = stream.params();
    assert_eq!(params.sample_rate, 44_100);
    assert_eq!(params.channels, 2);
    assert_eq!(params.format, PcmFormat::S16Le);

    let chunk = stream
        .next_pcm()
        .expect("next_pcm")
        .expect("primeiro chunk não vazio");
    assert!(
        chunk.bytes.iter().any(|byte| *byte != 0),
        "PCM todo silencioso: o tom não chegou"
    );
    let rest = drain(&mut stream);
    let total = rest + (chunk.bytes.len() / params.frame_size()) as u64;
    // 0,4 s de tom a 44,1 kHz: pelo menos a duração pedida tem que sair.
    assert!(total >= 17_640, "só {total} frames decodificados");
}

#[test]
fn mp4_trim_follows_itunswmpb() {
    // O iTunSMPB do fixture declara 1024 frames de priming e 30_000
    // tocáveis; o stream carrega 46_080 — o total só bate se o corte
    // (começo e fim) for aplicado.
    let mut stream = decode(fixture("gapless.mp4"), Container::Mp4).expect("decodifica MP4");
    assert_eq!(stream.params().sample_rate, 44_100);
    let total = drain(&mut stream);
    let tolerance = 44_100 / 10; // ±1 chunk de ~100 ms
    assert!(
        total.abs_diff(30_000) <= tolerance as u64,
        "total {total} não segue o iTunSMPB (30_000 ± {tolerance})"
    );
}

/// Fetch falso que serve os bytes em pedaços de 8 KiB (como um HTTP
/// fatiado) e conta cada byte entregue ao `sink`; o `sink` pode parar no
/// meio (a transferência é abortada, como no `Range` de verdade). O total
/// anunciado pode mentir via `total_anunciado` para simular faixas maiores
/// que o teto antigo de 256 MiB.
struct ContagemFetch {
    bytes: Vec<u8>,
    chamadas: AtomicU64,
    total_anunciado: Option<u64>,
}

/// Tamanho de cada pedaço entregue ao `sink`.
const PEDACO: u64 = 8 * 1024;

impl ContagemFetch {
    fn novo(bytes: Vec<u8>) -> Self {
        Self {
            bytes,
            chamadas: AtomicU64::new(0),
            total_anunciado: None,
        }
    }
}

impl Fetch for ContagemFetch {
    fn get_bytes(&self, _url: &str) -> Result<Vec<u8>, FetchError> {
        Ok(self.bytes.clone())
    }

    fn get_range(
        &self,
        _url: &str,
        offset: u64,
        sink: &mut dyn FnMut(&[u8], Option<u64>) -> bool,
    ) -> Result<RangeDone, FetchError> {
        self.chamadas.fetch_add(1, Ordering::SeqCst);
        let total = self.total_anunciado.unwrap_or(self.bytes.len() as u64);
        let mut at = offset.min(self.bytes.len() as u64);
        let mut completo = true;
        while at < self.bytes.len() as u64 {
            let fim = (at + PEDACO).min(self.bytes.len() as u64);
            let pedaco = &self.bytes[at as usize..fim as usize];
            if !sink(pedaco, Some(total)) {
                completo = false;
                break;
            }
            at = fim;
        }
        Ok(RangeDone {
            resumed: true,
            complete: completo,
            total: Some(total),
        })
    }
}

/// Drena o fluxo inteiro para um PCM contínuo.
fn drena_tudo(stream: &mut DecodedStream) -> Vec<u8> {
    let mut pcm = Vec::new();
    while let Some(chunk) = stream.next_pcm().expect("next_pcm") {
        pcm.extend_from_slice(&chunk.bytes);
    }
    pcm
}

fn abre_fluxo(fetch: &Arc<ContagemFetch>) -> DecodedStream {
    let leitor = RangeReader::open(
        Arc::clone(fetch) as Arc<dyn Fetch>,
        "http://exemplo/faixa.m4a".to_string(),
    )
    .expect("abre o leitor por janelas");
    decode(leitor, Container::Mp4).expect("decodifica MP4 em fluxo")
}

#[test]
fn mp4_grande_decodifica_em_fluxo() {
    let bytes = fixture_bytes("long.mp4");
    let mut integral = decode(fixture("long.mp4"), Container::Mp4).expect("decodifica integral");
    let params_integral = integral.params();
    let pcm_integral = drena_tudo(&mut integral);

    let fetch = Arc::new(ContagemFetch::novo(bytes.clone()));
    let mut fluxo = abre_fluxo(&fetch);
    let primeiro = fluxo
        .next_pcm()
        .expect("next_pcm")
        .expect("primeiro chunk não vazio");
    assert!(
        !primeiro.bytes.is_empty(),
        "primeiro chunk vazio: nada decodificou"
    );
    // A busca anda à frente numa thread: o 1.º PCM sai com a abertura e
    // no máximo mais uma janela — o resto chega em segundo plano.
    let chamadas = fetch.chamadas.load(Ordering::SeqCst);
    assert!(
        chamadas <= 2,
        "fluxo não é fluxo: o 1.º PCM precisou de {chamadas} requisições (teto 2)"
    );

    let mut pcm = primeiro.bytes.clone();
    pcm.extend_from_slice(&drena_tudo(&mut fluxo));
    assert_eq!(fluxo.params(), params_integral, "params mudaram no fluxo");
    assert_eq!(pcm, pcm_integral, "PCM do fluxo diverge do integral");
}

#[test]
fn mp4_acima_de_256mib_nao_e_recusado() {
    let bytes = fixture_bytes("long.mp4");
    let mut integral = decode(fixture("long.mp4"), Container::Mp4).expect("decodifica integral");
    let params_integral = integral.params();
    let pcm_integral = drena_tudo(&mut integral);

    let fetch = Arc::new(ContagemFetch {
        bytes,
        chamadas: AtomicU64::new(0),
        total_anunciado: Some(300 * 1024 * 1024),
    });
    let mut fluxo = abre_fluxo(&fetch);
    let pcm = drena_tudo(&mut fluxo);
    assert_eq!(fluxo.params(), params_integral, "params mudaram no fluxo");
    assert_eq!(pcm, pcm_integral, "PCM do fluxo diverge do integral");
}

#[test]
fn he_aac_mp4_decodes_at_the_sbr_rate() {
    let mut stream = decode(fixture("he-aac.mp4"), Container::Mp4).expect("decodifica HE-AAC");
    let params = stream.params();
    // HE-AAC v1: núcleo codificado a 22,05 kHz; o SBR do rusty_aac dobra a
    // taxa de saída de volta para os 44,1 kHz do original.
    assert_eq!(params.sample_rate, 44_100);
    assert_eq!(params.channels, 2);
    assert_eq!(params.format, PcmFormat::S16Le);
    let total = drain(&mut stream);
    assert!(total > 40_000, "só {total} frames decodificados");
}

/// O 1.º PCM sai sem o arquivo inteiro: o fetch libera o 1.º MiB por
/// `get_range` e trava o resto (o `get_bytes` inteiro estaciona — o
/// caminho em fluxo nunca o usa). Se o decode voltasse a baixar tudo
/// antes do 1.º PCM, o `recv_timeout` estouraria em vez de passar.
#[test]
fn primeiro_pcm_antes_do_arquivo_inteiro() {
    use std::time::Duration;

    /// Libera só o 1.º MiB por janelas; o resto (e o `get_bytes`
    /// inteiro) trava estacionado.
    struct LiberaUmMebi {
        bytes: Vec<u8>,
        servidos: AtomicU64,
    }

    impl Fetch for LiberaUmMebi {
        fn get_bytes(&self, _url: &str) -> Result<Vec<u8>, FetchError> {
            // O caminho inteiro não existe mais: estacionar aqui prova
            // que ninguém o usa (só o `get_range` serve).
            std::thread::park();
            unreachable!("o get_bytes inteiro voltou a ser usado");
        }

        fn get_range(
            &self,
            _url: &str,
            offset: u64,
            sink: &mut dyn FnMut(&[u8], Option<u64>) -> bool,
        ) -> Result<RangeDone, FetchError> {
            const TETO_LIBERADO: u64 = 1024 * 1024;
            assert!(
                offset < TETO_LIBERADO,
                "o fluxo pediu além do 1.º MiB antes do 1.º PCM: {offset}"
            );
            let total = self.bytes.len() as u64;
            let mut at = offset.min(total);
            let mut completo = true;
            while at < total {
                let fim = (at + PEDACO).min(total);
                let pedaco = &self.bytes[at as usize..fim as usize];
                self.servidos
                    .fetch_add(pedaco.len() as u64, Ordering::SeqCst);
                if !sink(pedaco, Some(total)) {
                    completo = false;
                    break;
                }
                at = fim;
            }
            Ok(RangeDone {
                resumed: true,
                complete: completo,
                total: Some(total),
            })
        }
    }

    let fetch = Arc::new(LiberaUmMebi {
        bytes: fixture_bytes("long.mp4"),
        servidos: AtomicU64::new(0),
    });
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let leitor = RangeReader::open(
            Arc::clone(&fetch) as Arc<dyn Fetch>,
            "http://exemplo/faixa.m4a".to_string(),
        )
        .expect("abre o leitor por janelas");
        let mut fluxo = decode(leitor, Container::Mp4).expect("decodifica MP4 em fluxo");
        let primeiro = fluxo
            .next_pcm()
            .expect("next_pcm")
            .expect("primeiro chunk não vazio");
        let servidos = fetch.servidos.load(Ordering::SeqCst);
        tx.send((primeiro.bytes.len(), servidos))
            .expect("devolve o 1.º PCM");
    });
    let (tamanho, servidos) = rx
        .recv_timeout(Duration::from_secs(15))
        .expect("o 1.º PCM sai sem o resto: travou esperando o arquivo inteiro");
    assert!(tamanho > 0, "primeiro chunk vazio");
    assert!(
        servidos <= 1024 * 1024,
        "o 1.º PCM precisou de {servidos} bytes: o resto chegou antes dele"
    );
}

/// Fetch lento: cada `get_range` dorme 50 ms (a rede) e conta chamadas e
/// bytes servidos. O `get_bytes` inteiro existe, mas o caminho em fluxo
/// nunca o usa.
struct Lento {
    bytes: Vec<u8>,
    chamadas: AtomicU64,
    servidos: AtomicU64,
}

impl Lento {
    fn novo(bytes: Vec<u8>) -> Self {
        Self {
            bytes,
            chamadas: AtomicU64::new(0),
            servidos: AtomicU64::new(0),
        }
    }

    fn chamadas(&self) -> u64 {
        self.chamadas.load(Ordering::SeqCst)
    }
}

impl Fetch for Lento {
    fn get_bytes(&self, _url: &str) -> Result<Vec<u8>, FetchError> {
        self.chamadas.fetch_add(1, Ordering::SeqCst);
        Ok(self.bytes.clone())
    }

    fn get_range(
        &self,
        _url: &str,
        offset: u64,
        sink: &mut dyn FnMut(&[u8], Option<u64>) -> bool,
    ) -> Result<RangeDone, FetchError> {
        self.chamadas.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(50));
        let total = Some(self.bytes.len() as u64);
        let mut at = offset.min(self.bytes.len() as u64);
        let mut completo = true;
        while at < self.bytes.len() as u64 {
            let fim = (at + PEDACO).min(self.bytes.len() as u64);
            let pedaco = &self.bytes[at as usize..fim as usize];
            self.servidos
                .fetch_add(pedaco.len() as u64, Ordering::SeqCst);
            if !sink(pedaco, total) {
                completo = false;
                break;
            }
            at = fim;
        }
        Ok(RangeDone {
            resumed: true,
            complete: completo,
            total,
        })
    }
}

/// Corpo determinístico de 8 MiB para a contagem de janelas.
fn corpo_oito_mib() -> Vec<u8> {
    (0..8 * 1024 * 1024u32)
        .map(|valor| (valor.wrapping_mul(2_654_435_761) >> 8) as u8)
        .collect()
}

/// O BTS busca à frente sem bloquear o decoder: com 50 ms por requisição,
/// o 1.º PCM sai após no máximo 2 requisições, as seguintes acontecem em
/// segundo plano enquanto ninguém lê, e 8 MiB custam no máximo 10
/// requisições (janelas de 1 MiB).
#[test]
fn bts_busca_a_frente_sem_bloquear_o_decoder() {
    use std::io::Read as _;

    // Fase 1: o 1.º PCM de áudio real sai com no máximo 2 requisições.
    let lento = Arc::new(Lento::novo(fixture_bytes("long.mp4")));
    let leitor = RangeReader::open(
        Arc::clone(&lento) as Arc<dyn Fetch>,
        "http://exemplo/faixa.m4a".to_string(),
    )
    .expect("abre o leitor por janelas");
    let mut fluxo = decode(leitor, Container::Mp4).expect("decodifica MP4 em fluxo");
    fluxo
        .next_pcm()
        .expect("next_pcm")
        .expect("primeiro chunk não vazio");
    assert!(
        lento.chamadas() <= 2,
        "o 1.º PCM precisou de {} requisições (teto 2)",
        lento.chamadas()
    );

    // Fase 2: a busca anda sozinha — sem nenhuma leitura nova, 400 ms de
    // espera têm de render mais janelas em voo.
    let corpo = corpo_oito_mib();
    let lento = Arc::new(Lento::novo(corpo.clone()));
    let mut leitor = RangeReader::open(
        Arc::clone(&lento) as Arc<dyn Fetch>,
        "http://exemplo/faixa.m4a".to_string(),
    )
    .expect("abre o leitor por janelas");
    let mut comeco = vec![0u8; 16 * 1024];
    leitor
        .read_exact(&mut comeco)
        .expect("o começo sai do prefixo");
    assert_eq!(&comeco, &corpo[..16 * 1024], "o começo é o do arquivo");
    std::thread::sleep(std::time::Duration::from_millis(400));
    assert!(
        lento.chamadas() >= 3,
        "a busca não andou sozinha: {} requisições após 400 ms sem ler",
        lento.chamadas()
    );
    let mut resto = Vec::new();
    leitor
        .read_to_end(&mut resto)
        .expect("a leitura completa entrega o arquivo");
    comeco.extend_from_slice(&resto);
    assert_eq!(comeco, corpo, "os bytes lidos são o arquivo inteiro");
    assert!(
        lento.chamadas() <= 10,
        "8 MiB em janelas de 1 MiB: {} requisições (teto 10)",
        lento.chamadas()
    );
}
