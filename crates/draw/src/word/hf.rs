//! The headers and footers of the pages: which one a page shows, how much room it takes, and its paragraphs.

use super::block::{self, Block, Env};
use documents_core::doc::geo::{hf_body, HfBody};
use documents_core::doc::{hf, notes, Doc, Para};

/// What a page shows over or under its text.
pub struct Shown<'a> {
    pub text: String,
    /// The header as the file has it, with its pictures and tab stops. None: only `text`.
    pub body: Option<&'a HfBody>,
}

/// The header or the footer of page `no` (from 1) in section `section` (from 0).
pub fn shown(doc: &Doc, footer: bool, no: usize, section: usize) -> Shown<'_> {
    let page = no as u32;
    let sec = section.checked_sub(1).and_then(|k| doc.sections.get(k));
    let (own, whole) = if footer { (sec.map(|s| &s.footer), hf::footer_on(doc, page)) } else { (sec.map(|s| &s.header), hf::header_on(doc, page)) };
    // A later section can have its own header and footer; an empty one goes on with the header of the document.
    let text = own.filter(|t| !t.is_empty()).map_or(whole, String::as_str);
    let kind = hf::kind_on_page(page, doc.first_page, doc.even_odd);
    Shown { body: hf_body(&doc.hf_bodies, footer, kind as u8, section, text), text: text.to_string() }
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
                let mut room = |footer: bool, no: usize| {
                    let Some(b) = shown(doc, footer, no, s).body else { return 0.0 };
                    *known.entry((std::ptr::from_ref(b) as usize, width.to_bits())).or_insert_with(|| lay_out(b, width, env, 1, 1).2)
                };
                // Page 1 stands for the first page, page 2 for the even ones and page 3 for the others.
                rooms.push([3, 1, 2].map(|no| (room(false, no), room(true, no))));
            }
        }
        PageHf { first: doc.first_page, even: doc.even_odd, rooms }
    }

    /// The height of the header and of the footer on page `no` (from 1).
    pub fn room(&self, no: usize, section: usize) -> (f64, f64) {
        let Some(r) = self.rooms.get(section).or(self.rooms.last()) else { return (0.0, 0.0) };
        r[hf::kind_on_page(no as u32, self.first, self.even).clamp(0, 2) as usize]
    }
}
