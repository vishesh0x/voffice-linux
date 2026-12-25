#!/bin/bash
# Writes packaging/flatpak/cargo-sources.json: every crate in Cargo.lock
# (and the core submodule's lock) as flatpak-builder sources, so the
# Flatpak build works offline. Run after any Cargo.lock change and commit
# the result.
#
# Needs flatpak-cargo-generator:
#   pipx install flatpak-cargo-generator
# or take it from https://github.com/flatpak/flatpak-builder-tools
set -euo pipefail
cd "$(dirname "$0")/../.."

if ! command -v flatpak-cargo-generator >/dev/null; then
  echo "flatpak-cargo-generator not found; install it with:" >&2
  echo "  pipx install flatpak-cargo-generator" >&2
  exit 1
fi
if [ ! -f core/rust/Cargo.lock ] && [ ! -f core/Cargo.lock ]; then
  echo "core submodule is not checked out; run: git submodule update --init" >&2
  exit 1
fi

# The workspace lock already covers the core path dependency. If core ever
# gains crates the workspace lock does not name, merge its lock in too.
flatpak-cargo-generator Cargo.lock -o packaging/flatpak/cargo-sources.json
echo "packaging/flatpak/cargo-sources.json"
