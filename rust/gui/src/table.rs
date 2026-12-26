//! The files of an archive, sorted and filtered. An archive can hold a million of them, so
//! everything slow happens once in `new`, away from the window.

use std::cmp::Reverse;

use bitweave::files::printable;
use bitweave::folder::{Entry, Kind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Name,
    Size,
    Changed,
    Kind,
}

pub struct Row {
    /// As in the archive. Never show it.
    pub entry: Entry,
    pub shown: String,
    lower: String,
}

pub struct Table {
    /// Sorted by name, so that the index of a row also orders names.
    rows: Vec<Row>,
    /// The rows to show, in order.
    order: Vec<u32>,
    filter: String,
    column: Column,
    down: bool,
    selected: Option<u32>,
}

impl Table {
    pub fn new(entries: Vec<Entry>) -> Table {
        let mut rows: Vec<Row> = entries
            .into_iter()
            .map(|entry| {
                let shown = printable(&entry.name);
                let lower = shown.to_lowercase();
                Row {
                    entry,
                    shown,
                    lower,
                }
            })
            .collect();
        rows.sort_by(|a, b| (&a.lower, &a.shown).cmp(&(&b.lower, &b.shown)));
        Table {
            order: (0..rows.len() as u32).collect(), // the format allows about a million
            rows,
            filter: String::new(),
            column: Column::Name,
            down: false,
            selected: None,
        }
    }

    /// All files, also those that the filter hides.
    pub fn total(&self) -> usize {
        self.rows.len()
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    pub fn row(&self, i: usize) -> &Row {
        &self.rows[self.order[i] as usize]
    }

    /// For an archive of a single file.
    pub fn first_name(&self) -> &str {
        self.rows.first().map_or("", |row| &row.entry.name)
    }

    pub fn sorting(&self) -> (Column, bool) {
        (self.column, self.down)
    }

    /// A second time turns the order around.
    pub fn sort(&mut self, column: Column) {
        self.down = column == self.column && !self.down;
        self.column = column;
        self.arrange();
    }

    pub fn filter(&mut self, text: &str) {
        let text = text.trim().to_lowercase();
        if text != self.filter {
            self.filter = text;
            self.arrange();
        }
    }

    fn arrange(&mut self) {
        let rows = &self.rows;
        self.order.clear();
        self.order.extend(
            (0..rows.len() as u32).filter(|&i| rows[i as usize].lower.contains(&self.filter)),
        );
        let key = |i: u32| {
            let entry = &rows[i as usize].entry;
            match self.column {
                Column::Name => 0,
                Column::Size => i128::from(entry.size),
                Column::Changed => i128::from(entry.modified),
                Column::Kind => entry.kind as i128,
            }
        };
        match (self.column, self.down) {
            (Column::Name, false) => {}
            (Column::Name, true) => self.order.reverse(),
            (_, false) => self.order.sort_unstable_by_key(|&i| (key(i), i)),
            (_, true) => self.order.sort_unstable_by_key(|&i| (Reverse(key(i)), i)),
        }
        if self.position().is_none() {
            self.selected = None;
        }
    }

    pub fn select(&mut self, i: usize) {
        self.selected = self.order.get(i).copied();
    }

    pub fn is_selected(&self, i: usize) -> bool {
        self.selected == Some(self.order[i])
    }

    /// Where the selected row is now.
    pub fn position(&self) -> Option<usize> {
        let selected = self.selected?;
        self.order.iter().position(|&i| i == selected)
    }

    /// The selected row, if it can be taken out as a file.
    pub fn selected_file(&self) -> Option<&Entry> {
        let entry = &self.rows[self.selected? as usize].entry;
        (entry.kind != Kind::EmptyFolder).then_some(entry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, size: u64, modified: i64) -> Entry {
        let kind = Kind::File;
        Entry {
            name: name.into(),
            kind,
            modified,
            size,
        }
    }

    fn names(table: &Table) -> Vec<&str> {
        let rows = (0..table.len()).map(|i| table.row(i).shown.as_str());
        rows.collect()
    }

    #[test]
    fn sorted_and_filtered() {
        let mut table = Table::new(vec![
            entry("b", 5, -1),
            entry("A", 5, 3),
            entry("c/Ä", 1, 2),
        ]);
        assert_eq!(names(&table), ["A", "b", "c/Ä"]);
        table.sort(Column::Name);
        assert_eq!(names(&table), ["c/Ä", "b", "A"]);
        table.sort(Column::Size);
        assert_eq!(names(&table), ["c/Ä", "A", "b"]);
        table.sort(Column::Size);
        assert_eq!(names(&table), ["A", "b", "c/Ä"]); // equal ones stay sorted by name
        table.sort(Column::Changed);
        assert_eq!(names(&table), ["b", "c/Ä", "A"]);

        table.select(1);
        table.sort(Column::Name);
        assert_eq!(table.position(), Some(2));
        table.filter(" ä");
        assert_eq!(names(&table), ["c/Ä"]);
        assert_eq!(table.selected_file().unwrap().name, "c/Ä");
        table.filter("b");
        assert!(table.selected_file().is_none()); // hidden rows are not selected
        table.filter("no such name");
        assert!(table.is_empty() && table.total() == 3);
    }

    #[test]
    fn names_are_shown_safely() {
        let mut table = Table::new(vec![entry("a\u{202e}fdp.exe", 0, 0)]);
        assert_eq!(names(&table), ["a\\u{202e}fdp.exe"]);
        table.select(0);
        assert_eq!(table.selected_file().unwrap().name, "a\u{202e}fdp.exe");
    }

    #[test]
    fn a_folder_is_no_file() {
        let mut folder = entry("empty", 0, 0);
        folder.kind = Kind::EmptyFolder;
        let mut table = Table::new(vec![folder]);
        table.select(0);
        assert!(table.is_selected(0) && table.selected_file().is_none());
    }
}
