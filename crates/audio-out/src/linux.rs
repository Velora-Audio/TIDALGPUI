//! Backend ALSA no Linux: compartilhado (`default`) e exclusivo (`hw:`).
//!
//! O compartilhado passa pelo plug do ALSA — em geral o PipeWire em distros
//! modernas —, que converte taxas e formatos; por isso nesta fase não há
//! resampler (ruling do F2). O exclusivo abre a placa direto, com reserva de
//! dispositivo (ver [`crate::exclusive`]).
//!
//! `played_frames` é um contador próprio em software (frames aceitos por
//! `snd_pcm_writei`), com erro de até um período — não consulta o relógio
//! do dispositivo.

use std::ffi::CString;

use alsa::pcm::{Access, Format, HwParams, PCM};
use alsa::{Direction, ValueOr};

use crate::exclusive::alsa_hw::{AlsaBackend, ExclusiveAlsaOutput};
use crate::output::{
    Output, OutputError, OutputFactory, OutputOptions, PcmBuffer, PcmFormat, StreamParams,
};

/// Períodos em que o buffer pedido ao dispositivo se divide.
const PERIODS: u32 = 4;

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

/// Aplica hw/sw params de modo compartilhado no PCM aberto (bloqueante), com
/// um buffer de `buffer_ms`.
fn configure(pcm: &PCM, params: StreamParams, buffer_ms: u32) -> Result<(), OutputError> {
    let buffer_us = buffer_ms.saturating_mul(1000);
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
    hwp.set_buffer_time_near(buffer_us, ValueOr::Nearest)
        .map_err(|error| output_error("buffer", error))?;
    hwp.set_period_time_near(buffer_us / PERIODS, ValueOr::Nearest)
        .map_err(|error| output_error("period", error))?;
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
    let period = hwp
        .get_period_size()
        .map_err(|error| output_error("period size", error))?;
    swp.set_avail_min(period / 2)
        .map_err(|error| output_error("avail min", error))?;
    pcm.sw_params(&swp)
        .map_err(|error| output_error("sw_params apply", error))?;
    Ok(())
}

/// Saída ALSA em modo compartilhado: abre o dispositivo no `start` e fecha no
/// `pause`/`stop`; `resume` reabre com os mesmos parâmetros.
pub struct AlsaOutput {
    device: String,
    /// Buffer pedido ao dispositivo, em ms.
    buffer_ms: u32,
    pcm: Option<PCM>,
    params: Option<StreamParams>,
    /// Frames aceitos por `write` (contador em software; nunca zera).
    played: u64,
}

