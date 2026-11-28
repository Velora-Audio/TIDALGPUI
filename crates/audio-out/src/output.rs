//! Contratos de saída de áudio: tipos PCM e traits de push.
//!
//! O dono do fluxo (o motor) possuí um `Box<dyn Output>` e empurra blocos
//! prontos (`PcmBuffer`); nada aqui conhece TIDAL, rede ou decodificação —
//! este crate é só a porta de saída de áudio.

use std::fmt;

/// Amostragem que a saída aceita.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PcmFormat {
    /// Sinal de 16 bits, little-endian.
    S16Le,
    /// Sinal de 32 bits, little-endian.
    S32Le,
}

impl PcmFormat {
    /// Bytes por amostra (de um canal).
    pub fn bytes_per_sample(self) -> usize {
        match self {
            PcmFormat::S16Le => 2,
            PcmFormat::S32Le => 4,
        }
    }
}

/// Formato negociado de um fluxo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamParams {
    /// Taxa de amostragem em Hz (ex.: 44_100).
    pub sample_rate: u32,
    /// Canais intercalados (ex.: 2 para estéreo).
    pub channels: u16,
    /// Codificação das amostras.
    pub format: PcmFormat,
    /// Largura do container das amostras (16 ou 32), coerente com `format`
    /// (`S16Le` → 16, `S32Le` → 32).
    pub bits: u8,
    /// Bits válidos por amostra: 16 para `S16Le`; 16..=32 para `S32Le`
    /// (24 para o hi-res do TIDAL, com os bits válidos no topo, como o
    /// decodificador entrega). A saída exclusiva lê daqui a profundidade
    /// da música.
    pub valid_bits: u8,
}

impl StreamParams {
    /// Parâmetros com a profundidade padrão do container (`S16Le` → 16/16,
    /// `S32Le` → 32/32). Quem conhece a profundidade real (o decodificador)
    /// preenche `bits`/`valid_bits` à mão.
    pub fn new(sample_rate: u32, channels: u16, format: PcmFormat) -> Self {
        let (bits, valid_bits) = match format {
            PcmFormat::S16Le => (16, 16),
            PcmFormat::S32Le => (32, 32),
        };
        Self {
            sample_rate,
            channels,
            format,
            bits,
            valid_bits,
        }
    }

    /// Bytes de um frame: todos os canais de uma amostra, intercalados.
    pub fn frame_size(&self) -> usize {
        self.channels as usize * self.format.bytes_per_sample()
    }
}

impl Default for StreamParams {
    /// S16 estéreo a 44,1 kHz — o chão comum da F2.
    fn default() -> Self {
        Self::new(44_100, 2, PcmFormat::S16Le)
    }
}

/// Bloco de PCM intercalado, little-endian, no formato declarado em `params`.
///
/// `Debug` nunca mostra os bytes — só o formato e o tamanho (PCM não é log).
#[derive(Clone)]
pub struct PcmBuffer {
    /// Formato das amostras deste bloco.
    pub params: StreamParams,
    /// Amostras intercaladas, little-endian.
    pub bytes: Vec<u8>,
}

impl fmt::Debug for PcmBuffer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PcmBuffer")
            .field("params", &self.params)
            .field("bytes", &format_args!("{} bytes", self.bytes.len()))
            .finish()
    }
}

/// Ajustes da saída, fixados quando a fábrica é montada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutputOptions {
    /// Tamanho pedido para o buffer do dispositivo, em ms (o hardware pode
    /// arredondar). Quem monta as opções valida a faixa.
    pub buffer_ms: u32,
    /// Se o `pause` solta o dispositivo exclusivo (e a reserva dele). A saída
    /// compartilhada sempre fecha ao pausar: quem divide a placa é o servidor.
    pub release_on_pause: bool,
}

impl Default for OutputOptions {
    /// 100 ms, soltando a placa na pausa.
    fn default() -> Self {
        Self {
            buffer_ms: 100,
            release_on_pause: true,
        }
    }
}

