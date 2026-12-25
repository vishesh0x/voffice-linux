#!/bin/bash
# Makes target/voffice-VERSION-1.ARCH.rpm from a release build.
# Needs rpmbuild (Fedora: sudo dnf install rpm-build gtk4-devel
# libadwaita-devel; the runtime floor is GTK 4.14 / libadwaita 1.5).
#   packaging/build-rpm.sh            builds first
#   packaging/build-rpm.sh --no-build uses the program in target/release
set -euo pipefail
cd "$(dirname "$0")/.."
# shellcheck source=packaging/stage.sh
. packaging/stage.sh
version=$(voffice_version)
arch=$(rpm --eval '%{_target_cpu}' 2>/dev/null || uname -m)
[ "${1:-}" = --no-build ] || cargo build --release --locked -p voffice

work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
stage_tree "$work/root"
python3 packaging/licenses.py > "$work/root/usr/share/doc/voffice/third-party.txt"

mkdir -p target
rpmbuild -bb packaging/voffice.spec \
  --define "_topdir $work/rpmbuild" \
  --define "voffice_version $version" \
  --define "voffice_stage $work/root" \
  --define "_rpmdir $PWD/target" \
  --define "_rpmfilename voffice-${version}-1.${arch}.rpm"
echo "target/voffice-${version}-1.${arch}.rpm"
