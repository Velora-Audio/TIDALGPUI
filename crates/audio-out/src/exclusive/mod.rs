//! Lógica pura da saída exclusiva ALSA (`hw:`): o que pedir ao dispositivo,
//! como empacotar as amostras e como mover o volume de hardware.
//!
//! Portado do `tidal_engine::exclusive` do TidalFast (ruling da F5 — bitwise
//! idêntico onde importa): candidatos por profundidade, `encode` bit-perfect
//! com zero-pad-up e clamp, `relative_db` (o controle do dispositivo só desce
//! do nível do sistema, nunca acima) e as 8 [`PROBED_RATES`].
//!
//! O que NÃO veio (adaptação documentada): o fio com thread de render, o
//! `Device` e o `ExclusiveSink` do TidalFast. O nosso contrato
//! [`crate::Output`] é push síncrono — o motor empurra chunks de ~100 ms e a
//! saída devolve os bytes ao dispositivo com `snd_pcm_writei` em loop, como o
//! backend compartilhado. O anel ([`ring`]) e a reserva ([`reserve`]) vêm
//! como primitivas portadas; a reserva é segurada pela saída exclusiva
//! enquanto o fluxo vive.
//!
//! Nenhum teste aqui toca em hardware ou no barramento: é lógica pura.

use crate::output::StreamParams;

/// A saída exclusiva (`hw:` com reserva), adaptada ao contrato [`crate::Output`].
pub(crate) mod alsa_hw;
/// A reserva de dispositivo do desktop (`org.freedesktop.ReserveDevice1`).
pub(crate) mod reserve;
/// A fila entre o motor e a thread de render do TidalFast, portada verbatim
/// como primitiva (com seus testes). O fio síncrono desta fase escreve
/// direto no PCM — o anel fica para o caminho com thread futura.
#[allow(dead_code)]
mod ring;

/// As taxas que se provam num dispositivo, da menor para a maior.
pub const PROBED_RATES: [u32; 8] = [
    44_100, 48_000, 88_200, 96_000, 176_400, 192_000, 352_800, 384_000,
];

/// O que a saída exclusiva pede a um dispositivo: o formato da faixa.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Want {
    /// Taxa de amostragem da faixa, em Hz.
    pub sample_rate: u32,
    /// Bits por amostra de um stream lossless; `None` para um lossy.
    pub bits: Option<u32>,
    /// Canais intercalados.
    pub channels: u16,
}

impl From<&StreamParams> for Want {
    /// A profundidade válida do fluxo vira os bits pedidos; sem bits
    /// válidos (desconhecido), pede-se como lossy (float primeiro).
    fn from(params: &StreamParams) -> Self {
        Self {
            sample_rate: params.sample_rate,
            bits: (params.valid_bits > 0).then_some(u32::from(params.valid_bits)),
            channels: params.channels,
        }
    }
}

/// Um formato que o dispositivo toma exclusivamente.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceFormat {
    /// Taxa de amostragem, em Hz.
    pub sample_rate: u32,
    /// Canais intercalados.
    pub channels: u16,
    /// Largura do container (16, 24 ou 32).
    pub container_bits: u16,
    /// Bits válidos por amostra (16, 24 ou 32).
    pub valid_bits: u16,
    /// Amostras em ponto flutuante de 32 bits.
    pub float: bool,
}

impl DeviceFormat {
    /// Bytes de um frame: todos os canais de uma amostra, intercalados.
    pub fn block_align(&self) -> usize {
        self.channels as usize * self.container_bits as usize / 8
    }
}

/// O que um dispositivo toma exclusivamente, para o seletor de dispositivo.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    /// Taxas que ele abre exclusivamente, da menor para a maior.
    pub rates: Vec<u32>,
    /// Profundidades inteiras que ele toma (bits válidos), da menor.
    pub bits: Vec<u16>,
    /// Se ele toma float de 32 bits.
    pub float: bool,
}

