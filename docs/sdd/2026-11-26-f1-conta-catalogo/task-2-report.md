> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# Task 2 — relatório: cofre de segredos em `desktop-platform`

Data: 2026-11-26. Branch: `main`, commit `e85ec23` (`feat(platform): cofre de segredos do sistema`), em cima de `fa83e12`. Árvore limpa após o commit.

## Implementado

- `crates/desktop-platform/src/secrets.rs` (novo):
  - `SecretError` (thiserror 2) com as 4 variantes e mensagens exatamente como o brief: `Unavailable(String)`, `Timeout`, `Verification`, `Other(String)`. Nenhuma carrega o valor do segredo.
  - `pub trait SecretStore: Send + Sync` com `load / save / delete` (`delete` de chave inexistente é `Ok`).
  - `MemoryStore` (`Default`, público, `Debug` manual que não mostra valores) para testes de outros crates.
  - `KeyringStore` (crate `keyring` 3.6.3): `KeyringStore::new(service)`; cada chave vira entrada `service`/`key`. Uma única `std::thread` dedicada (`desktop-platform-keyring`) recebe pedidos por canal `mpsc`, cada pedido traz seu canal de resposta, e o chamador espera com `recv_timeout(30 s)` → `SecretError::Timeout` (falha no envio ou desconexão → `Unavailable`). `#[derive(Clone)]` — o clone compartilha a mesma thread; `Send + Sync` provado por asserção de tipo em teste. `save` relê com `get_password` e compara → `Verification` se diferir. `delete` mapeia `keyring::Error::NoEntry` para `Ok`. `load` mapeia `NoEntry` para `Ok(None)`.
  - `map_keyring_error`: `NoStorageAccess` → `Unavailable`, `BadEncoding` (que carrega os bytes lidos — podem ser o segredo) é descartado e vira mensagem fixa, demais variantes vão para `Other` sem o valor.
- `crates/desktop-platform/src/lib.rs`: `pub mod secrets;`
- `crates/desktop-platform/Cargo.toml`: `keyring` + `thiserror` do workspace; features por alvo — Linux `sync-secret-service` + `crypto-rust`, macOS `apple-native`, Windows `windows-native` (nomes conferidos em docs.rs/keyring 3.6.3).
- `Cargo.toml` (workspace): `keyring = "3"` e `thiserror = "2"` com comentários.
- `flake.nix`: `dbus` (libdbus) em `dynamic-libraries` — o backend `sync-secret-service` do keyring 3 usa `dbus-secret-service`, que linka libdbus via pkg-config em build e em runtime.
- `Cargo.lock` atualizado (commitado junto).

## Evidência TDD

Step 1: API + testes escritos com corpos `unimplemented!()`. Step 2, antes de implementar:

```
running 9 tests
test secrets::tests::keyring_store_is_send_sync_and_cloneable ... FAILED (panicked: not implemented)
test secrets::tests::memory_store_roundtrip ... FAILED (panicked: not implemented)
test secrets::tests::secret_error_display_has_no_value ... FAILED (panicked: not implemented)
test result: FAILED. 5 passed; 3 failed; 1 ignored
```

Step 3–4, após implementar (`nix develop -c cargo test -p desktop-platform`):

```
running 9 tests
test secrets::tests::keyring_store_roundtrip_live ... ignored
test secrets::tests::keyring_store_is_send_sync_and_cloneable ... ok
test secrets::tests::memory_store_roundtrip ... ok
test secrets::tests::secret_error_display_has_no_value ... ok
test paths/fs ... ok (5 testes antigos)
test result: ok. 8 passed; 0 failed; 1 ignored
```

## Teste ao vivo (KDE/KWallet, org.freedesktop.secrets no session bus)

`nix develop -c cargo test -p desktop-platform -- --ignored keyring_store_roundtrip_live` (executado 2 vezes, inclusive após o `cargo fmt`):

```
running 1 test
test secrets::tests::keyring_store_roundtrip_live ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 8 filtered out; finished in 0.07s
```

O teste usa service `"tidalgpui-test"`, chave e valor aleatórios (pid + nanos + contador), faz save → load confere → delete → load `None` → delete de novo `Ok`, e sempre apaga a chave no fim. Rodou contra o Secret Service real (KWallet) via D-Bus da sessão — save com releitura de verificação passou, ou seja, a escrita no KWallet realmente persistiu e foi lida de volta.

## Verificações

- `nix develop -c cargo clippy -p desktop-platform --all-targets -- -D warnings` → limpo.
- `nix develop -c scripts/check.sh` → **exit 0** (fmt --check, clippy `--workspace --all-targets -D warnings`, `cargo test --workspace`: desktop-platform 8 passed / 1 ignored, demais crates ok).
- `cargo fmt --all` aplicado antes do check (reformatou 3 pontos em `secrets.rs`).

## Arquivos

- Criado: `crates/desktop-platform/src/secrets.rs`
- Modificados: `crates/desktop-platform/src/lib.rs`, `crates/desktop-platform/Cargo.toml`, `Cargo.toml`, `Cargo.lock`, `flake.nix`
- Commit único atômico: `e85ec23 feat(platform): cofre de segredos do sistema` (6 arquivos, +595/−18)

## Auto-revisão

- Interfaces conferidas contra o brief linha a linha (nomes, mensagens `#[error(...)]`, assinatura do trait, `new(service) -> KeyringStore`, thread única + canal + reply channel + 30 s, `save` com releitura, `delete` idempotente, `MemoryStore` público com `Default`).
- Segredo nunca em erro/log/Debug: `SecretError` não tem o valor; `BadEncoding(Vec<u8>)` do keyring é descartado em `map_keyring_error`; `Debug` de `MemoryStore`/`KeyringStore` é não-exaustivo (sem campos); teste `secret_error_display_has_no_value` cobre Display+Debug das 4 variantes contra um valor salvo de verdade.
- `KeyringStore` é `Send + Sync + Clone` (asserção de tipo em teste de compilação) e barato de clonar (só `Sender`).
- Falha ao subir a thread → canal sem receptor → operações retornam `Unavailable` em vez de pânico.
- Features do keyring isoladas por `cfg(target_os)` para não puxar libdbus no macOS/Windows.

## Preocupações / notas

- `PlatformFailure`/`NoStorageAccess` propagam o `Display` do erro interno (D-Bus/plataforma): pode conter nomes de serviço/chave, nunca o valor do segredo — aceitável segundo o brief.
- `Invalid(attr, reason)` do keyring repassa `reason` da plataforma; são atributos (service/user), não a senha.
- `MemoryStore` usa `lock().unwrap()` — pânico se o mutex envenenar; aceitável para store de teste.
- O backend Linux cria um `Entry` (conexão D-Bus) por operação, dentro da thread dedicada; custo baixo para o uso esperado (poucas operações por execução do app).
- KWallet atendeu sem prompt nesta sessão (wallet já desbloqueada); numa sessão bloqueada a primeira operação pode demorar até o timeout de 30 s → `Timeout`/`Unavailable`, que é o comportamento previsto.
