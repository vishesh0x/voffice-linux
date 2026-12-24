//! Opens and saves files for the Voffice Linux app. All readers and writers are in voffice-core; this crate picks them
//! by format, keeps what a save needs (the original bytes, the text form, the password), checks what a save can lose,
//! and writes files so that a crash or a full disk cannot damage the old file.
//!
//! No GTK here, so everything can be tested without a display.

pub mod deck;
pub mod disk;
pub mod pdf;
pub mod recent;
pub mod word;
pub mod workbook;

use documents_core::error::{kind_of, ErrorKind};
use documents_core::{detect, office_crypto, office_logic, save_loss};
use std::path::{Path, PathBuf};

/// The kinds of window that Voffice has. Each kind has its own editor and its own colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    Word,
    Sheet,
    Slides,
    Pdf,
    Picture,
}

impl Family {
    /// The family of a format name that the core gives ("docx", "xlsx", ...).
    pub fn of(format: &str) -> Option<Family> {
        Some(match format {
            "docx" | "odt" | "rtf" | "doc" | "md" | "txt" | "html" | "epub" => Family::Word,
            "xlsx" | "ods" | "csv" | "xls" => Family::Sheet,
            "pptx" | "odp" | "ppt" => Family::Slides,
            "pdf" => Family::Pdf,
            "image" => Family::Picture,
            _ => return None,
        })
    }

    /// The family that a file name points to, without a look at the file (for lists).
    pub fn of_name(name: &str) -> Option<Family> {
        let ext = office_logic::format_ext(name);
        let base = office_logic::format_variant(&ext).unwrap_or(&ext);
        Family::of(base).or(match base {
            "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "tif" | "tiff" => Some(Family::Picture),
            _ => None,
        })
    }
}

/// Every extension that the Open dialog and the desktop file list.
pub const READABLE: &[&str] = &[
    "docx", "docm", "dotx", "dotm", "doc", "dot", "wps", "odt", "ott", "fodt", "rtf", "md", "markdown", "txt", "html", "htm", "xhtml", "epub",
    "xlsx", "xlsm", "xltx", "xltm", "xls", "xlt", "ods", "ots", "fods", "csv", "tsv",
    "pptx", "pptm", "potx", "potm", "ppsx", "ppsm", "ppt", "pps", "pot", "odp", "otp", "fodp",
    "pdf", "png", "jpg", "jpeg", "gif", "bmp", "webp", "tif", "tiff",
];

/// Why a file did not open or save. The text is for the person who reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// The file has a password and none was given.
    PasswordNeeded,
    WrongPassword,
    Message(String),
}

impl Problem {
    pub fn new(m: impl Into<String>) -> Problem {
        Problem::Message(m.into())
    }

    /// A core error text as a problem. The core gives readable sentences, so they are shown as they are.
    pub fn core(m: String) -> Problem {
        match kind_of(&m) {
            ErrorKind::PasswordRequired if !m.contains("DRM") => Problem::PasswordNeeded,
            ErrorKind::WrongPassword => Problem::WrongPassword,
            _ => Problem::Message(m),
        }
    }
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Problem::PasswordNeeded => "This file is protected with a password.",
            Problem::WrongPassword => "That password does not open this file.",
            Problem::Message(m) => m,
        })
    }
}

impl std::error::Error for Problem {}

/// Whole-file reads have a limit, as on Android, so that a very large file gives a message and does not fill the memory.
pub const MAX_BYTES: u64 = 1_000_000_000;

/// The content of an open file, in the core's own models.
pub enum Content {
    Word(Box<documents_core::doc::Doc>),
    Sheet(workbook::Workbook),
    Slides(deck::DeckFile),
    /// The (unlocked) bytes of the PDF; every PDF tool of the core takes bytes and gives bytes.
    Pdf(Vec<u8>),
    Picture(Vec<u8>),
}

impl Content {
    pub fn family(&self) -> Family {
        match self {
            Content::Word(_) => Family::Word,
            Content::Sheet(_) => Family::Sheet,
            Content::Slides(_) => Family::Slides,
            Content::Pdf(_) => Family::Pdf,
            Content::Picture(_) => Family::Picture,
        }
    }
}

