//! Saída CoreAudio compartilhada no macOS: AudioUnit HAL do dispositivo
//! padrão, no formato da faixa (a unidade converte para o dispositivo).
//!
//! Porte do caminho compartilhado de `talune-audio` (`audio/apple`,
//! `audio-v1.1.0`): sem hog, sem negociação física, sem seleção de
//! dispositivo — adaptado ao contrato `Output` (o `write` recebe o bloco
//! inteiro e a abertura real acontece no `start`, como no ALSA).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use coreaudio::audio_unit::audio_format::LinearPcmFlags;
use coreaudio::audio_unit::macos_helpers::{
    AliveListener, audio_unit_from_device_id, get_default_device_id,
};
use coreaudio::audio_unit::render_callback::{self, data};
use coreaudio::audio_unit::{AudioUnit, Element, SampleFormat, Scope, StreamFormat};
use objc2_audio_toolbox::kAudioUnitProperty_StreamFormat;
use rtrb::{Consumer as RingConsumer, Producer as RingProducer, RingBuffer};

use crate::output::{Output, OutputError, OutputFactory, PcmBuffer, PcmFormat, StreamParams};

/// Segundos de áudio no anel entre o motor e o callback.
const BUFFER_SECONDS: usize = 2;
/// Espera quando o anel está cheio (o `write` bloqueia até caber).
const FULL_WAIT: Duration = Duration::from_millis(2);
/// Teto da drenagem na pausa e na troca de formato.
const DRAIN_TIMEOUT: Duration = Duration::from_secs(2);
/// Teto sem consumir nada antes de declarar o dispositivo morto (o `write`
/// não pode travar o motor em silêncio).
const STALL_TIMEOUT: Duration = Duration::from_secs(5);
/// O dispositivo sumiu no meio da reprodução.
const DEVICE_REMOVED: &str = "dispositivo removido";

/// Largura da amostra do formato pedido.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    I16,
    I32,
}

fn kind_of(params: &StreamParams) -> Kind {
    if params.bits <= 16 {
        Kind::I16
    } else {
        Kind::I32
    }
}

/// Formato PCM que a AudioUnit aceita para a largura.
fn sample_format(kind: Kind) -> SampleFormat {
    match kind {
        Kind::I16 => SampleFormat::I16,
        Kind::I32 => SampleFormat::I32,
    }
}

fn output_error(context: &str, error: impl std::fmt::Debug) -> OutputError {
    OutputError::Failed(format!("{context}: {error:?}"))
}

/// O fluxo aberto: unidade, produtor do anel e vigia do dispositivo. Os
/// contadores moram na saída (sobrevivem à reabertura, sem zerar).
struct OpenStream {
    unit: AudioUnit,
    sink: Sink,
    alive: Box<AliveListener>,
    started: bool,
}

enum Sink {
    I16(RingProducer<i16>),
    I32(RingProducer<i32>),
}

/// Saída CoreAudio compartilhada: abre no `start`, fecha na `pausa`/`stop`;
/// `resume` reabre com os mesmos parâmetros, sem zerar `played_frames`.
pub struct CoreAudioOutput {
    open: Option<OpenStream>,
    /// Parâmetros do fluxo ativo (o `resume` reabre com eles).
    params: Option<StreamParams>,
    /// Frames consumidos pelo callback (relógio real, nunca zera).
    played: Arc<AtomicU64>,
    /// Frames aceitos pelo `write` (a drenagem espera os dois se igualarem).
    enqueued: u64,
    /// Canais do último formato (o relógio divide por eles).
    channels: u16,
}

impl CoreAudioOutput {
    fn new() -> Self {
        Self {
            open: None,
            params: None,
            played: Arc::new(AtomicU64::new(0)),
            enqueued: 0,
            channels: 2,
        }
    }

