//! Fallback do exclusivo para o compartilhado, nunca mudo.
//!
//! [`FallbackFactory`] entrega uma saída que tenta a primária (o `hw:`
//! exclusivo) a cada `start` e, quando ela RECUSA (em uso, sem permissão,
//! sem placa, formato sem suporte), toca pela compartilhada. O motivo
//! tipado vai para o [`OutputReport`] compartilhado com a interface — o
//! seletor de dispositivo o mostra no status. A primária é tentada de novo
//! no próximo `start` (o outro app pode ter largado a placa).
//!
//! `Failed` (erro de operação com o dispositivo já aberto) NÃO é recusa:
//! propaga, como sempre. O relatório também guarda o formato do último
//! fluxo aberto — a interface só o mostra depois que o dispositivo toca.

use std::sync::{Arc, Mutex};

use crate::output::{FallbackReason, Output, OutputError, OutputFactory, PcmBuffer, StreamParams};

/// O que a interface precisa saber da saída em uso.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OutputReport {
    /// A saída que toca agora é a exclusiva (não a compartilhada).
    pub exclusive: bool,
    /// Por que o exclusivo pedido não está tocando (`None` = ele toca, ou
    /// não foi pedido).
    pub fallback: Option<FallbackReason>,
    /// O formato do último fluxo aberto; `None` até o dispositivo tocar.
    pub params: Option<StreamParams>,
    /// O volume do jogador está no controle do próprio dispositivo (as
    /// amostras saem intactas).
    pub hardware_volume: bool,
}

/// O relatório compartilhado entre a saída (thread do motor) e a UI.
pub type SharedReport = Arc<Mutex<OutputReport>>;

/// O motivo tipado de uma RECUSA do dispositivo (a saída compartilhada
/// assume); `None` para os erros que não são recusa (`Failed`).
pub fn refusal_reason(error: &OutputError) -> Option<FallbackReason> {
    match error {
        OutputError::Fallback { reason, .. } => Some(*reason),
        OutputError::InUse(_) => Some(FallbackReason::InUse),
        OutputError::NotAllowed(_) => Some(FallbackReason::NotAllowed),
        OutputError::NoDevice(_) | OutputError::Unavailable(_) => Some(FallbackReason::NoDevice),
        OutputError::Unsupported(_) => Some(FallbackReason::Unsupported),
        OutputError::Failed(_) => None,
    }
}

/// Fábrica com a primária opcional (exclusivo) e a compartilhada de reserva.
pub struct FallbackFactory {
    primary: Option<Box<dyn OutputFactory>>,
    shared: Box<dyn OutputFactory>,
    report: SharedReport,
}

impl FallbackFactory {
    /// Sem `primary`, só a compartilhada toca (e o relatório só traz o
    /// formato).
    pub fn new(
        primary: Option<Box<dyn OutputFactory>>,
        shared: Box<dyn OutputFactory>,
        report: SharedReport,
    ) -> Self {
        Self {
            primary,
            shared,
            report,
        }
    }
}

impl OutputFactory for FallbackFactory {
    fn open(&self) -> Result<Box<dyn Output>, OutputError> {
        let mut primary = None;
        if let Some(factory) = &self.primary {
            match factory.open() {
                Ok(output) => primary = Some(output),
                // Recusa já na abertura: a compartilhada toca, com o motivo.
                Err(error) => match refusal_reason(&error) {
                    Some(reason) => publish(&self.report, |r| r.fallback = Some(reason)),
                    None => return Err(error),
                },
            }
        }
        Ok(Box::new(FallbackOutput {
            primary,
            shared: self.shared.open()?,
            active: Active::None,
            params: None,
            report: Arc::clone(&self.report),
        }))
    }

    fn name(&self) -> &'static str {
        "fallback"
    }
}

