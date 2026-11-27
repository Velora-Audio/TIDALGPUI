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
}

impl StreamParams {
    /// Bytes de um frame: todos os canais de uma amostra, intercalados.
    pub fn frame_size(&self) -> usize {
        self.channels as usize * self.format.bytes_per_sample()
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

/// Saída de áudio push: o dono do objeto empurra blocos inteiros.
///
/// Ciclo de vida:
/// - `start` abre o fluxo com o formato dado (um novo `start` troca o formato
///   em execução);
/// - `pause` **drena e libera** o dispositivo: o relógio para e
///   [`Output::played_frames`] não avança enquanto parado;
/// - `resume` reabre o dispositivo **sem zerar** `played_frames`;
/// - `stop` encerra o fluxo.
pub trait Output: Send {
    /// Abre (ou reabre) o fluxo com esses parâmetros.
    fn start(&mut self, params: &StreamParams) -> Result<(), OutputError>;
    /// Entrega um bloco de PCM no formato do fluxo ativo.
    fn write(&mut self, buf: &PcmBuffer) -> Result<(), OutputError>;
    /// Drena e libera o dispositivo; `played_frames` congela até o `resume`.
    fn pause(&mut self) -> Result<(), OutputError>;
    /// Reabre o dispositivo sem zerar `played_frames`.
    fn resume(&mut self) -> Result<(), OutputError>;
    /// Encerra o fluxo.
    fn stop(&mut self) -> Result<(), OutputError>;
    /// Frames de áudio já entregues a esta saída.
    fn played_frames(&self) -> u64;
}

/// Fábrica de saídas: abre o dispositivo padrão da plataforma.
pub trait OutputFactory: Send + Sync {
    /// Abre uma nova saída.
    fn open(&self) -> Result<Box<dyn Output>, OutputError>;
    /// Nome curto da implementação (ex.: `"alsa"`, `"fake"`).
    fn name(&self) -> &'static str;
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
