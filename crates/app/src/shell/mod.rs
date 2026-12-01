//! Esqueleto da janela do TIDAL: sidebar viva (navegação + playlists do
//! usuário) em altura total, coluna principal com a top bar dentro da
//! barra de título desenhada pelo app (setas voltar/avançar + busca com
//! sugestões), área de conteúdo e player bar sobreposto na base.
//!
//! A shell é a dona do roteador e das entidades da chrome: a sidebar
//! recolhe/expande com Ctrl+B (persistido em `Settings`), Persistida no
//! arquivo de configurações.

#[cfg(test)]
mod activity_tests;
mod audio_output;
mod compact;
mod dialogs;
#[cfg(test)]
mod explore_feed_tests;
mod item_menu;
mod keys;
#[cfg(test)]
mod library_tests;
mod like;
mod login;
mod max_login;
#[cfg(test)]
mod max_login_tests;
mod now_playing;
mod offline;
mod pages;
mod player_bar;
mod playlist_menu;
mod playlist_picker;
pub mod quality_pill;
mod queue_panel;
mod share_sheet;
mod sidebar;
mod skeleton;
#[cfg(test)]
mod tests;
pub(crate) mod toast;
mod top_bar;
mod track_menu;
#[cfg(test)]
mod upload_tests;
mod volume_popup;
mod whats_new;
#[cfg(test)]
mod whats_new_tests;
mod window;

pub use login::LoginView;
pub use now_playing::NowPlaying;
pub use pages::activity::ActivityView;
use pages::album::AlbumView;
use pages::album_credits::AlbumCreditsView;
pub use pages::artist::ArtistView;
pub use pages::artist_section::ArtistSectionView;
pub use pages::blocked::BlockedView;
pub use pages::collection::{CollectionView, LikedSongsView};
pub use pages::downloads::DownloadsView;
pub use pages::equalizer::EqualizerView;
pub use pages::feed::FeedView;
pub use pages::history::HistoryView;
pub use pages::home::HomeView;
pub use pages::mix::MixView;
pub use pages::playlist::PlaylistView;
pub use pages::profile::ProfileView;
pub use pages::radio::RadioView;
pub use pages::save_later::SaveLaterView;
pub use pages::search::SearchView;
pub use pages::settings::SettingsView;
pub use pages::shelf::ShelfView;
use pages::track_table::{TableConfig, TableLayout, TableSource, TrackTable};
pub use pages::uploads::UploadsView;
pub use pages::video::VideoView;
pub use player_bar::PlayerBar;
pub use sidebar::Sidebar;
use toast::Toasts;
pub use top_bar::{SearchBar, TopBar};
pub(crate) use window::WindowSlot;
pub use window::{open_compact_window, open_main_window};

use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use desktop_platform::instance::Guard;
use desktop_platform::paths::AppDirs;
use dialogs::Dialogs;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::base::{InteractiveElementExt, ScrollBounce};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{Icon, Sizable, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, FocusHandle, FontWeight, InteractiveElement,
    IntoElement, KeyBinding, ParentElement, Render, ScrollHandle, StatefulInteractiveElement,
    Styled, Subscription, Task, Window, WindowBounds, actions, div, point, px,
};

use crate::blocks::ContentFilter;
use crate::favorites::{self, Favorites};
use crate::feed::{self, FeedStore};
use crate::handoff::{self, Handoff};
use crate::i18n::{self, Locale};
use crate::pages::store::{Loadable, Pages};
use crate::player::Player;
use crate::playlists;
use crate::power;
use crate::router::{self, Route, Router};
use crate::session::{AuthState, MaxSignIn, Session};
use crate::settings::{Settings, ThemeChoice};
use crate::theme::tokens::{layout, space, typography};
use crate::theme::{self, ActiveTidalTheme};
use crate::uploads::{self, Uploads};
use queue_panel::{PAGE_RESERVE, QueuePanel};

// Recolher/expandir a sidebar (Ctrl+B, ligado em `init`) e o modo compacto
// (Ctrl+Shift+M, também o botão da player bar).
actions!(shell, [ToggleSidebar, ToggleCompact]);

/// Quantos handles de rolagem ficam retidos (o teto do histórico: um
/// handle por rota visitada, o mais antigo cai).
const SCROLL_HANDLES_CAP: usize = 60;

/// Quantos quadros o pedido do "About" espera a rolagem alcançar o alvo
/// antes de ser consumido de qualquer forma (a bio curta nunca alcança).
const ABOUT_SCROLL_ATTEMPTS: u32 = 3;

/// Liga as teclas da shell: o Ctrl+B (recolher a sidebar), o modo compacto
/// e os atalhos globais ([`keys`]). Chame uma vez ao abrir o app, depois de
/// `gpui_kit::init` e antes de abrir janelas — como `router::init`.
pub fn init(cx: &mut App) {
    keys::init(cx);
    pages::track_table::init(cx);
    dialogs::init(cx);
    cx.bind_keys([
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-b"
            } else {
                "ctrl-b"
            },
            ToggleSidebar,
            None,
        ),
        KeyBinding::new("ctrl-shift-m", ToggleCompact, None),
    ]);
}

/// Aplica um `TextStyle` de `theme::tokens::typography` a qualquer elemento
/// `Styled` (tamanho, altura de linha e peso; o tracking não existe no gpui).
pub(crate) fn with_text_style<T: Styled>(element: T, style: typography::TextStyle) -> T {
    element
        .text_size(px(style.size))
        .line_height(px(style.line_height))
        .font_weight(FontWeight::from(style.weight as f32))
}

/// A janela é estreita: a sidebar vira o rail e a página aperta a margem.
pub(crate) fn is_narrow(window: &Window) -> bool {
    window.viewport_size().width < px(layout::NARROW_WIDTH)
}

/// A largura da coluna principal: a janela menos a sidebar (o rail quando
/// estreita) e as duas margens da página. O herói empilha em ≤600 dela.
pub(crate) fn content_width(window: &Window) -> f32 {
    let viewport = f32::from(window.viewport_size().width);
    let (sidebar, inset) = if is_narrow(window) {
        (sidebar::RAIL_WIDTH, layout::NARROW_SIDE_INSET)
    } else {
        (layout::SIDEBAR_WIDTH, layout::PAGE_SIDE_INSET)
    };
    (viewport - sidebar - 2.0 * inset).max(200.0)
}

/// Ícone próprio de `assets/icons`, servido como `tidal/icons/<nome>.svg`:
/// `icon("house", 24.)` monta o caminho `tidal/icons/house.svg`.
pub(crate) fn icon(name: &str, size: f32) -> Icon {
    Icon::empty()
        .path(format!("tidal/icons/{name}.svg"))
        .with_size(px(size))
}

