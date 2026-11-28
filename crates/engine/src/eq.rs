//! Equalizador paramétrico de 5 bandas (estilo APO) + curvas AutoEq por
//! modelo de fone.
//!
//! A cadeia é anel → volume → EQ → limiter → saída (ruling F4/F7): o EQ vem
//! ANTES do limiter, então qualquer boost que passe do fundo de escala é
//! segurado pelo `catch_overs` — o teto do limiter continua valendo. O ganho
//! é escalonado com um preamp antes das bandas, e o limiter fecha a conta.
//!
//! Desligado (ou ligado mas flat), o processador nem é chamado no caminho
//! do áudio: passthrough bit-exato, sem math nem cópia. O [`Processor`]
//! trabalha em `f64` normalizado (±1 é o fundo de escala), a mesma escala
//! que o [`crate::limiter`] usa.
//!
//! As curvas AutoEq embutidas são um subconjunto inicial aproximado (5
//! bandas paramétricas no espírito do AutoEq, Q 1.0): dão o contorno de cada
//! modelo sem prometer a precisão da base completa — a importação fiel das
//! curvas por modelo é trabalho futuro.

use std::f64::consts::PI;

use serde::{Deserialize, Serialize};

/// Quantas bandas o equalizador tem.
pub const BAND_COUNT: usize = 5;
/// As frequências centrais das bandas (Hz), do grave ao agudo.
pub const BAND_FREQS: [f64; BAND_COUNT] = [60.0, 230.0, 910.0, 3600.0, 14_000.0];
/// O Q de todas as bandas (~1 oitava, como os paramétricos do APO).
pub const BAND_Q: f32 = 1.0;
/// O teto de cada banda e do preamp, em dB.
pub const MAX_GAIN_DB: f32 = 12.0;
/// O passo dos controles da UI, em dB.
pub const GAIN_STEP_DB: f32 = 0.5;

/// O ajuste do equalizador: o que a conta gravou e o motor aplica.
///
/// Campos privados com builders (`with_*`) e leitores: o schema serializado
/// atravessa a costura engine→app, então a API pública é deliberada.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct EqSettings {
    enabled: bool,
    preamp_db: f32,
    gains: [f32; BAND_COUNT],
}

impl Default for EqSettings {
    /// Desligado e flat: o motor nem o chama (passthrough bit-exato).
    fn default() -> Self {
        Self {
            enabled: false,
            preamp_db: 0.0,
            gains: [0.0; BAND_COUNT],
        }
    }
}

impl EqSettings {
    /// O ajuste flat desligado (o padrão da conta).
    pub fn new() -> Self {
        Self::default()
    }

    /// Liga/desliga o equalizador.
    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// O preamp em dB, segurado em ±[`MAX_GAIN_DB`].
    pub fn with_preamp(mut self, db: f32) -> Self {
        self.preamp_db = db.clamp(-MAX_GAIN_DB, MAX_GAIN_DB);
        self
    }

    /// O ganho da banda `ix` em dB, segurado em ±[`MAX_GAIN_DB`].
    /// Índice fora da faixa não muda nada.
    pub fn with_band(mut self, ix: usize, db: f32) -> Self {
        if let Some(slot) = self.gains.get_mut(ix) {
            *slot = db.clamp(-MAX_GAIN_DB, MAX_GAIN_DB);
        }
        self
    }

    /// O ajuste de um preset embutido (ligado).
    pub fn from_preset(preset: &EqPreset) -> Self {
        Self {
            enabled: true,
            preamp_db: preset.preamp_db,
            gains: preset.gains,
        }
    }

    /// O ajuste da curva AutoEq de um modelo (ligado).
    pub fn from_autoeq(model: &AutoEqModel) -> Self {
        Self {
            enabled: true,
            preamp_db: model.preamp_db,
            gains: model.gains,
        }
    }

    /// Se está ligado.
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// O preamp em dB.
    pub fn preamp_db(&self) -> f32 {
        self.preamp_db
    }

