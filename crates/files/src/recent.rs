//! The list of recent and starred files. It is one small text file, one line for each file:
//! the time it was opened, 1 or 0 for the star, and the path. Lines that cannot be read are left out.

use crate::disk;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    /// Seconds since 1970.
    pub opened: i64,
    pub starred: bool,
}

/// How many files the list keeps (starred files always stay).
const LIMIT: usize = 200;

pub struct Recent {
    file: PathBuf,
    pub entries: Vec<Entry>,
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn escape(p: &str) -> String {
    p.replace('\\', "\\\\").replace('\n', "\\n")
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        match c {
            '\\' => match it.next() {
                Some('n') => out.push('\n'),
                Some(k) => out.push(k),
                None => {}
            },
            c => out.push(c),
        }
    }
    out
}

impl Recent {
    pub fn load() -> Recent {
        Recent::load_from(disk::state_dir().join("recent"))
    }

    pub fn load_from(file: PathBuf) -> Recent {
        let text = fs::read_to_string(&file).unwrap_or_default();
        let entries = text
            .lines()
            .filter_map(|l| {
                let mut p = l.splitn(3, '\t');
                let opened = p.next()?.parse().ok()?;
                let starred = p.next()? == "1";
                let path = PathBuf::from(unescape(p.next()?));
                path.is_absolute().then_some(Entry { path, opened, starred })
            })
            .collect();
        Recent { file, entries }
    }

    fn save(&mut self) {
        self.entries.sort_by_key(|e| std::cmp::Reverse(e.opened));
        let mut plain = 0;
        self.entries.retain(|e| {
            plain += usize::from(!e.starred);
            e.starred || plain <= LIMIT
        });
        let text: String = self.entries.iter().map(|e| format!("{}\t{}\t{}\n", e.opened, u8::from(e.starred), escape(&e.path.to_string_lossy()))).collect();
        if let Some(d) = self.file.parent() {
            let _ = fs::create_dir_all(d);
        }
        let _ = disk::write(&self.file, text.as_bytes());
    }

    /// Reads the list again (another window may have changed it) and applies one change.
    fn change(&mut self, f: impl FnOnce(&mut Vec<Entry>)) {
        self.entries = Recent::load_from(self.file.clone()).entries;
        f(&mut self.entries);
        self.save();
    }

    pub fn add(&mut self, path: &Path, when: i64) {
        self.change(|v| {
            let starred = v.iter().any(|e| e.path == path && e.starred);
            v.retain(|e| e.path != path);
            v.push(Entry { path: path.to_path_buf(), opened: when, starred });
        });
    }

    pub fn star(&mut self, path: &Path, on: bool) {
        self.change(|v| v.iter_mut().filter(|e| e.path == path).for_each(|e| e.starred = on));
    }

    pub fn remove(&mut self, path: &Path) {
        self.change(|v| v.retain(|e| e.path != path));
    }

    pub fn clear(&mut self) {
        self.change(|v| v.retain(|e| e.starred));
    }
}
