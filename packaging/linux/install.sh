#!/bin/sh
set -eu
here=$(cd "$(dirname "$0")" && pwd)
prefix=${PREFIX:-$HOME/.local}
mkdir -p "$prefix/lib" "$prefix/bin" "$prefix/share/applications" \
  "$prefix/share/icons/hicolor/scalable/apps"
rm -rf "$prefix/lib/tidalgpui"
cp -R "$here" "$prefix/lib/tidalgpui"
ln -sf "$prefix/lib/tidalgpui/AppRun" "$prefix/bin/tidalgpui"
sed "s|^Exec=.*|Exec=\"$prefix/bin/tidalgpui\" %u|" \
  "$here/share/applications/tidalgpui.desktop" \
  > "$prefix/share/applications/tidalgpui.desktop"
cp "$here/share/icons/hicolor/scalable/apps/tidalgpui.svg" \
  "$prefix/share/icons/hicolor/scalable/apps/"
command -v update-desktop-database >/dev/null 2>&1 \
  && update-desktop-database "$prefix/share/applications" || true
echo "Installed to $prefix (run: tidalgpui)"
