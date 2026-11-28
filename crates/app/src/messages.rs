//! Os textos de interface das telas da F7, cada um com a chave do catálogo.
//!
//! Hoje [`Message::text`] devolve o inglês; os catálogos (F7, tarefa 4)
//! passam a procurar a tradução pela [`Message::key`] aqui, e nenhuma tela
//! muda. Texto novo de tela entra nesta lista. Os textos das telas
//! anteriores ainda moram nelas.

/// Um texto de interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Message {
    /// A chave estável no catálogo (o `msgctxt` do `.po`).
    pub key: &'static str,
    /// O original em inglês (o `msgid` e o texto de reserva).
    pub en: &'static str,
}

impl Message {
    pub fn text(self) -> &'static str {
        self.en
    }
}

macro_rules! messages {
    ($($name:ident = $key:literal => $en:literal;)*) => {
        $(pub const $name: Message = Message { key: $key, en: $en };)*

        /// Todos os textos, para o catálogo conferir a cobertura.
        #[cfg(test)]
        pub const ALL: &[Message] = &[$($name),*];
    };
}

messages! {
    SETTINGS = "settings.title" => "Settings";
    ACCOUNT = "settings.account" => "Account";
    ACCOUNT_SIGNED_OUT = "settings.account.signed-out" => "You're not signed in.";
    LOG_OUT = "settings.account.log-out" => "Log out";
    PLAYBACK = "settings.playback" => "Playback";
    OFFLINE_MODE = "settings.playback.offline" => "Offline mode";
    OFFLINE_MODE_HELP = "settings.playback.offline.help" =>
        "Play only your downloads and make no requests to TIDAL until you turn it off.";
    AUDIO = "settings.audio" => "Audio";
    OUTPUT_DEVICE = "settings.audio.output" => "Output device";
    OUTPUT_DEVICE_HELP = "settings.audio.output.help" =>
        "The speakers or headphones to play on.";
    APPEARANCE = "settings.appearance" => "Appearance";
    THEME = "settings.appearance.theme" => "Theme";
    THEME_HELP = "settings.appearance.theme.help" => "Changes apply right away.";
    THEME_DARK = "settings.appearance.theme.dark" => "Dark";
    THEME_LIGHT = "settings.appearance.theme.light" => "Light";
    LANGUAGE = "settings.language" => "Language";
    LANGUAGE_CURRENT = "settings.language.current" => "English";
    LANGUAGE_HELP = "settings.language.help" => "TidalGPUI is only in English for now.";
    STORAGE = "settings.storage" => "Storage";
    STORAGE_SETTINGS = "settings.storage.settings" => "Settings";
    STORAGE_STATE = "settings.storage.state" => "Library, downloads and history";
    STORAGE_CACHE = "settings.storage.cache" => "Cache";
    STORAGE_UNKNOWN = "settings.storage.unknown" => "No folder on this system";
    OPEN_DOWNLOADS = "settings.storage.open-downloads" => "Open Downloads";
    ABOUT = "settings.about" => "About";
    NOT_AFFILIATED = "settings.about.not-affiliated" =>
        "TidalGPUI is not affiliated with TIDAL.";
    KEYBOARD_SHORTCUTS = "settings.about.shortcuts" => "Keyboard shortcuts";
    SIDEBAR_NEEDS_ROOM = "sidebar.needs-room" => "Widen the window to show the sidebar";
    ALLOW_EXPLICIT = "settings.playback.explicit" => "Allow explicit content";
    ALLOW_EXPLICIT_HELP = "settings.playback.explicit.help" =>
        "When off, explicit songs are greyed out and left out of playback and the queue.";
    ALLOW_AI = "settings.playback.ai" => "Allow AI content";
    ALLOW_AI_HELP = "settings.playback.ai.help" =>
        "When off, songs labeled as AI-made are greyed out and left out of playback and the queue.";
    BLOCKED = "blocked.title" => "Blocked";
    BLOCKED_HELP = "blocked.help" => "View and edit your blocked content.";
    BLOCKED_OPEN = "settings.playback.blocked.open" => "View";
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
    BLOCK_ARTIST_FAILED = "blocked.toast.block-artist" => "Couldn't block the artist";
    UNBLOCK_ARTIST_FAILED = "blocked.toast.unblock-artist" => "Couldn't unblock the artist";
    BLOCK_TRACK_FAILED = "blocked.toast.block-song" => "Couldn't block the song";
    UNBLOCK_TRACK_FAILED = "blocked.toast.unblock-song" => "Couldn't unblock the song";
    EQUALIZER = "equalizer.title" => "Equalizer";
    EQUALIZER_OPEN = "settings.audio.equalizer.open" => "Open equalizer";
    EQUALIZER_HELP = "settings.audio.equalizer.help" =>
        "Bands, presets and headphone curves. Off or flat passes audio through untouched.";
    EQ_ENABLE = "equalizer.enable" => "Equalizer";
    EQ_ENABLE_HELP = "equalizer.enable.help" =>
        "When off, or with every gain at zero, audio passes through untouched.";
    EQ_BANDS = "equalizer.bands" => "Bands";
    EQ_PREAMP = "equalizer.preamp" => "Preamp";
    EQ_PRESETS = "equalizer.presets" => "Presets";
    EQ_PRESET_FLAT = "equalizer.preset.flat" => "Flat";
    EQ_PRESET_BASS_BOOST = "equalizer.preset.bass-boost" => "Bass boost";
    EQ_PRESET_TREBLE_BOOST = "equalizer.preset.treble-boost" => "Treble boost";
    EQ_PRESET_VOCAL = "equalizer.preset.vocal" => "Vocal";
    EQ_PRESET_LOUDNESS = "equalizer.preset.loudness" => "Loudness";
    EQ_AUTOEQ = "equalizer.autoeq" => "Headphones";
    EQ_AUTOEQ_HELP = "equalizer.autoeq.help" =>
        "Built-in starter curves, one per headphone model.";
    EQ_CUSTOM = "equalizer.custom" => "Custom";
    EQ_RESET = "equalizer.reset" => "Reset";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_unique() {
        let keys: std::collections::HashSet<&str> = ALL.iter().map(|m| m.key).collect();
        assert_eq!(keys.len(), ALL.len());
    }
}
