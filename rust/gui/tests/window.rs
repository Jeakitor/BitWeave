//! Uses the window like a person: finds buttons and fields by their names, and clicks and types.
//! Only the file dialogs of the system are left out, as they cannot be controlled from here.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bitweave::tasks::{self, CompressOptions, DecompressOptions, Failure, Job};
use bitweave_gui::app::{App, Busy, Question, View};
use bitweave_gui::dialog::{Answer, Ask};
use bitweave_gui::{theme, view, words};
use eframe::egui::{DroppedFile, Key, Modifiers, ViewportCommand, ViewportEvent, ViewportId};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

type Window = Harness<'static, App>;

fn window(app: App) -> Window {
    Harness::builder()
        .with_size([640.0, 480.0])
        .with_context_setup(theme::apply)
        .build_ui_state(
            |ui, app: &mut App| {
                app.update(ui.ctx());
                view::draw(app, ui);
            },
            app,
        )
}

fn wait(window: &mut Window, until: impl Fn(&App) -> bool) {
    let start = Instant::now();
    while !until(window.state()) {
        assert!(start.elapsed() < Duration::from_secs(100), "it hangs");
        std::thread::sleep(Duration::from_millis(5));
        window.step();
    }
    window.run_steps(3);
}

fn wait_idle(window: &mut Window) {
    wait(window, |app| app.busy.is_none());
}

fn click(window: &mut Window, name: &str) {
    window.get_by_label(name).click();
    window.run_steps(3);
}

/// The field itself comes after a text with the same words.
fn type_into(window: &mut Window, name: &str, text: &str) {
    window.get_all_by_label(name).last().unwrap().focus();
    window.step();
    let field = window.get_all_by_label(name).last().unwrap();
    field.type_text(text);
    window.run_steps(2);
}

