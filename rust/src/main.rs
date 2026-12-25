//! The `bitweave` command: compress, decompress, inspect. Same behaviour as bitweave/cli.py.
//!
//! Exit codes: 0 success, 1 file or system error, 2 bad arguments, 3 malformed or damaged
//! archive, 4 size limit exceeded, 5 a new archive failed its check (a bug in BitWeave),
//! 130 stopped with Ctrl+C.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Mutex;

use bitweave::archive::{Codec, MAX_BLOCK_SIZE, MIN_BLOCK_SIZE, Reader};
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

/// The file and its size.
fn open(path: &Path) -> Result<(File, u64), Failure> {
    let file = File::open(path).map_err(at(path))?;
    let size = file.metadata().map_err(at(path))?.len();
    Ok((file, size))
}

/// Adds the right file name to reading and writing errors.
fn name_files(input: &Path, output: &Path) -> impl Fn(bitweave::Error) -> Failure {
    let (input, output) = (input.to_owned(), output.to_owned());
    move |e| match e {
        bitweave::Error::Read(m) => Failure::File(format!("{}: {m}", input.display())),
        bitweave::Error::Write(m) => Failure::File(format!("{}: {m}", output.display())),
        e => Failure::Core(e),
    }
}

/// The unfinished output, for `stop` to remove. Creating, renaming and removing it only happen
/// while this is locked, so Ctrl+C never meets a half-done step.
static UNFINISHED: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Let `fill` write a file beside the target, then rename it, so a failure never leaves a partial
/// output.
fn write_output<T>(
    path: &Path,
    fill: impl FnOnce(&mut File) -> Result<T, Failure>,
) -> Result<T, Failure> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}.tmp", std::process::id()));
    let tmp = PathBuf::from(tmp);
    let mut unfinished = UNFINISHED.lock().unwrap();
    let mut file = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(at(&tmp))?;
    *unfinished = Some(tmp.clone());
    drop(unfinished);

    let filled = fill(&mut file);
    drop(file); // Windows cannot rename an open file

    let mut unfinished = UNFINISHED.lock().unwrap();
    let result = filled.and_then(|value| {
        fs::rename(&tmp, path).map_err(at(path))?;
        Ok(value)
    });
    if result.is_err() {
        let _ = fs::remove_file(&tmp); // the first error is the one to report
    }
    *unfinished = None;
    result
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
// `out` is stdout. File names are never written there, as in the Python version.

fn size_summary(original: u64, archive: u64) -> String {
    if original == 0 {
        return format!("0 -> {archive} bytes, ratio n/a, saved n/a");
    }
    let (n, a) = (original as f64, archive as f64);
    let (ratio, saved) = (n / a, 100.0 * (1.0 - a / n));
    format!("{original} -> {archive} bytes, ratio {ratio:.3}, saved {saved:.2}%")
}

/// Read a new archive back from the disk and restore it, without keeping the result. Success must
/// mean that the input can really be restored: its checksum is in the archive.
fn check_archive(file: &mut File, path: &Path) -> Result<u64, Failure> {
    let size = file.metadata().map_err(at(path))?.len();
    file.rewind().map_err(at(path))?;
    match engine::decompress_stream(BufReader::new(file), size, io::sink()) {
        Ok(_) => Ok(size),
        Err(bitweave::Error::Read(m)) => Err(Failure::File(format!("{}: {m}", path.display()))),
        Err(_) => Err(Failure::Check),
    }
}

fn compress(
    input: &Path,
    output: &Path,
    options: &Options,
    out: &mut impl Write,
) -> Result<(), Failure> {
    check_output(output, options.overwrite, input)?;
    let (source, _) = open(input)?;
    let (codecs, tried) = if options.all_codecs {
        (Try::All, &Codec::ALL[..])
    } else {
        (Try::Default, &[Codec::Raw, Codec::Lz77][..])
    };
    let mut report = String::new();
    if options.report {
        let names: String = tried.iter().map(|c| format!(" {:>9}", c.name())).collect();
        report = format!("{:>6} {:>9}{names}  chosen\n", "block", "original");
    }
    let mut count = 0;
    let add_to_report = |info: engine::BlockInfo| {
        if options.report {
            let sizes: String = info.sizes.iter().map(|(_, n)| format!(" {n:>9}")).collect();
            let (len, name) = (info.original_len, info.codec.name());
            report += &format!("{count:>6} {len:>9}{sizes}  {name}\n");
            count += 1;
        }
    };
    let (header, size) = write_output(output, move |file| {
        let writer = BufWriter::new(&mut *file);
        let header =
            engine::compress_stream(source, writer, options.block_size, codecs, add_to_report)
                .map_err(name_files(input, output))?;
        Ok((header, check_archive(file, output)?))
    })?;
    let summary = size_summary(header.original_size, size);
    writeln!(out, "{report}{summary}, restore checked").map_err(at_stdout)
}

