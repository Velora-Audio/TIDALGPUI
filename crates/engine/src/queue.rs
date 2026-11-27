//! Fila de reprodução: a lista de pedidos, a faixa atual e o cursor da
//! próxima candidata.
//!
//! Fila deliberadamente simples (F2): `Next`/`Prev` trocam de faixa, o fim
//! natural avança o cursor e faixas recusadas são consumidas sem voltar.

use crate::source::PlayRequest;

/// Fila de [`PlayRequest`] com dois cursores: a faixa que toca e a próxima
/// candidata (pré-carga/avanço). O cursor avança quando uma candidata é
/// consumida — pular uma faixa recusada também o avança.
#[derive(Debug, Default)]
pub(crate) struct Queue {
    tracks: Vec<PlayRequest>,
    /// Índice da faixa tocando (`None` antes do primeiro comando).
    current: Option<usize>,
    /// Índice da próxima candidata ainda não consumida.
    cursor: usize,
}

impl Queue {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Troca a fila inteira e começa em `index`.
    pub(crate) fn replace(&mut self, tracks: Vec<PlayRequest>, index: usize) {
        self.cursor = index.saturating_add(1).min(tracks.len());
        self.current = Some(index);
        self.tracks = tracks;
    }

    /// Marca `index` como a faixa corrente (o cursor não mexe).
    pub(crate) fn begin(&mut self, index: usize) {
        self.current = Some(index);
    }

    /// Acrescenta uma faixa ao fim da fila.
    pub(crate) fn append(&mut self, request: PlayRequest) {
        self.tracks.push(request);
    }

    /// Pedido corrente (a faixa tocando).
    pub(crate) fn current(&self) -> Option<&PlayRequest> {
        self.current.and_then(|index| self.tracks.get(index))
    }

    /// Índice da faixa corrente.
    pub(crate) fn current_index(&self) -> Option<usize> {
        self.current
    }

    /// Próxima candidata, sem consumir (alvo da pré-carga).
    pub(crate) fn candidate(&self) -> Option<(usize, &PlayRequest)> {
        self.tracks
            .get(self.cursor)
            .map(|request| (self.cursor, request))
    }

    /// Consome a próxima candidata e a devolve.
    pub(crate) fn consume_candidate(&mut self) -> Option<(usize, &PlayRequest)> {
        if self.cursor >= self.tracks.len() {
            return None;
        }
        let index = self.cursor;
        self.cursor += 1;
        self.tracks.get(index).map(|request| (index, request))
    }

    /// `Prev`: volta uma faixa; a faixa abandonada volta a ser a candidata.
    pub(crate) fn rewind(&mut self) {
        if let Some(index) = self.current
            && index > 0
        {
            self.cursor = index;
            self.current = Some(index - 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::Container;
    use crate::source::ManifestSpec;

    fn request(id: u64) -> PlayRequest {
        PlayRequest {
            id,
            title: format!("faixa {id}"),
            artist: "artista".to_string(),
            duration_secs: 1,
            manifest: ManifestSpec::HttpFile {
                url: format!("https://teste/{id}.mp4"),
                container: Container::Mp4,
            },
        }
    }

    #[test]
    fn queue_replaces_appends_and_consumes() {
        let mut queue = Queue::new();
        assert!(queue.current().is_none());
        assert!(queue.consume_candidate().is_none());

        queue.replace(vec![request(1), request(2), request(3)], 1);
        assert_eq!(queue.current().expect("corrente").id, 2);
        assert_eq!(queue.current_index(), Some(1));

        // a candidata é a seguinte, não a primeira
        let (index, consumed) = queue.consume_candidate().expect("candidata");
        assert_eq!((index, consumed.id), (2, 3));
        assert_eq!(
            queue.current_index(),
            Some(1),
            "consumir não muda a corrente"
        );

        queue.append(request(4));
        let (index, request) = queue.consume_candidate().expect("candidata após append");
        assert_eq!((index, request.id), (3, 4));
        assert!(queue.consume_candidate().is_none(), "a fila acabou");
    }

    #[test]
    fn queue_consume_advances_the_cursor_once() {
        let mut queue = Queue::new();
        queue.replace(vec![request(1), request(2)], 0);
        let (index, request) = queue.consume_candidate().expect("candidata");
        assert_eq!((index, request.id), (1, 2));
        queue.begin(index);
        assert_eq!(queue.current_index(), Some(1));
        assert!(queue.consume_candidate().is_none());
    }

    #[test]
    fn queue_rewind_puts_the_abandoned_track_back_as_candidate() {
        let mut queue = Queue::new();
        queue.replace(vec![request(1), request(2), request(3)], 2);
        queue.rewind();
        assert_eq!(queue.current_index(), Some(1));
        // a faixa abandonada (índice 2) volta a ser a candidata
        let (index, _) = queue.consume_candidate().expect("candidata");
        assert_eq!(index, 2);
        // no início da fila, rewind fica parado
        queue.rewind();
        queue.rewind();
        assert_eq!(queue.current_index(), Some(0));
    }

    #[test]
    fn queue_replace_empty_or_single_leaves_no_candidate() {
        let mut queue = Queue::new();
        queue.replace(Vec::new(), 0);
        assert!(queue.current().is_none());
        assert!(queue.consume_candidate().is_none());
        queue.replace(vec![request(1)], 0);
        assert_eq!(queue.current().expect("corrente").id, 1);
        assert!(queue.consume_candidate().is_none());
    }
}
