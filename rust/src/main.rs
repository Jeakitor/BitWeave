//! The `bitweave` command: compress, decompress, inspect. Same behaviour as bitweave/cli.py, which
//! has no encryption.
//!
//! Exit codes: 0 success, 1 file or system error, 2 bad arguments, 3 malformed or damaged
//! archive or wrong password, 4 size limit exceeded, 5 a new archive failed its check (a bug in
//! BitWeave), 130 stopped with Ctrl+C.

use std::ffi::OsString;
use std::fs;
use std::io::{self, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use bitweave::archive::{Codec, MAX_BLOCK_SIZE, MIN_BLOCK_SIZE, Reader};
use bitweave::engine::{BlockInfo, DEFAULT_BLOCK_SIZE, Try};
use bitweave::files;
use bitweave::folder::{Entry, Kind};
use bitweave::tasks::{
    self, CompressOptions, Content, DecompressOptions, Failure, Job, SHORT_PASSWORD, at, name_files,
};

const HELP: &str = "\
Lossless block compressor.

usage:
  bitweave compress INPUT... OUTPUT [--encrypt] [--block-size BYTES] [--report]
                    [--all-codecs] [--skip-links] [--overwrite]
  bitweave decompress ARCHIVE OUTPUT [--only NAME] [--overwrite]
  bitweave inspect ARCHIVE
  bitweave --version

compress      compress files or folders into a .bwv archive, which is named last
decompress    restore the original file or folder from an archive
inspect       show an archive's header and its blocks or files

--encrypt     protect the archive with a password, for which you are asked
--password-file FILE
              read the password from the first line of this file instead of asking;
              for all three commands
--block-size  1024 to 1048576 bytes, default 262144
--report      show the size of each codec tried, per block
--all-codecs  also try Huffman and LZW alone: slower, rarely smaller
--skip-links  leave out links inside folders instead of stopping
--only        take out one file of a folder, named as inspect shows it
--overwrite   replace an existing output file

A forgotten password cannot be recovered. BitWeave's encryption is new and has not been
reviewed by independent experts.
";

/// Watched by the Ctrl+C handler.
static JOB: Job = Job::new();

// ---------- arguments ----------

#[derive(Debug, PartialEq)]
struct Options {
    block_size: usize,
    report: bool,
    all_codecs: bool,
    skip_links: bool,
    encrypt: bool,
    password_file: Option<PathBuf>,
    only: Option<String>,
    overwrite: bool,
}

#[derive(Debug, PartialEq)]
enum Command {
    Help,
    Version,
    Compress(Vec<PathBuf>, PathBuf, Options),
    Decompress(PathBuf, PathBuf, Options),
    Inspect(PathBuf, Options),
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
            "--encrypt",
            "--password-file",
            "--overwrite",
        ],
        Some("decompress") => &["--only", "--password-file", "--overwrite"],
        Some("inspect") => &["--password-file"],
        _ => return Err(format!("unknown command: {}", command.display())),
    };
    let mut options = Options {
        block_size: DEFAULT_BLOCK_SIZE,
        report: false,
        all_codecs: false,
        skip_links: false,
        encrypt: false,
        password_file: None,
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
            "--password-file" => {
                let value = value.map(OsString::from).or_else(|| args.next());
                options.password_file = Some(value.ok_or("--password-file needs a file")?.into());
            }
            _ if value.is_some() => return Err(format!("{name} takes no value")),
            "--report" => options.report = true,
            "--all-codecs" => options.all_codecs = true,
            "--skip-links" => options.skip_links = true,
            "--encrypt" => options.encrypt = true,
            _ => options.overwrite = true,
        }
    }
    if command == "compress" && options.password_file.is_some() && !options.encrypt {
        return Err("--password-file needs --encrypt".into());
    }
    if command == "compress" && paths.len() > 1 {
        let output = paths.pop().expect("there are at least two");
        return Ok(Command::Compress(paths, output, options));
    }
    let mut paths = paths.into_iter();
    match (command.to_str(), paths.next(), paths.next(), paths.next()) {
        (Some("decompress"), Some(a), Some(b), None) => Ok(Command::Decompress(a, b, options)),
        (Some("inspect"), Some(a), None, _) => Ok(Command::Inspect(a, options)),
        _ => Err(format!("wrong number of files for {}", command.display())),
    }
}

