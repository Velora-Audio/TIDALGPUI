//! O roteador da navegação: a entidade [`Router`] guarda o histórico
//! voltar/avançar do app (pilha com teto de 60 e índice, como no desktop
//! do TIDAL) e a rota corrente que as telas observam.
//!
//! [`Route`] enumera as telas e [`Route::encode`] dá a chave estável e
//! única de cada rota — o sal da restauração de rolagem das tarefas
//! seguintes. [`parse_tidal_uri`] abre os links do TIDAL que chegam de
//! fora (`tidal://…`, `tidal:…` e os endereços de `tidal.com`) em rotas:
//! parse local, sem rede e sem async. As teclas Alt+←/→ produzem as
//! ações [`Back`]/[`Forward`], ligadas em [`init`] e ligadas ao roteador
//! pela shell com [`wire_global_actions`].

#[cfg(test)]
mod tests;

use gpui_kit::{App, Context, Entity, KeyBinding, actions};
use tidalgpui_model as model;

actions!(nav, [Back, Forward]);

/// Teto do histórico: acima de 60 entradas a mais antiga cai (o desktop
/// do TIDAL descarta pelo começo da pilha).
const HISTORY_CAP: usize = 60;

/// Uma seção da página do artista em tamanho cheio (T24): cada carrossel
/// da página (`artist.rs`) abre a sua variante numa grade virtualizada
/// paginada (`artist_section.rs`). `Copy`: a seção viaja junto da rota
/// (que deriva `Hash`) sem custo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArtistSection {
    Albums,
    SinglesEps,
    Compilations,
    LiveAlbums,
    AppearsOn,
    Playlists,
    Videos,
    Related,
}

impl ArtistSection {
    /// A chave estável da seção (na `encode` da rota e nos ids de teste).
    pub fn key(self) -> &'static str {
        match self {
            Self::Albums => "albums",
            Self::SinglesEps => "singles",
            Self::Compilations => "compilations",
            Self::LiveAlbums => "live-albums",
            Self::AppearsOn => "appears-on",
            Self::Playlists => "playlists",
            Self::Videos => "videos",
            Self::Related => "related",
        }
    }

    /// Todas as variantes, na ordem da página do artista (T23).
    pub const ALL: [Self; 8] = [
        Self::Albums,
        Self::SinglesEps,
        Self::Compilations,
        Self::LiveAlbums,
        Self::AppearsOn,
        Self::Playlists,
        Self::Videos,
        Self::Related,
    ];
}

/// A semente da rádio: uma faixa ou um artista (a página é da Task 12; o
/// now playing só navega para ela).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RadioSeed {
    Track(model::TrackId),
    Artist(model::ArtistId),
}

impl RadioSeed {
    /// A chave estável da semente (`track:123`, `artist:9`).
    pub fn encode(&self) -> String {
        match self {
            RadioSeed::Track(id) => format!("track:{}", id.0),
            RadioSeed::Artist(id) => format!("artist:{}", id.0),
        }
    }
}

/// Todas as telas que a coluna principal pode mostrar.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Route {
    Home,
    /// A página Explore do TIDAL (`pages/explore`).
    Explore,
    /// O Feed da conta: lançamentos e mixes novos.
    Feed,
    /// A página Uploads: a fila de envio e os lançamentos da conta.
    Uploads,
    /// O My Activity: os artistas do mês no TIDAL e o que este computador
    /// contou.
    MyActivity,
    /// "Your Top Artists": o ranking do mês escolhido no My Activity.
    TopArtists,
    Search {
        query: String,
    },
    Collection,
    Album(model::AlbumId),
    /// Os créditos do álbum (T14: aqui o esqueleto; a página é da T19).
    AlbumCredits(model::AlbumId),
    Artist(model::ArtistId),
    ArtistTopTracks(model::ArtistId),
    /// Uma seção da página do artista em tamanho cheio (T24).
    ArtistSection(model::ArtistId, ArtistSection),
    Playlist(model::PlaylistId),
    Mix(model::MixId),
    Shelf {
        title: String,
        path: String,
    },
    LikedSongs,
    /// A página de rádio da semente (F4/T12); a navegação existe desde o
    /// now playing (Task 11), que ainda não a desenha.
    Radio(RadioSeed),
    /// A tela do vídeo (F8): o quadro 16:9, o título e o PiP — os dados
    /// vêm do card que abriu (o player guarda o vídeo corrente).
    Video(model::VideoId),
    /// Os downloads da conta: fila, coleções mantidas e faixas guardadas.
    Downloads,
    /// O histórico de escutas guardado neste computador.
    History,
    /// O "Save for Later" da conta.
    SaveForLater,
    /// A página do equalizador (F7/T2): bandas, presets e AutoEq por
    /// modelo, persistidos por conta. Como os Ajustes, sem catálogo.
    Equalizer,
    /// Os artistas e as faixas bloqueados (Ajustes).
    Blocked,
    /// A tela de ajustes do app.
    Settings,
    /// O perfil da conta: nome, id e as playlists dela.
    Profile,
}

