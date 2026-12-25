//! Voffice for Linux: the windows. `main.rs` only starts it; the tests start it another way.

pub mod brand;
pub mod i18n;
pub mod canvas;
pub mod desktop;
pub mod deck;
pub mod editor;
pub mod library;
pub mod pdf;
pub mod strip;
pub mod ui;
pub mod window;
pub mod word;
pub mod picture;
pub mod print;
pub mod recover;
pub mod settings;
pub mod sheet;

use adw::prelude::*;
use gtk::{gio, glib};

pub const APP_ID: &str = "in.visheshraghuvanshi.Voffice";

/// The program, not started yet.
pub fn app(flags: gio::ApplicationFlags) -> adw::Application {
    gio::resources_register_include!("voffice.gresource").expect("the resources are part of the program");
    glib::set_application_name("Voffice");
    let app = adw::Application::builder().application_id(APP_ID).flags(gio::ApplicationFlags::HANDLES_OPEN | flags).build();
    app.connect_startup(|app| {
        gtk::Window::set_default_icon_name(APP_ID);
        brand::start();
        settings::apply();
        window::app_actions(app);
    });
    app.connect_activate(library::show);
    app.connect_open(|app, files, _| {
        for f in files {
            match f.path() {
                Some(p) => window::open_path(app, &p),
                None => library::say(app, &i18n::t("Voffice opens files from this computer only.")),
            }
        }
    });
    app
}
