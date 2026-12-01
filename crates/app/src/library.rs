//! A arrumação da biblioteca de uma conta: o que o `settings.json` guarda
//! dela (ordem e pins da sidebar, pastas recolhidas, tocado há pouco e a
//! ordem de cada página da Coleção) e as ordenações puras que a sidebar e a
//! Coleção aplicam.

use crate::messages;
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};
use tidalgpui_model as model;

/// A chave de "Liked Songs" entre os pins e os tocados (as playlists usam o
/// uuid).
pub const LIKED_KEY: &str = "liked";

/// Quantas playlists tocadas ficam lembradas.
const RECENT_CAP: usize = 50;

/// A ordem da lista de playlists da sidebar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SidebarSort {
    #[default]
    RecentlyPlayed,
    Name,
    /// A ordem em que o TIDAL lista.
    Tidal,
    /// A arrumada aqui, arrastando as linhas.
    Custom,
}

impl SidebarSort {
    /// O que o menu oferece, na ordem do menu de playlists do TidalFast. Lá,
    /// "Library order" não aparece na prateleira de playlists e "Recently
    /// added" não a suporta (nem o `model::Playlist` traz a data de entrada).
    pub const CHOICES: [Self; 4] = [Self::RecentlyPlayed, Self::Name, Self::Custom, Self::Tidal];

    pub fn label(self) -> &'static str {
        match self {
            Self::RecentlyPlayed => messages::RECENTLY_PLAYED.text(),
            Self::Name => messages::SORT_NAME.text(),
            Self::Tidal => messages::SORT_TIDAL_ORDER.text(),
            Self::Custom => messages::SORT_CUSTOM_ORDER.text(),
        }
    }
}

/// Uma página da Coleção que tem ordem própria.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shelf {
    Albums,
    Artists,
    Playlists,
    Mixes,
    Videos,
}

/// A ordem de uma página da Coleção.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PageSort {
    /// A ordem em que o TIDAL lista (Date added, Created date).
    #[default]
    Added,
    Name,
    Artist,
    Released,
    MixType,
    Updated,
}

impl PageSort {
    /// O que o menu da página oferece, na ordem do TIDAL.
    pub fn choices(shelf: Shelf) -> &'static [Self] {
        match shelf {
            Shelf::Albums => &[Self::Added, Self::Name, Self::Artist, Self::Released],
            Shelf::Artists => &[Self::Added, Self::Name],
            Shelf::Mixes => &[Self::Added, Self::MixType, Self::Name],
            Shelf::Playlists => &[Self::Added, Self::Updated, Self::Name],
            Shelf::Videos => &[Self::Added, Self::Name],
        }
    }

    /// O nome que o TIDAL dá à escolha naquela página.
    pub fn label(self, shelf: Shelf) -> &'static str {
        match (shelf, self) {
            (Shelf::Playlists, Self::Added) => messages::SORT_CREATED.text(),
            (_, Self::Added) => messages::SORT_ADDED.text(),
            (Shelf::Playlists, Self::Name) => messages::SORT_ALPHABETICAL.text(),
            (_, Self::Name) => messages::SORT_A_Z.text(),
            (_, Self::Updated) => messages::SORT_UPDATED.text(),
            (_, Self::Artist) => messages::ARTIST.text(),
            (_, Self::Released) => messages::SORT_RELEASED.text(),
            (_, Self::MixType) => messages::SORT_MIX_TYPE.text(),
        }
    }
}

/// O que se guarda de uma conta.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LibraryPrefs {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sidebar_sort: Option<SidebarSort>,
    /// As chaves fixadas, na ordem em que foram.
    pub pinned: Vec<String>,
    pub collapsed_folders: Vec<String>,
    /// As chaves tocadas neste app, a mais recente primeiro.
    pub recent: Vec<String>,
    pub page_sort: BTreeMap<Shelf, PageSort>,
    /// As playlists soltas na ordem arrumada arrastando.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub playlist_order: Vec<String>,
}