impl Route {
    /// A chave estável e única da rota (ex.: `"album:123"`,
    /// `"shelf:pages/data/x"`): a mesma rota tem sempre a mesma chave e
    /// rotas distintas nunca colidem. O título da prateleira não entra —
    /// a página é o caminho; é a chave de rolagem das telas.
    pub fn encode(&self) -> String {
        match self {
            Route::Home => "home".into(),
            Route::Explore => "explore".into(),
            Route::Feed => "feed".into(),
            Route::Uploads => "uploads".into(),
            Route::MyActivity => "my-activity".into(),
            Route::TopArtists => "top-artists".into(),
            Route::Search { query } => format!("search:{query}"),
            Route::Collection => "collection".into(),
            Route::Album(id) => format!("album:{id}"),
            Route::AlbumCredits(id) => format!("album-credits:{id}"),
            Route::Artist(id) => format!("artist:{id}"),
            Route::ArtistTopTracks(id) => format!("toptracks:{id}"),
            Route::ArtistSection(id, section) => {
                format!("artist-section:{id}:{}", section.key())
            }
            Route::Playlist(id) => format!("playlist:{id}"),
            Route::Mix(id) => format!("mix:{id}"),
            Route::Shelf { path, .. } => format!("shelf:{path}"),
            Route::LikedSongs => "liked".into(),
            Route::Radio(seed) => format!("radio:{}", seed.encode()),
            Route::Video(id) => format!("video:{id}"),
            Route::Downloads => "downloads".into(),
            Route::History => "history".into(),
            Route::SaveForLater => "save-for-later".into(),
            Route::Equalizer => "equalizer".into(),
            Route::Blocked => "blocked".into(),
            Route::Settings => "settings".into(),
            Route::Profile => "profile".into(),
        }
    }
}

/// O roteador da navegação: dono do histórico voltar/avançar.
///
/// Pilha simples + índice (não ações-desfazer): `open` empurra, `back`/
/// `forward` só movem o índice — quem carrega os dados de cada rota é o
/// armazenamento de páginas, que observa esta entidade.
pub struct Router {
    history: Vec<Route>,
    index: usize,
}

impl Router {
    /// O roteador nascendo em `first` (no app, `Route::Home`).
    pub fn new(first: Route, _cx: &mut Context<Self>) -> Self {
        Self {
            history: vec![first],
            index: 0,
        }
    }

    /// Abre `route`: trunca o futuro (o avanço anterior some, como em
    /// todo navegador), empurra a rota e apara o histórico pelo começo
    /// quando passa do teto.
    ///
    /// Reabrir a rota CORRENTE não empurra: a página viva fica onde está
    /// (60 cliques no mesmo item não enchem a pilha de duplicatas) — o
    /// recarregar é do armazenamento de páginas (T8), que NUNCA re-busca
    /// uma página `Ready`, e a rolagem é da rota (o handle sobrevive na
    /// shell), então ficar no lugar é o comportamento certo.
    pub fn open(&mut self, route: Route, cx: &mut Context<Self>) {
        // A rota corrente reaberta fica: sem duplicatas no histórico.
        if self.history[self.index] == route {
            return;
        }
        self.history.truncate(self.index + 1);
        self.history.push(route);
        if self.history.len() > HISTORY_CAP {
            self.history.remove(0);
        }
        self.index = self.history.len() - 1;
        cx.notify();
    }

