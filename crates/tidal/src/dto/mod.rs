//! Os DTOs do JSON do TIDAL e a conversão para os tipos do `model`,
//! num só lugar por domínio (conta, catálogo, …).

pub(crate) mod account;
pub(crate) mod activity;
pub(crate) mod catalog;
pub(crate) mod collection;
pub(crate) mod feed;
pub(crate) mod lyrics;
pub(crate) mod pages;
pub(crate) mod playback;
pub(crate) mod playlist_edit;
pub(crate) mod search;
pub(crate) mod upload;

/// Texto presente e não vazio (aparado): ausente, `null` e em branco
/// valem ausente, para nada vazio vazar para o `model`.
pub(crate) fn text(value: &Option<String>) -> Option<&str> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
}
