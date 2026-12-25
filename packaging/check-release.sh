#!/bin/bash
# Checks what a release needs, so that no tag goes out with an open point: the version in every place, the notes, the
# pictures that software centres show, and full translations. docs/RELEASE.md says what to do for each point.
#   packaging/check-release.sh
set -uo pipefail
cd "$(dirname "$0")/.."
# shellcheck source=packaging/stage.sh
. packaging/stage.sh
version=$(voffice_version)
info=data/in.visheshraghuvanshi.Voffice.metainfo.xml
bad=0
say() { echo "OPEN: $*" >&2; bad=1; }

for name in voffice voffice-draw voffice-files; do
  grep -A1 "^name = \"$name\"$" Cargo.lock | grep -qx "version = \"$version\"" || say "Cargo.lock has another version of $name"
done
grep -qE "^## \[$version\] - [0-9]{4}-[0-9]{2}-[0-9]{2}$" CHANGELOG.md || say "CHANGELOG.md has no part \"[$version] - day\""
grep -qF "[$version]: https" CHANGELOG.md || say "CHANGELOG.md has no link for $version"
grep -qF "compare/v$version...HEAD" CHANGELOG.md || say "the link [Unreleased] in CHANGELOG.md does not start at v$version"
[ "$(grep -m1 -o '<release version="[^"]*"' "$info")" = "<release version=\"$version\"" ] || say "the first release in the metainfo is not $version"
grep -qF "\"Voffice $version\"" packaging/voffice.1 || say "packaging/voffice.1 has another version"
grep -qF "voffice_version $version}" packaging/voffice.spec || say "packaging/voffice.spec has another version"
for f in po/voffice.pot po/*.po; do
  grep -qF "Project-Id-Version: voffice $version" "$f" || say "$f has another version"
done
for name in $(grep -o 'docs/screenshots/[a-z-]*\.png' "$info"); do
  if [ ! -f "$name" ]; then
    say "$name is not there"
  else
    # Width and height are in the first part of a PNG file.
    size=$(od -An -tu1 -j16 -N8 "$name" | awk '{print ($1*256+$2)*65536+$3*256+$4, ($5*256+$6)*65536+$7*256+$8}')
    read -r w h <<< "$size"
    { [ "$w" -ge 1280 ] && [ "$h" -ge 720 ]; } || say "$name is $w x $h, and 1280 x 720 is the least"
  fi
done
python3 po/check.py || bad=1
[ $bad = 0 ] && echo "Version $version is ready for a tag."
exit $bad