/// A shell do TIDAL: o conteúdo da janela aberta, principal ou compacta.
pub struct Shell {
    session: Entity<Session>,
    /// O topo da página rolada no último quadro (o `y` na janela): com o
    /// fim medido do cabeçalho, diz quando a barra fixa entra.
    page_top: Rc<Cell<Option<f32>>>,
    /// Quantos quadros o pedido do "About" já esperou a rolagem pegar (o
    /// teto consome o pedido mesmo sem alcançar o alvo).
    about_attempts: u32,
    /// O player (o now playing observa e o botão da capa da barra alterna).
    player: Entity<Player>,
    /// A player bar viva, que renderiza do estado do `Player`.
    player_bar: Entity<PlayerBar>,
    /// A tela cheia do now playing, montada só com ela aberta.
    now_playing: Entity<NowPlaying>,
    /// O painel flutuante da fila: aberto pelo botão Queue.
    queue_panel: Entity<QueuePanel>,
    login: Entity<LoginView>,
    /// O roteador da navegação: dono do histórico voltar/avançar (nascido
    /// na Home; as ações globais Alt+←/→ caem nele). A top bar lê
    /// `can_back/can_forward` e despacha as ações; o conteúdo despacha por
    /// `current()`.
    router: Entity<Router>,
    /// As configurações persistidas (a sidebar recolhe/expande aqui).
    settings: Entity<Settings>,
    /// Os diretórios do app (`None` quando o sistema não deu): o cache de
    /// conta e a gravação das configurações usam.
    dirs: Option<AppDirs>,
    /// A sidebar viva: navegação + playlists do usuário.
    sidebar: Entity<Sidebar>,
    /// A busca do topo: input + dropdown de sugestões.
    search: Entity<SearchBar>,
    /// Os avisos das ações, por cima de tudo na janela.
    toasts: Entity<Toasts>,
    /// Os diálogos de playlist, por cima da janela.
    dialogs: Entity<Dialogs>,
    /// O que a conta curte e segue ([`favorites::shared`]).
    favorites: Entity<Favorites>,
    /// O armazenamento de páginas por rota: a shell garante a página
    /// da rota corrente carregada a cada navegação; as telas a observam.
    pages: Entity<Pages>,
    /// A Home, despachada em `Route::Home`.
    home: Entity<HomeView>,
    /// A página de álbum, despachada em `Route::Album`.
    album: Entity<AlbumView>,
    /// A página de créditos, despachada em `Route::AlbumCredits`.
    album_credits: Entity<AlbumCreditsView>,
    /// A página de playlist, despachada em `Route::Playlist`.
    playlist: Entity<PlaylistView>,
    /// A página do histórico, despachada em `Route::History`.
    history: Entity<HistoryView>,
    /// A página de downloads, despachada em `Route::Downloads`.
    downloads: Entity<DownloadsView>,
    /// A página "Save for Later", despachada em `Route::SaveForLater`.
    save_later: Entity<SaveLaterView>,
    /// Os Ajustes, despachados em `Route::Settings`.
    settings_page: Entity<SettingsView>,
    /// O perfil da conta, despachado em `Route::Profile`.
    profile_page: Entity<ProfileView>,
    /// Os bloqueados, despachados em `Route::Blocked`.
    blocked_page: Entity<BlockedView>,
    /// O equalizador, despachado em `Route::Equalizer`.
    equalizer: Entity<EqualizerView>,
    /// O tema aplicado (o das configurações, no último aviso delas).
    theme: ThemeChoice,
    /// O idioma aplicado: trocado, as janelas se redesenham e a bandeja
    /// refaz o menu.
    locale: Locale,
    /// O modo offline: o aviso, o estado vazio e a saída dele.
    offline: offline::OfflineSwitch,
    /// A página de artista, despachada em `Route::Artist` e
    /// `Route::ArtistTopTracks`.
    artist: Entity<ArtistView>,
    /// A grade cheia de uma seção do artista, despachada em
    /// `Route::ArtistSection`.
    artist_section: Entity<ArtistSectionView>,
    /// A página de mix, despachada em `Route::Mix`.
    mix: Entity<MixView>,
    /// A coleção, despachada em `Route::Collection`.
    collection: Entity<CollectionView>,
    /// A página "Liked Songs", despachada em `Route::LikedSongs`.
    liked_songs: Entity<LikedSongsView>,
    /// A página de busca, despachada em `Route::Search`.
    search_page: Entity<SearchView>,
    /// A página da shelf, despachada em `Route::Shelf`.
    shelf: Entity<ShelfView>,
    /// A página de rádio, despachada em `Route::Radio`.
    radio: Entity<RadioView>,
    /// A tela de vídeo, despachada em `Route::Video`.
    video: Entity<VideoView>,
    /// O Feed da conta ([`feed::shared`]): a shell diz quando a página
    /// dele está aberta.
    feed: Entity<FeedStore>,
    /// A página do Feed, despachada em `Route::Feed`.
    feed_page: Entity<FeedView>,
    /// Os uploads da conta ([`uploads::shared`]): a shell diz quando a página
    /// deles está aberta.
    uploads: Option<Entity<Uploads>>,
    /// A página Uploads, despachada em `Route::Uploads`.
    uploads_page: Entity<UploadsView>,
    /// O My Activity e o "Your Top Artists", despachados em
    /// `Route::MyActivity` e `Route::TopArtists`.
    activity_page: Entity<ActivityView>,
    /// A rolagem do conteúdo, por rota (a chave é [`Route::encode`]): o
    /// handle mora na SHELL porque o estado de scroll do GPUI morre com o
    /// elemento ausente — voltar para uma rota reatacha o handle DELA e a
    /// rolagem volta onde estava.
    scroll_handles: HashMap<String, ScrollHandle>,
    /// A ordem de uso dos handles (o fim é o mais recente; o começo cai
    /// no teto).
    scroll_order: VecDeque<String>,
    /// A janela aberta agora (muda na troca para o compacto e de volta).
    window: WindowSlot,
    /// O modo para o qual a janela aberta foi criada.
    window_compact: bool,
    /// Os bounds da principal guardados ao entrar no compacto; a principal
    /// que volta abre neles.
    main_bounds: Option<WindowBounds>,
    /// O foco da raiz (principal ou compacta): sem ele os atalhos não a
    /// alcançam.
    focus: FocusHandle,
    /// Devolve o foco à raiz quando o elemento que o tinha some.
    _focus_lost: Option<Subscription>,
    /// O título que a janela mostra (a faixa tocando, ou o nome do app).
    title: String,
    /// O cartão de atalhos está aberto.
    shortcuts_open: bool,
    /// O What's New está aberto ([`crate::updates`]).
    whats_new_open: bool,
    /// A gravação adiada do tamanho compacto.
    compact_save: Option<Task<()>>,
    /// Observa o tamanho da janela compacta.
    _compact_bounds: Option<Subscription>,
    /// Grava as configurações na saída (um tamanho ainda adiado).
    _quit_subscription: Subscription,
    /// A ponte da instância única: verbos e links de outras execuções chegam
    /// ao player e ao roteador por ela (ligada com [`Shell::attach_handoff`]).
    handoff: Option<Handoff>,
    /// O MPRIS (media keys, `playerctl`): ligado com
    /// [`Shell::attach_mpris`] no Linux.
    #[cfg(target_os = "linux")]
    mpris: Option<crate::mpris::Handle>,
    /// A bandeja do sistema (menu e fechar-esconde): ligada com
    /// [`Shell::attach_tray`] no Linux.
    #[cfg(target_os = "linux")]
    tray: Option<crate::tray::Handle>,
    /// Re-renderiza o shell quando a sessão muda de estado (login/logout).
    _session_subscription: Subscription,
    _max_subscription: Subscription,
    /// Se o usuário já escolheu a qualidade (o login com Max a respeita).
    quality_choice: max_login::QualityChoice,
    /// Avisa as escritas de favoritos que o TIDAL recusou.
    _favorites_subscription: Subscription,
    /// Re-renderiza o shell (e com ele a player bar) quando o player muda.
    _player_subscription: Subscription,
    /// Re-renderiza a coluna principal quando o painel da fila abre/fecha
    /// (a página recua `PAGE_RESERVE` com ele aberto).
    _queue_panel_subscription: Subscription,
    /// O painel lateral de letras mora no now playing; a shell o encaixa.
    _now_playing_subscription: Subscription,
    /// Re-renderiza o shell quando um diálogo abre ou fecha.
    _dialogs_subscription: Subscription,
    /// Re-renderiza o shell (top bar e sidebar) quando a rota muda.
    _router_subscription: Subscription,
    /// Re-renderiza o shell quando as configurações mudam (sidebar
    /// recolhida).
    _settings_subscription: Subscription,
    /// Mantém viva a energia (inibidor de sono enquanto toca e salvamento
    /// da sessão ao suspender); soltá-la desligaria os observadores.
    _power: power::PowerHandle,
}