impl LibraryPrefs {
    /// A escolhida; sem escolha, a arrumada à mão quando existe, como o
    /// TidalFast.
    pub fn sort(&self) -> SidebarSort {
        match self.sidebar_sort {
            Some(sort) => sort,
            None if !self.playlist_order.is_empty() => SidebarSort::Custom,
            None => SidebarSort::default(),
        }
    }

    /// A ordem da página; a que ela não oferece vale a do TIDAL.
    pub fn page_sort(&self, shelf: Shelf) -> PageSort {
        self.page_sort
            .get(&shelf)
            .copied()
            .filter(|sort| PageSort::choices(shelf).contains(sort))
            .unwrap_or_default()
    }

    pub fn is_pinned(&self, key: &str) -> bool {
        self.pinned.iter().any(|pinned| pinned == key)
    }

    /// Fixa no fim do bloco, ou solta.
    pub fn toggle_pin(&mut self, key: &str) {
        if self.is_pinned(key) {
            self.pinned.retain(|pinned| pinned != key);
        } else {
            self.pinned.push(key.to_string());
        }
    }

    pub fn toggle_folder(&mut self, id: &str) {
        if self.collapsed_folders.iter().any(|held| held == id) {
            self.collapsed_folders.retain(|held| held != id);
        } else {
            self.collapsed_folders.push(id.to_string());
        }
    }

    /// Leva a linha arrastada ao lugar da linha alvo: antes dela quando
    /// sobe, depois quando desce. Alvo fixado arruma o bloco dos pins; alvo
    /// solto solta o pin e grava a ordem própria, partindo de `shown` (as
    /// soltas na ordem em que estavam).
    pub fn arrange(&mut self, mut shown: Vec<String>, dragged: &str, target: &str) {
        if dragged == target {
            return;
        }
        if self.is_pinned(target) {
            place(&mut self.pinned, dragged, target);
            return;
        }
        // "Liked Songs" está sempre no topo: não sai do lugar nem recebe
        // soltas (fora de `shown`, a arrastada sumiria da ordem).
        if dragged == LIKED_KEY || target == LIKED_KEY {
            return;
        }
        let was_pinned = self.is_pinned(dragged);
        self.pinned.retain(|key| key != dragged);
        if was_pinned {
            shown.retain(|key| key != dragged);
        }
        place(&mut shown, dragged, target);
        self.playlist_order = shown;
        self.sidebar_sort = Some(SidebarSort::Custom);
    }

    pub fn note_played(&mut self, key: &str) {
        self.recent.retain(|held| held != key);
        self.recent.insert(0, key.to_string());
        self.recent.truncate(RECENT_CAP);
    }
}

/// Põe `key` junto de `target`: depois se vinha antes dele, senão antes.
fn place(keys: &mut Vec<String>, key: &str, target: &str) {
    let at = |keys: &[String], wanted: &str| keys.iter().position(|held| held == wanted);
    let down = matches!((at(keys, key), at(keys, target)), (Some(from), Some(to)) if from < to);
    keys.retain(|held| held != key);
    if let Some(to) = at(keys, target) {
        keys.insert(to + usize::from(down), key.to_string());
    }
}

/// Uma linha da lista da sidebar.
#[derive(Debug, PartialEq)]
pub enum Entry<'a> {
    Liked {
        pinned: bool,
    },
    Playlist {
        playlist: &'a model::Playlist,
        depth: u8,
        pinned: bool,
    },
    Folder {
        folder: &'a model::PlaylistFolder,
        depth: u8,
        collapsed: bool,
    },
}

/// As chaves das playlists não fixadas, na ordem escolhida (sem as pastas).
pub fn unpinned_order(
    playlists: &[model::Playlist],
    history: &[model::PlaylistId],
    prefs: &LibraryPrefs,
) -> Vec<String> {
    sorted(playlists, history, prefs)
        .into_iter()
        .map(|playlist| playlist.id.0.clone())
        .filter(|key| !prefs.is_pinned(key))
        .collect()
}

