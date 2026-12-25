# Shared install tree for the package scripts. Source this file, then:
#   stage_tree "$root"        # $root/usr/bin/voffice, share/applications, ...
# The caller builds target/release/voffice first and runs from the repo root.
# shellcheck shell=bash
stage_tree() {
  local root=$1
  local id=in.visheshraghuvanshi.Voffice
  install -Dm755 target/release/voffice "$root/usr/bin/voffice"
  strip --strip-unneeded "$root/usr/bin/voffice" 2>/dev/null || true
  install -Dm644 "data/$id.desktop" "$root/usr/share/applications/$id.desktop"
  install -Dm644 "data/$id.metainfo.xml" "$root/usr/share/metainfo/$id.metainfo.xml"
  install -Dm644 "data/$id.service" "$root/usr/share/dbus-1/services/$id.service"
  install -Dm644 "data/icons/hicolor/scalable/apps/$id.svg" \
    "$root/usr/share/icons/hicolor/scalable/apps/$id.svg"
  install -Dm644 "data/icons/hicolor/symbolic/apps/$id-symbolic.svg" \
    "$root/usr/share/icons/hicolor/symbolic/apps/$id-symbolic.svg"
  install -Dm644 packaging/voffice.1 "$root/usr/share/man/man1/voffice.1"
  install -Dm644 LICENSE "$root/usr/share/licenses/voffice/LICENSE"
  install -Dm644 CHANGELOG.md "$root/usr/share/doc/voffice/changelog.md"
  install -Dm644 docs/licenses/*.txt -t "$root/usr/share/doc/voffice"
  # Free fonts with the widths of Calibri, Cambria, Arial, Times New Roman and Courier New, so that
  # the lines of an Office file break where they must on a computer without these fonts.
  if [ -d data/fonts ]; then
    install -Dm644 data/fonts/*.ttf -t "$root/usr/share/voffice/fonts"
  fi
}

# The workspace version from Cargo.toml; every package script reads it here
# so a version bump touches one file.
voffice_version() {
  sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml
}
