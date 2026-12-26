//! Draws the window. Nothing is decided here: every click becomes an `Action`.

use std::path::Path;
use std::time::Duration;

use bitweave::files;
use bitweave::folder::Kind;
use bitweave::tasks::SHORT_PASSWORD;
use eframe::egui::{
    self, Align, Align2, Button, CentralPanel, Color32, Event, EventFilter, FontId, Frame, Id,
    Image, Key, Label, Layout, Margin, Modal, Modifiers, Panel, Rect, Response, RichText, Role,
    ScrollArea, Sense, Stroke, TextEdit, TextStyle, TextureHandle, Ui, WidgetInfo, pos2, vec2,
};

use crate::app::{
    Action, App, Archive, Busy, Compress, Done, Extract, Password, Question, View, What,
};
use crate::dialog::Ask;
use crate::table::{Column, Table};
use crate::theme::{self, Art, Colours};
use crate::words;

/// A task that ends sooner does not get a view of its own, which would only flicker.
const SOON: Duration = Duration::from_millis(250);

/// The text fields that can hold a password.
pub fn password_ids() -> [Id; 3] {
    ["password", "repeated password", "password of archive"].map(Id::unique)
}

pub fn draw(app: &mut App, ui: &mut Ui) {
    let art = app.art.get_or_insert_with(|| Art::load(ui.ctx())).clone();
    ui.painter()
        .rect_filled(ui.max_rect(), 0.0, colours(ui).panel);
    let blocked = app.is_blocked();
    if !blocked {
        let dropped: Vec<_> = ui.input(|i| {
            let files = i.raw.dropped_files.iter();
            files.map(|file| file.path().to_owned()).collect()
        });
        app.offer(dropped);
    }

    let mut action = None;
    if let Some(busy) = app.busy.as_ref().filter(|b| b.started.elapsed() > SOON) {
        if app.question.is_some() {
            ui.disable();
        }
        running(ui, busy, &mut action);
    } else {
        if blocked && app.question.is_none() {
            ui.disable();
        }
        match &mut app.view {
            View::Start => start(ui, &art, &mut action),
            View::Compress(view) => compress(ui, &art, view, &mut action),
            View::Archive(view) => archive(ui, &art, view, &mut action),
            View::Done(view) => done(ui, view, &mut action),
        }
    }
    if let Some(shown) = &mut app.question {
        question(ui, shown, &mut action);
    }
    if let Some(action) = action {
        app.act(ui.ctx(), action);
        ui.ctx().request_repaint();
    }
}

// ---------- parts ----------

fn colours(ui: &Ui) -> &'static Colours {
    theme::colours(ui.visuals().dark_mode)
}

/// The title of a view, with buttons on the right, which are added from right to left.
fn title(ui: &mut Ui, text: &str, buttons: impl FnOnce(&mut Ui)) {
    let frame = Frame::new().inner_margin(theme::BAR_MARGIN);
    let panel = Panel::top("title").frame(frame).show_separator_line(false);
    panel.show(ui, |ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.set_min_height(ui.spacing().interact_size.y);
            buttons(ui);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(Label::new(RichText::new(text).heading()).truncate());
            });
        });
    });
}

/// The main buttons, at the bottom right. The first one added is the rightmost.
fn buttons(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let frame = Frame::new().inner_margin(theme::BAR_MARGIN);
    let panel = Panel::bottom("buttons").frame(frame);
    panel.show(ui, |ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), add);
    });
}

fn middle(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let margin = Margin {
        top: 0,
        bottom: 12,
        ..Margin::same(theme::MARGIN)
    };
    let frame = Frame::new().inner_margin(margin);
    CentralPanel::default().frame(frame).show(ui, add);
}

fn button<'a>(icon: &Option<TextureHandle>, text: &'a str) -> Button<'a> {
    let icon = icon.as_ref();
    let icon = icon.map(|i| Image::new(i).fit_to_exact_size(theme::BUTTON_ICON_SIZE));
    Button::opt_image_and_text(icon, Some(text.into())).image_tint_follows_text_color(true)
}

