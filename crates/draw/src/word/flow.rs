//! Puts laid-out blocks on pages, and answers where things are. The core decides where a paragraph breaks
//! (keep with next, keep lines together, widows and orphans); here is only the arithmetic of frames.

use super::art::{self, Area, FloatLay, Zone};
use super::block::{self, Block, BlockKind, BoxLay, Env, Framed, ParaLay, PicLay, TableLay};
use crate::fonts::{pt, units};
use super::hf::PageHf;
use documents_core::doc::{geo, hf, notes, paging, Doc, Look, PStyle, PageSetup, Para, Run};
use documents_core::edit::place::{spaces, Addr, Pos};
use documents_core::office_more::page_sane;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::time::{Duration, Instant};

#[derive(Clone)]
pub enum Item {
    /// Lines `first..end` of a paragraph. `y` is the top of line `first`.
    Text { para: usize, lay: Rc<ParaLay>, first: usize, end: usize, x: f64, y: f64, 
        /// The line number of the first line, 0 where the lines have none.
        number: u32 },
    /// Row `row` of a table. When a row goes on over pages, `from` is where the box of this piece starts in it, and `seen` is the
    /// part of its text that the piece shows: between the two is the space of the cell. `closes`: the table goes on on another page.
    Row { para: usize, lay: Rc<TableLay>, row: usize, x: f64, y: f64, from: f64, h: f64, seen: (f64, f64), repeated: bool, closes: bool },
    Picture { para: usize, lay: Rc<PicLay>, x: f64, y: f64 },
    Box { para: usize, lay: Rc<BoxLay>, x: f64, y: f64 },
    /// A footnote at the bottom of the page, or an endnote after the text.
    Note { lay: Rc<ParaLay>, x: f64, y: f64 },
}

impl Item {
    pub fn para(&self) -> Option<usize> {
        match self {
            Item::Text { para, .. } | Item::Row { para, .. } | Item::Picture { para, .. } | Item::Box { para, .. } => Some(*para),
            Item::Note { .. } => None,
        }
    }

    /// x, y, width, height on the page (the width of a text item is that of its lines' column).
    pub fn rect(&self) -> (f64, f64, f64, f64) {
        match self {
            Item::Text { lay, first, end, x, y, .. } => {
                let h = lay.span(*first, *end);
                (*x, *y, lay.x + pt(lay.layout.width()).max(8.0), h)
            }
            Item::Row { lay, x, y, h, .. } => (*x + lay.left(), *y, lay.width(), *h),
            Item::Picture { lay, x, y, .. } => (*x + lay.x, *y, lay.w, lay.h),
            Item::Box { lay, x, y, .. } => (*x + lay.x, *y, lay.w, lay.h),
            Item::Note { lay, x, y } => (*x, *y, pt(lay.layout.width()), lay.height),
        }
    }
}

/// An object that stands on the page, with its corner.
#[derive(Clone)]
pub struct Placed {
    /// The paragraph that it belongs to.
    pub para: usize,
    pub lay: Rc<FloatLay>,
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Default)]
pub struct Page {
    pub items: Vec<Item>,
    pub floats: Vec<Placed>,
    /// The height of the rule over the footnotes, when the page has some.
    pub notes_rule: Option<f64>,
    /// The section that the page starts in, from 0.
    pub section: usize,
    /// Which header and footer it shows (see [`hf`]).
    pub heads: i32,
    pub setup: Rc<PageSetup>,
}

/// Where a caret is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub page: usize,
    pub x: f64,
    pub y: f64,
    pub h: f64,
}

/// What is under a point of a page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub pos: Pos,
    /// A picture, or a text box, that the point is on.
    pub object: Option<usize>,
    /// The point is on text or an object, not in a margin.
    pub inside: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct View {
    pub show_changes: bool,
    /// Hidden text shows. It never prints.
    pub show_hidden: bool,
}

pub struct DocLayout {
    pub pages: Vec<Page>,
    /// False when the time ran out: the pages at the end are missing, and the next run goes on.
    pub done: bool,
    /// The items of each body paragraph as (page, item).
    index: Vec<Vec<(u32, u32)>>,
    /// The number or bullet of each paragraph.
    pub labels: Vec<String>,
}

/// Lays out documents and remembers each paragraph, so that a changed letter lays out one paragraph again.
#[derive(Default)]
pub struct Layouter {
    cache: HashMap<u64, (BlockKind, u32)>,
    run: u32,
    /// The objects over their paragraph: text before the paragraph goes around them too.
    early: Early,
    even: Even,
}

/// How high the columns are, over a section that goes on on the same page: the section, the page, the height.
type Even = Vec<((usize, usize), f64)>;

/// The columns of the section of an OpenDocument text that the paragraph is in.
fn columns_of(p: &Para) -> Option<(i32, f32)> {
    let mut at = p.region.as_ref();
    while let Some(r) = at {
        if r.cols > 0 {
            return Some((r.cols, r.gap));
        }
        at = r.inside.as_ref();
    }
    None
}

/// Whether a section starts on the page where the one before it ends.
fn goes_on(s: &PageSetup) -> bool {
    s.more.as_deref().is_some_and(|m| m.split("<w:type").nth(1).and_then(|t| t.split('>').next()).is_some_and(|t| t.contains("\"continuous\"")))
}

/// Objects that text before their paragraph has to know: the page (from 0), the paragraph, the place.
type Early = Vec<(usize, usize, Zone)>;

struct Frames<'a> {
    doc: &'a Doc,
    /// The objects of this page that text goes around.
    zones: Vec<Zone>,
    early: Early,
    setup: Rc<PageSetup>,
    pages: Vec<Page>,
    cols: usize,
    col: usize,
    col_w: f64,
    y: f64,
    top: f64,
    /// Where the columns of this section start on this page, and how high those are that are full.
    band: f64,
    full: Vec<f64>,
    even: Even,
    notes_h: f64,
    notes: Vec<Rc<ParaLay>>,
    section: usize,
    /// The headers and footers, which take room from the text when they are higher than the margin.
    heads: PageHf,
    /// How many times the columns changed inside this section.
    bands: usize,
    /// The columns of the page, and the space between them.
    page_cols: (i32, f32),
}

/// The rule and the space over the first footnote of a page.
const NOTE_GAP: f64 = 10.0;

