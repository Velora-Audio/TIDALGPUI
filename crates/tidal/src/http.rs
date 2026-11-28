//! Cliente HTTP do app: proxy configurável (HTTP ou SOCKS5 com resolução
//! de nome dentro do proxy), timeout de 30 s, gzip e HTTP/2. Um proxy
//! inválido é erro: nunca uma conexão direta por engano.

use std::time::Duration;

use crate::error::ApiError;

/// Política de proxy: nenhuma, a do sistema, ou um endereço manual.
///
/// O `Debug` manual esconde a senha: `"<set>"`/`"<unset>"`.
#[derive(Clone, PartialEq, Eq)]
pub enum ProxyConfig {
    /// Sem proxy, nem o do sistema.
    Off,
    /// O proxy do ambiente (variáveis `http_proxy` e afins).
    System,
    /// Proxy HTTP manual.
    Http {
        host: String,
        port: u16,
        username: Option<String>,
        password: Option<String>,
    },
    /// Proxy SOCKS5 manual; o nome do host é resolvido DENTRO do proxy
    /// (`socks5h`), sem vazar DNS nem cair em conexão direta.
    Socks {
        host: String,
        port: u16,
        username: Option<String>,
        password: Option<String>,
    },
}

impl std::fmt::Debug for ProxyConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        /// A senha nunca aparece: só se está configurada.
        fn secret(value: &Option<String>) -> &'static str {
            if value.as_deref().is_some_and(|text| !text.trim().is_empty()) {
                "<set>"
            } else {
                "<unset>"
            }
        }
        match self {
            Self::Off => f.write_str("Off"),
            Self::System => f.write_str("System"),
            Self::Http {
                host,
                port,
                username,
                password,
            } => f
                .debug_struct("ProxyConfig::Http")
                .field("host", host)
                .field("port", port)
                .field("username", username)
                .field("password", &secret(password))
                .finish(),
            Self::Socks {
                host,
                port,
                username,
                password,
            } => f
                .debug_struct("ProxyConfig::Socks")
                .field("host", host)
                .field("port", port)
                .field("username", username)
                .field("password", &secret(password))
                .finish(),
        }
    }
}

/// Como montar o cliente HTTP da sessão.
#[derive(Clone, Debug)]
pub struct HttpConfig {
    pub proxy: ProxyConfig,
    pub user_agent: String,
}

/// O cliente de todas as chamadas ao TIDAL: 30 s de timeout, gzip, HTTP/2,
/// rustls e o proxy das configurações. Um proxy inválido devolve erro — o
/// app nunca sai por uma conexão direta que ninguém pediu.
pub fn build_client(cfg: &HttpConfig) -> Result<reqwest::Client, ApiError> {
    let builder = reqwest::Client::builder()
        .user_agent(&cfg.user_agent)
        .timeout(Duration::from_secs(30));
    let builder = match &cfg.proxy {
        ProxyConfig::Off => builder.no_proxy(),
        ProxyConfig::System => builder,
        ProxyConfig::Http {
            host,
            port,
            username,
            password,
        } => builder.proxy(reqwest_proxy("http", host, *port, username, password)?),
        ProxyConfig::Socks {
            host,
            port,
            username,
            password,
        } => builder.proxy(reqwest_proxy("socks5h", host, *port, username, password)?),
    };
    builder
        .build()
        .map_err(|error| ApiError::Network(error.without_url().to_string()))
}

/// O cliente dos downloads de faixa: o mesmo proxy e User-Agent do
/// `build_client`, com gzip e HTTP/2 — mas SEM timeout total. Uma faixa
/// hi-res passa fácil de 30 s de download; o teto é a ociosidade de cada
/// busca (`download_range`), nunca o tempo total. Só o connect tem prazo
/// (10 s): sem rota, falha rápido.
pub fn build_download_client(cfg: &HttpConfig) -> Result<reqwest::Client, ApiError> {
    let builder = reqwest::Client::builder()
        .user_agent(&cfg.user_agent)
        .connect_timeout(Duration::from_secs(10));
    let builder = match &cfg.proxy {
        ProxyConfig::Off => builder.no_proxy(),
        ProxyConfig::System => builder,
        ProxyConfig::Http {
            host,
            port,
            username,
            password,
        } => builder.proxy(reqwest_proxy("http", host, *port, username, password)?),
        ProxyConfig::Socks {
            host,
            port,
            username,
            password,
        } => builder.proxy(reqwest_proxy("socks5h", host, *port, username, password)?),
    };
    builder
        .build()
        .map_err(|error| ApiError::Network(error.without_url().to_string()))
}

