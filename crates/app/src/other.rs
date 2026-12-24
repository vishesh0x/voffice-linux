use crate::editor::{Ed, Editor, Folio, Host};
use crate::strip::Zoom;
use gtk::prelude::*;
use gtk::gio;
use std::cell::RefCell;
use std::rc::Rc;
use voffice_draw::export::Pages;
use voffice_files::Content;

struct Plain(RefCell<Content>, gtk::Label);

pub fn view(c: Content, _: Rc<Host>) -> Ed {
    Rc::new(Plain(RefCell::new(c), gtk::Label::new(Some("later"))))
}

impl Editor for Plain {
    fn view(&self) -> gtk::Widget { self.1.clone().upcast() }
    fn tools(&self) -> Option<gtk::Widget> { None }
    fn side(&self) -> Option<gtk::Widget> { None }
    fn actions(&self) -> gio::SimpleActionGroup { gio::SimpleActionGroup::new() }
    fn with_content(&self, f: &mut dyn FnMut(&mut Content)) { f(&mut self.0.borrow_mut()) }
    fn revision(&self) -> u64 { 0 }
    fn undo(&self) {}
    fn redo(&self) {}
    fn can(&self) -> (bool, bool) { (false, false) }
    fn zoom(&self, _: Zoom) {}
    fn folio(&self) -> Folio { Folio::default() }
    fn pages(&self) -> Result<Box<dyn Pages>, String> { Err("later".into()) }
    fn focus(&self) {}
}
