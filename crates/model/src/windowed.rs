use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// O que uma visão da lista precisa: já está tudo conhecido, ou falta esta
/// janela (que já ficou registrada como pedida).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WindowNeed {
    /// Todo o intervalo `[offset, offset + limit)` está conhecido.
    Ready(u32),
    /// Falta a janela `offset..offset + limit`, que já foi pedida.
    Missing(u32, u32),
}

/// Uma lista longa conhecida por janelas, para o scroll fundo de listas com
/// milhares de faixas. Sem I/O: quem chama pede as janelas que faltam e as
/// devolve em `absorb`.
///
/// As janelas são guardadas por `offset` (chave = posição do primeiro item),
/// e janelas vizinhas fundem quando ficam contíguas. Uma janela nunca
/// sobrescreve itens já conhecidos.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowedList<T> {
    /// Janelas conhecidas, por offset do primeiro item. Contíguas já estão
    /// fundidas.
    windows: BTreeMap<u32, Vec<T>>,
    /// Janelas pedidas e ainda não absorvidas (`offset` e `limit`).
    pending: BTreeMap<u32, u32>,
    total: u32,
}

impl<T> Default for WindowedList<T> {
    fn default() -> Self {
        Self {
            windows: BTreeMap::new(),
            pending: BTreeMap::new(),
            total: 0,
        }
    }
}

impl<T> WindowedList<T> {
    pub fn new() -> Self {
        Self::default()
    }

    /// O total de itens da lista (o maior total já visto).
    pub fn total(&self) -> u32 {
        self.total
    }

    /// As janelas conhecidas (offset do primeiro item → itens), já fundidas.
    pub fn windows(&self) -> &BTreeMap<u32, Vec<T>> {
        &self.windows
    }

    /// Quantas janelas estão pedidas e ainda não chegaram.
    pub fn pending(&self) -> usize {
        self.pending.len()
    }

    /// O item no índice global, ou `None` se ele ainda não é conhecido
    /// (buraco) ou está fora da lista.
    pub fn item_at(&self, index: usize) -> Option<&T> {
        let index = u32::try_from(index).ok()?;
        let (start, items) = self.windows.range(..=index).next_back()?;
        let relative = index - start;
        items.get(usize::try_from(relative).ok()?)
    }

    /// A visão `[offset, offset + limit)` está toda conhecida? Se não,
    /// devolve a janela a pedir — e a registra como pedida, para a mesma
    /// visão pedida de novo (antes da resposta) não duplicar o pedido nem
    /// a entrada na fila.
    pub fn window_at(&mut self, offset: u32, limit: u32) -> WindowNeed {
        if self.is_known(offset, limit) {
            return WindowNeed::Ready(offset);
        }
        let end = offset.saturating_add(limit);
        // Já há um pedido que cobre esta visão inteira: não pede outra vez.
        let covered = self
            .pending
            .iter()
            .any(|(&start, &len)| start <= offset && start.saturating_add(len) >= end);
        if covered {
            return WindowNeed::Missing(offset, limit);
        }
        match self.pending.get_mut(&offset) {
            // O mesmo offset com um limite menor: a visão maior manda.
            Some(len) if *len >= limit => {}
            Some(len) => *len = limit,
            None => {
                self.pending.insert(offset, limit);
            }
        }
        WindowNeed::Missing(offset, limit)
    }

    /// Insere a janela `offset..offset + items.len()` e funde com as janelas
    /// que ficaram contíguas. Itens já conhecidos nunca são sobrescritos; o
    /// total fica com o maior entre o antigo e o novo.
    pub fn absorb(&mut self, offset: u32, items: Vec<T>, total: u32) {
        self.total = self.total.max(total);
        self.pending.clear();

        let mut start = offset;
        let mut items = items;
        self.merge_into(&mut start, &mut items);

        if items.is_empty() {
            return;
        }

        // Funde com a janela seguinte, esta à esquerda, até não haver mais
        // contiguidade.
        let end = start.saturating_add(items.len() as u32);
        let mut cursor = end;
        while let Some(len) = self.windows.get(&cursor).map(Vec::len) {
            let mut next = self.windows.remove(&cursor).unwrap_or_default();
            items.append(&mut next);
            cursor = cursor.saturating_add(len as u32);
        }

        self.windows.insert(start, items);
    }