// ---------- passwords ----------

/// While a password is typed, the console shows nothing. On Windows, the Ctrl+C handler ends the
/// program without returning from the prompt, so it has to put the console back.
#[cfg(windows)]
mod console {
    use std::fs::File;
    use std::sync::Mutex;
    use winapi_util::console::{mode, set_mode};

    static BEFORE: Mutex<Option<(File, u32)>> = Mutex::new(None);

    pub fn save() {
        let console = File::options().read(true).write(true).open("CONIN$");
        *BEFORE.lock().unwrap() = console.ok().and_then(|c| mode(&c).ok().map(|m| (c, m)));
    }

    pub fn restore() {
        if let Some((console, before)) = BEFORE.lock().unwrap().take() {
            let _ = set_mode(&console, before);
        }
    }
}

/// Elsewhere, Ctrl+C returns from the prompt, which puts the terminal back.
#[cfg(not(windows))]
mod console {
    pub fn save() {}
    pub fn restore() {}
}

fn ask(prompt: &str) -> Result<String, Failure> {
    console::save();
    let answer = rpassword::prompt_password(prompt);
    console::restore();
    answer.map_err(|e| match e.kind() {
        io::ErrorKind::Interrupted => {
            // Ctrl+C: its handler ends the program at any moment, with its own message
            std::thread::sleep(Duration::from_secs(1));
            Failure::Stopped
        }
        _ => Failure::File(format!(
            "cannot ask for the password (use --password-file): {e}"
        )),
    })
}

/// The first line of the file, which must be the only one.
fn read_password(path: &Path) -> Result<String, Failure> {
    let refuse = |reason: &str| Failure::File(format!("{}: {reason}", path.display()));
    let text = String::from_utf8(fs::read(path).map_err(at(path))?)
        .map_err(|_| refuse("the password file is not UTF-8 text"))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text); // some Windows editors add it
    let line = text.strip_suffix('\n').unwrap_or(text);
    let line = line.strip_suffix('\r').unwrap_or(line);
    if line.contains(['\n', '\r']) {
        return Err(refuse("the password file has more than one line"));
    }
    Ok(line.to_owned())
}

/// Replacing the only copy of the password would make the archive useless.
fn keep_password_file(output: &Path, options: &Options) -> Result<(), Failure> {
    if let Some(file) = &options.password_file
        && let (Ok(file), Ok(output)) = (file.canonicalize(), output.canonicalize())
        && file == output
    {
        return Err(Failure::File(format!(
            "the output would replace the password file: {}",
            output.display()
        )));
    }
    Ok(())
}

/// The password for a new archive.
fn new_password(options: &Options) -> Result<Option<String>, Failure> {
    if !options.encrypt {
        return Ok(None);
    }
    let password = match &options.password_file {
        Some(path) => read_password(path)?,
        None => {
            note("A forgotten password cannot be recovered.");
            ask("New password: ")?
        }
    };
    if password.is_empty() {
        return Err(Failure::File("the password is empty".into()));
    }
    if password.chars().count() < SHORT_PASSWORD {
        note(&format!(
            "warning: passwords below {SHORT_PASSWORD} characters are easier to guess"
        ));
    }
    if options.password_file.is_none() && ask("Repeat it: ")? != password {
        return Err(Failure::File("the two passwords are different".into()));
    }
    Ok(Some(password))
}

/// The password for an existing archive, if it needs one.
fn password_for(archive: &Path, options: &Options) -> Result<Option<String>, Failure> {
    match &options.password_file {
        Some(path) => read_password(path).map(Some),
        None if tasks::content(archive)? == Content::Encrypted => ask("Password: ").map(Some),
        None => Ok(None),
    }
}

