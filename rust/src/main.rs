//! The `bitweave` command: compress, decompress, inspect. Same behaviour as bitweave/cli.py.
//!
//! A single file becomes a format version 2 archive, folders and several files version 3.
//!
//! Exit codes: 0 success, 1 file or system error, 2 bad arguments, 3 malformed or damaged
//! archive, 4 size limit exceeded, 5 a new archive failed its check (a bug in BitWeave),
//! 130 stopped with Ctrl+C.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bitweave::archive::{Codec, MAGIC, MAX_BLOCK_SIZE, MIN_BLOCK_SIZE, Reader};
use bitweave::engine::{self, BlockInfo, DEFAULT_BLOCK_SIZE, Try};
use bitweave::files::{self, Folders};
use bitweave::folder::{self, Archive, Entry, Kind};

const HELP: &str = "\
Lossless block compressor.

usage:
  bitweave compress INPUT... OUTPUT [--block-size BYTES] [--report] [--all-codecs]
                    [--skip-links] [--overwrite]
  bitweave decompress ARCHIVE OUTPUT [--only NAME] [--overwrite]
  bitweave inspect ARCHIVE
  bitweave --version

compress      compress files or folders into a .bwv archive, which is named last
decompress    restore the original file or folder from an archive
inspect       show an archive's header and its blocks or files

--block-size  1024 to 1048576 bytes, default 262144
--report      show the size of each codec tried, per block
--all-codecs  also try Huffman and LZW alone: slower, rarely smaller
--skip-links  leave out links inside folders instead of stopping
--only        take out one file of a folder, named as inspect shows it
--overwrite   replace an existing output file
";

enum Failure {
    File(String),
    Usage(String),
    Core(bitweave::Error),
    /// A new archive does not restore its input.
    Check,
    /// Ctrl+C.
    Stopped,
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
    skip_links: bool,
    only: Option<String>,
    overwrite: bool,
}

#[derive(Debug, PartialEq)]
enum Command {
    Help,
    Version,
    Compress(Vec<PathBuf>, PathBuf, Options),
    Decompress(PathBuf, PathBuf, Options),
    Inspect(PathBuf),
}

fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command, String> {
    let mut args = args.into_iter();
    let command = args.next().ok_or("a command is required")?;
    let allowed: &[&str] = match command.to_str() {
        Some("-h" | "--help") => return Ok(Command::Help),
        Some("--version") => return Ok(Command::Version),
        Some("compress") => &[
            "--block-size",
            "--report",
            "--all-codecs",
            "--skip-links",
            "--overwrite",
        ],
        Some("decompress") => &["--only", "--overwrite"],
        Some("inspect") => &[],
        _ => return Err(format!("unknown command: {}", command.display())),
    };
    let mut options = Options {
        block_size: DEFAULT_BLOCK_SIZE,
        report: false,
        all_codecs: false,
        skip_links: false,
        only: None,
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
            "--only" => {
                let value = value
                    .or_else(|| args.next().map(|v| v.to_string_lossy().into_owned()))
                    .ok_or("--only needs a name")?;
                options.only = Some(value);
            }
            _ if value.is_some() => return Err(format!("{name} takes no value")),
            "--report" => options.report = true,
            "--all-codecs" => options.all_codecs = true,
            "--skip-links" => options.skip_links = true,
            _ => options.overwrite = true,
        }
    }
    if command == "compress" && paths.len() > 1 {
        let output = paths.pop().expect("there are at least two");
        return Ok(Command::Compress(paths, output, options));
    }
    let mut paths = paths.into_iter();
    match (command.to_str(), paths.next(), paths.next(), paths.next()) {
        (Some("decompress"), Some(a), Some(b), None) => Ok(Command::Decompress(a, b, options)),
        (Some("inspect"), Some(a), None, _) => Ok(Command::Inspect(a)),
        _ => Err(format!("wrong number of files for {}", command.display())),
    }
}

// ---------- files ----------

/// The folder that `path` is in. Fails if it does not exist.
fn output_folder(path: &Path) -> Result<&Path, Failure> {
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
    Ok(folder)
}

