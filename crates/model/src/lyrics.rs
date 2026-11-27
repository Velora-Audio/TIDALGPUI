//! A letra de uma faixa: as linhas (com ou sem o carimbo de tempo do LRC)
//! e as marcas que a UI precisa — sincronizada, instrumental, provedora e
//! a direção de leitura.

use serde::{Deserialize, Serialize};

/// Uma linha da letra: quando começa e o que canta.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LyricsLine {
    /// O milissegundo em que a linha começa; `None` nas letras sem
    /// sincronia (a UI segue a música pelo relógio, não pelo carimbo).
    pub at_ms: Option<u32>,
    pub text: String,
}

/// A letra de uma faixa, de onde ela veio (TIDAL, LRCLIB).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lyrics {
    pub lines: Vec<LyricsLine>,
    /// Toda linha tem carimbo: o painel segue a música por ele.
    pub synced: bool,
    /// A fonte sabe que não há palavras (gravação instrumental): a UI
    /// mostra o estado vazio dela em vez de sumir com a aba.
    pub instrumental: bool,
    /// Quem forneceu a letra ("MUSIXMATCH", …), quando a fonte nomeia.
    pub provider: Option<String>,
    /// A letra se lê da direita para a esquerda (árabe, hebraico…).
    pub rtl: bool,
}
