//! Salvar para depois (o "Save for Later" do TIDAL): uma entidade só
//! ([`shared`]), de onde os menus leem e por onde escrevem.
//!
//! **Otimismo** como nos favoritos: [`SaveLater::toggle`] vale na hora. Cada
//! item tem no máximo uma escrita no ar ([`Writes`]); um clique durante ela
//! só troca o pedido na fila, e a vontade mais nova é a que parte quando a
//! resposta chega. A recusa da vontade mais nova desfaz a mudança e avisa; a
//! de uma vontade já superada passa calada.
//!
//! A lista é lida inteira uma vez por conta ([`SaveLater::refresh`]). Antes
//! da leitura, `is_saved` vale o que as escritas aceitas deram. Tudo é de UMA
//! conta: sair ou trocar zera o estado.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::{App, AppContext, Context, Entity, Global, Subscription};
use tidalgpui_tidal::api::TidalApi;
use tidalgpui_tidal::error::ApiError;
use tidalgpui_tidal::save_later::SaveKind;

use crate::messages;
use crate::session::{AuthState, Session};
use crate::shell::toast;

/// Um item da lista: o tipo e o id como o TIDAL os manda.
pub(crate) type SaveKey = (SaveKind, String);

/// O teto de páginas lidas: uma resposta que nunca acaba não prende a lista.
const PAGE_CAP: usize = 200;

/// Uma vontade: guardar ou tirar, com o clique que a pediu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Wish {
    pub(crate) saved: bool,
    generation: u64,
}

/// O que acontece quando uma escrita responde.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Settled {
    /// Há uma vontade mais nova na fila: ela parte agora.
    Next(Wish),
    /// Não há mais nada para o item. `refused`: a vontade final foi recusada.
    Done { refused: bool },
}

/// As escritas de cada item, uma de cada vez: a vontade mais nova e se há
/// escrita no ar.
#[derive(Default)]
pub(crate) struct Writes {
    clicks: u64,
    wishes: HashMap<SaveKey, Wish>,
    in_flight: HashSet<SaveKey>,
}

impl Writes {
    /// Anota o pedido. `Some` quando ele deve sair já (nenhuma escrita no ar
    /// para o item); `None` quando fica na fila e a mais nova vence.
    pub(crate) fn want(&mut self, key: SaveKey, saved: bool) -> Option<Wish> {
        self.clicks += 1;
        let wish = Wish {
            saved,
            generation: self.clicks,
        };
        self.wishes.insert(key.clone(), wish);
        self.in_flight.insert(key).then_some(wish)
    }

    /// O que o usuário pediu por último, se há pedido pendente.
    pub(crate) fn wish(&self, key: &SaveKey) -> Option<bool> {
        self.wishes.get(key).map(|wish| wish.saved)
    }

    /// A resposta da escrita `sent`: manda a vontade mais nova (se a
    /// resposta não é dela) ou encerra o item.
    pub(crate) fn settle(&mut self, key: &SaveKey, sent: Wish, accepted: bool) -> Settled {
        match self.wishes.get(key).copied() {
            Some(newest) if newest.generation != sent.generation => Settled::Next(newest),
            _ => {
                self.wishes.remove(key);
                self.in_flight.remove(key);
                Settled::Done { refused: !accepted }
            }
        }
    }

    /// Descarta o item sem mandar nada (sem sessão para escrever).
    pub(crate) fn abandon(&mut self, key: &SaveKey) {
        self.wishes.remove(key);
        self.in_flight.remove(key);
    }
}

struct Shared(Entity<SaveLater>);

impl Global for Shared {}

/// O estado de Salvar para depois, publicado para [`shared`].
pub struct SaveLater {
    session: Entity<Session>,
    account: Option<u64>,
    /// A geração da conta: resposta de outra geração é descartada.
    era: u64,
    /// A lista do TIDAL, mais recente primeiro.
    ordered: Vec<SaveKey>,
    /// O conjunto da lista, com as escritas aceitas por cima.
    members: HashSet<SaveKey>,
    /// Escritas aceitas desde o início da última leitura: valem sobre ela.
    accepted: HashMap<SaveKey, bool>,
    loaded: bool,
    loading: bool,
    failed: bool,
    writes: Writes,
    _session: Subscription,
}

