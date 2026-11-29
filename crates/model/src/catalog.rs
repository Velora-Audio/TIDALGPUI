use std::fmt;

use serde::{Deserialize, Serialize};

use crate::{AlbumId, ArtistId, AudioQuality, Image, MixId, Page, PlaylistId, TrackId, Video};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArtistRef {
    pub id: ArtistId,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AlbumRef {
    pub id: AlbumId,
    pub title: String,
    pub cover: Option<Image>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: TrackId,
    pub title: String,
    pub version: Option<String>,
    pub duration_secs: u32,
    pub track_number: u32,
    pub volume_number: u32,
    pub explicit: bool,
    /// O TIDAL rotula a faixa como feita com IA (regra 14: o filtro "Allow
    /// AI content" a deixa de fora). `#[serde(default)]`: JSON guardado sem
    /// o campo e a fixture da F1 continuam decodificando (ausente = false).
    #[serde(default)]
    pub ai: bool,
    pub artists: Vec<ArtistRef>,
    pub album: Option<AlbumRef>,
    pub quality: Option<AudioQuality>,
    pub streamable: bool,
    /// O ISRC da gravação (o dedupe por gravação da fila usa — mesma
    /// gravação sob outro id/álbum não volta a tocar). `#[serde(default)]`:
    /// JSON guardado sem o campo (e fixture da F1) continua decodificando.
    #[serde(default)]
    pub isrc: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Album {
    pub id: AlbumId,
    pub title: String,
    pub artists: Vec<ArtistRef>,
    pub cover: Option<Image>,
    pub release_date: Option<String>,
    pub number_of_tracks: u32,
    pub duration_secs: u32,
    pub explicit: bool,
    pub quality: Option<AudioQuality>,
    /// A linha de copyright do lançamento ("(P) 2013 …"), que os créditos
    /// do now playing mostram como Label quando o TIDAL a manda.
    #[serde(default)]
    pub copyright: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Artist {
    pub id: ArtistId,
    pub name: String,
    pub picture: Option<Image>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Playlist {
    pub id: PlaylistId,
    pub title: String,
    pub description: Option<String>,
    pub creator_name: Option<String>,
    pub image: Option<Image>,
    pub square_image: Option<Image>,
    pub number_of_tracks: u32,
    pub duration_secs: u32,
    /// Quando ela mudou pela última vez, como o TIDAL escreve (ISO 8601).
    #[serde(default)]
    pub last_updated: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mix {
    pub id: MixId,
    pub title: String,
    pub subtitle: Option<String>,
    pub image_url: Option<String>,
    /// O tipo como o TIDAL o nomeia (`DISCOVERY_MIX`, `TRACK_MIX`, …).
    #[serde(default)]
    pub mix_type: Option<String>,
}

/// Uma linha dos créditos de um lançamento: quem fez o quê; o papel vem
/// quando o TIDAL o nomeia ("Main Artist", "Producer", …).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Credit {
    pub name: String,
    pub role: Option<String>,
    /// O artista do TIDAL quando o contribuidor é um (o
    /// `includeContributors` traz o id); a aba de créditos o torna link.
    #[serde(default)]
    pub artist_id: Option<ArtistId>,
}

/// Os créditos de UMA faixa de um álbum (`albums/{id}/items/credits`):
/// quem fez o quê naquela gravação.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackCredits {
    pub track_id: TrackId,
    pub credits: Vec<Credit>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchResults {
    pub artists: Page<Artist>,
    pub albums: Page<Album>,
    pub tracks: Page<Track>,
    pub playlists: Page<Playlist>,
}

/// Um destaque da busca v2 (`topHits`/`directHits`): o item na forma do
/// `model`, de um dos cinco tipos que este cliente mostra. Tipos novos do
/// TIDAL ficam de fora (o app não os entende — e os desconhecidos somem).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SearchTopHit {
    Track(Track),
    Album(Album),
    Artist(Artist),
    Playlist(Playlist),
    Video(Video),
}

/// A resposta da busca v2 (`v2/search/`, a da página de resultados do
/// player web): o primeiro hit ranqueado, uma página por tipo — vídeo
/// incluído, que o v1 não traz — e a correção ortográfica sugerida.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchResultsV2 {
    pub top_hits: Option<SearchTopHit>,
    pub tracks: Page<Track>,
    pub albums: Page<Album>,
    pub artists: Page<Artist>,
    pub playlists: Page<Playlist>,
    pub videos: Page<Video>,
    /// As faixas enviadas pelo usuário (`UPLOADS`).
    pub uploads: Page<Track>,
    pub did_you_mean: Option<String>,
}

/// O grupo da discografia de um artista, como os chips da página do
/// TIDAL o separam.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ReleaseFilter {
    Albums,
    EpSingles,
    Compilations,
    AppearsOn,
}

impl ReleaseFilter {
    /// O valor do parâmetro `filter` de `artists/{id}/albums`. O v1 só tem
    /// três valores — `ALBUMS`, `EPSANDSINGLES` e `COMPILATIONS` — e o
    /// `COMPILATIONS` é a lista "Appears On" do TIDAL (o endpoint não tem
    /// um filtro próprio para ela: `EPSINGLES`, um palpite parecido, dá
    /// 404; TidalFast manda `COMPILATIONS` no seu grupo AppearsOn). A
    /// separação fina entre "Compilations" e "Appears On" fica nos
    /// módulos da página do artista, não neste filtro.
    pub fn as_query(self) -> &'static str {
        match self {
            Self::Albums => "ALBUMS",
            Self::EpSingles => "EPSANDSINGLES",
            Self::Compilations | Self::AppearsOn => "COMPILATIONS",
        }
    }
}

