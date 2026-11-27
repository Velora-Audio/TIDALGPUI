//! Fake de saída de áudio para testes: gruda tudo que recebe, sem hardware.
//!
//! Padrão de observação escolhido: [`FakeOutput::shared`] devolve o par
//! `(Box<dyn Output>, FakeStats)` — o dono do fluxo (o motor, em outra thread)
//! fica com o box e o teste observa pelo [`FakeStats`], um handle clonável
//! (`Arc` + `Mutex`) que tira fotos do estado interno.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use crate::output::{Output, OutputError, OutputFactory, PcmBuffer, StreamParams};

/// Um `write` aceito: quantos frames e quando.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WriteRecord {
    /// Frames de áudio do bloco.
    pub frames: usize,
    /// Momento em que o bloco foi aceito.
    pub at: Instant,
}

/// Fase do fluxo falso.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Phase {
    /// Sem fluxo (nunca iniciado, ou após `stop`).
    #[default]
    Stopped,
    /// Recebendo writes.
    Playing,
    /// Pausado: writes são recusados.
    Paused,
}

/// Estado interno compartilhado entre o [`FakeOutput`] e o [`FakeStats`].
#[derive(Debug, Default)]
struct State {
    phase: Phase,
    /// Parâmetros do último `start` (continua após `stop`, para diagnosticar).
    params: Option<StreamParams>,
    starts: Vec<StreamParams>,
    writes: Vec<WriteRecord>,
    pauses: u32,
    resumes: u32,
    stops: u32,
    frames: u64,
}

/// Saída falsa: aceita o fluxo, conta frames e registra cada chamada.
///
/// Semântica:
/// - `start` registra os parâmetros e volta à fase de reprodução (valida
///   `sample_rate` e `channels` não nulos);
/// - `write` exige fluxo em reprodução e parâmetros iguais aos do último
///   `start`; durante pausa e após `stop` devolve `Err(OutputError::Failed)`;
/// - `pause`/`resume` contam apenas transições efetivas (repetir é
///   idempotente e não conta de novo);
/// - `stop` sempre funciona (fechar o que já está fechado é ok) e conta só
///   quando havia fluxo;
/// - `played_frames` nunca zera: é a soma de todos os frames aceitos.
#[derive(Debug)]
pub struct FakeOutput {
    state: Arc<Mutex<State>>,
}

impl FakeOutput {
    /// Cria o par de teste: o fluxo para o dono e o [`FakeStats`] para observação.
    pub fn shared() -> (Box<dyn Output>, FakeStats) {
        let state = Arc::new(Mutex::new(State::default()));
        let output: Box<dyn Output> = Box::new(FakeOutput {
            state: Arc::clone(&state),
        });
        (output, FakeStats { state })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("mutex do FakeOutput envenenado")
    }
}

impl Output for FakeOutput {
    fn start(&mut self, params: &StreamParams) -> Result<(), OutputError> {
        if params.sample_rate == 0 || params.channels == 0 {
            return Err(OutputError::Failed(format!(
                "parâmetros de fluxo inválidos: {} Hz, {} canais",
                params.sample_rate, params.channels
            )));
        }
        let mut state = self.lock();
        state.phase = Phase::Playing;
        state.params = Some(*params);
        state.starts.push(*params);
        Ok(())
    }

    fn write(&mut self, buf: &PcmBuffer) -> Result<(), OutputError> {
        let mut state = self.lock();
        let ativos = state
            .params
            .ok_or_else(|| OutputError::Failed("write antes de start".to_string()))?;
        if ativos != buf.params {
            return Err(OutputError::Failed(format!(
                "params do buffer divergem do fluxo: {:?} != {:?}",
                buf.params, ativos
            )));
        }
        match state.phase {
            Phase::Paused => return Err(OutputError::Failed("write durante pausa".to_string())),
            Phase::Stopped => return Err(OutputError::Failed("write após stop".to_string())),
            Phase::Playing => {}
        }
        let frame_size = buf.params.frame_size();
        if !buf.bytes.len().is_multiple_of(frame_size) {
            return Err(OutputError::Failed(format!(
                "tamanho do buffer ({}) não é múltiplo do frame ({})",
                buf.bytes.len(),
                frame_size
            )));
        }
        let frames = buf.bytes.len() / frame_size;
        state.frames += frames as u64;
        state.writes.push(WriteRecord {
            frames,
            at: Instant::now(),
        });
        Ok(())
    }

