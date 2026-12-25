//! Headless command line: `--convert-to`, `--help`, `--version`.
//!
//! This lives in the files crate, not the app crate, so it has no GTK in it:
//! `main` asks here first and only starts GTK when the answer is
//! [`Action::Gui`]. Converting therefore works with no display, in scripts
//! and in CI. The one thing this crate cannot make is a PDF (that needs the
//! drawing crate), so [`convert_one`] takes a callback for that target.

use crate::{disk, Content, Family, Problem};
use std::path::{Path, PathBuf};

/// What the command line asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Help,
    Version,
    Convert(Convert),
    /// Nothing headless was asked; start the program. The arguments are the
    /// files to open, as before.
    Gui,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Convert {
    /// Target extension, lower case, no dot: "odt", "pdf", ...
    pub format: String,
    pub out_dir: Option<PathBuf>,
    pub password: Option<String>,
    pub overwrite: bool,
    pub inputs: Vec<PathBuf>,
}

/// Exit codes: 0 done, 1 a file failed, 2 the command line is wrong.
pub const EXIT_OK: i32 = 0;
pub const EXIT_FAILED: i32 = 1;
pub const EXIT_USAGE: i32 = 2;

pub const HELP: &str = "\
Voffice: documents, sheets, slides and PDF files, offline.

Use:
  voffice [FILE...]                  open files in windows
  voffice --convert-to FORMAT [OPTION...] FILE...
                                     convert files, with no window

Options for converting:
  --convert-to FORMAT   the format to write: docx odt rtf md txt html epub
                        xlsx ods csv pptx odp pdf (what fits the file)
  --out-dir DIR         write the new files in DIR (default: next to each file)
  --password PASSWORD   password of the files to open; a save in docx, xlsx,
                        pptx or pdf keeps it
  --overwrite           write over a file that is already there
  -h, --help            show this text
  -V, --version         show the version

The new file keeps the name of the old one, with the new ending. A file that
is already there is not written over without --overwrite, and a file is never
written over itself. Parts of a file that the new format cannot keep are
named on the error output; the conversion still happens.

Exit codes: 0 all files converted, 1 a file failed, 2 wrong command line.
";

/// Reads the arguments (without the program name). Only the headless options
/// are taken here; anything else is left for the windows, so file names and
/// GTK options keep working as before. A wrong headless option is an error
/// with the text to show.
pub fn parse(args: &[String]) -> Result<Action, String> {
    let mut format: Option<String> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut password: Option<String> = None;
    let mut overwrite = false;
    let mut inputs: Vec<PathBuf> = Vec::new();
    let mut headless = false;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        let (flag, inline) = match a.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(v.to_string())),
            _ => (a.as_str(), None),
        };
        let mut value = |name: &str| -> Result<String, String> {
            if let Some(v) = &inline {
                return Ok(v.clone());
            }
            i += 1;
            args.get(i).cloned().ok_or_else(|| format!("{name} needs a value.\n\n{HELP}"))
        };
        match flag {
            "-h" | "--help" => return Ok(Action::Help),
            "-V" | "--version" => return Ok(Action::Version),
            "--convert-to" => {
                headless = true;
                format = Some(value("--convert-to")?.trim().trim_start_matches('.').to_lowercase());
            }
            "--out-dir" => {
                headless = true;
                out_dir = Some(PathBuf::from(value("--out-dir")?));
            }
            "--password" => {
                headless = true;
                password = Some(value("--password")?);
            }
            "--overwrite" => {
                headless = true;
                overwrite = true;
            }
            "--" => {
                inputs.extend(args[i + 1..].iter().map(PathBuf::from));
                break;
            }
            _ if headless && flag.starts_with('-') && flag.len() > 1 => {
                return Err(format!("Voffice does not know the option {flag}.\n\n{HELP}"));
            }
            _ => inputs.push(PathBuf::from(a)),
        }
        i += 1;
    }
    if !headless {
        return Ok(Action::Gui);
    }
    let Some(format) = format else {
        return Err(format!("--convert-to FORMAT is missing.\n\n{HELP}"));
    };
    if format.is_empty() || !known_format(&format) {
        return Err(format!("Voffice cannot write .{format} files. The formats are in the help text.\n\n{HELP}"));
    }
    if inputs.is_empty() {
        return Err(format!("No file to convert.\n\n{HELP}"));
    }
    Ok(Action::Convert(Convert { format, out_dir, password, overwrite, inputs }))
}

