// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! What a pane of the file manager shows: a folder's entries in order, the cursor, and the
//! entries that are marked. No GPUI here, so the rules are tested as they are.

use std::cmp::Ordering;
use std::collections::HashSet;

use ony_sftp::{Entry, Kind, Name};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Column {
    Name,
    Size,
    Modified,
}

/// A row as drawn.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Row<'a> {
    /// `..`, the folder above.
    Up,
    Entry(&'a Entry),
}

/// The entries something is done to: how many, and the bytes of the files among them.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Totals {
    pub count: usize,
    pub bytes: u64,
}

pub struct List {
    entries: Vec<Entry>,
    /// Indexes into `entries`, as shown.
    shown: Vec<usize>,
    /// Whether there is a folder above.
    up: bool,
    pub cursor: usize,
    marked: HashSet<Name>,
    pub sort: Column,
    pub descending: bool,
    /// Whether names that start with a dot are shown.
    pub hidden: bool,
    /// How many entries there were when they were last put in order.
    arranged: usize,
}

impl List {
    pub fn new(up: bool, sort: Column, descending: bool, hidden: bool) -> List {
        List {
            entries: Vec::new(),
            shown: Vec::new(),
            up,
            cursor: 0,
            marked: HashSet::new(),
            sort,
            descending,
            hidden,
            arranged: 0,
        }
    }

    /// Adds what was read. A long folder is put in order each time it has doubled and at the
    /// end, not for every hundred names. Whether it was.
    pub fn add(&mut self, more: Vec<Entry>) -> bool {
        self.entries.extend(more);
        let now = self.arranged == 0 || self.entries.len() >= self.arranged * 2;
        if now {
            self.arrange();
        }
        now
    }

    /// Puts the entries in order: folders first, then by the column, names deciding between
    /// equals. The cursor stays on its entry.
    pub fn arrange(&mut self) {
        let at = self.name_at(self.cursor).cloned();
        let hidden = self.hidden;
        let mut keyed: Vec<(usize, String)> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| hidden || !e.name.bytes().starts_with(b"."))
            .map(|(i, e)| (i, e.name.display().to_lowercase()))
            .collect();
        let (entries, sort, descending) = (&self.entries, self.sort, self.descending);
        keyed.sort_by(|(a, a_name), (b, b_name)| {
            let (x, y) = (&entries[*a], &entries[*b]);
            let order = match sort {
                Column::Name => Ordering::Equal,
                Column::Size => x.size.cmp(&y.size),
                Column::Modified => x.modified.cmp(&y.modified),
            };
            // Two names can differ only in case; the bytes then keep their order the same.
            let order = order.then_with(|| a_name.cmp(b_name)).then_with(|| x.name.cmp(&y.name));
            let folders = (y.kind == Kind::Folder).cmp(&(x.kind == Kind::Folder));
            folders.then(if descending { order.reverse() } else { order })
        });
        self.shown = keyed.into_iter().map(|(i, _)| i).collect();
        self.arranged = self.entries.len();
        // What is not shown is not acted on either.
        let shown: HashSet<&Name> = self.shown.iter().map(|i| &self.entries[*i].name).collect();
        self.marked.retain(|n| shown.contains(n));
        match at {
            Some(name) if self.go_to(&name) => {}
            _ => self.cursor = self.cursor.min(self.len().saturating_sub(1)),
        }
    }

    pub fn len(&self) -> usize {
        self.shown.len() + usize::from(self.up)
    }

    /// The entries shown, without `..`.
    pub fn count(&self) -> usize {
        self.shown.len()
    }

    /// The entries left out for their dot.
    pub fn left_out(&self) -> usize {
        self.arranged - self.shown.len()
    }

    pub fn row(&self, ix: usize) -> Option<Row<'_>> {
        if self.up && ix == 0 {
            return Some(Row::Up);
        }
        self.entry_at(ix).map(Row::Entry)
    }

    pub fn entry_at(&self, ix: usize) -> Option<&Entry> {
        let i = ix.checked_sub(usize::from(self.up))?;
        self.shown.get(i).map(|i| &self.entries[*i])
    }

    fn name_at(&self, ix: usize) -> Option<&Name> {
        self.entry_at(ix).map(|e| &e.name)
    }

    /// Puts the cursor on an entry. False when it is not shown.
    pub fn go_to(&mut self, name: &Name) -> bool {
        let found = self.shown.iter().position(|i| self.entries[*i].name == *name);
        if let Some(i) = found {
            self.cursor = i + usize::from(self.up);
        }
        found.is_some()
    }

    /// Moves the cursor, as far as there are rows.
    pub fn move_by(&mut self, by: isize) {
        self.cursor = self.cursor.saturating_add_signed(by).min(self.len().saturating_sub(1));
    }

    pub fn is_marked(&self, name: &Name) -> bool {
        self.marked.contains(name)
    }

    /// Marks the entry at a row, or takes its mark away. `..` cannot be marked.
    pub fn toggle(&mut self, ix: usize) {
        if let Some(name) = self.name_at(ix).cloned() {
            if !self.marked.remove(&name) {
                self.marked.insert(name);
            }
        }
    }

    /// Marks every entry from the cursor to a row, and moves the cursor there.
    pub fn mark_to(&mut self, ix: usize) {
        for i in self.cursor.min(ix)..=self.cursor.max(ix) {
            if let Some(name) = self.name_at(i).cloned() {
                self.marked.insert(name);
            }
        }
        self.cursor = ix;
    }

    pub fn mark_matching(&mut self, pattern: &str, on: bool) {
        for i in &self.shown {
            let name = &self.entries[*i].name;
            if matches(pattern, &name.display()) {
                if on {
                    self.marked.insert(name.clone());
                } else {
                    self.marked.remove(name);
                }
            }
        }
    }

    pub fn invert(&mut self) {
        let all = self.shown.iter().map(|i| self.entries[*i].name.clone());
        self.marked = all.filter(|n| !self.marked.contains(n)).collect();
    }

    pub fn unmark_all(&mut self) {
        self.marked.clear();
    }

    /// Marks as another reading of the same folder had them, where they are still there.
    pub fn keep_marks(&mut self, old: &List) {
        self.marked = old.marked.clone();
    }

    /// What a command is for: the marked entries, or the one under the cursor.
    pub fn chosen(&self) -> Vec<&Entry> {
        if self.marked.is_empty() {
            return self.entry_at(self.cursor).into_iter().collect();
        }
        self.shown.iter().map(|i| &self.entries[*i]).filter(|e| self.marked.contains(&e.name)).collect()
    }

    pub fn marked_totals(&self) -> Totals {
        if self.marked.is_empty() {
            return Totals::default();
        }
        let chosen = self.chosen();
        let bytes = chosen.iter().filter(|e| e.kind == Kind::File).map(|e| e.size).sum();
        Totals { count: chosen.len(), bytes }
    }

    /// Puts the cursor on the first name, from the cursor on and round, that starts with
    /// what was typed. False, and nothing moves, when none does.
    pub fn seek(&mut self, typed: &str) -> bool {
        let typed = typed.to_lowercase();
        let n = self.len();
        let found = (0..n)
            .map(|i| (self.cursor + i) % n)
            .find(|ix| self.name_at(*ix).is_some_and(|name| name.display().to_lowercase().starts_with(&typed)));
        if let Some(ix) = found {
            self.cursor = ix;
        }
        found.is_some()
    }
}