    fn pause(&mut self) -> Result<(), OutputError> {
        let mut state = self.lock();
        match state.phase {
            Phase::Playing => {
                state.phase = Phase::Paused;
                state.pauses += 1;
                Ok(())
            }
            Phase::Paused => Ok(()), // já pausado: idempotente, não conta de novo
            Phase::Stopped => Err(OutputError::Failed("pause sem fluxo ativo".to_string())),
        }
    }

    fn resume(&mut self) -> Result<(), OutputError> {
        let mut state = self.lock();
        match state.phase {
            Phase::Paused => {
                state.phase = Phase::Playing;
                state.resumes += 1;
                Ok(())
            }
            Phase::Playing => Ok(()), // já tocando: idempotente, não conta de novo
            Phase::Stopped => Err(OutputError::Failed("resume sem fluxo ativo".to_string())),
        }
    }

    fn stop(&mut self) -> Result<(), OutputError> {
        let mut state = self.lock();
        // Fechar o que já está fechado é ok; só conta quando havia fluxo.
        if state.phase != Phase::Stopped {
            state.phase = Phase::Stopped;
            state.stops += 1;
        }
        Ok(())
    }

    fn played_frames(&self) -> u64 {
        self.lock().frames
    }
}

/// Handle de observação do [`FakeOutput`]: clone e consulte de qualquer thread.
#[derive(Debug, Clone)]
pub struct FakeStats {
    state: Arc<Mutex<State>>,
}

impl FakeStats {
    /// Frames acumulados (mesmo valor de `Output::played_frames`).
    pub fn played_frames(&self) -> u64 {
        self.lock().frames
    }

    /// Parâmetros de cada `start` aceito, em ordem.
    pub fn starts(&self) -> Vec<StreamParams> {
        self.lock().starts.clone()
    }

    /// Writes aceitos, em ordem.
    pub fn writes(&self) -> Vec<WriteRecord> {
        self.lock().writes.clone()
    }

    /// Quantidade de pausas efetivas.
    pub fn pauses(&self) -> u32 {
        self.lock().pauses
    }

    /// Quantidade de retomas efetivas.
    pub fn resumes(&self) -> u32 {
        self.lock().resumes
    }

    /// Quantidade de paradas efetivas.
    pub fn stops(&self) -> u32 {
        self.lock().stops
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("mutex do FakeOutput envenenado")
    }
}

/// Fábrica do fake: abre um [`FakeOutput`] novo. Para observar o que o fluxo
/// recebe, use [`FakeOutput::shared`] em vez da fábrica.
#[derive(Debug, Clone, Copy, Default)]
pub struct FakeFactory;

impl OutputFactory for FakeFactory {
    fn open(&self) -> Result<Box<dyn Output>, OutputError> {
        let (output, _stats) = FakeOutput::shared();
        Ok(output)
    }

    fn name(&self) -> &'static str {
        "fake"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::output::PcmFormat;

    fn params(sample_rate: u32) -> StreamParams {
        StreamParams {
            sample_rate,
            channels: 2,
            format: PcmFormat::S16Le,
            bits: 16,
            valid_bits: 16,
        }
    }

    fn buffer_with(params: StreamParams, frames: usize) -> PcmBuffer {
        PcmBuffer {
            params,
            bytes: vec![0; frames * params.frame_size()],
        }
    }