    /// Funde as janelas que terminam no início da nova (ou a sobrepõem),
    /// mantendo os itens já conhecidos.
    fn merge_into(&mut self, start: &mut u32, items: &mut Vec<T>) {
        while let Some((&other_start, other_len)) = self
            .windows
            .range(..=*start)
            .next_back()
            .map(|(k, v)| (k, v.len()))
        {
            let other_end = other_start.saturating_add(other_len as u32);
            if other_end < *start {
                break;
            }
            let mut other = self.windows.remove(&other_start).unwrap_or_default();
            if other_start == *start {
                // Mesmo começo: o conhecido vence.
                *items = other;
                return;
            }
            // `from` é onde a nova começa dentro da antiga (<= other_len,
            // senão o laço quebraria antes).
            let from = usize::try_from(*start - other_start).unwrap_or(usize::MAX);
            if from >= other_len {
                // A nova começa exatamente no fim da antiga (contíguas,
                // inclusive depois de uma janela já fundida): anexa tudo.
                other.append(items);
                *items = other;
                *start = other_start;
                continue;
            }
            // A nova começa dentro da antiga: só os itens depois do fim do
            // que já se conhece são novos (o conhecido nunca é sobrescrito).
            let skip = (other_len - from).min(items.len());
            other.extend(items.drain(skip..));
            *items = other;
            *start = other_start;
        }
    }

    /// A visão vazia (`limit == 0`) é considerada pronta.
    fn is_known(&self, offset: u32, limit: u32) -> bool {
        if limit == 0 {
            return true;
        }
        let end = offset.saturating_add(limit);
        // Parte da visão além da lista não tem item a conhecer.
        self.covered_until(offset) >= end.min(self.total.max(offset))
    }