    /// Volta uma entrada no histórico; devolve a rota corrente depois de
    /// mover, ou `None` quando o histórico já está no começo.
    pub fn back(&mut self, cx: &mut Context<Self>) -> Option<Route> {
        if !self.can_back() {
            return None;
        }
        self.index -= 1;
        cx.notify();
        Some(self.history[self.index].clone())
    }

    /// Avança uma entrada no histórico; devolve a rota corrente depois de
    /// mover, ou `None` quando não há futuro (o `open` o truncou).
    pub fn forward(&mut self, cx: &mut Context<Self>) -> Option<Route> {
        if !self.can_forward() {
            return None;
        }
        self.index += 1;
        cx.notify();
        Some(self.history[self.index].clone())
    }

    /// A rota corrente — a que a tela mostra.
    pub fn current(&self) -> &Route {
        &self.history[self.index]
    }

    /// Há histórico para voltar?
    pub fn can_back(&self) -> bool {
        self.index > 0
    }

    /// Há histórico para avançar?
    pub fn can_forward(&self) -> bool {
        self.index + 1 < self.history.len()
    }
}

/// Abre um deep link do TIDAL em uma rota: `tidal://album/123`,
/// `tidal://playlist/<uuid>`, `tidal:album:123`, `tidal://mix/<uuid>`, a
/// busca `tidal://search/<q>` (consulta em `%XX`, decodificada) e os
/// endereços da web `https://tidal.com/browse/album/123` (também
/// `listen.tidal.com`, com ou sem o degrau `browse`, com query ou
/// fragmento). Links de FAIXA não viram rota: sem tela de faixa, e achar
/// o álbum dela exigiria rede — exceto `…/album/ID/track/ID`, que nomeia
/// o álbum no próprio caminho. Vídeos (`tidal:video:<id>`) abrem a tela
/// de vídeo (F8). O que não é link do TIDAL volta `None`.
pub fn parse_tidal_uri(input: &str) -> Option<Route> {
    let input = input.trim();
    let mut segments: Vec<&str> = if let Some(rest) = input.strip_prefix("tidal://") {
        // A busca: a consulta é o resto do caminho, decodificado (o
        // deep link do app; na web a consulta viaja na query string,
        // que o `path_segments` descarta).
        if let Some(route) = search_route(rest) {
            return Some(route);
        }
        let mut segments = path_segments(rest);
        // Um host da web logo depois do esquema (`tidal://tidal.com/…`).
        if segments.first().is_some_and(|host| is_web_host(host)) {
            segments.remove(0);
        }
        segments
    } else if let Some(rest) = input.strip_prefix("tidal:") {
        if let Some(route) = search_route(rest) {
            return Some(route);
        }
        // A forma canônica: tidal:kind:id.
        rest.split(':').filter(|part| !part.is_empty()).collect()
    } else {
        let rest = input
            .strip_prefix("https://")
            .or_else(|| input.strip_prefix("http://"))?;
        let mut segments = path_segments(rest);
        // Na web o host é obrigatório e tem de ser do TIDAL.
        if !segments.first().is_some_and(|host| is_web_host(host)) {
            return None;
        }
        segments.remove(0);
        segments
    };
    // tidal.com/browse/kind/id — e o degrau sobra fora.
    if segments
        .first()
        .is_some_and(|first| first.eq_ignore_ascii_case("browse"))
    {
        segments.remove(0);
    }
    // …/album/ID/track/ID nomeia a faixa — e o álbum dela está no caminho.
    if segments.len() >= 4
        && segments[0].eq_ignore_ascii_case("album")
        && segments[2].eq_ignore_ascii_case("track")
    {
        return numeric_id(segments[1])
            .map(model::AlbumId)
            .map(Route::Album);
    }
    let [kind, id] = segments.as_slice() else {
        return None;
    };
    Some(match kind.to_ascii_lowercase().as_str() {
        "album" => Route::Album(model::AlbumId(numeric_id(id)?)),
        "artist" => Route::Artist(model::ArtistId(numeric_id(id)?)),
        "playlist" => Route::Playlist(model::PlaylistId(token_id(id)?)),
        "mix" => Route::Mix(model::MixId(token_id(id)?)),
        "video" => Route::Video(model::VideoId(numeric_id(id)?)),
        _ => return None,
    })
}

