//! Interface language: gettext PO catalogues, embedded in the program.
//!
//! Why not gettext-rs or Fluent (see `docs/i18n.md` for the full note):
//! gettext-rs links the C libintl and needs compiled `.mo` files installed
//! under a locale directory, which fights the single-binary deb and the
//! Flatpak sandbox. Fluent is pure Rust but adds a dependency tree and a
//! format translators and distro tooling do not know. The PO format is the
//! standard interchange format, so the catalogues in `po/` stay usable by
//! every translation tool, while this module is std-only: it parses the
//! embedded PO text once and answers lookups from a hash map. No new
//! dependency, nothing to install, works the same in deb and Flatpak.
//!
//! The language comes from `LANGUAGE`, then `LC_ALL`, `LC_MESSAGES`, `LANG`
//! (first entry that names a shipped catalogue wins). `VOFFICE_LANG`
//! overrides all of them, for testing, and the setting `language` comes after it. English is the source language and
//! needs no catalogue; a missing entry falls back to the English text, so a
//! half-translated catalogue can never break the interface.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::OnceLock;

/// Shipped catalogues: (language code, PO text). `in` is the old code for
/// Indonesian that Android uses; on Linux the catalogue is `id`, and a
/// locale of `in_ID` is mapped to it in `pick`.
const CATALOGUES: &[(&str, &str)] = &[
    ("hi", include_str!("../../../po/hi.po")),
    ("de", include_str!("../../../po/de.po")),
    ("es", include_str!("../../../po/es.po")),
    ("fr", include_str!("../../../po/fr.po")),
    ("pt_BR", include_str!("../../../po/pt_BR.po")),
    ("id", include_str!("../../../po/id.po")),
];

struct Lang {
    code: &'static str,
    map: HashMap<String, String>,
}

static LANG: OnceLock<Lang> = OnceLock::new();

fn lang() -> &'static Lang {
    LANG.get_or_init(|| {
        let own = std::env::var("VOFFICE_LANG").ok().or_else(|| crate::settings::get("language"));
        let wanted = own
            .into_iter()
            .chain(["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"].iter().filter_map(|k| std::env::var(k).ok()))
            .collect::<Vec<_>>()
            .join(":");
        let code = pick(&wanted);
        let map = CATALOGUES.iter().find(|(c, _)| *c == code).map(|(_, po)| parse_po(po)).unwrap_or_default();
        Lang { code, map }
    })
}

/// First shipped language named in a colon-separated locale list, else "en".
/// Handles `de_DE.UTF-8`, `pt-BR`, `in_ID` (old Indonesian code) and a bare
/// `pt` (only Brazilian Portuguese ships, so it is the best match).
fn pick(list: &str) -> &'static str {
    for part in list.split(':') {
        let part = part.trim().split(['.', '@']).next().unwrap_or("").replace('-', "_");
        if part.is_empty() || part == "C" || part == "POSIX" {
            continue;
        }
        let base = part.split('_').next().unwrap_or("");
        let base = if base == "in" { "id" } else { base };
        if base == "en" {
            return "en";
        }
        if let Some((code, _)) = CATALOGUES.iter().find(|(c, _)| *c == part) {
            return code;
        }
        if let Some((code, _)) = CATALOGUES.iter().find(|(c, _)| c.split('_').next() == Some(base)) {
            return code;
        }
    }
    "en"
}

/// The active language code, e.g. "de" or "en".
pub fn code() -> &'static str {
    lang().code
}

/// Translate one interface string. Call sites pass the English source text
/// as a string literal, so `po/update-pot.py` can find it; the menu and
/// heading helpers pass their labels through here too.
pub fn t<'a>(text: &'a str) -> Cow<'a, str> {
    // For a test: a text without these marks on the screen does not go through here.
    if cfg!(debug_assertions) && !text.is_empty() && std::env::var_os("VOFFICE_TEST_WORDS").is_some() {
        return if text.starts_with('⟦') { Cow::Borrowed(text) } else { Cow::Owned(format!("⟦{text}⟧")) };
    }
    match lang().map.get(text) {
        Some(s) if !s.is_empty() => Cow::Owned(s.clone()),
        // “Bold (Ctrl+B)”: the words are in the list, and the keys stay.
        _ => match text.split_once(" (").filter(|_| text.ends_with(')')) {
            Some((words, keys)) => match lang().map.get(words) {
                Some(s) if !s.is_empty() => Cow::Owned(format!("{s} ({}", key_names(keys))),
                _ => Cow::Borrowed(text),
            },
            None => Cow::Borrowed(text),
        },
    }
}

/// “Ctrl+Shift+Z”, with the names that the keyboard of this language has.
fn key_names(keys: &str) -> String {
    let map = &lang().map;
    keys.split_inclusive(['+', ')', ',', ' ']).map(|k| {
        let word = k.trim_end_matches(['+', ')', ',', ' ']);
        map.get(word).filter(|s| !s.is_empty()).map_or_else(|| k.to_string(), |s| format!("{s}{}", &k[word.len()..]))
    }).collect()
}

/// Puts values in a text: each `{name}` becomes its value.
pub fn fill(text: &str, values: &[(&str, String)]) -> String {
    let text = t(text);
    let (mut out, mut rest) = (String::with_capacity(text.len() + 16), &*text);
    while let Some(i) = rest.find('{') {
        let end = rest[i..].find('}').map(|k| i + k);
        let value = end.and_then(|e| values.iter().find(|v| v.0 == &rest[i + 1..e]));
        match (value, end) {
            (Some(v), Some(e)) => {
                out += &rest[..i];
                out += &v.1;
                rest = &rest[e + 1..];
            }
            _ => {
                out += &rest[..=i];
                rest = &rest[i + 1..];
            }
        }
    }
    out + rest
}

