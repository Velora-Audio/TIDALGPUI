//! Medidor adaptativo: a direção da qualidade da PRÓXIMA faixa a partir de
//! como a atual veio da rede.
//!
//! Porta a política do player web do TIDAL (shaka) para o nosso pipeline:
//! `KEEP 0.95` (uma taxa sustentada abaixo da que a faixa precisa pede um
//! passo ABAIXO), `UP 0.85` (folga para a faixa acima) depois de 2 janelas
//! seguidas, e stall (o anel secou com a carga ainda devendo) pede ABAIXO
//! na hora. O engine NÃO conhece a escada de qualidades do TIDAL: ele só
//! mede bytes/tempo e devolve [`SuggestedQuality`]; o app mapeia a direção
//! na escada (`Low < High < Lossless < HiResLossless`), nunca acima da
//! qualidade pedida pelo ouvinte e nunca abaixo de `Low`.
//!
//! Nosso pipeline baixa o arquivo inteiro (F2): a janela natural é a busca
//! da faixa inteira, e a taxa que ela "precisa" é o próprio fluxo medido
//! (bytes codificados ÷ duração). Janelas incrementais de 8 s continuam
//! aceitas (DASH busca por segmento), com o mesmo piso de 128 KiB e 8 s
//! para uma amostra valer. Como o download termina antes do som começar,
//! não há stall de rede dentro da faixa; o motor marca stall quando o anel
//! seca no meio com a decodificação ainda devendo — a direção para baixo é
//! a mesma. Documentado no relatório da tarefa.

/// Abaixo disso a amostra fala mais de montar a conexão do que da taxa
/// (o `minTotalBytes` do shaka).
pub const MIN_BYTES: u64 = 128 * 1024;
/// Uma busca ainda em curso só conta depois disso (o `switchInterval` de
/// 8 s do shaka): um soluço curto não muda a qualidade.
pub const SUSTAINED_US: u64 = 8_000_000;
/// A taxa que a faixa precisa menos a histerese: abaixo de `need / 0.95`
/// a qualidade desce (o `bandwidthDowngradeTarget` do shaka).
pub const KEEP_TARGET: f64 = 0.95;
/// Folga para a faixa de cima: sobe quando `bps * 0.85 >= need` (o
/// `bandwidthUpgradeTarget` do shaka).
pub const UP_TARGET: f64 = 0.85;
/// Janelas seguidas com folga antes de pedir o degrau acima: a conexão
/// precisa ter se recuperado por um tempo, não numa única faixa de sorte.
pub const UP_AFTER: u32 = 2;

/// A direção da qualidade da PRÓXIMA faixa. O engine é TIDAL-free: ele
/// não conhece a escada (`Low < High < Lossless < HiResLossless`); o app
/// aplica um degrau e segura nos limites da qualidade pedida.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SuggestedQuality {
    /// Um degrau abaixo (a conexão não sustenta a faixa atual).
    Down,
    /// Nada muda.
    Keep,
    /// Um degrau acima, se houver e se não passar da qualidade pedida.
    Up,
}

/// Uma janela de medida: o que a carga buscou/decodificou num intervalo.
///
/// Nosso pipeline baixa o arquivo inteiro: o motor fecha UMA janela por
/// faixa, com os bytes totais e o tempo total da busca (`finished`) — a
/// taxa de pico de um download em rajada não decide sozinha. O DASH, que
/// busca por segmento, pode alimentar janelas parciais de 8 s.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Window {
    /// Bytes vindos da rede na janela.
    pub bytes: u64,
    /// Tempo gasto na busca, pausas de rede incluídas.
    pub micros: u64,
    /// A busca da fonte terminou (a faixa inteira veio): dispensa os 8 s
    /// mínimos — uma faixa curta baixada inteira já diz a taxa.
    pub finished: bool,
    /// O anel secou com a carga ainda devendo: o som parou por rede/lento.
    pub stalled: bool,
}

impl Window {
    /// O anel secou esperando a rede: desce na hora.
    pub fn stall() -> Self {
        Self {
            stalled: true,
            ..Self::default()
        }
    }

