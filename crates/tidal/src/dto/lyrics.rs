//! Os atributos das letras do openapi (`openapi.tidal.com`
//! `tracks/{id}/relationships/lyrics?include=lyrics`) e a conversão para
//! o `model::Lyrics`.

use serde_json::Value;
use tidalgpui_model as model;

use super::text;

/// A provedora da letra ("MUSIXMATCH", …).
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct ProviderDto {
    pub name: Option<String>,
}

/// Os atributos do recurso `lyrics`: o LRC (`lrcText`), o texto corrido
/// (`text`), a direção de leitura e a provedora.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct LyricsDto {
    pub lrc_text: Option<String>,
    pub text: Option<String>,
    pub direction: Option<String>,
    pub provider: Option<ProviderDto>,
}

impl LyricsDto {
    /// O `model::Lyrics` dos atributos. Sincronizada quando o LRC rende
    /// linha com palavra (as linhas vazias que o TIDAL manda entre as
    /// estrofes somem — o `parse_lrc` as mantém, a conversão não). Recurso
    /// presente sem palavra nenhuma é o TIDAL dizendo que a gravação é
    /// instrumental (`instrumental: true`) — a UI mostra o estado vazio
    /// dela em vez de sumir com a aba.
    pub(crate) fn into_lyrics(self) -> model::Lyrics {
        let provider = self
            .provider
            .as_ref()
            .and_then(|provider| text(&provider.name).map(str::to_string));
        let rtl = self
            .direction
            .as_deref()
            .is_some_and(|direction| direction.trim().eq_ignore_ascii_case("RIGHT_TO_LEFT"));
        if let Some(timed) = text(&self.lrc_text) {
            let lines: Vec<model::LyricsLine> = crate::lyrics::parse_lrc(timed)
                .into_iter()
                .filter(|line| !line.text.is_empty())
                .collect();
            if !lines.is_empty() {
                return model::Lyrics {
                    lines,
                    synced: true,
                    instrumental: false,
                    provider,
                    rtl,
                };
            }
        }
        let lines: Vec<model::LyricsLine> = text(&self.text)
            .map(|plain| {
                plain
                    .lines()
                    .map(|line| model::LyricsLine {
                        at_ms: None,
                        text: line.trim_end().to_string(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let instrumental = !lines.iter().any(|line| !line.text.is_empty());
        model::Lyrics {
            lines,
            synced: false,
            instrumental,
            provider,
            rtl,
        }
    }
}

/// O recurso `lyrics` do documento JSON:API: o primeiro identificador de
/// `data` resolvido no `included`, como o TidalFast lê (`Document::
/// resources().into_iter().next()`; o `data` vem como lista, e como
/// recurso único quando o TIDAL manda uma relação to-one). Sem recurso
/// completo, `None`.
pub(crate) fn jsonapi_lyrics(document: &Value) -> Option<LyricsDto> {
    let included = document.get("included")?.as_array()?;
    let identifiers: Vec<&Value> = match document.get("data")? {
        Value::Array(entries) => entries.iter().collect(),
        single @ Value::Object(_) => vec![single],
        _ => return None,
    };
    let identifier = identifiers.first()?;
    let resource = included.iter().find(|resource| {
        resource.get("type") == identifier.get("type") && resource.get("id") == identifier.get("id")
    })?;
    let attributes = resource.get("attributes")?;
    serde_json::from_value(attributes.clone()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lyrics_resource_resolves_the_first_data_identifier() {
        let document = json!({
            "data": [{"id": "FVBtkVjT1s9vJJZ0", "type": "lyrics"}],
            "included": [
                {"id": "FVBtkVjT1s9vJJZ0", "type": "lyrics",
                 "attributes": {"lrcText": "[00:28.12]Like the legend of the phoenix"}},
                {"id": "outro", "type": "videos", "attributes": {"text": "não é letra"}}
            ]
        });
        let dto = jsonapi_lyrics(&document).expect("letra");
        assert_eq!(
            dto.lrc_text.as_deref(),
            Some("[00:28.12]Like the legend of the phoenix")
        );
    }

    #[test]
    fn lyrics_without_resource_is_none() {
        assert!(jsonapi_lyrics(&json!({"data": [], "included": []})).is_none());
        assert!(jsonapi_lyrics(&json!({})).is_none());
        // Atributo ilegível não vira letra vazia — sai sem letra.
        let broken = json!({"data": [{"id": "l", "type": "lyrics"}],
            "included": [{"id": "l", "type": "lyrics", "attributes": {"lrcText": 7}}]});
        assert!(jsonapi_lyrics(&broken).is_none());
    }

    #[test]
    fn lrc_wins_over_plain_and_empty_resource_is_instrumental() {
        let both = LyricsDto {
            lrc_text: Some("[00:01.00]Com tempo".into()),
            text: Some("Sem tempo".into()),
            direction: None,
            provider: None,
        };
        let lyrics = both.into_lyrics();
        assert!(lyrics.synced);
        assert_eq!(lyrics.lines.len(), 1);

        let empty = LyricsDto::default();
        let lyrics = empty.into_lyrics();
        assert!(lyrics.instrumental);
        assert!(lyrics.lines.is_empty());
        assert!(!lyrics.synced);
    }
}
