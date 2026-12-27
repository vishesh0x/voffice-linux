#!/bin/bash
# Makes target/Voffice-VERSION-ARCH.AppImage with linuxdeploy and its
# GTK plugin, so the GTK 4 / libadwaita libraries travel with the file.
# Needs the build libraries (libgtk-4-dev libadwaita-1-dev on Ubuntu)
# and, for the icon, rsvg-convert (librsvg2-bin) if present.
#   packaging/build-appimage.sh            builds first
#   packaging/build-appimage.sh --no-build uses target/release/voffice
# The two tools are downloaded once into target/tools, at a fixed version
# and with a check of their SHA-256: a program that nobody checked must not
# run here. Set LINUXDEPLOY to use your own copy.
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

case $arch in
  x86_64) sum=c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d ;;
  aarch64) sum=620095110d693282b8ebeb244a95b5e911cf8f65f76c88b4b47d16ae6346fcff ;;
esac
tools=target/tools
mkdir -p "$tools"
fetch() { # name url sha256
  if ! echo "$3  $tools/$1" | sha256sum --check --status 2>/dev/null; then
    echo "downloading $1" >&2
    curl -fL --retry 3 -o "$tools/$1.tmp" "$2"
    echo "$3  $tools/$1.tmp" | sha256sum --check --quiet
    chmod +x "$tools/$1.tmp"
    mv "$tools/$1.tmp" "$tools/$1"
  fi
}
if [ -z "${LINUXDEPLOY:-}" ]; then
  fetch linuxdeploy "https://github.com/linuxdeploy/linuxdeploy/releases/download/1-alpha-20251107-1/linuxdeploy-$arch.AppImage" "$sum"
fi
linuxdeploy=${LINUXDEPLOY:-$PWD/$tools/linuxdeploy}
# The GTK plugin is a shell script that linuxdeploy finds on PATH.
fetch linuxdeploy-plugin-gtk.sh \
  https://raw.githubusercontent.com/linuxdeploy/linuxdeploy-plugin-gtk/87d45fbe85bfcb31d885c4c66baba34b26443997/linuxdeploy-plugin-gtk.sh \
  2e5ca25dd35816e963f37f4e98479c928eea841dc75aed1314cb6cccee136207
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
    --plugin gtk )
# The start script of the plugin is for GTK 3 programs: it forces X11, where
# GDK_SCALE of the desktop makes everything two times too large, and it sets
# GTK_THEME, which takes the style of libadwaita away (dialogs with no
# padding, blue buttons). Take both out, and put our own lines after it.
hook=$appdir/apprun-hooks/linuxdeploy-plugin-gtk.sh
sed -i -E '/^export (GTK_THEME|GDK_BACKEND)=/d; /^COLOR_SCHEME=/,/^APPIMAGE_GTK_THEME=/d' "$hook"
if grep -nE 'GTK_THEME|GDK_BACKEND|COLOR_SCHEME' "$hook"; then
  echo "AppImage: the start script of the GTK plugin is not as expected" >&2
  exit 1
fi
cp packaging/appimage-start.sh "$appdir/apprun-hooks/voffice.sh"
( cd "$work" && "$linuxdeploy" --appdir "$appdir" --output appimage )
mv "$work"/Voffice*.AppImage "$out"
chmod +x "$out"
echo "$out"
