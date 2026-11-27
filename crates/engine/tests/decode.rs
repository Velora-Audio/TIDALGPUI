//! Decodificação com fixtures reais — sem dispositivo, sem rede.

use std::fs::File;
use std::path::PathBuf;

use audio_out::PcmFormat;
use tidalgpui_engine::decode::{Container, DecodedStream, decode};

fn fixture(name: &str) -> File {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    File::open(&path).unwrap_or_else(|error| panic!("fixture {name}: {error}"))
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
