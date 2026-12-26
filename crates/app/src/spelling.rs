//! Spell check for all windows: one set of dictionaries, read in the background the first time that a window needs it.
//!
//! Settings: `spelling` (on or off) and `spelling-languages` (codes with commas; none: as the language of the computer).

use crate::i18n::t;
use crate::settings;
use documents_core::spell::{choose, Speller};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use voffice_files::dictionaries;

/// The most texts whose wrong words stay in memory.
const KEPT: usize = 4000;

type Marks = Rc<Vec<Range<usize>>>;

#[derive(Default)]
struct State {
    speller: Option<Speller>,
    marks: HashMap<String, Marks>,
    /// Called when other words count as wrong.
    listeners: Vec<Box<dyn Fn() -> bool>>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
    static LOADING: Cell<u32> = const { Cell::new(0) };
}

pub fn on() -> bool {
    settings::get("spelling").as_deref() != Some("off")
}

pub fn turn(on: bool) {
    settings::set("spelling", if on { "" } else { "off" });
    if on {
        load();
    } else {
        tell();
    }
}

/// The languages that the person chose, or that fit the computer.
pub fn languages(there: &[String]) -> Vec<String> {
    match settings::get("spelling-languages") {
        Some(l) => l.split(',').map(str::trim).filter(|c| there.iter().any(|t| t == c)).map(String::from).collect(),
        None => choose(there, &glib::language_names().iter().map(|l| l.to_string()).collect::<Vec<_>>()),
    }
}

pub fn set_languages(codes: &[String]) {
    settings::set("spelling-languages", &if codes.is_empty() { ",".to_string() } else { codes.join(",") });
    load();
}

/// Calls `f` each time that other words count as wrong, until it says false.
pub fn watch(f: impl Fn() -> bool + 'static) {
    STATE.with(|s| s.borrow_mut().listeners.push(Box::new(f)));
    if on() && STATE.with(|s| s.borrow().speller.is_none()) && LOADING.get() == 0 {
        load();
    }
}

fn tell() {
    let l = STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.marks.clear();
        std::mem::take(&mut s.listeners)
    });
    let l: Vec<_> = l.into_iter().filter(|f| f()).collect();
    STATE.with(|s| s.borrow_mut().listeners.extend(l));
}

/// Reads the dictionaries again.
fn load() {
    let turn = LOADING.get() + 1;
    LOADING.set(turn);
    let (send, get) = async_channel::bounded(1);
    let there = dictionaries::list();
    let codes = languages(&there.iter().map(|d| d.code.clone()).collect::<Vec<_>>());
    std::thread::spawn(move || {
        let mut s = Speller::new();
        for d in there.iter().filter(|d| codes.contains(&d.code)) {
            let r = d.read().map_err(|e| e.to_string()).and_then(|(aff, dic)| s.add_dictionary(&d.code, &aff, &dic));
            if let Err(e) = r {
                eprintln!("voffice: dictionary {}: {e}", d.code);
            }
        }
        s.set_own(dictionaries::own_words());
        let _ = send.send_blocking(s);
    });
    glib::spawn_future_local(async move {
        if let Ok(s) = get.recv().await {
            if LOADING.get() == turn {
                STATE.with(|st| st.borrow_mut().speller = Some(s));
                tell();
            }
        }
    });
}

/// Whether a dictionary is in use now.
pub fn ready() -> bool {
    on() && STATE.with(|s| s.borrow().speller.as_ref().is_some_and(Speller::ready))
}

/// The wrong words of a text, in bytes.
pub fn faults(text: &str) -> Marks {
    if text.is_empty() || !ready() {
        return Marks::default();
    }
    STATE.with(|s| {
        let s = &mut *s.borrow_mut();
        if let Some(m) = s.marks.get(text) {
            return m.clone();
        }
        let m: Marks = Rc::new(s.speller.as_ref().map(|k| k.faults(text)).unwrap_or_default());
        if s.marks.len() >= KEPT {
            s.marks.clear();
        }
        s.marks.insert(text.to_string(), m.clone());
        m
    })
}