/// The one button that most people want.
fn main_button(ui: &mut Ui, icon: &Option<TextureHandle>, text: &str, enabled: bool) -> bool {
    let c = colours(ui);
    ui.scope(|ui| {
        let widgets = &mut ui.visuals_mut().widgets;
        for widget in [
            &mut widgets.inactive,
            &mut widgets.hovered,
            &mut widgets.active,
        ] {
            widget.weak_bg_fill = c.accent;
            widget.fg_stroke.color = c.on_accent;
            widget.bg_stroke.color = c.accent;
        }
        widgets.hovered.bg_stroke = Stroke::new(1.0, c.text);
        widgets.active.bg_stroke = Stroke::new(2.0, c.text);
        ui.add_enabled(enabled, button(icon, text)).clicked()
    })
    .inner
}

fn weak(ui: &mut Ui, text: impl Into<String>) {
    ui.add(Label::new(RichText::new(text).weak()).wrap());
}

fn warning(ui: &mut Ui, text: impl Into<String>) {
    let colour = colours(ui).warning;
    ui.add(Label::new(RichText::new(text).color(colour)).wrap());
}

/// If there is little room, the first folders are cut and not the name.
fn paint_path(ui: &Ui, rect: Rect, folders: &str, name: &str) {
    let c = colours(ui);
    let font = TextStyle::Body.resolve(ui.style());
    let one_line = |text: String, colour: Color32, width: f32| {
        let mut job = egui::text::LayoutJob::simple_singleline(text, font.clone(), colour);
        job.wrap = egui::text::TextWrapping::truncate_at_width(width);
        ui.painter().layout_job(job)
    };
    let width = |text: &str| one_line(text.into(), c.weak, f32::INFINITY).size().x;
    let end = one_line(name.into(), c.text, rect.width());
    let room = rect.width() - end.size().x;
    let start = if width(folders) <= room {
        folders.into()
    } else {
        let cuts: Vec<usize> = folders.char_indices().map(|(i, _)| i).collect();
        let cut = |i: usize| {
            cuts.get(i)
                .map_or(String::new(), |&i| format!("…{}", &folders[i..]))
        };
        // the earliest cut that fits
        let (mut low, mut high) = (1, cuts.len());
        while low < high {
            let middle = (low + high) / 2;
            if width(&cut(middle)) <= room {
                high = middle;
            } else {
                low = middle + 1;
            }
        }
        cut(low)
    };
    let mut x = rect.left();
    for galley in [one_line(start, c.weak, f32::INFINITY), end] {
        let size = galley.size();
        let at = pos2(x, rect.center().y - size.y / 2.0);
        ui.painter().galley(at, galley, c.text);
        x += size.x;
    }
}

/// A path on the disk in one line, with all of it under the mouse.
fn path_label(ui: &mut Ui, path: &Path) {
    let size = vec2(ui.available_width(), ui.spacing().interact_size.y);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let (folders, name) = split(path);
    paint_path(ui, rect, &folders, &name);
    let whole = files::printable(&path.display().to_string());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &whole));
    response.on_hover_text(whole);
}

/// The folders of a path, with the last separator, and its name.
fn split(path: &Path) -> (String, String) {
    let whole = files::printable(&path.display().to_string());
    let name = path.file_name().unwrap_or(path.as_os_str());
    let name = files::printable(&name.to_string_lossy());
    let folders = whole.strip_suffix(&name).unwrap_or_default().to_owned();
    (folders, name)
}

/// Text in one line of a list.
fn paint_cell(ui: &Ui, rect: Rect, right: bool, text: &str, colour: Color32) {
    let font: FontId = TextStyle::Body.resolve(ui.style());
    let (at, align) = if right {
        (rect.right_center(), Align2::RIGHT_CENTER)
    } else {
        (rect.left_center(), Align2::LEFT_CENTER)
    };
    ui.painter().text(at, align, text, font, colour);
}

