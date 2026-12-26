//! Default names for new files and folders. An entry name of an archive can be anything, so it is
//! only ever used as a suggestion, after `clean`.

use std::path::{Path, PathBuf};

/// Windows allows 255, and " (2)", ".bwv" or the name of an unfinished file may be added.
const MAX_UNITS: usize = 200;

/// A name that every system can store, without separators.
pub fn clean(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(|&c| !is_hidden(c))
        .map(|c| if "/\\:*?\"<>|".contains(c) { '_' } else { c })
        .collect();
    let mut name = shorten(name.trim());
    name.truncate(name.trim_end_matches(['.', ' ']).len()); // Windows drops these
    if name.is_empty() {
        return "file".into();
    }
    if is_device(&name) {
        name.insert(0, '_');
    }
    name
}

/// Control characters, and those that change the order of the text around them.
fn is_hidden(c: char) -> bool {
    bitweave::files::printable(c.encode_utf8(&mut [0; 4])).len() != c.len_utf8()
}

/// Windows opens a device instead of a file with such a name, whatever the extension.
fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default();
    let stem = stem.trim_end().to_uppercase();
    let port = stem.strip_prefix("COM").or(stem.strip_prefix("LPT"));
    let digit = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "¹", "²", "³"];
    ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str())
        || port.is_some_and(|rest| digit.contains(&rest))
}

/// Cuts a long name before its extension.
fn shorten(name: &str) -> String {
    if units(name) <= MAX_UNITS {
        return name.into();
    }
    let extension = match name.rfind('.') {
        Some(dot) if units(&name[dot..]) <= 20 => &name[dot..],
        _ => "",
    };
    let mut left = MAX_UNITS - units(extension);
    let stem = name.chars().take_while(|c| {
        let fits = c.len_utf16() <= left;
        left = left.saturating_sub(c.len_utf16());
        fits
    });
    stem.chain(extension.chars()).collect()
}

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Where the new archive goes, if the user does not choose: beside the first input.
pub fn default_output(inputs: &[PathBuf]) -> Option<PathBuf> {
    let first = inputs.first()?;
    let Some(folder) = first.parent() else {
        return Some(first.join("archive.bwv")); // a whole disk
    };
    let named = if inputs.len() == 1 {
        first.file_name()
    } else {
        folder.file_name()
    };
    let mut name = named.unwrap_or("archive".as_ref()).to_owned();
    name.push(".bwv");
    Some(folder.join(name))
}

/// The name of an archive without `.bwv`.
pub fn stem(archive: &Path) -> String {
    let name = archive.file_name().unwrap_or_default().to_string_lossy();
    let cut = name.len().saturating_sub(4);
    match name.get(cut..) {
        Some(end) if end.eq_ignore_ascii_case(".bwv") => clean(&name[..cut]),
        _ => clean(&name),
    }
}

/// `name`, or `name (2)` and so on if that is taken in `folder`.
pub fn free(folder: &Path, name: &str) -> String {
    let taken = |name: &str| folder.join(name).symlink_metadata().is_ok();
    if !taken(name) {
        return name.into();
    }
    (2..)
        .map(|n| format!("{name} ({n})"))
        .find(|name| !taken(name))
        .expect("a folder is not endless")
}

/// The part after the last `/`.
pub fn last(entry: &str) -> &str {
    entry.rsplit('/').next().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleaned() {
        for (name, expected) in [
            ("report.txt", "report.txt"),
            (".profile", ".profile"),
            ("über uns", "über uns"),
            ("..\\..\\x", ".._.._x"),
            ("C:/x", "C__x"),
            ("a?b*c|d\"e<f>g", "a_b_c_d_e_f_g"),
            ("name. . ", "name"),
            ("..", "file"),
            ("", "file"),
            ("\n\u{202e}", "file"),
            ("gpj.\u{202e}exe", "gpj.exe"),
            ("nul", "_nul"),
            ("Con .txt", "_Con .txt"),
            ("LPT1.a.b", "_LPT1.a.b"),
            ("com\u{b9}", "_com\u{b9}"),
            ("com10", "com10"),
            ("console", "console"),
        ] {
            assert_eq!(clean(name), expected, "{name:?}");
            assert_eq!(clean(expected), expected); // the text field for a name relies on it
        }
    }

    #[test]
    fn long_names_keep_their_extension() {
        let name = clean(&format!("{}.jpeg", "é😀".repeat(200)));
        assert!(units(&name) <= MAX_UNITS && units(&name) > MAX_UNITS - 3);
        assert!(name.ends_with(".jpeg"));
        assert_eq!(clean(&name), name);
        assert_eq!(clean(&"x".repeat(1000)).len(), MAX_UNITS);
    }

    #[test]
    fn outputs() {
        let output = |paths: &[&str]| {
            let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
            default_output(&paths)
        };
        assert_eq!(output(&[]), None);
        assert_eq!(output(&["/a/b.txt"]), Some("/a/b.txt.bwv".into()));
        assert_eq!(output(&["/a/b", "/a/c"]), Some("/a/a.bwv".into()));
        assert_eq!(output(&["/b", "/c"]), Some("/archive.bwv".into()));
        assert_eq!(output(&["/"]), Some("/archive.bwv".into()));
    }

    #[test]
    fn stems() {
        for (path, expected) in [
            ("/a/b.txt.bwv", "b.txt"),
            ("b.BWV", "b"),
            ("b.age", "b.age"),
            (".bwv", "file"),
            ("é", "é"),
        ] {
            assert_eq!(stem(Path::new(path)), expected);
        }
    }
}
