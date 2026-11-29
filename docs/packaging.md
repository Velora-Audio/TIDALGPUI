# Packaging

## Linux (flake outputs)

    nix build .#appimage      # result/TidalGPUI-x86_64.AppImage
    nix build .#tarball       # result/tidalgpui-linux-<system>.tar.gz
    nix build .#linux-bundle  # the AppDir both are made from
    scripts/check-linux-bundle.sh result/tidalgpui [path/to.AppImage]   # layout smoke

The bundle is relocatable: the unwrapped binary gets the host's ELF
interpreter and `RUNPATH=$ORIGIN/../lib`; `lib/` holds `dynamic-libraries`
from `flake.nix` plus their dependencies, except glibc (taken from the host,
so the host's glibc must be at least as new as nixpkgs'). The Vulkan driver
(ICD) comes from the host. `AppRun` adds `lib/` to `LD_LIBRARY_PATH` for
libraries loaded with `dlopen`. The `.desktop` and icon live in
`packaging/linux/`; the app re-registers `tidal://` on start
(`crates/desktop-platform/src/scheme.rs`, which prefers `$APPIMAGE`).
`packages.appimage` is x86_64-only (pinned runtime).

The update check (`crates/app/src/updates.rs`, `RELEASES_URL`) points at a
GitHub releases endpoint that has no releases yet; publishing these artifacts
there is the wiring point.

## macOS / Windows (author's checklist, not automated)

- macOS: `cargo build --release` on macOS, build `TidalGPUI.app`
  (Info.plist with `CFBundleURLTypes` for `tidal`, `.icns` from the SVG),
  sign + notarize, `hdiutil create` the DMG.
- Windows: `cargo build --release` on MSVC, WiX/cargo-wix MSI with the
  `tidal` URL protocol registry keys and an `.ico` from the SVG; sign.
