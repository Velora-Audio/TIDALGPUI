mod account_cache;
mod activity;
mod blocks;
mod downloads;
mod error_text;
mod favorites;
mod feed;
mod gpu;
mod handoff;
mod http;
mod i18n;
mod image_cache;
mod lastfm_auth;
mod library;
mod listen_library;
mod lyrics;
mod messages;
#[cfg(target_os = "linux")]
mod mpris;
mod pages;
mod play_report;
mod player;
mod playlists;
mod power;
mod queue_session;
mod router;
mod runtime;
mod save_later;
mod session;
mod settings;
mod shared_library;
mod shell;
mod theme;
#[cfg(target_os = "linux")]
mod tray;
mod updates;
mod uploads;

use std::sync::Arc;

use gpui_kit::{App, AppContext, Window, px};

use desktop_platform::paths::AppDirs;
use desktop_platform::secrets::KeyringStore;
use player::Player;
use session::{Session, SessionDeps};
use shell::Shell;
use theme::AppAssets;
use tidalgpui_tidal::config::Endpoints;

/// Como o app se apresenta ao TIDAL nos cabeçalhos.
const USER_AGENT: &str = "TidalGPUI/0.1";

/// O nome da instância única (e do `.desktop`): um slot por usuário.
const INSTANCE_NAME: &str = "tidalgpui";

/// A flag do início escondido (a mesma que a entrada de autostart carrega —
/// `desktop_platform::autostart::MINIMIZED_FLAG`, no Linux).
const MINIMIZED_FLAG: &str = "--minimized";

