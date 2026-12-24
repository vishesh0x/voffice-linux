//! Voffice for Linux.

use gtk::prelude::*;

fn main() -> gtk::glib::ExitCode {
    voffice_app::app(Default::default()).run()
}