/// Not on stdout, which may go into a file.
fn note(text: &str) {
    let _ = writeln!(io::stderr(), "bitweave: {text}");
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
    tasks::check_compress(inputs, output, options.overwrite)?;
    keep_password_file(output, options)?;
    let (mut report, codecs) = Report::new(options);
    let task = CompressOptions {
        block_size: options.block_size,
        codecs,
        skip_links: options.skip_links,
        overwrite: options.overwrite,
        password: new_password(options)?,
    };
    let done = tasks::compress(&JOB, inputs, output, &task, |info| report.add(&info))?;
    let mut summary = size_summary(done.original_size, done.archive_size);
    if let Some(entries) = &done.entries {
        summary = format!("{}: {summary}", count(entries));
    }
    summary += ", restore checked";
    if options.encrypt {
        summary += ", encrypted";
    }
    if done.skipped > 0 {
        summary += &format!(", {} left out", plural(done.skipped, "link"));
    }
    let report = report.text.unwrap_or_default();
    writeln!(out, "{report}{summary}").map_err(at_stdout)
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
    keep_password_file(output, options)?;
    let content = tasks::content(input)?;
    let task = DecompressOptions {
        only: options.only.clone(),
        overwrite: options.overwrite,
        password: password_for(input, options)?,
    };
    let done = tasks::decompress(&JOB, input, output, &task)?;
    let size = done.size;
    match &done.entries {
        Some(entries) => {
            let count = count(entries);
            writeln!(out, "{count}: {size} bytes restored, all checksums match")
        }
        None if content == Content::File => {
            writeln!(out, "{size} bytes restored, SHA-256 matches")
        }
        None => writeln!(out, "{size} bytes restored, checksums match"),
    }
    .map_err(at_stdout)
}

fn inspect_folder(path: &Path, options: &Options, out: &mut impl Write) -> Result<(), Failure> {
    let password = password_for(path, options)?;
    let list = tasks::list(&JOB, path, password.as_deref())?;
    let entries = list.entries.unwrap_or_default();
    let summary = size_summary(list.original_size, list.archive_size);
    let encrypted = if list.encrypted {
        "encrypted   yes\n"
    } else {
        ""
    };
    write!(
        out,
        "version     {}\n{encrypted}block size  {}\nblocks      {}\ncontent     {}\nsize        {summary}\n",
        list.version,
        list.block_size,
        list.block_count,
        count(&entries)
    )
    .map_err(at_stdout)?;
    if !entries.is_empty() {
        let (a, b, c) = ("size", "changed (UTC)", "kind");
        writeln!(out, "\n{a:>13}  {b:19}  {c:7}  name").map_err(at_stdout)?;
    }
    for e in &entries {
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

fn inspect(path: &Path, options: &Options, out: &mut impl Write) -> Result<(), Failure> {
    let content = tasks::content(path)?;
    if content == Content::Folder
        || content == Content::Encrypted
        || options.password_file.is_some()
    {
        return inspect_folder(path, options, out);
    }
    let (file, size) = tasks::open(path)?;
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

fn run(command: Command) -> Result<(), Failure> {
    let mut out = BufWriter::new(io::stdout().lock());
    match command {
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
        Command::Inspect(path, options) => inspect(&path, &options, &mut out)?,
    }
    out.flush().map_err(at_stdout)
}

fn main() -> ExitCode {
    // without it, Ctrl+C still ends the program
    let _ = ctrlc::set_handler(|| {
        JOB.interrupt(|left| {
            console::restore();
            if let Some(file) = left {
                note(&format!("could not remove {}", file.display()));
            }
            note("stopped");
            std::process::exit(130);
        })
    });
    let command = match parse(std::env::args_os().skip(1)) {
        Ok(command) => command,
        Err(message) => {
            note(&format!("{message}\nTry: bitweave --help"));
            return ExitCode::from(2);
        }
    };
    let Err(failure) = run(command) else {
        return ExitCode::SUCCESS;
    };
    if let Some(left) = JOB.left_behind() {
        note(&format!("could not remove {}", left.display()));
    }
    note(&failure.to_string());
    ExitCode::from(match failure {
        Failure::File(_) => 1,
        Failure::Core(e) => match e {
            bitweave::Error::Archive(_) | bitweave::Error::Password => 3,
            bitweave::Error::SizeLimit(_) => 4,
            bitweave::Error::Argument(_) => 2,
            bitweave::Error::Read(_) | bitweave::Error::Write(_) => 1,
        },
        Failure::PasswordNeeded => 1, // was asked for before
        Failure::Check => 5,
        Failure::Stopped => 130,
    })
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
            encrypt: false,
            password_file: None,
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
            Ok(Command::Inspect("--report".into(), options(262_144, false)))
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
            "decompress a b --encrypt",
            "compress a b --password-file x",
            "compress a b --encrypt --password-file",
            "compress a b --block-size 1023",
        ] {
            assert!(parsed(wrong).is_err(), "{wrong}");
        }
    }
}