/// O `reqwest::Proxy` de um endereço manual, com as credenciais aplicadas
/// à parte: um erro de montagem nunca ecoa a senha.
fn reqwest_proxy(
    scheme: &str,
    host: &str,
    port: u16,
    username: &Option<String>,
    password: &Option<String>,
) -> Result<reqwest::Proxy, ApiError> {
    let host = host.trim();
    if host.is_empty() {
        return Err(ApiError::Network(
            "o proxy das configurações não tem endereço".to_string(),
        ));
    }
    // Endereço IPv6 vem entre colchetes, como em URLs.
    let host = if host.contains(':') {
        format!("[{host}]")
    } else {
        host.to_string()
    };
    let mut proxy = reqwest::Proxy::all(format!("{scheme}://{host}:{port}"))
        .map_err(|error| ApiError::Network(error.without_url().to_string()))?;
    if username
        .as_deref()
        .is_some_and(|user| !user.trim().is_empty())
        || password
            .as_deref()
            .is_some_and(|pass| !pass.trim().is_empty())
    {
        proxy = proxy.basic_auth(
            username.as_deref().unwrap_or_default(),
            password.as_deref().unwrap_or_default(),
        );
    }
    Ok(proxy)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manual(host: &str) -> ProxyConfig {
        ProxyConfig::Socks {
            host: host.into(),
            port: 1080,
            username: Some("alicia".into()),
            password: Some("segredo-do-proxy".into()),
        }
    }

    #[test]
    fn invalid_socks_proxy_is_an_error() {
        for host in ["", "   "] {
            let cfg = HttpConfig {
                proxy: manual(host),
                user_agent: "TidalGPUI-test/0.1".into(),
            };
            let error = build_client(&cfg).expect_err("proxy sem endereço é erro");
            assert!(
                matches!(error, ApiError::Network(_)),
                "esperava Network: {error:?}"
            );
        }
    }

    #[test]
    fn invalid_http_proxy_is_an_error_too() {
        let cfg = HttpConfig {
            proxy: ProxyConfig::Http {
                host: String::new(),
                port: 3128,
                username: None,
                password: None,
            },
            user_agent: "TidalGPUI-test/0.1".into(),
        };
        assert!(build_client(&cfg).is_err());
    }

    #[test]
    fn off_system_http_and_socks_each_build_a_client() {
        let configs = [
            HttpConfig {
                proxy: ProxyConfig::Off,
                user_agent: "TidalGPUI-test/0.1".into(),
            },
            HttpConfig {
                proxy: ProxyConfig::System,
                user_agent: "TidalGPUI-test/0.1".into(),
            },
            HttpConfig {
                proxy: ProxyConfig::Http {
                    host: "127.0.0.1".into(),
                    port: 3128,
                    username: None,
                    password: None,
                },
                user_agent: "TidalGPUI-test/0.1".into(),
            },
            HttpConfig {
                proxy: manual("127.0.0.1"),
                user_agent: "TidalGPUI-test/0.1".into(),
            },
        ];
        for cfg in &configs {
            build_client(cfg).expect("cliente");
        }
    }

    #[test]
    fn proxy_debug_hides_the_password() {
        let socks = manual("127.0.0.1");
        let debug = format!("{socks:?}");
        assert!(!debug.contains("segredo-do-proxy"), "{debug}");
        assert!(debug.contains("<set>"), "{debug}");
        assert!(debug.contains("1080"), "{debug}");

        let http = ProxyConfig::Http {
            host: "proxy.exemplo".into(),
            port: 3128,
            username: None,
            password: None,
        };
        let debug = format!("{http:?}");
        assert!(debug.contains("<unset>"), "{debug}");

        let empty_password = ProxyConfig::Socks {
            host: "h".into(),
            port: 1080,
            username: Some("u".into()),
            password: Some("   ".into()),
        };
        let debug = format!("{empty_password:?}");
        assert!(debug.contains("<unset>"), "{debug}");
    }
}