/// Every target `--convert-to` accepts, for some kind of file.
fn known_format(format: &str) -> bool {
    format == "pdf" || [Family::Word, Family::Sheet, Family::Slides, Family::Pdf].iter().any(|f| crate::writable(*f).iter().any(|(e, _)| *e == format))
}

/// One converted file: where it went, and what the new format could not keep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Done {
    pub out: PathBuf,
    pub warnings: Vec<String>,
}

/// Converts one file. `pdf` makes PDF bytes from the content (the drawing
/// crate in the app); it is only called for `--convert-to pdf` from a
/// document, sheet or deck. Nothing is written when this returns an error,
/// and an existing file is only replaced with `overwrite`.
pub fn convert_one(input: &Path, c: &Convert, pdf: &dyn Fn(&mut Content, &str) -> Result<Vec<u8>, String>) -> Result<Done, String> {
    let (mut content, origin) = crate::open(input, c.password.as_deref()).map_err(|e| problem(input, &e))?;
    let family = content.family();
    let to_pdf = c.format == "pdf" && family != Family::Pdf;
    if !to_pdf && !crate::writable(family).iter().any(|(e, _)| *e == c.format) {
        let fits: Vec<&str> = crate::writable(family).iter().map(|(e, _)| *e).collect();
        return Err(format!("{}: this file cannot become .{}; it can become {}.", input.display(), c.format, fits.join(", ")));
    }
    let stem = input.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
    let dir = c.out_dir.clone().or_else(|| input.parent().map(Path::to_path_buf)).unwrap_or_else(|| PathBuf::from("."));
    let out = dir.join(format!("{stem}.{}", c.format));
    if same_file(input, &out) {
        return Err(format!("{}: the new file would be the file itself; pick another format or folder.", input.display()));
    }
    if out.exists() && !c.overwrite {
        return Err(format!("{}: {} is already there; use --overwrite to write over it.", input.display(), out.display()));
    }
    let mut warnings = Vec::new();
    if origin.damaged {
        warnings.push("the file is damaged; only what could be read was converted".into());
    }
    let bytes = if to_pdf {
        if origin.password.is_some() {
            warnings.push("the PDF has no password".into());
        }
        pdf(&mut content, &stem).map_err(|e| format!("{}: {e}", input.display()))?
    } else {
        let name = format!("{stem}.{}", c.format);
        if crate::drops_password(&origin, &name) {
            warnings.push("the new file has no password".into());
        }
        let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| crate::prepare(&mut content, &origin, &name)))
            .unwrap_or_else(|_| Err(Problem::new("Voffice could not make the file.")))
            .map_err(|e| problem(input, &e))?;
        for line in crate::loss_lines(&made.losses, 8) {
            warnings.push(format!("not kept: {line}"));
        }
        made.bytes
    };
    if let Some(d) = out.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: the folder {} cannot be made: {e}", input.display(), d.display()))?;
    }
    disk::write(&out, &bytes).map_err(|e| problem(&out, &e))?;
    Ok(Done { out, warnings })
}

/// Converts every input, saying each result and warning on the error output.
/// Returns the exit code. One bad file does not stop the others.
pub fn convert_all(c: &Convert, pdf: &dyn Fn(&mut Content, &str) -> Result<Vec<u8>, String>) -> i32 {
    let mut code = EXIT_OK;
    for input in &c.inputs {
        match convert_one(input, c, pdf) {
            Ok(done) => {
                for w in &done.warnings {
                    eprintln!("{}: warning: {w}", input.display());
                }
                eprintln!("{} -> {}", input.display(), done.out.display());
            }
            Err(e) => {
                eprintln!("{e}");
                code = EXIT_FAILED;
            }
        }
    }
    code
}