/// Os hosts da web que o TIDAL usa nos links (case-insensitive).
fn is_web_host(host: &str) -> bool {
    matches!(
        host.to_ascii_lowercase().as_str(),
        "tidal.com" | "www.tidal.com" | "listen.tidal.com" | "desktop.tidal.com"
    )
}

/// A rota de busca de um deep link: `search/<consulta>` no esquema do
/// app (`tidal://search/…`) e na forma canônica (`tidal:search:…`), com a
/// consulta em `%XX` **decodificada** — a mesma decodificação à mão dos
/// cursores do crate `tidal` (T3), sem dependência nova. O `+` fica
/// (consulta não é form-urlencoded); consulta em branco não é rota.
fn search_route(rest: &str) -> Option<Route> {
    let query = rest
        .strip_prefix("search/")
        .or_else(|| rest.strip_prefix("search:"))?;
    let query = query.trim();
    (!query.is_empty()).then(|| Route::Search {
        query: percent_decode(query),
    })
}

/// `%XX` decodificado; o `+` fica (a consulta não é form-urlencoded) e
/// o que não decodifica segue como veio.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%'
            && at + 3 <= bytes.len()
            && bytes[at + 1..at + 3].iter().all(u8::is_ascii_hexdigit)
        {
            out.push(
                u8::from_str_radix(
                    std::str::from_utf8(&bytes[at + 1..at + 3]).unwrap_or(""),
                    16,
                )
                .unwrap_or(b'%'),
            );
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Os segmentos do caminho de um endereço, sem a query (`?`) nem o
/// fragmento (`#`) e sem os vazios (a barra final).
fn path_segments(rest: &str) -> Vec<&str> {
    let end = rest.find(['?', '#']).unwrap_or(rest.len());
    rest[..end]
        .split('/')
        .filter(|part| !part.is_empty())
        .collect()
}

/// Ids numéricos (álbuns e artistas): só dígitos — o que tem sinal,
/// espaço ou letra não é id do TIDAL.
fn numeric_id(id: &str) -> Option<u64> {
    if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    id.parse().ok()
}

/// Ids de playlist e mix: UUIDs do TIDAL — tokens alfanuméricos com
/// hífens, limitados a 64 caracteres como no desktop do TIDAL.
fn token_id(id: &str) -> Option<String> {
    let valid = !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
    valid.then(|| id.to_string())
}

/// Liga as teclas da navegação: Alt+← volta e Alt+→ avança, em qualquer
/// foco (sem contexto de teclado — navegação vale no app inteiro; um
/// controle com foco que consumir as teclas vence, como um campo de
/// texto). Chame uma vez ao abrir o app, depois de `gpui_kit::init` e
/// antes de abrir janelas — como `theme::init`.
pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("alt-left", Back, None),
        KeyBinding::new("alt-right", Forward, None),
    ]);
}

/// Liga as ações globais de navegação ao roteador: o handler global roda
/// no fim da fase de bolha — quando nenhum elemento com foco consumiu a
/// ação. A shell chama isto ao montar (o roteador mora nela); os botões
/// da top bar (T9) podem despachar as mesmas ações.
pub fn wire_global_actions(router: &Entity<Router>, cx: &mut App) {
    let back = router.downgrade();
    cx.on_action(move |_: &Back, cx| {
        _ = back.update(cx, |router, cx| {
            router.back(cx);
        });
    });
    let forward = router.downgrade();
    cx.on_action(move |_: &Forward, cx| {
        _ = forward.update(cx, |router, cx| {
            router.forward(cx);
        });
    });
}