pub fn suggest(word: &str, most: usize) -> Vec<String> {
    STATE.with(|s| s.borrow().speller.as_ref().map(|k| k.suggest(word, most)).unwrap_or_default())
}

/// Adds a word to the person's own words, for all windows and the next time too.
pub fn learn(word: &str) -> Result<(), String> {
    let own = STATE.with(|s| {
        s.borrow_mut().speller.as_mut().map(|k| {
            k.learn(word);
            k.own()
        })
    });
    tell();
    // Another window of the program can have saved words too.
    let mut all = dictionaries::own_words();
    all.extend(own.unwrap_or_default());
    all.sort_by_key(|w| w.to_lowercase());
    all.dedup();
    dictionaries::save_own_words(&all).map_err(|e| e.to_string())
}

/// Takes the person's own words from a list that the person edited.
pub fn set_own(words: Vec<String>) -> Result<(), String> {
    let r = dictionaries::save_own_words(&words).map_err(|e| e.to_string());
    STATE.with(|s| {
        if let Some(k) = s.borrow_mut().speller.as_mut() {
            k.set_own(words);
        }
    });
    tell();
    r
}

/// Takes a word as right until the program closes.
pub fn skip(word: &str) {
    STATE.with(|s| {
        if let Some(k) = s.borrow_mut().speller.as_mut() {
            k.skip(word);
        }
    });
    tell();
}

/// The name of the language of a dictionary, in its own language where we know it.
pub fn name_of(code: &str) -> String {
    let (l, r) = code.split_once('_').unwrap_or((code, ""));
    let name = match l {
        "en" => "English", "hi" => "हिन्दी", "de" => "Deutsch", "es" => "Español", "fr" => "Français", "pt" => "Português", "id" => "Bahasa Indonesia", "it" => "Italiano", "nl" => "Nederlands",
        "pl" => "Polski", "ru" => "Русский", "uk" => "Українська", "sv" => "Svenska", "da" => "Dansk", "nb" => "Norsk bokmål", "nn" => "Norsk nynorsk", "fi" => "Suomi", "cs" => "Čeština", "sk" => "Slovenčina",
        "hu" => "Magyar", "ro" => "Română", "el" => "Ελληνικά", "tr" => "Türkçe", "ar" => "العربية", "he" => "עברית", "bn" => "বাংলা", "gu" => "ગુજરાતી", "mr" => "मराठी", "ta" => "தமிழ்", "te" => "తెలుగు",
        "kn" => "ಕನ್ನಡ", "ml" => "മലയാളം", "pa" => "ਪੰਜਾਬੀ", "ur" => "اردو", "ne" => "नेपाली", "vi" => "Tiếng Việt", "ko" => "한국어", "ca" => "Català", "hr" => "Hrvatski", "sr" => "Српски", "bg" => "Български",
        _ => return code.to_string(),
    };
    if r.is_empty() { name.to_string() } else { format!("{name} ({r})") }
}

/// Puts the part for a wrong word at the top of a menu: words that are near it, and the two ways to take it as right.
/// The actions `spell-fix`, `spell-learn` and `spell-skip` are in the group `group`.
pub fn add_to_menu(menu: &gio::Menu, word: &str, group: &str) {
    let near = gio::Menu::new();
    let list = suggest(word, 6);
    for w in &list {
        // An underscore in a label is the mark of a shortcut.
        let item = gio::MenuItem::new(Some(&w.replace('_', "__")), None);
        item.set_action_and_target_value(Some(&format!("{group}.spell-fix")), Some(&w.to_variant()));
        near.append_item(&item);
    }
    if list.is_empty() {
        near.append(Some(&t("No similar word found")), Some(&format!("{group}.nothing")));
    }
    let keep = gio::Menu::new();
    keep.append(Some(&t("Add to my words")), Some(&format!("{group}.spell-learn")));
    keep.append(Some(&t("Ignore this word")), Some(&format!("{group}.spell-skip")));
    menu.prepend_section(None, &keep);
    menu.prepend_section(None, &near);
}
