//! Read folders from the disk and restore them safely, for format version 3.
//!
//! Restoring writes only below a new, empty folder. `folder::Archive` already refused names that
//! could leave it; names that are special on Windows are refused here.

use std::fs::{self, File, Metadata};
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::folder::{Archive, Entry, Kind};
use crate::{Error, Result};

/// Show characters that could confuse or control a terminal as `\u{...}`.
pub fn printable(name: &str) -> String {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{2028}' | '\u{2029}'
                | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    let mut text = String::new();
    for c in name.chars() {
        if hidden(c) {
            text.extend(c.escape_unicode());
        } else {
            text.push(c);
        }
    }
    text
}

/// Nanoseconds since 1970 as a UTC date, to the second.
pub fn date(nanoseconds: i64) -> String {
    let seconds = nanoseconds.div_euclid(1_000_000_000);
    let (mut days, time) = (seconds.div_euclid(86400), seconds.rem_euclid(86400));
    let mut year = 1970;
    let leap = |y: i64| y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let length = |y: i64| if leap(y) { 366 } else { 365 };
    while days < 0 {
        year -= 1;
        days += length(year);
    }
    while days >= length(year) {
        days -= length(year);
        year += 1;
    }
    let february = if leap(year) { 29 } else { 28 };
    let mut month = 1;
    for length in [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
        if days < length {
            break;
        }
        days -= length;
        month += 1;
    }
    let (hour, minute, second) = (time / 3600, time / 60 % 60, time % 60);
    format!(
        "{year:04}-{month:02}-{:02} {hour:02}:{minute:02}:{second:02}",
        days + 1
    )
}

fn failed(path: &Path, e: io::Error) -> String {
    format!("{}: {e}", path.display())
}

// ---------- reading ----------

/// What to compress.
pub struct Folders {
    /// Every input with its name in the archive, which is empty if there is only one.
    inputs: Vec<(String, PathBuf)>,
    pub entries: Vec<Entry>,
    /// Number of links left out.
    pub skipped: usize,
}

impl Folders {
    /// One folder is stored without its own name, several inputs each under their last name.
    /// Links are followed only if they are inputs themselves.
    pub fn read(inputs: &[PathBuf], skip_links: bool) -> Result<Folders> {
        Self::list(inputs, skip_links).map_err(Error::Read)
    }

    /// One file, stored under its own name.
    pub fn single(path: &Path) -> Result<Folders> {
        let read = || {
            let info = fs::metadata(path).map_err(|e| failed(path, e))?;
            let name = path.file_name().unwrap_or_default();
            let name = own_name(name, path)?;
            let kind = if is_executable(&info) {
                Kind::Executable
            } else {
                Kind::File
            };
            Ok(Folders {
                inputs: vec![(name.clone(), path.to_owned())],
                entries: vec![entry(name, kind, &info, path)?],
                skipped: 0,
            })
        };
        read().map_err(Error::Read)
    }

    fn list(paths: &[PathBuf], skip_links: bool) -> std::result::Result<Folders, String> {
        let same = |a: &str, b: &str| {
            a == b || cfg!(windows) && a.to_lowercase() == b.to_lowercase() // as on the disk
        };
        let mut inputs: Vec<(String, PathBuf)> = Vec::new();
        let mut todo = Vec::new();
        for path in paths {
            let mut name = String::new();
            if paths.len() > 1 {
                let Some(last) = path.file_name() else {
                    let path = path.display();
                    return Err(format!("input has no name of its own: {path}"));
                };
                name = own_name(last, path)?;
                if inputs.iter().any(|(other, _)| same(other, &name)) {
                    return Err(format!("two inputs have the same name: {name}"));
                }
            }
            let info = fs::metadata(path).map_err(|e| failed(path, e))?; // follows a link
            inputs.push((name.clone(), path.clone()));
            todo.push((name, path.clone(), info));
        }

        let mut entries = Vec::new();
        let mut skipped = 0;
        while let Some((name, path, info)) = todo.pop() {
            let kind = info.file_type(); // on Windows, a junction counts as a link
            if kind.is_symlink() {
                if !skip_links {
                    return Err(format!(
                        "found a link (use --skip-links to leave links out): {}",
                        path.display()
                    ));
                }
                skipped += 1;
            } else if kind.is_dir() {
                let mut empty = true;
                for child in fs::read_dir(&path).map_err(|e| failed(&path, e))? {
                    let child = child.map_err(|e| failed(&path, e))?;
                    let child_path = child.path();
                    let mut child_name = own_name(&child.file_name(), &child_path)?;
                    if !name.is_empty() {
                        child_name = format!("{name}/{child_name}");
                    }
                    let info = fs::symlink_metadata(&child_path);
                    let info = info.map_err(|e| failed(&child_path, e))?;
                    empty &= skip_links && info.is_symlink();
                    todo.push((child_name, child_path, info));
                }
                if empty && !name.is_empty() {
                    entries.push(entry(name, Kind::EmptyFolder, &info, &path)?);
                }
            } else if kind.is_file() {
                let kind = if is_executable(&info) {
                    Kind::Executable
                } else {
                    Kind::File
                };
                entries.push(entry(name, kind, &info, &path)?);
            } else {
                return Err(format!("neither a file nor a folder: {}", path.display()));
            }
        }
        Ok(Folders {
            inputs,
            entries,
            skipped,
        })
    }