    /// O ganho da banda `ix` em dB (fora da faixa: 0).
    pub fn band(&self, ix: usize) -> f32 {
        self.gains.get(ix).copied().unwrap_or(0.0)
    }

    /// Os ganhos das bandas, na ordem de [`BAND_FREQS`].
    pub fn gains(&self) -> [f32; BAND_COUNT] {
        self.gains
    }

    /// Sem nenhum ganho: preamp zerado e todas as bandas zeradas.
    pub fn is_flat(&self) -> bool {
        self.preamp_db == 0.0 && self.gains.iter().all(|gain| *gain == 0.0)
    }

    /// Se o motor precisa processar: ligado E não-flat. Só nesse caso o
    /// caminho do áudio decodifica, processa e relimita; fora dele, os bytes
    /// seguem intactos.
    pub fn is_active(&self) -> bool {
        self.enabled && !self.is_flat()
    }
}

/// Um preset nomeado: ganhos por banda + preamp de escalonamento (o corte
/// cobre o maior boost, para o limiter só pegar o que sobrar).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EqPreset {
    /// O slug estável (`"bass-boost"`); a UI resolve o nome pelo catálogo.
    pub slug: &'static str,
    /// Os ganhos em dB, na ordem de [`BAND_FREQS`].
    pub gains: [f32; BAND_COUNT],
    /// O preamp em dB.
    pub preamp_db: f32,
}

/// Os presets embutidos (o primeiro é o flat).
pub const PRESETS: &[EqPreset] = &[
    EqPreset {
        slug: "flat",
        gains: [0.0, 0.0, 0.0, 0.0, 0.0],
        preamp_db: 0.0,
    },
    EqPreset {
        slug: "bass-boost",
        gains: [4.5, 2.0, 0.0, 0.0, 0.0],
        preamp_db: -4.5,
    },
    EqPreset {
        slug: "treble-boost",
        gains: [0.0, 0.0, 0.0, 2.5, 4.5],
        preamp_db: -4.5,
    },
    EqPreset {
        slug: "vocal",
        gains: [-1.5, 0.0, 3.0, 2.0, 0.0],
        preamp_db: -3.0,
    },
    EqPreset {
        slug: "loudness",
        gains: [5.0, 2.0, 0.0, 0.0, 3.5],
        preamp_db: -5.0,
    },
];

/// Acha um preset pelo slug.
pub fn find_preset(slug: &str) -> Option<&'static EqPreset> {
    PRESETS.iter().find(|preset| preset.slug == slug)
}

/// Uma curva AutoEq por modelo de fone: ganhos por banda + preamp.
///
/// Subconjunto inicial aproximado (ver o cabeçalho do módulo): o contorno
/// de cada modelo em 5 bandas, com o preamp cobrindo o maior boost.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutoEqModel {
    /// O slug estável (`"hd-650"`); a UI resolve o nome pelo catálogo.
    pub slug: &'static str,
    /// O nome do modelo, como aparece na lista (nome próprio, sem tradução).
    pub name: &'static str,
    /// Os ganhos em dB, na ordem de [`BAND_FREQS`].
    pub gains: [f32; BAND_COUNT],
    /// O preamp em dB.
    pub preamp_db: f32,
}

/// Os modelos embutidos.
pub const AUTOEQ_MODELS: &[AutoEqModel] = &[
    AutoEqModel {
        slug: "hd-650",
        name: "Sennheiser HD 650",
        gains: [3.0, 1.5, 0.0, -1.0, -2.5],
        preamp_db: -3.0,
    },
    AutoEqModel {
        slug: "dt-770",
        name: "Beyerdynamic DT 770 Pro",
        gains: [-2.5, -1.0, 1.5, 2.5, 0.0],
        preamp_db: -2.5,
    },
    AutoEqModel {
        slug: "airpods-pro-2",
        name: "AirPods Pro 2",
        gains: [1.5, 0.0, 0.0, 1.0, -1.5],
        preamp_db: -1.5,
    },
    AutoEqModel {
        slug: "wh-1000xm4",
        name: "Sony WH-1000XM4",
        gains: [-3.0, -1.0, 0.5, 1.5, 2.0],
        preamp_db: -2.0,
    },
    AutoEqModel {
        slug: "buds-2-pro",
        name: "Galaxy Buds2 Pro",
        gains: [2.0, 0.5, 0.0, -0.5, 1.0],
        preamp_db: -2.0,
    },
    AutoEqModel {
        slug: "aria",
        name: "Moondrop Aria",
        gains: [2.5, 1.0, -1.0, 0.5, -1.5],
        preamp_db: -2.5,
    },
];