impl<'a> Frames<'a> {
    /// Nothing is on the first page yet.
    fn new(doc: &'a Doc, setup: Rc<PageSetup>, heads: PageHf, early: Early, even: Even) -> Frames<'a> {
        let mut f = Frames { doc, zones: Vec::new(), early, setup: setup.clone(), pages: vec![Page { setup: setup.clone(), heads: hf::kind_at(doc, 1, 0, true), ..Default::default() }], cols: 1, col: 0, col_w: 0.0, y: 0.0, top: 0.0, band: 0.0, full: Vec::new(), even, notes_h: 0.0, notes: Vec::new(), section: 0, heads, bands: 0, page_cols: (setup.cols, setup.col_gap) };
        f.take(setup);
        f.y = f.top;
        f.band = f.top;
        f.take_early();
        f
    }
    fn take(&mut self, setup: Rc<PageSetup>) {
        self.cols = setup.cols.clamp(1, 20) as usize;
        let gap = f64::from(setup.col_gap) * (self.cols - 1) as f64;
        self.col_w = ((f64::from(setup.text_width()) - gap) / self.cols as f64).max(20.0);
        self.setup = setup;
        self.top = self.top_of();
    }
    /// The next section starts on a new page, which can have another size, or it goes on here with other columns.
    fn next_section(&mut self, setup: Rc<PageSetup>) {
        self.page_cols = (setup.cols, setup.col_gap);
        let near = |a: f32, b: f32| (a - b).abs() < 1.0;
        if goes_on(&setup) && near(setup.w, self.setup.w) && near(setup.h, self.setup.h) {
            self.make_even();
            let high = self.full.iter().copied().fold(self.y - self.band, f64::max);
            self.section += 1;
            let top = self.top;
            self.take(setup);
            self.top = top;
            self.band += high;
            self.y = self.band;
            self.col = 0;
            self.full.clear();
            return;
        }
        self.finish_page();
        self.section += 1;
        self.take(setup);
        self.start_page();
    }
    /// Other columns from here on, on the same page: a section of an OpenDocument text.
    fn next_band(&mut self, cols: i32, gap: f32) {
        self.make_even();
        let high = self.full.iter().copied().fold(self.y - self.band, f64::max);
        let (top, setup) = (self.top, self.setup.clone());
        self.take(Rc::new(PageSetup { cols, col_gap: gap, ..(*setup).clone() }));
        // The page keeps its own columns.
        self.top = top;
        self.bands += 1;
        self.band += high;
        self.y = self.band;
        self.col = 0;
        self.full.clear();
    }
    /// Columns over a section that goes on have the same height: the next run knows it.
    fn make_even(&mut self) {
        if self.cols < 2 || self.pages.is_empty() {
            return;
        }
        let n = self.cols as f64;
        let last = self.y - self.band;
        let total: f64 = self.full.iter().sum::<f64>() + last;
        let key = (self.section + self.bands * 10_000, self.pages.len() - 1);
        match self.even.iter_mut().find(|e| e.0 == key) {
            // The last column has more than the others: all get a part of it.
            Some(e) if self.col + 1 == self.cols && last > e.1 + 0.5 => e.1 += (last - e.1) / n + 1.0,
            Some(_) => {}
            None => self.even.push((key, total / n + 1.0)),
        }
    }
    /// The kind of header of this page.
    fn kind(&self) -> i32 {
        self.pages.last().map_or(hf::DEFAULT, |p| p.heads)
    }
    fn top_of(&self) -> f64 {
        let (head, _) = self.heads.room(self.kind(), self.section);
        f64::from(self.setup.top).max(if head > 0.0 { f64::from(self.setup.head_at + self.setup.head_gap) + head } else { 0.0 }).min(f64::from(self.setup.h) * 0.6)
    }
    fn page_h(&self) -> f64 {
        f64::from(self.setup.h - self.setup.top - self.setup.bottom).max(20.0)
    }
    fn left(&self) -> f64 {
        f64::from(self.setup.left) + self.col as f64 * (self.col_w + f64::from(self.setup.col_gap))
    }
    fn floor(&self) -> f64 {
        let (_, foot) = self.heads.room(self.kind(), self.section);
        let h = f64::from(self.setup.h);
        (h - f64::from(self.setup.bottom).max(if foot > 0.0 { f64::from(self.setup.foot_at + self.setup.foot_gap) + foot } else { 0.0 })).max(h * 0.4)
    }
    fn room(&self) -> f64 {
        let floor = self.floor() - self.notes_h;
        let even = self.even.iter().find(|e| self.col + 1 < self.cols && e.0 == (self.section + self.bands * 10_000, self.pages.len().saturating_sub(1))).map(|e| self.band + e.1);
        even.map_or(floor, |e| e.min(floor)) - self.y
    }
    fn frame(&self) -> f64 {
        self.floor() - self.top
    }
    fn at_top(&self) -> bool {
        self.y <= self.top + 0.01
    }
    fn put(&mut self, item: Item) {
        if let Some(p) = self.pages.last_mut() {
            p.items.push(item);
        }
    }
    fn finish_page(&mut self) {
        let mut y = self.floor() - self.notes_h + NOTE_GAP;
        let x = f64::from(self.setup.left);
        let notes = std::mem::take(&mut self.notes);
        if let (Some(p), false) = (self.pages.last_mut(), notes.is_empty()) {
            p.notes_rule = Some(y - NOTE_GAP / 2.0);
            for lay in notes {
                let h = lay.height + 2.0;
                p.items.push(Item::Note { lay, x, y });
                y += h;
            }
        }
        self.notes_h = 0.0;
    }
    fn new_page(&mut self) {
        self.finish_page();
        self.start_page();
    }
    fn start_page(&mut self) {
        let opens = self.pages.last().is_none_or(|p| p.section != self.section);
        let heads = hf::kind_at(self.doc, self.pages.len() as u32 + 1, self.section, opens);
        self.pages.push(Page { section: self.section, heads, setup: self.setup.clone(), ..Default::default() });
        self.col = 0;
        self.top = self.top_of();
        self.y = self.top;
        self.band = self.top;
        self.full.clear();
        self.take_early();
    }
    fn take_early(&mut self) {
        let page = self.pages.len() - 1;
        self.zones = self.early.iter().filter(|e| e.0 == page).map(|e| e.2).collect();
    }
    fn column(&self) -> (f64, f64) {
        (self.left(), self.left() + self.col_w)
    }
    /// The zones for a paragraph whose first line starts at `y`, when it meets one.
    fn zones_at(&self, y: f64, h: f64) -> Vec<Zone> {
        let (l, r) = self.column();
        if self.zones.iter().any(|z| z.y0 < y + h && z.y1 > y && z.x0 < r && z.x1 > l) {
            self.zones.iter().map(|z| z.from(l, y)).collect()
        } else {
            Vec::new()
        }
    }
    /// Goes on where a block of this size has room.
    fn clear(&mut self, x: f64, w: f64, h: f64) {
        let x = self.left() + x;
        self.y = art::clear(&self.zones, self.y, h, (x, x + w));
    }
    fn next_frame(&mut self) {
        if self.col + 1 < self.cols {
            self.col += 1;
            self.full.push(self.y - self.band);
            self.y = self.band;
        } else {
            self.new_page();
        }
    }
    fn add_notes(&mut self, more: impl Iterator<Item = Rc<ParaLay>>) {
        for n in more {
            if self.notes.is_empty() {
                self.notes_h += NOTE_GAP;
            }
            self.notes_h += n.height + 2.0;
            self.notes.push(n);
        }
    }
}

impl Layouter {
    fn cached(&mut self, key: u64, make: impl FnOnce() -> BlockKind) -> BlockKind {
        let run = self.run;
        let e = self.cache.entry(key).or_insert_with(|| (make(), run));
        e.1 = run;
        e.0.clone()
    }

