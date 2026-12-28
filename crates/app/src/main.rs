//! Voffice for Linux.
//!
//! Headless options (`--convert-to`, `--help`, `--version`) are answered
//! before GTK starts, so they work with no display. Everything else opens
//! windows as before.

use gtk::prelude::*;
use voffice_files::cli::{self, Action};
use voffice_files::Content;

fn main() -> gtk::glib::ExitCode {
    voffice_draw::meta::init();
    voffice_app::set_clock();
    // Names of files can be any bytes on Linux, so the arguments are not always text.
    let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    match cli::parse(args.get(1..).unwrap_or_default()) {
        Ok(Action::Help) => {
            print!("{}", cli::HELP);
            gtk::glib::ExitCode::SUCCESS
        }
        Ok(Action::Version) => {
            println!("voffice {}", env!("CARGO_PKG_VERSION"));
            gtk::glib::ExitCode::SUCCESS
        }
        Ok(Action::Convert(c)) => {
            let code = cli::convert_all(&c, &pdf_bytes);
            gtk::glib::ExitCode::from(code as u8)
        }
        Ok(Action::Gui) => {
            // GTK takes text only: a name that is no text goes in as the address of the file.
            let shown: Vec<String> = args.iter().map(|a| a.to_str().map_or_else(|| gtk::gio::File::for_path(a).uri().to_string(), str::to_string)).collect();
            // A theme for other GTK programs takes the style of libadwaita away.
            std::env::remove_var("GTK_THEME");
            let code = voffice_app::app(Default::default()).run_with_args(&shown);
            voffice_app::started();
            code
        }
        Err(e) => {
            eprint!("{e}");
            gtk::glib::ExitCode::from(cli::EXIT_USAGE as u8)
        }
    }
}

/// PDF bytes for `--convert-to pdf`: the same pages the printer and the
/// Export as PDF command use. No window and no display are needed; Cairo
/// draws into memory.
fn pdf_bytes(content: &mut Content, title: &str, file: &std::path::Path) -> Result<Vec<u8>, String> {
    use voffice_draw::export::{DeckPages, DocPages, Pages, SheetPages};
    voffice_app::brand::document_fonts();
    voffice_draw::fonts::add_embedded(content.fonts(), &gtk::glib::user_cache_dir().join("voffice/embedded"));
    let mut pages: Box<dyn Pages> = match content {
        Content::Word(d) => Box::new(DocPages::new(d)),
        Content::Sheet(w) => {
            let sheets: Vec<usize> = (0..w.book.sheets.len()).collect();
            Box::new(SheetPages::new(w.book.clone(), &sheets))
        }
        Content::Slides(d) => Box::new(DeckPages::new(d.deck(), false)),
        Content::Pdf(_) | Content::Picture(_) => return Err("this file cannot become a PDF here".into()),
    };
    let text = |t: Option<&std::ffi::OsStr>| t.map(|t| t.to_string_lossy().into_owned()).unwrap_or_default();
    pages.named(&text(file.file_name()), &text(file.parent().map(|p| p.as_os_str())));
    voffice_draw::export::pdf(pages.as_mut(), title)
}
