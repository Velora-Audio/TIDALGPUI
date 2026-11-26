//! Cofre de segredos do sistema operacional (keyring), com alternativa em
//! memória para testes.
//!
//! Regra de ouro: o valor do segredo nunca aparece em erro, log, `Debug` ou
//! `Display`.

use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

/// Tempo máximo de espera por uma operação no cofre do sistema.
const OP_TIMEOUT: Duration = Duration::from_secs(30);

/// Erro de acesso ao cofre de segredos.
///
/// Nenhuma variante carrega o valor do segredo.
#[derive(Debug, thiserror::Error)]
pub enum SecretError {
    /// O cofre do sistema não está acessível (bloqueado ou fora do ar).
    #[error("cofre do sistema indisponível: {0}")]
    Unavailable(String),
    /// O cofre não respondeu dentro do prazo.
    #[error("o cofre do sistema não respondeu a tempo")]
    Timeout,
    /// A releitura após gravar não confere com o valor gravado.
    #[error("a gravação no cofre não confere")]
    Verification,
    /// Outro erro do cofre (a mensagem nunca traz o valor do segredo).
    #[error("erro do cofre: {0}")]
    Other(String),
}

/// Armazenamento de segredos por chave.
pub trait SecretStore: Send + Sync {
    /// Lê o valor de `key`; `Ok(None)` se a chave não existe.
    fn load(&self, key: &str) -> Result<Option<String>, SecretError>;
    /// Grava `value` em `key`, sobrescrevendo.
    fn save(&self, key: &str, value: &str) -> Result<(), SecretError>;
    /// Apaga `key`; apagar chave inexistente é `Ok`.
    fn delete(&self, key: &str) -> Result<(), SecretError>;
}

/// Store em memória, público para testes de outros crates.
#[derive(Default)]
pub struct MemoryStore {
    map: Mutex<HashMap<String, String>>,
}

impl fmt::Debug for MemoryStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Nunca mostra os valores guardados.
        f.debug_struct("MemoryStore").finish_non_exhaustive()
    }
}

impl SecretStore for MemoryStore {
    fn load(&self, key: &str) -> Result<Option<String>, SecretError> {
        let map = self.map.lock().unwrap();
        Ok(map.get(key).cloned())
    }

    fn save(&self, key: &str, value: &str) -> Result<(), SecretError> {
        let mut map = self.map.lock().unwrap();
        map.insert(key.to_string(), value.to_string());
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<(), SecretError> {
        let mut map = self.map.lock().unwrap();
        map.remove(key);
        Ok(())
    }
}

/// Pedido enviado à thread dedicada do [`KeyringStore`].
enum Request {
    Load {
        key: String,
        reply: Sender<Result<Option<String>, SecretError>>,
    },
    Save {
        key: String,
        value: String,
        reply: Sender<Result<(), SecretError>>,
    },
    Delete {
        key: String,
        reply: Sender<Result<(), SecretError>>,
    },
}

/// Store no cofre do sistema operacional via crate `keyring` (Secret Service
/// no Linux, Keychain no macOS, Credential Manager no Windows).
///
/// Todas as operações rodam numa única thread dedicada, com timeout de 30 s
/// por operação. Barato de clonar: o clone compartilha a mesma thread.
#[derive(Clone)]
pub struct KeyringStore {
    tx: Sender<Request>,
}

impl fmt::Debug for KeyringStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KeyringStore").finish_non_exhaustive()
    }
}

impl KeyringStore {
    /// Cria um store para o serviço `service`: cada chave vira uma entrada
    /// `service`/`key` no cofre do SO.
    pub fn new(service: &str) -> KeyringStore {
        let (tx, rx) = mpsc::channel::<Request>();
        let service = service.to_string();
        let spawned = thread::Builder::new()
            .name("desktop-platform-keyring".to_string())
            .spawn(move || run(rx, service));
        let tx = match spawned {
            Ok(_) => tx,
            Err(_) => {
                // Sem a thread, devolve um canal sem receptor: toda operação
                // vira `Unavailable` em vez de pânico.
                let (dead_tx, dead_rx) = mpsc::channel::<Request>();
                drop(dead_rx);
                dead_tx
            }
        };
        KeyringStore { tx }
    }

    /// Envia um pedido à thread dedicada e espera a resposta com timeout.
    fn call<T>(
        &self,
        build: impl FnOnce(Sender<Result<T, SecretError>>) -> Request,
    ) -> Result<T, SecretError> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx.send(build(reply_tx)).map_err(|_| {
            SecretError::Unavailable("a thread do cofre não está no ar".to_string())
        })?;
        match reply_rx.recv_timeout(OP_TIMEOUT) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Timeout) => Err(SecretError::Timeout),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(SecretError::Unavailable(
                "a thread do cofre encerrou".to_string(),
            )),
        }
    }
}

impl SecretStore for KeyringStore {
    fn load(&self, key: &str) -> Result<Option<String>, SecretError> {
        self.call(|reply| Request::Load {
            key: key.to_string(),
            reply,
        })
    }

    fn save(&self, key: &str, value: &str) -> Result<(), SecretError> {
        self.call(|reply| Request::Save {
            key: key.to_string(),
            value: value.to_string(),
            reply,
        })
    }

    fn delete(&self, key: &str) -> Result<(), SecretError> {
        self.call(|reply| Request::Delete {
            key: key.to_string(),
            reply,
        })
    }
}

