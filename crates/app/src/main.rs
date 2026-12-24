//! Voffice for Linux.

mod brand;
mod canvas;
mod deck;
mod editor;
mod library;
mod pdf;
mod strip;
mod ui;
mod window;
mod word;
mod picture;
mod print;
mod recover;
mod settings;
mod sheet;

use adw::prelude::*;
use gtk::{gio, glib};

pub const APP_ID: &str = "in.visheshraghuvanshi.Voffice";

fn main() -> glib::ExitCode {
    gio::resources_register_include!("voffice.gresource").expect("the resources are part of the program");
    glib::set_application_name("Voffice");
    let app = adw::Application::builder().application_id(APP_ID).flags(gio::ApplicationFlags::HANDLES_OPEN).build();
    app.connect_startup(|app| {
        brand::start();
        settings::apply();
        window::app_actions(app);
    });
    app.connect_activate(library::show);
    app.connect_open(|app, files, _| {
        for f in files {
            match f.path() {
                Some(p) => window::open_path(app, &p),
                None => library::say(app, "Voffice opens files from this computer only."),
            }
        }
    });
    app.run()
}