    fn note(&mut self, mark: &str, text: &str, look: &Look, width: f64, env: Env) -> Rc<ParaLay> {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (7u8, mark, text, units(width)).hash(&mut h);
        block::hash_look(&mut h, look);
        let k = self.cached(h.finish(), || {
            let size = (look.size_pt - 1.5).max(6.0);
            let l = Look { size_pt: size, before: 0.0, after: 0.0, line: 1.0, ..look.clone() };
            let p = Para::new(PStyle::Body, vec![Run::plain(format!("{mark} {text}"))]);
            BlockKind::Text(Rc::new(block::paragraph(&p, &l, width, "", Default::default(), Env { doc: &EMPTY.with(|d| d.clone()), ..env }, &[], 0)))
        });
        match k {
            BlockKind::Text(p) => p,
            _ => unreachable!("a note is text"),
        }
    }

    /// Lays out the whole document, or as much as the budget allows.
    pub fn run(&mut self, doc: &Doc, view: View, budget: Option<Duration>) -> DocLayout {
        self.run = self.run.wrapping_add(1);
        // Text before an object that stands higher on the page goes around it, so the objects of the last run come first.
        // When they moved, the text is laid out again.
        let mut out = None;
        self.even.clear();
        for _ in 0..4 {
            let (l, early, even) = self.once(doc, view, budget);
            let same = early == self.early && even == self.even || !l.done;
            (self.early, self.even) = (early, even);
            out = Some(l);
            if same {
                break;
            }
        }
        out.unwrap_or_else(|| DocLayout { pages: vec![Page::default()], done: true, index: Vec::new(), labels: Vec::new() })
    }

