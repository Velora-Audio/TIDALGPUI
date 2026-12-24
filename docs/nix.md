# Nix: flake oficial do TIDALGPUI

Guia para quem **não** é o autor do repo: rodar e construir o TIDALGPUI com
Nix em NixOS, em outra distro Linux com Nix instalado, e em macOS com
nix-darwin. Não exige toolchain Rust na máquina — o flake fixa o nixpkgs
(`nixos-26.11`), o rust-overlay e a toolchain de
[`rust-toolchain.toml`](../rust-toolchain.toml).

> Escopo deste documento: só outputs que existem no
> [`flake.nix`](../flake.nix) lido. Em particular, **não há output `apps`**
> neste flake (ver "Rodar sem instalar" abaixo) — diferente de outros
> flakes GPUI, aqui o caminho suportado é `nix build` + `./result/bin/...`.

## Pré-requisitos

- Nix com flakes e o novo CLI. Se os comandos abaixo falharem com
  `error: experimental Nix feature 'flakes' is disabled`, habilite de forma
  permanente em `~/.config/nix/nix.conf` (single-user) ou
  `/etc/nix/nix.conf` (multi-user), ou passe a flag por comando:

  ```ini
  experimental-features = nix-command flakes
  ```

  ```console
  nix --extra-experimental-features 'nix-command flakes' build .#default
  ```

- Rede na primeira vez: o build baixa as dependências do Cargo (o flake usa
  [`Cargo.lock`](../Cargo.lock) via `cargoLock.lockFile`, `flake.nix:52-54`);
  a fonte é o checkout/flake local. Builds seguintes reusam o store.
- Linux: sessão gráfica Wayland ou X11. O pacote carrega as próprias libs
  (`wayland`, X11/XCB, `fontconfig`, `freetype`, `alsa-lib`, `dbus`,
  `vulkan-loader`/`vulkan-headers`, `openh264`, `libxkbcommon` — lista
  `dynamic-libraries` em [`flake.nix`](../flake.nix):24-45) via wrapper de
  `LD_LIBRARY_PATH` (`makeWrapper`, `flake.nix:21` e `:57-60`) — **não**
  precisa de `nix-ld` nem de libs do sistema para rodar o binário do flake.
  `nix-ld` só importa se você for rodar binários não-Nix fora do flake.

## Inputs e sistemas cobertos

Inputs do flake ([`flake.nix`](../flake.nix):4-8, travados em
[`flake.lock`](../flake.lock)):

| Input | Referência |
|---|---|
| `nixpkgs` | `github:NixOS/nixpkgs/nixos-26.11` |
| `rust-overlay` | `github:oxalica/rust-overlay` |
| `flake-utils` | `github:numtide/flake-utils/v1.0.0` |

A toolchain Rust vem de `rust-toolchain.toml` via
`pkgs.rust-bin.fromRustupToolchainFile` (`flake.nix:17`): canal `1.98.0`,
componentes `rustfmt` e `clippy`.

`flake.nix` usa `flake-utils.lib.eachDefaultSystem` (`flake.nix:11`), ou
seja exatamente quatro sistemas: `x86_64-linux`, `aarch64-linux`,
`x86_64-darwin`, `aarch64-darwin`. Fora deles **não há output**:
`i686-linux`, `armv7l-linux`, Windows nativo etc. Em cada sistema coberto
existem as mesmas entradas:

- `packages.default` — o pacote, `pname = "tidalgpui"`, `version = "0.1.0"`
  (`flake.nix:48-61`);
- `packages.linux-bundle`, `packages.tarball`, `packages.appimage`
  (ver "Pacotes Linux");
- `devShells.default` (`flake.nix:120-133`).

**Não existe** `packages.tidalgpui` nem nenhum `apps.*` — o nome exposto é
só `default`, e o binário dentro do pacote chama-se `tidalgpui`.

### Em quais branches o flake vive

O flake vive em `main`, `staging` e `develop` (verificado com
`git ls-tree origin/<branch> -- flake.nix` nas três), seguindo o fluxo
**develop > staging > main**: o trabalho entra em `develop`, é promovido a
`staging` e de lá a `main`. A subida oficial para nixpkgs 26.11
(commit `5db2de1`) entrou por esse fluxo — ao usar o flake a partir de uma
branch, prefira `main`/`staging` para o caminho testado, ou `develop` para
o estado mais recente.

## Rodar sem instalar

Este flake **não expõe `apps`**, portanto não documentamos `nix run` como
caminho suportado: sem `apps.default` (e sem `meta.mainProgram` no pacote),
`nix run .` não tem entrada para executar. O caminho equivalente é
construir e executar o resultado:

```console
nix build .#default   # = nix build (default é o pacote padrão)
./result/bin/tidalgpui
```

`nix build` constrói (se faltar no store) o binário `bin/tidalgpui`
embrulhado com `LD_LIBRARY_PATH` (`flake.nix:57-60`). Nada fica instalado no
perfil; fechar a janela encerra. Use-o para testar uma versão rapidamente.

## Construir o pacote

```console
nix build .#default
./result/bin/tidalgpui    # atalho para o resultado do build
```

Entrega `./result` (symlink para `/nix/store/...-tidalgpui-0.1.0/`).
`nix build .#default --dry-run` mostra o plano (derivações que faltam
baixar/construir) sem construir nada — útil para conferir o comando antes
de gastar CPU/rede.