    /// Opens the file of an entry. The error names it.
    pub fn open(&self) -> impl Fn(&Entry) -> io::Result<Named> {
        |entry| {
            let (first, rest) = entry.name.split_once('/').unwrap_or((&entry.name, ""));
            let path = match &self.inputs[..] {
                [(name, folder)] if name.is_empty() => folder.join(&entry.name),
                inputs => {
                    let input = inputs.iter().find(|(name, _)| name == first);
                    let (_, input) = input.expect("every entry comes from an input");
                    if rest.is_empty() {
                        input.clone() // with join, a file would get a "/" at the end
                    } else {
                        input.join(rest)
                    }
                }
            };
            match File::open(&path) {
                Ok(file) => Ok(Named { file, path }),
                Err(e) => Err(io::Error::new(e.kind(), failed(&path, e))),
            }
        }
    }
}

/// A file whose reading errors tell its path.
pub struct Named {
    file: File,
    path: PathBuf,
}

impl Read for Named {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        // the kind matters: "interrupted" means try again
        let named = |e: io::Error| io::Error::new(e.kind(), failed(&self.path, e));
        self.file.read(buffer).map_err(named)
    }
}

/// Stops at names that could not be restored here, or that Windows would open as another file.
fn own_name(name: &std::ffi::OsStr, path: &Path) -> std::result::Result<String, String> {
    let Some(name) = name.to_str() else {
        return Err(format!("name is not valid Unicode: {}", path.display()));
    };
    if cfg!(windows)
        && let Some(problem) = windows_problem(name)
    {
        return Err(format!("cannot store {}: {problem}", path.display()));
    }
    Ok(name.to_owned())
}

fn entry(
    name: String,
    kind: Kind,
    info: &Metadata,
    path: &Path,
) -> std::result::Result<Entry, String> {
    let modified = info.modified().map_err(|e| failed(path, e))?;
    let modified = match modified.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_nanos()).unwrap_or(i64::MAX),
        Err(e) => i64::try_from(e.duration().as_nanos()).map_or(i64::MIN, |n| -n),
    };
    Ok(Entry {
        name,
        kind,
        modified,
        size: if kind == Kind::EmptyFolder {
            0
        } else {
            info.len()
        }, // so far
    })
}

#[cfg(unix)]
fn is_executable(info: &Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    info.permissions().mode() & 0o100 != 0
}

#[cfg(not(unix))]
fn is_executable(_: &Metadata) -> bool {
    false
}

// ---------- restoring ----------

/// Why Windows cannot store this name or treats it specially.
fn windows_problem(name: &str) -> Option<String> {
    for part in name.split('/') {
        let wrong = |c: &char| (*c as u32) < 32 || "\\:*?\"<>|".contains(*c);
        if let Some(c) = part.chars().find(wrong) {
            let c = printable(&c.to_string());
            return Some(format!("the character {c} is not allowed"));
        }
        if part.ends_with(['.', ' ']) {
            return Some("a name cannot end with a dot or a space".into());
        }
        let stem = part.split('.').next().unwrap_or_default();
        let stem = stem.trim_end_matches(' ').to_uppercase();
        let port = stem.strip_prefix("COM").or(stem.strip_prefix("LPT"));
        let digit = |rest: &str| {
            let mut rest = rest.chars();
            let first = rest.next();
            first.is_some_and(|c| "123456789\u{b9}\u{b2}\u{b3}".contains(c))
                && rest.next().is_none()
        };
        let names = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];
        if names.contains(&stem.as_str()) || port.is_some_and(digit) {
            return Some(format!("{part} is the name of a device"));
        }
    }
    None
}

/// Refuse the whole archive before anything is written.
pub fn check_names(entries: &[Entry]) -> Result<()> {
    for entry in entries {
        if cfg!(windows)
            && let Some(problem) = windows_problem(&entry.name)
        {
            let name = printable(&entry.name);
            return Err(Error::Write(format!(
                "cannot restore {name} on Windows: {problem}"
            )));
        }
    }
    Ok(())
}

/// Restore everything into the new, empty folder `target`. Gives up soon after `stopped` says so.
/// After an error, the folder holds only a part.
pub fn restore(
    archive: &mut Archive<impl Read + Seek>,
    target: &Path,
    stopped: impl Fn() -> bool,
) -> Result<()> {
    let entries = archive.entries.clone();
    let mut writer = Writer {
        entries: &entries,
        target,
        started: 0,
        current: None,
        known: Vec::new(),
        stopped,
    };
    archive.restore(|i, piece| {
        writer.start_until(i + 1)?;
        let Some((file, path)) = &mut writer.current else {
            unreachable!("only files have contents");
        };
        file.write_all(piece)
            .map_err(|e| Error::Write(failed(path, e)))
    })?;
    writer.start_until(entries.len())?;
    writer.finish_file();
    Ok(())
}