/// Fail before the slow work. shortcut: a file created after this check is still replaced.
fn check_output(path: &Path, overwrite: bool, sources: &[PathBuf]) -> Result<(), Failure> {
    let refuse = |reason: &str| Err(Failure::File(format!("{reason}: {}", path.display())));
    output_folder(path)?;
    if !path.exists() {
        return Ok(());
    }
    if !path.is_file() {
        return refuse("output is not a regular file");
    }
    // A hard link to the input is not noticed here, but it is harmless: the output replaces the
    // name, and the input keeps its data.
    if let Ok(output) = path.canonicalize()
        && sources
            .iter()
            .any(|source| source.canonicalize().is_ok_and(|source| source == output))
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

/// Whether this is an archive that holds a folder. None if it is no BitWeave archive.
fn holds_folder(file: &mut File) -> io::Result<Option<bool>> {
    let mut head = Vec::new();
    file.rewind()?;
    file.take(5).read_to_end(&mut head)?;
    file.rewind()?;
    Ok(match head.split_last_chunk::<1>() {
        Some((magic, [version])) if *magic == MAGIC => Some(*version == folder::VERSION),
        _ => None,
    })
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

/// Let `fill` write into a new folder beside the target, then rename it.
fn write_folder(
    path: &Path,
    fill: impl FnOnce(&Path) -> Result<(), Failure>,
) -> Result<(), Failure> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}.tmp", std::process::id()));
    let tmp = PathBuf::from(tmp);
    let mut unfinished = UNFINISHED.lock().unwrap();
    fs::create_dir(&tmp).map_err(at(&tmp))?; // fails if it exists, so everything in it is ours
    *unfinished = Some(tmp.clone());
    drop(unfinished);

    let result = fill(&tmp).and_then(|()| rename_folder(&tmp, path).map_err(at(path)));
    if result.is_err() {
        let _ = fs::remove_dir_all(&tmp); // the first error is the one to report
        if tmp.exists() {
            let tmp = tmp.display();
            let _ = writeln!(io::stderr(), "bitweave: could not remove {tmp}");
        }
    }
    *UNFINISHED.lock().unwrap() = None;
    result
}

/// Windows refuses while a virus scanner still reads one of the new files, so try again.
fn rename_folder(tmp: &Path, path: &Path) -> io::Result<()> {
    let mut attempt = 1;
    loop {
        let result = match path.symlink_metadata() {
            Ok(_) => return Err(io::ErrorKind::AlreadyExists.into()),
            Err(_) => fs::rename(tmp, path),
        };
        match result {
            // access denied, or in use by another program
            Err(e) if cfg!(windows) && attempt < 20 && matches!(e.raw_os_error(), Some(5 | 32)) => {
                std::thread::sleep(Duration::from_millis(100));
                attempt += 1;
            }
            result => return result,
        }
    }
}

/// Ctrl+C while a folder is restored: only the thread that writes it can remove it safely.
static STOPPED: AtomicBool = AtomicBool::new(false);

fn stopped() -> bool {
    STOPPED.load(Ordering::Relaxed)
}

/// Ctrl+C: runs on its own thread while the command is still working.
fn stop() {
    // stays locked until the program has ended, so that no new file can appear
    let unfinished = UNFINISHED.lock().unwrap();
    if let Some(tmp) = &*unfinished {
        if tmp.is_dir() {
            STOPPED.store(true, Ordering::Relaxed);
            return;
        }
        let _ = fs::remove_file(tmp);
    }
    let _ = writeln!(io::stderr(), "bitweave: stopped");
    std::process::exit(130);
}

// ---------- commands ----------
// `out` is stdout.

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

/// The table that --report shows.
struct Report {
    text: Option<String>,
    count: usize,
}

impl Report {
    fn new(options: &Options) -> (Report, Try) {
        let (codecs, tried) = if options.all_codecs {
            (Try::All, &Codec::ALL[..])
        } else {
            (Try::Default, &[Codec::Raw, Codec::Lz77][..])
        };
        let text = options.report.then(|| {
            let names: String = tried.iter().map(|c| format!(" {:>9}", c.name())).collect();
            format!("{:>6} {:>9}{names}  chosen\n", "block", "original")
        });
        (Report { text, count: 0 }, codecs)
    }

    fn add(&mut self, info: &BlockInfo) {
        if let Some(text) = &mut self.text {
            let sizes: String = info.sizes.iter().map(|(_, n)| format!(" {n:>9}")).collect();
            let (count, len, name) = (self.count, info.original_len, info.codec.name());
            *text += &format!("{count:>6} {len:>9}{sizes}  {name}\n");
            self.count += 1;
        }
    }
}

fn compress(
    inputs: &[PathBuf],
    output: &Path,
    options: &Options,
    out: &mut impl Write,
) -> Result<(), Failure> {
    check_output(output, options.overwrite, inputs)?;
    let input = match inputs {
        [input] if !input.is_dir() => input,
        _ => return compress_folders(inputs, output, options, out),
    };
    let (source, _) = open(input)?;
    let (mut report, codecs) = Report::new(options);
    let add_to_report = |info: BlockInfo| report.add(&info);
    let (header, size) = write_output(output, move |file| {
        let writer = BufWriter::new(&mut *file);
        let header =
            engine::compress_stream(source, writer, options.block_size, codecs, add_to_report)
                .map_err(name_files(input, output))?;
        Ok((header, check_archive(file, output)?))
    })?;
    let summary = size_summary(header.original_size, size);
    let report = report.text.unwrap_or_default();
    writeln!(out, "{report}{summary}, restore checked").map_err(at_stdout)
}

