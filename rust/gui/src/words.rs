//! Numbers and errors in words.

use std::time::Duration;

use bitweave::Error;
use bitweave::files::printable;
use bitweave::folder::{Entry, Kind};
use bitweave::tasks::{Failure, Phase};

/// 1234567 as "1,234,567".
pub fn number(n: u64) -> String {
    let digits = n.to_string();
    let mut text = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

pub fn plural(n: usize, word: &str) -> String {
    let s = if n == 1 { "" } else { "s" };
    format!("{} {word}{s}", number(n as u64))
}

/// In units of 1024, as the Windows Explorer does.
pub fn size(bytes: u64) -> String {
    if bytes < 1024 {
        return plural(bytes as usize, "byte");
    }
    let mut value = bytes as f64 / 1024.0;
    let mut units = ["KB", "MB", "GB", "TB", "PB", "EB"].into_iter();
    let mut unit = units.next().unwrap_or_default();
    while value >= 999.95 {
        let Some(next) = units.next() else { break };
        value /= 1024.0;
        unit = next;
    }
    format!("{value:.1} {unit}")
}

/// "12.0 MB to 4.0 MB, 66.7% saved"
pub fn sizes(original: u64, archive: u64) -> String {
    let text = format!("{} to {}", size(original), size(archive));
    if original == 0 {
        return text;
    }
    let saved = 100.0 * (1.0 - archive as f64 / original as f64);
    if saved < 0.0 {
        format!("{text}, {:.1}% larger", -saved)
    } else {
        format!("{text}, {saved:.1}% saved")
    }
}

pub fn count(entries: &[Entry]) -> String {
    let folders = entries.iter().filter(|e| e.kind == Kind::EmptyFolder);
    let empty = folders.count();
    let mut text = plural(entries.len() - empty, "file");
    if empty > 0 {
        text += &format!(" and {}", plural(empty, "empty folder"));
    }
    text
}

pub fn kind(kind: Kind) -> &'static str {
    match kind {
        Kind::File => "File",
        Kind::Executable => "Program",
        Kind::EmptyFolder => "Folder",
    }
}

pub fn time(elapsed: Duration) -> String {
    let seconds = elapsed.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

pub fn phase(phase: Phase, password: bool) -> &'static str {
    match phase {
        Phase::Preparing if password => "Preparing the password, this takes a moment",
        Phase::Preparing => "Getting ready",
        Phase::Compressing => "Compressing",
        Phase::Checking => "Checking that the archive restores your files",
        Phase::Restoring => "Extracting and checking",
    }
}

/// The library also speaks to users of the command, so its hints about options are replaced.
const REPLACED: [(&str, &str); 6] = [
    (
        "output already exists (use --overwrite to replace it): ",
        "This file already exists: ",
    ),
    (
        "found a link (use --skip-links to leave links out): ",
        "Links cannot be stored. To leave them out, turn on \"Leave out links\" under \"More\". \
         Found: ",
    ),
    (
        "--only needs an archive of a folder or several files",
        "The archive has changed and now holds a single file. Open it again",
    ),
    (
        "--only takes out one file, but this is a folder: ",
        "This is a folder, not a file: ",
    ),
    (
        "not in the archive (inspect shows the names): ",
        "The archive has changed and no longer holds this file: ",
    ),
    (
        "a password was given, but the archive is not encrypted",
        "The archive has changed: it was encrypted, and now it is not. Someone may have replaced \
         it. Open it again to look at it",
    ),
];

pub fn failure(failure: &Failure) -> String {
    let text = failure.to_string();
    let text = match failure {
        Failure::Core(Error::Archive(m)) => {
            format!("This is not a BitWeave archive, or it is damaged: {m}")
        }
        // about files, or about the memory that a password needs
        Failure::Core(Error::SizeLimit(m)) if m.ends_with(": use a larger block size") => {
            "The files are too large together for one archive".into()
        }
        Failure::Core(Error::SizeLimit(m)) => m.clone(),
        Failure::Core(Error::Password) => "Wrong password, or the archive is damaged".into(),
        Failure::Check => "Something is wrong in BitWeave: the new archive would not restore your \
             files, so it was not kept. Your files are unchanged"
            .into(),
        _ => {
            let replaced = REPLACED.iter().find_map(|(old, new)| {
                let rest = text.strip_prefix(old)?;
                // what follows is a path, or more about the command
                Some(format!(
                    "{new}{}",
                    if old.ends_with(": ") { rest } else { "" }
                ))
            });
            replaced.unwrap_or(text)
        }
    };
    sentence(without_number(&text))
}

/// The number of a system error helps nobody who sees this.
fn without_number(text: &str) -> &str {
    match text.rsplit_once(" (os error ") {
        Some((start, end)) if end.trim_end_matches(')').parse::<i32>().is_ok() => start,
        _ => text,
    }
}

/// Names from an archive can be part of the text, so it is made printable.
fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        // not the first letter of a path
        Some(first) if first.is_ascii_lowercase() && !is_path(text) => {
            printable(&format!("{}{}", first.to_ascii_uppercase(), chars.as_str()))
        }
        _ => printable(text),
    }
}

fn is_path(text: &str) -> bool {
    let start = text.split(' ').next().unwrap_or_default();
    start.contains(['/', '\\']) || start.get(1..2) == Some(":")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(number(0), "0");
        assert_eq!(number(999), "999");
        assert_eq!(number(1_234_567), "1,234,567");
        for (bytes, text) in [
            (0, "0 bytes"),
            (1, "1 byte"),
            (1023, "1,023 bytes"),
            (1024, "1.0 KB"),
            (1024 * 1024 - 1, "1.0 MB"),
            (u64::MAX, "16.0 EB"),
        ] {
            assert_eq!(size(bytes), text);
        }
        assert_eq!(sizes(2048, 1024), "2.0 KB to 1.0 KB, 50.0% saved");
        assert_eq!(sizes(1000, 1053), "1,000 bytes to 1.0 KB, 5.3% larger");
        assert_eq!(sizes(0, 53), "0 bytes to 53 bytes");
        assert_eq!(time(Duration::from_secs(61)), "1:01");
        assert_eq!(time(Duration::from_secs(3600)), "1:00:00");
    }

    #[test]
    fn failures() {
        let file = |text: &str| failure(&Failure::File(text.into()));
        assert_eq!(file("c:\\x: no"), "c:\\x: no");
        assert_eq!(file("two inputs"), "Two inputs");
        assert_eq!(file("a\u{202e}"), "A\\u{202e}");
        assert_eq!(file("C:\\x: Gone. (os error 3)"), "C:\\x: Gone.");
        let memory = "not enough memory: the password needs 256 MiB";
        assert_eq!(
            failure(&Failure::Core(Error::SizeLimit(memory.into()))),
            "Not enough memory: the password needs 256 MiB"
        );
        assert_eq!(
            failure(&Failure::Core(Error::Password)),
            "Wrong password, or the archive is damaged"
        );
    }
}