    /// A taxa da janela em bits por segundo, quando ela diz o suficiente.
    fn bps(&self) -> Option<u64> {
        let enough = self.bytes >= MIN_BYTES && (self.finished || self.micros >= SUSTAINED_US);
        (enough && self.micros > 0).then(|| {
            let bps = u128::from(self.bytes) * 8 * 1_000_000 / u128::from(self.micros);
            u64::try_from(bps).unwrap_or(u64::MAX)
        })
    }
}

/// O medidor: compara a taxa medida com o que a faixa corrente precisa e
/// devolve a direção para a próxima. Mora na thread do motor; o app
/// resolve o manifesto seguinte com a direção aplicada.
#[derive(Clone, Debug)]
pub struct Meter {
    /// A taxa que a faixa medida precisa, em bits/s (bytes codificados da
    /// faixa ÷ duração) — o "baseline" da faixa inteira, para rajadas de
    /// download não oscilarem a sugestão.
    required_bps: u64,
    /// Janelas seguidas com folga para o degrau acima.
    room: u32,
    /// O streaming adaptável dos Ajustes: desligado, o medidor só observa
    /// (a qualidade pedida vale para toda faixa).
    enabled: bool,
}

impl Default for Meter {
    /// Ligado: o comportamento de sempre (sugerir degraus).
    fn default() -> Self {
        Self {
            required_bps: 0,
            room: 0,
            enabled: true,
        }
    }
}

impl Meter {
    /// Um medidor sem faixa: a primeira janela só registra a taxa.
    pub fn new() -> Self {
        Self::default()
    }

    /// Começa a medir uma faixa que precisa de `required_bps`. A contagem
    /// de folga ATRAVESSA faixas (duas seguidas para subir); só um Down ou
    /// um [`Self::reset`] a zera.
    pub fn begin(&mut self, required_bps: u64) {
        self.required_bps = required_bps;
    }