Para instalar no perfil do usuário (persiste entre sessões, removível):

```console
nix profile install .#default
nix profile list                 # ver o item instalado
nix profile remove tidalgpui     # ou o índice mostrado pelo list
```

## Pacotes Linux

Além do pacote padrão, o flake expõe três artefatos Linux derivados dele
(detalhes em [`packaging.md`](packaging.md)):

| Comando | Output (`flake.nix`) | Entrega |
|---|---|---|
| `nix build .#linux-bundle` | `packages.linux-bundle` (:65-100) | AppDir relocável `tidalgpui/` (binário sem wrapper, `RUNPATH=$ORIGIN/../lib`, libs em `lib/`, glibc do host) |
| `nix build .#tarball` | `packages.tarball` (:101-105) | `result/tidalgpui-linux-<sistema>.tar.gz` a partir do bundle |
| `nix build .#appimage` | `packages.appimage` (:107-119) | `result/TidalGPUI-x86_64.AppImage` (runtime x86_64 fixado; x86_64-only, ver `packaging.md`) |

```console
nix build .#appimage      # result/TidalGPUI-x86_64.AppImage
nix build .#tarball       # result/tidalgpui-linux-<sistema>.tar.gz
scripts/check-linux-bundle.sh result/tidalgpui   # layout smoke do bundle
```

Como usar o AppImage/tarball depois de construídos (FUSE, instalação em
`~/.local`, handler `tidal://`): ver o README do pacote Linux em
[`packaging/linux/README.md`](../packaging/linux/README.md).

## Por ambiente

### NixOS

Nenhuma opção de módulo NixOS é necessária: o flake é autocontido. O
caminho suportado é o do usuário (`nix build` + `./result/bin/tidalgpui`
acima, ou `nix profile install .#default`). O repo não publica um módulo
NixOS; declarativamente, o pacote entra como valor do sistema a partir do
input do flake, por exemplo:

```nix
# na configuração que consome o TIDALGPUI como input `tidalgpui`
environment.systemPackages = [
  inputs.tidalgpui.packages.${pkgs.stdenv.hostPlatform.system}.default
];
```

### Outra distro Linux com Nix (single- ou multi-user)

Os mesmos comandos: `nix build .#default`, `./result/bin/tidalgpui`,
`nix profile install .#default`, e os artefatos `.#linux-bundle` /
`.#tarball` / `.#appimage` acima. Diferenças práticas:

- **Multi-user** (daemon `nix-daemon`): builds sandboxados funcionam como
  no NixOS; é a configuração recomendada.
- **Single-user**: builds rodam como seu usuário; alguns pacotes que
  exigem sandbox/user namespaces podem falhar — nesse caso,
  `--no-sandbox` no `nix build` é a saída de emergência, não o padrão.
- **Sem flakes por padrão** em instalações antigas: habilite
  `experimental-features = nix-command flakes` (ver Pré-requisitos) ou use
  `--extra-experimental-features 'nix-command flakes'` em cada comando.
- `nix-ld` não é pré-requisito do pacote (ele já traz o wrapper); veja a
  nota em Pré-requisitos.

### macOS com nix-darwin

```console
nix build .#default
./result/bin/tidalgpui
```

O flake avalia para `x86_64-darwin` e `aarch64-darwin` via
`eachDefaultSystem` (`flake.nix:11`); neste repo o build darwin **não foi
atestado por este documento** (sem `nix build` aqui). Atenção à diferença
para outros flakes GPUI: neste `flake.nix` a lista `dynamic-libraries`
(`flake.nix:24-45`) e o wrapper de `LD_LIBRARY_PATH` (`flake.nix:57-60`)
**não são condicionais por sistema** — valem como escritos para qualquer
sistema coberto. O `.app`/`.dmg` continua fora do flake (checklist em
[`packaging.md`](packaging.md)).

## Desenvolver a partir do flake

```console
nix develop          # devShell: toolchain Rust + pkg-config/clang + libs do build
cargo test --workspace
./scripts/check.sh   # fmt --check + clippy -D warnings + cargo test --workspace
```

O `devShells.default` (`flake.nix:120-133`) expõe as mesmas dependências
nativas do pacote (`build-dependencies ++ dynamic-libraries`:
`pkg-config`, `clang`, `makeWrapper`, toolchain) e o `mold` como linker
**só no Linux** (`lib.optionals stdenv.isLinux [ mold ]`, mais as flags
`CARGO_TARGET_*_RUSTFLAGS` condicionais a Linux). O shell também fixa
`RUST_BACKTRACE=1` e `LD_LIBRARY_PATH` com as libs do build
(`flake.nix:126-132`). Fora do `nix develop`, o build quebra por falta de
`pkg-config`/libs no host — sempre rode cargo dentro do shell. O gate
completo do repo é [`scripts/check.sh`](../scripts/check.sh).

## Verificar o flake

```console
nix flake metadata --no-write-lock-file   # inputs travados, sem tocar no lock
nix flake check                           # sistema local (avalia; pode construir checks)
nix flake show --all-systems              # lista packages/devShells por sistema
nix build .#default --dry-run             # plano do build local, sem executar
```

`nix flake show` deve listar exatamente `packages.default`,
`packages.linux-bundle`, `packages.tarball`, `packages.appimage` e
`devShells.default` por sistema — e **nenhum** `apps.*`. Se um comando
deste guia falhar com "attribute não existe", confira contra essa lista
antes de assumir regressão do flake.
