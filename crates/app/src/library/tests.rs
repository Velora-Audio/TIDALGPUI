use super::*;

fn playlist(id: &str, title: &str, updated: Option<&str>) -> model::Playlist {
    model::Playlist {
        id: model::PlaylistId(id.into()),
        title: title.into(),
        description: None,
        creator_name: None,
        image: None,
        square_image: None,
        number_of_tracks: 0,
        duration_secs: 0,
        last_updated: updated.map(str::to_string),
        public: None,
        followers: None,
    }
}

fn folder(id: &str, parent: Option<&str>, playlists: &[&str]) -> model::PlaylistFolder {
    model::PlaylistFolder {
        id: id.into(),
        name: id.into(),
        parent: parent.map(str::to_string),
        playlists: playlists
            .iter()
            .map(|id| model::PlaylistId((*id).into()))
            .collect(),
    }
}

fn shape(entries: &[Entry]) -> Vec<String> {
    entries
        .iter()
        .map(|entry| match entry {
            Entry::Liked { .. } => LIKED_KEY.into(),
            Entry::Playlist {
                playlist, depth, ..
            } => format!("{}{}", ">".repeat(usize::from(*depth)), playlist.id.0),
            Entry::Folder { folder, depth, .. } => {
                format!("{}[{}]", ">".repeat(usize::from(*depth)), folder.id)
            }
        })
        .collect()
}

/// "Liked Songs" abre a lista da sidebar, sempre, sem precisar de pin.
#[test]
fn liked_songs_lead_the_sidebar_without_a_pin() {
    let playlists = ["a", "b"].map(|id| playlist(id, id, None));
    let entries = sidebar_entries(&playlists, &[], &[], &LibraryPrefs::default());
    assert!(matches!(
        entries.first(),
        Some(Entry::Liked { pinned: false })
    ));
    let prefs = LibraryPrefs {
        pinned: vec!["a".into()],
        ..LibraryPrefs::default()
    };
    let entries = sidebar_entries(&playlists, &[], &[], &prefs);
    assert!(matches!(entries.first(), Some(Entry::Liked { .. })));
    assert_eq!(shape(&entries)[1], "a");
}

/// O menu da prateleira de playlists do TidalFast: "Library order" fica
/// fora dela e "Recently added" não a suporta (o modelo também não traz a
/// data em que a playlist entrou na biblioteca).
#[test]
fn sidebar_sort_lists_all_supported_orders() {
    let labels: Vec<&str> = SidebarSort::CHOICES
        .into_iter()
        .map(SidebarSort::label)
        .collect();
    assert_eq!(
        labels,
        [
            "Recently played",
            "Name",
            "Local custom order",
            "TIDAL order"
        ]
    );
}

#[test]
fn library_order_is_default_manual_order() {
    let fresh = LibraryPrefs::default();
    assert_eq!(fresh.sort(), SidebarSort::RecentlyPlayed);
    let arranged = LibraryPrefs {
        playlist_order: vec!["b".into(), "a".into()],
        ..LibraryPrefs::default()
    };
    assert_eq!(arranged.sort(), SidebarSort::Custom);
    let chosen = LibraryPrefs {
        sidebar_sort: Some(SidebarSort::Name),
        ..arranged
    };
    assert_eq!(chosen.sort(), SidebarSort::Name);
}

#[test]
fn local_plays_come_before_tidals_history() {
    let playlists = ["a", "b", "c", "d"].map(|id| playlist(id, id, None));
    let prefs = LibraryPrefs {
        recent: vec!["c".into()],
        ..LibraryPrefs::default()
    };
    let history = [model::PlaylistId("d".into()), model::PlaylistId("c".into())];
    assert_eq!(
        shape(&sidebar_entries(&playlists, &[], &history, &prefs)),
        ["liked", "c", "d", "a", "b"]
    );
}

#[test]
fn nested_folders_hide_with_their_parent() {
    let playlists = ["a", "b", "c"].map(|id| playlist(id, id, None));
    let folders = [folder("f", None, &["a"]), folder("g", Some("f"), &["b"])];
    let mut prefs = LibraryPrefs::default();
    assert_eq!(
        shape(&sidebar_entries(&playlists, &folders, &[], &prefs)),
        ["liked", "[f]", ">a", ">[g]", ">>b", "c"]
    );
    prefs.toggle_folder("f");
    assert_eq!(
        shape(&sidebar_entries(&playlists, &folders, &[], &prefs)),
        ["liked", "[f]", "c"]
    );
}

