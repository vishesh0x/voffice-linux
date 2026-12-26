//! The command line without windows: `--convert-to`, `--help`, `--version`.
//!
//! The rules are in voffice-core (`documents_core::file::convert`). Here are the disk and the messages. This crate has no
//! GTK in it, so converting works with no display, in scripts and in CI. The drawing crate makes a PDF, so it comes in as
//! a function.

use crate::{disk, Content, Problem};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub use documents_core::file::convert::{parse, Action, Convert, Secret, HELP};
use documents_core::file::convert::{convert, first_line, plain, target};

/// Exit codes: 0 done, 1 a file failed, 2 the command line is wrong.
pub const EXIT_OK: i32 = 0;
pub const EXIT_FAILED: i32 = 1;
pub const EXIT_USAGE: i32 = 2;

/// One converted file: where it went, and what the new format could not keep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Done {
    pub out: PathBuf,
    pub warnings: Vec<String>,
}

/// Makes the PDF bytes of a content, from its title and its file.
pub type Pdf<'a> = &'a dyn Fn(&mut Content, &str, &Path) -> Result<Vec<u8>, String>;

fn password(s: &Secret) -> Result<Option<String>, String> {
    match s {
        Secret::None => Ok(None),
        Secret::Text(t) => Ok(Some(t.clone())),
        Secret::File(p) => {
            let text = if p.as_os_str() == "-" { std::io::read_to_string(std::io::stdin()) } else { std::fs::read_to_string(p) };
            let text = text.map_err(|e| format!("The password in {} cannot be read: {e}", p.display()))?;
            Ok(Some(first_line(&text).to_string()))
        }
    }
}

/// Converts one file. Nothing is written when this returns an error, and an existing file is only replaced with
/// `overwrite`. `made` has the files of this run, which are never written over.
fn convert_one(input: &Path, c: &Convert, password: Option<&str>, made: &mut HashSet<PathBuf>, pdf: Pdf) -> Result<Done, String> {
    let (mut content, origin) = crate::open(input, password).map_err(|e| problem(&e))?;
    let out = target(input, c);
    let real = real(&out);
    if real == self::real(input) {
        return Err("the new file would be the file itself; pick another format or folder.".into());
    }
    if made.contains(&real) {
        return Err(format!("another file of this run is {} already; convert the two into different folders.", out.display()));
    }
    if out.exists() && !c.overwrite {
        return Err(format!("{} is already there; use --overwrite to write over it.", out.display()));
    }
    let (bytes, warnings) = convert(&mut content, &origin, &out, &c.format, &|c: &mut Content, t: &str| pdf(c, t, input))?;
    if let Some(d) = out.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("the folder {} cannot be made: {e}", d.display()))?;
    }
    disk::write(&out, &bytes).map_err(|e| problem(&e))?;
    made.insert(self::real(&out));
    Ok(Done { out, warnings })
}

/// Converts every input, saying each result and warning on the error output. Returns the exit code. One bad file does not
/// stop the others.
pub fn convert_all(c: &Convert, pdf: Pdf) -> i32 {
    let password = match password(&c.password) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{e}");
            return EXIT_USAGE;
        }
    };
    let mut code = EXIT_OK;
    let mut made = HashSet::new();
    for input in &c.inputs {
        match convert_one(input, c, password.as_deref(), &mut made, pdf) {
            Ok(done) => {
                for w in &done.warnings {
                    eprintln!("{}: warning: {w}", input.display());
                }
                eprintln!("{} -> {}", input.display(), done.out.display());
            }
            Err(e) => {
                eprintln!("{}: {e}", input.display());
                code = EXIT_FAILED;
            }
        }
    }
    code
}

fn problem(e: &Problem) -> String {
    match e {
        Problem::PasswordNeeded => "this file has a password; give it with --password-file.".into(),
        Problem::WrongPassword => "that password does not open this file.".into(),
        Problem::Message(_) => e.to_string(),
    }
}

/// The place of a file on the disk, also of one that is not there yet.
fn real(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| {
        let dir = p.parent().and_then(|d| std::fs::canonicalize(if d.as_os_str().is_empty() { Path::new(".") } else { d }).ok());
        match (dir, p.file_name()) {
            (Some(d), Some(n)) => d.join(n),
            _ => plain(&std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_pdf(_: &mut Content, _: &str, _: &Path) -> Result<Vec<u8>, String> {
        Err("no pdf here".into())
    }

    fn run(c: &Convert) -> i32 {
        convert_all(c, &no_pdf)
    }

    #[test]
    fn converts_a_text_file_and_refuses_to_write_over_it() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("note.txt");
        std::fs::write(&input, "Hello voffice.\n").unwrap();
        let c = Convert { format: "md".into(), inputs: vec![input.clone()], ..Default::default() };
        let out = dir.path().join("note.md");
        assert_eq!(run(&c), EXIT_OK);
        assert!(std::fs::read_to_string(&out).unwrap().contains("Hello voffice."));
        // Again without --overwrite: refused, and the file stays as it is.
        std::fs::write(&out, "Mine").unwrap();
        assert_eq!(run(&c), EXIT_FAILED);
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "Mine");
        assert_eq!(run(&Convert { overwrite: true, ..c.clone() }), EXIT_OK);
        // Onto itself: refused, also with --overwrite.
        assert_eq!(run(&Convert { format: "txt".into(), overwrite: true, ..c }), EXIT_FAILED);
        assert_eq!(std::fs::read_to_string(&input).unwrap(), "Hello voffice.\n");
    }

    #[test]
    fn two_files_with_one_name_do_not_replace_each_other() {
        let dir = tempfile::tempdir().unwrap();
        let inputs = ["a", "b"].map(|d| {
            std::fs::create_dir(dir.path().join(d)).unwrap();
            let p = dir.path().join(d).join("n.txt");
            std::fs::write(&p, format!("From {d}")).unwrap();
            p
        });
        let out = dir.path().join("out");
        let c = Convert { format: "md".into(), out_dir: Some(out.clone()), overwrite: true, inputs: inputs.to_vec(), ..Default::default() };
        assert_eq!(run(&c), EXIT_FAILED);
        assert!(std::fs::read_to_string(out.join("n.md")).unwrap().contains("From a"));
        // A second run may write over the first one.
        assert_eq!(run(&Convert { inputs: vec![inputs[1].clone()], ..c }), EXIT_OK);
    }

    #[test]
    fn a_password_comes_from_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("p");
        std::fs::write(&f, "one two\nthree\n").unwrap();
        assert_eq!(password(&Secret::File(f)).unwrap().as_deref(), Some("one two"));
        assert!(password(&Secret::File(dir.path().join("gone"))).is_err());
    }

    #[test]
    fn a_wrong_format_and_a_missing_file_are_errors() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("note.txt");
        std::fs::write(&input, "Hello.\n").unwrap();
        assert_eq!(run(&Convert { format: "xlsx".into(), inputs: vec![input], ..Default::default() }), EXIT_FAILED);
        assert_eq!(run(&Convert { format: "odt".into(), inputs: vec![dir.path().join("gone.docx")], ..Default::default() }), EXIT_FAILED);
    }
}