/// Acha um modelo AutoEq pelo slug.
pub fn find_model(slug: &str) -> Option<&'static AutoEqModel> {
    AUTOEQ_MODELS.iter().find(|model| model.slug == slug)
}

/// Os coeficientes normalizados (a0 = 1) de uma banda.
#[derive(Debug, Clone, Copy)]
struct Coeff {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

/// O estado de um canal (Direct Form I).
#[derive(Debug, Clone, Copy, Default)]
struct Channel {
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
}

/// Uma banda: coeficientes partilhados + um estado por canal (estéreo).
#[derive(Debug, Clone, Copy)]
struct Band {
    coef: Coeff,
    channels: [Channel; 2],
}

/// O peaking de RBJ na banda: o que o APO chama de "peaking filter".
fn peaking(freq: f64, gain_db: f32, q: f32, sample_rate: f64) -> Coeff {
    let a = 10f64.powf(f64::from(gain_db) / 40.0);
    let w0 = 2.0 * PI * freq / sample_rate;
    let alpha = w0.sin() / (2.0 * f64::from(q));
    let cosw = w0.cos();
    let b0 = 1.0 + alpha * a;
    let b1 = -2.0 * cosw;
    let b2 = 1.0 - alpha * a;
    let a0 = 1.0 + alpha / a;
    let a1 = -2.0 * cosw;
    let a2 = 1.0 - alpha / a;
    Coeff {
        b0: b0 / a0,
        b1: b1 / a0,
        b2: b2 / a0,
        a1: a1 / a0,
        a2: a2 / a0,
    }
}

/// O processador do EQ: preamp + bandas em cascata, por taxa de amostra.
///
/// Reconstrói os coeficientes quando o ajuste ou a taxa muda (e zera o
/// estado, para não estalar); entre blocos, o estado atravessa — como o
/// limiter, um processador por bloco cortaria a cauda dos filtros.
pub struct Processor {
    settings: EqSettings,
    sample_rate: f64,
    preamp: f64,
    bands: [Band; BAND_COUNT],
}

impl Processor {
    /// O processador para `settings` na taxa `sample_rate` Hz.
    pub fn new(settings: EqSettings, sample_rate: f64) -> Self {
        let mut processor = Self {
            settings,
            sample_rate,
            preamp: 1.0,
            bands: [Band {
                coef: Coeff {
                    b0: 1.0,
                    b1: 0.0,
                    b2: 0.0,
                    a1: 0.0,
                    a2: 0.0,
                },
                channels: [Channel::default(); 2],
            }; BAND_COUNT],
        };
        processor.rebuild(sample_rate);
        processor
    }

    /// Refaz preamp + coeficientes para a taxa dada e zera o estado.
    fn rebuild(&mut self, sample_rate: f64) {
        self.sample_rate = sample_rate;
        self.preamp = 10f64.powf(f64::from(self.settings.preamp_db) / 20.0);
        for (ix, band) in self.bands.iter_mut().enumerate() {
            band.coef = peaking(BAND_FREQS[ix], self.settings.gains[ix], BAND_Q, sample_rate);
            band.channels = [Channel::default(); 2];
        }
    }

    /// A taxa que os coeficientes seguem.
    pub fn sample_rate(&self) -> f64 {
        self.sample_rate
    }

