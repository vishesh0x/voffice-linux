//! Opens every fixture of the core, saves it, and opens the result.

use documents_core::doc::Doc;
use std::path::{Path, PathBuf};
use voffice_files::{disk, open, open_bytes, prepare, recent::Recent, Content, Family, Origin, Problem};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../core/rust/core/tests/fixtures")
}

fn all(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() { all(&p, out) } else { out.push(p) }
    }
}

fn text(d: &Doc) -> String {
    d.paras.iter().map(|p| p.text()).collect::<Vec<_>>().join("\n")
}

#[test]
fn every_fixture_opens_or_gives_a_sentence_and_saves_again() {
    let mut files = Vec::new();
    all(&fixtures(), &mut files);
    let mut opened = 0;
    for p in files {
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        match open(&p, None) {
            Ok((mut c, o)) => {
                opened += 1;
                let family = c.family();
                if family == Family::Picture {
                    continue;
                }
                for (ext, _) in voffice_files::writable(family) {
                    let out = prepare(&mut c, &o, &format!("x.{ext}")).unwrap_or_else(|e| panic!("{name} to {ext}: {e}"));
                    let (again, _) = open_bytes(&format!("x.{ext}"), out.bytes, None).unwrap_or_else(|e| panic!("{name} as {ext} does not open: {e}"));
                    assert_eq!(again.family(), family, "{name} as {ext}");
                    if let (Content::Word(a), Content::Word(b), "docx" | "odt") = (&c, &again, *ext) {
                        // docx keeps the marks of tracked changes; odt accepts them.
                        let a = if *ext == "docx" { text(a) } else { text(&a.accepted()) };
                        let count = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).count();
                        assert_eq!(count(&a), count(&text(b)), "{name} as {ext} lost text");
                    }
                }
            }
            Err(Problem::Message(m)) => assert!(!m.is_empty(), "{name}"),
            Err(_) => {}
        }
    }
    assert!(opened > 20, "only {opened} fixtures opened");
}

#[test]
fn a_password_opens_the_file_and_stays_on_it() {
    let p = fixtures().join("encrypted/agile-report.docx");
    let pw = "Voffice-pässword 1";
    assert_eq!(open(&p, None).err(), Some(Problem::PasswordNeeded));
    assert_eq!(open(&p, Some("no")).err(), Some(Problem::WrongPassword));
    let (mut c, o) = open(&p, Some(pw)).unwrap();
    let out = prepare(&mut c, &o, "agile-report.docx").unwrap();
    assert_eq!(open_bytes("a.docx", out.bytes.clone(), None).err(), Some(Problem::PasswordNeeded));
    assert!(open_bytes("a.docx", out.bytes, Some(pw)).is_ok());
    assert!(voffice_files::drops_password(&o, "a.odt") && !voffice_files::drops_password(&o, "a.docx"));
}

#[test]
fn templates_save_and_open() {
    use documents_core::office_more as t;
    for id in t::template_doc_ids() {
        let mut c = Content::Word(Box::new(voffice_files::word::template(&id)));
        let b = prepare(&mut c, &Origin::new_file("docx"), "a.docx").unwrap().bytes;
        assert!(open_bytes("a.docx", b, None).is_ok(), "{id}");
    }
    for id in t::template_sheet_ids() {
        let mut c = Content::Sheet(voffice_files::workbook::Workbook::template(&id));
        let b = prepare(&mut c, &Origin::new_file("xlsx"), "a.xlsx").unwrap().bytes;
        assert!(open_bytes("a.xlsx", b, None).is_ok(), "{id}");
    }
    for id in t::template_deck_ids() {
        let mut d = voffice_files::deck::DeckFile::template(&id).unwrap();
        assert_eq!(d.deck().slides.len(), t::template_deck(&id).0.len(), "{id}");
        let first = &d.deck().slides[0];
        assert!(first.shapes.iter().any(|s| s.lines.iter().any(|l| !l.text.is_empty())), "{id}: the first slide has no text");
        let b = prepare(&mut Content::Slides(d), &Origin::new_file("pptx"), "a.pptx").unwrap().bytes;
        assert!(open_bytes("a.pptx", b, None).is_ok(), "{id}");
    }
}

#[test]
fn a_save_replaces_the_whole_file_and_keeps_its_permissions_and_links() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("a.txt");
    std::fs::write(&p, "old").unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o640)).unwrap();
    let link = d.path().join("link.txt");
    std::os::unix::fs::symlink(&p, &link).unwrap();
    let (_, before) = disk::read(&p).unwrap();
    let stamp = disk::write(&link, b"new text").unwrap();
    assert_eq!(std::fs::read(&p).unwrap(), b"new text");
    assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o640);
    assert!(disk::changed_since(&p, &before));
    assert!(!disk::changed_since(&p, &stamp));
    // Nothing is left next to the file.
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 2);
    // A file that another program changed is seen, and one with only a new date is not.
    std::fs::write(&p, "new text").unwrap();
    assert!(!disk::changed_since(&p, &stamp));
    std::fs::write(&p, "other").unwrap();
    assert!(disk::changed_since(&p, &stamp));
}

#[test]
fn a_failed_save_leaves_the_old_file() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("folder");
    std::fs::create_dir(&p).unwrap();
    std::fs::write(p.join("x"), "1").unwrap();
    // The target is a folder: the rename fails, and no temporary file stays.
    assert!(disk::write(&p, b"data").is_err());
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1);
    assert!(disk::write(&d.path().join("no/such/a.txt"), b"x").is_err());
}

#[test]
fn a_sheet_rename_moves_the_formulas() {
    use voffice_files::workbook::Workbook;
    let mut w = Workbook::template("blank");
    w.add_sheet();
    assert_eq!(w.current, 1);
    w.book.set_cells(0, [(0, 0, "5".to_string())]);
    w.book.set_cells(1, [(0, 0, "=Sheet1!A1*2".to_string())]);
    assert_eq!(w.shown(1, 0, 0), "10");
    assert!(w.rename_sheet(0, "My data"));
    assert_eq!(w.shown(1, 0, 0), "10");
    assert!(!w.rename_sheet(1, "my data"));
    // The CSV of the second sheet holds the value that comes from the first one.
    assert_eq!(String::from_utf8(w.write("a.csv").unwrap()).unwrap().trim(), "10");
    assert!(w.delete_sheet(1) && !w.delete_sheet(0));
}

#[test]
fn recent_files_keep_their_star_and_order() {
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("s/recent");
    let mut r = Recent::load_from(f.clone());
    r.add(Path::new("/a/one.docx"), 10);
    r.add(Path::new("/a/new\nline.xlsx"), 20);
    r.star(Path::new("/a/one.docx"), true);
    r.add(Path::new("/a/one.docx"), 30);
    let again = Recent::load_from(f);
    assert_eq!(again.entries.len(), 2);
    assert_eq!(again.entries[0].path, Path::new("/a/one.docx"));
    assert!(again.entries[0].starred);
    assert_eq!(again.entries[1].path, Path::new("/a/new\nline.xlsx"));
}