impl AlsaOutput {
    /// Abre o dispositivo (ainda sem fluxo configurado).
    fn new(device: &str, buffer_ms: u32) -> Self {
        Self {
            device: device.to_string(),
            buffer_ms,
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
        configure(&pcm, *params, self.buffer_ms)?;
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

/// Fábrica da saída ALSA: compartilhada ou exclusiva por dispositivo.
///
/// O padrão é o dispositivo `"default"` (plug ALSA → em geral PipeWire); um
/// [`DeviceChoice::Hw`] abre o `hw:` exclusivo, com reserva de dispositivo.
/// A Task 6 fia o seletor nisto; o caminho padrão continua exatamente o de
/// hoje.
pub struct AlsaFactory {
    /// Qual dispositivo abrir.
    pub device: DeviceChoice,
    /// Buffer e política de pausa das saídas que abrir.
    pub options: OutputOptions,
}

/// Qual dispositivo ALSA abrir.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum DeviceChoice {
    /// O `default` compartilhado (plug ALSA → em geral PipeWire).
    #[default]
    Default,
    /// Um `hw:` exclusivo pelo nome da configuração (`hw:0,0`,
    /// `hw:CARD=PCH,DEV=0` ou o nome humano listado por [`devices`]).
    Hw(String),
}

/// Um dispositivo de saída: o compartilhado ou um `hw:` exclusivo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDevice {
    /// O id para a configuração (`"default"` ou `"hw:0,0"`).
    pub id: String,
    /// O nome humano (`"Padrão do sistema"`, `"HDA Intel PCH, ALC1220 Analog"`).
    pub name: String,
    /// Se abre exclusivo (com reserva de dispositivo).
    pub exclusive: bool,
}

/// Enumera o compartilhado primeiro e cada `hw:` de reprodução depois
/// (placa por placa, na ordem do ALSA). Sem placa, só o compartilhado.
pub fn devices() -> Vec<AudioDevice> {
    let mut out = vec![AudioDevice {
        id: DEFAULT_DEVICE.to_string(),
        name: "Padrão do sistema (compartilhado)".to_string(),
        exclusive: false,
    }];
    for card in alsa::card::Iter::new().filter_map(Result::ok) {
        let index = card.get_index();
        let card_name = alsa::Card::new(index)
            .get_name()
            .unwrap_or_else(|_| format!("Placa de som {index}"));
        let Ok(control) = alsa::Ctl::new(&format!("hw:{index}"), false) else {
            continue;
        };
        for device in alsa::ctl::DeviceIter::new(&control) {
            let Ok(device) = u32::try_from(device) else {
                continue;
            };
            let Ok(info) = control.pcm_info(device, 0, Direction::Playback) else {
                continue;
            };
            let device_name = info
                .get_name()
                .ok()
                .map(str::to_string)
                .filter(|name| !name.is_empty());
            out.push(AudioDevice {
                id: format!("hw:{index},{device}"),
                name: match device_name {
                    Some(device_name) => format!("{card_name}, {device_name}"),
                    None => card_name.clone(),
                },
                exclusive: true,
            });
        }
    }
    out
}

impl Default for AlsaFactory {
    fn default() -> Self {
        Self {
            device: DeviceChoice::Default,
            options: OutputOptions::default(),
        }
    }
}

impl OutputFactory for AlsaFactory {
    fn open(&self) -> Result<Box<dyn Output>, OutputError> {
        match &self.device {
            DeviceChoice::Default => Ok(Box::new(AlsaOutput::new(
                DEFAULT_DEVICE,
                self.options.buffer_ms,
            ))),
            DeviceChoice::Hw(name) => Ok(Box::new(ExclusiveAlsaOutput::with_options(
                Some(name.clone()),
                self.options,
                AlsaBackend,
            ))),
        }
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
        assert_eq!(factory.device, DeviceChoice::Default);
        assert_eq!(factory.name(), "alsa");
    }

    #[test]
    fn hw_choice_opens_the_exclusive_output() {
        let factory = AlsaFactory {
            device: DeviceChoice::Hw("hw:0,0".to_string()),
            options: OutputOptions::default(),
        };
        // Abre sem tocar no hardware: o open de verdade é no `start`.
        let out = factory.open().expect("construir a saída exclusiva");
        assert_eq!(out.played_frames(), 0);
    }

    #[test]
    fn devices_lists_default_first() {
        let listed = devices();
        assert!(!listed.is_empty());
        assert_eq!(listed[0].id, DEFAULT_DEVICE);
        assert!(!listed[0].exclusive);
        for device in &listed[1..] {
            assert!(device.id.starts_with("hw:"), "id de hw: {device:?}");
            assert!(device.exclusive);
            assert!(!device.name.is_empty());
        }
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
        for buffer_ms in [20, 100, 500] {
            play_silence_live(buffer_ms);
        }
    }

    fn play_silence_live(buffer_ms: u32) {
        let factory = AlsaFactory {
            options: OutputOptions {
                buffer_ms,
                ..OutputOptions::default()
            },
            ..AlsaFactory::default()
        };
        let mut out = factory.open().expect("abrir o dispositivo default");
        let params = StreamParams {
            sample_rate: 44_100,
            channels: 2,
            format: PcmFormat::S16Le,
            bits: 16,
            valid_bits: 16,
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
        out.pause().expect("pause");
        out.resume().expect("resume");
        out.stop().expect("stop");
        assert_eq!(out.played_frames(), (chunks * frames_per_chunk) as u64);
    }
}
