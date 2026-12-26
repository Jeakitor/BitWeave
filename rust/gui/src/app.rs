//! What the program is doing, without any drawing.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use bitweave::Error;
use bitweave::engine::Try;
use bitweave::files;
use bitweave::tasks::{
    self, CompressOptions, Compressed, Content, DecompressOptions, Failure, Job, Listing, Restored,
    SHORT_PASSWORD,
};
use eframe::egui::{Context, TextEdit, ViewportCommand};
use rfd::FileDialog;

use crate::dialog::{self, Answer, Ask};
use crate::names;
use crate::table::Table;
use crate::theme::Art;
use crate::view;
use crate::words;

/// How often to look whether a thread has finished.
const TICK: Duration = Duration::from_millis(50);

#[derive(Default)]
pub struct App {
    pub view: View,
    pub question: Option<Question>,
    pub busy: Option<Busy>,
    /// The next dialog to open, which needs the window.
    pub wanted: Option<Ask>,
    dialog: Option<JoinHandle<Option<Answer>>>,
    /// Close the window when the task has ended.
    closing: bool,
    pub art: Option<Art>,
}

#[derive(Default)]
pub enum View {
    #[default]
    Start,
    Compress(Compress),
    Archive(Box<Archive>),
    Done(Done),
}

/// Shown on top of a view.
pub enum Question {
    Message(String),
    Password(Password),
    /// The new archive exists already.
    Replace(PathBuf),
    Extract(Extract),
    /// Close the window although a task is running.
    Close,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Input {
    pub path: PathBuf,
    pub folder: bool,
    pub size: u64,
}

#[derive(Default)]
pub struct Compress {
    pub inputs: Vec<Input>,
    /// Only if the user chose one.
    pub output: Option<PathBuf>,
    pub encrypt: bool,
    pub password: String,
    pub repeated: String,
    pub show: bool,
    pub all_codecs: bool,
    pub skip_links: bool,
}

pub struct Archive {
    pub path: PathBuf,
    pub list: Listing,
    pub count: String,
    /// None if the archive does not store the name of its file.
    pub table: Option<Table>,
    pub filter: String,
    password: Option<String>,
}

pub struct Password {
    pub path: PathBuf,
    pub text: String,
    pub show: bool,
    pub wrong: bool,
}

pub struct Extract {
    pub folder: PathBuf,
    pub name: String,
    /// There is already something with this name.
    pub taken: Option<String>,
}

pub struct Done {
    pub title: &'static str,
    pub path: PathBuf,
    pub lines: Vec<String>,
    pub folder: PathBuf,
    /// The archive that the files came from.
    pub archive: Option<Box<Archive>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    Looking,
    Opening,
    Compressing,
    Extracting,
}

pub struct Busy {
    pub what: What,
    pub path: PathBuf,
    pub password: bool,
    pub job: Arc<Job>,
    pub started: Instant,
    thread: JoinHandle<Result<Outcome, Failure>>,
}

impl Busy {
    /// Then it has to end properly, so that no unfinished file is left.
    pub fn writes(&self) -> bool {
        matches!(self.what, What::Compressing | What::Extracting)
    }
}

enum Outcome {
    /// An archive to open, or files to add.
    Archive(PathBuf),
    Inputs(Vec<Input>),
    Locked(Password),
    Opened(Box<Archive>),
    Exists(PathBuf),
    Taken(Extract),
    Compressed(PathBuf, Compressed, bool),
    Restored(PathBuf, Restored),
}

/// What a click asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Ask(Ask),
    Remove(usize),
    Compress {
        replace: bool,
    },
    Unlock,
    Extract,
    Stop,
    /// Close the question.
    Dismiss,
    StopAndClose,
    ShowFolder(PathBuf),
    /// Back to the archive, if there was one, or to the start.
    Back,
}

impl Compress {
    pub fn output(&self) -> Option<PathBuf> {
        let paths: Vec<PathBuf> = match &self.inputs[..] {
            // two are enough to find the name, and there can be thousands
            [a, b, ..] => vec![a.path.clone(), b.path.clone()],
            inputs => inputs.iter().map(|input| input.path.clone()).collect(),
        };
        self.output
            .clone()
            .or_else(|| names::default_output(&paths))
    }