fn main() {
    // O crate `tidal` loga pela fachada `log` (o GPUI-KIT só carrega
    // `tracing`, sem logger para ela). Filtro padrão `warn`, com o `info`
    // do `tidalgpui::perf` (o tempo de cada carga) e do
    // `gpui_wgpu::wgpu_context` (a GPU escolhida, ver `docs/gpu.md`);
    // `RUST_LOG` detalha. Tokens nunca aparecem: o `tidal` garante nos
    // próprios logs.
    env_logger::Builder::from_env(
        env_logger::Env::default()
            .default_filter_or("warn,tidalgpui::perf=info,gpui_wgpu::wgpu_context=info"),
    )
    .init();
    // `--minimized`: um início pelo login (a entrada de autostart carrega a
    // flag) ou o "iniciar minimizado" abre com a janela MINIMIZADA — o mais
    // perto de "escondida" que o GPUI oferece; a bandeja (`tray`) a mostra
    // de volta e, sem bandeja, o usuário a alcança pelo painel de tarefas.
    let arg_minimized = std::env::args().skip(1).any(|arg| arg == MINIMIZED_FLAG);

    // As configurações carregam antes do init do GPUI: a GPU dedicada é
    // pedida pelo ambiente (`DRI_PRIME` no Linux), lido na criação do
    // contexto — definir depois não vale. Ver `docs/gpu.md`.
    let dirs = AppDirs::for_app("com", "tidalgpui", "TidalGPUI");
    let settings = match &dirs {
        Some(dirs) => settings::Settings::load(dirs),
        None => {
            log::error!("sem os diretórios do usuário; usando as configurações padrão");
            settings::Settings::default()
        }
    };
    #[cfg(target_os = "linux")]
    let gpu_applied = gpu::apply_discrete_gpu_env(settings.prefer_discrete_gpu);
    #[cfg(not(target_os = "linux"))]
    let gpu_applied = false;
    if gpu_applied {
        log::info!(target: "tidalgpui::perf", "GPU dedicada preferida: DRI_PRIME=1 aplicado; a escolhida sai no log gpui_wgpu::wgpu_context");
    }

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
    let play_ids = handoff::play_ids_from_args(&args);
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
            // Registra a Geist e aplica o tema escuro do TIDAL.
            theme::init(cx);
            // As teclas da navegação (Alt+←/→ → roteador) e o Ctrl+B
            // (recolher a sidebar): ligados uma vez, depois do
            // `gpui_kit::init`; os handlers globais moram na `Shell`, que é
            // a dona do roteador.
            router::init(cx);
            shell::init(cx);

            // Diretórios, configurações (carregados antes do init, para o
            // ambiente da GPU valer) e a sessão TIDAL — antes de abrir a
            // janela, para o app abrir já sabendo se há login guardado.
            // O idioma vale antes de qualquer texto (o player e a bandeja
            // também escrevem avisos).
            i18n::set_current(settings.locale());
            // A entidade de configurações: a shell lê (e o toggle da
            // sidebar grava) por ela.
            let settings_entity = cx.new(|_| settings.clone());
            // Autostart XDG: a preferência gravada vale no início — ligada,
            // a entrada é atualizada (segue o executável); desligada, uma
            // entrada órfã é removida. Com o "iniciar minimizado", a entrada
            // carrega `--minimized` (um login que inicia o app escondido é
            // o esperado).
            #[cfg(target_os = "linux")]
            if let Err(error) =
                desktop_platform::autostart::sync(settings.autostart, settings.start_minimized, "")
            {
                log::warn!("não foi possível aplicar o autostart: {error}");
            }
            let deps = SessionDeps {
                store: Arc::new(KeyringStore::new("tidalgpui")),
                settings: settings.clone(),
                endpoints: Endpoints::default(),
                user_agent: USER_AGENT.to_string(),
            };
            let session = cx.new(|cx| Session::new(deps, cx));
            // As capas remotas (`img()`) precisam de um cliente HTTP: o
            // GPUI nativo não instala nenhum e toda imagem falharia.
            http::install(Arc::new(http::AppHttpClient::new()), &session, cx);
            session.update(cx, |session, cx| session.restore(cx));

            // O player: dono do motor de reprodução. Vai para o `Shell`
            // (que o renderiza na Task 7) e, com `--play`, já pede as
            // faixas — a resolução espera o `SignedIn` da restauração.
            // O dir de state alimenta a memória de recentes do shuffle
            // (queue.md §71-73).
            let state_dir = dirs.as_ref().map(|dirs| dirs.state.clone());
            // O áudio guardado: a 2.ª reprodução não paga rede.
            let cache_dir = dirs.as_ref().map(settings::Settings::audio_cache_dir);
            // As capas guardadas: a 2.ª pintura não paga rede (o 1.º
            // quadro sai do disco, sem flash).
            if let Some(dirs) = &dirs {
                let max = image_cache::ImageCache::max_bytes_override()
                    .unwrap_or(settings.cover_cache_max_bytes);
                image_cache::init_global(settings::Settings::cover_cache_dir(dirs), max);
            }
            // A biblioteca da conta: uma só para o app, antes do player (que
            // segue o banco dela) e da shell (que o favorito lê).
            shared_library::install(session.clone(), state_dir.clone(), cx);
            // A fila de downloads da conta, sobre a biblioteca dela.
            downloads::install(session.clone(), settings_entity.clone(), cx);
            // A fila de uploads, sobre a mesma biblioteca.
            uploads::install(session.clone(), cx);
            let player =
                cx.new(|cx| Player::new(session.clone(), &settings, state_dir, cache_dir, cx));
            // O login tardio reaplica o EQ salvo da conta sem abrir a
            // página (o `session_changed` do player lê daqui).
            player.update(cx, |player, cx| {
                player.watch_eq_settings(settings_entity.clone(), cx)
            });
            player.update(cx, |player, cx| player.play_ids(&play_ids, cx));

            // Abre a janela que o app deixou (principal ou compacta) com um
            // `Root` envolvendo a view, para diálogos, sheets, notificações e
            // menus funcionarem nela. A sessão vai para o `Shell`, que a
            // observa e mostra a tela de login fora de `SignedIn`.
            let (compact, compact_size, custom_titlebar, ui_scale) = (
                settings.compact,
                settings.compact_size,
                settings.custom_titlebar,
                settings.ui_scale,
            );
            let minimized = arg_minimized || settings.start_minimized;
            // A abertura numa fábrica: se a janela não abrir com a dedicada
            // (o `DRI_PRIME=1` pode esconder a integrada no Mesa e a
            // superfície da discreta falhar no Wayland híbrido), tenta de
            // novo sem ele — a ordem do wgpu cai na integrada — e avisa uma
            // vez. As entidades são baratas de clonar; o guarda da instância
            // vai na primeira tentativa.
            let open = |cx: &mut App,
                        taken: Option<desktop_platform::instance::Guard>,
                        fell_back: bool| {
                let session = session.clone();
                let player = player.clone();
                let settings_entity = settings_entity.clone();
                let dirs = dirs.clone();
                let startup_link = startup_link.clone();
                let mut taken = taken;
                let build = move |window: &mut Window, cx: &mut App| {
                    // O zoom gravado vale na janela nova (o `rem` padrão é 16).
                    window.set_rem_size(px(16.0 * ui_scale));
                    // `--minimized` ou o "iniciar minimizado": o GPUI não esconde
                    // janelas, só minimiza — com a bandeja à vista é o "iniciar
                    // escondido" (o ícone a traz de volta); sem ela, o painel de
                    // tarefas ainda a alcança. Nos dois casos o gesto é o mesmo.
                    if minimized {
                        window.minimize_window();
                    }
                    let shell =
                        cx.new(|cx| Shell::new(session, player, settings_entity, dirs, window, cx));
                    #[cfg(target_os = "linux")]
                    shell.update(cx, |shell, cx| shell.attach_mpris(cx));
                    #[cfg(target_os = "linux")]
                    shell.update(cx, |shell, cx| shell.attach_tray(window, cx));
                    if let Some(guard) = taken.take() {
                        shell.update(cx, |shell, cx| {
                            shell.attach_handoff(guard, startup_link, cx);
                        });
                    }
                    if fell_back {
                        shell::toast::error(messages::GPU_FALLBACK.text(), cx);
                    }
                    shell
                };
                if compact {
                    shell::open_compact_window(cx, compact_size, custom_titlebar, build)
                } else {
                    shell::open_main_window(cx, None, custom_titlebar, build)
                }
            };
            match open(cx, guard.take(), false) {
                Ok(_) => {}
                Err(first) if gpu_applied => {
                    log::warn!(
                        "a janela não abriu com a GPU dedicada ({first}); tentando a GPU padrão"
                    );
                    // SAFETY: corre no início, sem threads do app no ar.
                    unsafe { std::env::remove_var(gpu::DRI_PRIME_VAR) };
                    open(cx, None, true).expect("falha ao abrir a janela do TidalGPUI");
                }
                Err(first) => panic!("falha ao abrir a janela do TidalGPUI: {first}"),
            }
        });
}