fn sorted<'a>(
    playlists: &'a [model::Playlist],
    history: &[model::PlaylistId],
    prefs: &LibraryPrefs,
) -> Vec<&'a model::Playlist> {
    let mut rest: Vec<&model::Playlist> = playlists.iter().collect();
    match prefs.sort() {
        SidebarSort::Name => {
            rest.sort_by_cached_key(|playlist| {
                (playlist.title.to_lowercase(), playlist.id.0.clone())
            });
        }
        SidebarSort::RecentlyPlayed => {
            let mut ranks: HashMap<&str, usize> = HashMap::new();
            let played = prefs
                .recent
                .iter()
                .map(String::as_str)
                .chain(history.iter().map(|id| id.0.as_str()));
            for (rank, key) in played.enumerate() {
                ranks.entry(key).or_insert(rank);
            }
            rest.sort_by_key(|playlist| {
                ranks
                    .get(playlist.id.0.as_str())
                    .copied()
                    .unwrap_or(usize::MAX)
            });
        }
        SidebarSort::Tidal => {}
        // A que ainda não foi arrumada (nova) vem antes.
        SidebarSort::Custom => {
            rest.sort_by_cached_key(|playlist| {
                prefs
                    .playlist_order
                    .iter()
                    .position(|key| *key == playlist.id.0)
            });
        }
    }
    rest
}

/// A lista da sidebar: "Liked Songs" abre, sempre, sem precisar de pin;
/// depois as fixadas (na ordem em que foram), as pastas com as playlists
/// delas e, por fim, as soltas na ordem escolhida. `history` são as tocadas
/// segundo o TIDAL, mais antigas que as deste app.
pub fn sidebar_entries<'a>(
    playlists: &'a [model::Playlist],
    folders: &'a [model::PlaylistFolder],
    history: &[model::PlaylistId],
    prefs: &LibraryPrefs,
) -> Vec<Entry<'a>> {
    let mut rest = sorted(playlists, history, prefs);
    // As curtidas abrem a lista, como no TidalFast, fixadas ou não.
    let mut entries = vec![Entry::Liked {
        pinned: prefs.is_pinned(LIKED_KEY),
    }];
    for key in &prefs.pinned {
        if key == LIKED_KEY {
            continue;
        } else if let Some(at) = rest.iter().position(|playlist| playlist.id.0 == *key) {
            entries.push(Entry::Playlist {
                playlist: rest.remove(at),
                depth: 0,
                pinned: true,
            });
        }
    }
    group_folders(None, 0, folders, prefs, &mut rest, &mut entries);
    entries.extend(rest.into_iter().map(|playlist| Entry::Playlist {
        playlist,
        depth: 0,
        pinned: false,
    }));
    entries
}

/// As pastas de `parent`, cada uma seguida (aberta) das playlists dela, na
/// ordem da pasta, e das subpastas. O que está numa pasta sai de `rest`.
fn group_folders<'a>(
    parent: Option<&str>,
    depth: u8,
    folders: &'a [model::PlaylistFolder],
    prefs: &LibraryPrefs,
    rest: &mut Vec<&'a model::Playlist>,
    entries: &mut Vec<Entry<'a>>,
) {
    for folder in folders
        .iter()
        .filter(|folder| folder.parent.as_deref() == parent)
    {
        let collapsed = prefs.collapsed_folders.contains(&folder.id);
        entries.push(Entry::Folder {
            folder,
            depth,
            collapsed,
        });
        if collapsed {
            hide(folder, folders, rest);
            continue;
        }
        for id in &folder.playlists {
            if let Some(at) = rest.iter().position(|playlist| playlist.id == *id) {
                entries.push(Entry::Playlist {
                    playlist: rest.remove(at),
                    depth: depth + 1,
                    pinned: false,
                });
            }
        }
        group_folders(Some(&folder.id), depth + 1, folders, prefs, rest, entries);
    }
}

/// Uma pasta recolhida esconde o que está nela e nas de dentro.
fn hide(
    folder: &model::PlaylistFolder,
    folders: &[model::PlaylistFolder],
    rest: &mut Vec<&model::Playlist>,
) {
    rest.retain(|playlist| !folder.playlists.contains(&playlist.id));
    for child in folders
        .iter()
        .filter(|child| child.parent.as_deref() == Some(folder.id.as_str()))
    {
        hide(child, folders, rest);
    }
}

fn matches(text: &str, needle: &str) -> bool {
    text.to_lowercase().contains(needle)
}

