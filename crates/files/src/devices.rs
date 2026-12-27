//! Programs of the system that Voffice uses when they are there: SANE's `scanimage` for scanners, and Tesseract for text in pictures.

use crate::words;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The most bytes that a program may give back.
const MAX: u64 = 512 * 1024 * 1024;

pub fn have(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(program).is_file()))
}

/// Runs a program and gives what it writes. It stops after `limit`, so that a scanner that hangs cannot hang Voffice.
fn run(cmd: &mut Command, limit: Duration) -> Result<Vec<u8>, String> {
    // The words of an error are the same in each language, and numbers have a dot.
    let mut child = cmd.env("LC_ALL", "C.UTF-8").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    let (Some(out), Some(err)) = (child.stdout.take(), child.stderr.take()) else { return Err(String::new()) };
    let read = |r: Box<dyn Read + Send>| {
        std::thread::spawn(move || {
            let mut v = Vec::new();
            let _ = r.take(MAX).read_to_end(&mut v);
            v
        })
    };
    let (out, err) = (read(Box::new(out)), read(Box::new(err)));
    let end = Instant::now() + limit;
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(s) => break s,
            None if Instant::now() > end => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(words("The program did not answer."));
            }
            None => std::thread::sleep(Duration::from_millis(30)),
        }
    };
    let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    if status.success() {
        return Ok(out);
    }
    let text = String::from_utf8_lossy(&err);
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    Err(lines.last().map_or_else(|| words("The program failed."), |l| l.chars().take(300).collect()))
}

/// The scanners of this computer: (the name for `scanimage`, the name for a person).
pub fn scanners() -> Result<Vec<(String, String)>, String> {
    let out = run(Command::new("scanimage").args(["-f", "%d\t%v %m%n"]), Duration::from_secs(60))?;
    let text = String::from_utf8_lossy(&out);
    Ok(text.lines().filter_map(|l| l.split_once('\t')).map(|(d, n)| (d.to_string(), n.trim().to_string())).collect())
}

/// Scans one page in colour, as a PNG picture.
pub fn scan(device: &str, dpi: u32) -> Result<Vec<u8>, String> {
    let ask = |colour: bool| {
        let mut c = Command::new("scanimage");
        c.arg(format!("--device-name={device}")).arg("--format=png").arg(format!("--resolution={dpi}"));
        if colour {
            c.arg("--mode=Color");
        }
        run(&mut c, Duration::from_secs(300))
    };
    // Scanners without colour refuse the word.
    ask(true).or_else(|e| ask(false).map_err(|_| e))
}

/// The languages that Tesseract knows here, as `eng`.
pub fn reading_languages() -> Vec<String> {
    let out = run(Command::new("tesseract").arg("--list-langs"), Duration::from_secs(20)).unwrap_or_default();
    String::from_utf8_lossy(&out).lines().skip(1).map(str::trim).filter(|l| !l.is_empty() && *l != "osd" && !l.contains('/')).map(String::from).collect()
}

/// The words of a picture, as the table that `scan_export::tesseract_lines` reads.
pub fn read_text(jpeg: &[u8], languages: &[String]) -> Result<String, String> {
    let file = Temp::new(jpeg).map_err(|e| e.to_string())?;
    let mut c = Command::new("tesseract");
    c.arg(&file.0).arg("stdout");
    if !languages.is_empty() {
        c.args(["-l", &languages.join("+")]);
    }
    // One thread for each page: several pages at a time are quicker that way.
    c.arg("tsv").env("OMP_THREAD_LIMIT", "1");
    run(&mut c, Duration::from_secs(300)).map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// A file that only this person can read, and that goes at the end.
struct Temp(PathBuf);

impl Temp {
    fn new(bytes: &[u8]) -> std::io::Result<Temp> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        for k in 0..100u32 {
            let p = std::env::temp_dir().join(format!("voffice-{}-{seed}-{k}.jpg", std::process::id()));
            match std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&p) {
                Ok(mut f) => {
                    let t = Temp(p);
                    f.write_all(bytes)?;
                    return Ok(t);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(std::io::ErrorKind::AlreadyExists.into())
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_that_hangs_or_fails_gives_an_error() {
        assert!(have("sh") && !have("no-such-program-of-voffice"));
        assert_eq!(run(Command::new("sh").args(["-c", "echo yes"]), Duration::from_secs(5)).unwrap(), b"yes\n");
        assert_eq!(run(Command::new("sh").args(["-c", "echo first >&2; echo no paper >&2; exit 3"]), Duration::from_secs(5)).unwrap_err(), "no paper");
        let start = Instant::now();
        assert!(run(Command::new("sleep").arg("30"), Duration::from_millis(200)).is_err());
        assert!(start.elapsed() < Duration::from_secs(10));
    }
}