/// Cria o estado de Salvar para depois da sessão e o publica para [`shared`].
pub fn install(session: Entity<Session>, cx: &mut App) -> Entity<SaveLater> {
    let save_later = cx.new(|cx| SaveLater::new(session, cx));
    cx.set_global(Shared(save_later.clone()));
    save_later
}

/// O estado publicado; `None` fora da shell.
pub fn shared(cx: &App) -> Option<Entity<SaveLater>> {
    cx.try_global::<Shared>().map(|shared| shared.0.clone())
}

impl SaveLater {
    fn new(session: Entity<Session>, cx: &mut Context<Self>) -> Self {
        let _session = cx.observe(&session, |this, _, cx| this.session_changed(cx));
        let mut this = Self {
            session,
            account: None,
            era: 0,
            ordered: Vec::new(),
            members: HashSet::new(),
            accepted: HashMap::new(),
            loaded: false,
            loading: false,
            failed: false,
            writes: Writes::default(),
            _session,
        };
        this.session_changed(cx);
        this
    }

    /// O que a tela mostra: o pedido no ar, se há, ou o que a lista tem.
    pub fn is_saved(&self, key: &SaveKey) -> bool {
        self.writes
            .wish(key)
            .unwrap_or_else(|| self.members.contains(key))
    }

    /// A lista como o TIDAL a manda (a mais recente primeiro), com as
    /// escritas aceitas.
    pub(crate) fn items(&self) -> &[SaveKey] {
        &self.ordered
    }

    /// A lista inteira já foi lida.
    pub fn loaded(&self) -> bool {
        self.loaded
    }

    /// A última leitura falhou (a próxima [`Self::refresh`] tenta de novo).
    pub fn failed(&self) -> bool {
        self.failed
    }

    /// Guarda ou tira o item, conforme o que a tela mostra agora.
    pub fn toggle(&mut self, key: SaveKey, cx: &mut Context<Self>) {
        if self.account.is_none() {
            return;
        }
        let Some(api) = self.session.read(cx).api() else {
            return;
        };
        let saved = !self.is_saved(&key);
        if let Some(wish) = self.writes.want(key.clone(), saved) {
            self.send(api, key, wish, cx);
        }
        cx.notify();
    }

