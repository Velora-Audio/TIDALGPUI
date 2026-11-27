//! Backend ALSA no Linux, modo compartilhado (dispositivo `default`).
//!
//! Portado da saída ALSA do Talune (mesmo autor): `snd_pcm_writei` em loop,
//! recuperação de underrun (EPIPE/-ESTRPIPE) via `prepare` + reescrita,
//! `pause` = drain + close, `resume` = reabre com os mesmos parâmetros e
//! `stop` = drain + close. O modo exclusivo `hw:N` é fase futura (F5) e
//! não existe aqui.
//!
//! O dispositivo `default` passa pelo plug do ALSA — em geral o PipeWire em
//! distros modernas —, que converte taxas e formatos; por isso nesta fase
//! não há resampler (ruling do F2).
//!
//! `played_frames` é um contador próprio em software (frames aceitos por
//! `snd_pcm_writei`), com erro de até um período — não consulta o relógio
//! do dispositivo.

use std::ffi::CString;

use alsa::pcm::{Access, Format, HwParams, PCM};
use alsa::{Direction, ValueOr};

use crate::output::{Output, OutputError, OutputFactory, PcmBuffer, PcmFormat, StreamParams};

/// Período de hardware pedido ao dispositivo (frames).
const PERIOD_FRAMES: alsa::pcm::Frames = 1024;
/// Buffer de hardware pedido ao dispositivo (frames).
const BUFFER_FRAMES: alsa::pcm::Frames = 4096;

/// Dispositivo padrão do ALSA (plug → em geral PipeWire).
pub const DEFAULT_DEVICE: &str = "default";

/// Mapa de [`PcmFormat`] para o formato ALSA (modo compartilhado: S16/S32 LE).
fn alsa_format(format: PcmFormat) -> Option<Format> {
    match format {
        PcmFormat::S16Le => Some(Format::s16()),
        PcmFormat::S32Le => Some(Format::s32()),
    }
}

/// Traduz um erro do ALSA para [`OutputError`], sem carregar bytes de PCM.
fn output_error(context: &str, error: alsa::Error) -> OutputError {
    let message = format!("{context}: {error}");
    match error.errno() {
        libc::EBUSY => OutputError::Unavailable(message),
        libc::ENOENT | libc::ENODEV | libc::ENXIO => OutputError::Unavailable(message),
        _ => OutputError::Failed(message),
    }
}

/// Aplica hw/sw params de modo compartilhado no PCM aberto (bloqueante).
fn configure(pcm: &PCM, params: StreamParams) -> Result<(), OutputError> {
    let format = alsa_format(params.format)
        .ok_or_else(|| OutputError::Failed("formato PCM sem mapa ALSA".to_string()))?;
    let hwp = HwParams::any(pcm).map_err(|error| output_error("hw_params", error))?;
    hwp.set_access(Access::RWInterleaved)
        .map_err(|error| output_error("access", error))?;
    hwp.set_format(format)
        .map_err(|error| output_error("format", error))?;
    hwp.set_rate(params.sample_rate, ValueOr::Nearest)
        .map_err(|error| output_error("rate", error))?;
    hwp.set_channels(u32::from(params.channels))
        .map_err(|error| output_error("channels", error))?;
    hwp.set_period_size_near(PERIOD_FRAMES, ValueOr::Nearest)
        .map_err(|error| output_error("period", error))?;
    hwp.set_buffer_size_near(BUFFER_FRAMES)
        .map_err(|error| output_error("buffer", error))?;
    pcm.hw_params(&hwp)
        .map_err(|error| output_error("hw_params apply", error))?;

    let swp = pcm
        .sw_params_current()
        .map_err(|error| output_error("sw_params", error))?;
    let buffer = hwp
        .get_buffer_size()
        .map_err(|error| output_error("buffer size", error))?;
    swp.set_start_threshold(buffer)
        .map_err(|error| output_error("start threshold", error))?;
    swp.set_avail_min(PERIOD_FRAMES / 2)
        .map_err(|error| output_error("avail min", error))?;
    pcm.sw_params(&swp)
        .map_err(|error| output_error("sw_params apply", error))?;
    Ok(())
}

/// Saída ALSA em modo compartilhado: abre o dispositivo no `start` e fecha no
/// `pause`/`stop`; `resume` reabre com os mesmos parâmetros.
pub struct AlsaOutput {
    device: String,
    pcm: Option<PCM>,
    params: Option<StreamParams>,
    /// Frames aceitos por `write` (contador em software; nunca zera).
    played: u64,
}

impl AlsaOutput {
    /// Abre o dispositivo (ainda sem fluxo configurado).
    fn new(device: &str) -> Self {
        Self {
            device: device.to_string(),
            pcm: None,
            params: None,
            played: 0,
        }
    }

    /// Abre e configura o PCM com esses parâmetros.
    fn open_pcm(&mut self, params: &StreamParams) -> Result<(), OutputError> {
        let name = CString::new(self.device.clone())
            .map_err(|_| OutputError::Unavailable("nome de PCM inválido".to_string()))?;
        let pcm = PCM::open(&name, Direction::Playback, false)
            .map_err(|error| output_error("open", error))?;
        configure(&pcm, *params)?;
        self.pcm = Some(pcm);
        Ok(())
    }

