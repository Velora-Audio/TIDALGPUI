//! Esqueleto da janela do TIDAL: sidebar em altura total, coluna principal com
//! a top bar dentro da barra de título desenhada pelo app, área de conteúdo e
//! player bar sobreposto na base.
//!
//! Nesta fase tudo é placeholder estático; as fases seguintes preenchem as
//! regiões sem mudar essa composição.

mod login;
mod player_bar;
pub mod quality_pill;
mod sidebar;
mod top_bar;

pub use login::LoginView;
pub use player_bar::PlayerBar;
pub use sidebar::Sidebar;
pub use top_bar::TopBar;

use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{Icon, Sizable, TitleBar, h_flex, v_flex};
use gpui_kit::{
    AnyElement, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, Styled, Subscription, Window, px,
};

use crate::player::Player;
use crate::router::{self, Route, Router};
use crate::session::{AuthState, Session};
use crate::theme::ActiveTidalTheme;
use crate::theme::tokens::{layout, typography};

/// Aplica um `TextStyle` de `theme::tokens::typography` a qualquer elemento
/// `Styled` (tamanho, altura de linha e peso; o tracking não existe no gpui).
pub(crate) fn with_text_style<T: Styled>(element: T, style: typography::TextStyle) -> T {
    element
        .text_size(px(style.size))
        .line_height(px(style.line_height))
        .font_weight(FontWeight::from(style.weight as f32))
}

/// Ícone próprio de `assets/icons`, servido como `tidal/icons/<nome>.svg`:
/// `icon("house", 24.)` monta o caminho `tidal/icons/house.svg`.
pub(crate) fn icon(name: &str, size: f32) -> Icon {
    Icon::empty()
        .path(format!("tidal/icons/{name}.svg"))
        .with_size(px(size))
}

/// A janela do TIDAL.
pub struct Shell {
    session: Entity<Session>,
    /// A player bar viva, que renderiza do estado do `Player`.
    player_bar: Entity<PlayerBar>,
    login: Entity<LoginView>,
    /// O roteador da navegação: dono do histórico voltar/avançar (nascido
    /// na Home; as ações globais Alt+←/→ caem nele). A top bar (T9) lê
    /// `can_back/can_forward` e o conteúdo (T12) despacha por `current()`
    /// — até lá nada o lê.
    #[allow(dead_code)] // consumido nas tarefas T9 (setas) e T12 (despacho)
    router: Entity<Router>,
    /// Re-renderiza o shell quando a sessão muda de estado (login/logout).
    _session_subscription: Subscription,
    /// Re-renderiza o shell (e com ele a player bar) quando o player muda.
    _player_subscription: Subscription,
}

impl Shell {
    pub fn new(
        session: Entity<Session>,
        player: Entity<Player>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let login = cx.new(|cx| LoginView::new(session.clone(), window, cx));
        let player_bar = cx.new(|cx| PlayerBar::new(player.clone(), cx));
        // O roteador nasce na Home e mora na shell: os handlers globais
        // das ações de navegação (ligadas em `router::init`) apontam a
        // ele e correm quando nenhum elemento com foco as consumir.
        let router = cx.new(|cx| Router::new(Route::Home, cx));
        router::wire_global_actions(&router, cx);
        let session_subscription = cx.observe(&session, |_, _, cx| cx.notify());
        let player_subscription = cx.observe(&player, |_, _, cx| cx.notify());
        Self {
            session,
            player_bar,
            login,
            router,
            _session_subscription: session_subscription,
            _player_subscription: player_subscription,
        }
    }
}

impl Render for Shell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tidal = cx.tidal().clone();
        // Fora de `SignedIn` a área de conteúdo mostra a tela de login;
        // sidebar, top bar e player bar continuam (a top bar mostra o avatar
        // só no SignedIn).
        let signed_in = matches!(self.session.read(cx).state(), AuthState::SignedIn { .. });
        let content: AnyElement = if signed_in {
            content_area().into_any_element()
        } else {
            login_area(&self.login).into_any_element()
        };
        // Uma única linha superior, desenhada pelo app: a barra de título
        // dentro da coluna principal contém a top bar e os controles de janela
        // do GPUI-KIT no fim à direita; a linha inteira arrasta a janela.
        h_flex()
            .relative()
            .items_stretch()
            .size_full()
            .bg(tidal.window_bg)
            .text_color(tidal.text_10)
            .child(Sidebar)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .child(
                        TitleBar::new()
                            .h(px(layout::HEADER_HEIGHT))
                            // Em todas as plataformas a pílula começa 16px
                            // depois da borda da coluna; no macOS os
                            // semáforos ficam sobre a sidebar (a 16,20), não
                            // sobre a coluna.
                            .pl(px(16.0))
                            .child(TopBar::new(self.session.clone())),
                    )
                    .child(content),
            )
            // O player bar flutua sobre a base, largura total.
            .child(self.player_bar.clone())
    }
}

/// Área de conteúdo com a tela de login centralizada (fora de `SignedIn`).
fn login_area(login: &Entity<LoginView>) -> impl IntoElement {
    v_flex()
        .id("login-area")
        .flex_1()
        .min_h_0()
        .items_center()
        .justify_center()
        .child(login.clone())
}

/// Área de conteúdo rolável da coluna principal: inset lateral de
/// `PAGE_SIDE_INSET` e padding inferior de `CONTENT_BOTTOM_PADDING` (para o
/// conteúdo rolar acima do player bar). Vazia nesta fase.
fn content_area() -> impl IntoElement {
    v_flex()
        .id("content")
        .flex_1()
        .min_h_0()
        .overflow_y_scrollbar()
        .px(px(layout::PAGE_SIDE_INSET))
        .pb(px(layout::CONTENT_BOTTOM_PADDING))
}