fn problem(path: &Path, e: &Problem) -> String {
    match e {
        Problem::PasswordNeeded => format!("{}: this file has a password; give it with --password.", path.display()),
        Problem::WrongPassword => format!("{}: that password does not open this file.", path.display()),
        Problem::Message(_) => format!("{}: {e}", path.display()),
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| {
        let abs = if p.is_absolute() { p.to_path_buf() } else { std::env::current_dir().unwrap_or_default().join(p) };
        // Normalise "." and ".." without touching the disk.
        let mut out = PathBuf::new();
        for part in abs.components() {
            match part {
                std::path::Component::ParentDir => {
                    out.pop();
                }
                std::path::Component::CurDir => {}
                other => out.push(other),
            }
        }
        out
    });
    real(a) == real(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses() {
        assert_eq!(parse(&args(&[])).unwrap(), Action::Gui);
        assert_eq!(parse(&args(&["a.docx"])).unwrap(), Action::Gui);
        assert_eq!(parse(&args(&["--help"])).unwrap(), Action::Help);
        assert_eq!(parse(&args(&["-V"])).unwrap(), Action::Version);
        let Action::Convert(c) = parse(&args(&["--convert-to", ".ODT", "--out-dir=/tmp/x", "--overwrite", "a.docx", "b.docx"])).unwrap() else { panic!("convert") };
        assert_eq!(c.format, "odt");
        assert_eq!(c.out_dir.as_deref(), Some(Path::new("/tmp/x")));
        assert!(c.overwrite);
        assert_eq!(c.inputs.len(), 2);
        assert!(parse(&args(&["--convert-to", "odt"])).is_err());
        assert!(parse(&args(&["--convert-to", "xyz", "a.docx"])).is_err());
        assert!(parse(&args(&["--convert-to"])).is_err());
        assert!(parse(&args(&["--out-dir", "/tmp", "a.docx"])).is_err());
        assert!(parse(&args(&["--convert-to", "odt", "--bogus", "a.docx"])).is_err());
    }

    #[test]
    fn converts_a_text_file_and_refuses_to_clobber() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("note.txt");
        std::fs::write(&input, "Hello voffice.\n").unwrap();
        let no_pdf = |_: &mut Content, _: &str| Err("no pdf here".into());
        let c = Convert { format: "md".into(), out_dir: None, password: None, overwrite: false, inputs: vec![input.clone()] };
        let done = convert_one(&input, &c, &no_pdf).unwrap();
        assert_eq!(done.out, dir.path().join("note.md"));
        assert!(std::fs::read_to_string(&done.out).unwrap().contains("Hello voffice."));
        // Again without --overwrite: refused, file untouched.
        assert!(convert_one(&input, &c, &no_pdf).is_err());
        let c2 = Convert { overwrite: true, ..c.clone() };
        assert!(convert_one(&input, &c2, &no_pdf).is_ok());
        // Onto itself: refused even with --overwrite.
        let c3 = Convert { format: "txt".into(), overwrite: true, ..c };
        assert!(convert_one(&input, &c3, &no_pdf).is_err());
    }

    #[test]
    fn wrong_family_and_missing_file_are_errors() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("note.txt");
        std::fs::write(&input, "Hello.\n").unwrap();
        let no_pdf = |_: &mut Content, _: &str| Err("no pdf here".into());
        let c = Convert { format: "xlsx".into(), out_dir: None, password: None, overwrite: false, inputs: vec![] };
        assert!(convert_one(&input, &c, &no_pdf).is_err());
        assert!(convert_one(&dir.path().join("gone.docx"), &c, &no_pdf).is_err());
    }
}
