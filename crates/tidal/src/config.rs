//! Configuração do cliente OAuth e endpoints da API TIDAL.
//!
//! Os ids de cliente públicos embutidos (os mesmos que python-tidal,
//! TidalFast e Talune usam) ficam aqui em base64 duplo, como no
//! python-tidal, e só são decodificados em tempo de execução. Nunca são
//! impressos: o `Debug` de [`ClientConfig`] mostra `"<set>"`.

use base64::Engine;
use serde::{Deserialize, Serialize};

/// Ids de cliente vindos das configurações; `None`/vazio cai nos embutidos.
/// Sem `Debug` derivado: carrega o secret. O `Debug` manual mostra só
/// `"<set>"`/`"<unset>"`.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ClientIds {
    pub device_id: Option<String>,
    pub device_secret: Option<String>,
    pub pkce_id: Option<String>,
}

impl std::fmt::Debug for ClientIds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        fn shown(value: &Option<String>) -> &'static str {
            if value
                .as_deref()
                .map(str::trim)
                .is_some_and(|text| !text.is_empty())
            {
                "<set>"
            } else {
                "<unset>"
            }
        }
        f.debug_struct("ClientIds")
            .field("device_id", &shown(&self.device_id))
            .field("device_secret", &shown(&self.device_secret))
            .field("pkce_id", &shown(&self.pkce_id))
            .finish()
    }
}

/// Qual fluxo de login mintou um grant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Flow {
    #[default]
    Device,
    Pkce,
}

/// Identidade de cliente OAuth usada nos endpoints de token.
#[derive(Clone, PartialEq, Eq)]
pub struct ClientConfig {
    pub flow: Flow,
    pub client_id: String,
    pub client_secret: String,
}

/// Bases da API; os campos são públicos para os testes apontarem ao
/// servidor local.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoints {
    pub auth: String,
    pub v1: String,
    pub v2: String,
    pub openapi: String,
    /// O coletor de eventos (`ec.tidal.com`), fora dos hosts da API: é
    /// para onde vão os relatórios de reprodução.
    pub ec: String,
}

// Ids de cliente públicos dos clientes abertos do TIDAL, na forma em base64
// duplo do python-tidal. Nunca logar nem imprimir.
const BUILTIN_DEVICE_ID: [&str; 2] = ["WmxneVNuaGtiVzUw", "V2xkTE1HbDRWQT09"];
const BUILTIN_DEVICE_SECRET: [&str; 2] = [
    "TVU1dU9VRm1SRUZxZUhKblNrWktZa3RPVjB4bFFY",
    "bExSMVpIYlVsT2RWaFFVRXhJVmxoQmRuaEJaejA9",
];
const BUILTIN_PKCE_ID: [&str; 2] = ["TmtKRVUxSmtjRXM=", "NWFIRkZRbFJuVlE9PQ=="];

/// Decodifica um id embutido em base64 duplo.
fn builtin(parts: [&str; 2]) -> String {
    use base64::engine::general_purpose::STANDARD;
    let mut inner = Vec::new();
    for part in parts {
        inner.extend(STANDARD.decode(part).unwrap_or_default());
    }
    STANDARD
        .decode(inner)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_default()
}

/// Valor das configurações, sem espaços e ignorando vazio.
fn provided(value: &Option<String>) -> Option<&str> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

impl ClientConfig {
    /// Cliente do fluxo de device code: o das configurações, senão o embutido.
    pub fn device(ids: &ClientIds) -> Self {
        let (client_id, client_secret) = match provided(&ids.device_id) {
            Some(id) => (
                id.to_string(),
                provided(&ids.device_secret).unwrap_or_default().to_string(),
            ),
            None => (builtin(BUILTIN_DEVICE_ID), builtin(BUILTIN_DEVICE_SECRET)),
        };
        Self {
            flow: Flow::Device,
            client_id,
            client_secret,
        }
    }

