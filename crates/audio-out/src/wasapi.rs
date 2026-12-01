use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use wasapi::{
    AudioClient, AudioRenderClient, DeviceEnumerator, Direction, Handle, SampleType, StreamMode,
    WasapiError, WaveFormat, initialize_mta,
};

use crate::output::{Output, OutputError, OutputFactory, PcmBuffer, PcmFormat, StreamParams};

const DEVICE_INVALIDATED: u32 = 0x8889_0004;
const UNSUPPORTED_FORMAT: u32 = 0x8889_0008;
const DEVICE_IN_USE: u32 = 0x8889_000A;
const EXCLUSIVE_NOT_ALLOWED: u32 = 0x8889_000E;
const ELEMENT_NOT_FOUND: u32 = 0x8007_0490;
const EVENT_WAIT_MS: u32 = 50;
const DRAIN_TIMEOUT: Duration = Duration::from_secs(2);
/// Teto sem aceitar nada antes de declarar o dispositivo morto (o `write`
/// não pode girar em silêncio).
const STALL_TIMEOUT: Duration = Duration::from_secs(5);

fn output_error(context: &str, error: WasapiError) -> OutputError {
    let message = format!("{context}: {error}");
    match &error {
        WasapiError::Windows(inner) => match inner.code().0 as u32 {
            DEVICE_INVALIDATED => OutputError::NoDevice(message),
            DEVICE_IN_USE | EXCLUSIVE_NOT_ALLOWED => OutputError::InUse(message),
            UNSUPPORTED_FORMAT => OutputError::Unsupported(message),
            ELEMENT_NOT_FOUND => OutputError::NoDevice(message),
            _ => OutputError::Failed(message),
        },
        WasapiError::DeviceNotFound(_) => OutputError::NoDevice(message),
        WasapiError::UnsupportedFormat => OutputError::Unsupported(message),
        _ => OutputError::Failed(message),
    }
}

pub struct WasapiOutput {
    client: Option<AudioClient>,
    render: Option<AudioRenderClient>,
    event: Option<Handle>,
    params: Option<StreamParams>,
    blockalign: usize,
    submitted: u64,
    /// Maior `played_frames` já devolvido: o relógio nunca anda para trás.
    rendered: AtomicU64,
    started: bool,
}

// SAFETY: o COM é inicializado em MTA (`initialize_mta`), que não tem
// afinidade de thread; o motor chama todos os métodos a partir de uma
// thread só, e os métodos `&mut` são exclusivos por borrowck. O `Send`
// serve só para entregar a saída à thread do motor.
unsafe impl Send for WasapiOutput {}

impl WasapiOutput {
    fn new() -> Self {
        Self {
            client: None,
            render: None,
            event: None,
            params: None,
            blockalign: 0,
            submitted: 0,
            rendered: AtomicU64::new(0),
            started: false,
        }
    }

    fn open_stream(&mut self, params: &StreamParams) -> Result<(), OutputError> {
        initialize_mta()
            .ok()
            .map_err(|error| OutputError::Failed(format!("COM: {error:?}")))?;
        let enumerator =
            DeviceEnumerator::new().map_err(|error| output_error("enumerador", error))?;
        let device = enumerator
            .get_default_device(&Direction::Render)
            .map_err(|error| output_error("dispositivo", error))?;
        let mut client = device
            .get_iaudioclient()
            .map_err(|error| output_error("cliente", error))?;
        let (default_period, _) = client
            .get_device_period()
            .map_err(|error| output_error("período", error))?;
        let wave = WaveFormat::new(
            params.bits as usize,
            params.valid_bits as usize,
            &SampleType::Int,
            params.sample_rate as usize,
            params.channels as usize,
            None,
        );
        client
            .initialize_client(
                &wave,
                &Direction::Render,
                &StreamMode::EventsShared {
                    autoconvert: true,
                    buffer_duration_hns: default_period,
                },
            )
            .map_err(|error| output_error("compartilhado", error))?;
        let event = client
            .set_get_eventhandle()
            .map_err(|error| output_error("evento", error))?;
        let render = client
            .get_audiorenderclient()
            .map_err(|error| output_error("render", error))?;
        let blockalign = wave.get_blockalign() as usize;
        if blockalign == 0 || blockalign != params.frame_size() {
            return Err(OutputError::Unsupported(
                "container negociado diverge do fluxo".to_string(),
            ));
        }
        self.client = Some(client);
        self.render = Some(render);
        self.event = Some(event);
        self.blockalign = blockalign;
        Ok(())
    }