fn message(window: &Window) -> &str {
    match &window.state().question {
        Some(Question::Message(text)) => text,
        _ => "",
    }
}

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let folder =
            std::env::temp_dir().join(format!("bitweave-gui-{name}-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        Temp(folder)
    }

    fn file(&self, name: &str, content: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    fn names(&self) -> Vec<String> {
        let files = fs::read_dir(&self.0).unwrap();
        let mut names: Vec<_> = files
            .map(|file| file.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn archive(inputs: &[PathBuf], output: &Path, password: Option<&str>) {
    let options = CompressOptions {
        password: password.map(str::to_owned),
        ..Default::default()
    };
    tasks::compress(&Job::new(), inputs, output, &options, |_| ()).unwrap();
}

#[test]
fn compress_replace_and_extract() {
    let temp = Temp::new("flow");
    let (a, b) = (
        temp.file("a.txt", b"first"),
        temp.file("dir/b.txt", b"second"),
    );
    let mut app = App::default();
    app.offer(vec![a.clone(), temp.0.join("dir")]);
    let mut window = window(app);
    wait_idle(&mut window);
    let output = temp
        .0
        .join(temp.0.file_name().unwrap())
        .with_added_extension("bwv");
    let View::Compress(compress) = &window.state().view else {
        panic!("the files are not added");
    };
    assert_eq!(compress.output().unwrap(), output);
    click(&mut window, "Compress");
    wait_idle(&mut window);
    window.get_by_label("Archive ready");
    window.get_by_label_contains("Restore checked");
    assert!(output.is_file());
    click(&mut window, "Done");
    window.get_by_label("Drop files or folders here");

    // the same again: it must ask, and Enter must be the safe answer
    let mut before = fs::metadata(&output).unwrap().modified().unwrap();
    for replace in [false, true] {
        window
            .state_mut()
            .offer(vec![a.clone(), temp.0.join("dir")]);
        wait_idle(&mut window);
        click(&mut window, "Compress");
        wait_idle(&mut window);
        window.get_by_label("Replace this file?");
        if replace {
            click(&mut window, "Replace");
        } else {
            window.key_press(Key::Enter);
            window.run_steps(3);
        }
        wait_idle(&mut window);
        let now = fs::metadata(&output).unwrap().modified().unwrap();
        assert_eq!(now != before, replace);
        before = now;
        click(&mut window, if replace { "Done" } else { "Back" });
    }

    // open it, and take out one file
    window.state_mut().offer(vec![output.clone()]);
    wait(&mut window, |app| matches!(app.view, View::Archive(_)));
    window.get_by_label_contains("2 files");
    click(&mut window, "dir/b.txt");
    click(&mut window, "Extract selected file");
    let ask = window.state_mut().wanted.take();
    let Some(Ask::Save { only, name, .. }) = ask else {
        panic!("no dialog: {ask:?}");
    };
    assert_eq!((only.as_deref(), &*name), (Some("dir/b.txt"), "b.txt"));
    let path = temp.0.join(name);
    let replace = false;
    window.state_mut().answer(Answer::Save {
        path: path.clone(),
        only,
        replace,
    });
    wait_idle(&mut window);
    assert_eq!(fs::read(path).unwrap(), fs::read(b).unwrap());
    click(&mut window, "Done");

    // take out everything, first with a name that is taken
    click(&mut window, "Extract all");
    assert!(matches!(
        window.state_mut().wanted.take(),
        Some(Ask::Parent { .. })
    ));
    let folder = temp.0.clone();
    let name = "dir".into();
    window.state_mut().answer(Answer::Parent { folder, name });
    window.run_steps(3);
    window.key_press(Key::Enter);
    window.run_steps(3);
    wait_idle(&mut window);
    window.get_by_label("There is already something with this name.");
    type_into(&mut window, "Name of the new folder", " 2");
    window.key_press(Key::Enter);
    window.run_steps(3);
    wait_idle(&mut window);
    window.get_by_label("Files extracted");
    let done = |name: &str| fs::read(temp.0.join("dir 2").join(name)).unwrap();
    assert_eq!(
        (done("a.txt"), done("dir/b.txt")),
        (b"first".into(), b"second".into())
    );
}

#[test]
fn passwords() {
    let temp = Temp::new("password");
    let file = temp.file("letter.txt", b"dear");
    let mut app = App::default();
    app.offer(vec![file.clone()]);
    let mut window = window(app);
    wait_idle(&mut window);
    click(&mut window, "Encrypt with a password");
    window.get_by_label("Enter a password.");
    type_into(&mut window, "Password", "horse");
    window.get_by_label("Passwords below 12 characters are easier to guess.");
    window.get_by_label("The two passwords are different.");
    type_into(&mut window, "Repeat the password", "horse");
    assert!(
        window
            .query_by_label("The two passwords are different.")
            .is_none()
    );
    click(&mut window, "Compress");
    wait_idle(&mut window);
    window.get_by_label_contains("Encrypted");
    click(&mut window, "Done");

    let output = temp.0.join("letter.txt.bwv");
    assert_eq!(tasks::content(&output).unwrap(), tasks::Content::Encrypted);
    window.state_mut().offer(vec![output]);
    let asked = |app: &App| matches!(app.question, Some(Question::Password(_)));
    wait(&mut window, asked);
    // the field has the focus, so that one can type at once
    assert!(window.get_by_label("Password").is_focused());
    type_into(&mut window, "Password", "wrong");
    window.key_press(Key::Enter);
    window.run_steps(3);
    wait_idle(&mut window);
    window.get_by_label_contains("Wrong password");
    type_into(&mut window, "Password", "horse");
    click(&mut window, "Open");
    wait_idle(&mut window);
    window.get_by_label_contains("encrypted");

    // it stays a single file with its own name
    click(&mut window, "Extract");
    let ask = window.state_mut().wanted.take();
    assert!(matches!(ask, Some(Ask::Save { only: None, name, .. }) if name == "letter.txt"));
    let path = temp.0.join("copy.txt");
    let (only, replace) = (None, false);
    window.state_mut().answer(Answer::Save {
        path: path.clone(),
        only,
        replace,
    });
    wait_idle(&mut window);
    assert_eq!(fs::read(path).unwrap(), b"dear");

    // Escape gives up
    click(&mut window, "Done");
    click(&mut window, "Back");
    let output = temp.0.join("letter.txt.bwv");
    window.state_mut().open(output, None);
    wait(&mut window, asked);
    window.key_press(Key::Escape);
    window.run_steps(3);
    assert!(window.state().question.is_none());
    window.get_by_label("Drop files or folders here");
}

/// Noise, which takes some seconds.
fn slow_task(temp: &Temp) -> Window {
    let mut x = 1_u32;
    let noise = (0..60_000_000).map(|_| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        b"abcdefghijklmnop"[x as usize % 16]
    });
    let big = temp.file("big", &noise.collect::<Vec<u8>>());
    let mut app = App::default();
    app.offer(vec![big]);
    let mut window = window(app);
    wait_idle(&mut window);
    click(&mut window, "Compress");
    let started = |busy: &Busy| busy.job.progress().1 > 0;
    wait(&mut window, |app| {
        // the view of the task only comes after a moment
        app.busy
            .as_ref()
            .is_some_and(|b| started(b) && b.started.elapsed().as_millis() > 300)
    });
    assert_eq!(temp.names().len(), 2, "{:?}", temp.names()); // the unfinished archive
    window
}

#[test]
fn cancel_leaves_nothing() {
    let temp = Temp::new("cancel");
    let mut window = slow_task(&temp);
    click(&mut window, "Cancel");
    wait_idle(&mut window);
    assert_eq!(temp.names(), ["big"]);
    assert!(window.state().question.is_none());
    window.get_by_label("Compress"); // back at the list, to try again
}

fn commands(window: &Window) -> Vec<ViewportCommand> {
    window.output().viewport_output[&ViewportId::ROOT]
        .commands
        .clone()
}

fn close(window: &mut Window) {
    let viewports = &mut window.input_mut().viewports;
    viewports.entry(ViewportId::ROOT).or_default().events = vec![ViewportEvent::Close];
    window.step();
}

#[test]
fn closing_waits_for_the_cleanup() {
    let temp = Temp::new("close");
    let mut window = slow_task(&temp);
    close(&mut window);
    assert!(commands(&window).contains(&ViewportCommand::CancelClose));
    window.run_steps(2);
    window.get_by_label("Stop and close?");
    click(&mut window, "Keep working");
    assert!(window.state().busy.is_some());
    close(&mut window);
    window.run_steps(2);
    window.get_by_label("Stop and close").click();
    let start = Instant::now();
    while !commands(&window).contains(&ViewportCommand::Close) {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "it does not close"
        );
        std::thread::sleep(Duration::from_millis(5));
        window.step();
    }
    assert_eq!(temp.names(), ["big"]);

    // with nothing to lose, it closes at once
    close(&mut window);
    assert!(!commands(&window).contains(&ViewportCommand::CancelClose));
}

/// Such a file can hold secret data, so it must not stay without a word.
#[cfg(windows)]
#[test]
fn an_unfinished_file_that_stays_is_named() {
    use std::os::windows::fs::OpenOptionsExt;
    let temp = Temp::new("left");
    let mut window = slow_task(&temp);
    let names = temp.names();
    let unfinished = names.iter().find(|name| *name != "big").unwrap();
    // open in another program, which only lets others read and write
    let mut options = fs::File::options();
    let lock = options.read(true).share_mode(1 | 2);
    let lock = lock.open(temp.0.join(unfinished)).unwrap();
    close(&mut window);
    window.run_steps(2);
    click(&mut window, "Stop and close");
    wait_idle(&mut window);
    assert!(message(&window).starts_with("Stopped. "));
    assert!(message(&window).ends_with(&**unfinished));
    assert!(!commands(&window).contains(&ViewportCommand::Close));
    drop(lock);
}

#[test]
fn the_end_of_the_program_cleans_up() {
    let temp = Temp::new("end");
    let mut window = slow_task(&temp);
    window.state_mut().finish();
    assert_eq!(temp.names(), ["big"]);
}

#[test]
fn keyboard_in_the_list() {
    let temp = Temp::new("keys");
    let files: Vec<PathBuf> = (0..50)
        .map(|i| temp.file(&format!("{i:02}"), &vec![b'x'; i]))
        .collect();
    let path = temp.0.join("all.bwv");
    archive(&files, &path, None);
    let mut app = App::default();
    app.open(path, None);
    let mut window = window(app);
    wait_idle(&mut window);
    let selected = |window: &Window| match &window.state().view {
        View::Archive(archive) => {
            let table = archive.table.as_ref().unwrap();
            table.selected_file().map(|entry| entry.name.clone())
        }
        _ => None,
    };
    let list = "Files, use the arrow keys to select one";
    let mut tabs = 0;
    while !window.get_by_label(list).is_focused() {
        window.key_press(Key::Tab);
        window.run_steps(2);
        tabs += 1;
        assert!(tabs < 20, "Tab does not reach the list");
    }
    // a click also brings the keys to the list
    click(&mut window, "Filter by name");
    click(&mut window, "03");
    window.key_press(Key::ArrowDown);
    window.run_steps(3);
    assert_eq!(selected(&window).as_deref(), Some("04"));
    window.key_press(Key::Home);
    window.run_steps(3);
    for (key, name) in [
        (Key::ArrowDown, "01"),
        (Key::End, "49"),
        (Key::ArrowUp, "48"),
    ] {
        window.key_press(key);
        window.run_steps(3);
        assert_eq!(selected(&window).as_deref(), Some(name));
    }
    // it scrolls along, and only what is visible is drawn
    window.get_by_label("48");
    assert!(window.query_by_label("00").is_none());
    click(&mut window, "Sort by Size");
    click(&mut window, "Sort by Size, sorted up");
    window.get_by_label("Sort by Size, sorted down");
    type_into(&mut window, "Filter by name", "07");
    window.get_by_label("1 of 50 shown");
    assert_eq!(selected(&window), None);
}

#[test]
fn failures_are_shown_without_options_of_the_command() {
    let temp = Temp::new("failures");
    let file = temp.file("a", b"text");
    let (one, folder) = (temp.0.join("one.bwv"), temp.0.join("folder.bwv"));
    archive(std::slice::from_ref(&file), &one, None);
    archive(&[file.clone(), one.clone()], &folder, None);
    let locked = temp.0.join("locked.bwv");
    archive(std::slice::from_ref(&file), &locked, Some("p"));

    let job = Job::new();
    let out = temp.0.join("out");
    let extract = |input: &Path, output: &Path, only: Option<&str>, password: Option<&str>| {
        let options = DecompressOptions {
            only: only.map(str::to_owned),
            password: password.map(str::to_owned),
            overwrite: false,
        };
        tasks::decompress(&job, input, output, &options).unwrap_err()
    };
    let options = CompressOptions::default();
    let compress = |inputs: &[PathBuf], output: &Path| {
        tasks::compress(&job, inputs, output, &options, |_| ()).unwrap_err()
    };
    let nested = temp.file("nested/x/y", b"");
    let deep = temp.0.join("deep.bwv");
    archive(&[temp.0.join("nested"), file.clone()], &deep, None);
    let mut failures = vec![
        extract(&one, &file, None, None),
        extract(&one, &out, Some("a"), None),
        extract(&deep, &out, Some("nested"), None),
        extract(&deep, &out, Some("none"), None),
        extract(&one, &out, None, Some("p")),
        extract(&locked, &out, None, None),
        extract(&locked, &out, None, Some("q")),
        extract(&file, &out, None, None),
        extract(&deep, &temp.0.join("nested"), None, None),
        compress(&[file.clone(), nested.clone()], &file),
        compress(std::slice::from_ref(&file), &file),
        compress(std::slice::from_ref(&file), &one),
        compress(&[file.clone(), nested.clone()], &nested),
        compress(&[temp.0.join("nested")], &temp.0.join("nested/z.bwv")),
        compress(&[out.clone()], &temp.0.join("z.bwv")),
        compress(&[file], &temp.0.join("none/z.bwv")),
        Failure::Check,
    ];
    let link = "found a link (use --skip-links to leave links out): C:\\x";
    failures.push(Failure::Core(bitweave::Error::Read(link.into())));
    for failure in failures {
        let text = words::failure(&failure);
        println!("{text}");
        assert!(!text.contains("--") && !text.contains("inspect"), "{text}");
    }
}

#[derive(Debug)]
struct Dropped(PathBuf);

impl DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        Err("not needed".into())
    }
}

