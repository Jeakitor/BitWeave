//! The `bitweave` command: compress, decompress, inspect. Same behaviour as bitweave/cli.py.
//!
//! Exit codes: 0 success, 1 file or system error, 2 bad arguments, 3 malformed or damaged
//! archive, 4 size limit exceeded, 5 a new archive failed its check (a bug in BitWeave),
//! 130 stopped with Ctrl+C.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, Read, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Mutex;

use bitweave::archive::{self, Codec, HEADER_SIZE, MAX_BLOCK_SIZE, MAX_ORIGINAL, MIN_BLOCK_SIZE};
use bitweave::engine::{self, DEFAULT_BLOCK_SIZE, Try};

const HELP: &str = "\
Lossless block compressor.

usage:
  bitweave compress INPUT OUTPUT [--block-size BYTES] [--report] [--all-codecs] [--overwrite]
  bitweave decompress ARCHIVE OUTPUT [--overwrite]
  bitweave inspect ARCHIVE
  bitweave --version

compress      compress a file into a .bwv archive
decompress    restore the original file from an archive
inspect       show an archive's header and block layout

--block-size  1024 to 1048576 bytes, default 262144
--report      show the size of each codec tried, per block
--all-codecs  also try Huffman and LZW alone: slower, rarely smaller
--overwrite   replace an existing output file
";

enum Failure {
    File(String),
    Usage(String),
    Core(bitweave::Error),
    /// A new archive does not restore its input.
    Check,
}

impl From<bitweave::Error> for Failure {
    fn from(e: bitweave::Error) -> Self {
        Failure::Core(e)
    }
}

/// Turns a system error into a failure that names the file.
fn at(path: &Path) -> impl Fn(io::Error) -> Failure {
    move |e| Failure::File(format!("{}: {e}", path.display()))
}

// ---------- arguments ----------

#[derive(Debug, PartialEq)]
struct Options {
    block_size: usize,
    report: bool,
    all_codecs: bool,
    overwrite: bool,
}

#[derive(Debug, PartialEq)]
enum Command {
    Help,
    Version,
    Compress(PathBuf, PathBuf, Options),
    Decompress(PathBuf, PathBuf, Options),
    Inspect(PathBuf),
}

fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command, String> {
    let mut args = args.into_iter();
    let command = args.next().ok_or("a command is required")?;
    let allowed: &[&str] = match command.to_str() {
        Some("-h" | "--help") => return Ok(Command::Help),
        Some("--version") => return Ok(Command::Version),
        Some("compress") => &["--block-size", "--report", "--all-codecs", "--overwrite"],
        Some("decompress") => &["--overwrite"],
        Some("inspect") => &[],
        _ => return Err(format!("unknown command: {}", command.display())),
    };
    let mut options = Options {
        block_size: DEFAULT_BLOCK_SIZE,
        report: false,
        all_codecs: false,
        overwrite: false,
    };
    let mut paths = Vec::new();
    let mut only_paths = false; // after "--"
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy().into_owned();
        if only_paths || !text.starts_with('-') || text == "-" {
            paths.push(PathBuf::from(arg));
            continue;
        }
        let (name, value) = match text.split_once('=') {
            Some((name, value)) => (name, Some(value.to_owned())),
            None => (text.as_str(), None),
        };
        match name {
            "--" => only_paths = true,
            "-h" | "--help" => return Ok(Command::Help),
            _ if !allowed.contains(&name) => return Err(format!("unknown option: {text}")),
            "--block-size" => {
                let value = value
                    .or_else(|| args.next().map(|v| v.to_string_lossy().into_owned()))
                    .ok_or("--block-size needs a number")?;
                options.block_size = value
                    .parse()
                    .ok()
                    .filter(|n| (MIN_BLOCK_SIZE..=MAX_BLOCK_SIZE).contains(n))
                    .ok_or(format!(
                        "--block-size must be {MIN_BLOCK_SIZE}..{MAX_BLOCK_SIZE} bytes, not {value}"
                    ))?;
            }
            _ if value.is_some() => return Err(format!("{name} takes no value")),
            "--report" => options.report = true,
            "--all-codecs" => options.all_codecs = true,
            _ => options.overwrite = true,
        }
    }
    let mut paths = paths.into_iter();
    match (command.to_str(), paths.next(), paths.next(), paths.next()) {
        (Some("compress"), Some(a), Some(b), None) => Ok(Command::Compress(a, b, options)),
        (Some("decompress"), Some(a), Some(b), None) => Ok(Command::Decompress(a, b, options)),
        (Some("inspect"), Some(a), None, _) => Ok(Command::Inspect(a)),
        _ => Err(format!("wrong number of files for {}", command.display())),
    }
}

