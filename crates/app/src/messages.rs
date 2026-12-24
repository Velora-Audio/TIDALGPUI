//! Os textos de interface, cada um com a chave do catálogo.
//!
//! [`Message::text`] procura a tradução do idioma em uso nos catálogos de
//! `assets/i18n` ([`crate::i18n`]) e cai no inglês. Texto novo de tela entra
//! aqui, em `en.po` e em `pt-BR.po`: os testes de `i18n` recusam texto
//! escrito direto na tela e catálogo incompleto.

use std::fmt::Display;

use crate::i18n;

/// Um texto de interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Message {
    /// A chave estável no catálogo (o `msgctxt` do `.po`).
    pub key: &'static str,
    /// O original em inglês (o `msgid` e o texto de reserva).
    pub en: &'static str,
}

impl Message {
    /// O texto no idioma em uso.
    pub fn text(self) -> &'static str {
        i18n::lookup(i18n::current(), self.key, 0).unwrap_or(self.en)
    }

    /// O texto com cada `{nome}` trocado pelo valor.
    pub fn fill(self, args: &[(&str, &dyn Display)]) -> String {
        substitute(self.text(), args)
    }
}

/// Um texto com singular e plural, escolhido pela contagem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plural {
    pub key: &'static str,
    pub one: &'static str,
    pub other: &'static str,
}

impl Plural {
    /// A forma de `count` no idioma em uso, com `{count}` e os demais
    /// `{nome}` trocados (um `count` em `args` vale no lugar do número, para
    /// quem o agrupa em milhares).
    pub fn fill(self, count: u64, args: &[(&str, &dyn Display)]) -> String {
        let locale = i18n::current();
        let text = i18n::lookup(locale, self.key, locale.plural_index(count)).unwrap_or(
            // Sem tradução, a regra é a do inglês mostrado.
            if count == 1 { self.one } else { self.other },
        );
        let mut all = args.to_vec();
        all.push(("count", &count));
        substitute(text, &all)
    }
}