/// The frame of a list or of the drop area.
fn surface(ui: &Ui, highlight: bool) -> Frame {
    let c = colours(ui);
    let stroke = if highlight {
        Stroke::new(2.0, c.accent)
    } else {
        Stroke::new(1.0, c.line)
    };
    Frame::new()
        .fill(c.surface)
        .stroke(stroke)
        .corner_radius(theme::ROUND)
}

// ---------- start ----------

fn start(ui: &mut Ui, art: &Art, action: &mut Option<Action>) {
    let margin = Margin::same(theme::MARGIN);
    let middle = CentralPanel::default().frame(Frame::new().inner_margin(margin));
    middle.show(ui, |ui| {
        let over = ui.input(|i| !i.raw.hovered_files.is_empty());
        surface(ui, over).show(ui, |ui| {
            let all = ui.available_size();
            ui.set_min_size(all);
            let row = ui.spacing().interact_size.y;
            let picture = art
                .drop
                .as_ref()
                .map_or(0.0, |_| theme::DROP_PICTURE_SIZE.y + theme::WIDE_GAP);
            let used = picture + 110.0 + row;
            ui.add_space((all.y - used).max(0.0) / 2.0);
            ui.vertical_centered(|ui| {
                if let Some(picture) = &art.drop {
                    ui.add(Image::new(picture).fit_to_exact_size(theme::DROP_PICTURE_SIZE));
                    ui.add_space(theme::GAP);
                }
                ui.heading("Drop files or folders here");
                weak(ui, "to compress them, or an archive (.bwv) to open it");
                ui.add_space(theme::WIDE_GAP);
            });
            centred(ui, "start buttons", |ui| {
                if ui.add(button(&art.add_files, "Add files")).clicked() {
                    *action = Some(Action::Ask(Ask::AddFiles));
                }
                if ui.add(button(&art.add_folder, "Add folder")).clicked() {
                    *action = Some(Action::Ask(Ask::AddFolder));
                }
                if ui.add(button(&art.open, "Open archive")).clicked() {
                    *action = Some(Action::Ask(Ask::OpenArchive));
                }
            });
        });
    });
}

/// A row in the middle. Its width is only known after it was drawn once.
fn centred(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui)) {
    let id = Id::unique(id);
    let width: Option<f32> = ui.data(|data| data.get_temp(id));
    let space = (ui.available_width() - width.unwrap_or_default()) / 2.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(space.max(0.0));
        ui.spacing_mut().item_spacing.x = theme::GAP;
        let drawn = ui.horizontal(add).response.rect.width();
        if width != Some(drawn) {
            ui.data_mut(|data| data.insert_temp(id, drawn));
            ui.ctx()
                .request_discard("the width of a centred row was not known");
        }
    });
}

// ---------- compress ----------

fn compress(ui: &mut Ui, art: &Art, view: &mut Compress, action: &mut Option<Action>) {
    title(ui, "New archive", |ui| {
        if ui.button("Back").clicked() {
            *action = Some(Action::Back);
        }
    });
    let problem = view.problem();
    buttons(ui, |ui| {
        if main_button(ui, &art.compress, "Compress", problem.is_none()) {
            *action = Some(Action::Compress { replace: false });
        }
        if let Some(problem) = problem {
            ui.weak(problem);
        }
    });
    let frame = Frame::new().inner_margin(Margin {
        top: 12,
        ..Margin::same(theme::MARGIN)
    });
    let options = Panel::bottom("options").frame(frame);
    options.show_separator_line(false).show(ui, |ui| {
        // in a small window, these scroll so that the list keeps some room
        let height = ui.ctx().content_rect().height() - theme::LEAST_LIST;
        let scroll = ScrollArea::vertical().max_height(height);
        // without the minimum, it would never get higher than it was before
        scroll.min_scrolled_height(height).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            compress_options(ui, view, action);
        });
    });
    middle(ui, |ui| {
        ui.horizontal(|ui| {
            if ui.add(button(&art.add_files, "Add files")).clicked() {
                *action = Some(Action::Ask(Ask::AddFiles));
            }
            if ui.add(button(&art.add_folder, "Add folder")).clicked() {
                *action = Some(Action::Ask(Ask::AddFolder));
            }
            let some = !view.inputs.is_empty();
            if ui.add_enabled(some, Button::new("Clear list")).clicked() {
                view.inputs.clear();
                view.output = None;
            }
        });
        inputs(ui, view, action);
    });
}

