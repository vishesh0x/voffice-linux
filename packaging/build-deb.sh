#!/bin/bash
# Makes target/voffice_VERSION_ARCH.deb from a release build. Needs dpkg-dev.
#   packaging/build-deb.sh            builds first
#   packaging/build-deb.sh --no-build uses the program that is in target/release
set -euo pipefail
cd "$(dirname "$0")/.."
id=in.visheshraghuvanshi.Voffice
version=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml)
arch=$(dpkg --print-architecture)
[ "${1:-}" = --no-build ] || cargo build --release --locked -p voffice

work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
root=$work/root
install -Dm755 target/release/voffice "$root/usr/bin/voffice"
strip --strip-unneeded "$root/usr/bin/voffice"
install -Dm644 "data/$id.desktop" "$root/usr/share/applications/$id.desktop"
install -Dm644 "data/$id.metainfo.xml" "$root/usr/share/metainfo/$id.metainfo.xml"
install -Dm644 "data/$id.service" "$root/usr/share/dbus-1/services/$id.service"
install -Dm644 "data/icons/hicolor/scalable/apps/$id.svg" "$root/usr/share/icons/hicolor/scalable/apps/$id.svg"
install -Dm644 "data/icons/hicolor/symbolic/apps/$id-symbolic.svg" "$root/usr/share/icons/hicolor/symbolic/apps/$id-symbolic.svg"
install -Dm644 packaging/voffice.1 "$root/usr/share/man/man1/voffice.1"
install -Dm644 data/fonts/*.ttf -t "$root/usr/share/voffice/fonts"
doc=$root/usr/share/doc/voffice
install -Dm644 CHANGELOG.md "$doc/changelog.md"
install -Dm644 docs/licenses/*.txt -t "$doc"
python3 packaging/licenses.py > "$doc/third-party.txt"
{
  echo "Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/"
  echo "Upstream-Name: Voffice"
  echo "Source: https://github.com/vishesh0x/voffice-linux"
  echo
  echo "Files: *"
  echo "Copyright: 2026 Vishesh Raghuvanshi"
  echo "License: Apache-2.0"
  echo " On Debian systems the full text is in /usr/share/common-licenses/Apache-2.0."
  echo " The fonts in the program have the SIL Open Font License, see the files next to this one."
  echo " The Rust libraries in the program are listed in third-party.txt."
} > "$doc/copyright"

# The libraries that the program links to, with the versions that it needs.
mkdir -p "$work/debian"
printf 'Source: voffice\nPackage: voffice\nArchitecture: %s\n' "$arch" > "$work/debian/control"
libs=$(cd "$work" && dpkg-shlibdeps -O root/usr/bin/voffice 2>/dev/null | sed -n 's/^shlibs:Depends=//p')

mkdir "$root/DEBIAN"
cat > "$root/DEBIAN/control" <<C
Package: voffice
Version: $version
Architecture: $arch
Maintainer: Vishesh Raghuvanshi <vishesh0x@gmail.com>
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: $libs, librsvg2-common, adwaita-icon-theme, fontconfig
Recommends: fonts-noto-core, fonts-noto-color-emoji, xdg-desktop-portal, hunspell-en-us | hunspell-dictionary, sane-utils, tesseract-ocr
Section: editors
Priority: optional
Homepage: https://github.com/vishesh0x/voffice-linux
Description: documents, sheets, slides and PDF files
 Voffice opens, edits and saves Word, Excel and PowerPoint files, their
 OpenDocument versions, and PDF files. It works offline and needs no account.
C
out=target/voffice_${version}_$arch.deb
dpkg-deb --root-owner-group -Zxz --build "$root" "$out" > /dev/null
echo "$out"