/// What a save must know about the file that was opened.
#[derive(Clone, Default)]
pub struct Origin {
    /// Where the file is; None for a new file.
    pub path: Option<PathBuf>,
    /// The format as the core named it ("docx", "md", ...).
    pub format: String,
    /// The file as it was opened, without its password (for the check of what a save drops).
    pub original: std::sync::Arc<Vec<u8>>,
    /// The password that opened the file. A save in the same format protects the file with it again.
    pub password: Option<String>,
    /// Encoding, byte-order mark and line ends of a text file.
    pub text_form: i32,
    /// The state of the file on the disk after the last open or save, to see changes by other programs.
    pub stamp: Option<disk::Stamp>,
    /// Save must ask for a new name: an old format, a template, or a damaged file of which only a part was read.
    pub as_copy: bool,
    /// The file was damaged and the content is what could be read.
    pub damaged: bool,
}

impl Origin {
    pub fn new_file(format: &str) -> Origin {
        Origin { format: format.into(), ..Default::default() }
    }

    /// The name of the file without its folder, or None for a new file.
    pub fn file_name(&self) -> Option<String> {
        self.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned())
    }
}

/// Reads a file from the disk.
pub fn open(path: &Path, password: Option<&str>) -> Result<(Content, Origin), Problem> {
    let (bytes, stamp) = disk::read(path)?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (content, mut origin) = open_bytes(&name, bytes, password)?;
    origin.path = Some(path.to_path_buf());
    origin.stamp = Some(stamp);
    Ok((content, origin))
}

/// Reads a file from its bytes; `name` is only a hint for the format.
pub fn open_bytes(name: &str, bytes: Vec<u8>, password: Option<&str>) -> Result<(Content, Origin), Problem> {
    if bytes.is_empty() {
        return Err(Problem::new("This file is empty."));
    }
    let mut used = None;
    let bytes = if office_crypto::is_encrypted_package(&bytes) {
        let p = password.filter(|p| !p.is_empty()).ok_or(Problem::PasswordNeeded)?;
        used = Some(p.to_string());
        office_crypto::decrypt(&bytes, p).map_err(Problem::core)?
    } else {
        bytes
    };
    let format = detect::detect_format_bytes(name, &bytes);
    let unsupported = || Problem::new("Voffice cannot open this type of file.");
    let family = Family::of(&format).ok_or_else(unsupported)?;
    let mut origin = Origin {
        as_copy: office_logic::format_opens_as_copy(name, &format) && !matches!(family, Family::Pdf | Family::Picture),
        format,
        ..Default::default()
    };
    let content = match family {
        Family::Word => {
            let doc = word::read(&bytes, &origin.format)?;
            origin.damaged = doc.damaged;
            if matches!(origin.format.as_str(), "txt" | "md") {
                origin.text_form = office_logic::text_form(&bytes);
            }
            Content::Word(Box::new(doc))
        }
        Family::Sheet => Content::Sheet(workbook::Workbook::read(&bytes, &origin.format)?),
        Family::Slides => Content::Slides(deck::DeckFile::read(&bytes, &origin.format)?),
        Family::Pdf => {
            let (plain, pw) = pdf::unlock(&bytes, password)?;
            used = pw;
            origin.original = std::sync::Arc::new(plain.clone());
            origin.password = used;
            return Ok((Content::Pdf(plain), origin));
        }
        Family::Picture => Content::Picture(bytes.clone()),
    };
    origin.as_copy |= origin.damaged;
    origin.original = std::sync::Arc::new(bytes);
    origin.password = used;
    Ok((content, origin))
}

/// The bytes for a save, and what they do not keep from the file that was opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    pub bytes: Vec<u8>,
    /// The file without its password, when `bytes` has one.
    pub plain: Option<Vec<u8>>,
    pub losses: Vec<save_loss::Loss>,
}