fn inputs(ui: &mut Ui, view: &Compress, action: &mut Option<Action>) {
    let over = ui.input(|i| !i.raw.hovered_files.is_empty());
    surface(ui, over).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let height = ui.spacing().interact_size.y + 6.0;
        let list = ScrollArea::vertical().auto_shrink(false);
        list.show_rows(ui, height, view.inputs.len(), |ui, range| {
            for i in range {
                let input = &view.inputs[i];
                let size = vec2(ui.available_width(), height);
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                let rect = rect.shrink2(vec2(theme::CELL, 0.0));
                let mut right = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(rect)
                        .layout(Layout::right_to_left(Align::Center)),
                );
                let remove = right.button("Remove");
                if remove.clicked() {
                    *action = Some(Action::Remove(i));
                }
                let mut left = rect.with_max_x(remove.rect.left() - theme::CELL);
                let size = if input.folder {
                    "Folder".into()
                } else {
                    words::size(input.size)
                };
                paint_cell(ui, left, true, &size, colours(ui).weak);
                left.max.x -= theme::SIZE_COLUMN;
                let mut name = ui.new_child(egui::UiBuilder::new().max_rect(left));
                name.spacing_mut().interact_size.y = height;
                path_label(&mut name, &input.path);
            }
        });
    });
}

fn compress_options(ui: &mut Ui, view: &mut Compress, action: &mut Option<Action>) {
    if let Some(output) = view.output() {
        ui.horizontal(|ui| {
            ui.label("Archive");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Change").clicked() {
                    *action = Some(Action::Ask(Ask::Output(output.clone())));
                }
                path_label(ui, &output);
            });
        });
    }
    ui.spacing_mut().interact_size.y = theme::OPTION;
    ui.checkbox(&mut view.encrypt, "Encrypt with a password");
    if view.encrypt {
        let [first, second, _] = password_ids();
        ui.horizontal(|ui| {
            let show = view.show;
            let width = (ui.available_width() - 130.0) / 2.0;
            let mut field = |text: &mut String, id: Id, hint: &str| {
                let field = TextEdit::singleline(text).id(id).password(!show);
                let response = ui.add(field.hint_text(hint).desired_width(width));
                name_field(&response, hint, !show);
            };
            field(&mut view.password, first, "Password");
            field(&mut view.repeated, second, "Repeat the password");
            ui.checkbox(&mut view.show, "Show");
        });
        if view.is_short() {
            warning(
                ui,
                format!("Passwords below {SHORT_PASSWORD} characters are easier to guess."),
            );
        }
        weak(
            ui,
            "A forgotten password cannot be recovered by anyone. The encryption is new and has not \
             been reviewed by independent experts.",
        );
    }
    ui.collapsing("More", |ui| {
        ui.checkbox(
            &mut view.all_codecs,
            "Try all codecs: slower, rarely smaller",
        );
        ui.checkbox(
            &mut view.skip_links,
            "Leave out links: otherwise a link inside a folder stops the task",
        );
    });
}

/// For screen readers, which do not read the hint.
fn name_field(response: &Response, name: &str, secret: bool) {
    response.ctx.accesskit_node_builder(response.id, |node| {
        node.set_label(name);
        if secret {
            node.set_role(Role::PasswordInput);
        }
    });
}

// ---------- archive ----------

