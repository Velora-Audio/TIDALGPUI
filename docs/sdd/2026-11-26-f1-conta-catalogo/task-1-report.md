> RECUPERADO do opencode.db em 2026-11-27 (workspace apagado no fechamento da fase); conteúdo integral da gravação original.

# Task 1 — Diretórios e gravação atômica em `desktop-platform`

**Data:** 2026-11-26 · **Status:** DONE · **Base:** main @ a6d5e72

## Implementado

Tudo em `crates/desktop-platform` (genérico, sem TIDAL, sem GPUI), conforme o brief:

- `paths.rs`
  - `pub struct AppDirs { pub config: PathBuf, pub state: PathBuf, pub cache: PathBuf }` (`Debug, Clone, PartialEq, Eq`).
  - `AppDirs::for_app(qualifier, organization, application) -> Option<AppDirs>` via `directories::ProjectDirs::from`: `config = config_dir()`, `cache = cache_dir()`, `state = state_dir()` quando `Some` (Linux/XDG), senão `data_local_dir()`. Verificado no código-fonte do crate 6.0.0: `state_dir()` existe em todas as plataformas e retorna `Option` (`None` fora do Linux), então o fallback dispensa `#[cfg]`.
  - `AppDirs::under(root: &Path)` → `root/config`, `root/state`, `root/cache`.
- `fs.rs`
  - `pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()>`: `create_dir_all` do pai, temporário **no mesmo diretório** criado com `create_new` (loop sufixado em caso de colisão), `set_permissions` (se pedido), `write_all`, `sync_all`, `rename` sobre o destino; no Unix, `sync_all` do diretório pai; em erro, remove o temporário.
  - `pub fn write_private(...)`: mesmo caminho com modo `0o600` aplicado **antes** do rename (só Unix).
  - Casos de borda tratados: caminho sem pai (`"f.json"` → usa `.`), caminho sem nome de arquivo (`InvalidInput`).
- `lib.rs`: `pub mod fs; pub mod paths;`
- `Cargo.toml` (raiz): `[workspace.dependencies]` ganhou `directories = "6"` (commit 1) e `tempfile = "3"` (commit 2), cada um com comentário de uma linha; usados com `workspace = true` (`directories` em `[dependencies]`, `tempfile` em `[dev-dependencies]` do crate). `Cargo.lock` atualizado em cada commit.

## Evidência TDD

### Commit 1 — `feat(platform): diretórios do app` (cb12874)

**RED** — `paths.rs` com o teste `under_builds_three_dirs` (verbatim do brief) e `AppDirs::under`/`for_app` como `todo!()`:

```
$ nix develop -c cargo test -p desktop-platform
test paths::tests::under_builds_three_dirs ... FAILED
thread 'paths::tests::under_builds_three_dirs' panicked at src/paths.rs:28:9: not yet implemented
test result: FAILED. 0 passed; 1 failed
```

**GREEN** — implementação real:

```
$ nix develop -c cargo test -p desktop-platform
test paths::tests::under_builds_three_dirs ... ok
test result: ok. 1 passed; 0 failed
$ nix develop -c cargo clippy -p desktop-platform --all-targets -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.27s
```

### Commit 2 — `feat(platform): gravação atômica e privada` (e9a7c22)

**RED** — `fs.rs` com os 4 testes (nomes verbatim) e as funções como `todo!()`:

```
$ nix develop -c cargo test -p desktop-platform
test fs::tests::write_atomic_leaves_no_temp_files ... FAILED
test fs::tests::write_atomic_creates_parent_and_writes ... FAILED
test fs::tests::write_atomic_replaces_existing ... FAILED
test fs::tests::write_private_is_owner_only ... FAILED
(cada um: "not yet implemented")
test result: FAILED. 1 passed; 4 failed
```

**GREEN** — implementação real:

```
$ nix develop -c cargo test -p desktop-platform
test paths::tests::under_builds_three_dirs ... ok
test fs::tests::write_atomic_leaves_no_temp_files ... ok
test fs::tests::write_private_is_owner_only ... ok
test fs::tests::write_atomic_creates_parent_and_writes ... ok
test fs::tests::write_atomic_replaces_existing ... ok
test result: ok. 5 passed; 0 failed
$ nix develop -c cargo clippy -p desktop-platform --all-targets -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 1.08s
```

## check.sh (antes do último commit)

```
$ nix develop -c scripts/check.sh   # fmt --check + clippy --workspace --all-targets -D warnings + test --workspace
exit 0 (sem erros; doc-tests de todos os crates ok)
```

## Arquivos

- Criados: `crates/desktop-platform/src/paths.rs`, `crates/desktop-platform/src/fs.rs`
- Modificados: `crates/desktop-platform/src/lib.rs`, `crates/desktop-platform/Cargo.toml`, `Cargo.toml`, `Cargo.lock`

## Commits

- `cb12874` — `feat(platform): diretórios do app` (paths + dep `directories`; compila e passa sozinho)
- `e9a7c22` — `feat(platform): gravação atômica e privada` (fs + dev-dep `tempfile`)

## Auto-revisão

- Interfaces e nomes de testes conferem com o brief, verbatim; `AppDirs` deriva `Debug, Clone, PartialEq, Eq` (útil para testes de outros crates).
- Temporário no **mesmo diretório** do destino → rename atômico no mesmo filesystem; exclusividade garantida por `create_new` (sem corrida entre gravadores); cleanup do temporário em erro; `write_atomic_leaves_no_temp_files` cobre isso.
- `write_private` aplica `0o600` imediatamente após criar o temporário, antes de escrever conteúdo e antes do rename.
- Direção respeitada: `desktop-platform` não menciona TIDAL, não depende de GPUI nem de `tidalgpui-*`.
- Cada commit compila e passa testes isoladamente (verificado na ordem: paths GREEN → commit 1 → fs RED/GREEN → check.sh → commit 2).

## Preocupações

1. `for_app` não tem teste unitário (o brief não pede; depende de dirs reais do SO). O uso da API foi validado pelo compilador contra o código do `directories` 6.0.0 e será exercitado indiretamente pela T2/T11 (sessão/cofre).
2. O temporário segue o padrão `.<nome>.tmp` (escondido); um observador que filtre apenas `*.json` ainda o veria como `.f.json.tmp` — aceitável, pois o teste de diretório limpo é sobre o mesmo diretório e o rename acontece no mesmo processo.
3. No Windows `fs::rename` substitui o destino (MoveFileEx/REPLACE_EXISTING), mas o `sync_all` do diretório e o modo 0o600 são exclusivos do Unix, como o brief define.
