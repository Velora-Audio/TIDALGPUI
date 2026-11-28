//! Crossfade de potência igual: o fim de uma faixa por cima do começo da
//! próxima.
//!
//! Quando a faixa se aproxima do fim e a próxima já está decodificada e
//! PRONTA, o motor faz da próxima a tocando e guarda a antiga aqui, ainda
//! esvaziando o anel dela. Os primeiros frames da nova recebem a antiga
//! somada por baixo — a nova subindo e a antiga descendo em curvas de
//! potência igual (`sin`/`cos` de `progresso·π/2`: os quadrados somam 1,
//! então o volume percebido não oscila na junção).
//!
//! Porta da estrutura do `labs/TidalFast/src/tidal_engine/crossfade.rs`
//! (mesmo autor), para os tipos daqui: a saída é o anel PCM do motor e
//! as faixas são as que já tocam, não fluxos do decodificador.
//!
//! Regras de engate (recon §5): só no fim NATURAL da faixa; só com a
//! próxima pré-carregada e PRONTA; só com a mesma taxa de amostragem
//! (taxas diferentes juntam gapless seco — o antigo termina na hora); e
//! nunca em bit-perfect (ganho de software `1.0` — volume no topo ou no
//! controle do dispositivo — ou crossfade `0`). Um skip manual derruba o
//! antigo na hora.

use audio_out::{PcmFormat, StreamParams};

/// Teto do crossfade, em milissegundos (porta do TidalFast): mais de 12 s
/// não é crossfade, é outra faixa tocando por cima.
pub const MAX_CROSSFADE_MS: u32 = 12_000;
/// Menos que isso de faixa restante não é uma sobreposição: a junção é
/// gapless seco (porta do TidalFast).
pub const MIN_CROSSFADE_MS: f64 = 50.0;

/// Os ganhos, de entrada e de saída, `frame` frames dentro de uma
/// sobreposição de `frames`: potência igual, então os quadrados somam
/// sempre 1.
pub fn gains(frame: usize, frames: usize) -> (f64, f64) {
    let progress = (frame as f64 / frames.max(1) as f64).clamp(0.0, 1.0);
    let angle = progress * std::f64::consts::FRAC_PI_2;
    (angle.sin(), angle.cos())
}

/// A faixa que sai, ainda esvaziando o anel dela por baixo da que entra.
pub struct Crossfade {
    /// O anel da faixa que sai (só a sobra decodificada importa).
    shared: std::sync::Arc<crate::source::LoadShared>,
    /// A taxa com que a sobreposição é misturada.
    params: StreamParams,
    /// O ganho de volume da faixa que sai: ela o mantém até o fim (o
    /// volume é aplicado antes do crossfade, como no TidalFast).
    factor: f32,
    /// Frames da sobreposição, e frames já misturados.
    frames: usize,
    done: usize,
}

impl Crossfade {
    /// Uma sobreposição de `frames` entre a faixa que sai (`shared`, já
    /// tocando com o volume `factor`) e a que entra, no formato `params`.
    pub(crate) fn new(
        shared: std::sync::Arc<crate::source::LoadShared>,
        params: StreamParams,
        factor: f32,
        frames: usize,
    ) -> Self {
        Self {
            shared,
            params,
            factor,
            frames: frames.max(1),
            done: 0,
        }
    }

    /// Os frames que a sobreposição ainda tem para misturar.
    pub fn remaining_frames(&self) -> usize {
        self.frames.saturating_sub(self.done)
    }

    /// A sobreposição acabou: nada mais a somar.
    pub fn finished(&self) -> bool {
        self.done >= self.frames
    }

    /// Pausa a decodificação da faixa que sai (a thread do carregador
    /// estaciona, sem CPU) — junto com a corrente e a pré-carga.
    pub(crate) fn park(&self) {
        self.shared.park();
    }

    /// Retoma a decodificação da faixa que sai.
    pub(crate) fn unpark(&self) {
        self.shared.unpark();
    }

    /// Mixa a faixa que sai em `incoming` (PCM intercalado no formato da
    /// sobreposição, com o volume da faixa NOVA já aplicado): `incoming`
    /// entra e a antiga sai em curvas de potência igual. Uma antiga que
    /// atrasou é silêncio onde não tem o que dar. A soma pode passar do
    /// fundo de escala — é para isso que a cadeia tem o limiter
    /// (`catch_overs`) depois; o formato continua o do fluxo.
    pub(crate) fn mix(&mut self, incoming: &mut [u8]) {
        let frame_size = self.params.frame_size();
        // o que a antiga já decodificou; o que falta (o decodificador
        // ainda não alcançou) é silêncio — a antiga continua enchendo o
        // anel DELA até o fim natural, e o fade a puxa no ritmo do som
        let mut outgoing = vec![0u8; incoming.len()];
        let _took = self.shared.pop_into(&mut outgoing);
        let pairs = (incoming.len() / frame_size).min(self.remaining_frames());
        let sample_size = self.params.format.bytes_per_sample();
        for frame in 0..pairs {
            let (rise, fall) = gains(self.done + frame, self.frames);
            for channel in 0..self.params.channels {
                let at = frame * frame_size + usize::from(channel) * sample_size;
                let inp = read_sample(&incoming[at..at + sample_size], self.params.format);
                let out = read_sample(&outgoing[at..at + sample_size], self.params.format) as f64
                    * f64::from(self.factor);
                let mixed = inp as f64 * rise + out * fall;
                write_sample(
                    &mut incoming[at..at + sample_size],
                    self.params.format,
                    mixed,
                );
            }
        }
        self.done += pairs;
    }
}

/// O crossfade acabou (ou foi derrubado): a faixa que saía não tem mais
/// quem a puxe — a decodificação dela para AQUI (o que sobrar do anel não
/// é mais ouvido).
impl Drop for Crossfade {
    fn drop(&mut self) {
        self.shared.cancel();
    }
}

/// Lê uma amostra PCM little-endian como `i32` (a escala do formato).
fn read_sample(bytes: &[u8], format: PcmFormat) -> i32 {
    match format {
        PcmFormat::S16Le => i32::from(i16::from_le_bytes([bytes[0], bytes[1]])),
        PcmFormat::S32Le => i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
    }
}

/// Escreve `sample` (escala `i32`) no formato, arredondando e segurando no
/// fundo de escala.
fn write_sample(bytes: &mut [u8], format: PcmFormat, sample: f64) {
    match format {
        PcmFormat::S16Le => {
            let value = sample
                .round()
                .clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16;
            bytes.copy_from_slice(&value.to_le_bytes());
        }
        PcmFormat::S32Le => {
            let value = sample
                .round()
                .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
            bytes.copy_from_slice(&value.to_le_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As curvas de potência igual: quadrados somam 1 em todo ponto da
    /// sobreposição, e o meio tem nível igual nas duas.
    #[test]
    fn crossfade_equal_power_and_cap() {
        assert_eq!(gains(0, 100), (0.0, 1.0));
        let (rise, fall) = gains(100, 100);
        assert!((rise - 1.0).abs() < 1e-12 && fall.abs() < 1e-12);
        for frame in 0..=100 {
            let (rise, fall) = gains(frame, 100);
            assert!((rise * rise + fall * fall - 1.0).abs() < 1e-12);
        }
        let (rise, fall) = gains(50, 100);
        assert!((rise - fall).abs() < 1e-12, "nível no meio");
        // o teto de 12 s começa em `MAX_CROSSFADE_MS` (o clamp é do motor)
        assert_eq!(MAX_CROSSFADE_MS, 12_000);
    }
}
