{
  description = "TidalGPUI: cliente TIDAL nativo em Rust + GPUI-KIT";

  inputs = {
    nixpkgs.url      = "github:NixOS/nixpkgs/nixos-26.05";
    rust-overlay.url = "github:oxalica/rust-overlay";
    flake-utils.url  = "github:numtide/flake-utils/v1.0.0";
  };

  outputs = { self, nixpkgs, rust-overlay, flake-utils, ... }:
    flake-utils.lib.eachDefaultSystem (system:
      let
        overlays = [ (import rust-overlay) ];
        pkgs = import nixpkgs {
          inherit system overlays;
        };
        rustToolchain = pkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml;
        build-dependencies = with pkgs; [
          pkg-config # For dynamically linked libraries
          clang
          makeWrapper # To provide LD_LIBRARY_PATH to the final binary
          rustToolchain
        ];
        dynamic-libraries = with pkgs; [
          wayland

          vulkan-loader
          vulkan-headers

          libxcb
          libxkbcommon

          libx11
          libxcursor
          libxi
          libxrandr

          fontconfig
          freetype
          alsa-lib

          dbus # libdbus: backend Secret Service do keyring no Linux
        ];
      in
      {
        packages.default = pkgs.rustPlatform.buildRustPackage (finalAttrs: {
          pname = "tidalgpui";
          version = "0.1.0";
          src = ./.;
          cargoLock = {
            lockFile = ./Cargo.lock;
          };
          nativeBuildInputs = build-dependencies;
          buildInputs = dynamic-libraries;
          postFixup = ''
            wrapProgram $out/bin/tidalgpui \
              --suffix LD_LIBRARY_PATH : ${pkgs.lib.makeLibraryPath dynamic-libraries}
          '';
        });
        devShells.default = with pkgs; mkShell {
          buildInputs = build-dependencies ++ dynamic-libraries;

          env = {
            RUST_BACKTRACE = "1";
            LD_LIBRARY_PATH = lib.makeLibraryPath dynamic-libraries;
          };
        };
      }
    );
}