    /// Abre a unidade do dispositivo padrão com esses parâmetros. O
    /// contador de tocados mora na saída (sobrevive à reabertura).
    fn open_stream(
        played: &Arc<AtomicU64>,
        params: &StreamParams,
    ) -> Result<OpenStream, OutputError> {
        let device_id = get_default_device_id(false)
            .ok_or_else(|| OutputError::NoDevice("sem dispositivo padrão".to_string()))?;
        let kind = kind_of(params);
        let stream_format = StreamFormat {
            sample_rate: f64::from(params.sample_rate),
            sample_format: sample_format(kind),
            flags: LinearPcmFlags::IS_SIGNED_INTEGER | LinearPcmFlags::IS_PACKED,
            channels: u32::from(params.channels.max(1)),
        };
        let mut unit = audio_unit_from_device_id(device_id, false)
            .map_err(|error| output_error("audio unit", error))?;
        unit.set_property(
            kAudioUnitProperty_StreamFormat,
            Scope::Input,
            Element::Output,
            Some(&stream_format.to_asbd()),
        )
        .map_err(|error| output_error("stream format", error))?;
        let capacity =
            (params.sample_rate as usize * usize::from(params.channels.max(1)) * BUFFER_SECONDS)
                .max(1024);
        let sink = match kind {
            Kind::I16 => {
                let (producer, mut consumer) = RingBuffer::<i16>::new(capacity);
                let played = Arc::clone(played);
                unit.set_render_callback(
                    move |args: render_callback::Args<data::Interleaved<i16>>| {
                        let filled = fill(args.data.buffer, &mut consumer);
                        played.fetch_add(filled as u64, Ordering::Relaxed);
                        Ok(())
                    },
                )
                .map_err(|error| output_error("callback", error))?;
                Sink::I16(producer)
            }
            Kind::I32 => {
                let (producer, mut consumer) = RingBuffer::<i32>::new(capacity);
                let played = Arc::clone(played);
                unit.set_render_callback(
                    move |args: render_callback::Args<data::Interleaved<i32>>| {
                        let filled = fill(args.data.buffer, &mut consumer);
                        played.fetch_add(filled as u64, Ordering::Relaxed);
                        Ok(())
                    },
                )
                .map_err(|error| output_error("callback", error))?;
                Sink::I32(producer)
            }
        };
        let mut alive = Box::new(AliveListener::new(device_id));
        alive
            .register()
            .map_err(|error| output_error("listener de device", error))?;
        Ok(OpenStream {
            unit,
            sink,
            alive,
            started: false,
        })
    }

    /// Drena o que está no anel e solta o dispositivo (para o relógio).
    fn close_stream(&mut self) {
        if let Some(open) = self.open.as_mut() {
            let deadline = Instant::now() + DRAIN_TIMEOUT;
            while open.started
                && open.alive.is_alive()
                && self.played.load(Ordering::Relaxed) < self.enqueued
                && Instant::now() < deadline
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            let _ = open.unit.stop();
        }
        self.open = None;
    }

