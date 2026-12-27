//! Files on a Linux disk for Voffice. Formats, readers, writers and the check of what a save drops are in voffice-core
//! (`documents_core::file`). This crate reads and writes the bytes so that a crash or a full disk cannot damage the old
//! file, sees changes by other programs, and keeps the list of recent files.
//!
//! No GTK here, so everything can be tested without a display.

pub mod cli;
pub mod devices;
pub mod dictionaries;
pub mod disk;
pub mod recent;

pub use documents_core::file::*;
use documents_core::file as core;
use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};

/// What a save must know about the file that was opened: what the core knows, and the place on the disk.
#[derive(Clone, Default)]
pub struct Origin {
    pub core: core::Origin,
    /// Where the file is; None for a new file.
    pub path: Option<PathBuf>,
    /// The state of the file on the disk after the last open or save, to see changes by other programs.
    pub stamp: Option<disk::Stamp>,
}

impl Deref for Origin {
    type Target = core::Origin;
    fn deref(&self) -> &core::Origin {
        &self.core
    }
}

impl DerefMut for Origin {
    fn deref_mut(&mut self) -> &mut core::Origin {
        &mut self.core
    }
}

impl Origin {
    pub fn new_file(format: &str) -> Origin {
        Origin { core: core::Origin::new_file(format), ..Default::default() }
    }

    /// The name of the file without its folder, or None for a new file.
    pub fn file_name(&self) -> Option<String> {
        self.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned())
    }
}

/// The app puts its translator here. Without it, as on the command line, the messages are in English.
pub static TRANSLATE: std::sync::OnceLock<fn(&str) -> String> = std::sync::OnceLock::new();

pub(crate) fn words(text: &str) -> String {
    TRANSLATE.get().map_or_else(|| text.to_string(), |t| t(text))
}

/// Reads a file from the disk.
pub fn open(path: &Path, password: Option<&str>) -> Result<(Content, Origin), Problem> {
    let (bytes, stamp) = disk::read(path)?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (content, core) = open_bytes(&name, bytes, password)?;
    Ok((content, Origin { core, path: Some(path.to_path_buf()), stamp: Some(stamp) }))
}