/// A text in the language of the person with its values: `tf!("Page {n} of {all}", n = 1, all = 9)`.
#[macro_export]
macro_rules! tf {
    ($text:literal $(, $name:ident = $value:expr)* $(,)?) => {
        $crate::i18n::fill($text, &[$((stringify!($name), ($value).to_string())),*])
    };
}

/// Parse the subset of PO this project writes: `msgid`/`msgstr` pairs with
/// adjacent string literals, comments, and the header entry (skipped).
/// Plural forms and contexts are not used yet; entries that use them are
/// ignored rather than misparsed.
fn parse_po(po: &str) -> HashMap<String, String> {
    fn unquote(s: &str) -> Option<String> {
        let s = s.trim();
        let inner = s.strip_prefix('"')?.strip_suffix('"')?;
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        }
        Some(out)
    }

    let mut map = HashMap::new();
    let (mut id, mut str_) = (String::new(), String::new());
    let mut which = 0; // 1 = reading msgid, 2 = reading msgstr
    let mut flush = |id: &mut String, str_: &mut String| {
        if !id.is_empty() && !str_.is_empty() {
            map.insert(std::mem::take(id), std::mem::take(str_));
        } else {
            id.clear();
            str_.clear();
        }
    };
    for line in po.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            if line.is_empty() {
                flush(&mut id, &mut str_);
                which = 0;
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("msgid ") {
            flush(&mut id, &mut str_);
            which = 1;
            if let Some(s) = unquote(rest) {
                id = s;
            }
        } else if let Some(rest) = line.strip_prefix("msgstr ") {
            which = 2;
            if let Some(s) = unquote(rest) {
                str_ = s;
            }
        } else if line.starts_with('"') {
            if let Some(s) = unquote(line) {
                match which {
                    1 => id.push_str(&s),
                    2 => str_.push_str(&s),
                    _ => {}
                }
            }
        } else {
            which = 0; // msgctxt, msgid_plural, msgstr[n]: unsupported, skip
        }
    }
    flush(&mut id, &mut str_);
    map
}

/// Decimal separator and digit grouping for the active language, for counts
/// and sizes in the interface. Document and sheet number formats are core's
/// job and do not use this.
pub fn number(value: f64, decimals: usize) -> String {
    number_for(code(), value, decimals)
}

fn number_for(code: &str, value: f64, decimals: usize) -> String {
    let (group, decimal) = match code {
        "de" | "es" | "pt_BR" | "id" => ('.', ','),
        "fr" => ('\u{202f}', ','),
        _ => (',', '.'),
    };
    let raw = format!("{:.*}", decimals, value.abs());
    let (int, frac) = raw.split_once('.').map_or((raw.as_str(), ""), |(a, b)| (a, b));
    // Hindi and Indonesian locales in India/Indonesia group the Indian way
    // for hi (1,23,456); id groups in threes. Keep hi Indian, others three.
    let grouped = if code == "hi" { group_indian(int, group) } else { group_three(int, group) };
    let sign = if value < 0.0 { "-" } else { "" };
    if decimals == 0 {
        format!("{sign}{grouped}")
    } else {
        format!("{sign}{grouped}{decimal}{frac}")
    }
}

fn group_three(int: &str, sep: char) -> String {
    let mut out = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i).is_multiple_of(3) {
            out.push(sep);
        }
        out.push(c);
    }
    out
}

fn group_indian(int: &str, sep: char) -> String {
    if int.len() <= 3 {
        return int.to_string();
    }
    let (head, tail) = int.split_at(int.len() - 3);
    let mut out = String::new();
    for (i, c) in head.chars().enumerate() {
        if i > 0 && (head.len() - i) % 2 == 0 {
            out.push(sep);
        }
        out.push(c);
    }
    format!("{out}{sep}{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_languages() {
        assert_eq!(pick("de_DE.UTF-8"), "de");
        assert_eq!(pick("fr_FR:de_DE"), "fr");
        assert_eq!(pick("pt"), "pt_BR");
        assert_eq!(pick("pt_PT"), "pt_BR");
        assert_eq!(pick("in_ID"), "id");
        assert_eq!(pick("C.UTF-8"), "en");
        assert_eq!(pick("ja_JP"), "en");
        assert_eq!(pick(""), "en");
    }

    #[test]
    fn parses_po() {
        let po = "# comment\nmsgid \"\"\nmsgstr \"header\"\n\nmsgid \"Open\"\nmsgstr \"Öffnen\"\n\nmsgid \"Two \"\n\"lines\"\nmsgstr \"Zwei \"\n\"Zeilen\"\n\nmsgid \"Untranslated\"\nmsgstr \"\"\n";
        let map = parse_po(po);
        assert_eq!(map.get("Open").map(String::as_str), Some("Öffnen"));
        assert_eq!(map.get("Two lines").map(String::as_str), Some("Zwei Zeilen"));
        assert!(!map.contains_key("Untranslated"));
        assert!(!map.contains_key(""));
    }

    #[test]
    fn shipped_catalogues_parse_and_cover_the_batch() {
        for (code, po) in CATALOGUES {
            let map = parse_po(po);
            assert!(map.len() >= 50, "{code} catalogue too small: {}", map.len());
            assert!(map.contains_key("Settings"), "{code} misses Settings");
        }
    }

    #[test]
    fn numbers_follow_the_language() {
        assert_eq!(number_for("en", 1234567.5, 1), "1,234,567.5");
        assert_eq!(number_for("de", 1234567.5, 1), "1.234.567,5");
        assert_eq!(number_for("hi", 1234567.0, 0), "12,34,567");
        assert_eq!(number_for("fr", 1234.5, 1), "1\u{202f}234,5");
    }
}
