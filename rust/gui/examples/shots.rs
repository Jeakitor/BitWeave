//! Takes pictures of the real window with sample files, to look at every view after a change:
//! `cargo run --profile quick --example shots NEW_FOLDER`. Not part of the program.

use std::fs;
use std::io::{BufWriter, Cursor};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use bitweave::engine::Try;
use bitweave::folder::{self, Entry, Kind};
use bitweave::tasks::{self, CompressOptions, Job};
use bitweave_gui::app::{Action, App, Question, View};
use bitweave_gui::dialog::Answer;
use bitweave_gui::{theme, view};
use eframe::egui::{self, Color32, Event, PointerButton, Pos2, Theme, Vec2, ViewportCommand};

type Do = Box<dyn FnOnce(&mut App, &egui::Context)>;

enum Step {
    Do(Do),
    /// Until no task is running.
    Idle,
    Wait(u64),
    /// A click at this place, as from the mouse.
    Click(f32, f32),
    Hover(f32, f32),
    /// As if files are held over the window.
    Over(bool),
    Size(f32, f32),
    Theme(Theme),
    Shot(String),
}

struct Shots {
    app: App,
    steps: std::vec::IntoIter<Step>,
    events: Vec<Event>,
    over: bool,
    since: Instant,
    now: Option<Step>,
    saved: Arc<AtomicBool>,
    folder: PathBuf,
}

impl eframe::App for Shots {
    fn raw_input_hook(&mut self, _: &egui::Context, input: &mut egui::RawInput) {
        input.events.append(&mut self.events);
        input.focused = true; // to see the frame of what has the keyboard
        if self.over {
            input.hovered_files = vec![Default::default()];
        }
    }

    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.app.update(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        view::draw(&mut self.app, ui);
        ctx.request_repaint();
        let age = self.since.elapsed();
        let settled = age > Duration::from_millis(250);
        let ready = match &self.now {
            Some(Step::Idle) => self.app.busy.is_none(),
            Some(Step::Wait(ms)) => age > Duration::from_millis(*ms),
            Some(Step::Shot(_)) => self.saved.load(Ordering::Relaxed),
            _ => settled,
        };
        if !ready {
            return;
        }
        self.since = Instant::now();
        self.now = self.steps.next();
        match &mut self.now {
            None => ctx.send_viewport_cmd(ViewportCommand::Close),
            Some(Step::Do(run)) => std::mem::replace(run, Box::new(|_, _| ()))(&mut self.app, &ctx),
            Some(Step::Click(x, y)) => {
                let pos = Pos2::new(*x, *y);
                self.events.push(Event::PointerMoved(pos));
                self.events
                    .extend([true, false].map(|pressed| Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    }));
            }
            Some(Step::Hover(x, y)) => self.events.push(Event::PointerMoved(Pos2::new(*x, *y))),
            Some(Step::Over(over)) => self.over = *over,
            Some(Step::Size(x, y)) => {
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::new(*x, *y)));
            }
            Some(Step::Theme(theme)) => ctx.set_theme(*theme),
            Some(Step::Shot(name)) => {
                self.saved.store(false, Ordering::Relaxed);
                let (saved, path) = (self.saved.clone(), self.folder.join(format!("{name}.png")));
                let take = move |image: Arc<egui::ColorImage>| {
                    let [w, h] = image.resolution().map(|n| n as u32);
                    let bytes: Vec<u8> = image.pixels().iter().flat_map(|p| p.to_array()).collect();
                    let format = image::ExtendedColorType::Rgba8;
                    image::save_buffer(path, &bytes, w, h, format).unwrap();
                    saved.store(true, Ordering::Relaxed);
                };
                ctx.request_screenshot(take);
            }
            Some(Step::Idle | Step::Wait(_)) => {}
        }
    }
}

/// An archive with very many empty files.
fn many(path: &Path, count: usize) {
    let entries = (0..count).map(|i| Entry {
        name: format!(
            "photos/{:04}/holiday {:03}/picture {i:07}.jpg",
            1980 + i % 45,
            i % 400
        ),
        kind: Kind::File,
        modified: 1_700_000_000_000_000_000 + i as i64 * 1_000_000_000_000 % 77_777_777_777_777_777,
        size: 0,
    });
    let output = BufWriter::new(fs::File::create(path).unwrap());
    let open = |_: &Entry| Ok(Cursor::new(Vec::new()));
    let size = 1 << 20;
    folder::compress_stream(entries.collect(), open, output, size, Try::Default, |_| ()).unwrap();
}

