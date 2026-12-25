# Voffice for Linux

Voffice opens, edits and saves documents, sheets, slides and PDF files. It is a native GNOME program: Rust, GTK 4 and libadwaita. It works offline, and it needs no account.

| Type | Opens and saves | Opens only |
| --- | --- | --- |
| Documents | docx, odt, rtf, md, txt, html, epub | doc, docm, dotx, fodt |
| Sheets | xlsx, ods, csv | xls, xlsm, xltx, fods, tsv |
| Slides | pptx, odp | ppt, pptm, potx, ppsx, fodp |
| PDF | pdf | |
| Pictures | | png, jpg, gif, bmp, webp, tiff |

A file of the third column, and an epub, opens as a copy. You save it under a new name in a format of the second column.

## Install

You need Ubuntu 24.04 or newer, Debian 13 or newer, or another system with GTK 4.14 and libadwaita 1.5.

1. Get the package for your machine from the
   [releases](https://github.com/vishesh0x/voffice-linux/releases):
   `voffice_VERSION_amd64.deb`, or `voffice_VERSION_arm64.deb` on ARM.
   Each package has a `.sha256` file next to it. You can also build
   it, see below, or build the Flatpak in `packaging/flatpak/`.
2. Install it:

```
sudo apt install ./voffice_0.1.0_amd64.deb
```

3. Start Voffice from the list of programs, or type `voffice FILE`.

To remove it, type `sudo apt remove voffice`.

The interface speaks English, Hindi, German, Spanish, French,
Brazilian Portuguese and Indonesian. It follows the system language;
`VOFFICE_LANG=de voffice` forces one. See `docs/i18n.md`. Changes are
listed in `CHANGELOG.md`.

## Convert without a window

```
voffice --convert-to odt report.docx
voffice --convert-to pdf --out-dir ~/pdfs *.xlsx
voffice --help
```

The new file keeps the name of the old one. Parts the new format cannot
keep are named on the error output. Exit codes: 0 done, 1 a file failed,
2 wrong command line.

## Build and run

1. Install Rust with [rustup](https://rustup.rs). The file `rust-toolchain.toml` selects the version.
2. Install the libraries:

```
sudo apt install build-essential libgtk-4-dev libadwaita-1-dev librsvg2-common
```

3. Get the code with its submodule, and start the program:

```
git clone --recurse-submodules https://github.com/vishesh0x/voffice-linux
cd voffice-linux
cargo run --release
```

To make the package, install `dpkg-dev` and run `packaging/build-deb.sh`. The package goes in `target/`.

## Test

```
cargo clippy --workspace --all-targets -- -D warnings
xvfb-run -a dbus-run-session -- cargo test --workspace
```

`crates/app/tests/windows.rs` opens a window for each type of file. It uses every command, goes back with undo, goes forward with redo, saves, and opens the saved file again. Without a screen it does nothing.

`packaging/smoke.sh` opens one file of each type with the installed program.

## Where things are

- `core`: [voffice-core](https://github.com/vishesh0x/voffice-core), a git submodule. It reads and writes the files, and it holds all editing logic: selection, typing, undo, find, tables, formulas, slides, PDF tools. It has no code for a platform.
- `crates/files`: safe writes to the disk, the list of recent files, backups.
- `crates/draw`: draws pages, cells and slides with Cairo and Pango, for the screen, the printer and PDF export.
- `crates/app`: the windows.
- `data`: the desktop file, the icons and the data for software centres.
- `packaging`: the script that makes the package.

New editing logic goes in `core`, not here, so that all Voffice apps get it. When you change `core`, push it first, then commit the new submodule version here.

## How Voffice saves

1. Voffice makes the new file in memory and compares it with the file that you opened.
2. If the new file would lose something, Voffice tells you before it writes.
3. It writes a new file next to the old one and then puts it in place in one step, so a power cut does not damage your file.
4. If another program changed the file in the meantime, Voffice asks first.

Unsaved work is kept in `~/.local/state/voffice/unsaved`. After a crash, the start window offers it again.

## Licence

Apache 2.0, see [LICENSE](LICENSE). The fonts Paper Mono and Atkinson Hyperlegible Next have the SIL Open Font License, see `docs/licenses`.