    /// Empurra amostras do bloco para o anel, esperando caber. Se o
    /// dispositivo morrer no meio (o callback para de consumir), devolve
    /// `NoDevice` em vez de travar o motor em silêncio.
    fn push(&mut self, bytes: &[u8], params: &StreamParams) -> Result<(), OutputError> {
        let frame_bytes = params.frame_size();
        let channels = usize::from(params.channels.max(1));
        let Some(open) = self.open.as_mut() else {
            return Err(OutputError::Failed("write sem fluxo ativo".to_string()));
        };
        let mut rest = bytes;
        let mut stalled_since: Option<Instant> = None;
        while !rest.is_empty() {
            if !open.alive.is_alive() {
                return Err(OutputError::NoDevice(DEVICE_REMOVED.to_string()));
            }
            let slots = match &open.sink {
                Sink::I16(producer) => producer.slots(),
                Sink::I32(producer) => producer.slots(),
            };
            let frames = (rest.len() / frame_bytes).min(slots / channels);
            if frames == 0 {
                if stalled_since.is_none() {
                    stalled_since = Some(Instant::now());
                }
                if stalled_since.is_some_and(|since| since.elapsed() > STALL_TIMEOUT) {
                    return Err(OutputError::NoDevice(
                        "dispositivo parou de consumir áudio".to_string(),
                    ));
                }
                std::thread::sleep(FULL_WAIT);
                continue;
            }
            let take = &rest[..frames * frame_bytes];
            let pushed = match (&mut open.sink, kind_of(params)) {
                (Sink::I16(producer), Kind::I16) => {
                    let mut count = 0;
                    for sample in take.as_chunks::<2>().0 {
                        if producer.push(i16::from_le_bytes(*sample)).is_err() {
                            break;
                        }
                        count += 1;
                    }
                    count
                }
                (Sink::I32(producer), Kind::I32) => {
                    let mut count = 0;
                    for sample in take.as_chunks::<4>().0 {
                        if producer.push(i32::from_le_bytes(*sample)).is_err() {
                            break;
                        }
                        count += 1;
                    }
                    count
                }
                _ => 0,
            };
            if pushed == 0 {
                std::thread::sleep(FULL_WAIT);
                continue;
            }
            stalled_since = None;
            self.enqueued += pushed as u64 / channels as u64;
            rest = &rest[pushed * frame_bytes / channels..];
        }
        Ok(())
    }
}

impl Output for CoreAudioOutput {
    fn start(&mut self, params: &StreamParams) -> Result<(), OutputError> {
        if params.sample_rate == 0 || params.channels == 0 {
            return Err(OutputError::Failed(format!(
                "parâmetros de fluxo inválidos: {} Hz, {} canais",
                params.sample_rate, params.channels
            )));
        }
        if params.format != PcmFormat::S16Le && params.format != PcmFormat::S32Le {
            return Err(OutputError::Unsupported(format!(
                "formato sem mapa CoreAudio: {:?}",
                params.format
            )));
        }
        // Um novo start troca o formato em execução: drena, fecha e reabre.
        self.close_stream();
        let played = Arc::clone(&self.played);
        let mut open = Self::open_stream(&played, params)?;
        open.unit
            .start()
            .map_err(|error| output_error("start", error))?;
        open.started = true;
        self.channels = params.channels;
        self.params = Some(*params);
        self.open = Some(open);
        Ok(())
    }

    fn write(&mut self, buf: &PcmBuffer) -> Result<(), OutputError> {
        let ativos = self
            .params
            .ok_or_else(|| OutputError::Failed("write antes de start".to_string()))?;
        if ativos != buf.params {
            return Err(OutputError::Failed(format!(
                "params do buffer divergem do fluxo: {:?} != {:?}",
                buf.params, ativos
            )));
        }
        let frame_bytes = ativos.frame_size();
        if frame_bytes == 0 || !buf.bytes.len().is_multiple_of(frame_bytes) {
            return Err(OutputError::Failed(format!(
                "tamanho do buffer ({}) não é múltiplo do frame ({})",
                buf.bytes.len(),
                frame_bytes
            )));
        }
        let alive = self
            .open
            .as_ref()
            .map(|open| open.alive.is_alive())
            .unwrap_or(false);
        if !alive {
            return Err(OutputError::NoDevice(DEVICE_REMOVED.to_string()));
        }
        self.push(&buf.bytes, &ativos)
    }

    fn pause(&mut self) -> Result<(), OutputError> {
        // Drena e libera o dispositivo; o relógio para e played_frames congela.
        self.close_stream();
        Ok(())
    }