fn archive(ui: &mut Ui, art: &Art, view: &mut Archive, action: &mut Option<Action>) {
    let name = view.path.file_name().unwrap_or_default().to_string_lossy();
    title(ui, &files::printable(&name), |ui| {
        if ui.button("Back").clicked() {
            *action = Some(Action::Back);
        }
        if ui.add(button(&art.open, "Open another")).clicked() {
            *action = Some(Action::Ask(Ask::OpenArchive));
        }
    });
    buttons(ui, |ui| {
        let single = view.is_single();
        let text = if single { "Extract" } else { "Extract all" };
        if main_button(ui, &art.extract, text, true) {
            *action = Some(Action::Ask(view.ask_all()));
        }
        if !single {
            let ask = view.ask_selected();
            let selected = ui.add_enabled(ask.is_some(), Button::new("Extract selected file"));
            if let Some(ask) = ask.filter(|_| selected.clicked()) {
                *action = Some(Action::Ask(ask));
            }
        }
    });
    middle(ui, |ui| {
        let list = &view.list;
        let sizes = words::sizes(list.original_size, list.archive_size);
        let mut summary = format!("{}, {sizes}", view.count);
        if list.encrypted {
            summary += ", encrypted";
        }
        weak(ui, summary);
        let Some(table) = &mut view.table else {
            ui.add_space(theme::GAP);
            ui.label("This archive holds a single file. Its name and date are not stored.");
            return;
        };
        if table.total() > 1 {
            ui.horizontal(|ui| {
                let hint = "Filter by name";
                let field = TextEdit::singleline(&mut view.filter).hint_text(hint);
                let response = ui.add(field.desired_width(280.0));
                name_field(&response, hint, false);
                if response.changed() {
                    table.filter(&view.filter);
                }
                if !view.filter.trim().is_empty() {
                    let (len, total) = (table.len() as u64, table.total() as u64);
                    ui.weak(format!(
                        "{} of {} shown",
                        words::number(len),
                        words::number(total)
                    ));
                }
            });
        }
        surface(ui, false).show(ui, |ui| rows(ui, table));
    });
}

/// Where the columns are in a row.
fn columns(row: Rect) -> [(Column, &'static str, Rect); 4] {
    let mut right = row.right() - theme::CELL;
    let mut column = |width: f32| {
        let rect = row.with_max_x(right).with_min_x(right - width);
        right -= width + theme::COLUMN_GAP;
        rect
    };
    let kind = column(theme::KIND_COLUMN);
    let changed = column(theme::CHANGED_COLUMN);
    let size = column(theme::SIZE_COLUMN);
    let name = row.with_min_x(row.left() + theme::CELL).with_max_x(right);
    [
        (Column::Name, "Name", name),
        (Column::Size, "Size", size),
        (Column::Changed, "Changed (UTC)", changed),
        (Column::Kind, "Kind", kind),
    ]
}

fn rows(ui: &mut Ui, table: &mut Table) {
    let c = colours(ui);
    ui.spacing_mut().item_spacing.y = 0.0;
    // the scroll bar is always there, so that the columns of the header fit
    let bar = ui.spacing().scroll.allocated_width();
    let size = vec2(ui.available_width() - bar, theme::ROW + 4.0);
    let (header, _) = ui.allocate_exact_size(size, Sense::hover());
    for (column, text, rect) in columns(header) {
        if head(ui, rect, column, text, table.sorting()) {
            table.sort(column);
        }
    }
    let y = header.bottom();
    let line = Stroke::new(1.0, c.line);
    ui.painter().hline(ui.max_rect().x_range(), y, line);

    let body = ui.available_rect_before_wrap();
    let focus = ui.interact(
        body,
        ui.scope_id().with("rows"),
        Sense::focusable_noninteractive(),
    );
    let label = "Files, use the arrow keys to select one";
    focus.widget_info(|| WidgetInfo::labeled(Role::List, true, label));
    let moved = focus.has_focus() && keys(ui, focus.id, table, body.height());

    let list = ScrollArea::vertical()
        .auto_shrink(false)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible);
    list.show_rows(ui, theme::ROW, table.len(), |ui, range| {
        let first = range.start;
        let (left, top) = (ui.max_rect().left(), ui.max_rect().top());
        if let Some(i) = table.position().filter(|_| moved) {
            let y = top + (i as f32 - first as f32) * theme::ROW;
            let row = Rect::from_min_size(pos2(left, y), vec2(size.x, theme::ROW));
            ui.scroll_to_rect(row, None);
        }
        for i in range {
            let size = vec2(ui.available_width(), theme::ROW);
            let (rect, response) = ui.allocate_exact_size(size, Sense::CLICK);
            if response.clicked() {
                table.select(i);
                focus.request_focus();
            }
            row(ui, rect, response, table, i);
        }
    });
    if focus.has_focus() {
        let stroke = Stroke::new(2.0, c.accent);
        let kind = egui::StrokeKind::Inside;
        ui.painter().rect_stroke(body, 0.0, stroke, kind);
    }
}

