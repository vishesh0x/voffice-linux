#!/usr/bin/env python3
"""Writes packaging/flatpak/cargo-sources.json: every crate of Cargo.lock as a source with its checksum, so that the
Flatpak builds with no network. Run it after a change of Cargo.lock. It needs Python 3.11 and nothing else."""

import json
import pathlib
import sys
import tomllib

here = pathlib.Path(__file__).resolve().parent
lock = tomllib.loads((here.parent.parent / "Cargo.lock").read_text())
index = "registry+https://github.com/rust-lang/crates.io-index"
out = []
for crate in lock["package"]:
    name, version, source = crate["name"], crate["version"], crate.get("source")
    if source is None:
        continue  # A part of this program or of voffice-core.
    if source != index:
        sys.exit(f"{name} {version} comes from {source}: only crates.io is known here")
    dest, checksum = f"cargo/vendor/{name}-{version}", crate["checksum"]
    out += [
        {
            "type": "archive",
            "archive-type": "tar-gzip",
            "url": f"https://static.crates.io/crates/{name}/{name}-{version}.crate",
            "sha256": checksum,
            "dest": dest,
        },
        {
            "type": "inline",
            "contents": json.dumps({"package": checksum, "files": {}}),
            "dest": dest,
            "dest-filename": ".cargo-checksum.json",
        },
    ]
config = """[source.vendored-sources]
directory = "cargo/vendor"

[source.crates-io]
replace-with = "vendored-sources"
"""
out.append({"type": "inline", "contents": config, "dest": "cargo", "dest-filename": "config.toml"})
(here / "cargo-sources.json").write_text(json.dumps(out, indent=4) + "\n")
print(f"packaging/flatpak/cargo-sources.json: {len(out) // 2} crates")