/// Whether a name is what a pattern describes: `*` is anything, `?` one character, case is
/// ignored, and several patterns may be given with `;` between them.
pub fn matches(pattern: &str, name: &str) -> bool {
    let name: Vec<char> = name.to_lowercase().chars().collect();
    pattern.split(';').map(str::trim).filter(|p| !p.is_empty()).any(|p| {
        let p: Vec<char> = p.to_lowercase().chars().collect();
        one(&p, &name)
    })
}

/// Without recursion, so that a pattern of many stars takes no time: after a mismatch the
/// last star takes one character more.
fn one(pattern: &[char], name: &[char]) -> bool {
    let (mut p, mut n) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p, n));
                p += 1;
            }
            Some(c) if *c == '?' || *c == name[n] => {
                p += 1;
                n += 1;
            }
            _ => match star {
                Some((at, taken)) => {
                    star = Some((at, taken + 1));
                    p = at + 1;
                    n = taken + 1;
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

/// A size as a person reads it: `68`, `4.1 K`, `3.0 M`.
pub fn size(bytes: u64) -> String {
    if bytes < 1000 {
        return bytes.to_string();
    }
    let mut value = bytes as f64;
    for unit in ["K", "M", "G", "T"] {
        value /= 1024.;
        if value < 999.95 {
            return format!("{value:.1} {unit}");
        }
    }
    format!("{:.1} P", value / 1024.)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, kind: Kind, size: u64, modified: i64) -> Entry {
        Entry { name: Name::new(name).unwrap(), kind, size, modified: Some(modified), mode: None }
    }

    fn list() -> List {
        let mut l = List::new(true, Column::Name, false, false);
        l.add(vec![
            entry("b.txt", Kind::File, 10, 3),
            entry("Assets", Kind::Folder, 4096, 1),
            entry("a.TXT", Kind::File, 30, 2),
            entry(".profile", Kind::File, 5, 9),
            entry("zoo", Kind::Folder, 0, 8),
            entry("C.md", Kind::File, 20, 1),
        ]);
        l
    }

    fn names(l: &List) -> Vec<String> {
        (0..l.len()).filter_map(|i| l.entry_at(i)).map(|e| e.name.display()).collect()
    }

    #[test]
    fn folders_come_first_and_each_column_sorts() {
        let mut l = list();
        assert_eq!(l.row(0), Some(Row::Up));
        assert_eq!(names(&l), ["Assets", "zoo", "a.TXT", "b.txt", "C.md"]);
        assert_eq!(l.left_out(), 1);
        for (sort, descending, files) in [
            (Column::Name, true, ["C.md", "b.txt", "a.TXT"]),
            (Column::Size, false, ["b.txt", "C.md", "a.TXT"]),
            (Column::Modified, true, ["b.txt", "a.TXT", "C.md"]),
        ] {
            (l.sort, l.descending) = (sort, descending);
            l.arrange();
            assert_eq!(names(&l)[2..], files, "{sort:?}");
            assert!(names(&l)[..2].contains(&"zoo".to_owned()));
        }
        l.hidden = true;
        l.arrange();
        assert_eq!((l.count(), l.left_out()), (6, 0));
    }

    #[test]
    fn the_cursor_stays_on_its_entry_and_on_the_list() {
        let mut l = list();
        assert!(l.go_to(&Name::new("b.txt").unwrap()));
        l.descending = true;
        l.arrange();
        assert_eq!(l.entry_at(l.cursor).unwrap().name.display(), "b.txt");
        l.move_by(100);
        assert_eq!(l.cursor, 5);
        l.move_by(-100);
        assert_eq!(l.cursor, 0);
        let mut empty = List::new(false, Column::Name, false, false);
        empty.move_by(1);
        assert_eq!((empty.cursor, empty.len(), empty.seek("a")), (0, 0, false));
    }

    #[test]
    fn marks_are_what_a_command_is_for_or_else_the_cursor() {
        let mut l = list();
        assert!(l.chosen().is_empty(), "`..` is nothing to act on");
        l.toggle(0);
        assert_eq!(l.marked_totals(), Totals::default());
        l.cursor = 3;
        assert_eq!(l.chosen()[0].name.display(), "a.TXT");
        l.mark_matching("*.txt", true);
        l.toggle(1);
        assert_eq!(l.marked_totals(), Totals { count: 3, bytes: 40 });
        l.mark_matching("b*", false);
        assert_eq!(l.chosen().len(), 2);
        l.invert();
        assert_eq!(l.chosen().iter().map(|e| e.name.display()).collect::<Vec<_>>(), ["zoo", "b.txt", "C.md"]);
        l.cursor = 1;
        l.mark_to(2);
        assert_eq!(l.chosen().len(), 4);
    }

    #[test]
    fn what_is_hidden_is_not_marked() {
        let mut l = list();
        l.hidden = true;
        l.arrange();
        l.mark_matching("*", true);
        assert_eq!(l.chosen().len(), 6);
        l.hidden = false;
        l.arrange();
        assert_eq!(l.chosen().len(), 5);
    }

    #[test]
    fn typing_goes_to_the_next_name_that_starts_so() {
        let mut l = list();
        assert!(l.seek("a"));
        assert_eq!(l.entry_at(l.cursor).unwrap().name.display(), "Assets");
        assert!(l.seek("a."));
        assert_eq!(l.entry_at(l.cursor).unwrap().name.display(), "a.TXT");
        assert!(!l.seek("a.x"));
        assert_eq!(l.cursor, 3);
    }

    #[test]
    fn patterns() {
        for (p, n, yes) in [
            ("*", "anything", true),
            ("*.txt", "A.TXT", true),
            ("*.txt", "a.txt.gz", false),
            ("?.md", "c.md", true),
            ("?.md", "cc.md", false),
            ("*.md; *.txt", "a.txt", true),
            ("a*b*c", "aXbYbZc", true),
            ("", "a", false),
            ("É*", "été", true),
        ] {
            assert_eq!(matches(p, n), yes, "{p:?} {n:?}");
        }
        assert!(!matches(&"*a".repeat(50), &"a".repeat(49)));
    }

    #[test]
    fn sizes_read_as_people_say_them() {
        for (n, s) in [(0, "0"), (999, "999"), (1000, "1.0 K"), (4198, "4.1 K"), (3 << 20, "3.0 M"), (5 << 40, "5.0 T")]
        {
            assert_eq!(size(n), s);
        }
    }
}