    fn reopen_shared_default(&mut self) -> Result<(), OutputError> {
        let params = self
            .params
            .ok_or_else(|| OutputError::Failed("reabertura sem fluxo ativo".to_string()))?;
        self.client = None;
        self.render = None;
        self.event = None;
        self.started = false;
        self.open_stream(&params)
    }

    fn close(&mut self) -> Result<(), OutputError> {
        if self.client.is_some() && self.started {
            self.drain_measured();
        }
        let stopped = match self.client.take() {
            Some(client) if self.started => client
                .stop_stream()
                .map_err(|error| output_error("pausa", error)),
            _ => Ok(()),
        };
        self.render = None;
        self.event = None;
        self.started = false;
        stopped
    }

    fn wait(&self) -> Result<(), OutputError> {
        let event = self
            .event
            .as_ref()
            .ok_or_else(|| OutputError::Failed("sem evento de áudio".to_string()))?;
        match event.wait_for_event(EVENT_WAIT_MS) {
            Ok(()) | Err(WasapiError::EventTimeout) => Ok(()),
            Err(error) => Err(output_error("evento", error)),
        }
    }

    fn padding(&self) -> u64 {
        self.client
            .as_ref()
            .and_then(|client| client.get_current_padding().ok())
            .map(u64::from)
            .unwrap_or(0)
    }

    fn drain_measured(&self) {
        let deadline = Instant::now() + DRAIN_TIMEOUT;
        while Instant::now() < deadline && self.padding() > 0 {
            if self.wait().is_err() {
                return;
            }
        }
    }

    fn available_frames(&self, pcm: &[u8]) -> Result<usize, OutputError> {
        let available = self
            .client
            .as_ref()
            .ok_or_else(|| OutputError::Failed("cliente liberado".to_string()))?
            .get_available_space_in_frames()
            .map_err(|error| output_error("espaço", error))? as usize;
        Ok(available.min(pcm.len() / self.blockalign))
    }

    fn write_available(&mut self, pcm: &[u8]) -> Result<usize, OutputError> {
        let mut frames = self.available_frames(pcm)?;
        if frames == 0 {
            self.wait()?;
            frames = self.available_frames(pcm)?;
            if frames == 0 {
                return Ok(0);
            }
        }
        let bytes = frames * self.blockalign;
        self.render
            .as_ref()
            .ok_or_else(|| OutputError::Failed("render liberado".to_string()))?
            .write_to_device(frames, &pcm[..bytes], None)
            .map_err(|error| output_error("write", error))?;
        self.submitted += frames as u64;
        if !self.started {
            self.client
                .as_ref()
                .ok_or_else(|| OutputError::Failed("cliente liberado".to_string()))?
                .start_stream()
                .map_err(|error| output_error("start", error))?;
            self.started = true;
        }
        Ok(frames)
    }
}

impl Output for WasapiOutput {
    fn start(&mut self, params: &StreamParams) -> Result<(), OutputError> {
        if params.sample_rate == 0 || params.channels == 0 {
            return Err(OutputError::Failed(format!(
                "parâmetros de fluxo inválidos: {} Hz, {} canais",
                params.sample_rate, params.channels
            )));
        }
        match params.format {
            PcmFormat::S16Le | PcmFormat::S32Le => {}
        }
        self.close()?;
        self.open_stream(params)?;
        self.params = Some(*params);
        self.started = false;
        Ok(())
    }