fn row(ui: &Ui, rect: Rect, response: Response, table: &Table, i: usize) {
    let c = colours(ui);
    let (row, selected) = (table.row(i), table.is_selected(i));
    if selected {
        ui.painter().rect_filled(rect, 0.0, c.selected);
    } else if response.hovered() {
        ui.painter().rect_filled(rect, 0.0, c.panel);
    }
    let entry = &row.entry;
    let role = Role::ListItem;
    response.widget_info(|| WidgetInfo::selected(role, true, selected, &row.shown));
    for (column, _, rect) in columns(rect) {
        match column {
            Column::Name => {
                let name = row.shown.rfind('/').map_or(0, |slash| slash + 1);
                paint_path(ui, rect, &row.shown[..name], &row.shown[name..]);
            }
            Column::Size if entry.kind == Kind::EmptyFolder => {}
            Column::Size => paint_cell(ui, rect, true, &words::size(entry.size), c.text),
            Column::Changed => {
                paint_cell(ui, rect, false, &files::date(entry.modified), c.weak);
            }
            Column::Kind => paint_cell(ui, rect, false, words::kind(entry.kind), c.weak),
        }
    }
    let exact = || {
        let bytes = words::plural(entry.size as usize, "byte");
        format!("{}\n{bytes}", row.shown)
    };
    if response.hovered() {
        response.on_hover_text(exact());
    }
}

/// The name of a column. Returns whether to sort by it.
fn head(ui: &Ui, rect: Rect, column: Column, text: &str, sorting: (Column, bool)) -> bool {
    let c = colours(ui);
    let response = ui.interact(rect, ui.scope_id().with(text), Sense::click());
    let sorted = (sorting.0 == column).then_some(sorting.1);
    response.widget_info(|| {
        let order = match sorted {
            Some(true) => ", sorted down",
            Some(false) => ", sorted up",
            None => "",
        };
        WidgetInfo::labeled(Role::Button, true, format!("Sort by {text}{order}"))
    });
    let strong = sorted.is_some() || response.hovered();
    let colour = if strong { c.text } else { c.weak };
    let right = column == Column::Size;
    let mut text_rect = rect;
    if right && sorted.is_some() {
        text_rect.max.x -= 14.0; // the arrow
    }
    paint_cell(ui, text_rect, right, text, colour);
    if let Some(down) = sorted {
        let font = TextStyle::Body.resolve(ui.style());
        let width = ui.painter().layout_no_wrap(text.into(), font, colour);
        let x = if right {
            rect.right() - 5.0
        } else {
            rect.left() + width.size().x + 10.0
        };
        let (y, h) = (rect.center().y, if down { 2.5 } else { -2.5 });
        let points = vec![pos2(x - 4.0, y - h), pos2(x + 4.0, y - h), pos2(x, y + h)];
        let arrow = egui::Shape::convex_polygon(points, colour, Stroke::NONE);
        ui.painter().add(arrow);
    }
    if response.has_focus() {
        let stroke = Stroke::new(2.0, c.accent);
        let rect = rect.expand2(vec2(4.0, -2.0));
        let kind = egui::StrokeKind::Inside;
        ui.painter().rect_stroke(rect, theme::ROUND, stroke, kind);
    }
    response.clicked()
}

