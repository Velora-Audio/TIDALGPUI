//! A biblioteca local da conta da sessão, uma só para o app inteiro: abre o
//! banco da conta no login (em segundo plano) e o solta no logout ou na
//! troca de conta. Quem precisa dela lê o [`LibraryHandle`] por
//! [`SharedLibrary::handle`]; o [`crate::player`] segue o banco para as
//! escutas, os [`crate::favorites`] para o cache dos favoritos e os
//! [`crate::downloads`] para a loja e a fila.
//!
//! Tudo é de UMA conta: o handle só existe enquanto a sessão é dela.

use std::path::{Path, PathBuf};

use gpui_kit::{App, AppContext, Context, Entity, Global, Subscription, Task};
use tidalgpui_library::LibraryHandle;

use crate::session::{AuthState, Session};

/// O dono da biblioteca da sessão: observa a sessão e mantém o banco
/// aberto só enquanto ela estiver logada.
pub struct SharedLibrary {
    session: Entity<Session>,
    /// O dir de state do app; `None` (testes) não abre banco nenhum.
    state_dir: Option<PathBuf>,
    /// A conta cuja biblioteca está aberta (ou abrindo).
    user: Option<u64>,
    /// Cada troca de conta é outra era: a abertura atrasada de uma conta
    /// que já saiu nunca vira a biblioteca da atual.
    era: u64,
    handle: Option<LibraryHandle>,
    opening: Option<Task<()>>,
    _session: Subscription,
}

struct Shared(Entity<SharedLibrary>);

impl Global for Shared {}

/// Cria o dono da biblioteca e o publica para [`shared`]. Deve vir antes
/// do player e da shell, que o leem ao nascer.
pub fn install(
    session: Entity<Session>,
    state_dir: Option<PathBuf>,
    cx: &mut App,
) -> Entity<SharedLibrary> {
    let library = cx.new(|cx| SharedLibrary::new(session, state_dir, cx));
    cx.set_global(Shared(library.clone()));
    library
}

/// O dono da biblioteca publicado; `None` se nenhum foi instalado.
pub fn shared(cx: &App) -> Option<Entity<SharedLibrary>> {
    cx.try_global::<Shared>().map(|shared| shared.0.clone())
}

impl SharedLibrary {
    fn new(session: Entity<Session>, state_dir: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        let _session = cx.observe(&session, |this, _, cx| this.session_changed(cx));
        let mut this = Self {
            session,
            state_dir,
            user: None,
            era: 0,
            handle: None,
            opening: None,
            _session,
        };
        this.session_changed(cx);
        this
    }

    /// A biblioteca aberta da conta da sessão (um clone barato), se houver.
    pub fn handle(&self) -> Option<LibraryHandle> {
        self.handle.clone()
    }

    /// O dir de state do app (onde moram também as faixas guardadas).
    pub fn state_dir(&self) -> Option<&Path> {
        self.state_dir.as_deref()
    }

    fn session_changed(&mut self, cx: &mut Context<Self>) {
        let user = match self.session.read(cx).state() {
            AuthState::SignedIn { user, .. } => Some(user.id.0),
            _ => None,
        };
        if user == self.user {
            return;
        }
        self.user = user;
        self.era = self.era.wrapping_add(1);
        self.opening = None;
        self.handle = None;
        cx.notify();
        let (Some(user), Some(state_dir)) = (user, self.state_dir.clone()) else {
            return;
        };
        let era = self.era;
        self.opening = Some(cx.spawn(async move |this, cx| {
            let opened = crate::runtime::spawn(async move {
                crate::listen_library::open(&state_dir, user).await
            })
            .await;
            let library = match opened {
                Ok(Ok(library)) => library,
                Ok(Err(error)) => {
                    log::warn!("não foi possível abrir a biblioteca da conta: {error}");
                    return;
                }
                Err(_) => return,
            };
            let _ = this.update(cx, |this, cx| {
                if this.era != era {
                    return;
                }
                this.handle = Some(library);
                cx.notify();
            });
        }));
    }
}
