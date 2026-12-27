//! Reading and writing on the disk. A save writes a new file next to the old one, makes sure that it is on the disk,
//! and then puts it in the place of the old one in one step. Until that step the old file is untouched.

use crate::words;
use documents_core::file::{short_hash, Problem, MAX_BYTES};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// What a file was like at one moment. When it is different later, another program changed the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stamp {
    size: u64,
    modified: (i64, i64),
    inode: u64,
    hash: [u8; 32],
}

fn stamp_of(meta: &fs::Metadata, bytes: &[u8]) -> Stamp {
    Stamp { size: meta.len(), modified: (meta.mtime(), meta.mtime_nsec()), inode: meta.ino(), hash: Sha256::digest(bytes).into() }
}

pub fn io_problem(e: &io::Error, path: &Path, doing: &str) -> Problem {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let why = match e.kind() {
        io::ErrorKind::NotFound => "It is not there any more. It was moved, renamed or deleted.",
        io::ErrorKind::PermissionDenied => "You do not have permission.",
        io::ErrorKind::StorageFull => "The disk is full.",
        io::ErrorKind::ReadOnlyFilesystem => "The disk is read-only.",
        _ => &e.to_string(),
    };
    // The words of the operating system have no full stop.
    let why = words(why).trim_end_matches('.').to_string() + ".";
    Problem::Message(words("Voffice cannot {doing} “{name}”. {why}").replace("{doing}", &words(doing)).replace("{why}", &why).replace("{name}", &name))
}

/// The bytes of a file and its state.
pub fn read(path: &Path) -> Result<(Vec<u8>, Stamp), Problem> {
    let err = |e: io::Error| io_problem(&e, path, "open");
    let mut f = File::open(path).map_err(err)?;
    let meta = f.metadata().map_err(err)?;
    if !meta.is_file() {
        return Err(Problem::new("This is not a file."));
    }
    if meta.len() > MAX_BYTES {
        return Err(Problem::new("This file is too large to open."));
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    Read::by_ref(&mut f).take(MAX_BYTES + 1).read_to_end(&mut bytes).map_err(err)?;
    let stamp = stamp_of(&meta, &bytes);
    Ok((bytes, stamp))
}

/// True when another program changed the file after `stamp`. A file with only a new date and the same content did not change.
pub fn changed_since(path: &Path, stamp: &Stamp) -> bool {
    let Ok(meta) = fs::metadata(path) else { return false };
    if meta.len() == stamp.size && (meta.mtime(), meta.mtime_nsec()) == stamp.modified && meta.ino() == stamp.inode {
        return false;
    }
    match read(path) {
        Ok((_, now)) => now.hash != stamp.hash,
        Err(_) => true,
    }
}

/// Writes `bytes` to `path` so that the file is always either the whole old one or the whole new one.
/// A symbolic link stays a link: its target is written. The permissions of the old file stay.
pub fn write(path: &Path, bytes: &[u8]) -> Result<Stamp, Problem> {
    let real = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    write_real(&real, bytes).map_err(|e| io_problem(&e, path, "save"))
}

fn write_real(path: &Path, bytes: &[u8]) -> io::Result<Stamp> {
    let old = fs::metadata(path).ok();
    if old.as_ref().is_some_and(|m| m.permissions().readonly()) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (tmp, mut f) = match new_neighbour(&dir, &name) {
        Ok(t) => t,
        // A folder where the user can change this file but cannot make a new one (some shared folders): the file is
        // written in place, after a copy goes to the user's own state folder.
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied && old.is_some() => return write_in_place(path, bytes),
        Err(e) => return Err(e),
    };
    // The steps that some network folders cannot do: there the old file is written in place.
    let cannot = std::cell::Cell::new(false);
    let refused = |e: io::Error| {
        let full = matches!(e.kind(), io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded);
        cannot.set(!full);
        e
    };
    let done = (|| {
        f.write_all(bytes)?;
        if let Some(m) = &old {
            f.set_permissions(fs::Permissions::from_mode(m.mode() & 0o7777)).map_err(refused)?;
            // Only root can give a file away; for everybody else the group is a try.
            let _ = std::os::unix::fs::fchown(&f, None, Some(m.gid()));
        }
        synced(&f)?;
        let meta = f.metadata()?;
        if meta.len() != bytes.len() as u64 {
            return Err(io::ErrorKind::StorageFull.into());
        }
        fs::rename(&tmp, path).map_err(refused)?;
        // The new name must be on the disk too. Some network folders cannot do this, and the file is already in place.
        let _ = File::open(&dir).and_then(|d| d.sync_all());
        Ok(stamp_of(&meta, bytes))
    })();
    if done.is_err() {
        let _ = fs::remove_file(&tmp);
        if cannot.get() && old.is_some() {
            return write_in_place(path, bytes);
        }
    }
    done
}

/// Puts the bytes on the disk. Some network folders have no such step, and the bytes are there already.
fn synced(f: &File) -> io::Result<()> {
    match f.sync_all() {
        Err(e) if matches!(e.kind(), io::ErrorKind::Unsupported | io::ErrorKind::InvalidInput) => Ok(()),
        r => r,
    }
}

fn new_neighbour(dir: &Path, name: &str) -> io::Result<(PathBuf, File)> {
    let seed = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    // File names have a limit of 255 bytes.
    let short: String = name.chars().take(40).collect();
    for k in 0..100u32 {
        let tag = short_hash(format!("{seed}{k}{}", std::process::id()).as_bytes());
        let p = dir.join(format!(".{short}.{tag}.voffice-tmp"));
        // 0o666 lets the user's umask decide for a new file.
        match OpenOptions::new().write(true).create_new(true).mode(0o666).open(&p) {
            Ok(f) => return Ok((p, f)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

fn write_in_place(path: &Path, bytes: &[u8]) -> io::Result<Stamp> {
    let old = fs::read(path)?;
    let dir = state_dir().join("backups");
    fs::create_dir_all(&dir)?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let backup = dir.join(format!("{}-{name}", short_hash(path.to_string_lossy().as_bytes())));
    let mut b = File::create(&backup)?;
    b.write_all(&old)?;
    b.sync_all()?;
    let put = |data: &[u8]| -> io::Result<Stamp> {
        let mut f = OpenOptions::new().write(true).truncate(true).open(path)?;
        f.write_all(data)?;
        synced(&f)?;
        Ok(stamp_of(&f.metadata()?, data))
    };
    match put(bytes) {
        Ok(s) => {
            let _ = fs::remove_file(&backup);
            Ok(s)
        }
        Err(e) => {
            // Put the old content back. When that works too, the copy is not needed any more.
            if put(&old).is_ok() {
                let _ = fs::remove_file(&backup);
            }
            Err(e)
        }
    }
}

/// `$XDG_STATE_HOME/voffice` (recent files, unsaved work).
pub fn state_dir() -> PathBuf {
    let base = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from).filter(|p| p.is_absolute());
    let home = || std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"));
    base.unwrap_or_else(|| home().join(".local/state")).join("voffice")
}
