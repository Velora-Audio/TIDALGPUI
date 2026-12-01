//! As janelas do app: a principal e a compacta (mini-player) são janelas
//! DIFERENTES que se revezam — só uma fica aberta, logo uma entrada só na
//! taskbar. O tamanho mínimo é fixado na criação (o GPUI não o muda depois, e
//! o Wayland o faz valer), por isso o compacto não pode ser a principal
//! redimensionada. A [`Shell`] é a mesma entidade nas duas: roteador, páginas
//! e as integrações do desktop atravessam a troca.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::TitleBar;
use gpui_kit::{
    AnyWindowHandle, App, Bounds, Entity, Render, TitlebarOptions, Window, WindowBounds,
    WindowDecorations, WindowOptions, point, px, size,
};

use crate::player::Player;
use crate::theme::tokens::layout;

use super::Shell;
use super::compact::{COMPACT_MIN_SIZE, compact_size};

/// A janela do app que está aberta agora: o que age numa janela de fora dela
/// (instância única, MPRIS, bandeja) consulta aqui, porque a troca para o
/// compacto muda o handle.
#[derive(Clone)]
pub(crate) struct WindowSlot(Rc<Cell<AnyWindowHandle>>);

impl WindowSlot {
    pub(crate) fn new(window: AnyWindowHandle) -> Self {
        Self(Rc::new(Cell::new(window)))
    }

    pub(crate) fn get(&self) -> AnyWindowHandle {
        self.0.get()
    }

    pub(super) fn set(&self, window: AnyWindowHandle) {
        self.0.set(window);
    }
}

/// O nome do app, o título da janela sem nada tocando.
const APP_TITLE: &str = "TidalGPUI";

/// O título da janela: "Artista - Título" enquanto a faixa TOCA; pausado,
/// carregando ou parado, o nome do app.
pub(super) fn title_for(player: &Player) -> String {
    match player.now_playing().filter(|_| player.is_playing()) {
        Some((title, "")) => format!("{title} - {APP_TITLE}"),
        Some((title, artist)) => format!("{artist} - {title}"),
        None => APP_TITLE.to_owned(),
    }
}

/// Onde fica o semáforo de fechar do macOS: 16px da borda esquerda, sobre a
/// sidebar, centrado na linha de 56 da janela.
const TRAFFIC_LIGHTS: [f32; 2] = [16., 20.];

/// O recuo do topo da sidebar no macOS, depois dos semáforos: só o
/// botão recolher (`<|`), sem marca (como no Talune; o losango aparece
/// só fora do macOS).
pub(super) const MAC_SIDEBAR_INSET: f32 = 80.;

/// A decoração que a preferência de barra própria pede: a do cliente (sem a
/// barra do sistema, com o arrasto por conta do app) ou a do servidor.
pub(super) fn decorations(custom_titlebar: bool) -> (Option<TitlebarOptions>, WindowDecorations) {
    if custom_titlebar {
        (
            Some(TitlebarOptions {
                title: Some(APP_TITLE.into()),
                traffic_light_position: Some(point(px(TRAFFIC_LIGHTS[0]), px(TRAFFIC_LIGHTS[1]))),
                ..TitleBar::title_bar_options()
            }),
            WindowDecorations::Client,
        )
    } else {
        (None, WindowDecorations::Server)
    }
}

/// O que as duas janelas têm igual: o título e, com a barra própria, a
/// decoração do cliente (sem a barra do sistema no Linux/Windows; no macOS
/// os semáforos ficam à esquerda), com o arrasto por conta do app.
fn base_options(
    bounds: WindowBounds,
    min_width: f32,
    min_height: f32,
    custom_titlebar: bool,
) -> WindowOptions {
    let (titlebar, window_decorations) = decorations(custom_titlebar);
    WindowOptions {
        window_bounds: Some(bounds),
        window_min_size: Some(size(px(min_width), px(min_height))),
        titlebar,
        window_decorations: Some(window_decorations),
        app_owns_titlebar_drag: custom_titlebar,
        ..Default::default()
    }
}

/// As opções da principal: os `bounds` guardados (nunca abaixo do mínimo) ou
/// o tamanho padrão centrado.
pub(super) fn main_window_options(
    bounds: Option<WindowBounds>,
    custom_titlebar: bool,
    cx: &App,
) -> WindowOptions {
    let clamp = |mut bounds: Bounds<_>| {
        bounds.size = bounds.size.max(&size(
            px(layout::MIN_WINDOW_WIDTH),
            px(layout::MIN_WINDOW_HEIGHT),
        ));
        bounds
    };
    let bounds = match bounds {
        Some(WindowBounds::Windowed(bounds)) => WindowBounds::Windowed(clamp(bounds)),
        Some(WindowBounds::Maximized(bounds)) => WindowBounds::Maximized(clamp(bounds)),
        Some(WindowBounds::Fullscreen(bounds)) => WindowBounds::Fullscreen(clamp(bounds)),
        None => WindowBounds::Windowed(Bounds::centered(
            None,
            size(
                px(layout::DEFAULT_WINDOW_WIDTH),
                px(layout::DEFAULT_WINDOW_HEIGHT),
            ),
            cx,
        )),
    };
    base_options(
        bounds,
        layout::MIN_WINDOW_WIDTH,
        layout::MIN_WINDOW_HEIGHT,
        custom_titlebar,
    )
}

