# Your own icons and art

The program has no pictures of its own yet. Put PNG files in this folder, then connect them at the
top of `../src/theme.rs`: replace `None` by `Some(include_bytes!("../assets/NAME.png"))`. They
become part of the program, so no files have to be delivered with it.

| Picture | Suggested file | Size in pixels | Constant in `theme.rs` |
|---|---|---|---|
| Window and task bar icon | `window.png` | 256 x 256 | `WINDOW_ICON` |
| Drop area on the start view | `drop.png` | 640 x 640, shown at 160 x 160 | `DROP_PICTURE` |
| Button "Add files" | `add-files.png` | 72 x 72, shown at 18 x 18 | `ICON_ADD_FILES` |
| Button "Add folder" | `add-folder.png` | 72 x 72 | `ICON_ADD_FOLDER` |
| Button "Open archive" | `open.png` | 72 x 72 | `ICON_OPEN` |
| Button "Compress" | `compress.png` | 72 x 72 | `ICON_COMPRESS` |
| Button "Extract" | `extract.png` | 72 x 72 | `ICON_EXTRACT` |

- Use a transparent background: the window can be light or dark.
- Draw button icons in white only. They get the colour of the text beside them.
- The sizes on the screen are `DROP_PICTURE_SIZE` and `BUTTON_ICON_SIZE`; the large files stay
  sharp on screens with a high resolution.
- Colours, fonts and spacing are in the same file.
- To see every view with your pictures: `cargo run --profile quick --example shots NEW_FOLDER`

The icon that the Windows Explorer shows for `bitweave-gui.exe` itself is something else: it needs
an `.ico` file and an extra build step, which does not exist yet.