fn publish(report: &SharedReport, change: impl FnOnce(&mut OutputReport)) {
    change(&mut report.lock().expect("relatório da saída"));
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Active {
    None,
    Primary,
    Shared,
}

struct FallbackOutput {
    primary: Option<Box<dyn Output>>,
    shared: Box<dyn Output>,
    active: Active,
    params: Option<StreamParams>,
    report: SharedReport,
}

impl FallbackOutput {
    /// Toca pela compartilhada com `params` e publica o motivo.
    fn start_shared(
        &mut self,
        params: &StreamParams,
        reason: Option<FallbackReason>,
    ) -> Result<(), OutputError> {
        self.shared.start(params)?;
        self.active = Active::Shared;
        self.params = Some(*params);
        let params = *params;
        publish(&self.report, |r| {
            r.exclusive = false;
            r.fallback = reason;
            r.params = Some(params);
            r.hardware_volume = false;
        });
        Ok(())
    }
}

impl Output for FallbackOutput {
    fn start(&mut self, params: &StreamParams) -> Result<(), OutputError> {
        let mut reason = None;
        if let Some(primary) = self.primary.as_mut() {
            if self.active == Active::Shared {
                let _ = self.shared.stop();
            }
            match primary.start(params) {
                Ok(()) => {
                    self.active = Active::Primary;
                    self.params = Some(*params);
                    let params = *params;
                    publish(&self.report, |r| {
                        r.exclusive = true;
                        r.fallback = None;
                        r.params = Some(params);
                        r.hardware_volume = false;
                    });
                    return Ok(());
                }
                Err(error) => match refusal_reason(&error) {
                    Some(why) => {
                        let _ = primary.stop();
                        reason = Some(why);
                    }
                    None => return Err(error),
                },
            }
        }
        self.start_shared(params, reason)
    }

    fn write(&mut self, buf: &PcmBuffer) -> Result<(), OutputError> {
        match self.active {
            Active::Primary => self.primary.as_mut().expect("primária ativa").write(buf),
            Active::Shared => self.shared.write(buf),
            Active::None => Err(OutputError::Failed("write antes de start".to_string())),
        }
    }

    fn pause(&mut self) -> Result<(), OutputError> {
        match self.active {
            Active::Primary => self.primary.as_mut().expect("primária ativa").pause(),
            Active::Shared => self.shared.pause(),
            Active::None => Ok(()),
        }
    }

    fn resume(&mut self) -> Result<(), OutputError> {
        match self.active {
            Active::Primary => {
                let result = self.primary.as_mut().expect("primária ativa").resume();
                let Err(error) = result else {
                    return Ok(());
                };
                // A placa foi tomada durante a pausa: a compartilhada
                // continua de onde parou, com o motivo à vista.
                let (Some(reason), Some(params)) = (refusal_reason(&error), self.params) else {
                    return Err(error);
                };
                if let Some(primary) = self.primary.as_mut() {
                    let _ = primary.stop();
                }
                self.start_shared(&params, Some(reason))
            }
            Active::Shared => self.shared.resume(),
            Active::None => Err(OutputError::Failed("resume sem fluxo ativo".to_string())),
        }
    }

    fn stop(&mut self) -> Result<(), OutputError> {
        let result = match self.active {
            Active::Primary => self.primary.as_mut().expect("primária ativa").stop(),
            Active::Shared => self.shared.stop(),
            Active::None => Ok(()),
        };
        self.active = Active::None;
        result
    }

    fn set_volume(&mut self, gain: f64) -> bool {
        let taken = match self.active {
            Active::Primary => self
                .primary
                .as_mut()
                .expect("primária ativa")
                .set_volume(gain),
            Active::Shared => self.shared.set_volume(gain),
            Active::None => false,
        };
        publish(&self.report, |r| r.hardware_volume = taken);
        taken
    }

    /// As duas contagens só crescem: a soma não volta na troca de saída.
    fn played_frames(&self) -> u64 {
        self.primary.as_ref().map_or(0, |p| p.played_frames()) + self.shared.played_frames()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;
    use crate::fake::{FakeOutput, FakeStats};
    use crate::output::PcmFormat;

    /// Uma primária de roteiro: cada `start`/`resume` consome um veredito.
    struct Scripted {
        /// Se a primária tem controle próprio de volume.
        mixer: bool,
        starts: VecDeque<Result<(), OutputError>>,
        resumes: VecDeque<Result<(), OutputError>>,
        played: u64,
    }

    impl Output for Scripted {
        fn start(&mut self, _: &StreamParams) -> Result<(), OutputError> {
            self.starts.pop_front().unwrap_or(Ok(()))
        }
        fn write(&mut self, buf: &PcmBuffer) -> Result<(), OutputError> {
            self.played += (buf.bytes.len() / buf.params.frame_size()) as u64;
            Ok(())
        }
        fn pause(&mut self) -> Result<(), OutputError> {
            Ok(())
        }
        fn resume(&mut self) -> Result<(), OutputError> {
            self.resumes.pop_front().unwrap_or(Ok(()))
        }
        fn stop(&mut self) -> Result<(), OutputError> {
            Ok(())
        }
        fn played_frames(&self) -> u64 {
            self.played
        }
        fn set_volume(&mut self, _: f64) -> bool {
            self.mixer
        }
    }

    struct Once<T: Send>(Mutex<Option<T>>);

    impl OutputFactory for Once<Box<dyn Output>> {
        fn open(&self) -> Result<Box<dyn Output>, OutputError> {
            self.0
                .lock()
                .unwrap()
                .take()
                .ok_or_else(|| OutputError::Unavailable("já aberta".into()))
        }
        fn name(&self) -> &'static str {
            "once"
        }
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

    fn block(params: StreamParams, frames: usize) -> PcmBuffer {
        PcmBuffer {
            params,
            bytes: vec![0; frames * params.frame_size()],
        }
    }

    fn rig(
        starts: Vec<Result<(), OutputError>>,
        resumes: Vec<Result<(), OutputError>>,
    ) -> (Box<dyn Output>, FakeStats, SharedReport) {
        let primary: Box<dyn Output> = Box::new(Scripted {
            mixer: true,
            starts: starts.into(),
            resumes: resumes.into(),
            played: 0,
        });
        let (shared, stats) = FakeOutput::shared();
        let report = SharedReport::default();
        let factory = FallbackFactory::new(
            Some(Box::new(Once(Mutex::new(Some(primary))))),
            Box::new(Once(Mutex::new(Some(shared)))),
            Arc::clone(&report),
        );
        (factory.open().expect("abre"), stats, report)
    }

    #[test]
    fn clean_primary_reports_exclusive_and_format() {
        let (mut out, stats, report) = rig(vec![Ok(())], vec![]);
        out.start(&hires()).unwrap();
        let seen = *report.lock().unwrap();
        assert!(seen.exclusive);
        assert_eq!(seen.fallback, None);
        assert_eq!(seen.params, Some(hires()));
        assert!(stats.starts().is_empty(), "a compartilhada nem abriu");
    }

    #[test]
    fn refusal_falls_back_to_shared_with_reason() {
        let refusal = OutputError::Fallback {
            reason: FallbackReason::InUse,
            message: "em uso".into(),
        };
        let (mut out, stats, report) = rig(vec![Err(refusal)], vec![]);
        out.start(&hires()).unwrap();
        out.write(&block(hires(), 10)).unwrap();
        let seen = *report.lock().unwrap();
        assert!(!seen.exclusive);
        assert_eq!(seen.fallback, Some(FallbackReason::InUse));
        assert_eq!(stats.starts(), vec![hires()]);
        assert_eq!(stats.played_frames(), 10);
    }

    #[test]
    fn typed_refusals_map_and_failed_propagates() {
        assert_eq!(
            refusal_reason(&OutputError::NotAllowed("x".into())),
            Some(FallbackReason::NotAllowed)
        );
        assert_eq!(
            refusal_reason(&OutputError::Unsupported("x".into())),
            Some(FallbackReason::Unsupported)
        );
        let (mut out, _, _) = rig(vec![Err(OutputError::Failed("quebrou".into()))], vec![]);
        assert!(matches!(out.start(&hires()), Err(OutputError::Failed(_))));
    }

    #[test]
    fn hardware_volume_follows_the_active_output() {
        let taken = OutputError::InUse("outro app".into());
        let (mut out, _, report) = rig(vec![Ok(())], vec![Err(taken)]);
        assert!(!out.set_volume(0.5), "sem fluxo, ninguém assume");
        out.start(&hires()).unwrap();
        assert!(out.set_volume(0.5));
        assert!(report.lock().unwrap().hardware_volume);
        // A placa foi tomada na pausa: a compartilhada não tem controle.
        out.pause().unwrap();
        out.resume().unwrap();
        assert!(!report.lock().unwrap().hardware_volume);
        assert!(!out.set_volume(0.5));
        assert!(!report.lock().unwrap().hardware_volume);
    }

    #[test]
    fn resume_refusal_continues_on_shared_without_resetting_played() {
        let taken = OutputError::InUse("outro app".into());
        let (mut out, stats, report) = rig(vec![Ok(())], vec![Err(taken)]);
        out.start(&hires()).unwrap();
        out.write(&block(hires(), 100)).unwrap();
        out.pause().unwrap();
        let before = out.played_frames();
        out.resume().unwrap();
        out.write(&block(hires(), 50)).unwrap();
        assert_eq!(out.played_frames(), before + 50, "a contagem só cresce");
        assert_eq!(stats.played_frames(), 50);
        assert_eq!(report.lock().unwrap().fallback, Some(FallbackReason::InUse));
    }
}
