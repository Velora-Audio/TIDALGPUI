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

/// O que as duas janelas têm igual: o título e a decoração do cliente (sem a
/// barra do sistema no Linux/Windows; no macOS os semáforos ficam à
/// esquerda), com o arrasto por conta do app.
fn base_options(bounds: WindowBounds, min_width: f32, min_height: f32) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(bounds),
        window_min_size: Some(size(px(min_width), px(min_height))),
        titlebar: Some(TitlebarOptions {
            title: Some(APP_TITLE.into()),
            // Semáforos do macOS centrados na linha de 56 da janela, a 16px
            // da borda esquerda (sobre a sidebar).
            traffic_light_position: Some(point(px(16.), px(20.))),
            ..TitleBar::title_bar_options()
        }),
        window_decorations: Some(WindowDecorations::Client),
        app_owns_titlebar_drag: true,
        ..Default::default()
    }
}

/// As opções da principal: os `bounds` guardados (nunca abaixo do mínimo) ou
/// o tamanho padrão centrado.
pub(super) fn main_window_options(bounds: Option<WindowBounds>, cx: &App) -> WindowOptions {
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
    base_options(bounds, layout::MIN_WINDOW_WIDTH, layout::MIN_WINDOW_HEIGHT)
}

/// As opções da compacta: o tamanho salvo (ou o padrão), centrada.
pub(super) fn compact_window_options(saved: Option<[f32; 2]>, cx: &App) -> WindowOptions {
    let [width, height] = compact_size(saved);
    let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
    base_options(
        WindowBounds::Windowed(bounds),
        COMPACT_MIN_SIZE,
        COMPACT_MIN_SIZE,
    )
}

/// Abre a janela principal com um `Root` envolvendo a view de `build`.
pub fn open_main_window<V: Render>(
    cx: &mut App,
    bounds: Option<WindowBounds>,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> gpui_kit::Result<(AnyWindowHandle, Entity<V>)> {
    let options = main_window_options(bounds, cx);
    gpui_kit::open_window(options, cx, build)
}

/// Abre a janela compacta no tamanho lógico `saved`.
pub fn open_compact_window<V: Render>(
    cx: &mut App,
    saved: Option<[f32; 2]>,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> gpui_kit::Result<(AnyWindowHandle, Entity<V>)> {
    let options = compact_window_options(saved, cx);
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
    let moving = shell.clone();
    let build = move |window: &mut Window, cx: &mut App| {
        moving.update(cx, |shell, cx| shell.rebind_window(window, cx));
        moving
    };
    let opened = if compact {
        open_compact_window(cx, saved, build)
    } else {
        open_main_window(cx, main_bounds, build)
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