    /// Why the task cannot start yet.
    pub fn problem(&self) -> Option<&'static str> {
        if self.inputs.is_empty() {
            Some("Add files or a folder first.")
        } else if self.encrypt && self.password.is_empty() {
            Some("Enter a password.")
        } else if self.encrypt && self.password != self.repeated {
            Some("The two passwords are different.")
        } else {
            None
        }
    }

    pub fn is_short(&self) -> bool {
        !self.password.is_empty() && self.password.chars().count() < SHORT_PASSWORD
    }

    fn add(&mut self, inputs: Vec<Input>) {
        let mut known: HashSet<PathBuf> = self.inputs.iter().map(|i| i.path.clone()).collect();
        let new = inputs.into_iter().filter(|i| known.insert(i.path.clone()));
        self.inputs.extend(new);
    }
}

impl Archive {
    /// Whether it holds one file and not a folder.
    pub fn is_single(&self) -> bool {
        self.list.single
    }

    /// Take out everything.
    pub fn ask_all(&self) -> Ask {
        let archive = self.path.clone();
        if !self.is_single() {
            return Ask::Parent { archive };
        }
        let stored = self.table.as_ref().filter(|table| table.total() == 1);
        let name = match stored {
            Some(table) => names::clean(names::last(table.first_name())),
            None => names::stem(&archive),
        };
        Ask::Save {
            archive,
            only: None,
            name,
        }
    }

    /// Take out the selected file.
    pub fn ask_selected(&self) -> Option<Ask> {
        let entry = self.table.as_ref()?.selected_file()?;
        Some(Ask::Save {
            archive: self.path.clone(),
            only: Some(entry.name.clone()),
            name: names::clean(names::last(&entry.name)),
        })
    }
}

impl Extract {
    /// The name can only be used if it needs no cleaning.
    pub fn problem(&self) -> Option<&'static str> {
        if self.name.is_empty() {
            Some("Enter a name for the new folder.")
        } else if names::clean(&self.name) != self.name {
            Some("This name cannot be used for a folder.")
        } else if self.taken.as_ref() == Some(&self.name) {
            Some("There is already something with this name.")
        } else {
            None
        }
    }
}

impl App {
    /// Whether the window has to wait for the user or a thread.
    pub fn is_blocked(&self) -> bool {
        self.busy.is_some()
            || self.dialog.is_some()
            || self.wanted.is_some()
            || self.question.is_some()
    }

    // ---------- the clock ----------

