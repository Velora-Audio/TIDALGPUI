//! Anel de PCM: o que decodificou e ainda não coube na saída.
//!
//! Capacidade fixa de 3 s conforme os [`StreamParams`]: cheio, o bloco é
//! descartado e contado como `overflow` — o anel nunca bloqueia quem
//! empurra. Erros nunca carregam bytes de PCM.

use audio_out::StreamParams;

/// Erro do anel: o bloco não coube (ou não é PCM válido do formato).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RingError {
    /// O anel está cheio: o bloco foi descartado e contado em `overflow`.
    #[error("anel de PCM cheio: bloco descartado")]
    Overflow,
    /// O bloco não é um múltiplo do frame do formato do anel.
    #[error("bloco de PCM não é múltiplo do frame")]
    BadChunk,
}

/// Anel de PCM de 3 s, na ordem em que chegou.
pub struct PcmRing {
    params: StreamParams,
    /// Bytes em ordem de chegada, a partir de `head`.
    data: Vec<u8>,
    /// Onde os bytes ainda não lidos começam.
    head: usize,
    /// Capacidade em bytes (3 s de frames).
    capacity: usize,
    /// Quantos blocos já foram descartados por falta de espaço.
    overflow_count: u64,
}

impl PcmRing {
    /// Anel de 3 s para o formato dado.
    pub fn new(params: StreamParams) -> Self {
        Self {
            capacity: 3 * params.sample_rate as usize * params.frame_size(),
            params,
            data: Vec::new(),
            head: 0,
            overflow_count: 0,
        }
    }

    /// Formato do PCM que o anel guarda.
    pub fn params(&self) -> StreamParams {
        self.params
    }

    /// Frames que cabem no anel (3 s).
    pub fn capacity_frames(&self) -> usize {
        self.capacity / self.params.frame_size()
    }

    /// Frames guardados agora.
    pub fn buffered_frames(&self) -> usize {
        (self.data.len() - self.head) / self.params.frame_size()
    }

    /// Blocos descartados por falta de espaço desde a criação.
    pub fn overflow(&self) -> u64 {
        self.overflow_count
    }

    /// Guarda um bloco inteiro; cheio, descarta, conta e devolve `Overflow`.
    ///
    /// O bloco é aceito ou descartado por inteiro — nunca pela metade.
    pub fn push(&mut self, pcm: &[u8]) -> Result<(), RingError> {
        let frame_size = self.params.frame_size();
        if frame_size == 0 || !pcm.len().is_multiple_of(frame_size) {
            return Err(RingError::BadChunk);
        }
        if self.data.len() - self.head + pcm.len() > self.capacity {
            self.overflow_count += 1;
            return Err(RingError::Overflow);
        }
        if self.head > 0 {
            self.data.drain(..self.head);
            self.head = 0;
        }
        self.data.extend_from_slice(pcm);
        Ok(())
    }

    /// Move tudo que está no anel para o fim de `out`; devolve os bytes.
    pub fn pop(&mut self, out: &mut Vec<u8>) -> usize {
        let bytes = self.data.len() - self.head;
        out.extend_from_slice(&self.data[self.head..]);
        self.data.clear();
        self.head = 0;
        bytes
    }

    /// Copia até `out.len()` bytes do começo do anel (sem remover a ordem do
    /// resto); devolve os bytes copiados. Para buffers de tamanho fixo.
    pub fn fill(&mut self, out: &mut [u8]) -> usize {
        let available = self.data.len() - self.head;
        let take = available.min(out.len());
        out[..take].copy_from_slice(&self.data[self.head..self.head + take]);
        self.head += take;
        if self.head >= self.data.len() {
            self.data.clear();
            self.head = 0;
        }
        take
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_out::PcmFormat;

    fn params() -> StreamParams {
        StreamParams {
            sample_rate: 44_100,
            channels: 2,
            format: PcmFormat::S16Le,
            bits: 16,
            valid_bits: 16,
        }
    }

    /// Um chunk de ~100 ms no formato do anel.
    fn chunk(frames: usize) -> Vec<u8> {
        vec![0x11; frames * params().frame_size()]
    }

    #[test]
    fn ring_overflows_and_recovers() {
        let mut ring = PcmRing::new(params());
        assert_eq!(ring.capacity_frames(), 3 * 44_100);
        assert_eq!(ring.buffered_frames(), 0);

        // Enche: 30 chunks de ~100 ms = os 3 s de capacidade.
        for _ in 0..30 {
            ring.push(&chunk(4_410)).expect("cabe");
        }
        assert_eq!(ring.buffered_frames(), 132_300);
        assert_eq!(ring.overflow(), 0);

        // Além da capacidade: descarta, conta e nada entra.
        assert!(ring.push(&chunk(4_410)).is_err());
        assert_eq!(ring.overflow(), 1);
        assert_eq!(ring.buffered_frames(), 132_300);

        // Esvazia e volta a aceitar; o contador persiste.
        let mut out = Vec::new();
        let popped = ring.pop(&mut out);
        assert_eq!(popped, 132_300 * 4);
        assert_eq!(out.len(), 132_300 * 4);
        assert_eq!(ring.buffered_frames(), 0);
        ring.push(&chunk(4_410)).expect("aceita de novo");
        assert_eq!(ring.buffered_frames(), 4_410);
        assert_eq!(ring.overflow(), 1);

        // `fill` puxa no máximo o que o buffer pede, na ordem.
        let mut small = [0u8; 8];
        assert_eq!(ring.fill(&mut small), 8);
        assert_eq!(ring.buffered_frames(), 4_410 - 2);
        let mut rest = Vec::new();
        assert_eq!(ring.pop(&mut rest), (4_410 - 2) * 4);
    }
}