/// Saída de áudio push: o dono do objeto empurra blocos inteiros.
///
/// Ciclo de vida:
/// - `start` abre o fluxo com o formato dado (um novo `start` troca o formato
///   em execução);
/// - `pause` **drena** e, salvo [`OutputOptions::release_on_pause`] desligado
///   na saída exclusiva, **libera** o dispositivo: o relógio para e
///   [`Output::played_frames`] não avança enquanto parado;
/// - `resume` retoma (reabrindo se preciso) **sem zerar** `played_frames`;
/// - `stop` encerra o fluxo.
pub trait Output: Send {
    /// Abre (ou reabre) o fluxo com esses parâmetros.
    fn start(&mut self, params: &StreamParams) -> Result<(), OutputError>;
    /// Entrega um bloco de PCM no formato do fluxo ativo.
    fn write(&mut self, buf: &PcmBuffer) -> Result<(), OutputError>;
    /// Drena (e libera, conforme as opções) o dispositivo; `played_frames`
    /// congela até o `resume`.
    fn pause(&mut self) -> Result<(), OutputError>;
    /// Retoma o dispositivo sem zerar `played_frames`.
    fn resume(&mut self) -> Result<(), OutputError>;
    /// Encerra o fluxo.
    fn stop(&mut self) -> Result<(), OutputError>;
    /// Frames de áudio já entregues a esta saída.
    fn played_frames(&self) -> u64;
    /// Entrega o ganho do jogador (0.0–1.0) ao controle de volume do próprio
    /// dispositivo. `true`: o dispositivo cuida do volume e quem chama deve
    /// mandar as amostras intactas. `false` (o padrão): não há controle, e o
    /// volume é por conta de quem chama. Vale perguntar de novo a cada
    /// `start` e `resume`.
    fn set_volume(&mut self, _gain: f64) -> bool {
        false
    }
}

/// Fábrica de saídas: abre o dispositivo padrão da plataforma.
pub trait OutputFactory: Send + Sync {
    /// Abre uma nova saída.
    fn open(&self) -> Result<Box<dyn Output>, OutputError>;
    /// Nome curto da implementação (ex.: `"alsa"`, `"fake"`).
    fn name(&self) -> &'static str;
}

/// Motivo tipado de um fallback para a saída compartilhada: o exclusivo
/// recusou, e a saída compartilhada assume com este motivo (o seletor de
/// dispositivo da Task 6 o mostra no status em vez de ficar mudo).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FallbackReason {
    /// Outro app ou o servidor de som segura o dispositivo.
    InUse,
    /// Sem permissão (grupo `audio`, sandbox).
    NotAllowed,
    /// O dispositivo sumiu.
    NoDevice,
    /// O dispositivo não toma o formato da faixa.
    Unsupported,
}

/// Erro da saída de áudio. Nunca carrega bytes de PCM — só uma mensagem curta
/// de diagnóstico (nem dados de áudio, nem segredos).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OutputError {
    /// Dispositivo indisponível (ocupado, ausente, sem permissão).
    #[error("dispositivo de áudio indisponível: {0}")]
    Unavailable(String),
    /// Falha de operação no dispositivo aberto.
    #[error("erro no dispositivo de áudio: {0}")]
    Failed(String),
    /// O dispositivo está em uso por outro programa ou pelo servidor de som.
    #[error("dispositivo de áudio em uso: {0}")]
    InUse(String),
    /// Sem permissão para abrir o dispositivo diretamente.
    #[error("sem permissão para o dispositivo de áudio: {0}")]
    NotAllowed(String),
    /// O dispositivo sumiu.
    #[error("dispositivo de áudio ausente: {0}")]
    NoDevice(String),
    /// O dispositivo não toma o formato da faixa.
    #[error("formato sem suporte no dispositivo de áudio: {0}")]
    Unsupported(String),
    /// A saída exclusiva recusou; a compartilhada assume com este motivo.
    #[error("saída exclusiva recusada ({reason:?}): {message}")]
    Fallback {
        reason: FallbackReason,
        message: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pcm_buffer_debug_hides_bytes() {
        let params = StreamParams {
            sample_rate: 44_100,
            channels: 2,
            format: PcmFormat::S16Le,
            bits: 16,
            valid_bits: 16,
        };
        let buffer = PcmBuffer {
            params,
            bytes: [0xDE; 64].to_vec(),
        };
        let texto = format!("{buffer:?}");
        assert!(!texto.contains("222"), "byte 222 (0xDE) vazou em {texto:?}");
        assert!(!texto.contains("0xde"), "byte em hex vazou em {texto:?}");
        assert!(texto.contains("64"), "tamanho deveria aparecer: {texto:?}");
    }
}
