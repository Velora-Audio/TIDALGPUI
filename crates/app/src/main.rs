mod runtime;
mod session;
mod settings;
mod shell;
mod theme;

use std::sync::Arc;

use gpui_kit::component::TitleBar;
use gpui_kit::{
    AppContext, Bounds, Entity, Global, TitlebarOptions, WindowBounds, WindowDecorations,
    WindowOptions, point, px, size,
};

use desktop_platform::paths::AppDirs;
use desktop_platform::secrets::KeyringStore;
use session::{Session, SessionDeps};
use shell::Shell;
use theme::AppAssets;
use theme::tokens::layout;
use tidalgpui_tidal::config::Endpoints;

/// Como o app se apresenta ao TIDAL nos cabeçalhos.
const USER_AGENT: &str = "TidalGPUI/0.1";

/// A sessão em vida enquanto o app roda; a Task 12 a entrega ao `Shell`.
struct SessionGlobal(#[allow(dead_code)] Entity<Session>);

impl Global for SessionGlobal {}

fn main() {
    // O crate `tidal` loga pela fachada `log` (o GPUI-KIT só carrega
    // `tracing`, sem logger para ela). Filtro padrão `warn`; `RUST_LOG`
    // detalha. Tokens nunca aparecem: o `tidal` garante nos próprios logs.
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();

    // `AppAssets` serve os ícones próprios de `assets/icons` além dos ícones
    // dos componentes; sem um `AssetSource` os ícones renderizam em branco.
    gpui_kit::application()
        .with_assets(AppAssets)
        .run(move |cx| {
            // Obrigatório antes de qualquer recurso de componente GPUI.
            gpui_kit::init(cx);
            // Registra a Hanken Grotesk e aplica o tema escuro do TIDAL.
            theme::init(cx);

            // Diretórios, configurações e a sessão TIDAL — antes de abrir a
            // janela, para o app abrir já sabendo se há login guardado.
            let dirs = AppDirs::for_app("com", "tidalgpui", "TidalGPUI");
            let settings = match &dirs {
                Some(dirs) => settings::Settings::load(dirs),
                None => {
                    log::error!("sem os diretórios do usuário; usando as configurações padrão");
                    settings::Settings::default()
                }
            };
            let deps = SessionDeps {
                store: Arc::new(KeyringStore::new("tidalgpui")),
                settings,
                endpoints: Endpoints::default(),
                user_agent: USER_AGENT.to_string(),
            };
            let session = cx.new(|cx| Session::new(deps, cx));
            session.update(cx, |session, cx| session.restore(cx));
            cx.set_global(SessionGlobal(session));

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