/// Troca numa passada só: o valor posto não é relido como marcador.
fn substitute(text: &str, args: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        rest = &rest[open..];
        let found = rest.find('}').and_then(|close| {
            let name = &rest[1..close];
            let (_, value) = args.iter().find(|(arg, _)| *arg == name)?;
            Some((close, value))
        });
        match found {
            Some((close, value)) => {
                out.push_str(&value.to_string());
                rest = &rest[close + 1..];
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

macro_rules! messages {
    ($($name:ident = $key:literal => $en:literal;)*) => {
        $(pub const $name: Message = Message { key: $key, en: $en };)*

        /// Todos os textos, para o catálogo conferir a cobertura.
        #[cfg(test)]
        pub const ALL: &[Message] = &[$($name),*];
    };
}

macro_rules! plurals {
    ($($name:ident = $key:literal => $one:literal, $other:literal;)*) => {
        $(pub const $name: Plural = Plural { key: $key, one: $one, other: $other };)*

        /// Todos os plurais, para o catálogo conferir a cobertura.
        #[cfg(test)]
        pub const PLURALS: &[Plural] = &[$($name),*];
    };
}

messages! {
    // Ajustes
    SETTINGS = "settings.title" => "Settings";
    ACCOUNT = "settings.account" => "Account";
    ACCOUNT_SIGNED_OUT = "settings.account.signed-out" => "You're not signed in.";
    LOG_OUT = "settings.account.log-out" => "Log out";
    ACCOUNT_PLAN_HIFI = "settings.account.plan.hifi" => "TIDAL HiFi";
    ACCOUNT_PLAN_HIFI_PLUS = "settings.account.plan.hifi-plus" => "TIDAL HiFi Plus";
    ACCOUNT_PLAN_PREMIUM = "settings.account.plan.premium" => "TIDAL Premium";
    ACCOUNT_PLAN_FREE = "settings.account.plan.free" => "TIDAL Free, playback needs a subscription";
    ACCOUNT_PLAN_OTHER = "settings.account.plan.other" => "TIDAL {plan}";
    PLAYBACK = "settings.playback" => "Playback";
    PLAYBACK_COMPUTER = "settings.playback.computer" => "Playback on this computer";
    OFFLINE_MODE = "settings.playback.offline" => "Offline mode";
    OFFLINE_MODE_HELP = "settings.playback.offline.help" => "Play only your downloads and make no requests to TIDAL until you turn it off.";
    CONTENT = "settings.playback.content" => "Content";
    ALLOW_EXPLICIT = "settings.playback.explicit" => "Allow explicit content";
    ALLOW_EXPLICIT_HELP = "settings.playback.explicit.help" => "When off, explicit songs are greyed out and left out of playback and the queue.";
    ALLOW_AI = "settings.playback.ai" => "Allow AI content";
    ALLOW_AI_HELP = "settings.playback.ai.help" => "When off, songs labeled as AI-made are greyed out and left out of playback and the queue.";
    BLOCKED_OPEN = "settings.playback.blocked.open" => "View";
    QUALITY_SECTION = "settings.playback.quality.section" => "Audio quality";
    QUALITY = "settings.playback.quality" => "Streaming quality";
    QUALITY_HELP = "settings.playback.quality.help" => "The quality TIDAL sends. Lower uses less data.";
    QUALITY_LOW = "settings.playback.quality.low" => "Low";
    QUALITY_HIGH = "settings.playback.quality.high" => "High";
    QUALITY_LOSSLESS = "settings.playback.quality.lossless" => "Lossless";
    QUALITY_MAX = "settings.playback.quality.max" => "Max";
    QUALITY_LOW_DETAIL = "settings.playback.quality.low.detail" => "HE-AAC at ≈96 kbps — light on data";
    QUALITY_HIGH_DETAIL = "settings.playback.quality.high.detail" => "AAC at 320 kbps";
    QUALITY_LOSSLESS_DETAIL = "settings.playback.quality.lossless.detail" => "FLAC 16-bit · 44.1 kHz, lossless";
    QUALITY_MAX_DETAIL = "settings.playback.quality.max.detail" => "FLAC up to 24-bit · 192 kHz";
    ADAPTIVE_STREAMING = "settings.playback.adaptive" => "Adaptive streaming";
    ADAPTIVE_STREAMING_HELP = "settings.playback.adaptive.help" => "Steps quality down on a slow connection and back up when it recovers, never above the streaming quality you picked.";
    NORMALIZE_VOLUME = "settings.playback.normalize" => "Normalize volume";
    NORMALIZE_VOLUME_HELP = "settings.playback.normalize.help" => "Keeps loud tracks from clipping by holding the peak limiter on. Without loudness data, quiet tracks stay as they are.";
    AUTOPLAY = "settings.playback.autoplay" => "Autoplay";
    AUTOPLAY_HELP = "settings.playback.autoplay.help" => "When the queue runs out, keeps playing with a radio seeded from the last track. Off stops at the end.";
    GAPLESS = "settings.playback.gapless" => "Gapless playback";
    GAPLESS_HELP = "settings.playback.gapless.help" => "Preloads the next track so albums flow without pauses. Off loads it only when the current one ends.";
    REPORT_PLAYS = "settings.playback.report" => "Report plays to TIDAL";
    REPORT_PLAYS_HELP = "settings.playback.report.help" => "When on, your plays are reported to TIDAL for history and recommendations. Turn it off to keep listening private.";
    LASTFM = "settings.playback.lastfm" => "Last.fm";
    LASTFM_HELP = "settings.playback.lastfm.help" => "Logs what plays (scrobbles) to your account.";
    LASTFM_ENABLE = "settings.playback.lastfm.enable" => "Scrobbling";
    LASTFM_ENABLE_HELP = "settings.playback.lastfm.enable.help" => "Tells last.fm the current track and logs it once heard.";
    LASTFM_KEY = "settings.playback.lastfm.key" => "API key";
    LASTFM_KEY_HELP = "settings.playback.lastfm.key.help" => "Public key of your API account (paste from clipboard).";
    LASTFM_SECRET = "settings.playback.lastfm.secret" => "API secret";
    LASTFM_SECRET_HELP = "settings.playback.lastfm.secret.help" => "Stays only in this device's keychain, never in plain text.";
    LASTFM_SECRET_SET = "settings.playback.lastfm.secret.set" => "Saved in the keychain";
    LASTFM_PASTE = "settings.playback.lastfm.paste" => "Paste";
    LASTFM_CLEAR = "settings.playback.lastfm.clear" => "Clear";
    LASTFM_CONNECT = "settings.playback.lastfm.connect" => "Connect";
    LASTFM_DISCONNECT = "settings.playback.lastfm.disconnect" => "Disconnect";
    LASTFM_CONNECTED = "settings.playback.lastfm.connected" => "Connected as {user}";
    LASTFM_NEED_KEY = "settings.playback.lastfm.need-key" => "Paste the API key and secret before connecting.";
    LASTFM_FAILED = "settings.playback.lastfm.failed" => "Last.fm login failed.";
    CROSSFADE = "settings.playback.crossfade" => "Crossfade";
    CROSSFADE_HELP = "settings.playback.crossfade.help" => "Seconds of overlap between tracks. 0 is off. At full volume there is no crossfade, so the audio stays bit-perfect.";
    CROSSFADE_OFF = "settings.playback.crossfade.off" => "Off";
    CROSSFADE_VALUE = "settings.playback.crossfade.value" => "{secs} s";
    AUTOSTART = "settings.playback.autostart" => "Start with the system";
    AUTOSTART_HELP = "settings.playback.autostart.help" => "Open TidalGPUI when you log in. Unavailable in Flatpak.";
    AUDIO = "settings.audio" => "Audio";
    OUTPUT_DEVICE = "settings.audio.output" => "Output device";
    OUTPUT_DEVICE_HELP = "settings.audio.output.help" => "The speakers or headphones to play on.";
    EQUALIZER_OPEN = "settings.audio.equalizer.open" => "Open equalizer";
    EQUALIZER_HELP = "settings.audio.equalizer.help" => "Bands, presets and headphone curves. Off or flat passes audio through untouched.";
    BUFFER = "settings.audio.buffer" => "Audio buffer";
    BUFFER_HELP = "settings.audio.buffer.help" => "Milliseconds of audio kept ready. Raise it on crackles; lower it for tighter seeking.";
    BUFFER_VALUE = "settings.audio.buffer.value" => "{ms} ms";
    RELEASE = "settings.audio.release" => "Release device on pause";
    RELEASE_HELP = "settings.audio.release.help" => "When on, the exclusive device is freed while paused so other apps can use it.";
    BIT_PERFECT = "settings.audio.bit-perfect" => "Bit-perfect";
    BIT_PERFECT_HELP = "settings.audio.bit-perfect.help" => "Plays the selected device exclusively, at full volume and without mixing, so bits reach it untouched. Needs an exclusive device.";
    BIT_PERFECT_UNAVAILABLE = "settings.audio.bit-perfect.unavailable" => "No exclusive device found";
    APPEARANCE = "settings.appearance" => "Appearance";
    THEME = "settings.appearance.theme" => "Theme";
    THEME_HELP = "settings.appearance.theme.help" => "Changes apply right away.";
    THEME_DARK = "settings.appearance.theme.dark" => "Dark";
    THEME_LIGHT = "settings.appearance.theme.light" => "Light";
    BACKGROUND = "settings.appearance.background" => "Player background";
    BACKGROUND_HELP = "settings.appearance.background.help" => "Blurred cover or a flat color behind the player bar and Now playing.";
    HIDE_UPLOADS = "settings.appearance.hide-uploads" => "Hide Uploads tab";
    HIDE_UPLOADS_HELP = "settings.appearance.hide-uploads.help" => "Hides Upload from the sidebar and the Uploads tab from Home.";
    ZOOM = "settings.appearance.zoom" => "Zoom";
    ZOOM_HELP = "settings.appearance.zoom.help" => "Interface size. Applies right away.";
    ZOOM_VALUE = "settings.appearance.zoom.value" => "{percent}%";
    CUSTOM_TITLEBAR = "settings.appearance.titlebar" => "Custom title bar";
    CUSTOM_TITLEBAR_HELP = "settings.appearance.titlebar.help" => "TidalGPUI draws its own bar instead of the system's. Applies on the next start.";
    ANIMATED_COVERS = "settings.appearance.animated-covers" => "Animated covers";
    ANIMATED_COVERS_HELP = "settings.appearance.animated-covers.help" => "Spins the cover and plays video covers in Now playing. Off keeps it still.";
    SHOW_METADATA = "settings.appearance.metadata" => "Track metadata";
    SHOW_METADATA_HELP = "settings.appearance.metadata.help" => "Show the artist under the title in the player bar.";
    SHOW_COLLECTION = "settings.appearance.collection" => "Collection in sidebar";
    SHOW_COLLECTION_HELP = "settings.appearance.collection.help" => "Show your Collection in the sidebar.";
    WINDOW = "settings.window" => "Window";
    KEEP_PLAYING = "settings.window.keep-playing" => "Closing keeps playing";
    KEEP_PLAYING_HELP = "settings.window.keep-playing.help" => "Closing hides the window instead of quitting, so the music carries on.";
    START_MINIMIZED = "settings.window.start-minimized" => "Start minimized";
    START_MINIMIZED_HELP = "settings.window.start-minimized.help" => "Open with the window minimized.";
    LANGUAGE = "settings.language" => "Language";
    LANGUAGE_SYSTEM = "settings.language.system" => "System language";
    LANGUAGE_HELP = "settings.language.help" => "Changes apply right away. A system language without a translation shows English.";
    STORAGE = "settings.storage" => "Storage";
    STORAGE_SETTINGS = "settings.storage.settings" => "Settings";
    STORAGE_STATE = "settings.storage.state" => "Library, downloads and history";
    STORAGE_CACHE = "settings.storage.cache" => "Cache";
    STORAGE_UNKNOWN = "settings.storage.unknown" => "No folder on this system";
    OPEN_DOWNLOADS = "settings.storage.open-downloads" => "Open Downloads";
    ABOUT = "settings.about" => "About";
    NOT_AFFILIATED = "settings.about.not-affiliated" => "TidalGPUI is not affiliated with TIDAL.";
    SOURCE_CODE = "settings.about.source" => "Source code";
    KEYBOARD_SHORTCUTS = "settings.about.shortcuts" => "Keyboard shortcuts";
    WHATS_NEW = "whats-new.title" => "What's new";
    WHATS_NEW_VERSION = "whats-new.version" => "Version {version}";
    CHECK_FOR_UPDATES = "update.check" => "Check for updates";
    CHECKING_FOR_UPDATES = "update.checking" => "Checking…";
    UP_TO_DATE = "update.up-to-date" => "You're up to date.";
    UPDATE_AVAILABLE = "update.available" => "TidalGPUI {version} is available.";
    UPDATE_CHECK_FAILED = "update.failed" => "Couldn't check for updates.";
    UPDATE_RETRY = "update.retry" => "Retry";
    UPDATE_OPEN = "update.open" => "Release notes";
    STATUS_ONLINE = "account.status.online" => "Connected to TIDAL";
    STATUS_OFFLINE = "account.status.offline" => "Offline — only downloads play";
    RECONNECT = "account.reconnect" => "Reconnect";
    SETTINGS_GENERAL = "settings.tab.general" => "General";
    SETTINGS_SEARCH = "settings.search" => "Search settings";
    SETTINGS_NO_MATCH = "settings.search.none" => "No settings match “{term}”.";
    VIDEO_QUALITY = "settings.video.quality" => "Video quality";
    VIDEO_QUALITY_HELP = "settings.video.quality.help" => "Music videos play at this resolution or the closest below. Auto picks the best that fits the window.";
    VIDEO_QUALITY_AUTO = "settings.video.quality.auto" => "Auto";
    CACHE_SIZE = "settings.storage.cache-size" => "Cache size";
    FREE_SPACE = "settings.storage.free" => "Free space";
    SIZE_MB = "settings.storage.size-mb" => "{size} MB";
    CLEAR_CACHE = "settings.storage.clear" => "Clear cache";
    CLEAR_CACHE_HELP = "settings.storage.clear.help" => "Removes saved audio, lyrics and the offline copies of Home and your collection. They come back as you browse and play.";
    AUDIO_CACHE = "settings.storage.audio-cache" => "Audio cache";
    AUDIO_CACHE_HELP = "settings.storage.audio-cache.help" => "When on, played tracks are saved on disk and replay without network. Turn it off to stop saving new tracks.";
    AUDIO_CACHE_SIZE = "settings.storage.audio-cache.size" => "Audio cache size";
    AUDIO_CACHE_SIZE_HELP = "settings.storage.audio-cache.size.help" => "Older saved tracks are deleted past this limit. Lowering it deletes the excess right away. Clear cache below removes everything saved.";
    AUDIO_CACHE_4GB = "settings.storage.audio-cache.4gb" => "4 GB";
    AUDIO_CACHE_1GB = "settings.storage.audio-cache.1gb" => "1 GB";
    AUDIO_CACHE_512MB = "settings.storage.audio-cache.512mb" => "512 MB";
    COVER_CACHE = "settings.storage.cover-cache" => "Cover cache";
    COVER_CACHE_HELP = "settings.storage.cover-cache.help" => "Album covers and animated cover clips are saved on disk and reused instead of downloading again.";
    COVER_CACHE_SIZE = "settings.storage.cover-cache.size" => "Cover cache size";
    COVER_CACHE_SIZE_HELP = "settings.storage.cover-cache.size.help" => "Older saved covers are deleted past this limit. Lowering it deletes the excess right away. Clear cache below removes everything saved.";
    COVER_CACHE_1GB = "settings.storage.cover-cache.1gb" => "1 GB";
    COVER_CACHE_512MB = "settings.storage.cover-cache.512mb" => "512 MB";
    COVER_CACHE_256MB = "settings.storage.cover-cache.256mb" => "256 MB";
    UPDATES = "settings.updates" => "Updates";
    UPDATE_SOURCE = "settings.updates.source" => "Update source";
    UPDATE_SOURCE_NONE = "settings.updates.source.none" => "Not configured";
    UPDATES_HELP = "settings.updates.help" => "TidalGPUI only checks when you ask.";
    ADVANCED = "settings.advanced" => "Advanced";
    PROXY = "settings.advanced.proxy" => "Proxy";
    PROXY_OFF = "settings.advanced.proxy.off" => "Off";
    PROXY_SYSTEM = "settings.advanced.proxy.system" => "System";
    PROXY_HTTP = "settings.advanced.proxy.http" => "HTTP {host}:{port}";
    PROXY_SOCKS = "settings.advanced.proxy.socks" => "SOCKS5 {host}:{port}";
    CLIENT_ID = "settings.advanced.client-id" => "TIDAL client ID";
    CLIENT_SECRET = "settings.advanced.client-secret" => "Client secret";
    PKCE_ID = "settings.advanced.pkce-id" => "PKCE client ID";
    VALUE_BUILT_IN = "settings.advanced.built-in" => "Built-in";
    VALUE_CUSTOM = "settings.advanced.custom" => "Custom";
    ADVANCED_EDIT = "settings.advanced.edit" => "Edit";
    ADVANCED_DONE = "settings.advanced.done" => "Done";
    ADVANCED_EDIT_HELP = "settings.advanced.edit.help" => "Apply to save: the secret goes to the system keyring, never to settings.json.";
    ADVANCED_SECRET_CHANGED = "settings.advanced.secret.changed" => "Custom secret";
    ADVANCED_SECRET_EMPTY = "settings.advanced.secret.empty" => "Leave empty to keep the saved secret.";
    GPU_DISCRETE = "settings.advanced.gpu-discrete" => "Dedicated GPU acceleration";
    GPU_DISCRETE_HELP = "settings.advanced.gpu-discrete.help" => "Prefers the dedicated GPU when available. Applies on restart.";
    GPU_FALLBACK = "settings.advanced.gpu-discrete.fallback" => "Dedicated GPU unavailable; using the default GPU.";
    PROFILE = "account.profile" => "Profile";
    MANAGE_SUBSCRIPTION = "account.subscription" => "Manage subscription";
    HELP = "account.help" => "Help";
    LEGAL = "account.legal" => "Legal";
    PROFILE_ACCOUNT_ID = "profile.account-id" => "Account ID {id}";
    PROFILE_PLAYLISTS = "profile.playlists" => "Playlists";
    PROFILE_NO_PLAYLISTS = "profile.playlists.none" => "You haven't made any playlists yet.";
    PROFILE_SIGNED_OUT = "profile.signed-out" => "Sign in to see your profile.";

    // Bloqueados
    BLOCKED = "blocked.title" => "Blocked";
    BLOCKED_HELP = "blocked.help" => "View and edit your blocked content.";
    BLOCKED_ARTISTS = "blocked.artists" => "Artists";
    BLOCKED_SONGS = "blocked.songs" => "Songs";
    BLOCKED_NO_ARTISTS = "blocked.artists.empty" => "No blocked artists";
    BLOCKED_NO_SONGS = "blocked.songs.empty" => "No blocked songs";
    BLOCKED_LOADING = "blocked.loading" => "Loading…";
    BLOCKED_FAILED = "blocked.failed" => "Couldn't load your blocked content.";
    BLOCKED_RETRY = "blocked.retry" => "Retry";
    BLOCKED_UNKNOWN_ARTIST = "blocked.artists.unknown" => "Unknown artist";
    BLOCKED_UNKNOWN_SONG = "blocked.songs.unknown" => "Unknown song";
    UNBLOCK = "blocked.unblock" => "Unblock";
    UNBLOCK_NAMED = "blocked.unblock.named" => "Unblock {name}";
    BLOCK_ARTIST_FAILED = "blocked.toast.block-artist" => "Couldn't block the artist";
    UNBLOCK_ARTIST_FAILED = "blocked.toast.unblock-artist" => "Couldn't unblock the artist";
    BLOCK_TRACK_FAILED = "blocked.toast.block-song" => "Couldn't block the song";
    UNBLOCK_TRACK_FAILED = "blocked.toast.unblock-song" => "Couldn't unblock the song";
    EXPLICIT_OFF = "blocked.reason.explicit" => "explicit content is turned off";
    AI_OFF = "blocked.reason.ai" => "AI content is turned off";

    // Equalizador
    EQUALIZER = "equalizer.title" => "Equalizer";
    EQ_ENABLE = "equalizer.enable" => "Equalizer";
    EQ_ENABLE_HELP = "equalizer.enable.help" => "When off, or with every gain at zero, audio passes through untouched.";
    EQ_BANDS = "equalizer.bands" => "Bands";
    EQ_PREAMP = "equalizer.preamp" => "Preamp";
    EQ_PRESETS = "equalizer.presets" => "Presets";
    EQ_PRESET_FLAT = "equalizer.preset.flat" => "Flat";
    EQ_PRESET_BASS_BOOST = "equalizer.preset.bass-boost" => "Bass boost";
    EQ_PRESET_TREBLE_BOOST = "equalizer.preset.treble-boost" => "Treble boost";
    EQ_PRESET_VOCAL = "equalizer.preset.vocal" => "Vocal";
    EQ_PRESET_LOUDNESS = "equalizer.preset.loudness" => "Loudness";
    EQ_AUTOEQ = "equalizer.autoeq" => "Headphones";
    EQ_AUTOEQ_HELP = "equalizer.autoeq.help" => "Built-in starter curves, one per headphone model.";
    EQ_CUSTOM = "equalizer.custom" => "Custom";
    EQ_RESET = "equalizer.reset" => "Reset";
    EQ_DECREASE_NAMED = "equalizer.decrease-named" => "Decrease {name} by 0.5 dB";
    EQ_INCREASE_NAMED = "equalizer.increase-named" => "Increase {name} by 0.5 dB";

    // Comum
    CANCEL = "common.cancel" => "Cancel";
    CLOSE = "common.close" => "Close";
    SAVE = "common.save" => "Save";
    DELETE = "common.delete" => "Delete";
    MORE = "common.more" => "More";
    LOADING = "common.loading" => "Loading…";
    TRY_AGAIN = "common.try-again" => "Try again";
    REFRESH = "common.refresh" => "Refresh";
    PLAY = "common.play" => "Play";
    PAUSE = "common.pause" => "Pause";
    PREVIOUS = "common.previous" => "Previous";
    NEXT = "common.next" => "Next";
    SHUFFLE = "common.shuffle" => "Shuffle";
    SEARCH = "common.search" => "Search";
    HOME = "common.home" => "Home";
    QUIT = "common.quit" => "Quit";
    CREDITS = "common.credits" => "Credits";
    COPY = "common.copy" => "Copy";
    LINK_COPIED = "common.link-copied" => "Link copied";
    OFFLINE_TITLE = "common.offline.title" => "You're offline";
    NOTHING_PLAYING = "common.nothing-playing" => "Nothing playing";
    PICK_SOMETHING = "common.pick-something" => "Pick a track, album, or playlist";
    NOTHING_HERE = "common.nothing-here" => "Nothing here yet";
    NOT_DOWNLOADED = "common.not-downloaded" => "Not downloaded";
    FILTER_TRACKS = "common.filter-tracks" => "Filter tracks";
    THIS_LIST = "common.this-list" => "this list";

    // Tipos e rótulos
    TRACK = "kind.track" => "Track";
    ALBUM = "kind.album" => "Album";
    ARTIST = "kind.artist" => "Artist";
    PLAYLIST = "kind.playlist" => "Playlist";
    PUBLIC_PLAYLIST = "kind.playlist.public" => "Public Playlist";
    MIX = "kind.mix" => "Mix";
    RADIO = "kind.radio" => "Radio";
    VIDEO = "kind.video" => "Video";
    FOLDER = "kind.folder" => "Folder";
    TRACKS_TITLE = "kind.tracks" => "Songs";
    ALBUMS_TITLE = "kind.albums" => "Albums";
    ARTISTS_TITLE = "kind.artists" => "Artists";
    PLAYLISTS_TITLE = "kind.playlists" => "Playlists";
    MIXES_TITLE = "kind.mixes" => "Mixes";
    VIDEOS_TITLE = "kind.videos" => "Videos";
    UPLOADS_TITLE = "kind.uploads" => "Uploads";
    MIXES_AND_RADIO = "kind.mixes-and-radio" => "Mixes & Radio";
    LIKED_SONGS = "kind.liked-songs" => "Liked Songs";
    TITLE_LABEL = "kind.title" => "Title";

    // Menus de item e de faixa
    PLAY_NOW = "menu.play-now" => "Play now";
    PLAY_NEXT = "menu.play-next" => "Play next";
    ADD_TO_QUEUE = "menu.add-to-queue" => "Add to queue";
    ADDED_TO_QUEUE = "menu.added-to-queue" => "Added to queue";
    REMOVE_FROM_QUEUE = "menu.remove-from-queue" => "Remove from queue";
    ADD_TO_PLAYLIST = "menu.add-to-playlist" => "Add to playlist";
    REMOVE_FROM_PLAYLIST = "menu.remove-from-playlist" => "Remove from playlist";
    SHARE_WITH_ANYONE = "share.title" => "Share with anyone";
    SHARE_NOTE = "share.note" => "Music shared from TIDAL can be opened on other services";
    COPY_EMBED = "share.copy-embed" => "Copy embed code";
    EMBED_COPIED = "share.embed-copied" => "Embed code copied";
    GO_TO = "menu.go-to" => "Go to";
    GO_TO_ARTIST = "menu.go-to-artist" => "Go to artist";
    GO_TO_ALBUM = "menu.go-to-album" => "Go to album";
    GO_TO_ARTIST_RADIO = "menu.go-to-artist-radio" => "Go to artist radio";
    GO_TO_TRACK_RADIO = "menu.go-to-track-radio" => "Go to track radio";
    FOLLOW = "menu.follow" => "Follow";
    FOLLOWING = "menu.following" => "Following";
    UNFOLLOW = "menu.unfollow" => "Unfollow";
    BLOCK = "menu.block" => "Block";
    BIO = "menu.bio" => "Bio";
    ALLOW_TRACK = "menu.allow-track" => "Allow this track";
    DONT_PLAY = "menu.dont-play" => "Don't play this";
    LOAD_TRACKS_FAILED = "menu.load-tracks-failed" => "Couldn't load the tracks";
    NOTHING_TO_ADD = "menu.nothing-to-add" => "Nothing to add";
    STILL_LOADING_REMOVE = "menu.still-loading-remove" => "Still loading the playlist: several songs can be removed once it's all here";

    // Coleção, curtidas, salvos e downloads (botões)
    ADD_TO_COLLECTION = "collection.add" => "Add to My Collection";
    REMOVE_FROM_COLLECTION = "collection.remove" => "Remove from My Collection";
    ADD = "collection.add.short" => "Add";
    ADDED = "collection.added.short" => "Added";
    SAVE_FOR_LATER = "save-later.title" => "Save for Later";
    REMOVE_SAVE_FOR_LATER = "save-later.remove" => "Remove from Save for Later";
    DOWNLOAD = "downloads.download" => "Download";
    REMOVE_DOWNLOAD = "downloads.remove" => "Remove download";

    // Diálogos
    CHOOSE_COVER_REFUSED = "dialog.cover.refused" => "Choose a JPEG or PNG up to 20 MB";
    WRITE_DESCRIPTION = "dialog.description.hint" => "Write a description";
    NAME_FOLDER = "dialog.folder.hint" => "Give your new folder a name";
    CHOOSE = "dialog.choose" => "Choose";
    EDIT_PLAYLIST = "dialog.edit-playlist" => "Edit playlist";
    CREATE_PLAYLIST = "dialog.create-playlist" => "Create playlist";
    DESCRIPTION_COUNT = "dialog.description.count" => "{count}/{limit} characters";
    MAKE_IT_PUBLIC = "dialog.public" => "Make it public";
    PUBLIC_HELP = "dialog.public.help" => "Your playlist will be visible on your Profile and accessible by anyone.";
    SELECTED_COVER = "dialog.cover.selected" => "Selected playlist cover";
    CURRENT_COVER = "dialog.cover.current" => "Current playlist cover";
    PLAYLIST_COVER = "dialog.cover" => "Playlist cover";
    DELETE_PLAYLIST = "dialog.delete-playlist" => "Delete playlist";
    DELETE_PLAYLIST_BODY = "dialog.delete-playlist.body" => "Are you sure you want to delete this playlist? This action can't be undone.";
    DUPLICATE_ONE_TITLE = "dialog.duplicate.title.one" => "Track already in this playlist";
    DUPLICATE_MANY_TITLE = "dialog.duplicate.title.many" => "Tracks already in this playlist";
    ADD_ANYWAY = "dialog.duplicate.add-anyway" => "Add anyway";
    ADD_IT_AGAIN = "dialog.duplicate.again" => "Add it again?";
    ADD_THEM_ANYWAY = "dialog.duplicate.anyway" => "Add them anyway?";
    DUPLICATE_UNNAMED = "dialog.duplicate.unnamed" => "This track is already in “{playlist}”.";
    DUPLICATE_ONE = "dialog.duplicate.one" => "“{first}” is already in “{playlist}”.";
    DUPLICATE_TWO = "dialog.duplicate.two" => "“{first}” and “{second}” are already in “{playlist}”.";
    DUPLICATE_MORE = "dialog.duplicate.more" => "“{first}”, “{second}”, and {count} more are already in “{playlist}”.";
    RENAME_FOLDER = "dialog.rename-folder" => "Rename folder";
    NEW_FOLDER = "dialog.new-folder" => "New folder";

    // Cartão de atalhos
    KEY_SPACE = "shortcuts.key.space" => "Space";
    KEY_OR = "shortcuts.key.or" => "or";
    SHORTCUT_PLAY_PAUSE = "shortcuts.play-pause" => "Play or pause";
    SHORTCUT_PREVIOUS_NEXT = "shortcuts.previous-next" => "Previous or next";
    SHORTCUT_SEEK = "shortcuts.seek" => "Seek 10 seconds";
    SHORTCUT_VOLUME = "shortcuts.volume" => "Volume up or down";
    SHORTCUT_MUTE = "shortcuts.mute" => "Mute or unmute";
    SHORTCUT_LIKE = "shortcuts.like" => "Add or remove the playing track from My Collection";
    SHORTCUT_SHUFFLE = "shortcuts.shuffle" => "Toggle shuffle";
    SHORTCUT_REPEAT = "shortcuts.repeat" => "Cycle repeat";
    SHORTCUT_QUEUE = "shortcuts.queue" => "Show the queue";
    SHORTCUT_LYRICS = "shortcuts.lyrics" => "Show the lyrics";
    SHORTCUT_LEAVE_LYRICS = "shortcuts.leave-lyrics" => "Lyrics: leave full screen";
    SHORTCUT_EXTEND = "shortcuts.extend-selection" => "Track list: extend or shrink the selection";
    SHORTCUT_REMOVE = "shortcuts.remove-from-playlist" => "Remove from this playlist";
    SHORTCUT_SELECT_ALL = "shortcuts.select-all" => "Track list: select all";
    SHORTCUT_SIDEBAR = "shortcuts.sidebar" => "Show or hide the sidebar";
    SHORTCUT_BACK_FORWARD = "shortcuts.back-forward" => "Back or forward";
    SHORTCUT_CLOSE_WINDOW = "shortcuts.close-window" => "Close the window";

    // Login e sessão
    LOGIN_TITLE = "login.title" => "Log in to TidalGPUI";
    LOGIN_WAITING = "login.waiting" => "Waiting for you to approve in your browser";
    LOGIN_PASTE = "login.paste" => "Paste the address from your browser";
    LOG_IN = "login.log-in" => "Log in";
    LOG_IN_MAX = "login.log-in-max" => "Log in with Max (hi-res)";
    CONTINUE = "login.continue" => "Continue";
    LOGIN_REOPEN = "login.reopen" => "Didn't open? Open the sign-in page again";
    LOGIN_PROXY = "login.proxy" => "Proxy Settings";
    PROXY_MODE_HTTP = "login.proxy.http" => "HTTP";
    PROXY_MODE_SOCKS = "login.proxy.socks" => "SOCKS5";
    PROXY_HOST = "login.proxy.host" => "Host";
    PROXY_PORT = "login.proxy.port" => "Port";
    PROXY_USERNAME = "login.proxy.username" => "Username";
    PROXY_APPLY = "login.proxy.apply" => "Apply settings";
    CONNECTING = "login.connecting" => "Connecting to TIDAL…";
    PROXY_INVALID = "session.proxy-invalid" => "The proxy in the settings can't be used. Check it.";
    NO_CONNECTION = "session.no-connection" => "Can't reach TIDAL";
    VAULT_SAVE_FAILED = "session.vault-save-failed" => "Couldn't save the login in the system keyring; it lasts until you close the app";

    // Erros do TIDAL
    SOMETHING_WRONG = "error.crash" => "Something went wrong talking to TIDAL. Try again.";
    ERROR_NOT_SIGNED_IN = "error.not-signed-in" => "You're not signed in to TIDAL. Log in again.";
    ERROR_SIGN_IN_EXPIRED = "error.sign-in-expired" => "Your TIDAL session expired. Log in again.";
    ERROR_RATE_LIMITED = "error.rate-limited" => "TIDAL is limiting requests. Wait a moment.";
    ERROR_NETWORK = "error.network" => "Network error. Check your connection.";
    ERROR_OFFLINE = "error.offline" => "Offline mode is on";
    ERROR_DECODE = "error.decode" => "TIDAL's answer couldn't be read";
    ERROR_PROTECTED = "error.protected" => "This track is protected and can't be played";
    ERROR_MONTHLY_LIMIT = "error.monthly-limit" => "You reached TIDAL's monthly streaming limit";
    ERROR_COUNTRY = "error.country" => "TIDAL doesn't offer this in your connection's country";
    ERROR_SUBSCRIPTION = "error.subscription" => "Your TIDAL subscription doesn't include this";
    ERROR_UNAVAILABLE = "error.unavailable" => "This isn't available on TIDAL right now";
    ERROR_NOT_FOUND = "error.not-found" => "TIDAL couldn't find this";
    ERROR_FORBIDDEN = "error.forbidden" => "TIDAL doesn't allow this";
    ERROR_STATUS = "error.status" => "TIDAL answered with HTTP {status}";
    AUTH_PENDING = "error.auth.pending" => "The approval is still pending";
    AUTH_SLOW = "error.auth.slow" => "Slow down and try again in a moment";
    AUTH_EXPIRED = "error.auth.expired" => "The login code expired. Start again.";
    AUTH_REJECTED = "error.auth.rejected" => "TIDAL refused the sign-in. Log in again.";
    AUTH_RATE_LIMITED = "error.auth.rate-limited" => "Too many attempts. Wait a moment and try again.";
    AUTH_CANCELLED = "error.auth.cancelled" => "Sign-in canceled";
    AUTH_NO_CODE = "error.auth.no-code" => "That address has no login code. Paste the whole address TIDAL showed after signing in.";

    // Tocando agora
    SIMILAR_TRACKS = "now-playing.tab.similar" => "Similar tracks";
    LYRICS = "now-playing.tab.lyrics" => "Lyrics";
    TRACK_CRASHED = "now-playing.error.track-crashed" => "the track request crashed";
    TRACK_NOT_LOADED = "now-playing.error.track-not-loaded" => "the track did not load";
    LYRICS_CRASHED = "now-playing.error.lyrics-crashed" => "the lyrics request crashed";
    CREDITS_CRASHED = "now-playing.error.credits-crashed" => "the credits request crashed";
    RADIO_CRASHED = "now-playing.error.radio-crashed" => "the radio request crashed";
    BACKGROUND_BLUR = "now-playing.background.blur" => "Blur";
    BACKGROUND_COLOR = "now-playing.background.color" => "Color";
    CLOSE_NOW_PLAYING = "now-playing.close" => "Close now playing";
    LEAVE_FULL_SCREEN = "now-playing.leave-full-screen" => "Leave full screen (Esc)";
    FULL_SCREEN_LYRICS = "now-playing.full-screen-lyrics" => "Full screen lyrics";
    FULL_SCREEN = "now-playing.full-screen" => "Full screen";
    ARTIST_RADIO_CARD = "now-playing.artist-radio" => "Artist Radio";
    TRACK_RADIO_CARD = "now-playing.track-radio" => "Track Radio";
    SUGGESTED_TRACKS = "now-playing.suggested" => "Suggested tracks";
    LOADING_SUGGESTED = "now-playing.suggested.loading" => "Loading suggested tracks…";
    NO_SUGGESTIONS = "now-playing.suggested.empty" => "No suggestions for this track.";
    LOADING_CREDITS = "now-playing.credits.loading" => "Loading credits…";
    RELEASED = "now-playing.credits.released" => "Released";
    RECORD_LABEL = "now-playing.credits.label" => "Label";
    LOADING_LYRICS = "now-playing.lyrics.loading" => "Loading lyrics…";
    NO_LYRICS = "now-playing.lyrics.empty" => "No lyrics for this track.";
    INSTRUMENTAL = "now-playing.lyrics.instrumental" => "Instrumental";
    SYNC_LYRICS = "now-playing.lyrics.sync" => "Sync Lyrics";
    LYRICS_PANEL = "now-playing.lyrics.panel" => "Lyrics panel";
    CLOSE_LYRICS_PANEL = "now-playing.lyrics.panel-close" => "Close lyrics panel";
    LYRICS_BUSY = "lyrics.error.busy" => "The lyrics service is busy. Try again shortly.";
    LYRICS_UNREACHABLE = "lyrics.error.service-unreachable" => "Couldn't reach the lyrics service.";
    LRCLIB_STATUS = "lyrics.error.status" => "LRCLIB answered {status}";
    LRCLIB_UNREACHABLE = "lyrics.error.unreachable" => "cannot reach LRCLIB: {error}";
    LRCLIB_UNEXPECTED = "lyrics.error.unexpected" => "unexpected answer from LRCLIB: {error}";

    // Offline
    BANNER_MANUAL = "offline.banner.manual" => "Offline mode is on. Only your downloads play, and TidalGPUI makes no requests to TIDAL.";
    BANNER_LOST = "offline.banner.lost" => "You're offline. Only downloaded tracks play until you reconnect.";
    HINT_MANUAL = "offline.hint.manual" => "This needs a connection. Turn off offline mode to use TIDAL again.";
    HINT_LOST = "offline.hint.lost" => "TidalGPUI will reconnect automatically when your connection returns.";
    GO_ONLINE = "offline.go-online" => "Go online";
    OFFLINE_MODE_ON = "offline.title.manual" => "Offline mode is on";
    ALBUM_OFFLINE = "offline.page.album" => "This album will be here when you're back online.";
    ARTIST_OFFLINE = "offline.page.artist" => "This artist will be here when you're back online.";
    COLLECTION_OFFLINE = "offline.page.collection" => "Your collection will be here when you're back online.";
    HOME_OFFLINE = "offline.page.home" => "Your Home will be here when you're back online.";
    MIX_OFFLINE = "offline.page.mix" => "This mix will be here when you're back online.";
    PLAYLIST_OFFLINE = "offline.page.playlist" => "This playlist will be here when you're back online.";
    STATION_OFFLINE = "offline.page.station" => "This station will be here when you're back online.";
    PAGE_OFFLINE = "offline.page.shelf" => "This page will be here when you're back online.";
    SEARCH_OFFLINE = "offline.page.search" => "Search will work when you're back online.";
    OFFLINE_INDICATOR = "offline.indicator" => "Offline";

    // Álbum e créditos
    ALBUM_LONG_DATE = "album.long-date" => "{month} {day}, {year}";
    ALBUM_INFO_TAB = "album.info-tab" => "Info";
    ALBUM_REVIEW_TITLE = "album.review.title" => "Album Review";
    ALBUM_ADDITIONAL_CREDITS = "album.credits.additional" => "Additional Credits";
    ALBUM_NO_CREDITS = "album.credits.empty" => "No credits for this album.";

    // Páginas
    TOP_TRACKS = "artist.top-tracks" => "Top tracks";
    SHOW_ALL = "artist.show-all" => "Show all";
    SINGLES_AND_EPS = "artist.singles" => "Singles & EPs";
    COMPILATIONS = "artist.compilations" => "Compilations";
    LIVE_ALBUMS = "artist.live-albums" => "Live albums";
    APPEARS_ON = "artist.appears-on" => "Appears on";
    FANS_ALSO_LIKE = "artist.fans-also-like" => "Fans also like";
    ARTIST_ABOUT = "artist.about" => "Biography";
    ARTIST_OVERVIEW = "artist.overview" => "Overview";
    ARTIST_ABOUT_TAB = "artist.about-tab" => "About";
    VIEW_ALL = "shelf.view-all" => "View all";
    PROFILES = "collection.profiles" => "Profiles";
    NO_SAVED_ALBUMS = "collection.albums.empty" => "No saved albums";
    SAVED_ALBUMS_HERE = "collection.albums.empty.help" => "Saved albums appear here.";
    NO_FOLLOWED_ARTISTS = "collection.artists.empty" => "No followed artists";
    FOLLOWED_ARTISTS_HERE = "collection.artists.empty.help" => "Followed artists appear here.";
    CREATE_A_PLAYLIST = "collection.create-a-playlist" => "Create a playlist";
    NO_MIXES = "collection.mixes.empty" => "No mixes yet";
    MIXES_HERE = "collection.mixes.empty.help" => "Mixes and radios you add to your collection appear here.";
    NO_SAVED_VIDEOS = "collection.videos.empty" => "No saved videos";
    SAVED_VIDEOS_HERE = "collection.videos.empty.help" => "Saved videos appear here.";
    FILTER_ALBUMS = "collection.albums.filter" => "Filter albums";
    FILTER_PROFILES = "collection.profiles.filter" => "Filter profiles";
    FILTER_PLAYLISTS = "collection.playlists.filter" => "Filter playlists";
    FILTER_VIDEOS = "collection.videos.filter" => "Filter videos";
    OFFLINE_FILTER = "collection.offline" => "Offline";
    CREATE_FOLDER = "collection.create-folder" => "Create folder";
    SORTING = "collection.sorting" => "Sorting";
    NO_MATCHING_PLAYLISTS = "collection.playlists.no-match" => "No matching playlists";
    NO_PLAYABLE_TRACKS = "header.play.disabled" => "No playable tracks in this view";
    NO_PLAYABLE_SONGS = "header.shuffle.disabled" => "No playable songs in this view";
    SHARE = "header.share" => "Share";
    RECENTLY_PLAYED = "home.recently-played" => "Recently played";
    FOR_YOU = "home.tab.for-you" => "For you";
    STAFF_PICKS = "home.tab.staff-picks" => "Staff Picks";
    UPLOADS_TAB = "home.tab.uploads" => "Uploads";
    MY_MUSIC = "home.my-music" => "My music";
    FILTER_PLAYLIST = "playlist.filter" => "Filter playlist on title, artist or album";
    RECOMMENDED = "playlist.recommended" => "Recommended";
    STATION_TITLE = "radio.title" => "{name} Radio";
    WITH_ONE = "mix.with-one" => "With {first}";
    WITH_TWO = "mix.with-two" => "With {first} and {second}";
    WITH_THREE = "mix.with-three" => "With {first}, {second} and {third}";
    WITH_MORE = "mix.with-more" => "With {first}, {second}, {third} and more";
    RELOAD = "radio.reload" => "Reload";
    SAVE_AS_PLAYLIST = "radio.save-as-playlist" => "Save as playlist";
    BASED_ON_TRACK = "radio.based-on-track" => "Based on this track";
    BASED_ON_ARTIST = "radio.based-on-artist" => "Based on this artist";
    LOADING_STATION = "radio.loading" => "Loading station…";
    REFRESHING_STATION = "radio.refreshing" => "Refreshing station…";
    ALL_TAB = "tab.all" => "All";
    DID_YOU_MEAN = "search.did-you-mean" => "Did you mean";
    NO_RESULTS = "search.no-results" => "No results for “{query}”";
    ONLY_LOADED_PLAYING = "table.only-loaded" => "Only the songs loaded so far are playing";
    DISC_VOLUME = "table.volume" => "Volume {number}";
    COLUMN_TIME = "table.column.time" => "Time";
    ADDED_ON = "table.column.added-on" => "Added on";
    ADDED_BY = "table.column.added-by" => "Added by";
    NO_FILTER_MATCH = "table.no-match" => "No tracks match your filter";

    // Salvar para mais tarde
    SAVED_NOTHING = "save-later.empty.all" => "You haven't saved anything for later yet. Choose Save for Later on an album, song, artist, playlist or video.";
    SAVED_NO_ALBUMS = "save-later.empty.albums" => "You haven't saved any albums for later yet. Choose Save for Later on an album.";
    SAVED_NO_TRACKS = "save-later.empty.tracks" => "You haven't saved any tracks for later yet. Choose Save for Later on a song.";
    SAVED_NO_ARTISTS = "save-later.empty.artists" => "You haven't saved any artists for later yet. Choose Save for Later on an artist.";
    SAVED_NO_PLAYLISTS = "save-later.empty.playlists" => "You haven't saved any playlists for later yet. Choose Save for Later on a playlist.";
    SAVED_NO_VIDEOS = "save-later.empty.videos" => "You haven't saved any videos for later yet. Choose Save for Later on a video.";
    NOTHING_SAVED = "save-later.empty.title" => "Nothing saved for later";
    SAVE_LATER_LOAD_FAILED = "save-later.load-failed" => "Couldn't load Save for Later";
    SAVE_LATER_FAILED = "save-later.save-failed" => "Couldn't save for later";
    SAVE_LATER_REMOVE_FAILED = "save-later.remove-failed" => "Couldn't remove from Save for Later";

    // Histórico
    HISTORY = "history.title" => "History";
    UNKNOWN_TRACK = "history.unknown-track" => "Unknown track";
    HISTORY_LOAD_FAILED = "history.load-failed" => "Couldn't load your history";
    HISTORY_CLEARED = "history.cleared" => "Play history cleared";
    HISTORY_CLEAR_FAILED = "history.clear-failed" => "Couldn't clear your history";
    HISTORY_CLEAR_TITLE = "history.clear.title" => "Clear history?";
    HISTORY_CLEAR_BODY = "history.clear.body" => "The listening history kept on this computer will be removed. This can't be undone.";
    CLEAR_HISTORY = "history.clear.action" => "Clear history";
    NO_RECENT_PLAYS = "history.empty" => "No recent plays";
    PLAYED_TRACKS_HERE = "history.empty.help" => "Played tracks appear here.";

    // Downloads
    DOWNLOADS = "downloads.title" => "Downloads";
    DOWNLOAD_QUALITY = "settings.downloads.quality" => "Download quality";
    DOWNLOAD_QUALITY_HELP = "settings.downloads.quality.help" => "Downloads are kept inside TidalGPUI for offline listening, never as files to copy.";
    DOWNLOAD_QUALITY_SAME = "settings.downloads.quality.same" => "Same as streaming";
    DOWNLOAD_METERED = "settings.downloads.metered" => "Save data on metered connections";
    DOWNLOAD_METERED_HELP = "settings.downloads.metered.help" => "On: automatic downloads wait while the connection is metered; the ones you start yourself still go ahead.";
    DOWNLOADS_AT_ONCE = "settings.downloads.concurrency" => "Downloads at once";
    DOWNLOADS_AT_ONCE_HELP = "settings.downloads.concurrency.help" => "How many tracks download at the same time.";
    REMOVE_ALL_DOWNLOADS = "downloads.remove-all" => "Remove all downloads";
    REMOVE_ALL = "downloads.remove-all.action" => "Remove all";
    REMOVE_ALL_TITLE = "downloads.remove-all.title" => "Remove all downloads?";
    REMOVE_ALL_BODY = "downloads.remove-all.body" => "Every downloaded song will be removed from this computer and the download queue will be cleared.";
    DOWNLOADS_USAGE_FREE = "downloads.usage.free" => "{usage} · {free} free";
    DOWNLOAD_QUEUE = "downloads.queue" => "Download queue · {count}";
    RESUME_ALL = "downloads.resume-all" => "Resume all";
    PAUSE_ALL = "downloads.pause-all" => "Pause all";
    RETRY_FAILED = "downloads.retry-failed" => "Retry failed";
    CANCEL_ALL = "downloads.cancel-all" => "Cancel all";
    DISK_FULL_HELP = "downloads.disk-full.help" => "The disk is full. Free up space, then resume the downloads.";
    DOWNLOADS_SLOWED = "downloads.slowed" => "TIDAL asked downloads to slow down. They carry on shortly.";
    CANCEL_DOWNLOAD = "downloads.cancel" => "Cancel download";
    PAUSE_DOWNLOAD = "downloads.pause" => "Pause download";
    RESUME_DOWNLOAD = "downloads.resume" => "Resume download";
    DOWNLOADING = "downloads.progress" => "Downloading {done} of {total}";
    FAILURE_DISK_FULL = "downloads.failure.disk-full" => "The disk is full";
    FAILURE_UNAVAILABLE = "downloads.failure.unavailable" => "TIDAL has no download for this song";
    FAILURE_PROTECTED = "downloads.failure.protected" => "This song is protected and can't be downloaded";
    FAILURE_RATE_LIMITED = "downloads.failure.rate-limited" => "TIDAL is limiting requests";
    FAILURE_SIGNED_OUT = "downloads.failure.signed-out" => "Sign in to TIDAL again and retry";
    FAILURE_LOSSY = "downloads.failure.lossy" => "TIDAL only offered a lower quality";
    FAILURE_NETWORK = "downloads.failure.network" => "TIDAL could not be reached";
    JOB_WAITING = "downloads.state.waiting" => "Waiting";
    JOB_PAUSED = "downloads.state.paused" => "Paused";
    JOB_FAILED = "downloads.state.failed" => "Failed";
    DOWNLOADED_TITLE = "downloads.page.title" => "Downloaded";
    NO_DOWNLOADS = "downloads.empty" => "No downloads yet";
    NO_DOWNLOADS_HELP = "downloads.empty.help" => "Turn on Download on an album, playlist or mix to play it without a connection.";
    READ_SIGNED_OUT = "downloads.read.signed-out" => "sign in to TIDAL again and retry";
    READ_RATE_LIMITED = "downloads.read.rate-limited" => "TIDAL is limiting requests, try again in a minute";
    READ_UNAVAILABLE = "downloads.read.unavailable" => "TIDAL has no song list for this";
    READ_NETWORK = "downloads.read.network" => "TIDAL could not be reached, check the connection";
    DOWNLOAD_STARTED = "downloads.toast.started" => "Download started";
    DOWNLOAD_REMOVED = "downloads.toast.removed" => "Download removed";
    SONGS_UNAVAILABLE = "downloads.toast.unavailable" => "Songs not available: {count}";
    DOWNLOADS_NOT_READY = "downloads.toast.not-ready" => "Downloads aren't ready yet";
    DOWNLOAD_FAILED = "downloads.toast.failed" => "A download failed";
    DOWNLOAD_DONE = "downloads.toast.done" => "Downloaded";
    COULDNT_DOWNLOAD = "downloads.toast.couldnt" => "Couldn't download {name}: {reason}";
    NOT_ENOUGH_SPACE = "downloads.toast.no-space" => "There isn't enough disk space for {name}. It needs about {needed}, and {free} is free.";

    // Fila
    PLAYING_FROM_COLON = "queue.playing-from.colon" => "Playing from: ";
    PLAYING_FROM = "queue.playing-from" => "Playing from";
    CLEAR = "queue.clear" => "Clear";
    QUEUE_STILL_LOADING = "queue.still-loading" => "The queue is still loading: the playlist gets the songs loaded so far";
    PLAYING_NEXT = "queue.playing-next" => "Playing next";
    CLEAR_QUEUE = "queue.clear-all" => "Clear queue";
    NEXT_UP_FROM = "queue.next-up.from" => "Next up from {name}";
    NEXT_UP = "queue.next-up" => "Next up";
    NOTHING_QUEUED = "queue.empty" => "Nothing queued";
    QUEUED_HERE = "queue.empty.help" => "Queued tracks appear here.";
    PLAY_QUEUE = "queue.title" => "Play queue";
    SAVE_QUEUE = "queue.save" => "Save as a playlist";
    QUEUE_NAME = "queue.default-name" => "Queue {date}";

    // Barra do player e bandeja
    REPEAT = "player.repeat" => "Repeat";
    REPEAT_ONE = "player.repeat-one" => "Repeat one";
    REPEAT_OFF = "player.repeat-off" => "Repeat off";
    QUEUE = "player.queue" => "Queue";
    AUDIO_OUTPUT = "player.audio-output" => "Sound output";
    COMPACT_MODE = "player.compact" => "Compact mode";
    PICTURE_IN_PICTURE = "player.pip" => "Picture in picture";
    MUTE = "player.mute" => "Mute";
    UNMUTE = "player.unmute" => "Unmute";
    VOLUME = "player.volume" => "Volume";
    QUALITY_NOW = "player.quality.now" => "Now playing in {quality}";
    STREAM_FORMAT = "player.quality.stream-format" => "{bits}-bit {rate}kHz";
    BACK_TO_APP = "player.pip-back" => "Back to app";
    SHOW_APP = "tray.show" => "Show TidalGPUI";

    // Saída de áudio
    SYSTEM_DEFAULT_OUTPUT = "output.system-default" => "System default (shared)";
    SOUND_CARD = "output.sound-card" => "Sound card";
    FALLBACK_IN_USE = "output.fallback.in-use" => "device in use by another app";
    FALLBACK_NOT_ALLOWED = "output.fallback.not-allowed" => "no permission (add your user to the audio group)";
    FALLBACK_NO_DEVICE = "output.fallback.no-device" => "device not found";
    FALLBACK_UNSUPPORTED = "output.fallback.unsupported" => "device doesn't support this format";
    BLOCKER_VOLUME = "output.blocker.volume" => "volume below 100%";
    BLOCKER_CROSSFADE = "output.blocker.crossfade" => "crossfade on";
    BLOCKER_CROSSFADE_HW = "output.blocker.crossfade-hw" => "crossfade unavailable with hardware volume";
    BLOCKER_LOSSY = "output.blocker.lossy" => "lossy source, nothing to preserve";
    BLOCKER_SHARED = "output.blocker.shared" => "shared mode";
    OUTPUT_SHARED = "output.status.shared" => "Shared output → {device} · not bit-perfect: {reasons}";
    OUTPUT_FELL_BACK = "output.status.fell-back" => "Fell back to shared output → default · not bit-perfect: {reasons}";
    OUTPUT_WAITING = "output.status.waiting" => "Exclusive output → {device} · format known once the device plays";
    OUTPUT_BIT_PERFECT = "output.status.bit-perfect" => "Bit-perfect · {format} → {device} (exclusive)";
    OUTPUT_EXCLUSIVE = "output.status.exclusive" => "Exclusive · {format} → {device} · not bit-perfect: {reasons}";
    NO_AUDIO_OUTPUT = "output.unsupported-platform" => "no audio output on this platform";

    // Sidebar e topo
    HIDE_SIDEBAR = "sidebar.hide" => "Hide sidebar ({key})";
    SHOW_SIDEBAR = "sidebar.show" => "Show sidebar ({key})";
    SIDEBAR_NEEDS_ROOM = "sidebar.needs-room" => "Widen the window to show the sidebar";
    NAV_MUSIC = "sidebar.music" => "Music";
    NAV_COLLECTION = "sidebar.collection" => "Collection";
    NAV_EXPLORE = "sidebar.explore" => "Explore";
    NAV_FEED = "sidebar.feed" => "Feed";
    FEED_EMPTY = "feed.empty" => "New releases from artists you follow will show up here.";
    FEED_THIS_WEEK = "feed.this-week" => "This week";
    FEED_LAST_WEEK = "feed.last-week" => "Last week";
    FEED_THIS_MONTH = "feed.this-month" => "This month";
    FEED_OLDER = "feed.older" => "Older";
    FEED_SINGLE_BY = "feed.single-by" => "Single by {artists}";
    FEED_EP_BY = "feed.ep-by" => "EP by {artists}";
    FEED_ALBUM_BY = "feed.album-by" => "Album · {artists}";
    NAV_UPLOAD = "sidebar.upload" => "Upload";

    // My Activity
    MY_ACTIVITY = "activity.title" => "My Activity";
    ACTIVITY_TOP_ARTISTS = "activity.top-artists" => "Your Top Artists";
    ACTIVITY_PREVIOUS_MONTH = "activity.previous-month" => "Previous Month";
    ACTIVITY_THIS_MONTH = "activity.this-month" => "This Month";
    ACTIVITY_TAB = "activity.tab" => "{month} ’{year}";
    ACTIVITY_UPDATED = "activity.updated" => "Updated once a day";
    ACTIVITY_CURRENT_TWO = "activity.current.two" => "{first} and {second} are currently your top streamed artists with {first_streams} and {second_streams}.";
    ACTIVITY_CURRENT_ONE = "activity.current.one" => "{artist} is currently your top streamed artist with {streams}.";
    ACTIVITY_NO_STREAMS = "activity.no-streams" => "No streams counted yet this month.";
    ACTIVITY_PAST = "activity.past" => "{artist} was your top artist in {month} with {streams}.";
    ACTIVITY_NAMES = "activity.names" => "{first} and {second}";
    ACTIVITY_MOST_STREAMED = "activity.most-streamed" => "Your most streamed artist";
    ACTIVITY_SHARE = "activity.share" => "Share";
    ACTIVITY_COPIED = "activity.share.copied" => "Summary copied";
    ACTIVITY_DISCLAIMER = "activity.disclaimer" => "We do our best to calculate your listening activity.";
    ACTIVITY_LEARN_MORE = "activity.learn-more" => "Learn more";
    ACTIVITY_SUPPORTS_TITLE = "activity.supports.title" => "Your listening supports artists";
    ACTIVITY_SUPPORTS_BODY = "activity.supports.body" => "Your subscription helps fund TIDAL RISING, a program designed to support emerging talent.";
    ACTIVITY_LOCAL_TITLE = "activity.local.title" => "Listening in TidalGPUI";
    ACTIVITY_LOCAL_NOTE = "activity.local.note" => "Counted on this computer by TidalGPUI only. TIDAL's numbers above include every app you listen with.";
    ACTIVITY_LOCAL_EMPTY = "activity.local.empty" => "Nothing played in TidalGPUI this month yet.";
    ACTIVITY_LOCAL_FAILED = "activity.local.failed" => "Couldn't read your listening on this computer.";
    ACTIVITY_LOCAL_TIME = "activity.local.time" => "{hours} h {minutes} min";
    ACTIVITY_TIME_LABEL = "activity.local.time-label" => "Listening time this month";
    ACTIVITY_STREAMS_LABEL = "activity.local.streams-label" => "Streams this month";
    ACTIVITY_STREAK_CURRENT = "activity.local.streak-current" => "Current streak";
    ACTIVITY_STREAK_LONGEST = "activity.local.streak-longest" => "Longest streak";
    ACTIVITY_HOURS = "activity.local.hours" => "Listening by hour";
    ACTIVITY_HOUR = "activity.local.hour" => "{hour}:00, {minutes} min";
    ACTIVITY_LOCAL_ARTISTS = "activity.local.artists" => "Top artists this month";
    ACTIVITY_LOCAL_TRACKS = "activity.local.tracks" => "Top tracks this month";
    MONTH_JANUARY = "month.january" => "January";
    MONTH_FEBRUARY = "month.february" => "February";
    MONTH_MARCH = "month.march" => "March";
    MONTH_APRIL = "month.april" => "April";
    MONTH_MAY = "month.may" => "May";
    MONTH_JUNE = "month.june" => "June";
    MONTH_JULY = "month.july" => "July";
    MONTH_AUGUST = "month.august" => "August";
    MONTH_SEPTEMBER = "month.september" => "September";
    MONTH_OCTOBER = "month.october" => "October";
    MONTH_NOVEMBER = "month.november" => "November";
    MONTH_DECEMBER = "month.december" => "December";

    // Uploads
    UPLOAD_EMPTY_TITLE = "uploads.empty.title" => "Find new fans for your music";
    UPLOAD_EMPTY_BODY = "uploads.empty.body" => "Upload your track and share it with listeners or collaborators right away";
    UPLOAD_DROP_HINT = "uploads.drop-hint" => "Or drag and drop file";
    UPLOAD_LOAD_FAILED = "uploads.load-failed" => "An error occurred while loading your uploads. Please try again later.";
    UPLOAD_UNTITLED = "uploads.untitled" => "Untitled";
    UPLOAD_WAITING = "uploads.status.waiting" => "Waiting";
    UPLOAD_PREPARING = "uploads.status.preparing" => "Preparing…";
    UPLOAD_SENDING = "uploads.status.sending" => "Uploading ({percent}%)…";
    UPLOAD_PAUSED = "uploads.status.paused" => "Paused";
    UPLOAD_FAILED = "uploads.status.failed" => "Error uploading file: {reason}";
    UPLOAD_DONE = "uploads.status.done" => "Uploaded";
    UPLOAD_UPLOADING = "uploads.card.uploading" => "Uploading…";
    UPLOAD_RESUME = "uploads.resume" => "Resume";
    UPLOAD_RETRY = "uploads.retry" => "Retry";
    UPLOAD_UNSUPPORTED = "uploads.error.unsupported" => "This file format isn't supported.";
    UPLOAD_EMPTY_FILE = "uploads.error.empty" => "This file is empty.";
    UPLOAD_TOO_LARGE = "uploads.error.too-large" => "This file is larger than 5 GB.";
    UPLOAD_UNREADABLE = "uploads.error.unreadable" => "The file could not be read.";
    UPLOAD_CHANGED = "uploads.error.changed" => "The file changed during the upload.";
    UPLOAD_NO_ARTIST = "uploads.error.no-artist" => "Your account has no TIDAL artist profile yet.";
    UPLOAD_REFUSED = "uploads.error.refused" => "TIDAL refused the upload.";
    UPLOAD_STORAGE = "uploads.error.storage" => "The upload queue couldn't be saved.";
    ALL_PLAYLISTS = "sidebar.all-playlists" => "All playlists";
    SORT_PLAYLISTS = "sidebar.sort" => "Sort playlists";
    SIDEBAR_EMPTY = "sidebar.empty" => "Nothing here yet.";
    CLICK_TO_RETRY = "sidebar.retry" => "Click to retry";
    RENAME = "sidebar.rename" => "Rename";
    DELETE_FOLDER = "sidebar.delete-folder" => "Delete folder";
    UNPIN = "sidebar.unpin" => "Unpin";
    PIN_TO_TOP = "sidebar.pin" => "Pin to top";
    BACK = "topbar.back" => "Back";
    FORWARD = "topbar.forward" => "Forward";
    RECENT_SEARCHES = "topbar.recent-searches" => "Recent Searches";

    // Playlists: menus, seletor e avisos
    MOVE_TO_FOLDER = "playlist.menu.move" => "Move to folder";
    MAKE_PRIVATE = "playlist.menu.private" => "Make private";
    MAKE_PUBLIC = "playlist.menu.public" => "Make public";
    SHOW_ALL_FOLDERS = "playlist.menu.all-folders" => "Show all folders";
    RECENT = "playlist.menu.recent" => "Recent";
    CREATE_NEW_PLAYLIST = "playlist.picker.create" => "Create new playlist";
    SHOW_ALL_PLAYLISTS = "playlist.picker.all" => "Show all playlists";
    NO_EDITABLE_PLAYLISTS = "playlist.picker.empty" => "No editable playlists";
    COULDNT_ADD_TO = "playlist.toast.add-failed" => "Couldn't add to {name}";
    ADDED_TO = "playlist.toast.added" => "Added to {name}";
    REMOVED_FROM_PLAYLIST = "playlist.toast.removed" => "Removed from playlist";
    REMOVE_FAILED = "playlist.toast.remove-failed" => "Couldn't remove from playlist";
    CREATE_FAILED = "playlist.toast.create-failed" => "Couldn't create the playlist";
    PLAYLIST_CREATED = "playlist.toast.created" => "Playlist created";
    UPDATE_FAILED = "playlist.toast.update-failed" => "Couldn't update the playlist";
    PLAYLIST_UPDATED = "playlist.toast.updated" => "Playlist updated";
    NOW_PUBLIC = "playlist.toast.public" => "Playlist is now public";
    NOW_PRIVATE = "playlist.toast.private" => "Playlist is now private";
    PLAYLIST_DELETED = "playlist.toast.deleted" => "Playlist deleted";
    DELETE_FAILED = "playlist.toast.delete-failed" => "Couldn't delete the playlist";
    FOLDER_CREATED = "folder.toast.created" => "Folder created";
    MOVE_FAILED = "playlist.toast.move-failed" => "Couldn't move the playlist";
    FOLDER_CREATE_FAILED = "folder.toast.create-failed" => "Couldn't create the folder";
    FOLDER_RENAMED = "folder.toast.renamed" => "Folder renamed";
    FOLDER_RENAME_FAILED = "folder.toast.rename-failed" => "Couldn't rename the folder";
    PLAYLIST_MOVED = "playlist.toast.moved" => "Playlist moved";
    FOLDER_DELETED = "folder.toast.deleted" => "Folder deleted";
    FOLDER_DELETE_FAILED = "folder.toast.delete-failed" => "Couldn't delete the folder";
    COLLECTION_UPDATE_FAILED = "collection.toast.update-failed" => "Couldn't update My Collection";

    // Ordenação da biblioteca
    SORT_NAME = "sort.name" => "Name";
    SORT_TIDAL_ORDER = "sort.tidal-order" => "TIDAL order";
    SORT_CUSTOM_ORDER = "sort.custom-order" => "Local custom order";
    SORT_CREATED = "sort.created" => "Created date";
    SORT_ADDED = "sort.added" => "Date added";
    SORT_ALPHABETICAL = "sort.alphabetical" => "Alphabetical";
    SORT_A_Z = "sort.a-z" => "A-Z";
    SORT_UPDATED = "sort.updated" => "Updated date";
    SORT_RELEASED = "sort.released" => "Release date";
    SORT_MIX_TYPE = "sort.mix-type" => "Mix type";

    // Player (avisos)
    STATION_EMPTY = "player.station-empty" => "nothing playable on this station";
    COULDNT_PLAY = "player.play-failed" => "Couldn't play {name}";
    VIDEO_NOT_SUPPORTED = "player.video-not-supported" => "Video playback isn't supported yet";
    VIDEO_DECODER_MISSING = "player.video.decoder-missing" => "Video decoder unavailable, showing the still cover";
    LOADING_TO_QUEUE = "player.queue.loading" => "Loading {name} to queue…";
    QUEUE_FAILED = "player.queue.failed" => "Couldn't add {name} to queue";
    NOTHING_TO_QUEUE = "player.queue.nothing" => "{name} has no playable tracks to queue";
    NOTHING_TO_PLAY = "player.nothing-to-play" => "nothing to play";
    COULDNT_LOAD_REST = "player.load-rest-failed" => "Couldn't load the rest of {name}";
}

plurals! {
    TRACKS = "count.tracks" => "{count} track", "{count} tracks";
    SONGS = "count.songs" => "{count} song", "{count} songs";
    ITEMS = "count.items" => "{count} item", "{count} items";
    TRACKS_DURATION = "count.tracks-duration" => "{count} track · {duration}", "{count} tracks · {duration}";
    PLAYLIST_ITEMS = "count.playlist-items" => "{count} Item ({duration})", "{count} Items ({duration})";
    FOLLOWERS = "count.followers" => "{count} follower", "{count} followers";
    TRACKS_WILL_BE_ADDED = "count.tracks-will-be-added" => "{count} track will be added.", "{count} tracks will be added.";
    REMOVED_TRACKS = "count.removed-tracks" => "Removed {count} track from playlist", "Removed {count} tracks from playlist";
    QUEUED_FROM = "count.queued-from" => "{count} track from {name} added to queue", "{count} tracks from {name} added to queue";
    UPLOAD_PUBLIC_TRACKS = "count.uploads-public" => "Public · {count} track", "Public · {count} tracks";
    UPLOAD_LINK_TRACKS = "count.uploads-link" => "· {count} track", "· {count} tracks";
    STREAMS = "count.streams" => "{count} stream", "{count} streams";
    DAYS = "count.days" => "{count} day", "{count} days";
    DAYS_LEFT = "count.days-left" => "{count} day left", "{count} days left";
    SKIPPED = "count.skipped" => "{count} track couldn't be played: {reason}", "{count} tracks couldn't be played: {reason}";
    OFFLINE_COUNT = "collection.offline-count" => "{count} offline", "{count} offline";
}
