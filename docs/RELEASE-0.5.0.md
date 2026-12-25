# Release checklist: 0.5.0

Prepared 2026-12-25. The version is still 0.1.0 everywhere.
Do not tag until every box is checked.

## Version locations

One source of truth: `[workspace.package] version` in `Cargo.toml`.
Every package script reads it there (`packaging/stage.sh`).

Change by hand at bump time:

- [ ] `Cargo.toml` workspace version: `0.1.0` to `0.5.0`.
- [ ] `Cargo.lock`: run `cargo update --workspace` (or any cargo
      build) so the `voffice`, `voffice-draw` and `voffice-files`
      entries follow.
- [ ] `CHANGELOG.md`: rename `## [Unreleased]` to
      `## [0.5.0] - YYYY-MM-DD`, add a fresh empty `## [Unreleased]`
      above it, and update the link references at the bottom:
      `[Unreleased]: .../compare/v0.5.0...HEAD` and
      `[0.5.0]: .../releases/tag/v0.5.0`. The release workflow takes
      the release notes from the `## [0.5.0]` section, so the heading
      must match the tag exactly.
- [ ] `data/in.visheshraghuvanshi.Voffice.metainfo.xml`: add the
      0.5.0 release entry (draft below) above the 0.1.0 entry.
      Keep the 0.1.0 entry.
- [ ] `packaging/voffice.1`: the `.TH` line carries the version and
      month: `"Voffice 0.5.0"`.
- [ ] `packaging/voffice.spec`: the fallback default
      `%global voffice_version 0.1.0` (used only when building the
      spec by hand; `build-rpm.sh` passes the real version).
- [ ] `po/voffice.pot` and `po/*.po`: `Project-Id-Version` follows
      `Cargo.toml` when `po/update-pot.py` runs. Run it, then copy
      the new header line into each `.po` file.

No version to change:

- Desktop file: no version field.
- Flatpak manifest: no app version (runtime 47 is the GNOME
  platform, not the app). Regenerate
  `packaging/flatpak/cargo-sources.json` if `Cargo.lock` changed.
- Snap: version is read from `Cargo.toml` at build time.
- README: install examples use the `VERSION` placeholder.
- Release workflow: checks the tag against `Cargo.toml` and fails
  on a mismatch.

## Metainfo release entry draft

Insert as the first entry inside `<releases>`, with the real date:

```xml
<release version="0.5.0" date="YYYY-MM-DD">
  <description>
    <p>Packages for every Linux system, six interface languages, and conversion without a window.</p>
    <ul>
      <li>Downloads: deb and rpm for Intel and ARM, AppImage and Flatpak, each with a SHA-256 checksum</li>
      <li>Interface in Hindi, German, Spanish, French, Brazilian Portuguese and Indonesian</li>
      <li>Convert files from the command line: voffice --convert-to FORMAT FILE</li>
      <li>Settings for default save format, your name, automatic saving and units</li>
      <li>Grammar and thesaurus check in documents (F7)</li>
      <li>Files appear in the system recent list; a warning shows when another office program has the file open</li>
    </ul>
  </description>
</release>
```

## Before tagging

- [ ] Real screenshots in `docs/screenshots/` (library, document,
      sheet, slides, pdf; at least 1280x720). The metainfo URLs
      point there and are dead until the files exist. Software
      centres hide apps without screenshots.
- [ ] Core submodule pinned to the intended voffice-core commit,
      and that commit is pushed.
- [ ] CI green on main: clippy, tests, deb build and smoke test.
- [ ] Each package built once by hand or in CI: deb, rpm, AppImage,
      Flatpak bundle. Snap stays experimental and out of the release.
- [ ] Translations marked machine-made until a native speaker
      reviews them. The changelog and README already say so.
- [ ] Tag `v0.5.0` and push the tag. The release workflow builds
      every package, writes checksums and publishes the release
      with notes from `CHANGELOG.md`.