/// As opções da compacta: o tamanho salvo (ou o padrão), centrada.
pub(super) fn compact_window_options(
    saved: Option<[f32; 2]>,
    custom_titlebar: bool,
    cx: &App,
) -> WindowOptions {
    let [width, height] = compact_size(saved);
    let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
    base_options(
        WindowBounds::Windowed(bounds),
        COMPACT_MIN_SIZE,
        COMPACT_MIN_SIZE,
        custom_titlebar,
    )
}

/// Abre a janela principal com um `Root` envolvendo a view de `build`.
pub fn open_main_window<V: Render>(
    cx: &mut App,
    bounds: Option<WindowBounds>,
    custom_titlebar: bool,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> gpui_kit::Result<(AnyWindowHandle, Entity<V>)> {
    let options = main_window_options(bounds, custom_titlebar, cx);
    gpui_kit::open_window(options, cx, build)
}

/// Abre a janela compacta no tamanho lógico `saved`.
pub fn open_compact_window<V: Render>(
    cx: &mut App,
    saved: Option<[f32; 2]>,
    custom_titlebar: bool,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> gpui_kit::Result<(AnyWindowHandle, Entity<V>)> {
    let options = compact_window_options(saved, custom_titlebar, cx);
    gpui_kit::open_window(options, cx, build)
}

/// Põe aberta a janela que as configurações pedem, levando a `shell` para ela.
/// A nova abre ANTES de a velha fechar: o app nunca fica sem janela (o GPUI
/// sai quando a última fecha). Chame fora de um update da shell (`cx.defer`).
pub(super) fn swap_window(shell: Entity<Shell>, cx: &mut App) {
    let (compact, shown, saved, main_bounds, old) = {
        let this = shell.read(cx);
        let settings = this.settings.read(cx);
        (
            settings.compact,
            this.window_compact,
            settings.compact_size,
            this.main_bounds,
            this.window.get(),
        )
    };
    if compact == shown {
        return;
    }
    let custom_titlebar = shell.read(cx).settings.read(cx).custom_titlebar;
    let moving = shell.clone();
    let build = move |window: &mut Window, cx: &mut App| {
        moving.update(cx, |shell, cx| shell.rebind_window(window, cx));
        moving
    };
    let opened = if compact {
        open_compact_window(cx, saved, custom_titlebar, build)
    } else {
        open_main_window(cx, main_bounds, custom_titlebar, build)
    };
    match opened {
        Ok(_) => {
            if let Err(error) = old.update(cx, |_, window, _| window.remove_window()) {
                log::warn!("não foi possível fechar a janela anterior: {error}");
            }
        }
        Err(error) => {
            log::error!("não foi possível trocar de janela: {error}");
            shell.update(cx, |shell, cx| shell.persist_compact(shown, saved, cx));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Os controles por plataforma vêm do `TitleBar` do kit: no Windows, à
    /// direita da barra (fim da janela); no Linux, os grupos do layout do
    /// sistema, só com a decoração do cliente; no macOS, os semáforos nativos
    /// na posição pedida aqui.
    #[test]
    fn window_controls_placement_per_platform() {
        // A barra própria pede a decoração do cliente; sem ela, a do
        // servidor (o sistema desenha) e sem arrasto por conta do app.
        let (titlebar, window_decorations) = decorations(false);
        assert!(titlebar.is_none(), "sem a barra própria, a do sistema");
        assert_eq!(window_decorations, WindowDecorations::Server);
        let (titlebar, window_decorations) = decorations(true);
        assert!(titlebar.is_some(), "com a barra própria, a nossa");
        assert_eq!(window_decorations, WindowDecorations::Client);
        let server = base_options(
            WindowBounds::Windowed(Bounds::default()),
            layout::MIN_WINDOW_WIDTH,
            layout::MIN_WINDOW_HEIGHT,
            false,
        );
        assert!(server.titlebar.is_none());
        assert_eq!(server.window_decorations, Some(WindowDecorations::Server));
        assert!(!server.app_owns_titlebar_drag);
        let options = base_options(
            WindowBounds::Windowed(Bounds::default()),
            layout::MIN_WINDOW_WIDTH,
            layout::MIN_WINDOW_HEIGHT,
            true,
        );
        assert_eq!(options.window_decorations, Some(WindowDecorations::Client));
        assert!(options.app_owns_titlebar_drag);
        let titlebar = options.titlebar.expect("barra de título");
        assert!(titlebar.appears_transparent);
        let [x, y] = TRAFFIC_LIGHTS;
        assert_eq!(titlebar.traffic_light_position, Some(point(px(x), px(y))));
        // Os três botões do AppKit (14 de largura, 16 de altura, 6 entre eles)
        // cabem antes da marca da sidebar e centram na linha do cabeçalho.
        let lights_end = x + 3. * 14. + 2. * 6.;
        assert!(lights_end < MAC_SIDEBAR_INSET, "semáforos até {lights_end}");
        assert_eq!(y + 16. / 2., layout::HEADER_HEIGHT / 2.);
    }
}