struct Writer<'a, F> {
    entries: &'a [Entry],
    target: &'a Path,
    started: usize, // entries
    current: Option<(File, PathBuf)>,
    /// The folders of the entry before. Everything in a folder comes in one piece.
    known: Vec<&'a str>,
    stopped: F,
}

impl<'a, F: Fn() -> bool> Writer<'a, F> {
    fn start_until(&mut self, count: usize) -> Result<()> {
        while self.started < count {
            self.finish_file();
            self.check_stopped()?;
            let entries = self.entries;
            self.start(&entries[self.started])?;
            self.started += 1;
        }
        self.check_stopped()
    }

    fn check_stopped(&self) -> Result<()> {
        if (self.stopped)() {
            return Err(Error::Write("stopped".into()));
        }
        Ok(())
    }

    fn start(&mut self, entry: &'a Entry) -> Result<()> {
        let explain = |path: &Path, e: io::Error| {
            use io::ErrorKind::{AlreadyExists, PermissionDenied};
            let taken = matches!(e.kind(), AlreadyExists | PermissionDenied)
                && path.symlink_metadata().is_ok();
            if !taken {
                return Error::Write(failed(path, e));
            }
            // the folder was empty, so the archive itself has both; Windows says "access denied"
            // where a folder has the name of the new file
            Error::Write(format!(
                "cannot restore {}: this system does not distinguish it from another name in the \
                 archive",
                printable(&entry.name)
            ))
        };
        let mut folders: Vec<&str> = entry.name.split('/').collect();
        let file_name = match entry.kind {
            Kind::EmptyFolder => None,
            _ => folders.pop(),
        };
        let pairs = folders.iter().zip(&self.known);
        let same = pairs.take_while(|(a, b)| a == b).count();
        let mut path = self.target.to_owned();
        for (depth, folder) in folders.iter().enumerate() {
            path.push(folder);
            if depth >= same {
                self.check_stopped()?;
                fs::create_dir(&path).map_err(|e| explain(&path, e))?;
            }
        }
        if let Some(name) = file_name {
            path.push(name);
            let mut options = File::options();
            options.write(true).create_new(true);
            #[cfg(unix)]
            if entry.kind == Kind::Executable {
                std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o777); // minus the umask
            }
            let file = options.open(&path).map_err(|e| explain(&path, e))?;
            self.current = Some((file, path));
        }
        self.known = folders;
        Ok(())
    }

    fn finish_file(&mut self) {
        if let Some((file, _)) = self.current.take() {
            set_date(&file, &self.entries[self.started - 1]);
        }
    }
}

/// Not every disk can store every date, and the content matters more, so errors are ignored.
pub fn set_date(file: &File, entry: &Entry) {
    if let Some(date) = system_time(entry.modified) {
        let _ = file.set_modified(date);
    }
}

/// For everyone who may read the file.
#[cfg(unix)]
pub fn make_executable(file: &File) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = file.metadata()?.permissions().mode() & 0o7777;
    file.set_permissions(fs::Permissions::from_mode(mode | (mode & 0o444) >> 2))
}

#[cfg(not(unix))]
pub fn make_executable(_: &File) -> io::Result<()> {
    Ok(())
}

fn system_time(nanoseconds: i64) -> Option<SystemTime> {
    let distance = Duration::from_nanos(nanoseconds.unsigned_abs());
    if nanoseconds < 0 {
        UNIX_EPOCH.checked_sub(distance)
    } else {
        UNIX_EPOCH.checked_add(distance)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        for (seconds, text) in [
            (0, "1970-01-01 00:00:00"),
            (-1, "1969-12-31 23:59:59"),
            (951_782_400, "2000-02-29 00:00:00"),
            (1_798_761_599, "2026-12-31 23:59:59"),
        ] {
            assert_eq!(date(seconds * 1_000_000_000), text);
        }
        assert_eq!(date(-1), "1969-12-31 23:59:59");
        assert_eq!(date(i64::MIN), "1677-09-21 00:12:43");
        assert_eq!(date(i64::MAX), "2262-04-11 23:47:16");
    }

    #[test]
    fn windows_names() {
        for name in [
            "C:\\x",
            "a:b",
            "..\\x",
            "a\\b",
            "a/b.",
            "a /b",
            "...",
            "nul",
            "x/NUL.txt",
            "con .a.b",
            "Com1",
            "lpt\u{b9}.x",
            "CONIN$",
            "a\nb",
            "a?",
            "a|b",
            "\"",
            "a*",
            "<",
            ">",
        ] {
            assert!(windows_problem(name).is_some(), "{name:?}");
        }
        for name in [
            "a", ".a", "a b", "..a", "com", "com0", "com12", "nul1", "xnul", "\u{fc}",
        ] {
            assert_eq!(windows_problem(name), None, "{name:?}");
        }
    }

    #[test]
    fn names_cannot_control_a_terminal() {
        assert_eq!(
            printable("a\u{1b}[2J\u{202e}\u{fc}\u{85}"),
            "a\\u{1b}[2J\\u{202e}\u{fc}\\u{85}"
        );
    }
}
