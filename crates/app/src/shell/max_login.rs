//! O login com Max (PKCE) passa a qualidade pedida para Max; uma escolha do
//! usuário, anterior ou posterior, nunca é sobrescrita por um login.

use desktop_platform::paths::AppDirs;
use tidalgpui_model::AudioQuality;

use crate::settings::Settings;

/// Marca, ao lado do `settings.json`, de que o usuário escolheu a qualidade
/// (escolher o padrão de fábrica não se distingue de nunca ter escolhido).
const MARKER: &str = "quality-chosen";

pub(super) struct QualityChoice {
    /// A última qualidade vista nas configurações.
    seen: AudioQuality,
    chosen: bool,
}

impl QualityChoice {
    pub(super) fn load(settings: &Settings, dirs: Option<&AppDirs>) -> Self {
        let quality = settings.tidal_quality;
        // Fora do padrão e abaixo do Max: escolha anterior à marca.
        let picked = ![
            Settings::default().tidal_quality,
            AudioQuality::HiResLossless,
        ]
        .contains(&quality);
        Self {
            seen: quality,
            chosen: picked || dirs.is_some_and(|dirs| dirs.config.join(MARKER).exists()),
        }
    }

    /// As configurações mudaram: uma qualidade nova que não veio do login é
    /// escolha do usuário.
    pub(super) fn observe(&mut self, quality: AudioQuality, dirs: Option<&AppDirs>) {
        if quality == self.seen {
            return;
        }
        self.seen = quality;
        self.chosen = true;
        if let Some(dirs) = dirs
            && let Err(error) = std::fs::create_dir_all(&dirs.config)
                .and_then(|()| std::fs::write(dirs.config.join(MARKER), b""))
        {
            log::warn!("não foi possível marcar a qualidade escolhida: {error}");
        }
    }

    /// O login com Max vingou: a qualidade a aplicar, se o usuário não
    /// escolheu outra.
    pub(super) fn upgrade(&mut self) -> Option<AudioQuality> {
        if self.chosen {
            return None;
        }
        self.seen = AudioQuality::HiResLossless;
        Some(self.seen)
    }
}