/// Move the selection. Returns whether it moved.
fn keys(ui: &Ui, id: Id, table: &mut Table, height: f32) -> bool {
    let filter = EventFilter {
        vertical_arrows: true,
        ..Default::default()
    };
    ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
    let Some(last) = table.len().checked_sub(1) else {
        return false;
    };
    let page = (height / theme::ROW) as usize;
    let now = table.position();
    let mut to = None;
    for (key, target) in [
        (Key::ArrowDown, now.map_or(0, |i| i + 1)),
        (Key::ArrowUp, now.map_or(0, |i| i.saturating_sub(1))),
        (Key::PageDown, now.map_or(0, |i| i + page)),
        (Key::PageUp, now.map_or(0, |i| i.saturating_sub(page))),
        (Key::Home, 0),
        (Key::End, last),
    ] {
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, key)) {
            to = Some(target.min(last));
        }
    }
    if let Some(to) = to {
        table.select(to);
    }
    to.is_some()
}

// ---------- a task ----------

fn running(ui: &mut Ui, busy: &Busy, action: &mut Option<Action>) {
    let text = match busy.what {
        What::Looking => "Looking at the files",
        What::Opening => "Opening the archive",
        What::Compressing => "Making the archive",
        What::Extracting => "Extracting files",
    };
    title(ui, text, |_| ());
    let stopping = busy.job.is_stopped();
    buttons(ui, |ui| {
        if ui.add_enabled(!stopping, Button::new("Cancel")).clicked() {
            *action = Some(Action::Stop);
        }
    });
    middle(ui, |ui| {
        path_label(ui, &busy.path);
        ui.add_space(theme::GAP);
        let (phase, done, total) = busy.job.progress();
        // files can grow while they are read
        let part = (total > 0).then(|| (done as f32 / total as f32).clamp(0.0, 1.0));
        let phase = if stopping {
            "Stopping"
        } else {
            words::phase(phase, busy.password)
        };
        ui.label(phase);
        bar(ui, part, phase);
        ui.horizontal(|ui| {
            if part.is_some() {
                let (done, total) = (words::size(done.min(total)), words::size(total));
                ui.weak(format!("{done} of {total}"));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.weak(words::time(busy.started.elapsed()));
            });
        });
    });
}

/// A progress bar. If the end is not known, a piece moves back and forth.
fn bar(ui: &mut Ui, part: Option<f32>, text: &str) {
    let c = colours(ui);
    let size = vec2(ui.available_width(), theme::BAR);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let (from, to) = part.map_or_else(
        || {
            let time = ui.input(|i| i.time) as f32;
            let middle = 0.5 - 0.4 * (time * 2.0).cos();
            (middle - 0.1, middle + 0.1)
        },
        |part| (0.0, part),
    );
    let full = rect.with_min_x(rect.left() + from * size.x);
    let full = full.with_max_x(rect.left() + to * size.x);
    ui.painter().rect_filled(rect, theme::BAR / 2.0, c.line);
    ui.painter().rect_filled(full, theme::BAR / 2.0, c.accent);
    response.widget_info(|| WidgetInfo::labeled(Role::ProgressIndicator, true, text));
}

fn done(ui: &mut Ui, view: &Done, action: &mut Option<Action>) {
    title(ui, view.title, |_| ());
    buttons(ui, |ui| {
        if main_button(ui, &None, "Done", true) {
            *action = Some(Action::Back);
        }
        if ui.button("Open folder").clicked() {
            *action = Some(Action::ShowFolder(view.folder.clone()));
        }
    });
    middle(ui, |ui| {
        path_label(ui, &view.path);
        ui.add_space(theme::GAP);
        for line in &view.lines {
            ui.label(line);
        }
    });
}

// ---------- questions ----------