impl Shell {
    /// Liga a instância única à janela aberta: os verbos (`show`, `next`,
    /// `play-uri`, …) e os links `tidal://` entregues por outras execuções
    /// passam a agir no player e no roteador daqui, e o `nowplaying` reflete
    /// o player. `startup_link` é o link da própria linha de comando.
    pub fn attach_handoff(
        &mut self,
        guard: Guard,
        startup_link: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.handoff = Some(handoff::attach(
            guard,
            handoff::HandoffDeps {
                player: self.player.clone(),
                settings: self.settings.clone(),
                dirs: self.dirs.clone(),
                router: self.router.clone(),
                window: self.window.clone(),
            },
            startup_link,
            cx,
        ));
    }

    /// Liga o MPRIS à janela aberta (Raise) e ao player.
    #[cfg(target_os = "linux")]
    pub fn attach_mpris(&mut self, cx: &mut Context<Self>) {
        self.mpris = Some(crate::mpris::attach(cx, &self.player, self.window.clone()));
    }

    /// Liga a bandeja à janela aberta e ao player: o menu age no player, o
    /// clique no ícone alterna a janela e fechar a janela esconde (com a
    /// bandeja à vista) ou sai.
    #[cfg(target_os = "linux")]
    pub fn attach_tray(&mut self, window: &Window, cx: &mut Context<Self>) {
        let tray = crate::tray::attach(cx, &self.player, self.window.clone());
        tray.guard_close(window, &self.settings, cx);
        self.tray = Some(tray);
    }

    /// Uma bandeja de teste no lugar da real, ligada à janela aberta.
    #[cfg(all(test, target_os = "linux"))]
    pub(crate) fn set_tray_for_test(
        &mut self,
        tray: crate::tray::Handle,
        window: &Window,
        cx: &App,
    ) {
        tray.guard_close(window, &self.settings, cx);
        self.tray = Some(tray);
    }

