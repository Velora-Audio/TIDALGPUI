#!/usr/bin/env bash
# Smoke do layout do pacote Linux: `check-linux-bundle.sh <bundle-dir> [appimage]`.
set -euo pipefail
dir=${1:?bundle dir}
appimage=${2:+$(readlink -f "$2")}
fail() { echo "FAIL: $*" >&2; exit 1; }

for f in AppRun bin/tidalgpui install.sh README.md \
  share/applications/tidalgpui.desktop tidalgpui.desktop tidalgpui.svg \
  share/icons/hicolor/scalable/apps/tidalgpui.svg; do
  [[ -e "$dir/$f" ]] || fail "missing $f"
done
[[ -x "$dir/AppRun" && -x "$dir/install.sh" && -x "$dir/bin/tidalgpui" ]] || fail "not executable"

file -L "$dir/bin/tidalgpui" | grep -q 'ELF 64-bit.*executable' || fail "bin/tidalgpui is not an ELF executable"
interp=$(readelf -l "$dir/bin/tidalgpui" | sed -n 's/.*interpreter: \(.*\)]/\1/p')
[[ $interp != /nix/store/* ]] || fail "interpreter points into /nix/store: $interp"
readelf -d "$dir/bin/tidalgpui" | grep -q 'RUNPATH.*\$ORIGIN/../lib' || fail "RUNPATH lacks \$ORIGIN/../lib"
if readelf -d "$dir/bin/tidalgpui" | grep -E 'R(UN)?PATH' | grep -q /nix/store; then fail "RUNPATH has /nix/store"; fi
for lib in libwayland-client.so.0 libvulkan.so.1 libxkbcommon.so.0 libasound.so.2 libdbus-1.so.3 libfontconfig.so.1; do
  [[ -e "$dir/lib/$lib" ]] || fail "missing lib/$lib"
done
[[ ! -e "$dir/lib/libc.so.6" ]] || fail "glibc must come from the host"

grep -qx 'Exec=tidalgpui %u' "$dir/tidalgpui.desktop" || fail "AppImage Exec line"
grep -qx 'Icon=tidalgpui' "$dir/tidalgpui.desktop" || fail "Icon line"
grep -qx 'MimeType=x-scheme-handler/tidal;' "$dir/tidalgpui.desktop" || fail "MimeType line"
grep -q 'exec "$here/bin/tidalgpui"' "$dir/AppRun" || fail "AppRun target"

# install.sh num prefixo isolado: Exec aponta para o link instalado.
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
cp -R "$dir" "$tmp/src"; chmod -R u+w "$tmp/src"
PREFIX="$tmp/prefix" "$tmp/src/install.sh" >/dev/null
grep -qx "Exec=\"$tmp/prefix/bin/tidalgpui\" %u" "$tmp/prefix/share/applications/tidalgpui.desktop" || fail "installed Exec line"
[[ "$(readlink -f "$tmp/prefix/bin/tidalgpui")" == "$tmp/prefix/lib/tidalgpui/AppRun" ]] || fail "bin link"
[[ -f "$tmp/prefix/share/icons/hicolor/scalable/apps/tidalgpui.svg" ]] || fail "icon installed"
# Resolve todas as dependências com só o lib/ do pacote + glibc do host.
missing=$(LD_LIBRARY_PATH="$tmp/prefix/lib/tidalgpui/lib" ldd "$tmp/prefix/lib/tidalgpui/bin/tidalgpui" 2>&1 | grep 'not found' || true)
[[ -z $missing ]] || fail "unresolved libs: $missing"

if [[ -n $appimage ]]; then
  file -L "$appimage" | grep -q 'ELF 64-bit' || fail "AppImage is not ELF"
  [[ -x $appimage ]] || fail "AppImage not executable"
  (cd "$tmp" && "$appimage" --appimage-extract >/dev/null) || fail "AppImage extract"
  cmp -s "$tmp/squashfs-root/bin/tidalgpui" "$dir/bin/tidalgpui" || fail "AppImage binary differs"
  grep -qx 'Exec=tidalgpui %u' "$tmp/squashfs-root/tidalgpui.desktop" || fail "AppImage desktop"
fi
echo "linux bundle layout ok"