fn compress_folders(
    inputs: &[PathBuf],
    output: &Path,
    options: &Options,
    out: &mut impl Write,
) -> Result<(), Failure> {
    // "compress *.txt --overwrite" without an archive name must not replace the last text file
    if output.exists() {
        let mut old = File::open(output).map_err(at(output))?;
        if holds_folder(&mut old).map_err(at(output))?.is_none() {
            return Err(Failure::File(format!(
                "only a BitWeave archive can be replaced when compressing folders or several \
                 files: {}",
                output.display()
            )));
        }
    }
    let parent = output_folder(output)?.canonicalize().map_err(at(output))?;
    for input in inputs {
        if input.is_dir() && parent.starts_with(input.canonicalize().map_err(at(input))?) {
            return Err(Failure::File(format!(
                "the archive cannot be inside a folder that is compressed: {}",
                output.display()
            )));
        }
    }

    let folders = Folders::read(inputs, options.skip_links)?;
    let (mut report, codecs) = Report::new(options);
    let (entries, size) = write_output(output, |file| {
        let entries = folder::compress_stream(
            folders.entries.clone(),
            folders.open(),
            BufWriter::new(&mut *file),
            options.block_size,
            codecs,
            |info| report.add(&info),
        )
        .map_err(|e| match e {
            bitweave::Error::Write(m) => Failure::File(format!("{}: {m}", output.display())),
            e => Failure::Core(e), // a reading error names its file
        })?;
        // read the archive back from the disk, as for a single file
        let size = file.metadata().map_err(at(output))?.len();
        let checked = Archive::open(BufReader::new(file), size).and_then(|mut archive| {
            archive.restore(|_, _| Ok(()))?;
            Ok(archive.entries == entries)
        });
        match checked {
            Ok(true) => Ok((entries, size)),
            Err(bitweave::Error::Read(m)) => {
                Err(Failure::File(format!("{}: {m}", output.display())))
            }
            _ => Err(Failure::Check),
        }
    })?;
    let summary = size_summary(total_size(&entries), size);
    let (report, count) = (report.text.unwrap_or_default(), count(&entries));
    let links = match folders.skipped {
        0 => String::new(),
        n => format!(", {} left out", plural(n, "link")),
    };
    writeln!(out, "{report}{count}: {summary}, restore checked{links}").map_err(at_stdout)
}

fn total_size(entries: &[Entry]) -> u64 {
    entries.iter().map(|e| e.size).sum()
}