    /// Drena o que está no buffer e fecha o dispositivo (libera o `default`).
    fn close_pcm(&mut self) -> Result<(), OutputError> {
        if let Some(pcm) = self.pcm.take() {
            // Drena; um underrun no drain (EPIPE) não é erro — não há o que tocar.
            if let Err(error) = pcm.drain()
                && error.errno() != libc::EPIPE
                && error.errno() != libc::ESTRPIPE
            {
                return Err(output_error("drain", error));
            }
            drop(pcm); // snd_pcm_close: libera o dispositivo
        }
        Ok(())
    }
}

impl Output for AlsaOutput {
    fn start(&mut self, params: &StreamParams) -> Result<(), OutputError> {
        if params.sample_rate == 0 || params.channels == 0 {
            return Err(OutputError::Failed(format!(
                "parâmetros de fluxo inválidos: {} Hz, {} canais",
                params.sample_rate, params.channels
            )));
        }
        // Um novo start troca o formato em execução: fecha e reabre.
        self.close_pcm()?;
        self.open_pcm(params)?;
        self.params = Some(*params);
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
        let pcm = self.pcm.as_mut().ok_or_else(|| {
            OutputError::Failed("write sem dispositivo (pausado ou parado)".to_string())
        })?;
        let frame_size = ativos.frame_size();
        if !buf.bytes.len().is_multiple_of(frame_size) {
            return Err(OutputError::Failed(format!(
                "tamanho do buffer ({}) não é múltiplo do frame ({})",
                buf.bytes.len(),
                frame_size
            )));
        }
        // snd_pcm_writei em loop sobre o restante do bloco; underrun (EPIPE)
        // → prepare + reescreve o mesmo trecho (recuperação do Talune).
        let mut offset = 0;
        while offset < buf.bytes.len() {
            match pcm.io_bytes().writei(&buf.bytes[offset..]) {
                Ok(0) => return Err(OutputError::Failed("writei devolveu 0 frames".to_string())),
                Ok(frames) => {
                    offset += frames * frame_size;
                    self.played += frames as u64;
                }
                Err(error) if error.errno() == libc::EPIPE || error.errno() == libc::ESTRPIPE => {
                    pcm.prepare()
                        .map_err(|error| output_error("prepare (underrun)", error))?;
                }
                Err(error) => return Err(output_error("write", error)),
            }
        }
        Ok(())
    }

    fn pause(&mut self) -> Result<(), OutputError> {
        // Drena e libera o dispositivo; o relógio para e played_frames congela.
        self.close_pcm()
    }

    fn resume(&mut self) -> Result<(), OutputError> {
        if self.pcm.is_some() {
            return Ok(()); // já aberto: idempotente
        }
        let params = self
            .params
            .ok_or_else(|| OutputError::Failed("resume sem fluxo ativo".to_string()))?;
        // Reabre com os mesmos parâmetros, sem zerar played_frames.
        self.open_pcm(&params)
    }

    fn stop(&mut self) -> Result<(), OutputError> {
        self.close_pcm()?;
        self.params = None;
        Ok(())
    }

    fn played_frames(&self) -> u64 {
        self.played
    }
}

/// Fábrica da saída ALSA no modo compartilhado.
///
/// O padrão é o dispositivo `"default"` (plug ALSA → em geral PipeWire).
pub struct AlsaFactory {
    /// Nome do dispositivo ALSA (ex.: `"default"`).
    pub device: String,
}

impl Default for AlsaFactory {
    fn default() -> Self {
        Self {
            device: DEFAULT_DEVICE.to_string(),
        }
    }
}

impl OutputFactory for AlsaFactory {
    fn open(&self) -> Result<Box<dyn Output>, OutputError> {
        Ok(Box::new(AlsaOutput::new(&self.device)))
    }

    fn name(&self) -> &'static str {
        "alsa"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_mapping_is_closed() {
        assert_eq!(alsa_format(PcmFormat::S16Le), Some(Format::s16()));
        assert_eq!(alsa_format(PcmFormat::S32Le), Some(Format::s32()));
    }

    #[test]
    fn default_factory_uses_default_device() {
        let factory = AlsaFactory::default();
        assert_eq!(factory.device, "default");
        assert_eq!(factory.name(), "alsa");
    }

    #[test]
    fn alsa_output_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<AlsaOutput>();
        assert_send::<Box<dyn Output>>();
    }

    #[test]
    #[ignore = "requer dispositivo de áudio real; roda ao vivo com --ignored"]
    fn alsa_plays_silence_live() {
        let factory = AlsaFactory::default();
        let mut out = factory.open().expect("abrir o dispositivo default");
        let params = StreamParams {
            sample_rate: 44_100,
            channels: 2,
            format: PcmFormat::S16Le,
        };
        out.start(&params).expect("start 44100/2/S16Le");
        let frames_per_chunk = 1024;
        let total_frames: usize = 44_100 / 2; // 0,5 s
        let chunks = total_frames.div_ceil(frames_per_chunk);
        let silence = PcmBuffer {
            params,
            bytes: vec![0; frames_per_chunk * params.frame_size()],
        };
        for _ in 0..chunks {
            out.write(&silence).expect("write de silêncio");
        }
        out.stop().expect("stop");
        assert_eq!(out.played_frames(), (chunks * frames_per_chunk) as u64);
    }
}
