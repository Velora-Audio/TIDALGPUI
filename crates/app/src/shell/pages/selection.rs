//! A seleção múltipla das tabelas de faixas (a1 §14: clique escolhe uma
//! linha, Shift estende, Ctrl alterna).
//!
//! A seleção guarda a posição das linhas na LISTA da fonte (não na vista):
//! o filtro e a ordem mudam o que se vê, mas a faixa escolhida continua a
//! mesma. O intervalo do Shift, o Ctrl+A e as setas, porém, andam pela
//! ordem EXIBIDA, que a tabela entrega em `order` (as posições da lista na
//! ordem da vista, sem os títulos de volume).

use std::collections::BTreeSet;

#[cfg(test)]
mod tests;

/// As linhas escolhidas e o âncora do Shift.
#[derive(Debug, Clone, Default)]
pub struct Selection {
    picked: BTreeSet<usize>,
    /// De onde o Shift estende: o último clique simples ou Ctrl.
    anchor: Option<usize>,
    /// A ponta que as setas movem.
    cursor: Option<usize>,
}

impl Selection {
    /// Clique simples: só essa linha.
    pub fn only(&mut self, source: usize) {
        self.picked.clear();
        self.picked.insert(source);
        self.anchor = Some(source);
        self.cursor = Some(source);
    }

    /// Ctrl+clique: liga ou desliga a linha e a faz âncora.
    pub fn toggle(&mut self, source: usize) {
        if !self.picked.remove(&source) {
            self.picked.insert(source);
        }
        self.anchor = Some(source);
        self.cursor = Some(source);
    }

    /// Shift+clique: do âncora até `to`, na ordem exibida. Sem âncora
    /// visível (nenhuma escolha, ou a filtrada fora), vale o clique simples.
    pub fn range(&mut self, order: &[usize], to: usize) {
        let position = |source: usize| order.iter().position(|row| *row == source);
        let (Some(anchor), Some(end)) = (self.anchor.and_then(position), position(to)) else {
            return self.only(to);
        };
        let (first, last) = (anchor.min(end), anchor.max(end));
        self.picked = order[first..=last].iter().copied().collect();
        self.cursor = Some(to);
    }

    /// Ctrl+A: tudo o que a vista mostra.
    pub fn all(&mut self, order: &[usize]) {
        self.picked = order.iter().copied().collect();
        self.anchor = order.first().copied();
        self.cursor = order.last().copied();
    }

    /// ↑/↓: move a ponta `delta` linhas pela ordem exibida; com `extend`
    /// (Shift) a escolha vai do âncora até ela, senão fica só nela. Sem
    /// ponta ainda, a seta escolhe a primeira (↓) ou a última (↑) linha.
    pub fn step(&mut self, order: &[usize], delta: isize, extend: bool) {
        if order.is_empty() {
            return;
        }
        let current = self
            .cursor
            .and_then(|cursor| order.iter().position(|row| *row == cursor));
        let target = match current {
            Some(position) => position.saturating_add_signed(delta).min(order.len() - 1),
            None if delta < 0 => order.len() - 1,
            None => 0,
        };
        let source = order[target];
        if extend {
            self.range(order, source);
        } else {
            self.only(source);
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn contains(&self, source: usize) -> bool {
        self.picked.contains(&source)
    }

    pub fn is_empty(&self) -> bool {
        self.picked.is_empty()
    }

    pub fn len(&self) -> usize {
        self.picked.len()
    }

    #[cfg(test)]
    /// As posições da lista escolhidas, em ordem crescente.
    pub fn sources(&self) -> Vec<usize> {
        self.picked.iter().copied().collect()
    }
}

/// O título do menu da seleção: `1 track`, `3 tracks` (menus.rs:1237-1256).
pub fn picked_label(count: usize) -> String {
    if count == 1 {
        "1 track".into()
    } else {
        format!("{count} tracks")
    }
}
