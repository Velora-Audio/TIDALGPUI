use serde::{Deserialize, Serialize};

/// Uma página de uma lista do TIDAL. O `limit` é a janela que o TIDAL
/// respondeu (a pedida, quando a resposta não traz) e não a contagem de
/// `items`: entradas filtradas (vídeos, por ora) deixam a lista menor que
/// a janela. O `scanned` é a contagem dessas entradas brutas, antes do
/// filtro: é ele que diz se a janela veio cheia.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub offset: u32,
    pub limit: u32,
    pub total: u32,
    #[serde(default)]
    pub scanned: u32,
}

impl<T> Page<T> {
    pub fn empty() -> Self {
        Self {
            items: Vec::new(),
            offset: 0,
            limit: 0,
            total: 0,
            scanned: 0,
        }
    }

    /// Há mais páginas: a janela pedida (`offset` + `limit`) não alcançou
    /// o `total`. Em u64, para `offset` perto do teto não virar overflow.
    pub fn has_more(&self) -> bool {
        u64::from(self.offset) + u64::from(self.limit) < u64::from(self.total)
    }

    /// O `offset` da página seguinte: o fim da janela atual (satura no
    /// teto do `u32`).
    pub fn next_offset(&self) -> u32 {
        self.offset.saturating_add(self.limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_has_more() {
        let page = Page {
            items: vec![1, 2],
            offset: 0,
            limit: 2,
            total: 3,
            scanned: 2,
        };
        assert!(page.has_more());

        let page = Page {
            items: vec![1, 2],
            offset: 0,
            limit: 2,
            total: 2,
            scanned: 2,
        };
        assert!(!page.has_more());
    }

    #[test]
    fn page_with_filtered_items_uses_window() {
        // A lista veio com 1 faixa e 1 vídeo filtrado: a janela respondida
        // foi 2 de 2 — não a contagem de itens.
        let page = Page {
            items: vec![1],
            offset: 0,
            limit: 2,
            total: 2,
            scanned: 2,
        };
        assert!(!page.has_more());
        assert_eq!(page.next_offset(), 2);

        let page = Page {
            items: vec![1],
            offset: 0,
            limit: 2,
            total: 5,
            scanned: 2,
        };
        assert!(page.has_more());
    }

    #[test]
    fn page_arithmetic_never_overflows() {
        let page: Page<u32> = Page {
            items: vec![],
            offset: u32::MAX,
            limit: 1,
            total: u32::MAX,
            scanned: 0,
        };
        assert!(!page.has_more());
        assert_eq!(page.next_offset(), u32::MAX);
    }
}
