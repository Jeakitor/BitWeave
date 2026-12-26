//! Compress, restore and look into archives on the disk. The command and the window program both
//! use this, so that it is written and tested only once.
//!
//! A single file becomes a format version 2 archive, folders and several files version 3. With a
//! password, both become a version 3 archive inside an age file (see `age`).

use std::fmt;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use crate::age::{self, Decryptor, Encryptor};
use crate::archive::{MAGIC, Reader};
use crate::engine::{self, BlockInfo, DEFAULT_BLOCK_SIZE, Try};
use crate::files::{self, Folders};
use crate::folder::{self, Archive, Entry, Kind};
use crate::{Error, Result as CoreResult};

/// Shorter passwords deserve a warning: a computer can try very many of them.
pub const SHORT_PASSWORD: usize = 12;

#[derive(Debug)]
pub enum Failure {
    /// The message names the file.
    File(String),
    Core(Error),
    /// A new archive does not restore its input: a bug in BitWeave.
    Check,
    /// The archive is encrypted, but no password was given.
    PasswordNeeded,
    /// `Job::stop` was called.
    Stopped,
}

impl From<Error> for Failure {
    fn from(e: Error) -> Self {
        Failure::Core(e)
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Failure::File(m) => f.write_str(m),
            Failure::Core(Error::Archive(m)) => write!(f, "bad archive: {m}"),
            Failure::Core(Error::SizeLimit(m)) => write!(f, "size limit: {m}"),
            Failure::Core(e) => e.fmt(f),
            Failure::Check => f.write_str(
                "internal error: the new archive does not restore the input, so it was not written",
            ),
            Failure::PasswordNeeded => {
                f.write_str("the archive is encrypted: a password is needed")
            }
            Failure::Stopped => f.write_str("stopped"),
        }
    }
}

type Result<T> = std::result::Result<T, Failure>;

/// Turns a system error into a failure that names the file.
pub fn at(path: &Path) -> impl Fn(io::Error) -> Failure {
    move |e| Failure::File(format!("{}: {e}", path.display()))
}

// ---------- watching and stopping ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Reading the names of the files, or turning the password into a key.
    Preparing,
    Compressing,
    /// Reading the new archive back.
    Checking,
    Restoring,
}

const PHASES: [Phase; 4] = [
    Phase::Preparing,
    Phase::Compressing,
    Phase::Checking,
    Phase::Restoring,
];

/// One task. Another thread can watch it and stop it. Use a new one for every task.
#[derive(Debug, Default)]
pub struct Job {
    /// The unfinished output. Creating, renaming and removing it only happen while this is locked,
    /// so `interrupt` never meets a half-done step.
    unfinished: Mutex<Option<PathBuf>>,
    stopped: AtomicBool,
    phase: AtomicUsize,
    done: AtomicU64,
    total: AtomicU64,
}

impl Job {
    pub const fn new() -> Job {
        Job {
            unfinished: Mutex::new(None),
            stopped: AtomicBool::new(false),
            phase: AtomicUsize::new(0),
            done: AtomicU64::new(0),
            total: AtomicU64::new(0),
        }
    }

    /// Let the task end soon with `Failure::Stopped`, and remove its unfinished output.
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }

    /// A file or folder that should have been removed after a failure, but could not be. It can
    /// hold decrypted data.
    pub fn left_behind(&self) -> Option<PathBuf> {
        self.unfinished.lock().unwrap().clone()
    }

    /// The current phase, the bytes read in it, and how many there are about. Files can grow, so
    /// the first number can be larger than the second.
    pub fn progress(&self) -> (Phase, u64, u64) {
        (
            PHASES[self.phase.load(Ordering::Relaxed)],
            self.done.load(Ordering::Relaxed),
            self.total.load(Ordering::Relaxed),
        )
    }

    fn start(&self, phase: Phase, total: u64) {
        self.done.store(0, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
        self.phase.store(phase as usize, Ordering::Relaxed);
    }

    /// For Ctrl+C: remove an unfinished file and call `exit`, which must end the program. It gets
    /// the file if that could not be removed. A folder can only be removed safely by the thread
    /// that writes it, so then this returns and the task itself ends soon.
    pub fn interrupt(&self, exit: impl FnOnce(Option<&Path>)) {
        // stays locked until the program has ended, so that no new file can appear
        let unfinished = self.unfinished.lock().unwrap();
        if let Some(tmp) = &*unfinished {
            if tmp.is_dir() {
                return self.stop();
            }
            if remove_file(tmp).is_err() {
                return exit(Some(tmp));
            }
        }
        exit(None);
    }

    fn watch<R>(&self, input: R) -> Watched<'_, R> {
        Watched { input, job: self }
    }

    /// Whatever went wrong after a stop is a result of it.
    fn result<T>(&self, result: Result<T>) -> Result<T> {
        match result {
            Err(_) if self.is_stopped() => Err(Failure::Stopped),
            result => result,
        }
    }
}