// ---------- files ----------

/// Fail before the slow work. shortcut: a file created after this check is still replaced.
fn check_output(path: &Path, overwrite: bool, source: &Path) -> Result<(), Failure> {
    let refuse = |reason: &str| Err(Failure::File(format!("{reason}: {}", path.display())));
    let folder = match path.parent() {
        Some(folder) if folder != Path::new("") => folder,
        _ => Path::new("."),
    };
    if !folder.is_dir() {
        let folder = folder.display();
        return Err(Failure::File(format!(
            "output folder does not exist: {folder}"
        )));
    }
    if !path.exists() {
        return Ok(());
    }
    if !path.is_file() {
        return refuse("output is not a regular file");
    }
    // A hard link to the input is not noticed here, but it is harmless: the output replaces the
    // name, and the input keeps its data.
    if let (Ok(a), Ok(b)) = (source.canonicalize(), path.canonicalize())
        && a == b
    {
        return refuse("input and output are the same file");
    }
    if !overwrite {
        return refuse("output already exists (use --overwrite to replace it)");
    }
    Ok(())
}

/// Refuses files over the limit before reading them.
fn read_input(path: &Path) -> Result<Vec<u8>, Failure> {
    let file = File::open(path).map_err(at(path))?;
    let mut size = file.metadata().map_err(at(path))?.len();
    let mut data = Vec::new();
    if size <= MAX_ORIGINAL {
        // the limit also holds if the file grows meanwhile
        size = file
            .take(MAX_ORIGINAL + 1)
            .read_to_end(&mut data)
            .map_err(at(path))? as u64;
    }
    if size > MAX_ORIGINAL {
        let message = format!("input exceeds the {MAX_ORIGINAL}-byte limit");
        return Err(bitweave::Error::SizeLimit(message).into());
    }
    Ok(data)
}

/// Checks the size and the header before reading the rest.
fn read_archive(path: &Path) -> Result<Vec<u8>, Failure> {
    let bad = |message: String| Err(bitweave::Error::Archive(message).into());
    let file = File::open(path).map_err(at(path))?;
    let size = file.metadata().map_err(at(path))?.len();
    let mut data = Vec::new();
    let read =
        |limit: u64, data: &mut Vec<u8>| (&file).take(limit).read_to_end(data).map_err(at(path));
    read(HEADER_SIZE as u64, &mut data)?;
    let Ok(head) = data.as_slice().try_into() else {
        return bad("file shorter than archive header".into());
    };
    if !archive::parse_header(head)?
        .archive_size_bounds()
        .contains(&size)
    {
        return bad(format!(
            "file size {size} outside valid bounds for this header"
        ));
    }
    read(size - HEADER_SIZE as u64 + 1, &mut data)?; // one more, to notice a growing file
    if data.len() as u64 != size {
        return bad("file changed while reading".into());
    }
    Ok(data)
}