    /// Até onde o conhecido é contíguo a partir de `offset` (exclusive).
    fn covered_until(&self, offset: u32) -> u32 {
        let mut covered = offset;
        loop {
            let Some((&start, items)) = self.windows.range(..=covered).next_back() else {
                return covered;
            };
            let end = start.saturating_add(items.len() as u32);
            if end <= covered {
                return covered;
            }
            covered = end;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_absorbs_neighbors() {
        let mut list: WindowedList<u32> = WindowedList::new();
        list.absorb(0, (0..100).collect(), 300);
        list.absorb(200, (200..300).collect(), 300);
        // Buraco entre 100 e 200: duas janelas separadas.
        assert_eq!(list.windows.len(), 2);
        assert_eq!(list.item_at(150), None);

        list.absorb(100, (100..200).collect(), 300);
        // A janela do meio funde as duas vizinhas numa só.
        assert_eq!(list.windows.len(), 1);
        assert_eq!(list.item_at(0), Some(&0));
        assert_eq!(list.item_at(199), Some(&199));
        assert_eq!(list.item_at(200), Some(&200));
        assert_eq!(list.total(), 300);
    }

    #[test]
    fn window_no_overlap_no_gap() {
        // Janelas contíguas (0-99 e 100-199) fundem sem buraco.
        let mut list: WindowedList<u32> = WindowedList::new();
        list.absorb(0, (0..100).collect(), 200);
        list.absorb(100, (100..200).collect(), 200);
        assert_eq!(list.windows.len(), 1);
        assert_eq!(list.item_at(99), Some(&99));
        assert_eq!(list.item_at(100), Some(&100));

        // Com buraco no meio, não funde — cada janela fica no lugar.
        let mut gapped: WindowedList<u32> = WindowedList::new();
        gapped.absorb(0, (0..100).collect(), 400);
        gapped.absorb(120, (120..220).collect(), 400);
        assert_eq!(gapped.windows.len(), 2);
        assert_eq!(gapped.item_at(100), None);
        assert_eq!(gapped.item_at(110), None);
        assert_eq!(gapped.item_at(119), None);
        assert_eq!(gapped.item_at(120), Some(&120));
    }

    #[test]
    fn window_at_does_not_duplicate_requests() {
        let mut list: WindowedList<u32> = WindowedList::new();
        list.absorb(0, (0..100).collect(), 500);

        // Fora da janela conhecida: pede uma vez…
        assert_eq!(list.window_at(100, 100), WindowNeed::Missing(100, 100));
        // …e o mesmo pedido repetido (a resposta ainda não chegou) não vira
        // outro pedido nem outro item na fila.
        assert_eq!(list.window_at(100, 100), WindowNeed::Missing(100, 100));
        assert!(matches!(
            list.window_at(120, 50),
            WindowNeed::Missing(120, 50)
        ));
        assert_eq!(list.pending(), 1);

        // Depois da absorção a mesma janela está pronta, sem novo pedido.
        list.absorb(100, (100..200).collect(), 500);
        assert_eq!(list.window_at(100, 100), WindowNeed::Ready(100));
        assert_eq!(list.pending(), 0);
    }

    #[test]
    fn window_at_requests_covering_windows() {
        let mut list: WindowedList<u32> = WindowedList::new();
        list.absorb(0, (0..100).collect(), 500);
        list.absorb(200, (200..300).collect(), 500);

        // A visão [50, 150) cruza duas janelas sem buraco visível fora do
        // conhecido? [100, 200) não está: precisa do pedido inteiro.
        assert_eq!(list.window_at(50, 100), WindowNeed::Missing(50, 100));
        // A visão [50, 150) depois de absorver a janela do meio é pronta.
        list.absorb(100, (100..200).collect(), 500);
        assert_eq!(list.window_at(50, 100), WindowNeed::Ready(50));

        // A visão inteira dentro de uma janela conhecida é pronta e não pede
        // nada.
        assert_eq!(list.window_at(210, 40), WindowNeed::Ready(210));
        assert_eq!(list.pending(), 0);
    }

    #[test]
    fn window_item_at_prefix() {
        let mut list: WindowedList<u32> = WindowedList::new();
        assert_eq!(list.item_at(0), None);

        list.absorb(0, vec![10, 11, 12], 3);
        assert_eq!(list.item_at(0), Some(&10));
        assert_eq!(list.item_at(2), Some(&12));
        // Índice fora: None, nunca pânico.
        assert_eq!(list.item_at(3), None);
        assert_eq!(list.item_at(usize::MAX), None);
    }

    #[test]
    fn window_total() {
        let mut list: WindowedList<u32> = WindowedList::new();
        assert_eq!(list.total(), 0);

        list.absorb(0, (0..10).collect(), 50);
        assert_eq!(list.total(), 50);

        // Respostas discordantes: fica o maior total, nunca some.
        list.absorb(10, (10..20).collect(), 40);
        assert_eq!(list.total(), 50);
        list.absorb(20, (20..30).collect(), 60);
        assert_eq!(list.total(), 60);
    }

    #[test]
    fn window_absorbs_after_merged_prefix() {
        // Janelas alinhadas de 100 que vão fundindo: a terceira começa
        // exatamente no fim da janela fundida [0,200) — tem que anexar, não
        // descartar (scroll fundo numa lista de milhares de faixas).
        let mut list: WindowedList<u32> = WindowedList::new();
        list.absorb(0, (0..100).collect(), 300);
        list.absorb(100, (100..200).collect(), 300);
        assert_eq!(list.windows().len(), 1, "as duas primeiras fundiram");
        list.absorb(200, (200..300).collect(), 300);
        assert_eq!(list.windows().len(), 1, "a terceira fundiu também");
        assert_eq!(list.item_at(199), Some(&199));
        assert_eq!(list.item_at(200), Some(&200));
        assert_eq!(list.item_at(250), Some(&250));
        assert_eq!(list.item_at(299), Some(&299));
        assert_eq!(list.total(), 300);
    }

    #[test]
    fn window_absorb_overlap_keeps_only_the_new_tail() {
        // A nova começa DENTRO da antiga e passa do fim dela: só o rabo
        // novo entra; o conhecido não é sobrescrito.
        let mut list: WindowedList<u32> = WindowedList::new();
        list.absorb(0, (0..100).collect(), 200);
        list.absorb(50, (50..150).collect(), 200);
        assert_eq!(list.windows().len(), 1);
        assert_eq!(list.item_at(49), Some(&49));
        assert_eq!(list.item_at(50), Some(&50), "o conhecido vence");
        assert_eq!(list.item_at(120), Some(&120), "o rabo novo entrou");
        assert_eq!(list.item_at(149), Some(&149));
        // Nova entièrement dentro da conhecida: nada muda.
        list.absorb(60, (1000..1050).collect(), 200);
        assert_eq!(list.item_at(60), Some(&60), "não sobrescreve o conhecido");
        assert_eq!(list.item_at(120), Some(&120));
    }

    #[test]
    fn window_absorb_never_overwrites_known_items() {
        let mut list: WindowedList<u32> = WindowedList::new();
        list.absorb(0, (0..100).collect(), 200);
        // Repetição da mesma janela com outros itens: os conhecidos vencem.
        list.absorb(0, (1000..1100).collect(), 200);
        assert_eq!(list.item_at(0), Some(&0));
        assert_eq!(list.item_at(99), Some(&99));
    }
}