    fn once(&mut self, doc: &Doc, view: View, budget: Option<Duration>) -> (DocLayout, Early, Even) {
        let started = Instant::now();
        let mut early: Early = Vec::new();
        let color = doc.looks.page.color;
        let mut setups = doc.section_pages().into_iter().map(|p| Rc::new(PageSetup { color, ..page_sane(&p) }));
        let env = Env { doc, show_changes: view.show_changes, show_hidden: view.show_hidden };
        let mut f = Frames::new(doc, setups.next().unwrap_or_default(), PageHf::new(env), self.early.clone(), self.even.clone());
        let (mut col_w, mut page_h, mut text_w) = (f.col_w, f.page_h(), f64::from(f.setup.text_width()));
        let ps = &doc.paras;
        let labels = block::labels_of(ps, doc);
        let body = doc.looks.body();
        let mut done = true;
        // The number of the next line, and the page that it was counted on.
        let (mut line_no, mut line_page) = (1u32, 0usize);
        // The looks by style are looked up often, and `of` copies one each time.
        let mut look_cache: HashMap<(Option<String>, PStyle), Rc<Look>> = HashMap::new();

        macro_rules! look {
            ($p:expr) => {{
                let p: &Para = $p;
                look_cache.entry((p.style_id.clone(), p.style)).or_insert_with(|| Rc::new(doc.looks.of(p))).clone()
            }};
        }
        macro_rules! kind {
            ($i:expr) => {
                kind!($i, &[][..])
            };
            ($i:expr, $zones:expr) => {{
                let i: usize = $i;
                let zones: &[Zone] = $zones;
                let p = &ps[i];
                let look = look!(p);
                let mut h = std::collections::hash_map::DefaultHasher::new();
                block::hash_para(&mut h, p);
                block::hash_look(&mut h, &look);
                let join = if block::may_have_box(p, &look) { block::joined(ps, i, &doc.looks) } else { block::Joined::default() };
                (units(col_w), doc.looks.tab.to_bits(), &labels[i], view, doc.footnotes.len(), join.before, join.after.map(f64::to_bits)).hash(&mut h);
                for z in zones {
                    ([z.x0, z.x1, z.y0, z.y1].map(f64::to_bits), z.whole).hash(&mut h);
                }
                if p.image.is_some() {
                    units(page_h).hash(&mut h);
                }
                if p.table.is_some() {
                    block::hash_look(&mut h, &body);
                }
                self.cached(h.finish(), || {
                    if let Some(im) = &p.image {
                        BlockKind::Picture(Rc::new(block::picture(p, im, col_w, page_h)))
                    } else if let Some(t) = &p.table {
                        BlockKind::Table(Rc::new(block::table(t, &body, col_w, page_h, env, 0)))
                    } else if let Some(t) = &p.text_box {
                        BlockKind::Box(Rc::new(block::text_box(t, p.align, &look, col_w)))
                    } else {
                        BlockKind::Text(Rc::new(block::paragraph(p, &look, col_w, &labels[i], join, env, zones, 0)))
                    }
                })
            }};
        }
        macro_rules! note {
            ($n:expr) => {{
                let n: usize = $n;
                let t = doc.footnotes.get(n - 1).map_or("", String::as_str);
                self.note(&notes::sup(n), t, &body, text_w, env)
            }};
        }

        // The end of the paragraphs that stand in a frame.
        let mut framed = 0;
        // The columns of the region that the text is in.
        let mut region: Option<(i32, f32)> = None;
        for (i, p) in ps.iter().enumerate() {
            if budget.is_some_and(|b| i % 16 == 0 && started.elapsed() > b) {
                done = false;
                break;
            }
            let unseen = !view.show_hidden && p.is_hidden();
            if unseen && p.table.is_some() {
                continue;
            }
            let own = columns_of(p);
            if own != region {
                let page = own.unwrap_or((f.page_cols.0, f.page_cols.1));
                f.next_band(page.0, page.1);
                region = own;
                col_w = f.col_w;
            }
            if p.page_break && !unseen && i > 0 && !(f.at_top() && f.col == 0) {
                f.new_page();
            }
            // The first page, a page after a page break and the first page of a section.
            let hard_top = !doc.looks.bare_top && f.at_top() && f.col == 0 && (i == 0 || (p.page_break && !doc.looks.skip_top) || ps[i - 1].section_break) && f.pages.last().is_some_and(|p| p.items.is_empty());
            let look = look!(p);
            let frame = if i < framed { None } else { geo::frame_of(p, &look) };
            if i < framed || frame.is_some() {
                if let Some(fr) = frame {
                    let wide = col_w;
                    let mut lay = |j: usize, w: f64| {
                        col_w = w;
                        match kind!(j) {
                            BlockKind::Text(l) => l,
                            _ => unreachable!("a frame has only text"),
                        }
                    };
                    let g = Framed::new(ps, i, &fr, wide, env, &mut lay);
                    col_w = wide;
                    if g.h <= f.frame() {
                        framed = g.end;
                        let at = |f: &Frames| art::spot_in(&fr.x, &fr.y, (g.w, g.h), &Area::page(&f.setup, f.column(), f.y));
                        let (mut x, mut y) = at(&f);
                        if fr.y.from == 2 && y + g.h > f.floor() - f.notes_h && !f.at_top() {
                            f.next_frame();
                            (x, y) = at(&f);
                        }
                        let zone = g.zone(&fr, x, y);
                        if !f.zones.contains(&zone) {
                            f.zones.push(zone);
                        }
                        let col = f.column();
                        if zone.y0 < f.y - 1.0 && zone.x0 < col.1 && zone.x1 > col.0 {
                            early.push((f.pages.len() - 1, i, zone));
                        }
                        for (k, (dy, lay)) in g.lays.into_iter().enumerate() {
                            let named: Vec<Rc<ParaLay>> = lay.lines.iter().flat_map(|l| l.notes.iter().copied()).map(|n| note!(n)).collect();
                            f.add_notes(named.into_iter());
                            f.put(Item::Text { para: i + k, first: 0, end: lay.lines.len(), x, y: y + dy, number: 0, lay });
                        }
                    }
                }
                if i < framed {
                    if p.section_break && i + 1 < ps.len() {
                        if let Some(s) = setups.next() {
                            f.next_section(s);
                            region = None;
                            (col_w, page_h, text_w) = (f.col_w, f.page_h(), f64::from(f.setup.text_width()));
                        }
                    }
                    continue;
                }
            }
            let kind = kind!(i);
            let (before, after) = spaces(ps, i, &look, &doc.looks);
            match kind {
                BlockKind::Picture(lay) => {
                    if lay.h > f.room() && !f.at_top() {
                        f.next_frame();
                    }
                    if !f.at_top() {
                        f.y += before;
                    }
                    f.clear(lay.x, lay.w, lay.h);
                    if lay.h > f.room() && !f.at_top() {
                        f.next_frame();
                    }
                    let (x, y) = (f.left(), f.y);
                    f.y += lay.h + after;
                    f.put(Item::Picture { para: i, lay, x, y });
                }
                BlockKind::Box(lay) => {
                    if lay.h + 8.0 > f.room() && !f.at_top() {
                        f.next_frame();
                    }
                    let (x, y) = (f.left(), f.y + 4.0);
                    f.y += lay.h + 12.0;
                    f.put(Item::Box { para: i, lay, x, y });
                }
                BlockKind::Table(lay) => {
                    let (above, below) = p.table.as_ref().and_then(|t| t.place.as_ref()).map_or((0.0, 0.0), |t| (f64::from(t.over), f64::from(t.under)));
                    let whole = (lay.width(), lay.height());
                    let float = p.table.as_ref().and_then(|t| t.place.as_ref()?.float).filter(|_| whole.1 <= f.frame());
                    if let Some(fl) = float {
                        // The table stands on the page, and the text goes around it.
                        let at = |f: &Frames| art::spot_in(&fl.x, &fl.y, whole, &Area::page(&f.setup, f.column(), f.y));
                        let (mut x, mut y) = at(&f);
                        if fl.y.from == 2 && y + whole.1 > f.floor() - f.notes_h && !f.at_top() {
                            f.next_frame();
                            (x, y) = at(&f);
                        }
                        let r = fl.room.map(f64::from);
                        let zone = Zone { x0: x - r[0], x1: x + whole.0 + r[2], y0: y - r[1], y1: y + whole.1 + r[3], whole: false };
                        if !f.zones.contains(&zone) {
                            f.zones.push(zone);
                        }
                        let col = f.column();
                        if zone.y0 < f.y - 1.0 && zone.x0 < col.1 && zone.x1 > col.0 {
                            early.push((f.pages.len() - 1, i, zone));
                        }
                        for row in 0..lay.rows() {
                            let named: Vec<Rc<ParaLay>> = lay.cells.iter().filter(|k| k.r == row).flat_map(|k| k.notes.iter().copied()).map(|n| note!(n)).collect();
                            f.add_notes(named.into_iter());
                            let h = lay.ys[row + 1] - lay.ys[row];
                            f.put(Item::Row { para: i, lay: lay.clone(), row, x: x - lay.left(), y: y + lay.ys[row], from: 0.0, h, seen: (0.0, h), repeated: false, closes: false });
                        }
                        continue;
                    }
                    if !f.at_top() {
                        f.y += above;
                    }
                    f.clear(lay.left(), lay.width(), lay.ys.get(1).copied().unwrap_or(0.0));
                    for row in 0..lay.rows() {
                        let row_notes: Vec<Rc<ParaLay>> = lay.cells.iter().filter(|k| k.r == row).flat_map(|k| k.notes.iter().copied()).map(|n| note!(n)).collect();
                        let extra: f64 = row_notes.iter().map(|n| n.height + 2.0).sum::<f64>() + if row_notes.is_empty() { 0.0 } else { NOTE_GAP };
                        let h = lay.ys[row + 1] - lay.ys[row];
                        let head = if lay.repeat_header && row > 0 { lay.ys[1] } else { 0.0 };
                        let turn = |f: &mut Frames| {
                            if let Some(Item::Row { para, closes, .. }) = f.pages.last_mut().and_then(|p| p.items.last_mut()) {
                                *closes = *para == i;
                            }
                            f.next_frame();
                            if head > 0.0 && head < f.frame() / 2.0 {
                                let (x, y) = (f.left(), f.y);
                                f.put(Item::Row { para: i, lay: lay.clone(), row: 0, x, y, from: 0.0, h: head, seen: (0.0, head), repeated: true, closes: false });
                                f.y += head;
                            }
                        };
                        // Each piece of a row keeps the space of its cells over and under its text.
                        let pad = |k: usize| lay.cells.iter().filter(|c| c.r == row).map(|c| c.pads[k]).fold(0.0, f64::max);
                        let (over, under) = (pad(0), pad(2));
                        let fits_part = lay.first_part[row].is_some_and(|p| p + extra <= f.room() && row_cut(&lay, row, 0.0, f.room() - extra - under) > 0.5);
                        // A row whose text all fits, with only empty space over the end of the page, moves as a whole: there is no line
                        // to go on with on the next page. The repeated first row stays with the row after it.
                        let fits_part = fits_part && text_end(&lay, row) + under > f.room() - extra;
                        let next = if row == 0 && lay.repeat_header && lay.rows() > 1 { lay.first_part[1].unwrap_or(lay.ys[2] - lay.ys[1]) } else { 0.0 };
                        let alone = next > 0.0 && h + next + extra > f.room() && h + next + extra <= f.frame();
                        if (h + extra > f.room() || alone) && !f.at_top() && h + extra <= f.frame() - head && !fits_part {
                            turn(&mut f);
                        }
                        f.add_notes(row_notes.into_iter());
                        // A row taller than a page goes on over pages, cut between lines.
                        let (mut from, mut fresh) = (0.0, f.at_top());
                        // A damaged file can ask for a row of any height: empty space goes on over some pages and not for ever.
                        let h = h.min(text_end(&lay, row) + under + f.frame().max(1.0) * 20.0);
                        loop {
                            let lead = if from > 0.0 { over } else { 0.0 };
                            let (x, y, room) = (f.left(), f.y, f.room());
                            let piece = |h: f64, seen: (f64, f64)| Item::Row { para: i, lay: lay.clone(), row, x, y, from: from - lead, h, seen, repeated: false, closes: false };
                            let rest = lead + h - from;
                            if rest <= room + 0.01 {
                                f.put(piece(rest, (from, h)));
                                f.y += rest;
                                break;
                            }
                            let cut = row_cut(&lay, row, from, room - lead - under);
                            if cut > from + 0.5 {
                                f.put(piece(lead + cut - from + under, (from, cut)));
                                from = next_text(&lay, row, cut);
                            } else if fresh {
                                // Nothing fits even on an empty page: cut where the page ends.
                                let part = (room - lead).max(1.0);
                                f.put(piece(lead + part, (from, from + part)));
                                from += part;
                            }
                            turn(&mut f);
                            fresh = true;
                        }
                    }
                    f.y += below;
                }
                // A paragraph of hidden text takes no place.
                BlockKind::Text(_) if unseen => {}
                BlockKind::Text(lay) => {
                    let (keep_next, keep_lines, widow) = p.keeps(&look);
                    if keep_next && !f.at_top() {
                        let mut need = 0.0f64;
                        let mut j = i;
                        while j < ps.len() && need <= f.frame() {
                            let q = &ps[j];
                            if q.is_block() {
                                if let (true, BlockKind::Table(t)) = (j > i, kind!(j)) {
                                    need += t.first_part.first().copied().flatten().unwrap_or(t.ys.get(1).copied().unwrap_or(0.0));
                                }
                                break;
                            }
                            let BlockKind::Text(b) = kind!(j) else { break };
                            let l = look!(q);
                            let (kn, kl, wc) = q.keeps(&l);
                            let (bf, af) = spaces(ps, j, &l, &doc.looks);
                            let bf = if j > i { bf } else { 0.0 };
                            if j > i && !kn {
                                let hs: Vec<f32> = b.lines.iter().map(|l| l.height as f32).collect();
                                need += bf + f64::from(paging::kept_height(&hs, kl, wc));
                                break;
                            }
                            need += bf + b.over + b.height + b.under + af;
                            if !kn {
                                break;
                            }
                            j += 1;
                        }
                        if paging::break_before(need as f32, (f.room() + lay.slack - before) as f32, f.frame() as f32, false) {
                            f.next_frame();
                        }
                    }
                    // Space over the first paragraph of a page counts only where the page is new on purpose.
                    if !f.at_top() || hard_top {
                        f.y += before;
                    }
                    let start = f.y;
                    // The objects of the paragraph, and the text around all objects of the page.
                    let mut lay = lay;
                    let base = lay.clone();
                    let own = |f: &Frames, lay: &ParaLay| -> Vec<Placed> {
                        lay.floats
                            .iter()
                            .map(|l| {
                                let (x, y) = l.place(&Area::page(&f.setup, f.column(), f.y));
                                Placed { para: i, lay: l.clone(), x, y }
                            })
                            .collect()
                    };
                    let mut placed = own(&f, &lay);
                    // Objects over their paragraph are among the zones already.
                    let add = |f: &mut Frames, fresh: &[Zone]| {
                        let new: Vec<Zone> = fresh.iter().filter(|z| !f.zones.contains(z)).copied().collect();
                        f.zones.extend(&new);
                        new.len()
                    };
                    let mut fresh: Vec<Zone> = placed.iter().filter_map(|p| p.lay.zone((p.x, p.y))).collect();
                    let added = add(&mut f, &fresh);
                    f.y += lay.over;
                    let near = {
                        let hidden: Vec<Zone> = fresh.iter().filter(|z| art::passes(p, z, start)).map(|z| z.from(f.left(), f.y)).collect();
                        let mut near = f.zones_at(f.y, lay.height);
                        near.retain(|z| !hidden.contains(z));
                        near
                    };
                    if !near.is_empty() {
                        if let BlockKind::Text(l) = kind!(i, &near) {
                            lay = l;
                        }
                    }
                    // A line and the footnotes that it names go on one page, so they count together.
                    let with_notes = lay.lines.iter().any(|l| !l.notes.is_empty());
                    macro_rules! heights {
                        ($lay:expr) => {
                            $lay.lines
                                .iter()
                                .enumerate()
                                .map(|(k, l)| ($lay.gap(k) + l.height + l.notes.iter().map(|&n| note!(n).height + 2.0).sum::<f64>() + if l.notes.is_empty() { 0.0 } else { NOTE_GAP }) as f32)
                                .collect::<Vec<f32>>()
                        };
                    }
                    let mut heights = heights!(lay);
                    let total: f64 = heights.iter().map(|h| f64::from(*h)).sum();
                    let room = f.room() + lay.slack.max(0.05);
                    let mut plan = if total <= room { vec![heights.len() as u32] } else { paging::split_lines(&heights, room as f32, (f.frame() + lay.slack) as f32, f.at_top(), keep_lines, widow) };
                    if plan.first() == Some(&0) && (!near.is_empty() || !placed.is_empty()) {
                        // The paragraph goes to the next page as a whole, and its objects with it.
                        f.zones.truncate(f.zones.len() - added);
                        f.next_frame();
                        placed = own(&f, &base);
                        fresh = placed.iter().filter_map(|p| p.lay.zone((p.x, p.y))).collect();
                        add(&mut f, &fresh);
                        let near = f.zones_at(f.y, base.height);
                        lay = if near.is_empty() { base } else if let BlockKind::Text(l) = kind!(i, &near) { l } else { base };
                        heights = heights!(lay);
                        plan = paging::split_lines(&heights, (f.room() + lay.slack) as f32, (f.frame() + lay.slack) as f32, true, keep_lines, widow);
                    }
                    let _ = heights;
                    // An object over the start of its paragraph concerns the text before it.
                    let (page, col) = (f.pages.len() - 1, f.column());
                    early.extend(fresh.iter().filter(|z| z.y0 < start - 1.0 && z.x0 < col.1 && z.x1 > col.0).map(|z| (page, i, *z)));
                    if let Some(p) = f.pages.last_mut() {
                        p.floats.append(&mut placed);
                    }
                    let mut line = 0usize;
                    for (k, n) in plan.iter().enumerate() {
                        if k > 0 {
                            f.next_frame();
                        }
                        let end = (line + *n as usize).min(lay.lines.len());
                        if end <= line {
                            continue;
                        }
                        if with_notes {
                            let named: Vec<usize> = lay.lines[line..end].iter().flat_map(|l| l.notes.iter().copied()).collect();
                            let all: Vec<Rc<ParaLay>> = named.into_iter().map(|n| note!(n)).collect();
                            f.add_notes(all.into_iter());
                        }
                        // On a new page there is no empty room over the first line.
                        if k == 0 {
                            f.y += lay.gap(line);
                        }
                        let (x, y) = (f.left(), f.y);
                        if f.setup.line_restart && line_page != f.pages.len() {
                            line_no = 1;
                        }
                        line_page = f.pages.len();
                        let counted = !(p.no_line_numbers || look.no_line_numbers);
                        f.put(Item::Text { para: i, lay: lay.clone(), first: line, end, x, y, number: if counted { line_no } else { 0 } });
                        if counted {
                            line_no += (end - line) as u32;
                        }
                        f.y += lay.span(line, end);
                        line = end;
                    }
                    if lay.rule != 0 {
                        f.y += 5.0;
                    }
                    f.y += lay.under + after;
                }
            }
            if p.section_break && i + 1 < ps.len() {
                if let Some(s) = setups.next() {
                    f.next_section(s);
                    region = None;
                    (col_w, page_h, text_w) = (f.col_w, f.page_h(), f64::from(f.setup.text_width()));
                }
            }
        }
        if done && !doc.endnotes.is_empty() {
            if region.is_some() {
                f.next_band(f.page_cols.0, f.page_cols.1);
                col_w = f.col_w;
            }
            if doc.looks.end_page {
                f.new_page();
            } else {
                f.y += 12.0;
            }
            for (k, t) in doc.endnotes.iter().enumerate() {
                let lay = self.note(&documents_core::doc::endnotes::sup(k + 1), t, &body, col_w, env);
                if lay.height > f.room() && !f.at_top() {
                    f.next_frame();
                }
                let (x, y) = (f.left(), f.y);
                f.y += lay.height + 2.0;
                f.put(Item::Note { lay, x, y });
            }
        }
        f.finish_page();
        let (pages, even) = (f.pages, f.even);
        if done {
            // What was not used in the last two runs goes (two, so that Undo finds its paragraphs).
            let run = self.run;
            self.cache.retain(|_, v| run.wrapping_sub(v.1) < 2);
        }
        let mut index = vec![Vec::new(); ps.len()];
        for (pi, page) in pages.iter().enumerate() {
            for (ii, it) in page.items.iter().enumerate() {
                if let (Some(p), false) = (it.para(), matches!(it, Item::Row { repeated: true, .. })) {
                    index[p].push((pi as u32, ii as u32));
                }
            }
        }
        (DocLayout { pages, done, index, labels }, early, even)
    }
}

thread_local! {
    static EMPTY: Doc = Doc::new(Vec::new(), documents_core::doc::Looks::default());
}

/// Where the last line of text in a row ends.
fn text_end(t: &TableLay, row: usize) -> f64 {
    t.cells.iter().filter(|k| k.r == row).map(|k| t.content_y(k) + k.blocks.last().map_or(0.0, |b| b.y + b.h)).fold(0.0, f64::max)
}

/// The top and the bottom of each line and each picture in a row.
fn row_lines(t: &TableLay, row: usize) -> Vec<(f64, f64)> {
    let mut edges: Vec<(f64, f64)> = Vec::new();
    for k in t.cells.iter().filter(|k| k.r == row) {
        let y0 = t.content_y(k);
        for b in &k.blocks {
            match &b.kind {
                BlockKind::Text(p) => edges.extend(p.lines.iter().map(|l| (y0 + b.y + l.top, y0 + b.y + l.top + l.height))),
                // A table in a cell goes on over pages line by line too.
                BlockKind::Table(t) => {
                    for r in 0..t.rows() {
                        let top = y0 + b.y + t.ys[r];
                        let had = edges.len();
                        edges.extend(row_lines(t, r).into_iter().map(|(a, z)| (top + a, top + z)));
                        if edges.len() == had {
                            edges.push((top, y0 + b.y + t.ys[r + 1]));
                        }
                    }
                }
                _ => edges.push((y0 + b.y, y0 + b.y + b.h)),
            }
        }
    }
    edges
}

/// Where a row is cut: under the last line that ends in `room`, so that no line of any cell is cut in two. `from`: nothing fits.
fn row_cut(t: &TableLay, row: usize, from: f64, room: f64) -> f64 {
    let limit = from + room;
    let edges = row_lines(t, row);
    let ok = |c: f64| !edges.iter().any(|(a, b)| *a < c - 0.01 && *b > c + 0.01);
    let cut = edges.iter().map(|e| e.1).filter(|c| *c <= limit && *c > from && ok(*c)).fold(from, f64::max);
    // Only empty space is left of a very high row.
    if cut <= from && ok(limit) { limit.max(from) } else { cut }
}

/// Where the text goes on after a cut.
fn next_text(t: &TableLay, row: usize, cut: f64) -> f64 {
    let next = row_lines(t, row).iter().map(|e| e.0).filter(|a| *a >= cut - 0.01).fold(f64::MAX, f64::min);
    if next == f64::MAX { cut } else { next }
}

/// One run of lines on a page with its address: the parts that an editor works with.
pub struct Wave {
    pub at: Addr,
    pub word: std::ops::Range<usize>,
    pub x: f64,
    /// The baseline.
    pub y: f64,
    pub width: f64,
    /// About the size of the letters, in points.
    pub size: f64,
}

pub struct Frag<'a> {
    pub at: Addr,
    pub lay: &'a ParaLay,
    pub first: usize,
    pub end: usize,
    pub x: f64,
    pub y: f64,
    /// Left and right edge of the column or cell.
    pub span: (f64, f64),
}