/// The unfinished output, for `stop` to remove. Creating, renaming and removing it only happen
/// while this is locked, so Ctrl+C never meets a half-done step.
static UNFINISHED: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Write beside the target, then rename, so a failure never leaves a partial output.
fn write_output(path: &Path, data: &[u8]) -> Result<(), Failure> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}.tmp", std::process::id()));
    let tmp = PathBuf::from(tmp);
    let mut unfinished = UNFINISHED.lock().unwrap();
    let mut file = File::create_new(&tmp).map_err(at(&tmp))?;
    *unfinished = Some(tmp.clone());
    drop(unfinished);

    let written = file.write_all(data);
    drop(file); // Windows cannot rename an open file

    let mut unfinished = UNFINISHED.lock().unwrap();
    let result = written.and_then(|()| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(&tmp); // the first error is the one to report
    }
    *unfinished = None;
    result.map_err(at(path))
}

/// Ctrl+C: runs on its own thread while the command is still working.
fn stop() {
    // stays locked until the program has ended, so that no new file can appear
    let unfinished = UNFINISHED.lock().unwrap();
    if let Some(tmp) = &*unfinished {
        let _ = fs::remove_file(tmp);
    }
    let _ = writeln!(io::stderr(), "bitweave: stopped");
    std::process::exit(130);
}

// ---------- commands ----------
// They return the text for stdout. It never contains file names, as in the Python version.

fn size_summary(original: u64, archive: u64) -> String {
    if original == 0 {
        return format!("0 -> {archive} bytes, ratio n/a, saved n/a");
    }
    let (n, a) = (original as f64, archive as f64);
    let (ratio, saved) = (n / a, 100.0 * (1.0 - a / n));
    format!("{original} -> {archive} bytes, ratio {ratio:.3}, saved {saved:.2}%")
}

/// Success must mean that the input can really be restored.
fn check_archive(archive: &[u8], data: &[u8]) -> Result<(), Failure> {
    match engine::decompress(archive) {
        Ok(restored) if restored == data => Ok(()),
        _ => Err(Failure::Check),
    }
}

fn compress(input: &Path, output: &Path, options: &Options) -> Result<String, Failure> {
    check_output(output, options.overwrite, input)?;
    let data = read_input(input)?;
    let codecs = if options.all_codecs {
        Try::All
    } else {
        Try::Default
    };
    let (archive, infos) = engine::compress(&data, options.block_size, codecs)?;
    check_archive(&archive, &data)?;
    write_output(output, &archive)?;

    let mut text = String::new();
    if options.report {
        let tried = match codecs {
            Try::All => &Codec::ALL[..],
            _ => &[Codec::Raw, Codec::Lz77],
        };
        let names: String = tried.iter().map(|c| format!(" {:>9}", c.name())).collect();
        _ = writeln!(text, "{:>6} {:>9}{names}  chosen", "block", "original");
        for (i, info) in infos.iter().enumerate() {
            let sizes: String = info.sizes.iter().map(|(_, n)| format!(" {n:>9}")).collect();
            let (len, name) = (info.original_len, info.codec.name());
            _ = writeln!(text, "{i:>6} {len:>9}{sizes}  {name}");
        }
    }
    let summary = size_summary(data.len() as u64, archive.len() as u64);
    Ok(text + &summary + ", restore checked\n")
}

fn decompress(input: &Path, output: &Path, options: &Options) -> Result<String, Failure> {
    check_output(output, options.overwrite, input)?;
    let data = engine::decompress(&read_archive(input)?)?;
    write_output(output, &data)?;
    Ok(format!("{} bytes restored, SHA-256 matches\n", data.len()))
}

fn inspect(path: &Path) -> Result<String, Failure> {
    let data = read_archive(path)?;
    let (h, blocks) = archive::unpack(&data)?;
    let digest: String = h.sha256.iter().map(|b| format!("{b:02x}")).collect();
    let mut text = format!(
        "version     {}\nblock size  {}\nblocks      {}\nsha-256     {digest}\nsize        {}\n",
        h.version,
        h.block_size,
        h.block_count,
        size_summary(h.original_size, data.len() as u64)
    );
    if !blocks.is_empty() {
        _ = writeln!(
            text,
            "\n{:>6} {:>9} {:>9}  codec",
            "block", "original", "stored"
        );
    }
    for (i, (codec, body)) in blocks.iter().enumerate() {
        let (len, stored, name) = (h.block_length(i), body.len(), codec.name());
        _ = writeln!(text, "{i:>6} {len:>9} {stored:>9}  {name}");
    }
    Ok(text + "\nLayout only: block contents were not decoded or checked.\n")
}

