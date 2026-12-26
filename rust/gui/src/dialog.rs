//! The file dialogs of the system. They run on a thread of their own, as they wait for the user.

use std::path::{Path, PathBuf};

use rfd::FileDialog;

use crate::names;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    AddFiles,
    AddFolder,
    OpenArchive,
    /// Where the new archive goes; the path is a suggestion.
    Output(PathBuf),
    /// The folder in which the archive gets a new folder.
    Parent {
        archive: PathBuf,
    },
    /// Where one file goes. `only` is its name in the archive, unless it is alone there.
    Save {
        archive: PathBuf,
        only: Option<String>,
        name: String,
    },
}

#[derive(Debug)]
pub enum Answer {
    Add(Vec<PathBuf>),
    Open(PathBuf),
    Output(PathBuf),
    Parent {
        folder: PathBuf,
        name: String,
    },
    Save {
        path: PathBuf,
        only: Option<String>,
        replace: bool,
    },
}

/// None if the user cancelled.
pub fn ask(ask: Ask, dialog: FileDialog) -> Option<Answer> {
    let beside = |path: &Path| path.parent().unwrap_or(path).to_owned();
    Some(match ask {
        Ask::AddFiles => Answer::Add(dialog.set_title("Add files").pick_files()?),
        Ask::AddFolder => Answer::Add(dialog.set_title("Add folder").pick_folders()?),
        Ask::OpenArchive => Answer::Open(
            dialog
                .set_title("Open archive")
                .add_filter("BitWeave archives", &["bwv"])
                .add_filter("All files", &["*"])
                .pick_file()?,
        ),
        Ask::Output(path) => {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let dialog = dialog.set_title("Save archive as");
            let dialog = dialog.set_directory(beside(&path)).set_file_name(name);
            Answer::Output(
                dialog
                    .add_filter("BitWeave archives", &["bwv"])
                    .save_file()?,
            )
        }
        Ask::Parent { archive } => {
            let dialog = dialog.set_title("Choose where the new folder is made");
            let folder = dialog.set_directory(beside(&archive)).pick_folder()?;
            let name = names::free(&folder, &names::stem(&archive));
            Answer::Parent { folder, name }
        }
        Ask::Save {
            archive,
            only,
            name,
        } => {
            let dialog = dialog.set_title("Save file as").set_file_name(name);
            let path = dialog.set_directory(beside(&archive)).save_file()?;
            // then the dialog has asked about replacing it
            let replace = path.exists();
            Answer::Save {
                path,
                only,
                replace,
            }
        }
    })
}

/// Shows a folder in the file manager of the system.
pub fn show_folder(folder: &Path) -> std::io::Result<()> {
    let mut command = file_manager(folder);
    let mut child = command.spawn()?;
    // on Unix, a finished program stays in memory until someone waits for it
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(windows)]
fn file_manager(folder: &Path) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    // With only "explorer", a program of that name beside ours would win.
    let windows = std::env::var_os("SystemRoot").unwrap_or("C:\\Windows".into());
    let mut command = std::process::Command::new(Path::new(&windows).join("explorer.exe"));
    // Explorer splits at commas outside of quotes; a path cannot hold a quote.
    let mut quoted = std::ffi::OsString::from("\"");
    quoted.push(folder);
    quoted.push("\"");
    command.raw_arg(quoted);
    command
}

#[cfg(not(windows))]
fn file_manager(folder: &Path) -> std::process::Command {
    let program = if cfg!(target_os = "macos") {
        "/usr/bin/open"
    } else {
        "xdg-open"
    };
    let mut command = std::process::Command::new(program);
    command.arg(folder);
    command
}