impl Frag<'_> {
    pub fn line_y(&self, k: usize) -> f64 {
        self.y + self.lay.lines[k].top - self.lay.lines[self.first].top
    }
}

impl DocLayout {
    /// What the fields in the header of a page show.
    pub fn facts(&self, doc: &Doc, page: usize) -> documents_core::doc::hf::PageFacts {
        let numbers = documents_core::doc::hf::page_numbers(doc, self.pages.iter().take(page + 1).map(|p| p.section));
        let paras = || self.pages.get(page).into_iter().flat_map(|p| &p.items).filter_map(Item::para);
        documents_core::doc::hf::PageFacts {
            number: numbers.last().cloned().unwrap_or_else(|| (page + 1).to_string()),
            pages: self.pages.len().to_string(),
            paras: (paras().min().unwrap_or(0), paras().max().map_or(0, |p| p + 1)),
        }
    }

    pub fn size(&self, page: usize) -> (f64, f64) {
        let s = self.setup(page);
        (f64::from(s.w), f64::from(s.h))
    }

    /// The paper and the margins of a page. A page that is not there has those of the last one.
    pub fn setup(&self, page: usize) -> &PageSetup {
        // There is always one page.
        &self.pages[page.min(self.pages.len() - 1)].setup
    }

    /// The first page that a body paragraph is on.
    pub fn page_of(&self, para: usize) -> Option<usize> {
        self.index.get(para)?.first().map(|(p, _)| *p as usize)
    }