fn run(args: impl IntoIterator<Item = OsString>) -> Result<(), Failure> {
    let text = match parse(args).map_err(Failure::Usage)? {
        Command::Help => HELP.to_owned(),
        Command::Version => format!("bitweave {}\n", env!("CARGO_PKG_VERSION")),
        Command::Compress(input, output, options) => compress(&input, &output, &options)?,
        Command::Decompress(input, output, options) => decompress(&input, &output, &options)?,
        Command::Inspect(path) => inspect(&path)?,
    };
    // not print!, which panics when the reader has gone, as in `bitweave inspect x | head`
    io::stdout()
        .write_all(text.as_bytes())
        .map_err(at(Path::new("output")))
}

fn main() -> ExitCode {
    let _ = ctrlc::set_handler(stop); // without it, Ctrl+C still ends the program
    let (code, message) = match run(std::env::args_os().skip(1)) {
        Ok(()) => return ExitCode::SUCCESS,
        Err(Failure::File(m)) => (1, m),
        Err(Failure::Usage(m)) => (2, format!("{m}\nTry: bitweave --help")),
        Err(Failure::Core(e)) => match e {
            bitweave::Error::Archive(m) => (3, format!("bad archive: {m}")),
            bitweave::Error::SizeLimit(m) => (4, format!("size limit: {m}")),
            bitweave::Error::Argument(m) => (2, m),
        },
        Err(Failure::Check) => {
            let m =
                "internal error: the new archive does not restore the input, so it was not written";
            (5, m.to_owned())
        }
    };
    let _ = writeln!(io::stderr(), "bitweave: {message}");
    ExitCode::from(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(line: &str) -> Result<Command, String> {
        parse(line.split_whitespace().map(OsString::from))
    }

    #[test]
    fn arguments() {
        let options = |block_size, report| Options {
            block_size,
            report,
            all_codecs: false,
            overwrite: false,
        };
        let compress = |o| Ok(Command::Compress("a".into(), "b".into(), o));
        assert_eq!(parsed("compress a b"), compress(options(262_144, false)));
        assert_eq!(
            parsed("compress --block-size 1024 a --report b"),
            compress(options(1024, true))
        );
        assert_eq!(
            parsed("compress a --block-size=2048 b"),
            compress(options(2048, false))
        );
        assert_eq!(
            parsed("inspect -- --report"),
            Ok(Command::Inspect("--report".into()))
        );
        for wrong in [
            "",
            "x",
            "compress a",
            "compress a b c",
            "inspect a b",
            "inspect a --report",
            "compress a b --report=1",
            "compress a b --block-size",
            "compress a b --block-size 1023",
        ] {
            assert!(parsed(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_wrong_new_archive_is_noticed() {
        let (mut archive, _) = engine::compress(b"some data", 1024, Try::Default).unwrap();
        assert!(check_archive(&archive, b"some data").is_ok());
        assert!(matches!(
            check_archive(&archive, b"other data"),
            Err(Failure::Check)
        ));
        *archive.last_mut().unwrap() ^= 1;
        assert!(matches!(
            check_archive(&archive, b"some data"),
            Err(Failure::Check)
        ));
    }

    #[test]
    fn a_failed_write_leaves_nothing_behind() {
        let dir = std::env::temp_dir().join(format!("bitweave-test-{}", std::process::id()));
        let target = dir.join("target");
        fs::create_dir_all(target.join("not empty")).unwrap(); // so the rename must fail
        assert!(matches!(write_output(&target, b"x"), Err(Failure::File(_))));
        let names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(names, ["target"]);
    }
}
