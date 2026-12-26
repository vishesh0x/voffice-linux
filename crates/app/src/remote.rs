//! Files on another computer (a Windows share, SFTP, WebDAV) that this system gives no folder for. Voffice works on a copy in
//! its state folder, and each save sends the copy back. The copy stays when the other computer does not answer, so no work is lost.

use crate::i18n::t;
use crate::{library, ui, window};
use adw::prelude::*;
use gtk::{gio, glib};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use voffice_files::disk;

/// Copies that nobody opened for this long go away.
const DAYS: u64 = 30;

thread_local! {
    /// The state of each file on the other computer as we last saw it.
    static SEEN: RefCell<HashMap<PathBuf, Option<glib::GString>>> = RefCell::default();
}

fn folder() -> PathBuf {
    disk::state_dir().join("remote")
}

fn place_file(copy: &Path) -> PathBuf {
    copy.parent().unwrap_or(copy).join("place")
}

/// The address on the other computer that a copy belongs to.
pub fn address(copy: &Path) -> Option<String> {
    if !copy.starts_with(folder()) {
        return None;
    }
    std::fs::read_to_string(place_file(copy)).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// The folder of the file as a person knows it: `sftp://box/home/docs`.
pub fn shown_folder(copy: &Path) -> Option<String> {
    let a = address(copy)?;
    let f = gio::File::for_uri(&a);
    Some(f.parent().map_or(a, |p| p.parse_name().to_string()))
}

/// Where the copy of a file is, with its place written beside it.
fn copy_of(f: &gio::File) -> std::io::Result<PathBuf> {
    let uri = f.uri();
    let name = f.basename().map(|n| n.to_string_lossy().into_owned()).filter(|n| !n.is_empty() && n != "/").unwrap_or_else(|| "file".into());
    let dir = folder().join(glib::compute_checksum_for_string(glib::ChecksumType::Sha256, &uri).map(|s| s[..16].to_string()).unwrap_or_default());
    std::fs::create_dir_all(&dir)?;
    // The file that has the address cannot be a document too.
    let copy = dir.join(if name == "place" { "place.txt".into() } else { name });
    std::fs::write(place_file(&copy), format!("{uri}\n"))?;
    Ok(copy)
}

/// Old copies go, but not those with work that never reached the other computer.
fn tidy() {
    for d in std::fs::read_dir(folder()).into_iter().flatten().flatten() {
        let old = d.metadata().and_then(|m| m.modified()).ok().and_then(|m| m.elapsed().ok()).is_some_and(|e| e.as_secs() > DAYS * 86_400);
        if old && !d.path().join("waits").exists() {
            for f in std::fs::read_dir(d.path()).into_iter().flatten().flatten() {
                let _ = std::fs::remove_file(f.path());
            }
            let _ = std::fs::remove_dir(d.path());
        }
    }
}

async fn read(f: &gio::File, parent: &gtk::Window) -> Result<(glib::collections::Slice<u8>, Option<glib::GString>), glib::Error> {
    match f.load_contents_future().await {
        Err(e) if e.matches(gio::IOErrorEnum::NotMounted) => {
            f.mount_enclosing_volume_future(gio::MountMountFlags::NONE, Some(&gtk::MountOperation::new(Some(parent)))).await?;
            f.load_contents_future().await
        }
        r => r,
    }
    .map(|(b, tag)| (b, tag.filter(|t| !t.is_empty())))
}

/// A test build can take a folder here for one on another computer, because a test has no other computer.
fn far(p: &Path) -> bool {
    cfg!(debug_assertions) && std::env::var_os("VOFFICE_TEST_FAR").is_some_and(|d| p.starts_with(d))
}

/// Opens a file from a dialog, the command line or another program.
pub fn open(app: &adw::Application, f: &gio::File) {
    if let Some(p) = f.path().filter(|p| !far(p)) {
        return window::open_path(app, &p);
    }
    let (app, f) = (app.clone(), f.clone());
    let hold = app.hold();
    glib::spawn_future_local(async move {
        let _hold = hold;
        tidy();
        let name = f.basename().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        library::busy(Some(&t("Getting {name}…").replace("{name}", &name)));
        let parent = library::parent(&app);
        let got = read(&f, &parent).await;
        library::busy(None);
        let r = match got {
            Ok((bytes, tag)) => copy_of(&f).map_err(|e| e.to_string()).and_then(|copy| {
                if place_file(&copy).with_file_name("waits").exists() {
                    // The last save did not reach the other computer, and the copy has that work. A tag that no file has makes
                    // the next save ask before it goes over what is there now.
                    SEEN.with(|s| s.borrow_mut().insert(copy.clone(), Some("?".into())));
                    return Ok(copy);
                }
                disk::write(&copy, &bytes).map_err(|e| e.to_string())?;
                SEEN.with(|s| s.borrow_mut().insert(copy.clone(), tag));
                Ok(copy)
            }),
            Err(e) => Err(e.message().to_string()),
        };
        match r {
            Ok(copy) => window::open_path(&app, &copy),
            Err(e) => ui::tell(&parent, &t("{name} did not open").replace("{name}", &name), &e).await,
        }
    });
}

/// Opens a file of the list of recent files: a copy gets the newest state from its place first.
pub fn open_again(app: &adw::Application, path: &Path) -> bool {
    let Some(a) = address(path).filter(|_| !window::is_open(path)) else { return false };
    open(app, &gio::File::for_uri(&a));
    true
}

/// The copy for a new file on another computer. It gets there with the first save.
pub fn new_copy(f: &gio::File) -> Option<PathBuf> {
    copy_of(f).ok()
}

/// What became of a file that went back.
pub enum Sent {
    Done,
    /// Someone changed the file there since we read it.
    Changed,
    Failed(String),
}

/// Sends the copy to its place. `over`: also when someone changed the file there.
pub async fn send(copy: &Path, over: bool, parent: &gtk::Window) -> Sent {
    let Some(a) = address(copy) else { return Sent::Done };
    let f = gio::File::for_uri(&a);
    let waits = place_file(copy).with_file_name("waits");
    let _ = std::fs::write(&waits, "");
    let tag = SEEN.with(|s| s.borrow().get(copy).cloned().flatten()).filter(|_| !over);
    let mut mounted = false;
    loop {
        let bytes = match std::fs::read(copy) {
            Ok(b) => b,
            Err(e) => return Sent::Failed(e.to_string()),
        };
        match f.replace_contents_future(bytes, tag.as_deref(), false, gio::FileCreateFlags::NONE).await {
            Ok((_, new)) => {
                SEEN.with(|s| s.borrow_mut().insert(copy.to_path_buf(), new.filter(|t| !t.is_empty())));
                let _ = std::fs::remove_file(&waits);
                return Sent::Done;
            }
            Err((_, e)) if e.matches(gio::IOErrorEnum::WrongEtag) => return Sent::Changed,
            Err((_, e)) if e.matches(gio::IOErrorEnum::NotMounted) && !mounted => {
                mounted = true;
                if let Err(e) = f.mount_enclosing_volume_future(gio::MountMountFlags::NONE, Some(&gtk::MountOperation::new(Some(parent)))).await {
                    return Sent::Failed(e.message().to_string());
                }
            }
            Err((_, e)) => return Sent::Failed(e.message().to_string()),
        }
    }
}
