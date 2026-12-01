use serde::{Deserialize, Serialize};

/// Qualidade de áudio, da menor para a maior (`Ord` segue esta ordem).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum AudioQuality {
    Low,
    High,
    Lossless,
    HiResLossless,
}

impl AudioQuality {
    /// Todas as qualidades, da menor para a maior.
    pub const ALL: [Self; 4] = [Self::Low, Self::High, Self::Lossless, Self::HiResLossless];

    /// O rótulo curto da barra de reprodução (contrato com a pílula da barra).
    pub fn label(self) -> &'static str {
        match self {
            AudioQuality::Low => "LOW",
            AudioQuality::High => "HIGH",
            AudioQuality::Lossless => "LOSSLESS",
            AudioQuality::HiResLossless => "MAX",
        }
    }

    /// A chave minúscula gravada no `settings.json`.
    pub fn settings_key(self) -> &'static str {
        match self {
            AudioQuality::Low => "low",
            AudioQuality::High => "high",
            AudioQuality::Lossless => "lossless",
            AudioQuality::HiResLossless => "hireslossless",
        }
    }

    pub fn as_api(self) -> &'static str {
        match self {
            AudioQuality::Low => "LOW",
            AudioQuality::High => "HIGH",
            AudioQuality::Lossless => "LOSSLESS",
            AudioQuality::HiResLossless => "HI_RES_LOSSLESS",
        }
    }

    /// `"HI_RES"` (nome antigo da API) e `"HIRES_LOSSLESS"` (a tag que o
    /// `quality_badge_of` lê) também viram `HiResLossless`.
    pub fn from_api(s: &str) -> Option<Self> {
        match s {
            "LOW" => Some(AudioQuality::Low),
            "HIGH" => Some(AudioQuality::High),
            "LOSSLESS" => Some(AudioQuality::Lossless),
            "HI_RES" | "HI_RES_LOSSLESS" | "HIRES_LOSSLESS" => Some(AudioQuality::HiResLossless),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quality_api_roundtrip_and_order() {
        for q in [
            AudioQuality::Low,
            AudioQuality::High,
            AudioQuality::Lossless,
            AudioQuality::HiResLossless,
        ] {
            assert_eq!(AudioQuality::from_api(q.as_api()), Some(q));
        }
        assert!(AudioQuality::Low < AudioQuality::HiResLossless);
        assert_eq!(
            AudioQuality::from_api("HI_RES"),
            Some(AudioQuality::HiResLossless)
        );
        // A tag do `quality_badge_of` (`HIRES_LOSSLESS`, sem `_` depois
        // do HI) também vale na API.
        assert_eq!(
            AudioQuality::from_api("HIRES_LOSSLESS"),
            Some(AudioQuality::HiResLossless)
        );
        assert_eq!(AudioQuality::from_api("x"), None);
    }

    #[test]
    fn label_settings_key_and_all_follow_order() {
        assert_eq!(AudioQuality::ALL.len(), 4);
        assert_eq!(AudioQuality::Low.label(), "LOW");
        assert_eq!(AudioQuality::HiResLossless.label(), "MAX");
        assert_eq!(AudioQuality::HiResLossless.settings_key(), "hireslossless");
        for (i, q) in AudioQuality::ALL.iter().enumerate() {
            assert_eq!(
                *q,
                [
                    AudioQuality::Low,
                    AudioQuality::High,
                    AudioQuality::Lossless,
                    AudioQuality::HiResLossless
                ][i]
            );
        }
    }
}
