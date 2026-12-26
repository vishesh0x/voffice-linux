//! The Hunspell dictionaries on this computer, and the file with the person's own words.

use crate::disk;
use std::fs;
use std::path::{Path, PathBuf};

/// A dictionary: two files with the same name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dictionary {
    /// The language, as in `en_US`.
    pub code: String,
    pub aff: PathBuf,
    pub dic: PathBuf,
}

/// A larger file is no dictionary.
const MAX: u64 = 64 * 1024 * 1024;

fn home(var: &str, or: &str) -> Option<PathBuf> {
    std::env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(or)))
}

/// Where the person can put dictionaries.
pub fn own_dir() -> Option<PathBuf> {
    home("XDG_DATA_HOME", ".local/share").map(|d| d.join("hunspell"))
}

/// The folders with dictionaries, the first ones first: those of the person, those of the program that Hunspell uses, those of
/// the system, and those of LibreOffice.
fn folders() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = own_dir().into_iter().collect();
    // In a sandbox XDG_DATA_HOME is another folder.
    out.extend(std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share/hunspell")));
    out.extend(std::env::var_os("DICPATH").iter().flat_map(std::env::split_paths));
    let shared = std::env::var_os("XDG_DATA_DIRS").unwrap_or_default();
    let shared = std::env::split_paths(&shared).filter(|p| p.is_absolute()).chain(["/usr/local/share", "/usr/share", "/app/share", "/run/host/usr/share"].map(PathBuf::from));
    for d in shared {
        out.extend(["hunspell", "myspell", "myspell/dicts"].map(|k| d.join(k)));
    }
    for d in ["/usr/lib/libreoffice/share/extensions", "/usr/lib64/libreoffice/share/extensions", "/usr/share/libreoffice/share/extensions", "/opt/libreoffice/share/extensions"] {
        let mut l: Vec<PathBuf> = fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("dict-"))).collect();
        l.sort();
        out.extend(l);
    }
    out
}

fn in_folders(folders: &[PathBuf]) -> Vec<Dictionary> {
    let mut out: Vec<Dictionary> = Vec::new();
    for d in folders {
        let mut l: Vec<PathBuf> = fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "dic")).collect();
        l.sort();
        for dic in l {
            let aff = dic.with_extension("aff");
            let Some(code) = dic.file_stem().and_then(|s| s.to_str()).map(|s| s.replace('-', "_")) else { continue };
            // hyph_en_US breaks lines and th_en_US has other words; both are no spelling.
            if code.starts_with("hyph") || code.starts_with("th_") && dic.with_extension("idx").exists() || !aff.is_file() || out.iter().any(|o| o.code == code) {
                continue;
            }
            out.push(Dictionary { code, aff, dic });
        }
    }
    out.sort_by(|a, b| a.code.cmp(&b.code));
    out
}

/// All dictionaries on this computer, one for each language.
pub fn list() -> Vec<Dictionary> {
    in_folders(&folders())
}

impl Dictionary {
    /// The bytes of the .aff file and of the .dic file.
    pub fn read(&self) -> std::io::Result<(Vec<u8>, Vec<u8>)> {
        let one = |p: &Path| {
            if fs::metadata(p)?.len() > MAX {
                return Err(std::io::Error::other("the file is too large"));
            }
            fs::read(p)
        };
        Ok((one(&self.aff)?, one(&self.dic)?))
    }
}

fn words_file() -> Option<PathBuf> {
    home("XDG_CONFIG_HOME", ".config").map(|d| d.join("voffice/words.txt"))
}

/// The words that the person added, one on each line.
pub fn own_words() -> Vec<String> {
    let text = words_file().and_then(|f| fs::read_to_string(f).ok()).unwrap_or_default();
    text.lines().map(str::trim).filter(|w| !w.is_empty()).map(String::from).collect()
}

pub fn save_own_words(words: &[String]) -> Result<(), documents_core::file::Problem> {
    let Some(f) = words_file() else { return Ok(()) };
    if let Some(d) = f.parent() {
        fs::create_dir_all(d).map_err(|e| disk::io_problem(&e, d, "save"))?;
    }
    disk::write(&f, format!("{}\n", words.join("\n")).as_bytes()).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_language_comes_once_and_only_whole_dictionaries() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a"), d.path().join("b"));
        for (dir, names) in [(&a, &["en_US.dic", "en_US.aff", "hyph_en_US.dic", "hyph_en_US.aff", "fr.dic"][..]), (&b, &["en_US.dic", "en_US.aff", "de-DE.dic", "de-DE.aff"][..])] {
            fs::create_dir_all(dir).unwrap();
            names.iter().for_each(|n| fs::write(dir.join(n), "1\nword\n").unwrap());
        }
        let l = in_folders(&[a.clone(), d.path().join("no such"), b]);
        assert_eq!(l.iter().map(|k| k.code.as_str()).collect::<Vec<_>>(), ["de_DE", "en_US"]);
        assert_eq!(l[1].dic, a.join("en_US.dic"));
        assert_eq!(l[1].read().unwrap().1, b"1\nword\n");
    }
}