/// Counts what is read for a job, and fails when it was stopped.
struct Watched<'a, R> {
    input: R,
    job: &'a Job,
}

impl<R: Read> Read for Watched<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.job.is_stopped() {
            return Err(io::Error::other("stopped"));
        }
        let n = self.input.read(buffer)?;
        self.job.done.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

impl<R: Seek> Seek for Watched<'_, R> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.input.seek(to)
    }
}

// ---------- files ----------

/// The folder that `path` is in. Fails if it does not exist.
fn output_folder(path: &Path) -> Result<&Path> {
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

/// Fail before the slow work, and before asking for a password.
pub fn check_compress(inputs: &[PathBuf], output: &Path, overwrite: bool) -> Result<()> {
    for input in inputs {
        fs::metadata(input).map_err(at(input))?;
    }
    check_output(output, overwrite, inputs)
}

/// Fail before the slow work. shortcut: a file created after this check is still replaced.
fn check_output(path: &Path, overwrite: bool, sources: &[PathBuf]) -> Result<()> {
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
pub fn open(path: &Path) -> Result<(File, u64)> {
    let file = File::open(path).map_err(at(path))?;
    let size = file.metadata().map_err(at(path))?.len();
    Ok((file, size))
}

/// Adds the right file name to reading and writing errors.
pub fn name_files(input: &Path, output: &Path) -> impl Fn(Error) -> Failure {
    let (input, output) = (input.to_owned(), output.to_owned());
    move |e| match e {
        Error::Read(m) => Failure::File(format!("{}: {m}", input.display())),
        Error::Write(m) => Failure::File(format!("{}: {m}", output.display())),
        e => Failure::Core(e),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Content {
    /// One file, in format version 1 or 2.
    File,
    /// Format version 3.
    Folder,
    /// An age file. Only the password shows whether there is a BitWeave archive in it.
    Encrypted,
    /// Not an archive.
    Unknown,
}

/// What the first bytes of a file say.
pub fn content(path: &Path) -> Result<Content> {
    let mut head = Vec::new();
    let file = File::open(path).map_err(at(path))?;
    file.take(age::MAGIC.len() as u64)
        .read_to_end(&mut head)
        .map_err(at(path))?;
    if head == age::MAGIC {
        return Ok(Content::Encrypted);
    }
    Ok(match head.strip_prefix(&MAGIC) {
        Some([folder::VERSION, ..]) => Content::Folder,
        Some([_, ..]) => Content::File,
        _ => Content::Unknown,
    })
}

fn temporary(path: &Path) -> PathBuf {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}.tmp", std::process::id()));
    tmp.into()
}

/// Let `fill` write a file beside the target, then rename it, so a failure never leaves a partial
/// output.
fn write_output<T>(job: &Job, path: &Path, fill: impl FnOnce(&mut File) -> Result<T>) -> Result<T> {
    let tmp = temporary(path);
    let mut unfinished = job.unfinished.lock().unwrap();
    let mut file = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(at(&tmp))?;
    *unfinished = Some(tmp.clone());
    drop(unfinished);

    // it must be on the disk before it can replace an older file
    let filled = fill(&mut file).and_then(|value| {
        file.sync_all().map_err(at(path))?;
        Ok(value)
    });
    drop(file); // Windows cannot rename an open file

    let mut unfinished = job.unfinished.lock().unwrap();
    let result = filled.and_then(|value| {
        patiently(|| fs::rename(&tmp, path)).map_err(at(path))?;
        Ok(value)
    });
    // the first error is the one to report
    if result.is_ok() || remove_file(&tmp).is_ok() {
        *unfinished = None;
    }
    result
}

/// Let `fill` write into a new folder beside the target, then rename it.
fn write_folder(job: &Job, path: &Path, fill: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    let tmp = temporary(path);
    let mut unfinished = job.unfinished.lock().unwrap();
    fs::create_dir(&tmp).map_err(at(&tmp))?; // fails if it exists, so everything in it is ours
    *unfinished = Some(tmp.clone());
    drop(unfinished);

    let rename = || match path.symlink_metadata() {
        Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
        Err(_) => fs::rename(&tmp, path),
    };
    let result = fill(&tmp).and_then(|()| patiently(rename).map_err(at(path)));
    if result.is_err() {
        let _ = fs::remove_dir_all(&tmp); // the first error is the one to report
    }
    if result.is_ok() || !tmp.exists() {
        *job.unfinished.lock().unwrap() = None;
    }
    result
}

/// Windows refuses while a virus scanner still reads a new file, so try again for two seconds.
fn patiently(work: impl Fn() -> io::Result<()>) -> io::Result<()> {
    for _ in 0..19 {
        match work() {
            // access denied, or in use by another program
            Err(e) if cfg!(windows) && matches!(e.raw_os_error(), Some(5 | 32)) => {
                std::thread::sleep(Duration::from_millis(100));
            }
            result => return result,
        }
    }
    work()
}

fn remove_file(path: &Path) -> io::Result<()> {
    patiently(|| fs::remove_file(path))
}

// ---------- compressing ----------

#[derive(Clone, PartialEq, Eq)]
pub struct CompressOptions {
    pub block_size: usize,
    pub codecs: Try,
    /// Leave links in folders out instead of stopping.
    pub skip_links: bool,
    /// Replace an existing archive.
    pub overwrite: bool,
    /// Encrypt with this password.
    pub password: Option<String>,
}

/// Never shows the password.
impl fmt::Debug for CompressOptions {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("CompressOptions").finish_non_exhaustive()
    }
}

impl Default for CompressOptions {
    fn default() -> Self {
        CompressOptions {
            block_size: DEFAULT_BLOCK_SIZE,
            codecs: Try::Default,
            skip_links: false,
            overwrite: false,
            password: None,
        }
    }
}

#[derive(Debug)]
pub struct Compressed {
    pub original_size: u64,
    pub archive_size: u64,
    /// None if the input is a single file.
    pub entries: Option<Vec<Entry>>,
    /// Number of links left out.
    pub skipped: usize,
}

/// Compress files and folders into the archive `output`, then read it back from the disk and
/// restore it as a check. Success means that the input can really be restored.
pub fn compress(
    job: &Job,
    inputs: &[PathBuf],
    output: &Path,
    options: &CompressOptions,
    on_block: impl FnMut(BlockInfo),
) -> Result<Compressed> {
    job.start(Phase::Preparing, 0);
    check_compress(inputs, output, options.overwrite)?;
    let single = matches!(inputs, [input] if !input.is_dir());
    let result = match (single, &options.password) {
        (true, None) => compress_file(job, &inputs[0], output, options, on_block),
        _ => compress_folders(job, inputs, single, output, options, on_block),
    };
    job.result(result)
}

fn compress_file(
    job: &Job,
    input: &Path,
    output: &Path,
    options: &CompressOptions,
    on_block: impl FnMut(BlockInfo),
) -> Result<Compressed> {
    let (source, size) = open(input)?;
    job.start(Phase::Compressing, size);
    write_output(job, output, |file| {
        let header = engine::compress_stream(
            job.watch(source),
            BufWriter::new(&mut *file),
            options.block_size,
            options.codecs,
            on_block,
        )
        .map_err(name_files(input, output))?;
        Ok(Compressed {
            original_size: header.original_size,
            archive_size: check_archive(job, file, output)?,
            entries: None,
            skipped: 0,
        })
    })
}

/// Read a new archive back and restore it, without keeping the result. Returns its size.
fn check_archive(job: &Job, file: &mut File, path: &Path) -> Result<u64> {
    let size = file.metadata().map_err(at(path))?.len();
    job.start(Phase::Checking, size);
    file.rewind().map_err(at(path))?;
    match engine::decompress_stream(BufReader::new(job.watch(file)), size, io::sink()) {
        Ok(_) => Ok(size),
        Err(Error::Read(m)) => Err(Failure::File(format!("{}: {m}", path.display()))),
        Err(_) => Err(Failure::Check),
    }
}

/// Also for a single file that is to be encrypted.
fn compress_folders(
    job: &Job,
    inputs: &[PathBuf],
    single: bool,
    output: &Path,
    options: &CompressOptions,
    on_block: impl FnMut(BlockInfo),
) -> Result<Compressed> {
    // "compress *.txt --overwrite" without an archive name must not replace the last text file
    if !single && output.exists() {
        let replaceable = match content(output)? {
            Content::File | Content::Folder => true,
            // could be the encrypted file of another program
            Content::Encrypted => output.extension().is_some_and(|e| e == "bwv"),
            Content::Unknown => false,
        };
        if !replaceable {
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

    let folders = if single {
        Folders::single(&inputs[0])?
    } else {
        Folders::read(inputs, options.skip_links)?
    };
    let entries = folders.entries.clone();
    let open = folders.open();
    let open = |entry: &Entry| Ok(job.watch(open(entry)?));
    let (block_size, codecs) = (options.block_size, options.codecs);
    let failed = |e| match e {
        Error::Write(m) => Failure::File(format!("{}: {m}", output.display())),
        e => Failure::Core(e), // a reading error names its file
    };
    write_output(job, output, |file| {
        let writer = BufWriter::new(&mut *file);
        let entries = if let Some(password) = &options.password {
            let mut writer = Encryptor::new(writer, password, age::LOG_N).map_err(failed)?;
            job.start(Phase::Compressing, total_size(&entries));
            let entries = folder::compress_forward(
                entries,
                single,
                open,
                &mut writer,
                block_size,
                codecs,
                on_block,
            )
            .map_err(failed)?;
            writer.finish().map_err(at(output))?;
            entries
        } else {
            job.start(Phase::Compressing, total_size(&entries));
            folder::compress_stream(entries, open, writer, block_size, codecs, on_block)
                .map_err(failed)?
        };
        // read the archive back from the disk, as for a single file
        let size = file.metadata().map_err(at(output))?.len();
        let password = options.password.as_deref();
        let checked = open_folder(job, Phase::Checking, file, size, password);
        let checked = checked.and_then(|mut archive| {
            archive.restore(|_, _| Ok(()))?;
            Ok(archive.entries == entries && archive.single == single)
        });
        match checked {
            Ok(true) => Ok(Compressed {
                original_size: total_size(&entries),
                archive_size: size,
                entries: (!single).then_some(entries),
                skipped: folders.skipped,
            }),
            Err(Error::Read(m)) => Err(Failure::File(format!("{}: {m}", output.display()))),
            _ => Err(Failure::Check),
        }
    })
}

pub fn total_size(entries: &[Entry]) -> u64 {
    entries.iter().map(|e| e.size).sum()
}

// ---------- restoring ----------

trait ReadSeek: Read + Seek {}

impl<T: Read + Seek> ReadSeek for T {}

/// Open a version 3 archive, which is encrypted if there is a password.
fn open_folder<'a>(
    job: &'a Job,
    phase: Phase,
    file: impl Read + Seek + 'a,
    size: u64,
    password: Option<&str>,
) -> CoreResult<Archive<Box<dyn ReadSeek + 'a>>> {
    let file = job.watch(file);
    if let Some(password) = password {
        job.start(Phase::Preparing, 0);
        let file = Decryptor::new(file, size, password)?;
        job.start(phase, size);
        let size = file.size();
        return Archive::open(Box::new(file), size);
    }
    job.start(phase, size);
    Archive::open(Box::new(BufReader::new(file)), size)
}

/// Whether the password must be used. A password for an archive that is not encrypted is an error:
/// someone may have replaced the archive.
fn is_encrypted(content: Content, password: Option<&str>) -> Result<bool> {
    match (content, password) {
        (Content::Encrypted, None) => Err(Failure::PasswordNeeded),
        (Content::Encrypted, Some(_)) => Ok(true),
        (_, None) => Ok(false),
        (_, Some(_)) => Err(Failure::File(
            "a password was given, but the archive is not encrypted".into(),
        )),
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct DecompressOptions {
    /// Take out only the file with this name.
    pub only: Option<String>,
    /// Replace an existing file, but never a folder.
    pub overwrite: bool,
    pub password: Option<String>,
}

/// Never shows the password.
impl fmt::Debug for DecompressOptions {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.debug_struct("DecompressOptions").finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub struct Restored {
    pub size: u64,
    /// None if the output is a single file.
    pub entries: Option<Vec<Entry>>,
}

/// Restore an archive as `output`: a file, or a folder that must not exist yet.
pub fn decompress(
    job: &Job,
    input: &Path,
    output: &Path,
    options: &DecompressOptions,
) -> Result<Restored> {
    let result = start_decompress(job, input, output, options);
    job.result(result)
}

fn start_decompress(
    job: &Job,
    input: &Path,
    output: &Path,
    options: &DecompressOptions,
) -> Result<Restored> {
    job.start(Phase::Preparing, 0);
    let content = content(input)?;
    let password = options.password.as_deref();
    let encrypted = is_encrypted(content, password)?;
    let sources = [input.to_owned()];
    let (file, size) = open(input)?;
    if content == Content::File || content == Content::Unknown {
        if options.only.is_some() && content == Content::File {
            return Err(Failure::File(
                "--only needs an archive of a folder or several files; this one holds a single \
                 file, without a name"
                    .into(),
            ));
        }
        check_output(output, options.overwrite, &sources)?;
        job.start(Phase::Restoring, size);
        let header = write_output(job, output, |target| {
            let source = BufReader::new(job.watch(file));
            engine::decompress_stream(source, size, BufWriter::new(target))
                .map_err(name_files(input, output))
        })?;
        return Ok(Restored {
            size: header.original_size,
            entries: None,
        });
    }

    output_folder(output)?;
    if options.only.is_some() {
        check_output(output, options.overwrite, &sources)?;
    }
    let failed = |e| match e {
        Error::Read(m) => Failure::File(format!("{}: {m}", input.display())),
        e => Failure::Core(e), // a writing error names its file
    };
    let phase = Phase::Restoring;
    let password = password.filter(|_| encrypted);
    let mut archive = open_folder(job, phase, file, size, password).map_err(failed)?;
    if let Some(name) = &options.only {
        let entry = find(&archive.entries, name)?;
        return restore_one(job, &mut archive, entry, input, output);
    }
    if archive.single {
        check_output(output, options.overwrite, &sources)?;
        return restore_one(job, &mut archive, 0, input, output);
    }
    let output: PathBuf = output.components().collect(); // without a "/" at the end
    if output.symlink_metadata().is_ok() {
        return Err(Failure::File(format!(
            "the archive holds a folder, which needs a new name, but this exists: {}",
            output.display()
        )));
    }
    files::check_names(&archive.entries)?;
    write_folder(job, &output, |tmp| {
        files::restore(&mut archive, tmp, || job.is_stopped()).map_err(failed)
    })?;
    Ok(Restored {
        size: total_size(&archive.entries),
        entries: Some(archive.entries),
    })
}

/// The number of the file with this name.
fn find(entries: &[Entry], name: &str) -> Result<usize> {
    let found = |e: &Entry| e.name == name && e.kind != Kind::EmptyFolder;
    if let Some(i) = entries.iter().position(found) {
        return Ok(i);
    }
    let folder = format!("{name}/");
    let is_folder = |e: &Entry| e.name == name || e.name.starts_with(&folder);
    Err(Failure::File(if entries.iter().any(is_folder) {
        format!("--only takes out one file, but this is a folder: {name}")
    } else {
        format!("not in the archive (inspect shows the names): {name}")
    }))
}

fn restore_one(
    job: &Job,
    archive: &mut Archive<impl Read + Seek>,
    i: usize,
    input: &Path,
    output: &Path,
) -> Result<Restored> {
    let entry = archive.entries[i].clone();
    write_output(job, output, |file| {
        let mut writer = BufWriter::new(&mut *file);
        let write = |piece: &[u8]| {
            let result = writer.write_all(piece);
            result.map_err(|e| Error::Write(e.to_string()))
        };
        archive
            .restore_one(i, write)
            .map_err(name_files(input, output))?;
        writer.flush().map_err(at(output))?;
        drop(writer);
        files::set_date(file, &entry);
        if entry.kind == Kind::Executable {
            files::make_executable(file).map_err(at(output))?;
        }
        Ok(())
    })?;
    Ok(Restored {
        size: entry.size,
        entries: None,
    })
}

// ---------- looking inside ----------

/// What an archive holds, without decoding or checking the contents of its files.
#[derive(Debug, Clone)]
pub struct Listing {
    pub version: u8,
    pub block_size: usize,
    pub block_count: usize,
    pub original_size: u64,
    pub archive_size: u64,
    pub encrypted: bool,
    /// None if the archive holds a single file without its name.
    pub entries: Option<Vec<Entry>>,
    /// It will be restored as a file and not as a folder.
    pub single: bool,
}

pub fn list(job: &Job, path: &Path, password: Option<&str>) -> Result<Listing> {
    let result = start_list(job, path, password);
    job.result(result)
}

fn start_list(job: &Job, path: &Path, password: Option<&str>) -> Result<Listing> {
    let content = content(path)?;
    let encrypted = is_encrypted(content, password)?;
    let failed = name_files(path, path);
    let (file, archive_size) = open(path)?;
    if content == Content::File || content == Content::Unknown {
        let header = Reader::new(BufReader::new(file), archive_size)
            .map_err(failed)?
            .header;
        return Ok(Listing {
            version: header.version,
            block_size: header.block_size,
            block_count: header.block_count,
            original_size: header.original_size,
            archive_size,
            encrypted,
            entries: None,
            single: true,
        });
    }
    let archive =
        open_folder(job, Phase::Preparing, file, archive_size, password).map_err(failed)?;
    Ok(Listing {
        version: folder::VERSION,
        block_size: archive.block_size(),
        block_count: archive.block_count(),
        original_size: total_size(&archive.entries),
        archive_size,
        encrypted,
        single: archive.single,
        entries: Some(archive.entries),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
            let job = Job::new();
            let result = write_output(&job, &target, |file| {
                file.write_all(&archive).unwrap();
                check_archive(&job, file, &target)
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
        let result = write_output(&Job::new(), &target, |file| {
            file.write_all(b"x").map_err(at(&target))
        });
        assert!(matches!(result, Err(Failure::File(_))));
        let names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(names, ["target"]);
    }

    #[test]
    fn a_stopped_job_leaves_nothing_behind() {
        let dir = folder("stop");
        let (input, output) = (dir.join("in"), dir.join("out"));
        fs::create_dir(&input).unwrap();
        fs::write(input.join("a"), vec![7; 100_000]).unwrap();
        let inputs = [input.clone()];
        let options = CompressOptions {
            block_size: 1024,
            ..Default::default()
        };
        // stop during the first round, which is before the check
        let job = Job::new();
        let result = compress(&job, &inputs, &output, &options, |_| job.stop());
        assert!(matches!(result, Err(Failure::Stopped)));
        assert!(!output.exists());

        let done = compress(&Job::new(), &inputs, &output, &options, |_| ()).unwrap();
        assert_eq!(done.original_size, 100_000);
        let job = Job::new();
        job.stop();
        let result = decompress(&job, &output, &dir.join("back"), &Default::default());
        assert!(matches!(result, Err(Failure::Stopped)));
        let count = fs::read_dir(&dir).unwrap().count();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(count, 2);
    }
}