    fn item_frags<'a>(it: &'a Item, out: &mut Vec<Frag<'a>>) {
        match it {
            Item::Text { para, lay, first, end, x, y, .. } => {
                let w = lay.x + pt(lay.layout.width());
                out.push(Frag { at: Addr::body(*para), lay, first: *first, end: *end, x: *x + lay.x, y: *y, span: (*x, *x + w) });
            }
            Item::Row { para, lay, row, x, y, from, seen, repeated: false, .. } => {
                for k in lay.cells.iter().filter(|k| k.r == *row) {
                    let y0 = lay.content_y(k) - from;
                    for b in &k.blocks {
                        let BlockKind::Text(p) = &b.kind else { continue };
                        // Only the lines of this piece of the row (a merged cell may go on under it).
                        let max = if k.rs > 1 { f64::MAX } else { seen.1 - from + 0.5 };
                        let seen = |l: &block::Line| y0 + b.y + l.top >= seen.0 - from - 0.5 && y0 + b.y + l.top + l.height * 0.5 <= max;
                        let Some(first) = p.lines.iter().position(seen) else { continue };
                        let end = p.lines.iter().rposition(seen).map_or(first, |e| e + 1);
                        out.push(Frag {
                            at: Addr::cell(*para, k.r, k.c, b.para),
                            lay: p,
                            first,
                            end,
                            x: x + k.x + k.pads[1] + p.x,
                            y: y + y0 + b.y + p.lines[first].top,
                            span: (x + k.x, x + k.x + k.w),
                        });
                    }
                }
            }
            _ => {}
        }
    }

    /// Every piece of text on a page.
    pub fn frags(&self, page: usize) -> Vec<Frag<'_>> {
        let mut out = Vec::new();
        if let Some(p) = self.pages.get(page) {
            p.items.iter().for_each(|it| Self::item_frags(it, &mut out));
        }
        out
    }

    fn frags_of(&self, para: usize) -> Vec<(usize, Frag<'_>)> {
        let mut out = Vec::new();
        for (p, i) in self.index.get(para).map_or(&[][..], Vec::as_slice) {
            let mut v = Vec::new();
            Self::item_frags(&self.pages[*p as usize].items[*i as usize], &mut v);
            out.extend(v.into_iter().map(|f| (*p as usize, f)));
        }
        out
    }

    /// The words of a page that get a wavy line: `wrong` gives the ranges of a paragraph. Each comes as (where, range, left,
    /// baseline, width, size of the letters); a word that goes on in the next line comes two times.
    pub fn waves(&self, page: usize, wrong: &mut dyn FnMut(&Addr) -> Rc<Vec<std::ops::Range<usize>>>) -> Vec<Wave> {
        let mut out = Vec::new();
        for f in self.frags(page) {
            let words = wrong(&f.at);
            if words.is_empty() {
                continue;
            }
            for k in f.first..f.end {
                let l = &f.lay.lines[k];
                let i = |v: usize| (v - l.from) as i32;
                let end = l.start + l.len;
                let first = words.partition_point(|w| w.end <= l.start);
                let origin = l.line.x_ranges(i(l.start), i(end)).first().copied().unwrap_or(0);
                for w in words[first..].iter().take_while(|w| w.start < end) {
                    for r in l.line.x_ranges(i(w.start.max(l.start)), i(w.end.min(end))).as_chunks::<2>().0 {
                        let size = (l.height * 0.75).clamp(4.0, 40.0);
                        out.push(Wave { at: f.at, word: w.clone(), x: f.x + l.x + pt(r[0] - origin), y: f.line_y(k) + l.base, width: pt(r[1] - r[0]), size });
                    }
                }
            }
        }
        out
    }

    /// The box of a picture, a text box or a table on its first page.
    pub fn object_rect(&self, para: usize) -> Option<(usize, (f64, f64, f64, f64))> {
        let v = self.index.get(para)?;
        let (p, i) = v.first()?;
        let mut r = self.pages[*p as usize].items[*i as usize].rect();
        for (q, j) in v.iter().skip(1).filter(|(q, _)| q == p) {
            let o = self.pages[*q as usize].items[*j as usize].rect();
            r.3 = (o.1 + o.3 - r.1).max(r.3);
        }
        Some((*p as usize, r))
    }

    /// Where the caret for a position is.
    pub fn caret(&self, pos: Pos) -> Option<Place> {
        let mut best = None;
        for (page, f) in self.frags_of(pos.at.para).into_iter().filter(|(_, f)| f.at == pos.at) {
            for k in f.first..f.end {
                let l = &f.lay.lines[k];
                if l.start <= pos.off && pos.off <= l.start + l.len {
                    let x = f.x + l.x + l.x_of(pos.off);
                    best = Some(Place { page, x, y: f.line_y(k), h: l.height });
                }
            }
        }
        best.or_else(|| {
            let (page, (x, y, w, h)) = self.object_rect(pos.at.para)?;
            Some(Place { page, x: if pos.off == 0 { x } else { x + w }, y, h: h.min(400.0) })
        })
    }

    /// The objects at a point of a page that stand on the page and not in a line: the paragraph of each, and which of the objects
    /// of that paragraph it is. The one that is on top comes first.
    pub fn floats_at(&self, page: usize, x: f64, y: f64) -> Vec<(usize, usize)> {
        let Some(p) = self.pages.get(page) else { return Vec::new() };
        let mut out = Vec::new();
        for (i, o) in p.floats.iter().enumerate() {
            if x >= o.x && x <= o.x + o.lay.art.w && y >= o.y && y <= o.y + o.lay.art.h {
                out.insert(0, (o.para, p.floats[..i].iter().filter(|q| q.para == o.para).count()));
            }
        }
        out
    }

    /// Whether a point of a page is on the text from `pos` to `end` in one line.
    pub fn is_on(&self, page: usize, (x, y): (f64, f64), pos: Pos, end: usize) -> bool {
        let Some((a, b)) = self.caret(pos).zip(self.caret(Pos::new(pos.at, end))) else { return false };
        a.page == page && b.page == page && x >= a.x.min(b.x) && x <= a.x.max(b.x) && y >= b.y && y <= b.y + b.h
    }

    /// First and last position of the line that a position is on.
    pub fn line_ends(&self, pos: Pos) -> (usize, usize) {
        let mut best = (pos.off, pos.off);
        for (_, f) in self.frags_of(pos.at.para).into_iter().filter(|(_, f)| f.at == pos.at) {
            for l in &f.lay.lines[f.first..f.end] {
                if l.start <= pos.off && pos.off <= l.start + l.len {
                    let text = f.lay.layout.text();
                    let s = text.get(l.start..l.start + l.len).unwrap_or("");
                    // The space at a soft break belongs to this line, but the caret after it is on the next one.
                    let soft = l.start + l.len < f.lay.text_len && !text[l.start + l.len..].starts_with('\n');
                    let end = if soft { l.start + s.trim_end_matches(' ').len().max(s.len().saturating_sub(1)) } else { l.start + l.len };
                    best = (l.start, end);
                }
            }
        }
        best
    }

    fn at_x(f: &Frag, k: usize, x: f64) -> usize {
        let l = &f.lay.lines[k];
        if l.len == 0 {
            return l.start;
        }
        let (index, trailing) = l.at_x(x - f.x - l.x);
        let text = f.lay.layout.text();
        let mut off = index.min(text.len());
        for _ in 0..trailing {
            off += text[off..].chars().next().map_or(0, char::len_utf8);
        }
        let end = l.start + l.len;
        // At a soft break the end of the line is also the start of the next: stay on this line.
        if off >= end && end < f.lay.text_len && !text[end..].starts_with('\n') {
            off = end - text[l.start..end].chars().next_back().map_or(0, char::len_utf8);
        }
        off.min(end)
    }

    /// What is at a point of a page. Outside of the text it gives the nearest place.
    pub fn hit(&self, page: usize, x: f64, y: f64) -> Option<Hit> {
        let p = self.pages.get(page)?;
        let away = |a: f64, lo: f64, hi: f64| (lo - a).max(a - hi).max(0.0);
        let near = p
            .items
            .iter()
            .filter(|i| i.para().is_some() && !matches!(i, Item::Row { repeated: true, .. }))
            .map(|i| (i, i.rect()))
            // A column beside the point is nearer than a line over it.
            .min_by(|(_, a), (_, b)| {
                let d = |r: &(f64, f64, f64, f64)| away(y, r.1, r.1 + r.3) + 3.0 * away(x, r.0 - 12.0, r.0 + r.2 + 12.0);
                d(a).total_cmp(&d(b))
            })?;
        let (it, r) = near;
        let on = away(x, r.0, r.0 + r.2) == 0.0 && away(y, r.1, r.1 + r.3) == 0.0;
        let para = it.para()?;
        if matches!(it, Item::Picture { .. } | Item::Box { .. }) {
            let after = if on { x > r.0 + r.2 / 2.0 } else { y > r.1 + r.3 || x > r.0 + r.2 };
            return Some(Hit { pos: Pos::new(Addr::body(para), usize::from(after)), object: on.then_some(para), inside: on });
        }
        let mut fr = Vec::new();
        Self::item_frags(it, &mut fr);
        // In a table: the cell of the point first, then the nearest line in it.
        let best = fr.iter().min_by(|a, b| {
            let d = |f: &Frag| {
                let bottom = f.line_y(f.end - 1) + f.lay.lines[f.end - 1].height;
                1000.0 * away(x, f.span.0, f.span.1) + away(y, f.y, bottom)
            };
            d(a).total_cmp(&d(b))
        });
        let Some(f) = best else { return Some(Hit { pos: Pos::new(Addr::body(para), 0), object: None, inside: false }) };
        let k = (f.first..f.end).find(|&k| y < f.line_y(k) + f.lay.lines[k].height).unwrap_or(f.end - 1);
        let l = &f.lay.lines[k];
        let inside = on && x >= f.x + l.x - 2.0 && x <= f.x + l.x + l.width + 2.0;
        Some(Hit { pos: Pos::new(f.at, Self::at_x(f, k, x)), object: None, inside })
    }

    /// The position one line up or down, as near to `goal` (an x on the page) as possible.
    pub fn vertical(&self, pos: Pos, down: bool, goal: f64) -> Option<Pos> {
        let c = self.caret(pos)?;
        let mut page = c.page;
        let mut from = if down { c.y + c.h - 0.5 } else { c.y + 0.5 };
        loop {
            let fr = self.frags(page);
            let mut best: Option<(f64, usize, usize)> = None;
            for (i, f) in fr.iter().enumerate() {
                for k in f.first..f.end {
                    let (top, h) = (f.line_y(k), f.lay.lines[k].height);
                    let dy = if down { top - from } else { from - (top + h) };
                    if dy < -0.6 {
                        continue;
                    }
                    let dx = (f.span.0 - goal).max(goal - f.span.1).max(0.0);
                    let d = dy + 3.0 * dx;
                    if best.is_none_or(|b| d < b.0) {
                        best = Some((d, i, k));
                    }
                }
            }
            if let Some((_, i, k)) = best {
                return Some(Pos::new(fr[i].at, Self::at_x(&fr[i], k, goal)));
            }
            if down {
                page += 1;
                from = 0.0;
                if page >= self.pages.len() {
                    return None;
                }
            } else {
                page = page.checked_sub(1)?;
                from = self.size(page).1;
            }
        }
    }

    /// The boxes to mark for a selection from `a` to `b` in one story (a <= b), as (page, x, y, w, h).
    pub fn marked(&self, a: Pos, b: Pos) -> Vec<(usize, f64, f64, f64, f64)> {
        let mut out = Vec::new();
        for para in a.at.para..=b.at.para {
            if a.at.cell.is_none() {
                // Whole tables and pictures between the ends.
                let whole = (para > a.at.para || a.off == 0) && (para < b.at.para || b.off > 0);
                for (p, i) in self.index.get(para).map_or(&[][..], Vec::as_slice) {
                    let it = &self.pages[*p as usize].items[*i as usize];
                    if whole && !matches!(it, Item::Text { .. }) {
                        let r = it.rect();
                        out.push((*p as usize, r.0, r.1, r.2, r.3));
                    }
                }
            }
            for (page, f) in self.frags_of(para) {
                if !f.at.same_story(&a.at) {
                    continue;
                }
                let key = (f.at.para, f.at.sub);
                let (ka, kb) = ((a.at.para, a.at.sub), (b.at.para, b.at.sub));
                if key < ka || key > kb {
                    continue;
                }
                let from = if key == ka { a.off } else { 0 };
                let to = if key == kb { b.off } else { usize::MAX };
                for k in f.first..f.end {
                    let l = &f.lay.lines[k];
                    let (s, e) = (l.start.max(from), (l.start + l.len).min(to));
                    // A line break inside the selection shows as a small box after the text.
                    let brk = to > l.start + l.len && from <= l.start + l.len && k + 1 == f.lay.lines.len() && key < kb;
                    if s > e || (s == e && !brk) {
                        continue;
                    }
                    let (y, h) = (f.line_y(k), l.height);
                    if s < e {
                        // Text of two directions gives more than one range. The ranges count from the left of the line.
                        let (from, i) = (l.from, |v: usize| v as i32);
                        let origin = l.line.x_ranges(i(l.start - from), i(l.start + l.len - from)).first().copied().unwrap_or(0);
                        for r in l.line.x_ranges(i(s - from), i(e - from)).as_chunks::<2>().0 {
                            out.push((page, f.x + l.x + pt(r[0] - origin), y, pt(r[1] - r[0]), h));
                        }
                    }
                    if brk {
                        out.push((page, f.x + l.x + l.width, y, 4.0, h));
                    }
                }
            }
        }
        out
    }

    /// The blocks of a cell, for pictures in it.
    pub fn table(&self, para: usize) -> Option<&Rc<TableLay>> {
        let (p, i) = self.index.get(para)?.first()?;
        match &self.pages[*p as usize].items[*i as usize] {
            Item::Row { lay, .. } => Some(lay),
            _ => None,
        }
    }

    /// A number that changes when the drawing of a page changes.
    pub fn signature(&self, page: usize) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        if let Some(p) = self.pages.get(page) {
            (p.section, format!("{:?}", p.setup), p.notes_rule.map(f64::to_bits)).hash(&mut h);
            for o in &p.floats {
                (Rc::as_ptr(&o.lay) as usize, o.x.to_bits(), o.y.to_bits()).hash(&mut h);
            }
            for it in &p.items {
                let r = it.rect();
                [r.0, r.1, r.2, r.3].iter().for_each(|v| v.to_bits().hash(&mut h));
                match it {
                    Item::Text { lay, first, end, number, .. } => (lay.id, first, end, number).hash(&mut h),
                    Item::Row { lay, row, from, closes, .. } => (lay.id, row, from.to_bits(), closes).hash(&mut h),
                    Item::Picture { lay, .. } => lay.id.hash(&mut h),
                    Item::Box { lay, .. } => lay.id.hash(&mut h),
                    Item::Note { lay, .. } => lay.id.hash(&mut h),
                }
            }
        }
        h.finish()
    }
}

/// The blocks of a story, for callers outside this module.
pub type Blocks = Vec<Block>;
