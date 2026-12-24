//! Copies of unsaved work. Each open document with changes has one file in the state folder; it goes away when the
//! document is saved or closed. After a crash the library offers what is left.

use crate::ui::Later;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::time::Instant;
use voffice_files::disk;

fn dir() -> PathBuf {
    disk::state_dir().join("unsaved")
}

pub struct Slot {
    id: String,
    file: RefCell<Option<PathBuf>>,
    later: Later,
    /// How long the last copy took in milliseconds: a slow one runs less often.
    took: Cell<u64>,
    /// The first change that is in no copy yet.
    since: Cell<Option<Instant>>,
}

thread_local!(static COUNT: Cell<u32> = const { Cell::new(0) });

impl Slot {
    pub fn new() -> Slot {
        let n = COUNT.with(|c| c.replace(c.get() + 1));
        Slot { id: format!("{}-{n}", std::process::id()), file: RefCell::new(None), later: Later::default(), took: Cell::new(0), since: Cell::new(None) }
    }

    /// Calls `make` a short time after the last change, and at least once a minute while changes go on.
    pub fn schedule(&self, make: impl FnOnce() + 'static) {
        let first = self.since.get().unwrap_or_else(Instant::now);
        self.since.set(Some(first));
        let wait = if self.took.get() > 150 { 20_000 } else { 3_000 };
        let wait = if first.elapsed().as_secs() > 60 { 10 } else { wait };
        self.later.run(wait, make);
    }

    pub fn write(&self, bytes: &[u8], ext: &str, name: &str, path: Option<&Path>, started: Instant) {
        let f = dir().join(format!("{}.{ext}", self.id));
        if std::fs::create_dir_all(dir()).is_err() {
            return;
        }
        let note = format!("{}\n{}\n", name.replace('\n', " "), path.map(|p| p.display().to_string()).unwrap_or_default());
        if disk::write(&f, bytes).is_ok() && std::fs::write(f.with_extension("name"), note).is_ok() {
            self.file.replace(Some(f));
        }
        self.took.set(started.elapsed().as_millis() as u64);
        self.since.set(None);
    }

    pub fn clear(&self) {
        self.later.stop();
        self.since.set(None);
        if let Some(f) = self.file.take() {
            remove(&f);
        }
    }
}

impl Default for Slot {
    fn default() -> Self {
        Self::new()
    }
}

pub fn remove(f: &Path) {
    let _ = std::fs::remove_file(f.with_extension("name"));
    let _ = std::fs::remove_file(f);
}

/// Unsaved work that another run of the program left: (copy, name, first place).
pub fn left() -> Vec<(PathBuf, String, Option<PathBuf>)> {
    let Ok(list) = std::fs::read_dir(dir()) else { return Vec::new() };
    list.flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "name"))
        .filter_map(|p| {
            let stem = p.file_stem()?.to_string_lossy().into_owned();
            let pid = stem.split('-').next()?;
            // A program that still runs keeps its own copies.
            if Path::new("/proc").join(pid).join("comm").exists() && std::fs::read_to_string(Path::new("/proc").join(pid).join("comm")).is_ok_and(|c| c.trim() == "voffice") {
                return None;
            }
            let text = std::fs::read_to_string(&p).ok()?;
            let mut l = text.lines();
            let name = l.next()?.to_string();
            let place = l.next().filter(|s| !s.is_empty()).map(PathBuf::from);
            let copy = std::fs::read_dir(dir()).ok()?.flatten().map(|e| e.path()).find(|q| q.file_stem() == p.file_stem() && q.extension() != p.extension())?;
            Some((copy, name, place))
        })
        .collect()
}
