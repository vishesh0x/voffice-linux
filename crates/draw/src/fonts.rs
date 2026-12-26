//! Fonts: the names in files to fonts on this computer, the fonts that a file carries inside it, and the text context
//! that every layout uses.

use documents_core::doc::DocFont;
use documents_core::font_file;
use documents_core::office_more::{font_family, font_is_light};
use pango::prelude::*;
use std::cell::RefCell;
use std::collections::HashSet;
use std::ffi::CString;
use std::os::raw::{c_char, c_int, c_void};
use std::path::Path;
use std::sync::Mutex;

// Pango has no call for "also use this font file" before version 1.56, so this asks fontconfig, which Pango uses.
#[link(name = "fontconfig")]
extern "C" {
    fn FcConfigAppFontAddFile(config: *mut c_void, file: *const c_char) -> c_int;
    fn FcConfigAppFontAddDir(config: *mut c_void, dir: *const c_char) -> c_int;
}

/// Adds a font file, or every font in a folder, for this run of the app only.
pub fn add(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(p) = CString::new(path.as_os_str().as_bytes()) else { return false };
    // SAFETY: a null config is the current one (fontconfig documents this), and `p` is a valid C string that lives
    // through the call. fontconfig copies it.
    let ok = unsafe {
        if path.is_dir() {
            FcConfigAppFontAddDir(std::ptr::null_mut(), p.as_ptr())
        } else {
            FcConfigAppFontAddFile(std::ptr::null_mut(), p.as_ptr())
        }
    };
    ok != 0
}

/// Held while fonts are added and while another thread than the main one draws: fontconfig has one list of fonts for the
/// whole program, and it must not grow while Pango reads it.
pub static LIST: Mutex<()> = Mutex::new(());

/// Makes the fonts that a document carries ready for use, by the names that the document uses. The files go to the user's
/// cache folder, because fontconfig reads only files; each has the hash of its data as its name, so it is written once.
/// Gives true when a font is new: a text that is already laid out does not show it.
pub fn add_embedded(fonts: &[DocFont], cache: &Path) -> bool {
    static ADDED: Mutex<Option<HashSet<u64>>> = Mutex::new(None);
    if fonts.is_empty() {
        return false;
    }
    let _list = LIST.lock().unwrap_or_else(|e| e.into_inner());
    let mut added = ADDED.lock().unwrap_or_else(|e| e.into_inner());
    let added = added.get_or_insert_with(HashSet::new);
    let mut any = false;
    for f in fonts.iter().filter(|f| font_file::is_font(&f.data)) {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hash::hash(&(&f.data, &f.family, f.bold, f.italic), &mut h);
        let id = std::hash::Hasher::finish(&h);
        if added.contains(&id) {
            continue;
        }
        let p = cache.join(format!("{id:016x}.ttf"));
        if !p.exists() {
            let made = font_file::with_name(&f.data, &f.family, f.bold, f.italic);
            // Under another name first, so that a stop in the middle does not leave half a font.
            let part = cache.join(format!("{id:016x}.{}", std::process::id()));
            if std::fs::create_dir_all(cache).is_err() || std::fs::write(&part, made).and_then(|()| std::fs::rename(&part, &p)).is_err() {
                continue;
            }
        }
        if add(&p) {
            added.insert(id);
            any = true;
        }
    }
    if any {
        reset();
    }
    any
}

/// The family list for a font name in a file: the font itself, then fonts with the same widths, then a plain one of the
/// same kind. "Calibri Light" has no free copy with its weight, so the regular one stands in.
pub fn family_list(name: Option<&str>) -> String {
    let clean = |n: &str| n.replace([',', '\0'], " ").trim().to_string();
    let Some(name) = name.map(clean).filter(|n| !n.is_empty()) else { return "Carlito, sans-serif".into() };
    let l = name.to_lowercase();
    let twin = match l.as_str() {
        "calibri" | "calibri light" | "aptos" | "aptos display" | "aptos light" => "Carlito, ",
        "cambria" | "cambria math" => "Caladea, ",
        "consolas" | "menlo" | "monaco" | "courier" => "Liberation Mono, DejaVu Sans Mono, ",
        // The names that OpenOffice had for the fonts that stand in for Times, Arial and Courier.
        "thorndale" | "thorndale amt" => "Liberation Serif, ",
        "albany" | "albany amt" => "Liberation Sans, ",
        "cumberland" | "cumberland amt" => "Liberation Mono, ",
        "georgia" => "Gelasio, Liberation Serif, ",
        // Only LibreOffice has this one; its signs are large.
        "opensymbol" | "starsymbol" => "OpenSymbol, DejaVu Sans, ",
        "arial narrow" => "Liberation Sans Narrow, Nimbus Sans Narrow, ",
        _ => "",
    };
    let last = match font_family(Some(&name)) {
        1 => "Liberation Serif, serif",
        2 => "Liberation Mono, monospace",
        _ => "Liberation Sans, sans-serif",
    };
    format!("{name}, {twin}{last}")
}

