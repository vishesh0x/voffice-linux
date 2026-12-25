//! The headers and footers of the pages: which one a page shows, how much room it takes, and its paragraphs.

use super::block::{self, Block, Env};
use documents_core::doc::geo::HfBody;
use documents_core::doc::{hf, notes, Doc, Para};

/// What a page shows over or under its text.
pub struct Shown<'a> {
    pub text: String,
    /// The header as the file has it, with its pictures and tab stops. None: only `text`.
    pub body: Option<&'a HfBody>,
}

/// The header or the footer of a kind of page (`hf::kind_at`) in section `section` (from 0).
pub fn shown(doc: &Doc, footer: bool, kind: i32, section: usize) -> Shown<'_> {
    Shown { body: hf::body_of(doc, footer, kind, section), text: hf::text_of(doc, footer, kind, section).to_string() }
}

fn with_numbers(ps: &[Para], page: usize, pages: usize) -> Vec<Para> {
    let mut out = ps.to_vec();
    for p in &mut out {
        for r in p.runs.iter_mut().filter(|r| r.text.contains('{')) {
            r.text = r.text.replace(notes::PAGES, &pages.to_string()).replace(notes::PAGE, &page.to_string());
        }
        if let Some(t) = &mut p.table {
            for (_, ps) in &mut t.rich {
                *ps = with_numbers(ps, page, pages);
            }
        }
    }
    out
}

/// Lays out a header or footer for a width. Gives the blocks and their height.
pub fn lay_out(b: &HfBody, width: f64, env: Env, page: usize, pages: usize) -> (Vec<Block>, Vec<Para>, f64) {
    let ps = with_numbers(&b.paras, page, pages);
    let blocks = block::story(&ps, None, width, 2000.0, env, 0);
    let h = blocks.last().map_or(0.0, |b| b.y + b.h + b.after);
    (blocks, ps, h)
}

/// The height of the header and footer of each kind of page (default, first, even) of each section.
pub struct PageHf {
    first: bool,
    even: bool,
    /// Of each later section: whether its first page has a header of its own (None: the file does not say).
    titled: Vec<Option<bool>>,
    rooms: Vec<[(f64, f64); 3]>,
}

impl PageHf {
    pub fn new(env: Env) -> PageHf {
        let doc = env.doc;
        let mut rooms = Vec::new();
        // Most sections have the same header, so each one is laid out once.
        let mut known: std::collections::HashMap<(usize, u64), f64> = std::collections::HashMap::new();
        if !doc.hf_bodies.is_empty() {
            for (s, page) in doc.section_pages().iter().enumerate() {
                let width = f64::from(page.text_width());
                let mut room = |footer: bool, kind: i32| {
                    let Some(b) = shown(doc, footer, kind, s).body else { return 0.0 };
                    *known.entry((std::ptr::from_ref(b) as usize, width.to_bits())).or_insert_with(|| lay_out(b, width, env, 1, 1).2)
                };
                rooms.push([hf::DEFAULT, hf::FIRST, hf::EVEN].map(|k| (room(false, k), room(true, k))));
            }
        }
        let titled = doc.sections.iter().map(|s| s.heads.as_ref().map(|h| h.first_page)).collect();
        PageHf { first: doc.first_page, even: doc.even_odd, titled, rooms }
    }

    /// The height of the header and of the footer on page `no` (from 1). `opens`: the section begins on this page.
    pub fn room(&self, no: usize, section: usize, opens: bool) -> (f64, f64) {
        let Some(r) = self.rooms.get(section).or(self.rooms.last()) else { return (0.0, 0.0) };
        let kind = match section.checked_sub(1).and_then(|k| *self.titled.get(k)?) {
            Some(true) if opens => hf::FIRST,
            Some(_) => hf::kind_on_page(no as u32, false, self.even),
            None => hf::kind_on_page(no as u32, self.first, self.even),
        };
        r[kind.clamp(0, 2) as usize]
    }
}
