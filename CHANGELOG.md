# Changelog

All notable changes to Voffice for Linux. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions
follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
The release workflow takes the notes for a version from its section here.

## [Unreleased]

### Added

- Slides: an empty place shows the words of its template, for example
  "Topic of the lesson", in the look that your text gets. A place for a
  picture, a table or a chart has a button that adds it, and the picture
  fills the place.
- Slides: the list for a new slide shows the layouts of the file as small
  pictures. "New slide" takes the layout of the slide before it.
- Slides: the frame of an open text box has handles, so the box can get
  another size while you type.

### Changed

- Slides: one click on words or on an empty text place puts the cursor
  there. Drag the frame of a text box to move it while you type.
- The names and the order of the tools are those of Voffice on Android,
  for example "Track changes", "Pivot table", "Freeze", "Redact" and
  "Rotate right".

### Fixed

- Slides: in a file made from a template, a click on an empty text place
  did nothing, and no text could go into it.
- PDF: after "Redact" the words that no black box touches can still be
  selected and searched. The page was only a picture before.
- A new letter, meeting notes, a report and a proposal have the date of
  today, and TODAY in a sheet follows the clock of your place.

## [0.5.1] - 2026-12-28

### Added

- Spell check in documents and slides, with the dictionaries of the
  system and a list of your own words. F7 shows all wrong words.
- Presenter view (Alt+F5): the notes, the next slide and the time, on
  one screen or on two.
- PDF: remove a part of a page for good. The page becomes a picture, so
  nobody can get the words back.
- Letters to many people from a sheet or a CSV file, as one document or
  as one file for each person.
- Equations in documents, written as in LaTeX, with a preview.
- "Pages from paper": photos or a scanner become a straight, clean PDF.
  With Tesseract one can search the text.
- Files on other computers go back there at each save. Voffice asks when
  somebody else changed them.
- Help (F1), and more settings: language, spelling, slide show and the
  first size of the pages.
- All texts of the program are in German, Spanish, French, Hindi,
  Indonesian and Brazilian Portuguese.
- Sheets: charts can move and change size.
- Slides: choose a layout from small pictures.
- Slides: "Notes for the speaker" in the menu "Slide" shows and hides
  the notes.
- Source tarball in releases: `voffice-VERSION.tar.gz`, made by
  `packaging/build-tarball.sh`, with the voffice-core submodule
  inside it and a SHA-256 checksum next to it. It builds without
  git: unpack, then `cargo build --release`. The check at the end of
  the script no longer stops a good tarball.
- Arch Linux package (x86_64): `packaging/arch/PKGBUILD` and
  `packaging/build-arch.sh`. The release workflow builds it from the
  source tarball, installs it in a clean Arch container and opens one
  file of each type.
- Fonts that a file carries: presentations (.pptx, .odp), OpenDocument
  text and sheets now show their own fonts, as Word files did, on the
  screen, on paper and in a PDF. An .odt file keeps them in a save.
- Carlito, Caladea and the Liberation fonts come with the program, so
  that files made with Calibri, Cambria, Arial, Times New Roman or
  Courier New keep their line breaks on a computer without these fonts.
- Hidden text of Word, OpenDocument and RTF files stays hidden. "Hidden
  text" and "Show hidden text" are in the menu for more text formats.
- Macros stay in a file: .docm, .xlsm and .pptm files can be saved in
  their own format with their macros. Voffice does not run macros.
- Recorded changes over whole paragraphs and in table cells, and in
  .odt files. An .odt file keeps its recorded changes in a save.
- Content controls of Word files show their cells and rows, and a save
  keeps them.
- `--password-file FILE` for `--convert-to`: other users of the computer
  cannot see the password. With `-` it comes from the standard input.

### Changed

- A blank presentation is one title slide with empty boxes, without
  example words.
- A page takes the width of a narrow window until you pick a zoom.
- A row of tools that is wider than the window shows an arrow at each
  end that has more.
- Every package is built, installed and started in the same way before a
  release, and all of them from one commit. The tools for the AppImage
  have a fixed version and a checksum.

### Fixed

- The AppImage starts on Wayland and uses the look of Voffice on each
  desktop. It used X11 before, so the controls were much too large when
  GDK_SCALE was set (Omarchy), and it took colours and dialogs from
  GTK_THEME. When a start on Wayland fails, the next start uses X11.
- Sheets: the square at the corner of the selection fills down and to
  the side in one drag. It filled in one direction only before.
- A file that was cut off, for example by a bad download, says that it
  is damaged and asks for a new name at a save. Voffice opened it with
  no warning before.
- Cells that go from a sheet into a document or another program are a
  table with colours, not only words. A document no longer pastes its
  own older copy after a copy in a sheet or a presentation.
- The spell check leaves words in a script that no dictionary has, for
  example Hindi words when only English is there.
- A saved .odt file keeps the space between a bulleted and a numbered
  list.