    #[test]
    fn fake_records_writes_and_frames() {
        let (mut out, stats) = FakeOutput::shared();
        let p = params(44_100);
        out.start(&p).unwrap();
        out.write(&buffer_with(p, 100)).unwrap();
        out.write(&buffer_with(p, 100)).unwrap();
        assert_eq!(out.played_frames(), 200);
        assert_eq!(stats.played_frames(), 200);
        assert_eq!(stats.starts(), vec![p]);
        let writes = stats.writes();
        assert_eq!(writes.len(), 2);
        assert!(writes.iter().all(|w| w.frames == 100));
    }

    #[test]
    fn pause_resume_keeps_frame_count() {
        let (mut out, stats) = FakeOutput::shared();
        let p = params(48_000);
        out.start(&p).unwrap();
        out.write(&buffer_with(p, 100)).unwrap();
        out.pause().unwrap();
        assert_eq!(stats.pauses(), 1);
        assert!(matches!(
            out.write(&buffer_with(p, 100)),
            Err(OutputError::Failed(_))
        ));
        out.resume().unwrap();
        assert_eq!(stats.resumes(), 1);
        out.write(&buffer_with(p, 100)).unwrap();
        assert_eq!(out.played_frames(), 200); // segue de onde parou
    }

    #[test]
    fn write_with_mismatched_params_is_error() {
        let (mut out, _stats) = FakeOutput::shared();
        let p = params(44_100);
        // Antes de qualquer start não há fluxo para casar.
        assert!(out.write(&buffer_with(p, 10)).is_err());
        out.start(&p).unwrap();
        assert!(out.write(&buffer_with(params(48_000), 10)).is_err());
        // O fluxo continua válido para o formato certo.
        out.write(&buffer_with(p, 10)).unwrap();
    }

    #[test]
    fn error_display_has_no_pcm() {
        let (mut out, _stats) = FakeOutput::shared();
        let p = params(44_100);
        out.start(&p).unwrap();
        out.pause().unwrap();
        // Bytes marcantes: se o erro carregasse PCM, apareceria em alguma forma.
        let bytes = [0xDE_u8, 0xAD, 0xBE, 0xEF].repeat(64);
        let write_error = out.write(&PcmBuffer { params: p, bytes }).unwrap_err();
        let erros = [
            OutputError::Unavailable("sem dispositivo".to_string()),
            write_error,
        ];
        for erro in erros {
            for texto in [erro.to_string(), format!("{erro:?}")] {
                assert!(
                    !texto.contains("222, 173"),
                    "bytes em decimal vazaram: {texto:?}"
                );
                assert!(
                    !texto.contains("deadbeef"),
                    "bytes em hex vazaram: {texto:?}"
                );
                assert!(
                    !texto.contains("\\xde"),
                    "bytes escapados vazaram: {texto:?}"
                );
            }
        }
    }

    #[test]
    fn stop_ends_the_stream_and_restart_continues() {
        let (mut out, stats) = FakeOutput::shared();
        let p = params(44_100);
        out.start(&p).unwrap();
        out.write(&buffer_with(p, 100)).unwrap();
        out.stop().unwrap();
        assert_eq!(stats.stops(), 1);
        assert!(out.write(&buffer_with(p, 100)).is_err()); // fluxo encerrado
        // Recomeço (próxima faixa): novo start, contador de frames não zera.
        out.start(&p).unwrap();
        out.write(&buffer_with(p, 100)).unwrap();
        assert_eq!(out.played_frames(), 200);
        assert_eq!(stats.starts().len(), 2);
    }

    #[test]
    fn fake_factory_opens_named_output() {
        let factory = FakeFactory;
        assert_eq!(factory.name(), "fake");
        let mut out = factory.open().unwrap();
        let p = params(44_100);
        out.start(&p).unwrap();
        out.write(&buffer_with(p, 50)).unwrap();
        assert_eq!(out.played_frames(), 50);
    }

    #[test]
    fn fake_types_are_send_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        fn assert_send<T: Send>() {}
        assert_send_sync::<FakeStats>();
        assert_send_sync::<FakeFactory>();
        assert_send::<FakeOutput>();
        assert_send::<Box<dyn Output>>();
    }
}