    /// O ajuste em vigor.
    pub fn settings(&self) -> &EqSettings {
        &self.settings
    }

    /// Se há o que processar (o do [`EqSettings::is_active`]).
    pub fn is_active(&self) -> bool {
        self.settings.is_active()
    }

    /// Troca o ajuste (reconstrói e zera o estado).
    pub fn apply(&mut self, settings: EqSettings) {
        self.settings = settings;
        self.rebuild(self.sample_rate);
    }

    /// Troca a taxa (reconstrói e zera o estado); igual, nada muda.
    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        if sample_rate != self.sample_rate {
            self.rebuild(sample_rate);
        }
    }

    /// Zera o estado dos filtros (troca de faixa, seek).
    pub fn reset(&mut self) {
        for band in &mut self.bands {
            band.channels = [Channel::default(); 2];
        }
    }

    /// Aplica preamp + bandas em `samples` (estéreo intercalado, ±1 é o
    /// fundo de escala). Bandas zeradas são puladas: identidade exata.
    pub fn process_in_place(&mut self, samples: &mut [f64]) {
        if self.preamp != 1.0 {
            for sample in samples.iter_mut() {
                *sample *= self.preamp;
            }
        }
        for (ix, band) in self.bands.iter_mut().enumerate() {
            if self.settings.gains[ix] == 0.0 {
                continue;
            }
            let Coeff { b0, b1, b2, a1, a2 } = band.coef;
            for frame in samples.chunks_mut(2) {
                for (sample, channel) in frame.iter_mut().zip(band.channels.iter_mut()) {
                    let in_sample = *sample;
                    let out = b0 * in_sample + b1 * channel.x1 + b2 * channel.x2
                        - a1 * channel.y1
                        - a2 * channel.y2;
                    channel.x2 = channel.x1;
                    channel.x1 = in_sample;
                    channel.y2 = channel.y1;
                    channel.y1 = out;
                    *sample = out;
                }
            }
        }
    }

