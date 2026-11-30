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
}
