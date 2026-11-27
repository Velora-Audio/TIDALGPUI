//! Esqueleto da janela do TIDAL: sidebar viva (navegação + playlists do
//! usuário, T9) em altura total, coluna principal com a top bar dentro da
//! barra de título desenhada pelo app (setas voltar/avançar + busca com
//! sugestões, T9), área de conteúdo e player bar sobreposto na base.
//!
//! A shell é a dona do roteador (T7) e das entidades da chrome: a sidebar
//! recolhe/expande com Ctrl+B (persistido em `Settings`), Persistida no
//! arquivo de configurações.

mod login;
mod player_bar;
pub mod quality_pill;
mod sidebar;
#[cfg(test)]
mod tests;
mod top_bar;

pub use login::LoginView;
pub use player_bar::PlayerBar;
pub use sidebar::Sidebar;
pub use top_bar::{SearchBar, TopBar};

use desktop_platform::paths::AppDirs;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{Icon, Sizable, TitleBar, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement,
    KeyBinding, ParentElement, Render, Styled, Subscription, Window, actions, px,
};

use crate::player::Player;
use crate::router::{self, Route, Router};
use crate::session::{AuthState, Session};
use crate::settings::Settings;
use crate::theme::ActiveTidalTheme;
use crate::theme::tokens::{layout, typography};

// Recolher/expandir a sidebar (Ctrl+B, ligado em `init`).
actions!(shell, [ToggleSidebar]);

/// Liga o Ctrl+B da shell (recolher a sidebar). Chame uma vez ao abrir o
/// app, depois de `gpui_kit::init` e antes de abrir janelas — como
/// `router::init`.
pub fn init(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("ctrl-b", ToggleSidebar, None)]);
}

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
    /// na Home; as ações globais Alt+←/→ caem nele). A top bar lê
    /// `can_back/can_forward` e despacha as ações; o conteúdo despacha por
    /// `current()` (T12).
    router: Entity<Router>,
    /// As configurações persistidas (a sidebar recolhe/expande aqui).
    settings: Entity<Settings>,
    /// Os diretórios do app (`None` quando o sistema não deu): o cache de
    /// conta e a gravação das configurações usam.
    dirs: Option<AppDirs>,
    /// A sidebar viva (T9): navegação + playlists do usuário.
    sidebar: Entity<Sidebar>,
    /// A busca do topo (T9): input + dropdown de sugestões.
    search: Entity<SearchBar>,
    /// Re-renderiza o shell quando a sessão muda de estado (login/logout).
    _session_subscription: Subscription,
    /// Re-renderiza o shell (e com ele a player bar) quando o player muda.
    _player_subscription: Subscription,
    /// Re-renderiza o shell (top bar e sidebar) quando a rota muda.
    _router_subscription: Subscription,
    /// Re-renderiza o shell quando as configurações mudam (sidebar
    /// recolhida).
    _settings_subscription: Subscription,
}

impl Shell {
    pub fn new(
        session: Entity<Session>,
        player: Entity<Player>,
        settings: Entity<Settings>,
        dirs: Option<AppDirs>,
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
        // A chrome viva (T9): sidebar (playlists do usuário, cache-first)
        // e a busca do topo (sugestões com debounce).
        let sidebar = cx.new(|cx| {
            Sidebar::new(
                session.clone(),
                router.clone(),
                settings.clone(),
                dirs.clone(),
                cx,
            )
        });
        let search = cx.new(|cx| SearchBar::new(session.clone(), router.clone(), window, cx));
        let session_subscription = cx.observe(&session, |_, _, cx| cx.notify());
        let player_subscription = cx.observe(&player, |_, _, cx| cx.notify());
        let router_subscription = cx.observe(&router, |_, _, cx| cx.notify());
        let settings_subscription = cx.observe(&settings, |_, _, cx| cx.notify());
        Self {
            session,
            player_bar,
            login,
            router,
            settings,
            dirs,
            sidebar,
            search,
            _session_subscription: session_subscription,
            _player_subscription: player_subscription,
            _router_subscription: router_subscription,
            _settings_subscription: settings_subscription,
        }
    }

    /// O roteador da shell (os testes navegam por ele).
    #[cfg(test)]
    pub fn router(&self) -> &Entity<Router> {
        &self.router
    }

    /// O toggle da sidebar (Ctrl+B): inverte `sidebar_collapsed` nas
    /// configurações e grava o arquivo (quando há diretórios).
    fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        let dirs = self.dirs.clone();
        if let Err(error) = self.settings.update(cx, |settings, _| {
            settings.toggle_sidebar_collapsed(dirs.as_ref())
        }) {
            log::warn!("não foi possível gravar o estado da sidebar: {error}");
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
        // O Ctrl+B (recolher a sidebar) chega aqui porque nenhum elemento
        // com foco o consome.
        h_flex()
            .id("shell-root")
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| this.toggle_sidebar(cx)))
            .relative()
            .items_stretch()
            .size_full()
            .bg(tidal.window_bg)
            .text_color(tidal.text_10)
            .child(self.sidebar.clone())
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
                            .child(TopBar::new(
                                self.session.clone(),
                                self.router.clone(),
                                self.search.clone(),
                            )),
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