/// O manifesto de reprodução que o TIDAL devolveu para uma faixa: a
/// qualidade REAL (`actual_quality` — pode ser menor que a pedida, e o
/// downgrade fica visível), o codec e a fonte do stream.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackManifest {
    pub actual_quality: AudioQuality,
    pub codec: String,
    pub source: ManifestSource,
}

/// A fonte do stream: BTS (uma URL progressiva) ou o XML cru do MPD DASH
/// (o parse fica no engine, não aqui).
#[derive(Clone, PartialEq)]
pub enum ManifestSource {
    Bts { url: String },
    Dash(String),
}

impl fmt::Debug for ManifestSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // A URL do BTS e as URLs dentro do MPD carregam token na query:
        // nenhuma delas sai no Debug (como o `PkceLogin`).
        match self {
            ManifestSource::Bts { .. } => {
                f.debug_struct("Bts").field("url", &"<stream url>").finish()
            }
            ManifestSource::Dash(_) => f.debug_tuple("Dash").field(&"<mpd xml>").finish(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_filter_query_values_are_the_ones_the_v1_serves() {
        use ReleaseFilter::*;
        assert_eq!(Albums.as_query(), "ALBUMS");
        assert_eq!(EpSingles.as_query(), "EPSANDSINGLES");
        assert_eq!(Compilations.as_query(), "COMPILATIONS");
        // O AppearsOn divide o filtro do Compilations: é o que o v1 tem
        // (o COMPILATIONS do v1 é a lista "Appears On").
        assert_eq!(AppearsOn.as_query(), "COMPILATIONS");
    }

    #[test]
    fn manifest_debug_hides_stream_urls_and_tokens() {
        let bts = PlaybackManifest {
            actual_quality: AudioQuality::Lossless,
            codec: "flac".into(),
            source: ManifestSource::Bts {
                url: "https://sp-pr-fa.audio.tidal.com/x.flac?token=t1~x".into(),
            },
        };
        let debug = format!("{bts:?}");
        assert!(!debug.contains("t1~x"), "{debug}");
        assert!(!debug.contains("sp-pr-fa"), "{debug}");
        assert!(debug.contains("<stream url>"), "{debug}");
        assert!(debug.contains("Lossless"), "{debug}");

        let dash = PlaybackManifest {
            source: ManifestSource::Dash(
                r#"<MPD><Representation codecs="flac" media="https://x/$Number$?token=a"/></MPD>"#
                    .into(),
            ),
            ..bts
        };
        let debug = format!("{dash:?}");
        assert!(!debug.contains("token=a"), "{debug}");
        assert!(debug.contains("<mpd xml>"), "{debug}");
    }
}