    fn write(&mut self, buf: &PcmBuffer) -> Result<(), OutputError> {
        let active = self
            .params
            .ok_or_else(|| OutputError::Failed("write antes de start".to_string()))?;
        if active != buf.params {
            return Err(OutputError::Failed(
                "params do buffer divergem do fluxo".to_string(),
            ));
        }
        if self.client.is_none() {
            return Err(OutputError::Failed(
                "write sem dispositivo (pausado ou parado)".to_string(),
            ));
        }
        let frame_size = active.frame_size();
        if !buf.bytes.len().is_multiple_of(frame_size) {
            return Err(OutputError::Failed(format!(
                "tamanho do buffer ({}) não é múltiplo do frame ({frame_size})",
                buf.bytes.len(),
            )));
        }
        let mut offset = 0;
        let mut reopened = false;
        let mut stalled_since: Option<Instant> = None;
        while offset < buf.bytes.len() {
            match self.write_available(&buf.bytes[offset..]) {
                Ok(0) => {
                    if stalled_since.is_none() {
                        stalled_since = Some(Instant::now());
                    }
                    if stalled_since.is_some_and(|since| since.elapsed() > STALL_TIMEOUT) {
                        return Err(OutputError::NoDevice(
                            "dispositivo parou de consumir áudio".to_string(),
                        ));
                    }
                }
                Ok(frames) => {
                    stalled_since = None;
                    offset += frames * self.blockalign;
                }
                Err(OutputError::NoDevice(_)) if !reopened => {
                    reopened = true;
                    self.reopen_shared_default()?;
                }
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    fn pause(&mut self) -> Result<(), OutputError> {
        self.close()
    }

    fn resume(&mut self) -> Result<(), OutputError> {
        if self.client.is_some() {
            return Ok(());
        }
        let params = self
            .params
            .ok_or_else(|| OutputError::Failed("resume sem fluxo ativo".to_string()))?;
        self.open_stream(&params)
    }

    fn stop(&mut self) -> Result<(), OutputError> {
        self.close()?;
        self.params = None;
        Ok(())
    }

    fn played_frames(&self) -> u64 {
        let now = self.submitted.saturating_sub(self.padding());
        self.rendered.fetch_max(now, Ordering::Relaxed).max(now)
    }
}

pub struct WasapiFactory;

impl OutputFactory for WasapiFactory {
    fn open(&self) -> Result<Box<dyn Output>, OutputError> {
        Ok(Box::new(WasapiOutput::new()))
    }

    fn name(&self) -> &'static str {
        "wasapi"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params() -> StreamParams {
        StreamParams::new(44_100, 2, PcmFormat::S16Le)
    }

    fn block() -> PcmBuffer {
        PcmBuffer {
            params: params(),
            bytes: vec![0; 4096],
        }
    }

    #[test]
    fn factory_name_is_wasapi() {
        assert_eq!(WasapiFactory.name(), "wasapi");
    }

    #[test]
    fn factory_open_needs_no_hardware() {
        let out = WasapiFactory.open().expect("open sem hardware");
        assert_eq!(out.played_frames(), 0);
    }

    #[test]
    fn write_before_start_fails() {
        let mut out = WasapiFactory.open().expect("open sem hardware");
        let result = out.write(&block());
        assert!(
            matches!(result, Err(OutputError::Failed(_))),
            "write sem start: {result:?}"
        );
    }

    #[test]
    fn zero_rate_start_fails() {
        let mut out = WasapiFactory.open().expect("open sem hardware");
        let bad = StreamParams {
            sample_rate: 0,
            ..params()
        };
        let result = out.start(&bad);
        assert!(
            matches!(result, Err(OutputError::Failed(_))),
            "taxa zero: {result:?}"
        );
    }

    #[test]
    fn zero_channels_start_fails() {
        let mut out = WasapiFactory.open().expect("open sem hardware");
        let bad = StreamParams {
            channels: 0,
            ..params()
        };
        let result = out.start(&bad);
        assert!(
            matches!(result, Err(OutputError::Failed(_))),
            "canais zero: {result:?}"
        );
    }

    #[test]
    fn divergent_params_write_fails() {
        let mut out = WasapiFactory.open().expect("open sem hardware");
        let active = params();
        if out.start(&active).is_err() {
            return;
        }
        let other = StreamParams::new(48_000, 2, PcmFormat::S16Le);
        let buf = PcmBuffer {
            params: other,
            bytes: vec![0; 4096],
        };
        let result = out.write(&buf);
        assert!(
            matches!(result, Err(OutputError::Failed(_))),
            "params divergentes: {result:?}"
        );
        let _ = out.stop();
    }

    #[test]
    fn pause_without_stream_is_ok() {
        let mut out = WasapiFactory.open().expect("open sem hardware");
        out.pause().expect("pause sem stream");
        assert_eq!(out.played_frames(), 0);
    }

    #[test]
    fn resume_without_params_fails() {
        let mut out = WasapiFactory.open().expect("open sem hardware");
        let result = out.resume();
        assert!(
            matches!(result, Err(OutputError::Failed(_))),
            "resume sem params: {result:?}"
        );
    }

    #[test]
    fn device_errors_map_to_no_device() {
        let mapped = output_error("sonda", WasapiError::DeviceNotFound("x".to_string()));
        assert!(
            matches!(mapped, OutputError::NoDevice(_)),
            "DeviceNotFound: {mapped:?}"
        );
    }

    #[test]
    fn format_errors_map_to_unsupported() {
        let mapped = output_error("sonda", WasapiError::UnsupportedFormat);
        assert!(
            matches!(mapped, OutputError::Unsupported(_)),
            "UnsupportedFormat: {mapped:?}"
        );
    }

    #[test]
    fn other_errors_map_to_failed() {
        let mapped = output_error("sonda", WasapiError::EventTimeout);
        assert!(
            matches!(mapped, OutputError::Failed(_)),
            "EventTimeout: {mapped:?}"
        );
    }

    #[test]
    fn output_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<WasapiOutput>();
        assert_send::<WasapiFactory>();
        assert_send::<Box<dyn Output>>();
    }
}