    /// Passa a shell para a janela recém-aberta de uma troca: os campos de
    /// texto são presos à janela (foco, cursor) e renascem nela.
    fn rebind_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dialogs.update(cx, |dialogs, cx| dialogs.close(cx));
        self.login = cx.new(|cx| {
            LoginView::new(
                self.session.clone(),
                self.settings.clone(),
                self.dirs.clone(),
                window,
                cx,
            )
        });
        self.search = cx.new(|cx| {
            SearchBar::new(
                self.session.clone(),
                self.router.clone(),
                self.player.clone(),
                window,
                cx,
            )
        });
        #[cfg(target_os = "linux")]
        if let Some(tray) = &self.tray {
            tray.guard_close(window, &self.settings, cx);
        }
        self.bind_window(window, cx);
    }

    /// O que vale para a janela em que a shell está.
    fn bind_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.window.set(window.window_handle());
        self.window_compact = self.settings.read(cx).compact;
        self.compact_save = None;
        self._compact_bounds = self.window_compact.then(|| {
            cx.observe_window_bounds(window, |this, window, cx| this.compact_resized(window, cx))
        });
        window.focus(&self.focus, cx);
        self._focus_lost = Some(cx.on_focus_lost(window, |this, window, cx| {
            window.focus(&this.focus, cx);
        }));
        self.title = window::title_for(self.player.read(cx));
        window.set_window_title(&self.title);
        cx.notify();
    }

    /// O player mudou: se o título é outro, a janela aberta o recebe (no fim
    /// do ciclo — ela pode estar no meio de um update).
    fn sync_title(&mut self, cx: &mut Context<Self>) {
        let title = window::title_for(self.player.read(cx));
        if title == self.title {
            return;
        }
        self.title.clone_from(&title);
        let slot = self.window.clone();
        cx.defer(move |cx| {
            if let Err(error) = slot
                .get()
                .update(cx, |_, window, _| window.set_window_title(&title))
            {
                log::debug!("título não aplicado: {error}");
            }
        });
    }

    /// As configurações da shell (os testes conferem o compacto por elas).
    #[cfg(test)]
    pub fn settings(&self) -> &Entity<Settings> {
        &self.settings
    }

    /// A janela aberta agora.
    #[cfg(test)]
    pub(crate) fn window_slot(&self) -> &WindowSlot {
        &self.window
    }

    pub fn new(
        session: Entity<Session>,
        player: Entity<Player>,
        settings: Entity<Settings>,
        dirs: Option<AppDirs>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // Antes das telas: o que elas guardam já nasce no idioma gravado.
        let locale = settings.read(cx).locale();
        i18n::set_current(locale);
        let login = cx
            .new(|cx| LoginView::new(session.clone(), settings.clone(), dirs.clone(), window, cx));
        // Antes das telas: elas o pegam ao nascer.
        let favorites = favorites::install(session.clone(), cx);
        crate::save_later::install(session.clone(), cx);
        // O roteador nasce na Home e mora na shell: os handlers globais
        // das ações de navegação (ligadas em `router::init`) apontam a
        // ele e correm quando nenhum elemento com foco as consumir.
        let router = cx.new(|cx| Router::new(Route::Home, cx));
        router::wire_global_actions(&router, cx);
        // O painel da fila nasce fechado; a player bar o alterna e a
        // shell reserva a coluna dele quando aberto.
        let queue_panel = cx.new(|cx| QueuePanel::new(player.clone(), router.clone(), cx));
        let player_bar = cx.new(|cx| {
            PlayerBar::new(
                player.clone(),
                queue_panel.clone(),
                router.clone(),
                settings.clone(),
                dirs.clone(),
                cx,
            )
        });
        let now_playing = cx.new(|cx| {
            NowPlaying::new(
                session.clone(),
                router.clone(),
                player.clone(),
                settings.clone(),
                dirs.clone(),
                cx,
            )
        });
        // A chrome viva: a busca do topo (sugestões com debounce); a
        // sidebar nasce depois das playlists dela.
        let search = cx
            .new(|cx| SearchBar::new(session.clone(), router.clone(), player.clone(), window, cx));
        let toasts = cx.new(|_| Toasts::default());
        toast::install(&toasts, cx);
        now_playing::install(&now_playing, cx);
        // O armazenamento de páginas e a Home. Sem diretórios
        // do app, o cache de conta cai num diretório temporário.
        let page_dirs = dirs.clone().unwrap_or_else(|| {
            log::warn!("sem diretórios do app; o cache de conta usa o temporário");
            AppDirs::under(std::env::temp_dir().join("tidalgpui").as_path())
        });
        let pages = cx.new(|cx| Pages::new(session.clone(), page_dirs.clone(), cx));
        // O Feed e o badge dele, antes da sidebar que o observa.
        let feed = feed::install(session.clone(), page_dirs.clone(), cx);
        // As playlists da conta: a sidebar, os menus e os diálogos as leem.
        let playlists = playlists::install(
            session.clone(),
            pages.clone(),
            router.clone(),
            dirs.clone(),
            cx,
        );
        let sidebar = cx.new(|cx| {
            Sidebar::new(
                playlists.clone(),
                router.clone(),
                settings.clone(),
                player.clone(),
                dirs.clone(),
                cx,
            )
        });
        let dialogs = cx.new(|cx| Dialogs::new(playlists.clone(), cx));
        dialogs::install(&dialogs, cx);
        let home = cx.new(|cx| {
            HomeView::new(
                session.clone(),
                router.clone(),
                pages.clone(),
                player.clone(),
                settings.clone(),
                dirs.clone(),
                cx,
            )
        });
        let album = cx.new(|cx| {
            AlbumView::new(
                session.clone(),
                router.clone(),
                pages.clone(),
                player.clone(),
                cx,
            )
        });
        let album_credits = cx.new(|cx| {
            AlbumCreditsView::new(
                session.clone(),
                router.clone(),
                pages.clone(),
                player.clone(),
                cx,
            )
        });
        let playlist = cx.new(|cx| {
            PlaylistView::new(
                session.clone(),
                router.clone(),
                pages.clone(),
                player.clone(),
                cx,
            )
        });
        let artist =
            cx.new(|cx| ArtistView::new(router.clone(), pages.clone(), player.clone(), cx));
        let artist_section =
            cx.new(|cx| ArtistSectionView::new(router.clone(), pages.clone(), player.clone(), cx));
        let mix = cx.new(|cx| MixView::new(router.clone(), pages.clone(), player.clone(), cx));
        // As curtidas e a seção Músicas da Coleção são a mesma tabela: uma
        // entidade com filtro e ordem, passada às duas telas (só o
        // cabeçalho difere).
        let songs = cx.new(|cx| {
            let mut table = TrackTable::new(
                pages.clone(),
                player.clone(),
                router.clone(),
                TableSource::Route(Route::LikedSongs),
                TableConfig {
                    prefix: "liked",
                    layout: TableLayout::Virtual,
                    covers: true,
                    number_with_cover: false,
                    row_cap: None,
                },
                cx,
            );
            table.enable_sorting();
            table.enable_filter(crate::messages::FILTER_TRACKS);
            table
        });
        let collection = cx.new(|cx| {
            CollectionView::new(
                session.clone(),
                router.clone(),
                pages.clone(),
                player.clone(),
                settings.clone(),
                dirs.clone(),
                songs.clone(),
                cx,
            )
        });
        pages::collection::install(&collection, cx);
        let liked_songs = cx.new(|cx| LikedSongsView::new(pages.clone(), songs.clone(), cx));
        let search_page =
            cx.new(|cx| SearchView::new(router.clone(), pages.clone(), player.clone(), cx));
        let shelf = cx.new(|cx| ShelfView::new(router.clone(), pages.clone(), player.clone(), cx));
        let radio = cx.new(|cx| {
            RadioView::new(
                session.clone(),
                router.clone(),
                pages.clone(),
                player.clone(),
                cx,
            )
        });
        let video =
            cx.new(|cx| VideoView::new(session.clone(), router.clone(), player.clone(), cx));
        let offline = offline::OfflineSwitch {
            session: session.clone(),
            settings: settings.clone(),
            dirs: dirs.clone(),
        };
        let feed_page = cx.new(|cx| {
            FeedView::new(
                feed.clone(),
                router.clone(),
                player.clone(),
                offline.clone(),
                cx,
            )
        });
        let uploads = uploads::shared(cx);
        let uploads_page = cx.new(|cx| UploadsView::new(uploads.clone(), router.clone(), cx));
        let history = cx.new(|cx| HistoryView::new(router.clone(), player.clone(), cx));
        let activity_page =
            cx.new(|cx| ActivityView::new(session.clone(), router.clone(), player.clone(), cx));
        let downloads = cx.new(|cx| {
            DownloadsView::new(
                router.clone(),
                pages.clone(),
                player.clone(),
                offline.clone(),
                cx,
            )
        });
        let save_later =
            cx.new(|cx| SaveLaterView::new(router.clone(), player.clone(), offline.clone(), cx));
        // A checagem manual de update, antes dos Ajustes (eles a observam).
        crate::updates::install(settings.read(cx).update_url.clone(), cx);
        // O What's New abre uma vez por versão; a versão é gravada já.
        let seen = settings.read(cx).whats_new_seen.clone();
        let whats_new_open =
            crate::updates::whats_new_due(seen.as_deref(), crate::updates::RUNNING);
        if seen.as_deref() != Some(crate::updates::RUNNING) {
            let save_dirs = dirs.clone();
            settings.update(cx, |settings, _| {
                if let Err(error) =
                    settings.set_whats_new_seen(crate::updates::RUNNING, save_dirs.as_ref())
                {
                    log::warn!("não foi possível gravar a versão vista: {error}");
                }
            });
        }
        let settings_page = cx.new(|cx| {
            SettingsView::new(
                router.clone(),
                player.clone(),
                offline.clone(),
                dirs.clone(),
                cx,
            )
        });
        // O rodapé do modal da pílula abre os Ajustes na Reprodução.
        player_bar.update(cx, |bar, cx| {
            bar.set_settings_page(settings_page.clone(), cx)
        });
        let profile_page = cx.new(|cx| ProfileView::new(router.clone(), session.clone(), cx));
        let blocked_page =
            cx.new(|cx| BlockedView::new(router.clone(), player.clone(), session.clone(), cx));
        let equalizer = cx.new(|cx| {
            EqualizerView::new(
                player.clone(),
                session.clone(),
                settings.clone(),
                dirs.clone(),
                cx,
            )
        });
        let theme = settings.read(cx).theme;
        theme::apply(theme, cx);
        let session_subscription = cx.observe(&session, |this, _, cx| this.session_changed(cx));
        let quality_choice = max_login::QualityChoice::load(settings.read(cx), dirs.as_ref());
        let max_subscription = cx.subscribe(&session, |this, _, _: &MaxSignIn, cx| {
            this.max_signed_in(cx)
        });
        let favorites_subscription = cx.subscribe(&favorites, |this, _, refused, cx| {
            this.toasts
                .update(cx, |toasts, cx| toasts.error(refused.0, cx));
        });
        let player_subscription = cx.observe(&player, |this, _, cx| {
            this.sync_title(cx);
            cx.notify();
        });
        let router_subscription = cx.observe(&router, |this, _, cx| this.route_changed(cx));
        let queue_panel_subscription = cx.observe(&queue_panel, |_, _, cx| cx.notify());
        let now_playing_subscription = cx.observe(&now_playing, |_, _, cx| cx.notify());
        let dialogs_subscription = cx.observe(&dialogs, |_, _, cx| cx.notify());
        let settings_subscription = cx.observe(&settings, |this, _, cx| this.settings_changed(cx));
        // A energia: inibidor de sono enquanto toca e salvamento da sessão
        // quando o sistema avisa que vai dormir (o ack é a sessão de fila).
        let _power = power::attach(cx, &player);
        let quit_subscription = cx.on_app_quit(|this, cx| {
            this.save_settings(cx);
            std::future::ready(())
        });
        let mut this = Self {
            window: WindowSlot::new(window.window_handle()),
            window_compact: false,
            main_bounds: None,
            focus: cx.focus_handle(),
            page_top: Rc::default(),
            about_attempts: 0,
            _focus_lost: None,
            title: String::new(),
            shortcuts_open: false,
            whats_new_open,
            compact_save: None,
            _compact_bounds: None,
            _quit_subscription: quit_subscription,
            session,
            player,
            player_bar,
            now_playing,
            queue_panel,
            login,
            router,
            settings,
            dirs,
            sidebar,
            search,
            toasts,
            dialogs,
            favorites,
            pages,
            home,
            album,
            album_credits,
            playlist,
            history,
            downloads,
            save_later,
            settings_page,
            profile_page,
            blocked_page,
            equalizer,
            theme,
            locale,
            offline,
            artist,
            artist_section,
            mix,
            collection,
            liked_songs,
            search_page,
            shelf,
            radio,
            video,
            feed,
            feed_page,
            uploads,
            uploads_page,
            activity_page,
            scroll_handles: HashMap::new(),
            scroll_order: VecDeque::new(),
            handoff: None,
            #[cfg(target_os = "linux")]
            mpris: None,
            #[cfg(target_os = "linux")]
            tray: None,
            _favorites_subscription: favorites_subscription,
            _session_subscription: session_subscription,
            _max_subscription: max_subscription,
            quality_choice,
            _player_subscription: player_subscription,
            _queue_panel_subscription: queue_panel_subscription,
            _now_playing_subscription: now_playing_subscription,
            _dialogs_subscription: dialogs_subscription,
            _router_subscription: router_subscription,
            _settings_subscription: settings_subscription,
            _power,
        };
        this.bind_window(window, cx);
        // A rota inicial (Home) já entra carregada.
        this.route_changed(cx);
        this
    }

    /// O roteador da shell (os testes navegam por ele).
    #[cfg(test)]
    pub fn router(&self) -> &Entity<Router> {
        &self.router
    }

    /// A busca do topo (os testes semeiam as recentes por ela).
    #[cfg(test)]
    pub fn search(&self) -> &Entity<SearchBar> {
        &self.search
    }

    /// O player da shell (os testes conferem o EQ em vigor nele).
    #[cfg(test)]
    pub fn player_for_test(&self) -> &Entity<Player> {
        &self.player
    }

    /// A barra do player (o teste das setas foca o volume por ela).
    #[cfg(test)]
    pub fn player_bar_for_test(&self) -> &Entity<PlayerBar> {
        &self.player_bar
    }

    /// Há um "About" pedido para o artista que a rolagem ainda não levou
    /// à vista (só testes).
    #[cfg(test)]
    pub fn about_pending_for_test(&self, id: tidalgpui_model::ArtistId, cx: &App) -> bool {
        self.artist.read(cx).about_pending(id, cx)
    }

    /// O armazenamento de páginas da shell (os testes conferem por ele).
    #[cfg(test)]
    pub fn pages(&self) -> &Entity<Pages> {
        &self.pages
    }

    /// A página de álbum da shell (os testes tocam a tabela por ela).
    #[cfg(test)]
    pub fn album_view(&self) -> &Entity<AlbumView> {
        &self.album
    }

    /// A página de histórico da shell.
    #[cfg(test)]
    pub fn history_view(&self) -> &Entity<HistoryView> {
        &self.history
    }

    /// A página de playlist da shell (os testes tocam a tabela por ela).
    #[cfg(test)]
    pub fn playlist_view(&self) -> &Entity<PlaylistView> {
        &self.playlist
    }

    /// A Home da shell (os testes conferem as seções finais por ela).
    #[cfg(test)]
    pub fn home_view(&self) -> &Entity<HomeView> {
        &self.home
    }

    /// A Coleção da shell (os testes conferem os grids por ela).
    #[cfg(test)]
    pub fn collection_view(&self) -> &Entity<CollectionView> {
        &self.collection
    }

    /// As curtidas da shell (a mesma tabela da seção Músicas).
    #[cfg(test)]
    pub fn liked_songs_view(&self) -> &Entity<LikedSongsView> {
        &self.liked_songs
    }

    /// A tela de vídeo da shell (os testes abrem `Route::Video` por ela).
    #[cfg(test)]
    pub fn video_view(&self) -> &Entity<VideoView> {
        &self.video
    }

    /// A cada navegação, garante a página da rota corrente carregada no
    /// armazenamento — o seam que as telas observam: todas as rotas são
    /// despachadas no [`Shell::content_area`].
    fn route_changed(&mut self, cx: &mut Context<Self>) {
        let current = self.router.read(cx).current().clone();
        self.pages
            .update(cx, |pages, cx| pages.ensure_loaded(&current, cx));
        self.feed
            .update(cx, |feed, cx| feed.set_visiting(current == Route::Feed, cx));
        if let Some(uploads) = &self.uploads {
            uploads.update(cx, |uploads, cx| {
                uploads.set_visiting(current == Route::Uploads, cx)
            });
        }
        // Ids de favoritos que não vieram se pedem de novo.
        self.favorites
            .update(cx, |favorites, cx| favorites.refresh(cx));
        cx.notify();
    }

    /// Login com Max: a qualidade pedida sobe para Max, gravada e no player.
    fn max_signed_in(&mut self, cx: &mut Context<Self>) {
        let Some(quality) = self.quality_choice.upgrade() else {
            return;
        };
        let dirs = self.dirs.clone();
        self.settings.update(cx, |settings, cx| {
            if let Err(error) = settings.set_tidal_quality(quality, dirs.as_ref()) {
                log::warn!("não foi possível gravar a qualidade: {error}");
            }
            cx.notify();
        });
        self.player
            .update(cx, |player, cx| player.set_quality(quality, cx));
    }

    /// As configurações mudaram: o tema e o idioma novos valem na hora.
    fn settings_changed(&mut self, cx: &mut Context<Self>) {
        let quality = self.settings.read(cx).tidal_quality;
        self.quality_choice.observe(quality, self.dirs.as_ref());
        let locale = self.settings.read(cx).locale();
        if locale != self.locale {
            self.locale = locale;
            i18n::set_current(locale);
            // O TIDAL responde no idioma da interface: a API troca o
            // `locale` e as páginas em cache são refeitas já no novo.
            self.session
                .update(cx, |session, _| session.apply_locale(locale));
            self.pages.update(cx, |pages, cx| pages.refresh_all(cx));
            #[cfg(target_os = "linux")]
            if let Some(tray) = &self.tray {
                tray.relabel();
            }
            // Nem toda tela observa as configurações: redesenha todas.
            cx.refresh_windows();
        }
        let theme = self.settings.read(cx).theme;
        if theme != self.theme {
            self.theme = theme;
            theme::apply(theme, cx);
        }
        let content = ContentFilter::from_settings(self.settings.read(cx));
        self.player
            .update(cx, |player, cx| player.set_content_filter(content, cx));
        cx.notify();
    }

    /// A sessão mudou (o login chegou depois de a janela abrir): a rota
    /// corrente carrega agora que há API — com o idioma que a interface
    /// usa (o login pode ter vindo depois da troca).
    fn session_changed(&mut self, cx: &mut Context<Self>) {
        let locale = self.settings.read(cx).locale();
        self.session
            .update(cx, |session, _| session.apply_locale(locale));
        self.route_changed(cx);
    }

    /// O toggle da sidebar (Ctrl+B): inverte `sidebar_collapsed` nas
    /// configurações e grava o arquivo (quando há diretórios).
    /// Na janela estreita o rail é fixo e o atalho não faz nada.
    /// O "Go online": desliga o modo ligado à mão (ou sonda a rede, no
    /// offline automático) e pede a página da rota de novo.
    fn go_online(&mut self, cx: &mut Context<Self>) {
        if self.offline.manual(cx) {
            self.offline.set(false, cx);
        } else {
            self.session.update(cx, |session, cx| session.reconnect(cx));
        }
        let route = self.router.read(cx).current().clone();
        self.pages
            .update(cx, |pages, cx| pages.ensure_loaded(&route, cx));
    }

    fn toggle_sidebar(&mut self, window: &Window, cx: &mut Context<Self>) {
        if is_narrow(window) {
            return;
        }
        let dirs = self.dirs.clone();
        if let Err(error) = self.settings.update(cx, |settings, _| {
            settings.toggle_sidebar_collapsed(dirs.as_ref())
        }) {
            log::warn!("não foi possível gravar o estado da sidebar: {error}");
        }
    }

    /// O handle de rolagem da rota — criado na primeira visita, reatado em
    /// todas as outras (a rolagem é da ROTA, não da janela). No teto, o
    /// handle menos usado recentemente cai (a rota volta ao topo quando
    /// voltar a ser visitada, como o histórico inteiro).
    fn scroll_handle_for(&mut self, route: &Route) -> ScrollHandle {
        let key = route.encode();
        if let Some(handle) = self.scroll_handles.get(&key) {
            let position = self
                .scroll_order
                .iter()
                .position(|used| used == &key)
                .expect("handle na fila de uso");
            self.scroll_order.remove(position);
            self.scroll_order.push_back(key);
            return handle.clone();
        }
        if self.scroll_order.len() >= SCROLL_HANDLES_CAP
            && let Some(oldest) = self.scroll_order.pop_front()
        {
            self.scroll_handles.remove(&oldest);
        }
        let handle = ScrollHandle::new();
        self.scroll_handles.insert(key.clone(), handle.clone());
        self.scroll_order.push_back(key);
        handle
    }

    /// O handle de rolagem da rota (o teste define e confere o offset por
    /// aqui — é o seam da restauração).
    #[cfg(test)]
    pub fn scroll_handle_for_test(&mut self, route: &Route) -> ScrollHandle {
        self.scroll_handle_for(route)
    }

    /// A página da rota corrente: o despacho da coluna principal — cada
    /// rota resolve na sua tela, nenhuma fica em branco. A área que rola
    /// carrega o handle DA ROTA: o `overflow_y_scrollbar` do kit guardaria
    /// o offset no estado da janela, que morre com o elemento ausente —
    /// aqui o handle sobrevive na shell e o voltar/avançar restaura a
    /// rolagem (a estrutura espelha o do kit: wrapper → bounce → área →
    /// conteúdo de altura mínima cheia, scrollbar sobreposto).
    fn content_area(&mut self, route: &Route, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let inset = if narrow {
            layout::NARROW_SIDE_INSET
        } else {
            layout::PAGE_SIDE_INSET
        };
        let handle = self.scroll_handle_for(route);
        // (Bio) A página do artista pede para trazer o "About" à vista.
        if let Route::Artist(id) = route {
            self.about_scroll(*id, &handle, cx);
        }
        // A altura real do overlay (com o banner offline quando há): o
        // recuo da página, o topo da barra fixa e a régua usam a mesma.
        let overlay = self.overlay_height(cx);
        let sticky = self.sticky_bar(route, &handle, inset, cx);
        let page_top = self.page_top.clone();
        let page: AnyElement = match route {
            Route::Home => self.home.clone().into_any_element(),
            Route::Album(_) => self.album.clone().into_any_element(),
            Route::AlbumCredits(_) => self.album_credits.clone().into_any_element(),
            Route::Playlist(_) => self.playlist.clone().into_any_element(),
            Route::Artist(_) | Route::ArtistTopTracks(_) => self.artist.clone().into_any_element(),
            Route::ArtistSection(_, _) => self.artist_section.clone().into_any_element(),
            Route::Mix(_) => self.mix.clone().into_any_element(),
            Route::Collection => self.collection.clone().into_any_element(),
            Route::LikedSongs => self.liked_songs.clone().into_any_element(),
            Route::Search { .. } => self.search_page.clone().into_any_element(),
            Route::Explore | Route::Shelf { .. } => self.shelf.clone().into_any_element(),
            Route::Feed => self.feed_page.clone().into_any_element(),
            Route::Uploads => self.uploads_page.clone().into_any_element(),
            Route::MyActivity | Route::TopArtists => self.activity_page.clone().into_any_element(),
            Route::Radio(_) => self.radio.clone().into_any_element(),
            Route::Video(_) => self.video.clone().into_any_element(),
            Route::Downloads => self.downloads.clone().into_any_element(),
            Route::History => self.history.clone().into_any_element(),
            Route::Equalizer => self.equalizer.clone().into_any_element(),
            Route::Blocked => self.blocked_page.clone().into_any_element(),
            Route::SaveForLater => self.save_later.clone().into_any_element(),
            Route::Settings => self.settings_page.clone().into_any_element(),
            Route::Profile => self.profile_page.clone().into_any_element(),
        };
        // Com o modo offline ligado, a página que não pôde ser lida diz por
        // quê e oferece a saída.
        let unread = self.offline.manual(cx)
            && self.session.read(cx).is_offline()
            && matches!(
                self.pages.read(cx).page(route),
                Some(Loadable::Failed { offline: true, .. })
            );
        let page = if unread {
            offline::blank(&self.offline, cx.tidal(), cx)
        } else {
            page
        };
        let area = div()
            .id(format!("scroll-{}", route.encode()))
            .size_full()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .lock_scroll_axis()
            .track_scroll(&handle)
            .child(
                v_flex()
                    .on_children_prepainted(move |children, _, _| {
                        // O topo da coluna: o recuo do overlay é interno e
                        // fica fora da medida do cabeçalho (par do `.pt()`
                        // na `page-column` abaixo: ambos usam o overlay e
                        // mudam juntos).
                        page_top.set(
                            children
                                .first()
                                .map(|bounds| f32::from(bounds.top()) - overlay),
                        );
                    })
                    .id("page-column")
                    .test_support()
                    // `flex_none`: sem isso o item flex encolhe de volta à
                    // altura da área e nada transborda (o mesmo que o
                    // `overflow_y_scrollbar` do kit faz no conteúdo dele).
                    .flex_none()
                    .h_auto()
                    .min_h_full()
                    .w_full()
                    // O recuo do overlay: a página nasce abaixo da barra e
                    // rola por baixo dela (par do desconto no `page_top`
                    // acima: ambos usam o overlay e mudam juntos).
                    .pt(px(overlay))
                    .px(px(inset))
                    .pb(px(layout::CONTENT_BOTTOM_PADDING))
                    .child(page),
            );
        v_flex()
            .id("content-area")
            .flex_1()
            .min_h_0()
            .relative()
            // O eixo rolado do wrapper também fica recortado: sem isso o
            // item flex não abre mão do mínimo do conteúdo e a área não
            // transborda (o mesmo que o `overflow_y_scrollbar` do kit
            // faz no wrapper dele).
            .overflow_hidden()
            .child(ScrollBounce::new("content-bounce", &handle, area))
            // A régua começa abaixo do overlay (o polegar não fica sob a
            // barra): o trilho é o do kit, só que insetado no overlay.
            .child(
                div()
                    .id("content-scrollbar")
                    .test_support()
                    .absolute()
                    .top(px(overlay))
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .child(
                        Scrollbar::vertical(&handle)
                            .id("content-scrollbar-bar")
                            .viewport_from_layout(),
                    ),
            )
            // A barra fixa encaixa abaixo do overlay: o topo da coluna é
            // dele (com o clique dele), então a barra nasceria embaixo.
            .children(sticky.map(|bar| {
                div()
                    .absolute()
                    .top(px(overlay))
                    .left_0()
                    .right_0()
                    .child(bar)
                    .into_any_element()
            }))
            .into_any_element()
    }

    /// A altura que o overlay ocupa no topo da coluna: a barra fixa mais
    /// o banner offline quando a sessão está sem rede (o recuo da página
    /// e a régua usam a mesma).
    fn overlay_height(&self, cx: &App) -> f32 {
        layout::HEADER_HEIGHT
            + if self.offline.session.read(cx).is_offline() {
                offline::OFFLINE_BANNER_HEIGHT
            } else {
                0.0
            }
    }

    /// Onde o cabeçalho da página termina, a contar do topo dela, pela
    /// medida do último quadro.
    fn header_height(&self, end: &pages::header::HeaderEnd) -> Option<f32> {
        Some(end.get()? - self.page_top.get()?)
    }

    /// A rolagem que põe o "About" do artista logo abaixo da barra fixa
    /// (a bio começa um vão abaixo do fim das abas). O pedido vale até a
    /// rolagem pegar: a pintura prende o offset no máximo das métricas do
    /// quadro anterior, e a troca de aba deixa o conteúdo mais alto — sem
    /// a repetição, o pedido se perde no clamp.
    fn about_scroll(
        &mut self,
        id: tidalgpui_model::ArtistId,
        handle: &ScrollHandle,
        cx: &mut Context<Self>,
    ) {
        if !self
            .artist
            .read_with(cx, |artist, cx| artist.about_pending(id, cx))
        {
            self.about_attempts = 0;
            return;
        }
        let Some(tabs) = self.header_height(self.artist.read(cx).tabs_end()) else {
            return;
        };
        let offset = (tabs + space::SCALE[6] - pages::header::STICKY_HEIGHT).max(0.);
        // Com a bio curta, o máximo rolável fica abaixo do pedido: mira o
        // mínimo entre os dois, com tolerância de 1 px — e um teto de
        // quadros consome o pedido de qualquer forma.
        let max = f32::from(handle.max_offset().y);
        let target = offset.min(max);
        self.about_attempts += 1;
        if (f32::from(handle.offset().y) + target).abs() < 1.0
            || self.about_attempts >= ABOUT_SCROLL_ATTEMPTS
        {
            self.artist
                .update(cx, |artist, cx| artist.take_about(id, cx));
            self.about_attempts = 0;
        } else {
            handle.set_offset(point(px(0.), px(-target)));
        }
    }

    /// A barra fixa das páginas de coleção (álbum, playlist, mix, Liked
    /// Songs, artista e rádio): entra quando o cabeçalho rolou para fora da
    /// vista e repete o título e as ações dele. A rolagem avisa a shell (o
    /// elemento que rola pertence a ela), então a barra aparece no quadro
    /// seguinte.
    fn sticky_bar(
        &self,
        route: &Route,
        handle: &ScrollHandle,
        inset: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let end = match route {
            Route::Album(_) => self.album.read(cx).header_end(),
            Route::Playlist(_) => self.playlist.read(cx).header_end(),
            Route::Mix(_) => self.mix.read(cx).header_end(),
            Route::LikedSongs => self.liked_songs.read(cx).header_end(),
            Route::Artist(_) => self.artist.read(cx).header_end(),
            Route::Radio(_) => self.radio.read(cx).header_end(),
            _ => return None,
        };
        let header = self.header_height(end)?;
        // O cabeçalho some sob o overlay: a barra entra quando o fim dele
        // passa da base do overlay (não do topo da coluna).
        let overlay = self.overlay_height(cx);
        if !pages::header::sticky_visible(-f32::from(handle.offset().y), header - overlay) {
            return None;
        }
        let sticky = match route {
            Route::Album(_) => self.album.read(cx).sticky(cx),
            Route::Playlist(_) => self.playlist.read(cx).sticky(cx),
            Route::Mix(_) => self.mix.read(cx).sticky(cx),
            Route::LikedSongs => self.liked_songs.read(cx).sticky(cx),
            Route::Artist(_) => self.artist.read(cx).sticky(cx),
            Route::Radio(_) => self.radio.read(cx).sticky(self.radio.clone()),
            _ => None,
        }?;
        Some(pages::header::sticky_bar(sticky, inset, cx.tidal(), cx))
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // O zoom gravado vale na janela: aplicado aqui, vale em toda
        // janela nova e em troca de modo, sem depender de quem mudou a
        // preferência. Com o zoom em 100%, nada muda (o `rem` da janela
        // segue o padrão dela).
        let scale = self.settings.read(cx).ui_scale;
        if (scale - 1.0).abs() > f32::EPSILON {
            let rem = px(16.0 * scale);
            if window.rem_size() != rem {
                window.set_rem_size(rem);
            }
        }
        if self.window_compact {
            return self.compact_view(window, cx).into_any_element();
        }
        let tidal = cx.tidal().clone();
        // Fora de `SignedIn` a área de conteúdo mostra a tela de login;
        // sidebar, top bar e player bar continuam (a top bar mostra o avatar
        // só no SignedIn).
        let signed_in = matches!(self.session.read(cx).state(), AuthState::SignedIn { .. });
        let queue_open = self.queue_panel.read(cx).is_open();
        let content: AnyElement = if signed_in {
            let route = self.router.read(cx).current().clone();
            let page = self
                .content_area(&route, is_narrow(window), cx)
                .into_any_element();
            if queue_open {
                // O painel da fila abre a própria coluna: a página termina
                // 8 px antes dele, como o `page_reserve` do TIDAL desktop
                // (nada é coberto).
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .mr(px(PAGE_RESERVE))
                    .child(page)
                    .into_any_element()
            } else {
                page
            }
        } else {
            login_area(&self.login).into_any_element()
        };
        // Uma única linha superior, desenhada pelo app: a barra de título
        // dentro da coluna principal contém a top bar e os controles de janela
        // do GPUI-KIT no fim à direita; a linha inteira arrasta a janela.
        // O Ctrl+B (recolher a sidebar) chega aqui porque nenhum elemento
        // com foco o consome.
        let root = h_flex()
            .id("shell-root")
            .test_support()
            .track_focus(&self.focus)
            .key_context(keys::CONTEXT);
        let root = Self::main_shortcuts(Self::player_shortcuts(root, cx), cx);
        let lyrics_panel = if signed_in {
            self.now_playing
                .update(cx, |now, cx| now.lyrics_panel(window, cx))
        } else {
            None
        };
        let shortcuts = self.shortcuts_open.then(|| self.shortcuts_card(window, cx));
        let whats_new = self.whats_new_open.then(|| self.whats_new_card(window, cx));
        root.on_action(
            cx.listener(|this, _: &ToggleSidebar, window, cx| this.toggle_sidebar(window, cx)),
        )
        .on_action(
            cx.listener(|this, _: &whats_new::ShowWhatsNew, _, cx| this.show_whats_new(true, cx)),
        )
        .on_action(
            cx.listener(|this, _: &ToggleCompact, window, cx| this.toggle_compact(window, cx)),
        )
        .on_action(cx.listener(|this, _: &offline::GoOnline, _, cx| this.go_online(cx)))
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
                .relative()
                // A barra superior flutua sobre a coluna: o conteúdo da
                // página nasce com o recuo do header e rola por baixo da
                // barra (a sidebar fica fora do overlay). O overlay vem
                // depois do conteúdo para pintar por cima dele e ocupar o
                // clique.
                .child(content)
                .child(
                    v_flex()
                        .id("top-bar-overlay")
                        .test_support()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .occlude()
                        .child(
                            TitleBar::new()
                                // Sem isto o X do kit remove a janela por conta
                                // própria, sem passar pela regra da bandeja.
                                .on_close_window(cx.listener(|this, _, window, cx| {
                                    this.request_close(window, cx);
                                }))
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
                                    self.settings.clone(),
                                    is_narrow(window),
                                )),
                        )
                        .children(offline::banner(&self.offline, &tidal, cx)),
                ),
        )
        // O painel lateral de letras encaixa à direita da coluna (o now
        // playing, quando aberto, passa por cima dele).
        .children(lyrics_panel)
        // O now playing sobe sobre a coluna e a sidebar; a player bar
        // fica por cima dele (o TIDAL mantém a barra no pé) e o painel
        // da fila, por último, sobre ambos.
        .when(self.player.read(cx).now_playing_open(), |root| {
            root.child(self.now_playing.clone())
        })
        // O player bar flutua sobre a base, largura total.
        .child(self.player_bar.clone())
        // O painel da fila flutua sobre a coluna, à direita.
        .child(self.queue_panel.clone())
        .children(shortcuts)
        .children(whats_new)
        .when(self.dialogs.read(cx).is_open(), |root| {
            root.child(self.dialogs.clone())
        })
        .child(self.toasts.clone())
        .into_any_element()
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
