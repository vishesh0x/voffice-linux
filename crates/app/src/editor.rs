//! What a document window needs from the view of each kind of file.

use crate::strip::Zoom;
use documents_core::macros::cells::Functions;
use documents_core::macros::press::Press;
use documents_core::macros::remote::Work;
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use voffice_draw::export::Pages;
use voffice_files::Content;

type Say = Box<dyn Fn(&str)>;

/// A press on a button or on another thing of the document that starts a macro.
pub struct Pressed {
    pub press: Press,
    /// The code name of the sheet; empty in a text document.
    pub module: String,
    /// The name of the button, and its words.
    pub name: String,
    pub text: String,
}

/// The way from an editor back to its window.
#[derive(Default)]
pub struct Host {
    window: glib::WeakRef<adw::ApplicationWindow>,
    changed: RefCell<Option<Box<dyn Fn()>>>,
    folio: RefCell<Option<Box<dyn Fn()>>>,
    say: RefCell<Option<Say>>,
    stamp: RefCell<Option<Say>>,
    press: RefCell<Option<Box<dyn Fn(Pressed) -> bool>>>,
    /// The file has macros that a button can start.
    pub macros: Cell<bool>,
    /// The folder of the file. Dialogs for files start there.
    pub folder: RefCell<Option<std::path::PathBuf>>,
}

impl Host {
    pub fn window(&self) -> Option<adw::ApplicationWindow> {
        self.window.upgrade()
    }

    /// A dialog for a file or a folder that starts in the folder of the document.
    pub fn dialog(&self, title: &str) -> gtk::FileDialog {
        let d = gtk::FileDialog::builder().title(&*crate::i18n::t(title)).build();
        if let Some(p) = &*self.folder.borrow() {
            d.set_initial_folder(Some(&gio::File::for_path(p)));
        }
        d
    }

    /// The document changed.
    pub fn changed(&self) {
        if let Some(f) = &*self.changed.borrow() {
            f();
        }
        self.folio();
    }

    /// The page, the selection or the zoom changed.
    pub fn folio(&self) {
        if let Some(f) = &*self.folio.borrow() {
            f();
        }
    }

    /// A short message in the bar at the bottom.
    pub fn say(&self, t: &str) {
        if let Some(f) = &*self.say.borrow() {
            f(&crate::i18n::t(t));
        }
    }

    /// The rubber stamp: only for a first save, an export, and a PDF tool that is done.
    pub fn stamp(&self, t: &str) {
        if let Some(f) = &*self.stamp.borrow() {
            f(&crate::i18n::t(t));
        }
    }

    /// A button of the document is pressed. False: it starts nothing, and the press is one like any other.
    pub fn press(&self, p: impl FnOnce() -> Option<Pressed>) -> bool {
        self.macros.get() && p().is_some_and(|p| self.press.borrow().as_ref().is_some_and(|f| f(p)))
    }

    pub fn on_press(&self, f: impl Fn(Pressed) -> bool + 'static) {
        self.press.replace(Some(Box::new(f)));
    }

    pub fn connect(&self, w: &adw::ApplicationWindow, changed: impl Fn() + 'static, folio: impl Fn() + 'static, say: impl Fn(&str) + 'static, stamp: impl Fn(&str) + 'static) {
        self.window.set(Some(w));
        self.changed.replace(Some(Box::new(changed)));
        self.folio.replace(Some(Box::new(folio)));
        self.say.replace(Some(Box::new(say)));
        self.stamp.replace(Some(Box::new(stamp)));
    }
}

/// What the bar at the bottom shows.
#[derive(Default, Clone, PartialEq)]
pub struct Folio {
    /// "Page 2 of 14", or the sheet's selection.
    pub place: String,
    /// Words, or the sum of the selected cells.
    pub count: String,
    /// The zoom in percent.
    pub zoom: f64,
}

/// How the find bar looks for text.
#[derive(Default, Clone, PartialEq)]
pub struct Query {
    pub text: String,
    pub case: bool,
    pub whole: bool,
}

