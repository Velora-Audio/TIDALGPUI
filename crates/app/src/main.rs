mod account_cache;
mod blocks;
mod handoff;
mod http;
mod lyrics;
#[cfg(target_os = "linux")]
mod mpris;
mod pages;
mod play_report;
mod player;
mod power;
mod queue_session;
mod router;
mod runtime;
mod session;
mod settings;
mod shell;
mod theme;
#[cfg(target_os = "linux")]
mod tray;

use std::sync::Arc;

use gpui_kit::component::TitleBar;
use gpui_kit::{
    AppContext, Bounds, TitlebarOptions, WindowBounds, WindowDecorations, WindowOptions, point, px,
    size,
};

use desktop_platform::paths::AppDirs;
use desktop_platform::secrets::KeyringStore;
use player::Player;
use session::{Session, SessionDeps};
use shell::Shell;
use theme::AppAssets;
use theme::tokens::layout;
use tidalgpui_model::TrackId;
use tidalgpui_tidal::config::Endpoints;

/// Como o app se apresenta ao TIDAL nos cabeçalhos.
const USER_AGENT: &str = "TidalGPUI/0.1";

/// `--play <id[,id...]>`: os ids de faixa para tocar ao abrir — argumento
/// de desenvolvimento, lido direto de `std::env::args` (sem clap), sem
/// validação além do parse; o que não parseia é ignorado.
fn play_ids_from_args() -> Option<Vec<TrackId>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut ids = Vec::new();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let value = if arg == "--play" {
            rest.next().map(String::as_str)
        } else {
            arg.strip_prefix("--play=")
        };
        if let Some(value) = value {
            for part in value.split(',') {
                if let Ok(id) = part.trim().parse::<u64>() {
                    ids.push(TrackId(id));
                }
            }
        }
    }
    (!ids.is_empty()).then_some(ids)
}

/// O nome da instância única (e do `.desktop`): um slot por usuário.
const INSTANCE_NAME: &str = "tidalgpui";

/// A flag do início escondido (a mesma que a entrada de autostart carrega —
/// `desktop_platform::autostart::MINIMIZED_FLAG`, no Linux).
const MINIMIZED_FLAG: &str = "--minimized";

fn main() {
    // O crate `tidal` loga pela fachada `log` (o GPUI-KIT só carrega
    // `tracing`, sem logger para ela). Filtro padrão `warn`; `RUST_LOG`
    // detalha. Tokens nunca aparecem: o `tidal` garante nos próprios logs.
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let play_ids = play_ids_from_args();
    // `--minimized`: um início pelo login (a entrada de autostart carrega a
    // flag) abre com a janela MINIMIZADA — o mais perto de "escondida" que o
    // GPUI oferece; a bandeja (`tray`) a mostra de volta e, sem bandeja, o
    // usuário a alcança pelo painel de tarefas.
    let minimized = std::env::args().skip(1).any(|arg| arg == MINIMIZED_FLAG);

    // Instância única: uma segunda execução entrega o pedido (foco, `--play`,
    // um link `tidal:`) à primeira e sai antes de abrir qualquer janela.
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(guard) = desktop_platform::instance::claim(INSTANCE_NAME, "") else {
        if let Some(request) = handoff::request_from_args(&args)
            && let Err(error) = desktop_platform::instance::send(INSTANCE_NAME, "", &request)
        {
            log::warn!(
                "a instância em execução não aceitou o pedido: {}",
                error.kind()
            );
        }
        return;
    };
    let startup_link = handoff::startup_link(&args);
    // O desktop passa a entregar `tidal://` a este executável (refeito a cada
    // início, para seguir o executável quando ele muda de lugar).
    #[cfg(target_os = "linux")]
    desktop_platform::scheme::register(&desktop_platform::scheme::SchemeHandler {
        file_stem: INSTANCE_NAME,
        name: "TidalGPUI",
        scheme: "tidal",
    });
    let mut guard = Some(guard);

    // `AppAssets` serve os ícones próprios de `assets/icons` além dos ícones
    // dos componentes; sem um `AssetSource` os ícones renderizam em branco.
    gpui_kit::application()
        .with_assets(AppAssets)
        .run(move |cx| {
            // Obrigatório antes de qualquer recurso de componente GPUI.
            gpui_kit::init(cx);
            // As capas remotas (`img()`) precisam de um cliente HTTP: o
            // GPUI nativo não instala nenhum e toda imagem falharia.
            cx.set_http_client(Arc::new(http::AppHttpClient::new()));
            // Registra a Hanken Grotesk e aplica o tema escuro do TIDAL.
            theme::init(cx);
            // As teclas da navegação (Alt+←/→ → roteador) e o Ctrl+B
            // (recolher a sidebar): ligados uma vez, depois do
            // `gpui_kit::init`; os handlers globais moram na `Shell`, que é
            // a dona do roteador.
            router::init(cx);
            shell::init(cx);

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
            // A entidade de configurações: a shell lê (e o toggle da
            // sidebar grava) por ela.
            let settings_entity = cx.new(|_| settings.clone());
            // Autostart XDG: a preferência gravada vale no início — ligada,
            // a entrada é atualizada (segue o executável); desligada, uma
            // entrada órfã é removida. A entrada carrega `--minimized` (a
            // F7 dá o interruptor; um login que inicia o app escondido é o
            // esperado).
            #[cfg(target_os = "linux")]
            if let Err(error) = desktop_platform::autostart::sync(settings.autostart, true, "") {
                log::warn!("não foi possível aplicar o autostart: {error}");
            }
            let deps = SessionDeps {
                store: Arc::new(KeyringStore::new("tidalgpui")),
                settings: settings.clone(),
                endpoints: Endpoints::default(),
                user_agent: USER_AGENT.to_string(),
            };
            let session = cx.new(|cx| Session::new(deps, cx));
            session.update(cx, |session, cx| session.restore(cx));

            // O player: dono do motor de reprodução. Vai para o `Shell`
            // (que o renderiza na Task 7) e, com `--play`, já pede as
            // faixas — a resolução espera o `SignedIn` da restauração.
            // O dir de state alimenta a memória de recentes do shuffle
            // (queue.md §71-73).
            let player = cx.new(|cx| {
                Player::new(
                    session.clone(),
                    &settings,
                    dirs.as_ref().map(|dirs| dirs.state.clone()),
                    cx,
                )
            });
            if let Some(ids) = play_ids {
                player.update(cx, |player, cx| player.play_ids(&ids, cx));
            }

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
            // sheets, notificações e menus funcionarem nela. A sessão vai
            // para o `Shell`, que a observa e mostra a tela de login fora de
            // `SignedIn`.
            gpui_kit::open_window(options, cx, |window, cx| {
                // `--minimized`: o GPUI não esconde janelas, só minimiza —
                // com a bandeja à vista é o "iniciar escondido" (o ícone a
                // traz de volta); sem ela, o painel de tarefas ainda a
                // alcança. Nos dois casos o gesto é o mesmo.
                if minimized {
                    window.minimize_window();
                }
                let shell =
                    cx.new(|cx| Shell::new(session, player, settings_entity, dirs, window, cx));
                #[cfg(target_os = "linux")]
                shell.update(cx, |shell, cx| shell.attach_mpris(window, cx));
                #[cfg(target_os = "linux")]
                shell.update(cx, |shell, cx| shell.attach_tray(window, cx));
                if let Some(guard) = guard.take() {
                    shell.update(cx, |shell, cx| {
                        shell.attach_handoff(guard, startup_link, window, cx);
                    });
                }
                shell
            })
            .expect("falha ao abrir a janela do TidalGPUI");
        });
}