#[test]
fn pages_sort_as_tidals_menu_names_them() {
    let items = [
        playlist("b", "b", Some("2026-10-15T21:00:00.000+0000")),
        playlist("A", "A", Some("2025-01-01T00:00:00.000+0000")),
        playlist("c", "c", None),
        playlist("d", "d", Some("2026-10-17T09:30:00.000+0000")),
    ];
    let by = |sort| -> Vec<&str> {
        playlist_view(&items, "", sort)
            .into_iter()
            .map(|playlist| playlist.title.as_str())
            .collect()
    };
    assert_eq!(by(PageSort::Added), ["b", "A", "c", "d"]);
    assert_eq!(by(PageSort::Name), ["A", "b", "c", "d"]);
    assert_eq!(by(PageSort::Updated), ["d", "b", "A", "c"]);

    let mix = |title: &str, kind: Option<&str>| model::Mix {
        id: model::MixId(title.into()),
        title: title.into(),
        subtitle: None,
        image_url: None,
        mix_type: kind.map(str::to_string),
        title_color: None,
    };
    let mixes = [
        mix("c", Some("TRACK_MIX")),
        mix("a", Some("ARTIST_MIX")),
        mix("b", Some("TRACK_MIX")),
        mix("d", None),
    ];
    let titles: Vec<&str> = mix_view(&mixes, PageSort::MixType)
        .into_iter()
        .map(|mix| mix.title.as_str())
        .collect();
    assert_eq!(titles, ["a", "c", "b", "d"]);

    let labels = |shelf| -> Vec<&str> {
        PageSort::choices(shelf)
            .iter()
            .map(|sort| sort.label(shelf))
            .collect()
    };
    assert_eq!(
        labels(Shelf::Albums),
        ["Date added", "A-Z", "Artist", "Release date"]
    );
    assert_eq!(labels(Shelf::Artists), ["Date added", "A-Z"]);
    assert_eq!(labels(Shelf::Mixes), ["Date added", "Mix type", "A-Z"]);
    assert_eq!(labels(Shelf::Videos), ["Date added", "A-Z"]);
    assert_eq!(
        labels(Shelf::Playlists),
        ["Created date", "Updated date", "Alphabetical"]
    );
}

/// O filtro "Offline" guarda só os baixados, na ordem em que estavam.
#[test]
fn offline_view_keeps_only_downloaded_items() {
    let items = [1, 2, 3, 4];
    let even = |item: &i32| *item % 2 == 0;
    let kept: Vec<i32> = offline_view(&items, even).into_iter().copied().collect();
    assert_eq!(kept, [2, 4]);
    let none: Vec<&i32> = offline_view(&items, |_| false);
    assert!(none.is_empty());
    let all: Vec<&i32> = offline_view(&items, |_| true);
    assert_eq!(all.len(), items.len());
}

/// O filtro de vídeos casa título e artista; a ordem A-Z é por título e a
/// padrão mantém a do TIDAL.
#[test]
fn video_view_matches_title_and_artist() {
    let video = |id: u64, title: &str, artist: &str| model::Video {
        id: model::VideoId(id),
        title: title.into(),
        artists: vec![model::ArtistRef {
            id: model::ArtistId(8847),
            name: artist.into(),
            picture: None,
        }],
        cover: None,
        duration_secs: 200,
        release_date: None,
    };
    let items = [
        video(1, "Around the World", "Daft Punk"),
        video(2, "Starboy", "The Weeknd"),
        video(3, "Get Lucky", "Daft Punk"),
    ];

    let titles = |needle: &str, sort: PageSort| -> Vec<&str> {
        video_view(&items, needle, sort)
            .into_iter()
            .map(|item| item.title.as_str())
            .collect()
    };
    assert_eq!(
        titles("daft", PageSort::Added),
        ["Around the World", "Get Lucky"]
    );
    assert_eq!(titles("star", PageSort::Added), ["Starboy"]);
    assert_eq!(
        titles("", PageSort::Name),
        ["Around the World", "Get Lucky", "Starboy"]
    );
    assert_eq!(
        titles("", PageSort::Added),
        ["Around the World", "Starboy", "Get Lucky"]
    );
}