fn decompress(
    input: &Path,
    output: &Path,
    options: &Options,
    out: &mut impl Write,
) -> Result<(), Failure> {
    check_output(output, options.overwrite, input)?;
    let (archive, size) = open(input)?;
    let header = write_output(output, move |file| {
        engine::decompress_stream(BufReader::new(archive), size, BufWriter::new(file))
            .map_err(name_files(input, output))
    })?;
    let restored = header.original_size;
    writeln!(out, "{restored} bytes restored, SHA-256 matches").map_err(at_stdout)
}

fn inspect(path: &Path, out: &mut impl Write) -> Result<(), Failure> {
    let (file, size) = open(path)?;
    let failed = name_files(path, path);
    let mut reader = Reader::new(BufReader::new(file), size).map_err(&failed)?;
    let h = reader.header.clone();
    let digest: String = h.sha256.iter().map(|b| format!("{b:02x}")).collect();
    let summary = size_summary(h.original_size, size);
    write!(
        out,
        "version     {}\nblock size  {}\nblocks      {}\nsha-256     {digest}\nsize        {summary}\n",
        h.version, h.block_size, h.block_count
    )
    .map_err(at_stdout)?;
    if h.block_count > 0 {
        let (a, b, c) = ("block", "original", "stored");
        writeln!(out, "\n{a:>6} {b:>9} {c:>9}  codec").map_err(at_stdout)?;
    }
    for i in 0.. {
        let Some((codec, stored)) = reader.next_block().map_err(&failed)? else {
            break;
        };
        reader.skip_body(stored).map_err(&failed)?;
        let (len, name) = (h.block_length(i), codec.name());
        writeln!(out, "{i:>6} {len:>9} {stored:>9}  {name}").map_err(at_stdout)?;
    }
    let note = "Layout only: block contents were not decoded or checked.";
    writeln!(out, "\n{note}").map_err(at_stdout)
}

/// Not print!, which panics when the reader has gone, as in `bitweave inspect x | head`.
fn at_stdout(e: io::Error) -> Failure {
    at(Path::new("output"))(e)
}

fn run(args: impl IntoIterator<Item = OsString>) -> Result<(), Failure> {
    let mut out = BufWriter::new(io::stdout().lock());
    match parse(args).map_err(Failure::Usage)? {
        Command::Help => out.write_all(HELP.as_bytes()).map_err(at_stdout)?,
        Command::Version => {
            writeln!(out, "bitweave {}", env!("CARGO_PKG_VERSION")).map_err(at_stdout)?
        }
        Command::Compress(input, output, options) => compress(&input, &output, &options, &mut out)?,
        Command::Decompress(input, output, options) => {
            decompress(&input, &output, &options, &mut out)?
        }
        Command::Inspect(path) => inspect(&path, &mut out)?,
    }
    out.flush().map_err(at_stdout)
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
            bitweave::Error::Read(m) | bitweave::Error::Write(m) => (1, m),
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

    /// A new folder for one test.
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bitweave-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_wrong_new_archive_is_noticed() {
        let dir = folder("check");
        let (mut archive, _) = engine::compress(b"some data", 1024, Try::Default).unwrap();
        for damaged in [false, true] {
            let target = dir.join(format!("{damaged}"));
            let result = write_output(&target, |file| {
                file.write_all(&archive).unwrap();
                check_archive(file, &target)
            });
            if damaged {
                assert!(matches!(result, Err(Failure::Check)));
            } else {
                assert!(matches!(result, Ok(size) if size == archive.len() as u64));
            }
            assert_eq!(target.exists(), !damaged);
            *archive.last_mut().unwrap() ^= 1;
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_failed_write_leaves_nothing_behind() {
        let dir = folder("write");
        let target = dir.join("target");
        fs::create_dir_all(target.join("not empty")).unwrap(); // so the rename must fail
        let result = write_output(&target, |file| file.write_all(b"x").map_err(at(&target)));
        assert!(matches!(result, Err(Failure::File(_))));
        let names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(names, ["target"]);
    }
}
