# F8/T6 — empacotamento Linux: relatório

Status: DONE — commit `226c2f9` `build(nix): AppImage e tarball` (sobre 4f9dc3f).

## O que entrou
- `flake.nix`: `packages.linux-bundle` (AppDir relocável: binário sem wrapper,
  interpretador do host, RUNPATH `$ORIGIN/../lib`, libs de `dynamic-libraries`
  + dependências exceto glibc, AppRun, install.sh, README, .desktop, ícone),
  `packages.tarball`, `packages.appimage` (type2-runtime 20251108 fixado por hash + squashfs zstd; só x86_64).
- `packaging/linux/`: `tidalgpui.desktop` (Exec=tidalgpui %u, Icon, MimeType tidal),
  `tidalgpui.svg` (ícone original — não havia ícone de app), `AppRun`, `install.sh` (~/.local ou PREFIX), `README.md`.
- `scripts/check-linux-bundle.sh` (smoke de layout), `docs/packaging.md` (inclui roteiro DMG/MSI e o ponto de ligação do `RELEASES_URL`), THIRD-PARTY.md (ícone, runtime, libs).
- Registro de esquema em runtime reaproveitado (scheme.rs já prefere `$APPIMAGE`); nenhuma lógica duplicada.

## Testes
- Vermelho: smoke contra dir vazio → `FAIL: missing AppRun`.
- Verde: `check-linux-bundle.sh` no bundle + AppImage e no tarball extraído → `linux bundle layout ok`
  (ELF, interpretador fora do /nix/store, RUNPATH, libs presentes, sem glibc, linhas do .desktop,
  install.sh num prefixo isolado com Exec absoluto, `ldd` sem "not found", AppImage extraído idêntico).
- `AppRun` rodou (5 s, timeout) e abriu sem erro de libs. `--appimage-mount` funcionou: FUSE disponível
  neste host; o AppImage em GUI completa não foi lançado (evitar reescrever o .desktop do usuário de novo).
  Host é NixOS (nix-ld em /lib64) — não testado numa distro não-Nix.

## Concerns
- Efeito colateral: o smoke do AppRun reescreveu `~/.local/share/applications/tidalgpui.desktop`
  para o caminho do bundle no /nix/store; volta ao normal na próxima abertura do build habitual.
- `session::tests::restore_with_valid_grant_signs_in` é flaky no checkPhase do nix (falhou 1×, passou 2×;
  persistência do grant corre contra o `condition` de SignedIn). Não corrigido aqui.
- glibc do host precisa ser >= a do nixpkgs 26.05 (sem glibc embutida) — limita distros antigas.
- Tarball instalado: `.desktop` de runtime aponta para `lib/tidalgpui/bin/tidalgpui` (não o AppRun); funciona via RUNPATH.
- `RELEASES_URL` ainda aponta para releases inexistentes (já registrado; documentado em docs/packaging.md).