#[test]
fn dropped_files() {
    let temp = Temp::new("drop");
    let file = temp.file("a", b"text");
    let path = temp.0.join("a.bwv");
    archive(std::slice::from_ref(&file), &path, None);
    let mut window = window(App::default());
    let drop = |window: &mut Window, path: &Path| {
        window.input_mut().dropped_files = vec![Arc::new(Dropped(path.to_owned()))];
        window.step();
        wait_idle(window);
        wait_idle(window); // looking at the file, and opening it
    };
    drop(&mut window, &path);
    window.get_by_label("This archive holds a single file. Its name and date are not stored.");
    drop(&mut window, &file);
    drop(&mut window, &file); // only once in the list
    // now the archive is added, and the list is not lost
    drop(&mut window, &path);
    let View::Compress(compress) = &window.state().view else {
        panic!("the file was not added");
    };
    let paths: Vec<_> = compress.inputs.iter().map(|input| &input.path).collect();
    assert_eq!(paths, [&file, &path]);
    window.get_all_by_label("Remove").next().unwrap().click();
    window.run_steps(3);
    assert_eq!(window.get_all_by_label("Remove").count(), 1);
}

#[test]
fn a_bad_archive_and_a_missing_file() {
    let temp = Temp::new("bad");
    let bad = temp.file("bad.bwv", b"not an archive");
    let mut window = window(App::default());
    window.state_mut().offer(vec![bad]);
    wait(&mut window, |app| app.question.is_some());
    assert!(message(&window).starts_with("This is not a BitWeave archive"));
    window.key_press(Key::Enter);
    window.run_steps(3);
    assert!(window.state().question.is_none());
    window.state_mut().offer(vec![temp.0.join("missing")]);
    wait(&mut window, |app| app.question.is_some());
    assert!(message(&window).contains("missing: "));
    window.key_press_modifiers(Modifiers::NONE, Key::Escape);
    window.run_steps(3);
    assert!(window.state().question.is_none());
}