    /// A resposta em dB em `freq` Hz (preamp + cascata): o que a curva
    /// aplicada faz ali, sem precisar assentar seno nenhum.
    pub fn response_db(&self, freq: f64) -> f64 {
        let w = 2.0 * PI * freq / self.sample_rate;
        let (cos1, sin1) = (w.cos(), w.sin());
        let (cos2, sin2) = ((2.0 * w).cos(), (2.0 * w).sin());
        let mut magnitude = self.preamp;
        for (ix, band) in self.bands.iter().enumerate() {
            if self.settings.gains[ix] == 0.0 {
                continue;
            }
            let Coeff { b0, b1, b2, a1, a2 } = band.coef;
            // H(e^jw): (b0 + b1 z⁻¹ + b2 z⁻²) / (1 + a1 z⁻¹ + a2 z⁻²).
            let num_re = b0 + b1 * cos1 + b2 * cos2;
            let num_im = -(b1 * sin1 + b2 * sin2);
            let den_re = 1.0 + a1 * cos1 + a2 * cos2;
            let den_im = -(a1 * sin1 + a2 * sin2);
            magnitude *= (num_re.hypot(num_im) / den_re.hypot(den_im).max(1e-12)).max(1e-12);
        }
        20.0 * magnitude.max(1e-12).log10()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limiter::Limiter;

    /// Um seno estéreo em `freq` Hz, nível `level`, `frames` frames.
    fn sine(freq: f64, level: f64, frames: usize, rate: f64) -> Vec<f64> {
        (0..frames)
            .flat_map(|i| {
                let sample = (2.0 * PI * freq * i as f64 / rate).sin() * level;
                [sample, sample]
            })
            .collect()
    }

    fn peak(samples: &[f64]) -> f64 {
        samples
            .iter()
            .fold(0.0f64, |loudest, sample| loudest.max(sample.abs()))
    }

    /// O RMS da segunda metade (com os filtros já assentados).
    fn settled_rms(samples: &[f64]) -> f64 {
        let half = samples.len() / 2;
        let tail = &samples[half..];
        (tail.iter().map(|sample| sample * sample).sum::<f64>() / tail.len() as f64).sqrt()
    }

    /// Flat (o padrão da conta): o processador não está ativo e os samples
    /// voltam bit a bit — o caminho do áudio nem o chama.
    #[test]
    fn eq_flat_is_bit_exact() {
        let flat = EqSettings::new();
        assert!(flat.is_flat(), "o padrão é flat");
        let processor = Processor::new(flat, 44_100.0);
        assert!(!processor.is_active(), "flat não processa");
        let mut samples = sine(440.0, 0.9, 44_100, 44_100.0);
        let before = samples.clone();
        let mut processor = processor;
        processor.process_in_place(&mut samples);
        assert_eq!(samples, before, "flat volta bit a bit");
    }

    /// Um boost que passa do fundo de escala é segurado pelo limiter: o
    /// pico do EQ sozinho estoura, e depois do `catch_overs` nada sai
    /// acima de 1.0 — com o ganho do limiter reduzido de verdade.
    #[test]
    fn eq_boost_clamped_by_limiter() {
        let boosted = EqSettings::new().with_enabled(true).with_band(2, 10.0);
        let mut eq = Processor::new(boosted, 48_000.0);
        assert!(eq.is_active(), "com boost há o que processar");
        let mut tone = sine(910.0, 0.9, 48_000, 48_000.0);
        eq.process_in_place(&mut tone);
        assert!(
            peak(&tone) > 1.0,
            "o boost de +10 dB passa do fundo de escala sem o limiter"
        );
        let mut limiter = Limiter::new(48_000.0);
        limiter.catch_overs(&mut tone, 1.0);
        assert!(
            peak(&tone) <= 1.0,
            "depois do limiter, nada acima do fundo de escala"
        );
        assert!(limiter.gain() < 1.0, "o limiter reduziu o ganho de verdade");
    }

    /// A curva AutoEq de um modelo entra no processamento: a resposta no
    /// centro da banda segue o ganho da tabela, e o seno processado muda
    /// junto na mesma direção.
    #[test]
    fn autoeq_preset_applies_curve() {
        let model = find_model("hd-650").expect("o modelo embutido existe");
        let settings = EqSettings::from_autoeq(model);
        assert!(settings.enabled(), "a curva liga o eq");
        let mut eq = Processor::new(settings, 48_000.0);
        assert!(eq.is_active(), "a curva não é flat");
        let center = BAND_FREQS[0];
        let expected = f64::from(model.gains[0] + model.preamp_db);
        assert!(
            (eq.response_db(center) - expected).abs() < 0.75,
            "resposta em {center} Hz perto de {expected:+.1} dB"
        );
        // e o áudio segue a curva: o grave do HD 650 sobe audivelmente
        let mut low = sine(center, 0.5, 96_000, 48_000.0);
        eq.process_in_place(&mut low);
        let ratio_db =
            20.0 * (settled_rms(&low) / settled_rms(&sine(center, 0.5, 96_000, 48_000.0))).log10();
        assert!(
            (ratio_db - expected).abs() < 1.0,
            "o seno em {center} Hz mudou {ratio_db:+.1} dB, esperado {expected:+.1}"
        );
    }

    /// Ganhos e preamp seguram no teto de ±12 dB; banda fora da faixa não
    /// muda nada; preset e modelo desconhecidos voltam `None`.
    #[test]
    fn gains_clamp_and_unknown_slugs_are_none() {
        let settings = EqSettings::new()
            .with_band(0, 40.0)
            .with_band(9, 6.0)
            .with_preamp(-40.0);
        assert_eq!(settings.band(0), 12.0, "segura no teto");
        assert_eq!(settings.band(9), 0.0, "fora da faixa: 0");
        assert_eq!(settings.preamp_db(), -12.0, "preamp segura no piso");
        assert!(find_preset("não-existe").is_none());
        assert!(find_model("não-existe").is_none());
    }
}
