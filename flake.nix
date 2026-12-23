{
  description = "TidalGPUI: cliente TIDAL nativo em Rust + GPUI-KIT";

  inputs = {
    nixpkgs.url      = "github:NixOS/nixpkgs/nixos-26.11";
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

          openh264 # H.264 das capas animadas e vídeos (aberta por dlopen via libloading)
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
        # Pacote Linux relocável (AppDir): binário sem o wrapper do nix, com
        # RUNPATH `$ORIGIN/../lib`, interpretador do host e as bibliotecas de
        # `dynamic-libraries` (+ dependências) em `lib/`; a glibc vem do host.
        packages.linux-bundle = pkgs.runCommand "tidalgpui-linux-bundle" {
          nativeBuildInputs = [ pkgs.patchelf pkgs.glibc.bin ];
        } ''
          d=$out/tidalgpui
          mkdir -p $d/bin $d/lib $d/share/applications $d/share/icons/hicolor/scalable/apps
          cp ${self.packages.${system}.default}/bin/.tidalgpui-wrapped $d/bin/tidalgpui
          chmod u+w $d/bin/tidalgpui
          libpath=${pkgs.lib.makeLibraryPath dynamic-libraries}
          for dir in ''${libpath//:/ }; do
            cp -L $dir/*.so* $d/lib/ 2>/dev/null || true
          done
          chmod u+w $d/lib/*
          glibc='^(libc|libm|libpthread|libdl|librt|libresolv|libutil|ld-linux.*)\.so'
          for _ in 1 2 3 4; do
            for f in $d/bin/tidalgpui $d/lib/*; do
              LD_LIBRARY_PATH=$libpath ldd $f 2>/dev/null \
                | sed -n 's/.*=> \(\/nix\/store\/[^ ]*\) .*/\1/p'
            done | sort -u | while read -r so; do
              n=$(basename $so)
              if ! [[ $n =~ $glibc ]] && [ ! -e $d/lib/$n ]; then
                cp -L $so $d/lib/$n; chmod u+w $d/lib/$n
              fi
            done
          done
          for f in $d/lib/*; do patchelf --set-rpath '$ORIGIN' $f 2>/dev/null || true; done
          patchelf --set-interpreter ${if system == "aarch64-linux" then "/lib/ld-linux-aarch64.so.1" else "/lib64/ld-linux-x86-64.so.2"} \
            --set-rpath '$ORIGIN/../lib' $d/bin/tidalgpui
          install -m755 ${./packaging/linux/AppRun} $d/AppRun
          install -m755 ${./packaging/linux/install.sh} $d/install.sh
          install -m644 ${./packaging/linux/README.md} $d/README.md
          install -m644 ${./packaging/linux/tidalgpui.desktop} $d/share/applications/tidalgpui.desktop
          install -m644 ${./packaging/linux/tidalgpui.svg} $d/share/icons/hicolor/scalable/apps/tidalgpui.svg
          ln -s share/applications/tidalgpui.desktop $d/tidalgpui.desktop
          ln -s share/icons/hicolor/scalable/apps/tidalgpui.svg $d/tidalgpui.svg
          ln -s tidalgpui.svg $d/.DirIcon
        '';
        packages.tarball = pkgs.runCommand "tidalgpui-linux-tarball" { } ''
          mkdir -p $out
          tar -C ${self.packages.${system}.linux-bundle} --owner=0 --group=0 --mode=u+w \
            -czf $out/tidalgpui-linux-${system}.tar.gz tidalgpui
        '';
        # AppImage tipo 2: runtime estático oficial (fixado) + squashfs do AppDir.
        packages.appimage = pkgs.runCommand "tidalgpui-appimage" {
          nativeBuildInputs = [ pkgs.squashfsTools ];
          runtime = pkgs.fetchurl {
            url = "https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64";
            hash = "sha256-L8qLRDySUQ8Ug6iD9gBhrQm0a5eLJjHIB82HOkfsJg0=";
          };
        } ''
          mkdir -p $out
          mksquashfs ${self.packages.${system}.linux-bundle}/tidalgpui fs.squashfs \
            -root-owned -noappend -comp zstd -quiet
          cat $runtime fs.squashfs > $out/TidalGPUI-x86_64.AppImage
          chmod 755 $out/TidalGPUI-x86_64.AppImage
        '';
        devShells.default = with pkgs; mkShell {
          buildInputs = build-dependencies ++ dynamic-libraries;
          # mold só no devShell e só no Linux: acelera o link dos builds de
          # desenvolvimento; o `nix build` do pacote segue com o linker padrão.
          packages = lib.optionals stdenv.isLinux [ mold ];

          env = {
            RUST_BACKTRACE = "1";
            LD_LIBRARY_PATH = lib.makeLibraryPath dynamic-libraries;
          } // lib.optionalAttrs stdenv.isLinux {
            CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS = "-C link-arg=-fuse-ld=mold";
            CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS = "-C link-arg=-fuse-ld=mold";
          };
        };
      }
    );
}
