//! Desktop integration: the system recent-files list and lock files of
//! other office programs.
//!
//! Voffice keeps its own recent list for the start window. It also tells
//! GtkRecentManager about each file it opens or saves, so GNOME Shell,
//! the file chooser and other programs can offer the same files. Clearing
//! the list in Settings removes only the files Voffice added, never the
//! whole system list.
//!
//! Lock files: LibreOffice writes `.~lock.NAME#` beside an open file and
//! Microsoft Office writes `~$NAME`. Voffice does not take those locks
//! itself (its save path already asks before writing over a file another
//! program changed), but it warns when one is present, so two programs do
//! not edit the same file in silence.

use gtk::prelude::*;
use std::path::Path;

/// Tell the desktop that this file was used. Best effort: a failure here
/// must never stop a file from opening or saving.
pub fn note_recent(path: &Path) {
    let uri = gtk::gio::File::for_path(path).uri();
    let _ = gtk::RecentManager::default().add_item(&uri);
}

/// Take these files out of the desktop recent list. Only the given files
/// are removed; recents from other programs stay.
pub fn forget_recents<'a>(paths: impl IntoIterator<Item = &'a Path>) {
    let manager = gtk::RecentManager::default();
    for path in paths {
        let uri = gtk::gio::File::for_path(path).uri();
        let _ = manager.remove_item(&uri);
    }
}

/// Who has the file open in another program, from the file that the program put beside it.
pub fn foreign_lock(path: &Path) -> Option<String> {
    use documents_core::file::lock;
    let (dir, name) = (path.parent()?, path.file_name()?.to_string_lossy());
    lock::names(&name).into_iter().find_map(|(n, program)| Some(lock::owner(program, &std::fs::read(dir.join(n)).ok()?)))
}