pub trait Editor {
    /// The part that shows the document.
    fn view(&self) -> gtk::Widget;
    /// The row of tools over the document.
    fn tools(&self) -> Option<gtk::Widget>;
    /// The list at the side: headings, slides or pages.
    fn side(&self) -> Option<gtk::Widget>;
    /// The window opens with the list at the side.
    fn side_first(&self) -> bool {
        false
    }
    /// The window became very low, or high again: the parts beside the document give their space to it.
    fn short(&self, _low: bool) {}
    /// The commands, with the prefix "ed".
    fn actions(&self) -> gio::SimpleActionGroup;
    /// Takes over what is still being typed (a cell, a slide's text).
    fn commit(&self) {}
    /// Lends the content for a save.
    fn with_content(&self, f: &mut dyn FnMut(&mut Content));
    /// A number for the state of the document: the same number is the same document.
    fn revision(&self) -> u64;
    fn undo(&self);
    fn redo(&self);
    /// (undo, redo)
    fn can(&self) -> (bool, bool);
    fn zoom(&self, z: Zoom);
    fn folio(&self) -> Folio;
    /// Goes to a page, a slide or a cell that the user typed.
    fn go(&self, _place: &str) {}
    /// Marks every match and selects one. Returns (which one from 1, how many).
    fn find(&self, _q: &Query, _step: i32) -> (usize, usize) {
        (0, 0)
    }
    fn can_replace(&self) -> bool {
        false
    }
    fn replace(&self, _q: &Query, _with: &str) {}
    fn replace_all(&self, _q: &Query, _with: &str) -> usize {
        0
    }
    /// The pages for the printer or a PDF file.
    fn pages(&self) -> Result<Box<dyn Pages>, String>;
    /// A PDF file that is made another way than from `pages`.
    fn own_pdf(&self) -> Option<Vec<u8>> {
        None
    }
    /// A copy for a macro to work on. None: no macro works on this kind of document.
    fn macro_work(&self) -> Option<Work> {
        None
    }
    /// Takes over what a macro did, as one step for undo.
    fn macro_done(&self, _w: Work) {}
    /// The functions of the macros in the file that formulas can use.
    fn own_functions(&self, _f: Option<Functions>) {}
    fn focus(&self);
    /// A press with the mouse at a point of the view. The tests use it.
    fn tap(&self, _x: f64, _y: f64) {}
    /// The light and dark setting changed.
    fn restyle(&self) {}
    /// Warnings that stay over the document: (text, button, action).
    fn notes(&self) -> Vec<(String, Option<(String, String)>)> {
        Vec::new()
    }
}

/// Draws a file's first page, small, for the lists of files. Runs on another thread.
pub fn first_page(content: Content, width: f64) -> Option<(Vec<u8>, i32, i32, i32)> {
    use gtk::cairo;
    let _list = voffice_draw::fonts::LIST.lock().unwrap_or_else(|e| e.into_inner());
    let sheet = matches!(content, Content::Sheet(_));
    let mut pages: Box<dyn Pages> = match content {
        Content::Word(d) => Box::new(voffice_draw::export::DocPages::new(&d)),
        Content::Sheet(w) => {
            let i = w.current;
            Box::new(voffice_draw::export::SheetPages::new(w.book, &[i]))
        }
        Content::Slides(mut d) => Box::new(voffice_draw::export::DeckPages::new(d.deck(), true)),
        Content::Pdf(b) => return crate::pdf::render::thumb(b, width),
        Content::Picture(b) => {
            let img = image::DynamicImage::ImageRgba8(voffice_draw::pics::decode(&b)?).thumbnail(width as u32, width as u32 * 2).to_rgba8();
            let mut s = voffice_draw::pics::surface(&img)?;
            s.flush();
            let (w, h, stride) = (s.width(), s.height(), s.stride());
            let data = s.data().ok()?.to_vec();
            return Some((data, w, h, stride));
        }
    };
    let (w, h) = pages.size(0);
    let k = width / w;
    let mut s = cairo::ImageSurface::create(cairo::Format::ARgb32, width as i32, (h * k).min(width * 2.0) as i32).ok()?;
    {
        let cr = cairo::Context::new(&s).ok()?;
        cr.scale(k, k);
        if sheet {
            // Paper has no cell lines, but without them a small sheet does not look like one.
            use voffice_draw::ink::Ink;
            cr.fill_rect(0.0, 0.0, w, h, 0xFFFF_FFFF);
            (1..(h / 20.0) as i32).for_each(|i| cr.fill_rect(0.0, f64::from(i) * 20.0, w, 0.8, 0xFFE2_E0DA));
            (1..(w / 64.0) as i32 + 1).for_each(|i| cr.fill_rect(f64::from(i) * 64.0, 0.0, 0.8, h, 0xFFE2_E0DA));
            cr.set_operator(cairo::Operator::Multiply);
        }
        pages.draw(&cr, 0);
    }
    s.flush();
    let (w, h, stride) = (s.width(), s.height(), s.stride());
    let data = s.data().ok()?.to_vec();
    Some((data, w, h, stride))
}

pub fn texture((data, w, h, stride): (Vec<u8>, i32, i32, i32)) -> gtk::gdk::Texture {
    gtk::gdk::MemoryTexture::new(w, h, gtk::gdk::MemoryFormat::B8g8r8a8Premultiplied, &glib::Bytes::from_owned(data), stride as usize).upcast()
}

pub type Ed = Rc<dyn Editor>;
