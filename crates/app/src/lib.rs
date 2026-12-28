//! Voffice for Linux: the windows. `main.rs` only starts it; the tests start it another way.

pub mod brand;
pub mod i18n;
pub mod canvas;
pub mod desktop;
pub mod deck;
pub mod editor;
pub mod help;
pub mod library;
pub mod macro_dialog;
pub mod macro_list;
pub mod macros;
pub mod pdf;
pub mod strip;
pub mod ui;
pub mod window;
pub mod word;
pub mod picture;
pub mod print;
pub mod recover;
pub mod remote;
pub mod scan;
pub mod settings;
pub mod spelling;
pub mod sheet;

use adw::prelude::*;
use gtk::{gio, glib};

pub const APP_ID: &str = "in.visheshraghuvanshi.Voffice";

/// A window shows, or this start is over: takes away the mark that the start script of the AppImage made (see
/// `packaging/appimage-start.sh`).
pub fn started() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if let Some(p) = std::env::var_os("VOFFICE_START_MARK") {
            let _ = std::fs::remove_file(p);
        }
    });
}

/// The program, not started yet.
/// Tells the core how far the clock of the person is from UTC, for the dates in templates and TODAY in a sheet.
pub fn set_clock() {
    if let Ok(now) = glib::DateTime::now_local() {
        documents_core::numfmt::set_clock(now.utc_offset().as_seconds() as i32);
    }
}

pub fn app(flags: gio::ApplicationFlags) -> adw::Application {
    gio::resources_register_include!("voffice.gresource").expect("the resources are part of the program");
    glib::set_application_name("Voffice");
    let app = adw::Application::builder().application_id(APP_ID).flags(gio::ApplicationFlags::HANDLES_OPEN | flags).build();
    let _ = voffice_files::TRANSLATE.set(|s| i18n::t(s).into_owned());
    app.connect_startup(|app| {
        gtk::Window::set_default_icon_name(APP_ID);
        brand::start();
        settings::apply();
        window::app_actions(app);
        // The zone can change on a journey, and summer time starts.
        glib::timeout_add_seconds_local(60, || {
            set_clock();
            glib::ControlFlow::Continue
        });
    });
    app.connect_window_added(|_, w| {
        // The first picture is on the screen after the frame clock has run.
        w.connect_map(|w| {
            w.add_tick_callback(|_, _| {
                started();
                glib::ControlFlow::Break
            });
        });
    });
    app.connect_activate(library::show);
    app.connect_open(|app, files, _| {
        for f in files {
            remote::open(app, f);
        }
    });
    app
}