    /// Cliente do fluxo PKCE: o das configurações, senão o embutido, sem
    /// secret (cliente público).
    pub fn pkce(ids: &ClientIds) -> Self {
        let client_id = provided(&ids.pkce_id)
            .map(str::to_string)
            .unwrap_or_else(|| builtin(BUILTIN_PKCE_ID));
        Self {
            flow: Flow::Pkce,
            client_id,
            client_secret: String::new(),
        }
    }
}

impl std::fmt::Debug for ClientConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClientConfig")
            .field("flow", &self.flow)
            .field("client_id", &"<set>")
            .field("client_secret", &"<set>")
            .finish()
    }
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            auth: "https://auth.tidal.com/v1/oauth2".to_string(),
            v1: "https://api.tidal.com/v1".to_string(),
            v2: "https://api.tidal.com/v2".to_string(),
            openapi: "https://openapi.tidal.com/v2".to_string(),
            ec: "https://ec.tidal.com".to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids() -> ClientIds {
        ClientIds {
            device_id: Some("  id-do-usuario  ".into()),
            device_secret: Some("segredo-do-usuario".into()),
            pkce_id: Some("pkce-do-usuario".into()),
        }
    }

    #[test]
    fn device_uses_the_configured_ids() {
        let cfg = ClientConfig::device(&ids());
        assert_eq!(cfg.flow, Flow::Device);
        assert_eq!(cfg.client_id, "id-do-usuario");
        assert_eq!(cfg.client_secret, "segredo-do-usuario");
    }

    #[test]
    fn pkce_uses_the_configured_id_without_secret() {
        let cfg = ClientConfig::pkce(&ids());
        assert_eq!(cfg.flow, Flow::Pkce);
        assert_eq!(cfg.client_id, "pkce-do-usuario");
        assert!(cfg.client_secret.is_empty());
    }

    #[test]
    fn empty_ids_fall_back_to_the_builtin_ones() {
        let device = ClientConfig::device(&ClientIds::default());
        assert!(!device.client_id.is_empty());
        assert!(!device.client_secret.is_empty());
        let pkce = ClientConfig::pkce(&ClientIds::default());
        assert!(!pkce.client_id.is_empty());
        assert!(pkce.client_secret.is_empty());
    }

    #[test]
    fn client_ids_debug_hides_values() {
        let ids = ids();
        let debug = format!("{ids:?}");
        assert!(!debug.contains("id-do-usuario"), "{debug}");
        assert!(!debug.contains("segredo-do-usuario"), "{debug}");
        assert!(!debug.contains("pkce-do-usuario"), "{debug}");
        assert!(debug.contains("<set>"), "{debug}");
        let empty = format!("{:?}", ClientIds::default());
        assert!(empty.contains("<unset>"), "{empty}");
        assert!(!empty.contains("<set>"), "{empty}");
    }

    #[test]
    fn client_config_debug_hides_ids() {
        let cfg = ClientConfig::device(&ids());
        let debug = format!("{cfg:?}");
        assert!(!debug.contains("id-do-usuario"), "{debug}");
        assert!(!debug.contains("segredo-do-usuario"), "{debug}");
        assert!(debug.contains("<set>"), "{debug}");

        let builtin = ClientConfig::device(&ClientIds::default());
        let debug = format!("{builtin:?}");
        assert!(!debug.contains(&builtin.client_id), "{debug}");
        assert!(!debug.contains(&builtin.client_secret), "{debug}");
    }

    #[test]
    fn endpoints_default_to_production() {
        let ep = Endpoints::default();
        assert_eq!(ep.auth, "https://auth.tidal.com/v1/oauth2");
        assert_eq!(ep.v1, "https://api.tidal.com/v1");
        assert_eq!(ep.v2, "https://api.tidal.com/v2");
        assert_eq!(ep.openapi, "https://openapi.tidal.com/v2");
        assert_eq!(ep.ec, "https://ec.tidal.com");
    }

    #[test]
    fn flow_serializes_lowercase() {
        assert_eq!(serde_json::to_string(&Flow::Pkce).unwrap(), "\"pkce\"");
        assert_eq!(
            serde_json::from_str::<Flow>("\"device\"").unwrap(),
            Flow::Device
        );
    }
}
