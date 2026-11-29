# TidalGPUI for Linux

## AppImage

    chmod +x TidalGPUI-x86_64.AppImage
    ./TidalGPUI-x86_64.AppImage

Needs FUSE (`/dev/fuse` and `fusermount`/`fusermount3`; no `libfuse` is
required). Without it: `./TidalGPUI-x86_64.AppImage --appimage-extract-and-run`.

## Tarball (install to ~/.local)

    tar -xzf tidalgpui-linux-x86_64.tar.gz
    cd tidalgpui
    ./install.sh            # or: PREFIX=/some/prefix ./install.sh

This copies the app to `~/.local/lib/tidalgpui`, links `~/.local/bin/tidalgpui`,
and installs the `.desktop` entry and icon under `~/.local/share`. Make sure
`~/.local/bin` is on your `PATH`.

The `tidal://` link handler is registered by the app itself on first start;
nothing else is needed.

Uninstall: delete `~/.local/lib/tidalgpui`, `~/.local/bin/tidalgpui`,
`~/.local/share/applications/tidalgpui.desktop` and
`~/.local/share/icons/hicolor/scalable/apps/tidalgpui.svg`.

## Requirements

glibc (the bundle uses the host's), a Vulkan driver, and Wayland or X11.
The other libraries ship in `lib/`.