/// The content in the format that `name` asks for, checked against the original file. Writes nothing.
///
/// A save in the same package format goes through the core's save-loss report, which also puts parts back that the
/// writer does not know. A file that was opened with a password is protected again when its new format can hold one.
pub fn prepare(content: &mut Content, origin: &Origin, name: &str) -> Result<Prepared, Problem> {
    let ext = office_logic::format_ext(name);
    let saved = match content {
        Content::Word(d) => word::write(d, &origin.format, origin.text_form, name)?,
        Content::Sheet(w) => w.write(name)?,
        Content::Slides(d) => d.write(name)?,
        Content::Pdf(b) => match &origin.password {
            Some(p) => {
                let bytes = documents_core::pdf::protect(b, p).map_err(Problem::core)?;
                return Ok(Prepared { bytes, plain: Some(b.clone()), losses: Vec::new() });
            }
            None => b.clone(),
        },
        Content::Picture(b) => b.clone(),
    };
    if saved.is_empty() {
        // A writer that fails gives no bytes. An empty file must never go over a good one.
        return Err(Problem::new("Voffice could not make the file. Your changes are still open and nothing was written."));
    }
    let mut out = Prepared { bytes: saved, plain: None, losses: Vec::new() };
    let kind = save_loss::PkgKind::from_name(name);
    let same = kind.is_some() && kind == save_loss::PkgKind::from_name(&origin.format);
    if let (true, Some(kind), false) = (same, kind, origin.original.is_empty()) {
        let r = save_loss::report(kind, &origin.original, out.bytes);
        out = Prepared { bytes: r.bytes, plain: None, losses: r.losses };
    }
    if let (Some(p), true) = (&origin.password, matches!(ext.as_str(), "docx" | "xlsx" | "pptx")) {
        let locked = office_crypto::encrypt(&out.bytes, p).map_err(Problem::core)?;
        out.plain = Some(std::mem::replace(&mut out.bytes, locked));
    }
    Ok(out)
}

/// Whether a save under this name would drop the password that the file has now.
pub fn drops_password(origin: &Origin, name: &str) -> bool {
    origin.password.is_some() && !matches!(office_logic::format_ext(name).as_str(), "docx" | "xlsx" | "pptx" | "pdf")
}

/// The words for one kind of content that a save drops. The names are the same as in the Android and Mac apps.
pub fn loss_name(id: &str) -> String {
    match id {
        "macros" => "Macros",
        "custom_xml" => "Custom XML data",
        "custom_properties" | "document_properties" => "Document properties",
        "embedded_objects" => "Embedded objects",
        "smartart" => "SmartArt graphics",
        "charts" => "Charts that Voffice cannot show",
        "form_controls" | "forms" => "Form controls",
        "digital_signatures" => "Digital signatures",
        "pivot_tables" => "Pivot tables",
        "excel_tables" => "Excel tables",
        "threaded_comments" => "Comment replies",
        "external_links" => "Links to other workbooks",
        "slicers" => "Slicers and timelines",
        "data_connections" => "Data connections and queries",
        "print_setup" => "Print settings",
        "shapes" | "text_boxes" => "Shapes and text boxes",
        "glossary" => "Building blocks",
        "equations" => "Equations (they stay as text)",
        "content_controls" => "Content controls",
        "fields" => "Fields",
        "headers_footers" => "Headers and footers for first or even pages",
        "database_ranges" => "Database ranges",
        "sections" => "Sections",
        "indexes" => "Indexes and bibliographies",
        other => return other.replace('_', " "),
    }
    .into()
}

/// The list for the save dialog: at most `limit` lines, then "and 3 more".
pub fn loss_lines(losses: &[save_loss::Loss], limit: usize) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    for l in losses {
        let name = loss_name(l.id);
        if names.contains(&name) {
            continue;
        }
        let lost = l.before.saturating_sub(l.after);
        lines.push(if l.before > 1 { format!("{name} ({lost})") } else { name.clone() });
        names.push(name);
    }
    if lines.len() > limit {
        let rest = lines.len() - limit;
        lines.truncate(limit);
        lines.push(format!("and {rest} more"));
    }
    lines
}

/// The formats that Save As offers for a family: (extension, name).
pub fn writable(family: Family) -> &'static [(&'static str, &'static str)] {
    match family {
        Family::Word => &[
            ("docx", "Word document"),
            ("odt", "OpenDocument text"),
            ("rtf", "Rich text"),
            ("md", "Markdown"),
            ("txt", "Plain text"),
            ("html", "Web page"),
            ("epub", "EPUB book"),
        ],
        Family::Sheet => &[("xlsx", "Excel workbook"), ("ods", "OpenDocument spreadsheet"), ("csv", "CSV, the current sheet only")],
        Family::Slides => &[("pptx", "PowerPoint presentation"), ("odp", "OpenDocument presentation")],
        Family::Pdf => &[("pdf", "PDF document")],
        Family::Picture => &[],
    }
}

/// The extension for a save of this file when the user gives none: the file's own when Voffice can write it, else the
/// main one of its family.
pub fn default_ext(family: Family, format: &str) -> &'static str {
    let all = writable(family);
    all.iter().find(|(e, _)| *e == format && *e != "epub").or(all.first()).map_or("", |(e, _)| e)
}