    pub fn update(&mut self, ctx: &Context) {
        if let Some(thread) = self.dialog.take_if(|thread| thread.is_finished()) {
            match thread.join() {
                Ok(Some(answer)) => self.answer(answer),
                Ok(None) => {}
                Err(_) => self.fail("The file dialog could not be shown."),
            }
        }
        if let Some(busy) = self.busy.take_if(|busy| busy.thread.is_finished()) {
            self.finished(ctx, busy);
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.may_close() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            // it can be asked from the task bar
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
        if self.busy.is_some() || self.dialog.is_some() {
            ctx.request_repaint_after(TICK);
        }
    }

    fn may_close(&mut self) -> bool {
        let writes = self.busy.as_ref().is_some_and(Busy::writes);
        if writes && !self.closing {
            self.question = Some(Question::Close);
        }
        !writes
    }

    /// For the end of the program, however it comes: let a running task clean up.
    pub fn finish(&mut self) {
        if let Some(busy) = self.busy.take().filter(Busy::writes) {
            busy.job.stop();
            let _ = busy.thread.join();
        }
    }

    // ---------- tasks ----------

    fn run(
        &mut self,
        what: What,
        path: &Path,
        password: bool,
        work: impl FnOnce(&Job) -> Result<Outcome, Failure> + Send + 'static,
    ) {
        self.question = None;
        let job = Arc::new(Job::new());
        let thread = thread::Builder::new().spawn({
            let job = job.clone();
            move || work(&job)
        });
        match thread {
            Ok(thread) => {
                self.busy = Some(Busy {
                    what,
                    path: path.to_owned(),
                    password,
                    job,
                    started: Instant::now(),
                    thread,
                })
            }
            Err(e) => self.fail(&format!("The task could not be started: {e}")),
        }
    }

    fn finished(&mut self, ctx: &Context, busy: Busy) {
        if matches!(self.question, Some(Question::Close)) {
            self.question = None;
        }
        let closing = std::mem::take(&mut self.closing);
        let result = busy.thread.join();
        let left = busy.job.left_behind();
        if let Some(left) = &left {
            let left = left.display();
            let reason = match &result {
                Ok(Err(Failure::Stopped)) => "Stopped".into(),
                Ok(Err(failure)) => words::failure(failure),
                _ => "Something went wrong in BitWeave".into(),
            };
            return self.fail(&format!(
                "{}. An unfinished file or folder could not be removed. It can hold parts of your \
                 files, so please delete it yourself: {}",
                reason.trim_end_matches('.'),
                files::printable(&left.to_string())
            ));
        }
        if closing {
            return ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        match result {
            Ok(Ok(outcome)) => self.show(ctx, outcome),
            Ok(Err(Failure::Stopped)) => {}
            Ok(Err(failure)) => self.fail(&words::failure(&failure)),
            Err(_) => self.fail(
                "Something went wrong in BitWeave, and the task did not finish. Please report \
                 this. Your original files are unchanged.",
            ),
        }
    }

    fn show(&mut self, ctx: &Context, outcome: Outcome) {
        match outcome {
            Outcome::Archive(path) => self.open(path, None),
            Outcome::Inputs(inputs) => {
                if !matches!(self.view, View::Compress(_)) {
                    self.view = View::Compress(Compress::default());
                }
                if let View::Compress(compress) = &mut self.view {
                    compress.add(inputs);
                }
            }
            Outcome::Locked(password) => self.question = Some(Question::Password(password)),
            Outcome::Opened(archive) => self.set_view(ctx, View::Archive(archive)),
            Outcome::Exists(path) => self.question = Some(Question::Replace(path)),
            Outcome::Taken(extract) => self.question = Some(Question::Extract(extract)),
            Outcome::Compressed(path, done, encrypted) => {
                let done = compressed(path, &done, encrypted);
                self.set_view(ctx, View::Done(done));
            }
            Outcome::Restored(path, done) => {
                let archive = match std::mem::take(&mut self.view) {
                    View::Archive(archive) => Some(archive),
                    _ => None,
                };
                self.set_view(ctx, View::Done(restored(path, &done, archive)));
            }
        }
    }

    fn set_view(&mut self, ctx: &Context, view: View) {
        self.view = view;
        forget_passwords(ctx);
    }

    fn fail(&mut self, text: &str) {
        self.question = Some(Question::Message(text.into()));
    }

    /// Files that were dropped on the window, or given to the program: open an archive, or add
    /// them to the files to compress.
    pub fn offer(&mut self, paths: Vec<PathBuf>) {
        let adding = matches!(&self.view, View::Compress(compress) if !compress.inputs.is_empty());
        self.look(paths, !adding);
    }

    fn look(&mut self, paths: Vec<PathBuf>, open: bool) {
        let Some(first) = paths.first().cloned() else {
            return;
        };
        self.run(What::Looking, &first, false, move |job| {
            if let [path] = &paths[..]
                && open
                && path.is_file()
                && (is_named_archive(path) || tasks::content(path)? != Content::Unknown)
            {
                return Ok(Outcome::Archive(path.clone()));
            }
            let mut inputs = Vec::new();
            for path in paths {
                if job.is_stopped() {
                    return Err(Failure::Stopped);
                }
                let path = std::path::absolute(&path).unwrap_or(path);
                let info = path.metadata().map_err(tasks::at(&path))?;
                inputs.push(Input {
                    folder: info.is_dir(),
                    size: info.len(),
                    path,
                });
            }
            Ok(Outcome::Inputs(inputs))
        });
    }

    pub fn open(&mut self, path: PathBuf, password: Option<String>) {
        let has_password = password.is_some();
        self.run(What::Opening, &path.clone(), has_password, move |job| {
            let path = std::path::absolute(&path).unwrap_or(path);
            let wrong = match tasks::list(job, &path, password.as_deref()) {
                Ok(list) => return Ok(Outcome::Opened(Box::new(opened(path, list, password)))),
                Err(Failure::PasswordNeeded) => false,
                Err(Failure::Core(Error::Password)) => true,
                Err(failure) => return Err(failure),
            };
            Ok(Outcome::Locked(Password {
                path,
                text: String::new(),
                show: false,
                wrong,
            }))
        });
    }

    fn compress(&mut self, replace: bool) {
        let View::Compress(compress) = &self.view else {
            return;
        };
        let (None, Some(output)) = (compress.problem(), compress.output()) else {
            return;
        };
        let inputs: Vec<PathBuf> = compress.inputs.iter().map(|i| i.path.clone()).collect();
        let options = CompressOptions {
            codecs: if compress.all_codecs {
                Try::All
            } else {
                Try::Default
            },
            skip_links: compress.skip_links,
            overwrite: replace,
            password: compress.encrypt.then(|| compress.password.clone()),
            ..Default::default()
        };
        let encrypted = compress.encrypt;
        self.run(What::Compressing, &output.clone(), encrypted, move |job| {
            if !replace && output.is_file() {
                return Ok(Outcome::Exists(output));
            }
            let done = tasks::compress(job, &inputs, &output, &options, |_| ())?;
            Ok(Outcome::Compressed(output, done, encrypted))
        });
    }

    fn extract(&mut self, output: PathBuf, only: Option<String>, replace: bool) {
        let View::Archive(archive) = &self.view else {
            return;
        };
        let input = archive.path.clone();
        let folder = !archive.is_single() && only.is_none();
        let options = DecompressOptions {
            only,
            overwrite: replace,
            password: archive.password.clone(),
        };
        let has_password = options.password.is_some();
        self.run(
            What::Extracting,
            &output.clone(),
            has_password,
            move |job| {
                if folder
                    && output.symlink_metadata().is_ok()
                    && let (Some(parent), Some(name)) = (output.parent(), output.file_name())
                {
                    let name = name.to_string_lossy().into_owned();
                    return Ok(Outcome::Taken(Extract {
                        folder: parent.to_owned(),
                        taken: Some(name.clone()),
                        name,
                    }));
                }
                let done = tasks::decompress(job, &input, &output, &options)?;
                Ok(Outcome::Restored(output, done))
            },
        );
    }

    // ---------- the user ----------

    pub fn act(&mut self, ctx: &Context, action: Action) {
        match action {
            Action::Ask(ask) => {
                self.question = None;
                self.wanted = Some(ask);
            }
            Action::Remove(i) => {
                if let View::Compress(compress) = &mut self.view {
                    compress.inputs.remove(i);
                }
            }
            Action::Compress { replace } => self.compress(replace),
            Action::Unlock => {
                if let Some(Question::Password(password)) = self.question.take() {
                    forget_passwords(ctx);
                    self.open(password.path, Some(password.text));
                }
            }
            Action::Extract => {
                if let Some(Question::Extract(extract)) = self.question.take() {
                    self.extract(extract.folder.join(&extract.name), None, false);
                }
            }
            Action::Stop => {
                if let Some(busy) = &self.busy {
                    busy.job.stop();
                    if !busy.writes() {
                        self.busy = None; // nothing to clean up, so do not wait for it
                    }
                }
            }
            Action::Dismiss => {
                self.question = None;
                if self.busy.is_none() && !matches!(self.view, View::Compress(_)) {
                    forget_passwords(ctx);
                }
            }
            Action::StopAndClose => {
                self.question = None;
                self.closing = true;
                if let Some(busy) = &self.busy {
                    busy.job.stop();
                }
            }
            Action::ShowFolder(folder) => {
                if let Err(e) = dialog::show_folder(&folder) {
                    self.fail(&format!("The folder could not be shown: {e}"));
                }
            }
            Action::Back => {
                let archive = match &mut self.view {
                    View::Done(done) => done.archive.take(),
                    _ => None,
                };
                self.set_view(ctx, archive.map_or(View::Start, View::Archive));
            }
        }
    }

    /// Opens the dialog that is wanted, in front of `window`.
    pub fn open_dialog(&mut self, window: &eframe::Frame) {
        let Some(ask) = self.wanted.take() else {
            return;
        };
        let dialog = FileDialog::new().set_parent(window);
        match thread::Builder::new().spawn(|| dialog::ask(ask, dialog)) {
            Ok(thread) => self.dialog = Some(thread),
            Err(e) => self.fail(&format!("The file dialog could not be shown: {e}")),
        }
    }

    pub fn answer(&mut self, answer: Answer) {
        match answer {
            Answer::Add(paths) => self.look(paths, false),
            Answer::Open(path) => self.open(path, None),
            Answer::Output(mut path) => {
                if !is_named_archive(&path) {
                    path.as_mut_os_string().push(".bwv");
                }
                if let View::Compress(compress) = &mut self.view {
                    compress.output = Some(path);
                }
            }
            Answer::Parent { folder, name } => {
                self.question = Some(Question::Extract(Extract {
                    folder,
                    name,
                    taken: None,
                }));
            }
            Answer::Save {
                path,
                only,
                replace,
            } => self.extract(path, only, replace),
        }
    }
}

fn is_named_archive(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("bwv"))
}

/// The text fields keep earlier versions of their text, to undo changes.
fn forget_passwords(ctx: &Context) {
    for id in view::password_ids() {
        TextEdit::store_state(ctx, id, Default::default());
    }
}

fn opened(path: PathBuf, mut list: Listing, password: Option<String>) -> Archive {
    let entries = list.entries.take();
    Archive {
        path,
        count: entries
            .as_ref()
            .map_or("1 file".into(), |entries| words::count(entries)),
        table: entries.map(Table::new),
        list,
        filter: String::new(),
        password,
    }
}

fn compressed(path: PathBuf, done: &Compressed, encrypted: bool) -> Done {
    let mut lines = vec![words::sizes(done.original_size, done.archive_size)];
    if let Some(entries) = &done.entries {
        lines.push(words::count(entries));
    }
    if done.skipped > 0 {
        lines.push(format!("{} left out", words::plural(done.skipped, "link")));
    }
    if encrypted {
        lines.push("Encrypted with your password".into());
    }
    lines.push("Restore checked: the new archive was read back and gives the same files".into());
    Done {
        title: "Archive ready",
        folder: path.parent().unwrap_or(&path).to_owned(),
        path,
        lines,
        archive: None,
    }
}

fn restored(path: PathBuf, done: &Restored, archive: Option<Box<Archive>>) -> Done {
    let count = match &done.entries {
        Some(entries) => words::count(entries),
        None => "1 file".into(),
    };
    Done {
        title: "Files extracted",
        folder: match done.entries {
            Some(_) => path.clone(),
            None => path.parent().unwrap_or(&path).to_owned(),
        },
        path,
        lines: vec![
            format!("{count}, {}", words::size(done.size)),
            "Checked: everything is the same as when it was compressed".into(),
        ],
        archive,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crash_is_shown() {
        let (ctx, mut app) = (Context::default(), App::default());
        app.run(What::Compressing, Path::new("x"), false, |_| {
            panic!("as a test")
        });
        while app.busy.is_some() {
            app.update(&ctx);
        }
        let Some(Question::Message(text)) = &app.question else {
            panic!("nothing is shown");
        };
        assert!(text.starts_with("Something went wrong in BitWeave"));
    }

    #[test]
    fn an_output_gets_the_extension() {
        for (chosen, expected) in [("x", "x.bwv"), ("x.zip", "x.zip.bwv"), ("x.BWV", "x.BWV")] {
            let mut app = App {
                view: View::Compress(Compress::default()),
                ..Default::default()
            };
            app.answer(Answer::Output(chosen.into()));
            let View::Compress(compress) = &app.view else {
                unreachable!();
            };
            assert_eq!(compress.output(), Some(expected.into()));
        }
    }
}
