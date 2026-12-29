//! Help without the internet: short steps for the things that people ask for.

use crate::i18n::t;
use adw::prelude::*;

/// A group: its name and its topics. A topic: the question and the steps.
type Group = (&'static str, &'static [(&'static str, &'static [&'static str])]);

const HELP: [Group; 5] = [
    (
        "Files",
        &[
            ("Open a file", &["Press Ctrl+O, or drop the file on a Voffice window.", "Voffice opens Word, Excel, PowerPoint, OpenDocument, RTF, CSV, Markdown, text, EPUB and PDF files, also old ones such as .doc and .xls."]),
            ("Save in another format", &["Open the main menu and press “Save as…”.", "Pick the format in the list of the file window. Voffice tells you first when the format cannot keep a part of the document."]),
            ("Make a PDF file", &["Open the main menu and press “Export as PDF…”."]),
            ("Put a password on a file", &["Open the main menu and press “Password…”.", "Type the password two times and save the file.", "Nobody can find a lost password, not even Voffice."]),
            ("Get work back after a crash", &["Start Voffice again. It asks if you want the work back that you did not save."]),
            ("Make a PDF from paper", &["Press “Scan…” in the first window and add photos of the pages. Voffice finds the edges of the paper.", "If the edges are not right, press “Edges” and drag the corners.", "Press “Make a PDF…”. With Tesseract on your computer, one can also search the text."]),
            ("Convert many files", &["In a terminal, type: voffice --convert-to pdf *.docx", "The files with the new format go to the same folder. “voffice --help” shows more."]),
        ],
    ),
    (
        "Documents",
        &[
            ("Correct the spelling", &["Voffice puts a wavy line under a wrong word. Click it with the right button and pick the right word.", "Press F7 to see all wrong words at one time.", "Voffice uses the dictionaries of your computer. Pick the languages in the settings."]),
            ("Write one letter to many people", &["Press “Insert” in the bar and then “Mail merge…”.", "Choose a sheet or a CSV file with the names of the people. The first row has the names of the fields.", "Put the caret in the letter and press “Insert a field”.", "Press “Make the letters”. You get one document, or a file for each person."]),
            ("Write an equation", &["Press “Insert” in the bar and then “Equation…”.", "Press the buttons, or write as in LaTeX. You see the equation while you write.", "Click an equation two times to change it."]),
            ("Show what you change", &["Press the pen in the bar. From now on each change has a colour.", "The other person can accept or reject each change."]),
            ("Change the header or the footer", &["Click two times in the space at the top or the bottom of a page."]),
        ],
    ),
    (
        "Sheets",
        &[
            ("Calculate", &["Click a cell and type = and the formula, for example =SUM(A1:A9).", "Voffice shows the functions that fit while you type."]),
            ("Fill many cells", &["Select the cells and drag the small square at the corner of the frame."]),
            ("Show only some rows", &["Click a cell of the table and turn on the filter. Then use the arrows in the first row."]),
        ],
    ),
    (
        "Slides",
        &[
            ("Write on a slide", &["Click words or a dashed box, and type. Press Esc to select the whole box.", "While you type, drag the frame to move the box, or drag a small square on the frame to change its size."]),
            ("Show your slides", &["Press F5. Shift+F5 starts at the slide that you see now.", "Click, or press the space bar, for the next step. Press Esc to end the show."]),
            ("See your notes while you present", &["With two screens, your notes, the next slide and the time are on your screen. The slides are on the other one.", "With one screen, press Alt+F5. You get two windows and can share only the one with the slides."]),
        ],
    ),
    (
        "PDF files",
        &[
            ("Fill in and sign a form", &["Click a field and type.", "Press the pen with the line in the bar and write your name with the mouse. Then click the place for it."]),
            ("Remove a part for good", &["Press “Document” in the bar and then “Redact…”.", "Draw boxes, or find the words that must go. Look at the marks.", "Press “Remove for good…” and save the file. Nobody can get these parts back from the new file."]),
            ("Change the order of the pages", &["Open the list of pages at the side and drag a page to its new place."]),
        ],
    ),
];

pub fn show(app: &adw::Application) {
    let d = adw::PreferencesDialog::builder().title(&*t("Help")).search_enabled(true).content_width(620).content_height(700).build();
    let page = adw::PreferencesPage::new();
    for (name, topics) in HELP {
        let g = adw::PreferencesGroup::builder().title(&*t(name)).build();
        for (question, steps) in topics {
            let row = adw::ExpanderRow::builder().title(&*t(question)).use_markup(false).build();
            for (i, s) in steps.iter().enumerate() {
                let words = gtk::Label::builder().label(&*t(s)).wrap(true).xalign(0.0).hexpand(true).selectable(true).build();
                words.add_css_class("help-step");
                let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
                if steps.len() > 1 {
                    let n = gtk::Label::builder().label((i + 1).to_string()).valign(gtk::Align::Start).css_classes(["folio"]).build();
                    line.append(&n);
                }
                line.append(&words);
                let r = gtk::ListBoxRow::builder().child(&line).activatable(false).selectable(false).css_classes(["help-row"]).build();
                row.add_row(&r);
            }
            g.add(&row);
        }
        page.add(&g);
    }
    d.add(&page);
    d.present(app.active_window().as_ref());
}
