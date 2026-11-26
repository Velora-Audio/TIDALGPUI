mod runtime;
mod settings;
mod shell;
mod theme;

use gpui_kit::component::TitleBar;
use gpui_kit::{
    AppContext, Bounds, TitlebarOptions, WindowBounds, WindowDecorations, WindowOptions, point, px,
    size,
};

use shell::Shell;
use theme::AppAssets;
use theme::tokens::layout;

fn main() {
    // `AppAssets` serve os ícones próprios de `assets/icons` além dos ícones
    // dos componentes; sem um `AssetSource` os ícones renderizam em branco.
    gpui_kit::application()
        .with_assets(AppAssets)
        .run(move |cx| {
            // Obrigatório antes de qualquer recurso de componente GPUI.
            gpui_kit::init(cx);
            // Registra a Hanken Grotesk e aplica o tema escuro do TIDAL.
            theme::init(cx);

            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(
                        px(layout::DEFAULT_WINDOW_WIDTH),
                        px(layout::DEFAULT_WINDOW_HEIGHT),
                    ),
                    cx,
                ))),
                window_min_size: Some(size(
                    px(layout::MIN_WINDOW_WIDTH),
                    px(layout::MIN_WINDOW_HEIGHT),
                )),
                titlebar: Some(TitlebarOptions {
                    title: Some("TidalGPUI".into()),
                    // Semáforos do macOS centrados na linha de 56 da janela,
                    // a 16px da borda esquerda (sobre a sidebar).
                    traffic_light_position: Some(point(px(16.), px(20.))),
                    ..TitleBar::title_bar_options()
                }),
                // Decoração client-side: sem barra do sistema no Linux/Windows;
                // no macOS os semáforos ficam à esquerda, sobre a sidebar.
                window_decorations: Some(WindowDecorations::Client),
                // A barra de título desenhada pelo app também arrasta a janela.
                app_owns_titlebar_drag: true,
                ..Default::default()
            };

            // Abre a janela com um `Root` envolvendo a view, para diálogos,
            // sheets, notificações e menus funcionarem nela.
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| Shell::new(window, cx))
            })
            .expect("falha ao abrir a janela do TidalGPUI");
        });
}