/// A font description of `pt` points.
pub fn desc(name: Option<&str>, pt: f64, bold: bool, italic: bool) -> pango::FontDescription {
    let mut d = pango::FontDescription::new();
    d.set_family(&family_list(name));
    d.set_size((pt.clamp(0.5, 2000.0) * f64::from(pango::SCALE)).round() as i32);
    if bold {
        d.set_weight(pango::Weight::Bold);
    } else if font_is_light(name) {
        d.set_weight(pango::Weight::Light);
    } else {
        // Said also for plain text, because it can stand in a bold paragraph.
        d.set_weight(pango::Weight::Normal);
    }
    d.set_style(if italic { pango::Style::Italic } else { pango::Style::Normal });
    d
}

thread_local! {
    /// The contexts for text that runs from left to right and from right to left.
    static CTX: RefCell<[Option<pango::Context>; 2]> = const { RefCell::new([None, None]) };
}

fn context_of(rtl: bool) -> pango::Context {
    CTX.with(|c| {
        c.borrow_mut()[usize::from(rtl)]
            .get_or_insert_with(|| {
                let map = pangocairo::FontMap::new();
                let ctx = map.create_context();
                pangocairo::functions::context_set_resolution(&ctx, 72.0);
                if let Ok(mut o) = cairo::FontOptions::new() {
                    o.set_hint_style(cairo::HintStyle::None);
                    o.set_hint_metrics(cairo::HintMetrics::Off);
                    o.set_antialias(cairo::Antialias::Gray);
                    pangocairo::functions::context_set_font_options(&ctx, Some(&o));
                }
                ctx.set_round_glyph_positions(false);
                if rtl {
                    ctx.set_base_dir(pango::Direction::Rtl);
                }
                ctx
            })
            .clone()
    })
}

/// The text context of this thread: 72 dots per inch, so one unit is one point, and no hinting, so a text has the same
/// line breaks at every zoom, on paper and in a PDF.
pub fn context() -> pango::Context {
    context_of(false)
}

/// The same for text that runs from right to left.
pub fn context_rtl() -> pango::Context {
    context_of(true)
}

/// Forgets the context of this thread, so that fonts added after it was made are found.
pub fn reset() {
    CTX.with(|c| *c.borrow_mut() = [None, None]);
}

/// Attributes that stop Pango from adding a hyphen where it breaks a long word. Office programs add none.
pub fn no_hyphens() -> pango::AttrList {
    let a = pango::AttrList::new();
    a.insert(pango::AttrInt::new_insert_hyphens(false));
    a
}

pub fn layout(text: &str, d: &pango::FontDescription) -> pango::Layout {
    let l = pango::Layout::new(&context());
    l.set_font_description(Some(d));
    l.set_attributes(Some(&no_hyphens()));
    // A NUL ends a C string; Pango would drop the rest of the text.
    if text.contains('\0') { l.set_text(&text.replace('\0', " ")) } else { l.set_text(text) }
    l
}

/// An empty layout for a paragraph that starts at the right.
pub fn layout_rtl(d: &pango::FontDescription) -> pango::Layout {
    let l = pango::Layout::new(&context_rtl());
    l.set_font_description(Some(d));
    l.set_attributes(Some(&no_hyphens()));
    l
}

/// Pango units to points.
pub fn pt(u: i32) -> f64 {
    f64::from(u) / f64::from(pango::SCALE)
}

/// Points to Pango units.
pub fn units(p: f64) -> i32 {
    (p * f64::from(pango::SCALE)).round().clamp(-1e9, 1e9) as i32
}

/// Width and height of a layout in points.
pub fn size(l: &pango::Layout) -> (f64, f64) {
    let (w, h) = l.size();
    (pt(w), pt(h))
}

/// One line of text, cut with "…" when it is wider than `max`.
pub fn one_line(text: &str, d: &pango::FontDescription, max: f64) -> pango::Layout {
    let l = layout(&text.replace(['\n', '\r'], " "), d);
    l.set_single_paragraph_mode(true);
    if size(&l).0 > max {
        l.set_width(units(max.max(1.0)));
        l.set_ellipsize(pango::EllipsizeMode::End);
    }
    l
}