impl Capabilities {
    /// "16, 24-bit · 44.1–192 kHz".
    pub fn describe(&self) -> String {
        let bits = self
            .bits
            .iter()
            .map(u16::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        let rates = match (self.rates.first(), self.rates.last()) {
            (Some(low), Some(high)) if low != high => format!("{}–{} kHz", khz(*low), khz(*high)),
            (Some(rate), _) => format!("{} kHz", khz(*rate)),
            _ => String::new(),
        };
        match (bits.is_empty(), self.float) {
            (false, _) => format!("{bits}-bit · {rates}"),
            (true, true) => format!("32-bit float · {rates}"),
            (true, false) => rates,
        }
    }
}

/// Os formatos para pedir a um dispositivo, do melhor para o pior. Uma faixa
/// lossless pede a própria profundidade, depois containers inteiros mais
/// largos (zero-pad, ainda bit-perfect), depois float de 32 bits (que segura
/// até 24 bits exatos). Nunca se pede menos bits do que a música tem. Uma
/// faixa lossy, decodificada como float, pede float primeiro.
pub fn candidates(want: Want) -> Vec<DeviceFormat> {
    let format = |container_bits: u16, valid_bits: u16, float: bool| DeviceFormat {
        sample_rate: want.sample_rate,
        channels: want.channels,
        container_bits,
        valid_bits,
        float,
    };
    let int16 = format(16, 16, false);
    let int24 = format(24, 24, false);
    let int24in32 = format(32, 24, false);
    let int32 = format(32, 32, false);
    let float32 = format(32, 32, true);
    match want.bits {
        Some(bits) if bits <= 16 => vec![int16, int24, int24in32, int32, float32],
        Some(bits) if bits <= 24 => vec![int24, int24in32, int32, float32],
        Some(_) => vec![int32],
        None => vec![float32, int32, int24in32, int24, int16],
    }
}

/// Se música de `bits` bits chega ao dispositivo em `format` sem alteração.
pub fn is_bit_perfect(bits: Option<u32>, format: &DeviceFormat) -> bool {
    match bits {
        Some(bits) if bits <= 24 => format.float || u32::from(format.valid_bits) >= bits,
        _ => false,
    }
}

/// Acrescenta as amostras (`±1.0` em fundo de escala) a `out` no formato do
/// dispositivo, little-endian. Inteiros são as amostras decodificadas
/// reescaladas para os próprios bits e movidas para o topo do container: sem
/// arredondamento para música de até os bits válidos do formato, sem dither.
pub fn encode(samples: &[f64], format: &DeviceFormat, out: &mut Vec<u8>) {
    let bytes = usize::from(format.container_bits / 8);
    out.reserve(samples.len() * bytes);
    if format.float {
        for sample in samples {
            out.extend_from_slice(&(*sample as f32).to_le_bytes());
        }
        return;
    }
    let valid = u32::from(format.valid_bits.clamp(8, 32));
    let scale = f64::from(1u32 << (valid - 1));
    let (min, max) = (-scale, scale - 1.0);
    let shift = u32::from(format.container_bits).saturating_sub(valid);
    for sample in samples {
        let value = (sample * scale).round().clamp(min, max) as i64;
        let word = (value << shift) as i32;
        out.extend_from_slice(&word.to_le_bytes()[..bytes]);
    }
}

/// O nível, em dB, para o controle próprio do dispositivo no `gain` do
/// jogador (0 a 1), quando o controle estava em `original_db` antes de o
/// dispositivo ser tomado: o controle desce do nível em que o sistema o
/// deixou, como o volume da saída compartilhada multiplica o do sistema, e
/// nunca passa dele. Ligar o bit-perfect com o controle no topo, senão,
/// pularia o dispositivo para o mais alto. `None` para silêncio.
pub fn relative_db(original_db: f32, gain: f64, min_db: f32, max_db: f32) -> Option<f32> {
    if gain.is_nan() || gain <= 0.0 {
        return None;
    }
    let top = original_db.clamp(min_db.min(max_db), max_db);
    let db = f64::from(top) + 20.0 * gain.min(1.0).log10();
    Some((db as f32).clamp(min_db.min(top), top))
}

fn khz(rate: u32) -> String {
    let khz = f64::from(rate) / 1000.0;
    if khz.fract() == 0.0 {
        format!("{khz:.0}")
    } else {
        format!("{khz:.1}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device_format(container_bits: u16, valid_bits: u16) -> DeviceFormat {
        DeviceFormat {
            sample_rate: 48_000,
            channels: 2,
            container_bits,
            valid_bits,
            float: false,
        }
    }

    #[test]
    fn track_format_picks_full_depth_first() {
        let want = Want {
            sample_rate: 96_000,
            bits: Some(24),
            channels: 2,
        };
        // A música nunca é pedida com menos bits do que tem.
        assert_eq!(candidates(want)[0].container_bits, 24);
        assert!(is_bit_perfect(want.bits, &candidates(want)[0]));
    }

    #[test]
    fn encode_zero_pad_up() {
        // 24 bits num container de 32: cada amostra sobe um byte e o byte
        // baixo fica zero (zero-pad-up, ainda bit-perfect).
        let format = device_format(32, 24);
        let samples = [-1.0, -0.5, 0.0, 1.0 / 8_388_608.0, 0.999_999_88];
        let mut out = Vec::new();
        encode(&samples, &format, &mut out);
        let words: Vec<i32> = out
            .as_chunks::<4>()
            .0
            .iter()
            .map(|word| i32::from_le_bytes(*word))
            .collect();
        // A amostra de 24 bits sobe um byte no container de 32 (zero-pad-up).
        assert_eq!(
            words,
            [-8_388_608 << 8, -4_194_304 << 8, 0, 1 << 8, 8_388_607 << 8]
        );
        assert!(
            out.as_chunks::<4>().0.iter().all(|word| word[0] == 0),
            "o byte baixo é o zero do pad: {out:02x?}"
        );

        // O codificador nunca embrulha: overshoot (o estouro de uma faixa
        // lossy) para nas pontas, em todo container inteiro.
        for (container, valid) in [(16, 16), (24, 24), (32, 24), (32, 32)] {
            let format = device_format(container, valid);
            let mut clamped = Vec::new();
            encode(&[1.0, 1.7, -1.0, -1.7], &format, &mut clamped);
            let width = usize::from(container / 8);
            let words: Vec<i64> = clamped
                .chunks_exact(width)
                .map(|word| {
                    let mut padded = [0u8; 4];
                    padded[4 - width..].copy_from_slice(word);
                    i64::from(i32::from_le_bytes(padded) >> (32 - width * 8))
                })
                .collect();
            let pad = u32::from(container - valid);
            let top = ((1i64 << (valid - 1)) - 1) << pad;
            assert_eq!(
                words,
                [top, top, -top - (1 << pad), -top - (1 << pad)],
                "{format:?}"
            );
        }

        // Fundo de escala e silêncio codificam exatos em 16 bits.
        let cd = DeviceFormat {
            sample_rate: 44_100,
            channels: 2,
            container_bits: 16,
            valid_bits: 16,
            float: false,
        };
        let mut exact = Vec::new();
        encode(&[-1.0, 0.0, 32_767.0 / 32_768.0, 1.5], &cd, &mut exact);
        assert_eq!(
            exact,
            [
                (-32_768i16).to_le_bytes(),
                0i16.to_le_bytes(),
                32_767i16.to_le_bytes(),
                32_767i16.to_le_bytes(),
            ]
            .concat()
        );
    }

    #[test]
    fn hw_volume_relative_never_above_system() {
        // O topo do controle deixa o nível do sistema intocado...
        assert_eq!(relative_db(-20.0, 1.0, -96.0, 0.0), Some(-20.0));
        // ...a metade desce ~6 dB...
        let half = relative_db(-20.0, 0.5, -96.0, 0.0).unwrap();
        assert!((half - (-26.0206)).abs() < 0.001, "{half}");
        // ...o chão da escala é o mínimo, zero é mudo.
        assert_eq!(relative_db(-90.0, 0.001, -96.0, 0.0), Some(-96.0));
        assert_eq!(relative_db(-10.0, 0.0, -96.0, 0.0), None);
        assert_eq!(relative_db(-10.0, f64::NAN, -96.0, 0.0), None);
        // Um dispositivo cuja escala passa de 0 dB nunca é empurrado além
        // do nível em que estava: o topo continua sendo o sistema.
        assert_eq!(relative_db(0.0, 1.0, -64.0, 12.0), Some(0.0));
        assert_eq!(relative_db(6.0, 2.0, -64.0, 12.0), Some(6.0));
    }

    #[test]
    fn capabilities_read_plainly() {
        let found = Capabilities {
            rates: vec![44_100, 48_000, 96_000, 192_000],
            bits: vec![16, 24],
            float: false,
        };
        assert_eq!(found.describe(), "16, 24-bit · 44.1–192 kHz");
    }
}
