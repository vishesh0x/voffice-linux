# How to make a release

`packaging/check-release.sh` checks the points with a star. The release workflow runs it too and stops when a point is
open.

## 1. The version

`[workspace.package] version` in `Cargo.toml` is the one source. Change these with it:

- `Cargo.toml`, then `cargo update --workspace` for `Cargo.lock` *
- `CHANGELOG.md`: `## [Unreleased]` becomes `## [VERSION] - YYYY-MM-DD`, with a new empty `## [Unreleased]` over it and the
  two links at the end of the file. The release notes come from this part *
- `data/in.visheshraghuvanshi.Voffice.metainfo.xml`: a new `<release>` as the first one *
- `packaging/voffice.1`: the first line has the version and the month *
- `packaging/voffice.spec`: the version for a build by hand *
- `python3 po/update-pot.py`, which writes the version into the `po` files *

The desktop file, the Flatpak manifest, the Snap file and the README have no version of their own.

## 2. Before the tag

- `core/` points to a commit of voffice-core that is on its main branch and passed its CI.
- The five pictures in `docs/screenshots/` show this version, 1280 x 720 or larger *
- No text of the interface is without a translation *
- CI is green on the commit: clippy, the tests and the .deb.
- The workflows "Packages" and "Source tarball and Arch package" are green on the same commit. They build every package,
  install it and open one file of each type. Start them by hand when the last push did not.

## 3. The tag

```
git tag -a vVERSION -m "Voffice VERSION"
git push origin vVERSION
```

The release workflow checks the tag, builds every package from that one commit, installs and starts each one, and
publishes a pre-release with the notes and the SHA-256 checksums. Nothing is taken from a later commit: a fault in the
packaging needs a new version.