    fn resume(&mut self) -> Result<(), OutputError> {
        if self.open.is_some() {
            return Ok(()); // já aberto: idempotente
        }
        let params = self
            .params
            .ok_or_else(|| OutputError::Failed("resume sem fluxo ativo".to_string()))?;
        // Reabre com os mesmos parâmetros, sem zerar played_frames.
        let played = Arc::clone(&self.played);
        let mut open = Self::open_stream(&played, &params)?;
        open.unit
            .start()
            .map_err(|error| output_error("resume", error))?;
        open.started = true;
        self.open = Some(open);
        Ok(())
    }

    fn stop(&mut self) -> Result<(), OutputError> {
        self.close_stream();
        self.params = None;
        Ok(())
    }

    fn played_frames(&self) -> u64 {
        self.played.load(Ordering::Relaxed) / u64::from(self.channels.max(1))
    }
}

/// Fábrica da saída CoreAudio compartilhada (dispositivo padrão do sistema).
pub struct CoreAudioFactory;

impl OutputFactory for CoreAudioFactory {
    fn open(&self) -> Result<Box<dyn Output>, OutputError> {
        // Abre sem tocar no hardware: o open de verdade é no `start`.
        Ok(Box::new(CoreAudioOutput::new()))
    }

    fn name(&self) -> &'static str {
        "coreaudio"
    }
}

/// Copia o que há no anel para o buffer do callback, zerando o resto.
fn fill<T: Copy + Default>(out: &mut [T], consumer: &mut RingConsumer<T>) -> usize {
    let wanted = consumer.slots().min(out.len());
    let mut filled = 0;
    if let Ok(chunk) = consumer.read_chunk(wanted) {
        let (first, second) = chunk.as_slices();
        out[..first.len()].copy_from_slice(first);
        out[first.len()..first.len() + second.len()].copy_from_slice(second);
        filled = first.len() + second.len();
        chunk.commit_all();
    }
    out[filled..].fill(T::default());
    filled
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::output::PcmFormat;

    fn params() -> StreamParams {
        StreamParams::new(44_100, 2, PcmFormat::S16Le)
    }

    fn hires() -> StreamParams {
        StreamParams {
            sample_rate: 96_000,
            channels: 2,
            format: PcmFormat::S32Le,
            bits: 32,
            valid_bits: 24,
        }
    }

    #[test]
    fn kind_follows_container_width() {
        assert_eq!(kind_of(&params()), Kind::I16);
        assert_eq!(kind_of(&hires()), Kind::I32);
    }

    #[test]
    fn write_before_start_fails() {
        let factory = CoreAudioFactory;
        assert_eq!(factory.name(), "coreaudio");
        let mut out = factory.open().expect("construir a saída");
        assert_eq!(out.played_frames(), 0);
        let silence = PcmBuffer {
            params: params(),
            bytes: vec![0; 1024 * params().frame_size()],
        };
        assert!(matches!(out.write(&silence), Err(OutputError::Failed(_))));
    }

    #[test]
    fn start_rejects_invalid_params() {
        let mut out = CoreAudioOutput::new();
        assert!(matches!(
            out.start(&StreamParams::new(0, 2, PcmFormat::S16Le)),
            Err(OutputError::Failed(_))
        ));
        assert!(matches!(
            out.start(&StreamParams::new(44_100, 0, PcmFormat::S16Le)),
            Err(OutputError::Failed(_))
        ));
    }

    #[test]
    #[ignore = "requer dispositivo de áudio real; roda ao vivo com --ignored"]
    fn coreaudio_plays_silence_live() {
        let factory = CoreAudioFactory;
        let mut out = factory.open().expect("construir a saída");
        let params = params();
        out.start(&params).expect("start 44100/2/S16Le");
        let silence = PcmBuffer {
            params,
            bytes: vec![0; 4096 * params.frame_size()],
        };
        for _ in 0..11 {
            out.write(&silence).expect("write de silêncio");
        }
        out.pause().expect("pause");
        let frozen = out.played_frames();
        out.resume().expect("resume");
        out.stop().expect("stop");
        assert!(frozen > 0, "o callback consumiu frames: {frozen}");
    }
}
