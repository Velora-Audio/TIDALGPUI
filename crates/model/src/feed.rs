//! O Feed do TIDAL: os lançamentos dos artistas seguidos e os mixes
//! mensais novos da conta.

use serde::{Deserialize, Serialize};

use crate::{Album, Mix};

/// O Feed de uma conta, do mais novo ao mais velho.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Feed {
    pub entries: Vec<FeedEntry>,
    /// Quantas atividades o TIDAL ainda não mostrou à conta (o número do
    /// badge).
    pub unseen: u32,
}

impl Feed {
    /// Tudo visto: o badge zera e nenhuma linha fica marcada.
    pub fn mark_seen(&mut self) {
        self.unseen = 0;
        for entry in &mut self.entries {
            entry.seen = true;
        }
    }
}

/// Uma linha do Feed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeedEntry {
    pub item: FeedItem,
    /// Quando aconteceu: o `occurredAt` completo (RFC 3339), ou
    /// `YYYY-MM-DD` puro nos dados antigos; vazia quando o TIDAL não
    /// diz. Os grupos por mês e semana saem da data civil na zona do
    /// sistema (ver `feed_group`).
    pub date: String,
    /// O TIDAL já a mostrou (sem o ponto de não lido).
    pub seen: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FeedItem {
    /// Um álbum, EP ou single novo.
    Release { album: Album, kind: ReleaseKind },
    /// Um mix mensal novo.
    Mix(Mix),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReleaseKind {
    Album,
    Ep,
    Single,
}