    /// Lê a lista inteira, se ainda não foi lida (uma leitura que falhou se
    /// repete na próxima chamada).
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.loaded || self.loading || self.account.is_none() {
            return;
        }
        let Some(api) = self.session.read(cx).api() else {
            return;
        };
        self.loading = true;
        self.failed = false;
        self.accepted.clear();
        let era = self.era;
        let read = crate::runtime::spawn(read_all(api));
        cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |this, cx| {
                if this.era != era {
                    return;
                }
                this.loading = false;
                match result {
                    Ok(Ok(items)) => {
                        this.set_list(items);
                        this.loaded = true;
                    }
                    Ok(Err(error)) => {
                        log::warn!("a lista de Salvar para depois não foi lida: {error}");
                        this.failed = true;
                    }
                    Err(error) => {
                        log::warn!("a leitura de Salvar para depois caiu: {error}");
                        this.failed = true;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Põe a lista lida no estado, com as escritas aceitas desde o início
    /// da leitura por cima.
    fn set_list(&mut self, items: Vec<SaveKey>) {
        let mut seen = HashSet::new();
        let mut ordered = items;
        ordered.retain(|key| seen.insert(key.clone()));
        for (key, saved) in &self.accepted {
            if *saved {
                if seen.insert(key.clone()) {
                    ordered.insert(0, key.clone());
                }
            } else if seen.remove(key) {
                ordered.retain(|known| known != key);
            }
        }
        self.members = seen;
        self.ordered = ordered;
    }

    /// Uma escrita aceita: vale na lista já, e sobre a próxima leitura.
    fn note_accepted(&mut self, key: &SaveKey, saved: bool) {
        self.accepted.insert(key.clone(), saved);
        if saved {
            if self.members.insert(key.clone()) {
                self.ordered.insert(0, key.clone());
            }
        } else if self.members.remove(key) {
            self.ordered.retain(|known| known != key);
        }
    }

    fn send(&mut self, api: Arc<TidalApi>, key: SaveKey, sent: Wish, cx: &mut Context<Self>) {
        let era = self.era;
        let (kind, id) = key.clone();
        let write =
            crate::runtime::spawn(async move { api.set_save_later(kind, &id, sent.saved).await });
        cx.spawn(async move |this, cx| {
            let accepted = match write.await {
                Ok(Ok(())) => true,
                Ok(Err(error)) => {
                    log::warn!("o TIDAL recusou Salvar para depois: {error}");
                    false
                }
                Err(error) => {
                    log::warn!("a escrita de Salvar para depois caiu: {error}");
                    false
                }
            };
            let _ = this.update(cx, |this, cx| {
                if this.era == era {
                    this.settle(key, sent, accepted, cx);
                }
            });
        })
        .detach();
    }

    fn settle(&mut self, key: SaveKey, sent: Wish, accepted: bool, cx: &mut Context<Self>) {
        if accepted {
            self.note_accepted(&key, sent.saved);
        }
        match self.writes.settle(&key, sent, accepted) {
            Settled::Next(wish) => match self.session.read(cx).api() {
                Some(api) => self.send(api, key, wish, cx),
                None => self.writes.abandon(&key),
            },
            Settled::Done { refused: true } => toast::error(refusal(sent.saved), cx),
            Settled::Done { refused: false } => {}
        }
        cx.notify();
    }

    fn session_changed(&mut self, cx: &mut Context<Self>) {
        let account = match self.session.read(cx).state() {
            AuthState::SignedIn { user, .. } => Some(user.id.0),
            _ => None,
        };
        if account != self.account {
            self.account = account;
            self.era = self.era.wrapping_add(1);
            self.ordered.clear();
            self.members.clear();
            self.accepted.clear();
            self.loaded = false;
            self.loading = false;
            self.failed = false;
            self.writes = Writes::default();
            cx.notify();
        }
        self.refresh(cx);
    }
}

/// Lê todas as páginas da lista, na ordem do TIDAL.
async fn read_all(api: Arc<TidalApi>) -> Result<Vec<SaveKey>, ApiError> {
    let mut items = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..PAGE_CAP {
        let page = api.save_later_page(cursor.as_deref()).await?;
        items.extend(page.items);
        match page.next {
            Some(next) => cursor = Some(next),
            None => return Ok(items),
        }
    }
    Err(ApiError::Decode(
        "a lista de Salvar para depois não acabou".into(),
    ))
}

/// O aviso da recusa da vontade final.
fn refusal(saved: bool) -> &'static str {
    if saved {
        messages::SAVE_LATER_FAILED.text()
    } else {
        messages::SAVE_LATER_REMOVE_FAILED.text()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(id: &str) -> SaveKey {
        (SaveKind::Track, id.to_string())
    }

    #[test]
    fn writes_for_one_item_go_one_at_a_time_and_the_newest_wish_wins() {
        let mut writes = Writes::default();
        let first = writes.want(key("7"), true).expect("a primeira sai já");
        assert_eq!(writes.want(key("7"), false), None, "com uma no ar, espera");
        assert!(
            writes.want(key("8"), true).is_some(),
            "outro item não espera por este"
        );
        assert_eq!(writes.want(key("7"), true), None);
        assert_eq!(writes.wish(&key("7")), Some(true));

        let next = match writes.settle(&key("7"), first, true) {
            Settled::Next(wish) => wish,
            other => panic!("devia mandar a vontade mais nova, veio {other:?}"),
        };
        assert!(next.saved, "a mais nova vence; a do meio nunca sai");
        assert_eq!(
            writes.settle(&key("7"), next, true),
            Settled::Done { refused: false }
        );
        assert_eq!(writes.wish(&key("7")), None);
        assert!(
            writes.want(key("7"), false).is_some(),
            "sem escrita no ar, o próximo sai já"
        );
    }
}