fn artists_of(album: &model::Album) -> String {
    album
        .artists
        .iter()
        .map(|artist| artist.name.to_lowercase())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Os álbuns que casam com `needle` (em minúsculas), na ordem pedida.
pub fn album_view<'a>(
    items: &'a [model::Album],
    needle: &str,
    sort: PageSort,
) -> Vec<&'a model::Album> {
    let mut view: Vec<&model::Album> = items
        .iter()
        .filter(|album| {
            matches(&album.title, needle)
                || album
                    .artists
                    .iter()
                    .any(|artist| matches(&artist.name, needle))
        })
        .collect();
    match sort {
        PageSort::Name => view.sort_by_cached_key(|album| album.title.to_lowercase()),
        PageSort::Artist => {
            view.sort_by_cached_key(|album| (artists_of(album), album.title.to_lowercase()));
        }
        // O mais novo primeiro; sem data, por último.
        PageSort::Released => view.sort_by_cached_key(|album| {
            let date = album.release_date.clone();
            (date.is_none(), Reverse(date))
        }),
        _ => {}
    }
    view
}

pub fn artist_view<'a>(
    items: &'a [model::Artist],
    needle: &str,
    sort: PageSort,
) -> Vec<&'a model::Artist> {
    let mut view: Vec<&model::Artist> = items
        .iter()
        .filter(|artist| matches(&artist.name, needle))
        .collect();
    if sort == PageSort::Name {
        view.sort_by_cached_key(|artist| artist.name.to_lowercase());
    }
    view
}

/// Os vídeos que casam com `needle` (título ou artista, em minúsculas),
/// na ordem pedida.
pub fn video_view<'a>(
    items: &'a [model::Video],
    needle: &str,
    sort: PageSort,
) -> Vec<&'a model::Video> {
    let mut view: Vec<&model::Video> = items
        .iter()
        .filter(|video| {
            matches(&video.title, needle)
                || video
                    .artists
                    .iter()
                    .any(|artist| matches(&artist.name, needle))
        })
        .collect();
    if sort == PageSort::Name {
        view.sort_by_cached_key(|video| video.title.to_lowercase());
    }
    view
}

pub fn playlist_view<'a>(
    items: &'a [model::Playlist],
    needle: &str,
    sort: PageSort,
) -> Vec<&'a model::Playlist> {
    let mut view: Vec<&model::Playlist> = items
        .iter()
        .filter(|playlist| {
            matches(&playlist.title, needle)
                || playlist
                    .creator_name
                    .as_deref()
                    .is_some_and(|creator| matches(creator, needle))
        })
        .collect();
    match sort {
        PageSort::Name => view.sort_by_cached_key(|playlist| playlist.title.to_lowercase()),
        // A mudada há menos tempo primeiro; sem data, por último. As datas
        // do TIDAL são ISO 8601 no mesmo fuso: o texto ordena.
        PageSort::Updated => view.sort_by_cached_key(|playlist| {
            let at = playlist.last_updated.clone();
            (at.is_none(), Reverse(at))
        }),
        _ => {}
    }
    view
}

/// Os baixados, na ordem em que estavam: o predicado diz o que está no
/// disco (faixa com cópia, coleção espelhada). Compõe com os filtros de
/// texto (`*_view`) e com a contagem do chip "Offline".
pub fn offline_view<T>(items: &[T], downloaded: impl Fn(&T) -> bool) -> Vec<&T> {
    items.iter().filter(|item| downloaded(item)).collect()
}

/// Os mixes na ordem pedida; por tipo, a ordem do TIDAL vale dentro de cada
/// um.
pub fn mix_view(items: &[model::Mix], sort: PageSort) -> Vec<&model::Mix> {
    let mut view: Vec<&model::Mix> = items.iter().collect();
    match sort {
        PageSort::Name => view.sort_by_cached_key(|mix| mix.title.to_lowercase()),
        PageSort::MixType => view.sort_by_cached_key(|mix| {
            let kind = mix.mix_type.clone();
            (kind.is_none(), kind)
        }),
        _ => {}
    }
    view
}

#[cfg(test)]
mod tests;
