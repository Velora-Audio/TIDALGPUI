use serde::{Deserialize, Serialize};

/// UUID de imagem do TIDAL, como vem da API (`a1b2-c3d4`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Image(pub String);

impl Image {
    pub fn url(&self, width: u32, height: u32) -> String {
        let uuid = self.0.replace('-', "/");
        format!("https://resources.tidal.com/images/{uuid}/{width}x{height}.jpg")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_url_uses_slashes() {
        assert_eq!(
            Image("a1b2-c3d4".into()).url(320, 320),
            "https://resources.tidal.com/images/a1b2/c3d4/320x320.jpg"
        );
    }
}
