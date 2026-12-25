#!/bin/bash
# Makes target/Voffice-VERSION-ARCH.AppImage with linuxdeploy and its
# GTK plugin, so the GTK 4 / libadwaita libraries travel with the file.
# Needs the build libraries (libgtk-4-dev libadwaita-1-dev on Ubuntu)
# and, for the icon, rsvg-convert (librsvg2-bin) if present.
#   packaging/build-appimage.sh            builds first
#   packaging/build-appimage.sh --no-build uses target/release/voffice
# Tools are taken from PATH when present, else downloaded once into
# target/tools. Set LINUXDEPLOY / APPIMAGETOOL to pin your own copies.
set -euo pipefail
cd "$(dirname "$0")/.."
# shellcheck source=packaging/stage.sh
. packaging/stage.sh
id=in.visheshraghuvanshi.Voffice
version=$(voffice_version)
case $(uname -m) in
  x86_64) arch=x86_64 ;;
  aarch64) arch=aarch64 ;;
  *) echo "AppImage: unsupported machine $(uname -m)" >&2; exit 1 ;;
esac
[ "${1:-}" = --no-build ] || cargo build --release --locked -p voffice

tools=target/tools
mkdir -p "$tools"
fetch() { # name url
  if command -v "$1" >/dev/null; then command -v "$1"; return; fi
  if [ ! -x "$tools/$1" ]; then
    echo "downloading $1" >&2
    curl -fL --retry 3 -o "$tools/$1.tmp" "$2"
    chmod +x "$tools/$1.tmp"
    mv "$tools/$1.tmp" "$tools/$1"
  fi
  echo "$PWD/$tools/$1"
}
linuxdeploy=${LINUXDEPLOY:-$(fetch linuxdeploy \
  "https://github.com/linuxdeploy/linuxdeploy/releases/download/continuous/linuxdeploy-$arch.AppImage")}
# The GTK plugin is a shell script linuxdeploy finds next to itself or
# on PATH; keep it in target/tools and put that first on PATH.
if [ ! -x "$tools/linuxdeploy-plugin-gtk.sh" ]; then
  curl -fL --retry 3 -o "$tools/linuxdeploy-plugin-gtk.sh" \
    https://raw.githubusercontent.com/linuxdeploy/linuxdeploy-plugin-gtk/master/linuxdeploy-plugin-gtk.sh
  chmod +x "$tools/linuxdeploy-plugin-gtk.sh"
fi
export PATH="$PWD/$tools:$PATH"
# linuxdeploy and appimagetool are AppImages themselves; CI runners and
# containers often have no FUSE, so extract-and-run instead of mounting.
export APPIMAGE_EXTRACT_AND_RUN=${APPIMAGE_EXTRACT_AND_RUN:-1}

work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
appdir=$work/Voffice.AppDir
stage_tree "$appdir"
python3 packaging/licenses.py > "$appdir/usr/share/doc/voffice/third-party.txt"
# AppImage wants the desktop file and icon at the AppDir root too.
cp "data/$id.desktop" "$appdir/$id.desktop"
cp "data/icons/hicolor/scalable/apps/$id.svg" "$appdir/$id.svg"
if command -v rsvg-convert >/dev/null; then
  rsvg-convert -w 256 -h 256 "data/icons/hicolor/scalable/apps/$id.svg" \
    -o "$appdir/$id.png"
fi
# linuxdeploy writes AppRun itself and the GTK plugin adds an
# apprun-hooks script that sets library and data paths; a hand-written
# AppRun here would be overwritten and would skip those hooks.

# DEPLOY_GTK_VERSION tells the plugin which GTK to bundle.
export DEPLOY_GTK_VERSION=4
export VERSION=$version
out=$PWD/target/Voffice-${version}-${arch}.AppImage
mkdir -p target
( cd "$work" && "$linuxdeploy" --appdir "$appdir" \
    --executable "$appdir/usr/bin/voffice" \
    --desktop-file "$appdir/$id.desktop" \
    --icon-file "$appdir/$id.svg" \
    --plugin gtk --output appimage )
mv "$work"/Voffice*.AppImage "$out"
chmod +x "$out"
echo "$out"