/// A picture with a ring, to see where art would go.
fn picture(size: u32, colour: Color32) -> Vec<u8> {
    let image = image::RgbaImage::from_fn(size, size, |x, y| {
        let half = size as f32 / 2.0;
        let far = (x as f32 - half).hypot(y as f32 - half) / half;
        let alpha = if (0.6..0.95).contains(&far) { 255 } else { 0 };
        let [r, g, b, _] = colour.to_array();
        image::Rgba([r, g, b, alpha])
    });
    let mut png = Cursor::new(Vec::new());
    image.write_to(&mut png, image::ImageFormat::Png).unwrap();
    png.into_inner()
}

fn act(action: Action) -> Step {
    Step::Do(Box::new(|app, ctx| app.act(ctx, action)))
}

fn main() -> eframe::Result {
    let folder = std::env::args_os().nth(1).expect("a new folder is needed");
    let folder = std::path::absolute(folder).unwrap();
    fs::create_dir(&folder).expect("the folder must be new");
    let data = folder.join("data");
    let holiday = data.join("Holiday in Norway");
    fs::create_dir_all(holiday.join("letters/2026")).unwrap();
    fs::create_dir(holiday.join("empty")).unwrap();
    let text = "Some text that can be compressed well. ".repeat(3000);
    let long = "a very long file name that goes on and on ".repeat(4);
    for (name, size) in [
        ("letters/2026/to the harbour master.txt", 90_000),
        ("letters/2026/日本語のファイル名.txt", 2_000),
        ("letters/Ελληνικά, русский, العربية, हिन्दी.txt", 300),
        ("route.gpx", 70_123),
        ("notes.txt", 12),
        (&format!("letters/{long}.txt"), 5_000),
    ] {
        fs::write(holiday.join(name), &text[..size]).unwrap();
    }
    let report = data.join("report.txt");
    fs::write(&report, &text).unwrap();
    // hard to compress, so that there is something to watch
    let mut x = 1_u32;
    let noise = (0..150_000_000).map(|_| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        b"abcdefghijklmnop"[x as usize % 16]
    });
    let big = data.join("measurements.csv");
    fs::write(&big, noise.collect::<Vec<u8>>()).unwrap();

    let options = |password: Option<&str>| CompressOptions {
        password: password.map(str::to_owned),
        ..Default::default()
    };
    let plain = data.join("Holiday in Norway.bwv");
    let inputs = [holiday.clone()];
    tasks::compress(&Job::new(), &inputs, &plain, &options(None), |_| ()).unwrap();
    let secret = data.join("secret.bwv");
    let locked = options(Some("correct horse"));
    tasks::compress(&Job::new(), &inputs, &secret, &locked, |_| ()).unwrap();
    let single = data.join("report.txt.bwv");
    let inputs = [report.clone()];
    tasks::compress(&Job::new(), &inputs, &single, &options(None), |_| ()).unwrap();
    let all_photos = data.join("all photos.bwv");
    many(&all_photos, 200_000);

    let mut steps = Vec::new();
    for (mode, name) in [(Theme::Light, "light"), (Theme::Dark, "dark")] {
        for (w, h) in [(820.0, 600.0), (640.0, 480.0)] {
            let shot = |view: &str| Step::Shot(format!("{view}-{name}-{w}"));
            let chosen = [holiday.clone(), report.clone(), big.clone()];
            let (plain, secret, single) = (plain.clone(), secret.clone(), single.clone());
            let (all_photos, out) = (all_photos.clone(), data.join(format!("out {name} {w}.bwv")));
            let (again, new) = (out.clone(), data.join(format!("new {name} {w}")));
            let parent = data.clone();
            steps.extend([
                Step::Theme(mode),
                Step::Size(w, h),
                Step::Hover(1.0, 1.0),
                Step::Wait(500),
                shot("01-start"),
                Step::Over(true),
                Step::Wait(100),
                shot("02-over"),
                Step::Over(false),
                Step::Do(Box::new(move |app, _| app.offer(chosen.into()))),
                Step::Idle,
                Step::Wait(100),
                shot("03-compress"),
                Step::Do(Box::new(|app, _| {
                    if let View::Compress(view) = &mut app.view {
                        view.encrypt = true;
                        view.password = "short".into();
                        view.repeated = "shorts".into();
                    }
                })),
                Step::Wait(100),
                shot("04-encrypt"),
                Step::Click(32.0, h - 91.0),
                Step::Wait(500),
                shot("04-more"),
                Step::Do(Box::new(|app, _| {
                    if let View::Compress(view) = &mut app.view {
                        view.repeated = view.password.clone();
                    }
                    app.answer(Answer::Output(out));
                })),
                act(Action::Compress { replace: false }),
                Step::Wait(260),
                shot("05-password"),
                Step::Wait(1000),
                shot("06-compressing"),
                Step::Do(Box::new(|app, _| app.question = Some(Question::Close))),
                Step::Wait(200),
                shot("07-close"),
                act(Action::Dismiss),
                act(Action::Stop),
                Step::Idle,
                Step::Do(Box::new(|app, _| {
                    if let View::Compress(view) = &mut app.view {
                        view.inputs.pop(); // the big one
                    }
                })),
                act(Action::Compress { replace: false }),
                Step::Wait(300),
                Step::Idle,
                Step::Wait(100),
                shot("08-compressed"),
                act(Action::Back),
                Step::Do(Box::new(move |app, _| {
                    app.question = Some(Question::Replace(again));
                })),
                Step::Wait(200),
                shot("09-replace"),
                Step::Do(Box::new(move |app, _| app.open(plain, None))),
                Step::Idle,
                Step::Wait(100),
                Step::Click(200.0, 250.0),
                Step::Wait(200),
                shot("10-archive"),
                Step::Do(Box::new(move |app, _| {
                    let name = "Holiday in Norway (2)".into();
                    app.answer(Answer::Parent {
                        folder: parent,
                        name,
                    });
                })),
                Step::Wait(200),
                shot("11-folder"),
                Step::Do(Box::new(move |app, ctx| {
                    if let Some(Question::Extract(extract)) = &mut app.question {
                        extract.name = new.file_name().unwrap().to_string_lossy().into();
                    }
                    app.act(ctx, Action::Extract);
                })),
                Step::Wait(300),
                Step::Idle,
                Step::Wait(100),
                shot("12-extracted"),
                act(Action::Back),
                Step::Do(Box::new(move |app, _| {
                    app.open(secret, Some("wrong".into()))
                })),
                Step::Wait(300),
                Step::Idle,
                Step::Wait(200),
                shot("13-wrong-password"),
                Step::Do(Box::new(move |app, _| app.open(single, None))),
                Step::Wait(100),
                Step::Idle,
                Step::Wait(100),
                shot("14-single"),
                Step::Do(Box::new(move |app, _| app.open(all_photos, None))),
                Step::Wait(100),
                Step::Idle,
                Step::Wait(100),
                Step::Click(w - 60.0, h - 100.0),
                Step::Wait(100),
                shot("15-many"),
                Step::Do(Box::new(|app, _| {
                    app.open("C:/no such folder/x.bwv".into(), None)
                })),
                Step::Wait(100),
                Step::Idle,
                Step::Wait(200),
                shot("16-message"),
                act(Action::Dismiss),
                act(Action::Back),
            ]);
        }
    }
    let with_art = |app: &mut App, ctx: &egui::Context| {
        let icon = Some(theme::texture(ctx, &picture(72, Color32::WHITE)));
        app.art = Some(theme::Art {
            drop: Some(theme::texture(
                ctx,
                &picture(640, Color32::from_rgb(90, 150, 160)),
            )),
            add_files: icon.clone(),
            add_folder: icon.clone(),
            open: icon,
            ..Default::default()
        });
    };
    steps.extend([
        Step::Do(Box::new(with_art)),
        Step::Wait(100),
        Step::Shot("17-art-dark".into()),
        Step::Theme(Theme::Light),
        Step::Wait(100),
        Step::Shot("17-art-light".into()),
    ]);

    let shots = Shots {
        app: App::default(),
        steps: steps.into_iter(),
        events: Vec::new(),
        over: false,
        since: Instant::now(),
        now: None,
        saved: Arc::default(),
        folder: folder.clone(),
    };
    let result = eframe::run_native(
        "BitWeave pictures",
        theme::window(),
        Box::new(|creation| {
            theme::apply(&creation.egui_ctx);
            Ok(Box::new(shots))
        }),
    );
    fs::remove_dir_all(data).unwrap();
    result
}