fn plural(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

fn count(entries: &[Entry]) -> String {
    let folders = entries.iter().filter(|e| e.kind == Kind::EmptyFolder);
    let empty = folders.count();
    let mut text = plural(entries.len() - empty, "file");
    if empty > 0 {
        text += &format!(" and {}", plural(empty, "empty folder"));
    }
    text
}

fn decompress(
    input: &Path,
    output: &Path,
    options: &Options,
    out: &mut impl Write,
) -> Result<(), Failure> {
    let (mut archive, size) = open(input)?;
    let is_folder = holds_folder(&mut archive).map_err(at(input))?;
    if let Some(name) = &options.only {
        if is_folder == Some(false) {
            return Err(Failure::File(
                "--only needs an archive of a folder or several files; this one holds a single \
                 file, without a name"
                    .into(),
            ));
        }
        check_output(output, options.overwrite, &[input.to_owned()])?;
        return decompress_one(archive, size, input, output, name, out);
    }
    if is_folder == Some(true) {
        return decompress_folder(archive, size, input, output, out);
    }
    check_output(output, options.overwrite, &[input.to_owned()])?;
    let header = write_output(output, move |file| {
        engine::decompress_stream(BufReader::new(archive), size, BufWriter::new(file))
            .map_err(name_files(input, output))
    })?;
    let restored = header.original_size;
    writeln!(out, "{restored} bytes restored, SHA-256 matches").map_err(at_stdout)
}

fn decompress_one(
    archive: File,
    size: u64,
    input: &Path,
    output: &Path,
    name: &str,
    out: &mut impl Write,
) -> Result<(), Failure> {
    let failed = name_files(input, output);
    let mut archive = Archive::open(BufReader::new(archive), size).map_err(&failed)?;
    let entries = &archive.entries;
    let found = |e: &Entry| e.name == name && e.kind != Kind::EmptyFolder;
    let Some(i) = entries.iter().position(found) else {
        let folder = format!("{name}/");
        let is_folder = |e: &Entry| e.name == name || e.name.starts_with(&folder);
        return Err(Failure::File(if entries.iter().any(is_folder) {
            format!("--only takes out one file, but this is a folder: {name}")
        } else {
            format!("not in the archive (inspect shows the names): {name}")
        }));
    };
    let entry = entries[i].clone();
    write_output(output, |file| {
        let mut writer = BufWriter::new(&mut *file);
        let write = |piece: &[u8]| {
            let result = writer.write_all(piece);
            result.map_err(|e| bitweave::Error::Write(e.to_string()))
        };
        archive.restore_one(i, write).map_err(&failed)?;
        writer.flush().map_err(at(output))?;
        drop(writer);
        files::set_date(file, &entry);
        if entry.kind == Kind::Executable {
            files::make_executable(file).map_err(at(output))?;
        }
        Ok(())
    })?;
    writeln!(out, "{} bytes restored, checksums match", entry.size).map_err(at_stdout)
}

fn decompress_folder(
    archive: File,
    size: u64,
    input: &Path,
    output: &Path,
    out: &mut impl Write,
) -> Result<(), Failure> {
    let output: PathBuf = output.components().collect(); // without a "/" at the end
    output_folder(&output)?;
    if output.symlink_metadata().is_ok() {
        return Err(Failure::File(format!(
            "the archive holds a folder, which needs a new name, but this exists: {}",
            output.display()
        )));
    }
    let failed = |e| match e {
        bitweave::Error::Read(m) => Failure::File(format!("{}: {m}", input.display())),
        e => Failure::Core(e), // a writing error names its file
    };
    let mut archive = Archive::open(BufReader::new(archive), size).map_err(failed)?;
    files::check_names(&archive.entries)?;
    write_folder(&output, |tmp| {
        let result = files::restore(&mut archive, tmp, stopped);
        if stopped() {
            return Err(Failure::Stopped);
        }
        result.map_err(failed)
    })?;
    let (count, size) = (count(&archive.entries), total_size(&archive.entries));
    writeln!(out, "{count}: {size} bytes restored, all checksums match").map_err(at_stdout)
}

fn inspect_folder(file: File, size: u64, path: &Path, out: &mut impl Write) -> Result<(), Failure> {
    let archive = Archive::open(BufReader::new(file), size).map_err(name_files(path, path))?;
    let entries = &archive.entries;
    let summary = size_summary(total_size(entries), size);
    write!(
        out,
        "version     {}\nblock size  {}\nblocks      {}\ncontent     {}\nsize        {summary}\n",
        folder::VERSION,
        archive.block_size(),
        archive.block_count(),
        count(entries)
    )
    .map_err(at_stdout)?;
    if !entries.is_empty() {
        let (a, b, c) = ("size", "changed (UTC)", "kind");
        writeln!(out, "\n{a:>13}  {b:19}  {c:7}  name").map_err(at_stdout)?;
    }
    for e in entries {
        let kind = match e.kind {
            Kind::File => "file",
            Kind::Executable => "program",
            Kind::EmptyFolder => "folder",
        };
        let (size, date, name) = (e.size, files::date(e.modified), files::printable(&e.name));
        writeln!(out, "{size:>13}  {date}  {kind:7}  {name}").map_err(at_stdout)?;
    }
    let note = "List only: file contents were not decoded or checked.";
    writeln!(out, "\n{note}").map_err(at_stdout)
}

fn inspect(path: &Path, out: &mut impl Write) -> Result<(), Failure> {
    let (mut file, size) = open(path)?;
    if holds_folder(&mut file).map_err(at(path))? == Some(true) {
        return inspect_folder(file, size, path, out);
    }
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
        Command::Compress(inputs, output, options) => {
            compress(&inputs, &output, &options, &mut out)?
        }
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
        Err(Failure::Stopped) => (130, "stopped".to_owned()),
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
            skip_links: false,
            only: None,
            overwrite: false,
        };
        let compress = |o| Ok(Command::Compress(vec!["a".into()], "b".into(), o));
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
        assert!(matches!(
            parsed("compress a b c --skip-links"),
            Ok(Command::Compress(inputs, output, _)) if inputs.len() == 2 && output == Path::new("c")
        ));
        for wrong in [
            "",
            "x",
            "compress a",
            "inspect a b",
            "inspect a --report",
            "compress a b --report=1",
            "compress a b --block-size",
            "compress a b --only x",
            "decompress a b --only",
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