fn question(ui: &mut Ui, question: &mut Question, action: &mut Option<Action>) {
    let id = Id::unique("question");
    let frame = Frame::popup(ui.style()).inner_margin(theme::MARGIN);
    let modal = Modal::new(id).frame(frame).show(ui.ctx(), |ui| {
        ui.set_width(theme::QUESTION_WIDTH.min(ui.ctx().content_rect().width() - 80.0));
        match question {
            Question::Message(text) => {
                heading(ui, "That did not work");
                ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                    ui.add(Label::new(&*text).wrap().selectable(true));
                });
                answers(ui, |ui| {
                    first(ui, "OK", Action::Dismiss, action);
                });
            }
            Question::Password(password) => ask_password(ui, password, action),
            Question::Replace(path) => {
                heading(ui, "Replace this file?");
                path_label(ui, path);
                ui.label("It exists already. Its present content will be lost.");
                answers(ui, |ui| {
                    // the safe answer is the one that Enter gives
                    first(ui, "Keep it", Action::Dismiss, action);
                    if ui.button("Replace").clicked() {
                        *action = Some(Action::Compress { replace: true });
                    }
                });
            }
            Question::Extract(extract) => ask_folder(ui, extract, action),
            Question::Close => {
                heading(ui, "Stop and close?");
                ui.label("A task is still running. What it has written so far will be removed.");
                answers(ui, |ui| {
                    first(ui, "Keep working", Action::Dismiss, action);
                    if ui.button("Stop and close").clicked() {
                        *action = Some(Action::StopAndClose);
                    }
                });
            }
        }
    });
    if modal.should_close() {
        *action = Some(Action::Dismiss);
    }
}

fn heading(ui: &mut Ui, text: &str) {
    ui.heading(text);
    ui.add_space(theme::GAP);
}

fn answers(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.add_space(theme::GAP);
    let size = vec2(ui.available_width(), ui.spacing().interact_size.y);
    ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), add);
}

/// The answer that has the focus at the start.
fn first(ui: &mut Ui, text: &str, answer: Action, action: &mut Option<Action>) {
    let button = ui.button(text);
    if ui.memory(|m| m.focused().is_none()) {
        button.request_focus();
    }
    if button.clicked() {
        *action = Some(answer);
    }
}

fn ask_password(ui: &mut Ui, password: &mut Password, action: &mut Option<Action>) {
    heading(ui, "This archive is encrypted");
    path_label(ui, &password.path);
    if password.wrong {
        warning(
            ui,
            "Wrong password, or the archive is damaged. Please try again.",
        );
    }
    let [_, _, id] = password_ids();
    let mut enter = false;
    ui.horizontal(|ui| {
        let field = TextEdit::singleline(&mut password.text).id(id);
        let field = field.password(!password.show).hint_text("Password");
        let field = ui.add(field.desired_width(ui.available_width() - 90.0));
        name_field(&field, "Password", !password.show);
        enter = confirmed(ui, &field);
        ui.checkbox(&mut password.show, "Show");
    });
    answers(ui, |ui| {
        let ready = !password.text.is_empty();
        if main_button(ui, &None, "Open", ready) || enter && ready {
            *action = Some(Action::Unlock);
        }
        if ui.button("Cancel").clicked() {
            *action = Some(Action::Dismiss);
        }
    });
}

fn ask_folder(ui: &mut Ui, extract: &mut Extract, action: &mut Option<Action>) {
    heading(ui, "Extract into a new folder");
    path_label(ui, &extract.folder);
    let hint = "Name of the new folder";
    ui.label(hint);
    let field = TextEdit::singleline(&mut extract.name).desired_width(f32::INFINITY);
    let field = ui.add(field.id(Id::unique("folder name")));
    name_field(&field, hint, false);
    let enter = confirmed(ui, &field);
    let problem = extract.problem();
    if let Some(problem) = problem {
        warning(ui, problem);
    }
    answers(ui, |ui| {
        let ready = problem.is_none();
        if main_button(ui, &None, "Extract", ready) || enter && ready {
            *action = Some(Action::Extract);
        }
        if ui.button("Cancel").clicked() {
            *action = Some(Action::Dismiss);
        }
    });
}

/// Gives the field the focus at the start, and tells whether Enter was pressed in it.
fn confirmed(ui: &Ui, field: &Response) -> bool {
    let enter = ui.input(|i| {
        let pressed = |e: &Event| {
            matches!(
                e,
                Event::Key {
                    key: Key::Enter,
                    pressed: true,
                    ..
                }
            )
        };
        i.events.iter().any(pressed)
    });
    if ui.memory(|m| m.focused().is_none()) && !enter {
        field.request_focus();
    }
    field.lost_focus() && enter
}
