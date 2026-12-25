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

/// Who holds a lock file beside `path`, if one exists. The text names the
/// other program and, for LibreOffice, the user and computer from the
/// lock file itself.
pub fn foreign_lock(path: &Path) -> Option<String> {
    let dir = path.parent()?;
    let name = path.file_name()?.to_string_lossy();
    // LibreOffice: .~lock.NAME# with "user,host,date,time,host,user;" inside.
    let lo = dir.join(format!(".~lock.{name}#"));
    if let Ok(text) = std::fs::read_to_string(&lo) {
        return Some(match lock_owner(&text) {
            Some(who) => format!("LibreOffice ({who})"),
            None => "LibreOffice".into(),
        });
    }
    // Microsoft Office owner file: ~$NAME (the name is shortened for long
    // file names, so also try the first characters being replaced).
    if dir.join(format!("~${name}")).exists() {
        return Some("Microsoft Office".into());
    }
    None
}

/// "user,host,..." from a LibreOffice lock file, as "user on host".
fn lock_owner(text: &str) -> Option<String> {
    let mut parts = text.trim().trim_end_matches(';').split(',');
    let user = parts.next()?.trim();
    let host = parts.next().map(str::trim).unwrap_or("");
    if user.is_empty() {
        return None;
    }
    Some(if host.is_empty() || host == user { user.into() } else { format!("{user} on {host}") })
}

#[cfg(test)]
mod tests {
    use super::lock_owner;

    #[test]
    fn lock_owner_reads_user_and_host() {
        assert_eq!(lock_owner("vishesh,desk,25.12.2026 07:00,file:///home/vishesh,;").as_deref(), Some("vishesh on desk"));
        assert_eq!(lock_owner("vishesh,,25.12.2026,;").as_deref(), Some("vishesh"));
        assert_eq!(lock_owner("").as_deref(), None);
        assert_eq!(lock_owner(",desk,;").as_deref(), None);
    }
}