- Shortcuts that did nothing work: subscript is now Ctrl+Shift+B, and
  Ctrl+G and Ctrl+Shift+G group and ungroup objects on a slide.
- The templates on the page "New" stand beside one another. They were
  one very wide card to a line before.
- Letters from a mail merge and text from scanned pages ask before they
  close without a save.
- Dialogs for files start in the folder of the document.
- Windows fit in a half or a quarter of a small screen. The content was
  cut at the right side before.
- A file whose name is not UTF-8 opens. It stopped the program before.
- `--convert-to` names what the new format cannot keep, also when the
  format changes (macros, pivot tables, comment replies and more) and
  when only one sheet goes into a .csv file. Two files with the same
  name no longer replace each other, and an unknown option is an error
  in any place.
- An empty .txt, .md or .csv file opens as an empty document.
- The word count does not take the point in 3.14 for the end of a
  sentence.
- Password: a file saved in a format that holds a password keeps it.
- OpenDocument text: fields, indexes, ruby text and text in shapes
  show, and fields stay fields in a save.
- Many formulas give the same results as in LibreOffice.
- No numbers beside the lines of a document that does not ask for
  them. Files that LibreOffice wrote showed them on every line.
- Word and OpenDocument text looks as in LibreOffice: headers and
  footers with logos, right tab stops and lines; lists with the
  numbers, marks and indents of the file; table lines, cell space and
  row heights; small pictures in their size; exact line heights.
  A table row that is too high goes on on the next page between two
  lines. A save as .docx or .odt keeps all of this.
- Text that a file hides stays hidden.
- "Save automatically" saves some minutes after the first change. A
  person who never stopped typing had no automatic save before.
- Adding, deleting, renaming and moving a sheet, and bold and the like
  for several cells, use the same steps as the other Voffice apps.

## [0.5.0] - 2026-12-25

### Added

- Desktop integration: opened and saved files go to the system recent
  list (GNOME Shell and the file chooser see them), clearing recents in
  Settings removes only Voffice files there, and the program is
  D-Bus activatable. A warning shows when LibreOffice or Microsoft
  Office has the same file open (their lock files).
- More accessible names and roles: translated canvas labels, named
  entries and folio controls, decorative drawings hidden from screen
  readers.
- GitHub releases: pushing a `v*` tag builds every package with
  SHA-256 checksums and publishes them as a release: `.deb` for amd64
  and arm64, `.rpm` for x86_64 and aarch64, AppImage for x86_64 and
  aarch64, and a Flatpak bundle.
- Flatpak manifest (`packaging/flatpak/`) on the GNOME 49 runtime, with
  an offline cargo build.
- RPM spec and build script (`packaging/voffice.spec`,
  `packaging/build-rpm.sh`) for Fedora and other RPM systems, an
  AppImage build script (`packaging/build-appimage.sh`, linuxdeploy
  with the GTK plugin), and an experimental Snap package
  (`snap/snapcraft.yaml`, not in releases yet). All package scripts
  read the version from `Cargo.toml`.
- Interface languages: Hindi, German, Spanish, French, Brazilian
  Portuguese and Indonesian, from the catalogues in `po/`. The language
  follows the system locale; `VOFFICE_LANG` overrides it. Translations
  are machine-made and wait for native-speaker review.
- A man page, `voffice(1)`, installed by every package.
- AppStream bug tracker and help links in the metainfo, with
  screenshot entries ready for real captures (see
  `docs/screenshots/README.md`; no captures are committed yet).
- Headless conversion: `voffice --convert-to FORMAT [--out-dir DIR]
  [--password PW] [--overwrite] FILE...`, plus `--help` and `--version`,
  answered before GTK starts. Losses are named on the error output;
  exit codes are 0 (done), 1 (a file failed) and 2 (wrong command line).
- Settings: default save format per kind of file, your name for comments,
  automatic saving with its interval, and units (mm, cm, inches) used by
  the page setup.
- Check grammar and words (F7) in documents, using the core grammar
  checker and thesaurus. Spelling is not checked yet; the dialog says so.

## [0.1.0] - 2026-12-24

### Added

- The first version for Linux: a native GNOME program (Rust, GTK 4,
  libadwaita) that opens, edits and saves documents, sheets, slides and
  PDF files, offline and with no account.
- Editors for word documents, sheets, slides (with slide show) and PDF
  files, plus a picture viewer, a library start window with recents,
  starred files and 17 templates.
- Save-loss warning before writing, atomic saves, crash recovery of
  unsaved work, external-change detection, print and export as PDF.
- Debian package built by `packaging/build-deb.sh`.

[Unreleased]: https://github.com/vishesh0x/voffice-linux/compare/v0.5.1...HEAD
[0.5.1]: https://github.com/vishesh0x/voffice-linux/releases/tag/v0.5.1
[0.5.0]: https://github.com/vishesh0x/voffice-linux/releases/tag/v0.5.0
[0.1.0]: https://github.com/vishesh0x/voffice-linux/releases/tag/v0.1.0
