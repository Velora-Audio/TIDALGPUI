//! Abre links no navegador do desktop.
//!
//! O abridor do sistema executa o que o endereço nomeia: uma página de
//! configurações (`ms-settings:`), um programa num compartilhamento de rede
//! (`\\host\share`) ou um arquivo local abririam tão fácil quanto uma página.
//! Links que vêm do TIDAL ou de um plugin só passam por aqui, e só páginas
//! `http`/`https` com host chegam ao sistema.

/// O endereço de página web a abrir (`http:`/`https:` com host, normalizado,
/// aspas e espaços percent-encoded), ou `None`.
fn web_address(address: &str) -> Option<String> {
    let url = url::Url::parse(address.trim()).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some_and(|host| !host.is_empty()))
    .then(|| url.into())
}

/// Abre `url` no navegador do desktop, se for uma página `http`/`https`.
///
/// O erro nunca repete o endereço: ele pode carregar um código de login.
/// No Windows o crate `open` usa `ShellExecuteW`, que não expande `%…%`.
pub fn open_web(url: &str) -> Result<(), String> {
    let address =
        web_address(url).ok_or_else(|| "só páginas http ou https podem ser abertas".to_owned())?;
    open::that(address).map_err(|error| format!("o sistema não abriu o link: {}", error.kind()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Só páginas web chegam ao abridor; o resto é recusado antes dele.
    #[test]
    fn opener_allowlists_hosts() {
        // #given / #when / #then: formas aceitas, já normalizadas
        assert_eq!(
            web_address(" https://tidal.com/browse/track/1 ").as_deref(),
            Some("https://tidal.com/browse/track/1")
        );
        assert_eq!(
            web_address("http://example.com").as_deref(),
            Some("http://example.com/")
        );
        // Aspas e espaços não chegam inteiros à linha de comando do navegador.
        assert_eq!(
            web_address("https://e.com/a\" --x b").as_deref(),
            Some("https://e.com/a%22%20--x%20b")
        );

        for address in [
            "",
            "ms-settings:privacy",
            "file:///etc/passwd",
            r"\\host\share\run.exe",
            "javascript:alert(1)",
            "tidal://track/1",
            "mailto:a@b.c",
            "/usr/bin/xterm",
            "https://",
        ] {
            assert_eq!(web_address(address), None, "{address}");
            let error = open_web(address).expect_err("recusado antes do sistema");
            assert!(!error.contains(address) || address.is_empty());
        }
    }
}
