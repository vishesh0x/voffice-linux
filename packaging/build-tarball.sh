#!/bin/bash
# Makes target/voffice_VERSION.tar.gz: the source of this program with
# the voffice-core submodule inside it, so it builds without git:
#   tar xzf voffice_VERSION.tar.gz && cd voffice-VERSION && cargo build --release
# The version comes from Cargo.toml. In a git checkout the tarball holds
# the committed files of HEAD (and of each submodule); uncommitted
# changes are not in it. Outside git it holds the working tree, without
# target/ and .git/.
#   packaging/build-tarball.sh            make the tarball
#   packaging/build-tarball.sh --no-build same; accepted so every
#                                         package script takes the flag
set -euo pipefail
cd "$(dirname "$0")/.."
case "${1:-}" in
  "" | --no-build) ;;
  *)
    echo "usage: packaging/build-tarball.sh [--no-build]" >&2
    exit 2
    ;;
esac
# shellcheck source=packaging/stage.sh
. packaging/stage.sh
version=$(voffice_version)
[ -n "$version" ] || {
  echo "no workspace version in Cargo.toml" >&2
  exit 1
}
name=voffice-$version

# Is this file in the archive? The list goes to a file first: "tar -t | grep -q" fails with pipefail, because grep stops
# at the name and tar cannot write the rest of its list.
holds() { # archive name
  tar -tf "$1" > "$work/list" && grep -qxF "$2" "$work/list"
}

# A tarball without the core does not build. Refuse to make one.
[ -f core/rust/core/Cargo.toml ] || {
  echo "core/ is empty: run git submodule update --init --recursive first" >&2
  exit 1
}

mkdir -p target
out=target/$name.tar.gz
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT

# First choice: git archive with the submodules in it, where git
# supports that. Older git has no --recurse-submodules for archive;
# then stage the same tree by hand below.
if git rev-parse --is-inside-work-tree >/dev/null 2>&1 &&
  git archive --recurse-submodules --prefix="$name/" HEAD \
    >"$work/archive.tar" 2>/dev/null &&
  holds "$work/archive.tar" "$name/core/rust/core/Cargo.toml"; then
  gzip -n <"$work/archive.tar" >"$work/$name.tar.gz"
else
  dest=$work/$name
  mkdir -p "$dest"
  if git rev-parse --is-inside-work-tree >/dev/null 2>&1 &&
    git rev-parse --verify HEAD >/dev/null 2>&1; then
    git archive HEAD | tar -x -C "$dest"
    # Each submodule goes in at its own path, at its pinned commit.
    TARBALL_DEST=$dest git submodule foreach --recursive --quiet '
      mkdir -p "$TARBALL_DEST/${sm_path:-$path}"
      git archive HEAD | tar -x -C "$TARBALL_DEST/${sm_path:-$path}"
    '
    mtime=$(git log -1 --format=%ct)
  else
    tar --exclude=./target --exclude=./dist --exclude=./.git \
      --exclude='*/.git' --exclude='*/target' \
      --exclude='*/__pycache__' --exclude='*.swp' \
      -cf - . | tar -x -C "$dest"
    mtime=${SOURCE_DATE_EPOCH:-$(date +%s)}
  fi
  # Build output never goes in a source tarball, even if a stray
  # target/ or dist/ was committed by mistake.
  rm -rf "$dest/target" "$dest/dist"
  # Same bytes for the same source: sorted names, no owner, fixed time.
  tar --sort=name --owner=0 --group=0 --numeric-owner \
    --mtime="@$mtime" -I 'gzip -n' -cf "$work/$name.tar.gz" \
    -C "$work" "$name"
fi

# Check the core really is inside before the tarball counts as made.
holds "$work/$name.tar.gz" "$name/core/rust/core/Cargo.toml" || {
  echo "the tarball has no core/rust/core/Cargo.toml; not keeping it" >&2
  exit 1
}
mv "$work/$name.tar.gz" "$out"
echo "$out"