/// Laço da thread dedicada: executa um pedido de cada vez, na ordem.
fn run(rx: Receiver<Request>, service: String) {
    while let Ok(request) = rx.recv() {
        match request {
            Request::Load { key, reply } => {
                let _ = reply.send(op_load(&service, &key));
            }
            Request::Save { key, value, reply } => {
                let _ = reply.send(op_save(&service, &key, &value));
            }
            Request::Delete { key, reply } => {
                let _ = reply.send(op_delete(&service, &key));
            }
        }
    }
}

fn entry(service: &str, key: &str) -> Result<keyring::Entry, SecretError> {
    keyring::Entry::new(service, key).map_err(map_keyring_error)
}

fn op_load(service: &str, key: &str) -> Result<Option<String>, SecretError> {
    let entry = entry(service, key)?;
    match entry.get_password() {
        Ok(value) => Ok(Some(value)),
        Err(keyring::error::Error::NoEntry) => Ok(None),
        Err(err) => Err(map_keyring_error(err)),
    }
}

fn op_save(service: &str, key: &str, value: &str) -> Result<(), SecretError> {
    let entry = entry(service, key)?;
    entry.set_password(value).map_err(map_keyring_error)?;
    // Confere relendo: a gravação só vale se o cofre devolve o mesmo valor.
    match entry.get_password() {
        Ok(read) if read == value => Ok(()),
        Ok(_) | Err(keyring::error::Error::NoEntry) => Err(SecretError::Verification),
        Err(err) => Err(map_keyring_error(err)),
    }
}

fn op_delete(service: &str, key: &str) -> Result<(), SecretError> {
    let entry = entry(service, key)?;
    match entry.delete_credential() {
        Ok(()) | Err(keyring::error::Error::NoEntry) => Ok(()),
        Err(err) => Err(map_keyring_error(err)),
    }
}

/// Converte o erro do `keyring` sem nunca propagar o valor do segredo
/// (`BadEncoding` traz os bytes lidos, que podem ser o próprio segredo).
fn map_keyring_error(err: keyring::error::Error) -> SecretError {
    use keyring::error::Error;
    match err {
        Error::NoStorageAccess(inner) => SecretError::Unavailable(inner.to_string()),
        Error::BadEncoding(_) => {
            SecretError::Other("o valor guardado não é UTF-8 válido".to_string())
        }
        Error::PlatformFailure(inner) => SecretError::Other(inner.to_string()),
        Error::TooLong(attr, limit) => {
            SecretError::Other(format!("atributo '{attr}' passa de {limit} bytes"))
        }
        Error::Invalid(attr, reason) => {
            SecretError::Other(format!("atributo '{attr}' inválido: {reason}"))
        }
        Error::NoEntry => SecretError::Other("não existe entrada no cofre".to_string()),
        other => SecretError::Other(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn random_suffix() -> String {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        format!("{}-{nanos}-{n}", std::process::id())
    }

    #[test]
    fn memory_store_roundtrip() {
        let store = MemoryStore::default();
        let value = "valor-secreto-de-teste";
        store.save("chave", value).unwrap();
        assert_eq!(store.load("chave").unwrap().as_deref(), Some(value));
        store.delete("chave").unwrap();
        assert_eq!(store.load("chave").unwrap(), None);
        // Apagar chave que não existe é Ok.
        store.delete("chave").unwrap();
    }

    #[test]
    fn secret_error_display_has_no_value() {
        let store = MemoryStore::default();
        let value = format!("segredo-{}", random_suffix());
        store.save("chave-display", &value).unwrap();

        let errors = [
            SecretError::Unavailable("cofre bloqueado".to_string()),
            SecretError::Timeout,
            SecretError::Verification,
            SecretError::Other("x".to_string()),
        ];
        for err in &errors {
            assert!(
                !format!("{err}").contains(&value),
                "Display do erro vazou o valor do segredo"
            );
            assert!(
                !format!("{err:?}").contains(&value),
                "Debug do erro vazou o valor do segredo"
            );
        }
        store.delete("chave-display").unwrap();
    }

    #[test]
    fn keyring_store_is_send_sync_and_cloneable() {
        fn assert_send_sync_clone<T: Send + Sync + Clone>() {}
        assert_send_sync_clone::<KeyringStore>();
        let store = KeyringStore::new("tidalgpui-test");
        let _mesma_thread = store.clone();
    }

    /// Precisa do cofre real do SO (no KDE, o KWallet expõe
    /// org.freedesktop.secrets). Rode com:
    /// `cargo test -p desktop-platform -- --ignored keyring_store_roundtrip_live`
    #[test]
    #[ignore]
    fn keyring_store_roundtrip_live() {
        let store = KeyringStore::new("tidalgpui-test");
        // Chave aleatória para não colidir com execuções anteriores.
        let key = format!("roundtrip-{}", random_suffix());
        let value = format!("valor-{}", random_suffix());

        store.save(&key, &value).unwrap();
        assert_eq!(store.load(&key).unwrap().as_deref(), Some(value.as_str()));

        store.delete(&key).unwrap();
        assert_eq!(store.load(&key).unwrap(), None);
        // Apagar de novo é Ok; garante a limpeza no fim do teste.
        store.delete(&key).unwrap();
    }
}