    /// Liga/desliga o streaming adaptável (os Ajustes mandam pelo motor):
    /// desligar zera a folga acumulada, para religar recomeçar do zero.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.room = 0;
        }
    }

    /// Se o medidor sugere degraus (o interruptor dos Ajustes).
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Zera as medidas (fila nova, parada): nenhuma medida antiga vale. A
    /// escolha do ouvinte (ligado/desligado) atravessa o reset.
    pub fn reset(&mut self) {
        let enabled = self.enabled;
        *self = Self::default();
        self.enabled = enabled;
    }

    /// A taxa que a faixa atual precisa, como o motor a mediu.
    pub fn required_bps(&self) -> u64 {
        self.required_bps
    }

    /// Toma uma janela. Devolve a direção quando ela MUDA (`None` = mantém).
    /// Desligado, só observa: nunca sugere (nem no stall).
    pub fn observe(&mut self, window: Window) -> Option<SuggestedQuality> {
        if !self.enabled {
            return None;
        }
        if window.stalled {
            self.room = 0;
            return Some(SuggestedQuality::Down);
        }
        let bps = window.bps()?;
        if self.required_bps == 0 {
            // Sem baseline (duração desconhecida): a primeira taxa vira a
            // referência; sem sugestão.
            self.required_bps = bps;
            return None;
        }
        if (bps as f64) * KEEP_TARGET < self.required_bps as f64 {
            self.room = 0;
            return Some(SuggestedQuality::Down);
        }
        if (bps as f64) * UP_TARGET >= self.required_bps as f64 {
            self.room += 1;
            if self.room >= UP_AFTER {
                self.room = 0;
                return Some(SuggestedQuality::Up);
            }
        } else {
            self.room = 0;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Uma janela de `seconds` a `kbps`.
    fn window(kbps: u64, seconds: u64) -> Window {
        Window {
            bytes: kbps * 1000 / 8 * seconds,
            micros: seconds * 1_000_000,
            finished: true,
            stalled: false,
        }
    }

    /// O que uma faixa Lossless pede, em bits/s (o número em si é do app;
    /// o medidor só compara a taxa medida com ele).
    const NEED: u64 = 1_000_000;

    #[test]
    fn meter_ignores_zero_duration_samples() {
        let mut meter = Meter::new();
        meter.begin(NEED);
        let zero = Window {
            bytes: 245_000,
            micros: 0,
            finished: true,
            stalled: false,
        };
        assert_eq!(meter.observe(zero), None);
        assert_eq!(meter.observe(zero), None, "sem taxa, sem folga contada");
        // 1 µs vale como taxa altíssima (saturada, sem NaN/overflow).
        let instant = Window { micros: 1, ..zero };
        assert_eq!(meter.observe(instant), None);
        assert_eq!(meter.observe(instant), Some(SuggestedQuality::Up));
    }

    #[test]
    fn adaptive_suggests_down_on_stall() {
        let mut meter = Meter::new();
        meter.begin(NEED);
        assert_eq!(meter.observe(Window::stall()), Some(SuggestedQuality::Down));
    }

    #[test]
    fn adaptive_up_after_two_windows() {
        let mut meter = Meter::new();
        meter.begin(NEED);
        // 2 Mbit/s: ~1,7× o que a faixa precisa (UP 0.85: 1/0.85 ≈ 1,18×).
        let fast = window(2_000, 8);
        assert_eq!(meter.observe(fast), None, "uma janela só não sobe");
        assert_eq!(meter.observe(fast), Some(SuggestedQuality::Up));
        // A contagem recomeça: mais uma janela não é um segundo Up.
        assert_eq!(meter.observe(fast), None);
        assert_eq!(meter.observe(fast), Some(SuggestedQuality::Up));
    }

    #[test]
    fn adaptive_steps_down_below_the_keep_target() {
        let mut meter = Meter::new();
        meter.begin(NEED);
        // 1,0 Mbit/s não segura: KEEP 0.95 pede ~1,053 Mbit/s.
        assert_eq!(
            meter.observe(window(1_000, 8)),
            Some(SuggestedQuality::Down)
        );
        // 1,1 Mbit/s segura (acima do KEEP, sem folga para o Up).
        assert_eq!(meter.observe(window(1_100, 8)), None);
    }

    #[test]
    fn adaptive_stall_restarts_the_up_streak() {
        let mut meter = Meter::new();
        meter.begin(NEED);
        let fast = window(2_000, 8);
        assert_eq!(meter.observe(fast), None);
        assert_eq!(meter.observe(Window::stall()), Some(SuggestedQuality::Down));
        assert_eq!(meter.observe(fast), None, "a sequência recomeçou");
        assert_eq!(meter.observe(fast), Some(SuggestedQuality::Up));
    }

    /// (T34) Desligado, o medidor nunca sugere — nem no stall, nem com
    /// folga para subir; religar recomeça a contagem do zero.
    #[test]
    fn adaptive_disabled_suggests_nothing() {
        let mut meter = Meter::new();
        assert!(meter.enabled(), "nasce ligado");
        meter.begin(NEED);
        let fast = window(2_000, 8);
        meter.set_enabled(false);
        assert!(!meter.enabled());
        assert_eq!(meter.observe(Window::stall()), None);
        assert_eq!(meter.observe(fast), None);
        assert_eq!(meter.observe(fast), None, "sem folga acumulada");
        meter.set_enabled(true);
        assert_eq!(meter.observe(fast), None, "recomeça do zero");
        assert_eq!(meter.observe(fast), Some(SuggestedQuality::Up));
    }

    /// (T34) O reset zera as medidas, mas a escolha do ouvinte atravessa.
    #[test]
    fn adaptive_reset_keeps_enabled_choice() {
        let mut meter = Meter::new();
        meter.set_enabled(false);
        meter.reset();
        assert!(!meter.enabled(), "o reset não religa");
        meter.begin(NEED);
        assert_eq!(meter.observe(Window::stall()), None);
    }

    #[test]
    fn adaptive_short_or_small_windows_change_nothing() {
        let mut meter = Meter::new();
        meter.begin(NEED);
        // Menos de 128 KiB: só diz da conexão, não da taxa.
        assert_eq!(
            meter.observe(Window {
                bytes: 64 * 1024,
                micros: 8_000_000,
                finished: false,
                stalled: false,
            }),
            None
        );
        // Menos de 8 s e ainda não terminou: não é sustentada.
        assert_eq!(
            meter.observe(Window {
                bytes: 400_000,
                micros: 5_000_000,
                finished: false,
                stalled: false,
            }),
            None
        );
        // 8 s sustentados valem.
        assert_eq!(
            meter.observe(Window {
                bytes: 640_000,
                micros: 8_000_000,
                finished: false,
                stalled: false,
            }),
            Some(SuggestedQuality::Down)
        );
    }
}
