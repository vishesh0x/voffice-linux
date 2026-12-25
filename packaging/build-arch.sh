#!/bin/bash
# Makes target/voffice-VERSION-1-x86_64.pkg.tar.zst for Arch Linux with
# makepkg, from the source tarball. Run it on Arch as a normal user:
# makepkg refuses to run as root. It needs base-devel and the packages
# in depends and makedepends of packaging/arch/PKGBUILD.
#   packaging/build-arch.sh             makes the source tarball first
#   packaging/build-arch.sh --tarball   uses target/voffice-VERSION.tar.gz
# The finished PKGBUILD, with the version and the checksum of the
# tarball, stays in target/arch/.
set -euo pipefail
cd "$(dirname "$0")/.."
# shellcheck source=packaging/stage.sh
. packaging/stage.sh
version=$(voffice_version)
name=voffice-$version.tar.gz
case "${1:-}" in
  "") bash packaging/build-tarball.sh ;;
  --tarball) ;;
  *)
    echo "usage: packaging/build-arch.sh [--tarball]" >&2
    exit 2
    ;;
esac
[ -f "target/$name" ] || {
  echo "target/$name is not there: run packaging/build-tarball.sh first" >&2
  exit 1
}
sum=$(sha256sum "target/$name" | cut -d' ' -f1)
mkdir -p target/arch
# makepkg takes a source from its own folder before it downloads it.
cp "target/$name" "target/arch/$name"
sed -e "s/@VERSION@/$version/" -e "s/@SHA256@/$sum/" packaging/arch/PKGBUILD > target/arch/PKGBUILD
(cd target/arch && PKGDEST=$PWD/.. makepkg --force --cleanbuild --noconfirm)
echo "target/voffice-$version-1-x86_64.pkg.tar.zst"
