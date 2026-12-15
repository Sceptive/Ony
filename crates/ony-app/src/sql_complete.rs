// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Name completion in a database tab's query editor: databases, schemas, tables, views and
//! columns, and after a `.` what is inside the name before it (`shop.` the tables of `shop`,
//! `o.` the columns of the table `FROM orders o` names).
//!
//! The SQL is not parsed. A small lexer finds the statement around the caret, the dotted name
//! being typed, and the tables after `FROM`, `JOIN`, `UPDATE` and `INTO` with their aliases;
//! strings and comments are skipped, and inside one nothing is offered. The names come from
//! the session, asked the first time they are needed and kept for the tab (see [`Catalog`]).

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use anyhow::Result;
use gpui_kit::component::input::{CompletionProvider, Rope, RopeExt};
use gpui_kit::{App, Task, Window};
use lsp_types::{
    CompletionContext, CompletionItem, CompletionItemKind, CompletionResponse, CompletionTextEdit, Range as LspRange,
    TextEdit,
};
use ony_db::{Engine, Lookup, Object, ObjectKind};

/// The most names the menu lists.
const MAX_ITEMS: usize = 200;

// --- Reading the text ---

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    /// A name or a keyword, without its quotes.
    Word {
        text: String,
        quoted: bool,
        at: Range<usize>,
    },
    Dot(usize),
    Comma,
    Semicolon(usize),
    Open,
    Close,
    Other,
}

/// The tokens of `text`, and the byte ranges of its strings and comments.
fn lex(text: &str) -> (Vec<Tok>, Vec<Range<usize>>) {
    let b = text.as_bytes();
    let mut toks = Vec::new();
    let mut skipped = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let start = i;
        match c {
            b' ' | b'\t' | b'\r' | b'\n' => i += 1,
            b'-' if b.get(i + 1) == Some(&b'-') => {
                i = text[i..].find('\n').map_or(b.len(), |n| i + n);
                skipped.push(start..i);
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i = text[i + 2..].find("*/").map_or(b.len(), |n| i + 2 + n + 2);
                skipped.push(start..i);
            }
            b'\'' => {
                i += 1;
                loop {
                    match b.get(i) {
                        None => break,
                        Some(b'\'') if b.get(i + 1) == Some(&b'\'') => i += 2,
                        Some(b'\'') => {
                            i += 1;
                            break;
                        }
                        Some(_) => i += 1,
                    }
                }
                skipped.push(start..i);
            }
            b'"' | b'`' | b'[' => {
                let close = if c == b'[' { b']' } else { c };
                let end = text[i + 1..].find(close as char).map_or(b.len(), |n| i + 1 + n);
                toks.push(Tok::Word {
                    text: text[i + 1..end].to_owned(),
                    quoted: true,
                    at: start..(end + 1).min(b.len()),
                });
                i = (end + 1).min(b.len());
            }
            b'.' => {
                toks.push(Tok::Dot(i));
                i += 1;
            }
            b',' => {
                toks.push(Tok::Comma);
                i += 1;
            }
            b';' => {
                toks.push(Tok::Semicolon(i));
                i += 1;
            }
            b'(' | b')' => {
                toks.push(if c == b'(' { Tok::Open } else { Tok::Close });
                i += 1;
            }
            _ if word_byte(c) => {
                while i < b.len() && word_byte(b[i]) {
                    i += 1;
                }
                toks.push(Tok::Word { text: text[start..i].to_owned(), quoted: false, at: start..i });
            }
            _ => {
                // One character, whole: a byte of a multi-byte one would cut it.
                i += text[i..].chars().next().map_or(1, char::len_utf8);
                toks.push(Tok::Other);
            }
        }
    }
    (toks, skipped)
}

/// Letters (of any script), digits, `_`, `$` and `#`, as names are written unquoted.
fn word_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'$' || c == b'#' || c >= 0x80
}

/// What is being typed at the caret.
#[derive(Debug, PartialEq)]
pub struct Spot {
    /// Where the name being typed starts; the completion replaces from here to the caret.
    pub start: usize,
    /// The names before it, each followed by a dot: `shop.orders.cu` has `shop`, `orders`.
    pub path: Vec<String>,
    /// What has been typed of the name.
    pub prefix: String,
}

/// A table named by the statement, and what it is called there.
#[derive(Debug, PartialEq)]
pub struct TableRef {
    pub parts: Vec<String>,
    pub alias: Option<String>,
}

/// The name being typed at `offset` and the tables of the statement around it; None inside a
/// string or a comment.
pub fn read(text: &str, offset: usize) -> Option<(Spot, Vec<TableRef>)> {
    let offset = offset.min(text.len());
    let (toks, skipped) = lex(text);
    if skipped.iter().any(|r| r.start < offset && (offset < r.end || (r.end == text.len() && offset == r.end))) {
        // A line comment ends at its newline, where the caret is still in it.
        return None;
    }
    if skipped.iter().any(|r| r.start < offset && offset == r.end && text[r.clone()].starts_with("--")) {
        return None;
    }
    // The statement: between the semicolons around the caret.
    let from = toks.iter().rposition(|t| matches!(t, Tok::Semicolon(at) if *at < offset)).map_or(0, |i| i + 1);
    let to = toks[from..].iter().position(|t| matches!(t, Tok::Semicolon(_))).map_or(toks.len(), |i| from + i);
    let statement = &toks[from..to];
    // The tokens before the caret, the last of which may be the name being typed.
    let before: Vec<&Tok> = statement
        .iter()
        .take_while(|t| match t {
            Tok::Word { at, .. } => at.start < offset,
            Tok::Dot(at) => *at < offset,
            _ => true,
        })
        .collect();
    let mut k = before.len();
    let (start, prefix) = match before.last() {
        Some(Tok::Word { text: w, at, quoted }) if at.end >= offset => {
            k -= 1;
            // Of a quoted name, what is between its opening quote and the caret.
            let typed = if *quoted { text.get(at.start + 1..offset).unwrap_or("") } else { &w[..offset - at.start] };
            (at.start, typed.to_owned())
        }
        _ => (offset, String::new()),
    };
    let mut path = Vec::new();
    let mut end = if k == before.len() { offset } else { start };
    while k >= 2 {
        match (before[k - 2], before[k - 1]) {
            (Tok::Word { text: w, at, .. }, Tok::Dot(dot)) if *dot + 1 == end && at.end == *dot => {
                path.insert(0, w.clone());
                end = at.start;
                k -= 2;
            }
            _ => break,
        }
    }
    Some((Spot { start, path, prefix }, table_refs(statement)))
}

/// Words after which a name is not an alias.
const NOT_ALIAS: &[&str] = &[
    "where",
    "join",
    "inner",
    "left",
    "right",
    "full",
    "outer",
    "cross",
    "natural",
    "on",
    "using",
    "group",
    "order",
    "having",
    "limit",
    "offset",
    "fetch",
    "union",
    "except",
    "intersect",
    "minus",
    "set",
    "values",
    "select",
    "returning",
    "window",
    "with",
    "for",
    "lateral",
    "default",
    "output",
    "when",
    "partition",
    "into",
    "from",
];

/// Words that end a `FROM` list, after which a comma is no longer another table.
const ENDS_FROM: &[&str] = &[
    "where",
    "group",
    "order",
    "having",
    "limit",
    "offset",
    "fetch",
    "union",
    "except",
    "intersect",
    "minus",
    "window",
    "returning",
    "set",
    "values",
    "select",
    "for",
];

/// The tables after `FROM` and the commas of its list, `JOIN`, `UPDATE` and `INTO`, in
/// subqueries too.
fn table_refs(toks: &[Tok]) -> Vec<TableRef> {
    let mut refs = Vec::new();
    // For each depth of parentheses, whether a comma there goes on with a `FROM` list.
    let mut in_from = vec![false];
    let mut i = 0;
    while i < toks.len() {
        match &toks[i] {
            Tok::Open => in_from.push(false),
            Tok::Close if in_from.len() > 1 => {
                in_from.pop();
            }
            Tok::Comma if in_from.last() == Some(&true) => {
                if let Some((r, next)) = table_ref(toks, i + 1) {
                    refs.push(r);
                    i = next;
                    continue;
                }
            }
            Tok::Word { text, quoted: false, .. } => {
                let w = text.to_ascii_lowercase();
                if ENDS_FROM.contains(&w.as_str()) {
                    *in_from.last_mut().unwrap_or(&mut false) = false;
                }
                if ["from", "join", "update", "into"].contains(&w.as_str()) {
                    if w == "from" {
                        *in_from.last_mut().unwrap_or(&mut false) = true;
                    }
                    if let Some((r, next)) = table_ref(toks, i + 1) {
                        refs.push(r);
                        i = next;
                        continue;
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    refs
}

/// A dotted name at `i` and its alias, and the token after them.
fn table_ref(toks: &[Tok], mut i: usize) -> Option<(TableRef, usize)> {
    let word = |i: usize| match toks.get(i) {
        Some(Tok::Word { text, quoted, .. }) => Some((text.as_str(), *quoted)),
        _ => None,
    };
    let mut parts = Vec::new();
    while let Some((w, _)) = word(i) {
        parts.push(w.to_owned());
        if matches!(toks.get(i + 1), Some(Tok::Dot(_))) {
            i += 2;
        } else {
            i += 1;
            break;
        }
    }
    if parts.is_empty() {
        return None;
    }
    if matches!(word(i), Some((w, false)) if w.eq_ignore_ascii_case("as")) {
        i += 1;
    }
    let alias = match word(i) {
        Some((w, quoted)) if quoted || !NOT_ALIAS.iter().any(|k| w.eq_ignore_ascii_case(k)) => {
            i += 1;
            Some(w.to_owned())
        }
        _ => None,
    };
    Some((TableRef { parts, alias }, i))
}

// --- The names ---

/// The session's names, as far as they have been asked for. Shared by a tab's query editors;
/// the tab replaces it when it connects again.
pub struct Catalog {
    lookup: Lookup,
    databases: Option<Vec<String>>,
    schemas: HashMap<String, Vec<String>>,
    objects: HashMap<(String, String), Vec<Object>>,
    columns: HashMap<(String, String, String), Vec<String>>,
}

pub type SharedCatalog = Rc<RefCell<Option<Catalog>>>;

impl Catalog {
    pub fn new(lookup: Lookup) -> Catalog {
        Catalog { lookup, databases: None, schemas: HashMap::new(), objects: HashMap::new(), columns: HashMap::new() }
    }
}

// Each asks the session once; a failure counts as nothing there, and is not asked again
// until the tab connects anew.

async fn databases(cat: &SharedCatalog) -> Vec<String> {
    let rx = {
        let c = cat.borrow();
        let Some(c) = c.as_ref() else { return Vec::new() };
        if let Some(d) = &c.databases {
            return d.clone();
        }
        c.lookup.databases()
    };
    let got = rx.await.ok().and_then(Result::ok).unwrap_or_default();
    if let Some(c) = cat.borrow_mut().as_mut() {
        c.databases = Some(got.clone());
    }
    got
}

async fn schemas(cat: &SharedCatalog, db: &str) -> Vec<String> {
    let rx = {
        let c = cat.borrow();
        let Some(c) = c.as_ref() else { return Vec::new() };
        if let Some(s) = c.schemas.get(db) {
            return s.clone();
        }
        c.lookup.schemas(db)
    };
    let got = rx.await.ok().and_then(Result::ok).unwrap_or_default();
    if let Some(c) = cat.borrow_mut().as_mut() {
        c.schemas.insert(db.to_owned(), got.clone());
    }
    got
}

async fn objects(cat: &SharedCatalog, db: &str, schema: &str) -> Vec<Object> {
    let key = (db.to_owned(), schema.to_owned());
    let rx = {
        let c = cat.borrow();
        let Some(c) = c.as_ref() else { return Vec::new() };
        if let Some(o) = c.objects.get(&key) {
            return o.clone();
        }
        c.lookup.objects(db, schema)
    };
    let got = rx.await.ok().and_then(Result::ok).unwrap_or_default();
    if let Some(c) = cat.borrow_mut().as_mut() {
        c.objects.insert(key, got.clone());
    }
    got
}

async fn columns(cat: &SharedCatalog, db: &str, schema: &str, table: &str) -> Vec<String> {
    let key = (db.to_owned(), schema.to_owned(), table.to_owned());
    let rx = {
        let c = cat.borrow();
        let Some(c) = c.as_ref() else { return Vec::new() };
        if let Some(o) = c.columns.get(&key) {
            return o.clone();
        }
        c.lookup.columns(db, schema, table)
    };
    let got = rx.await.ok().and_then(Result::ok).unwrap_or_default();
    if let Some(c) = cat.borrow_mut().as_mut() {
        c.columns.insert(key, got.clone());
    }
    got
}

/// `name` as the list spells it: the same, or else the same but for case.
fn find<'a>(list: impl IntoIterator<Item = &'a str>, name: &str) -> Option<String> {
    let all: Vec<&str> = list.into_iter().collect();
    let found = all.iter().find(|n| **n == name).or_else(|| all.iter().find(|n| n.eq_ignore_ascii_case(name)));
    found.map(|n| (*n).to_owned())
}

/// What a name in the menu is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Column,
    Table,
    View,
    Schema,
    Database,
}

/// Where a query runs, for names without a database or schema in front.
pub struct Place<'a> {
    pub engine: Engine,
    /// The database a run goes to (Oracle: the schema).
    pub database: &'a str,
}

impl Place<'_> {
    /// Where a table without a schema is looked for.
    fn schema(&self) -> &'static str {
        match self.engine {
            Engine::SqlServer => "dbo",
            Engine::Postgres => "public",
            _ => "",
        }
    }

    /// Whether `db.` can name another database in SQL. A PostgreSQL session is in one.
    fn names_databases(&self) -> bool {
        self.engine != Engine::Postgres
    }
}

/// The (database, schema, table) a statement's table stands for, spelled as the catalog
/// spells it; None when the catalog has no such table.
async fn resolve(cat: &SharedCatalog, place: &Place<'_>, parts: &[String]) -> Option<(String, String, String)> {
    let (db, schema, table) = match (place.engine.has_schemas(), parts) {
        (true, [t]) => (place.database.to_owned(), place.schema().to_owned(), t),
        (true, [s, t]) => (place.database.to_owned(), s.clone(), t),
        (true, [d, s, t]) if place.names_databases() => (d.clone(), s.clone(), t),
        (false, [t]) => (place.database.to_owned(), String::new(), t),
        (false, [d, t]) => (d.clone(), String::new(), t),
        _ => return None,
    };
    let db = if db == place.database { db } else { find(databases(cat).await.iter().map(String::as_str), &db)? };
    let schema = if schema.is_empty() || schema == place.schema() {
        schema
    } else {
        find(schemas(cat, &db).await.iter().map(String::as_str), &schema)?
    };
    let objects = objects(cat, &db, &schema).await;
    let table = find(objects.iter().map(|o| o.name.as_str()), table)?;
    Some((db, schema, table))
}

/// The names that fit at `spot`, in the order the menu lists them, before filtering by what
/// has been typed.
pub async fn candidates(cat: &SharedCatalog, place: &Place<'_>, spot: &Spot, refs: &[TableRef]) -> Vec<(String, Kind)> {
    let mut out = Vec::new();
    let tables = |out: &mut Vec<(String, Kind)>, objects: Vec<Object>| {
        out.extend(objects.into_iter().map(|o| {
            let kind = if o.kind == ObjectKind::View { Kind::View } else { Kind::Table };
            (o.name, kind)
        }))
    };
    let has_schemas = place.engine.has_schemas();
    match spot.path.as_slice() {
        [] => {
            for r in refs {
                if let Some((d, s, t)) = resolve(cat, place, &r.parts).await {
                    out.extend(columns(cat, &d, &s, &t).await.into_iter().map(|c| (c, Kind::Column)));
                }
            }
            tables(&mut out, objects(cat, place.database, place.schema()).await);
            if has_schemas {
                out.extend(schemas(cat, place.database).await.into_iter().map(|s| (s, Kind::Schema)));
            }
            if place.names_databases() {
                out.extend(databases(cat).await.into_iter().map(|d| (d, Kind::Database)));
            }
        }
        [a] => {
            // An alias or a table of the statement: its columns.
            let named =
                refs.iter().find(|r| r.alias.as_ref().is_some_and(|x| x.eq_ignore_ascii_case(a))).or_else(|| {
                    refs.iter().find(|r| r.alias.is_none() && r.parts.last().is_some_and(|t| t.eq_ignore_ascii_case(a)))
                });
            let parts = named.map_or_else(|| vec![a.clone()], |r| r.parts.clone());
            if let Some((d, s, t)) = resolve(cat, place, &parts).await {
                out.extend(columns(cat, &d, &s, &t).await.into_iter().map(|c| (c, Kind::Column)));
            }
            // And a schema or a database: what is in it. (The half-typed `FROM other.` is a
            // table of the statement too, so this is asked whatever `a` turned out to be.)
            {
                if has_schemas {
                    let schemas = schemas(cat, place.database).await;
                    if let Some(s) = find(schemas.iter().map(String::as_str), a) {
                        tables(&mut out, objects(cat, place.database, &s).await);
                    }
                    if place.names_databases() {
                        if let Some(d) = find(databases(cat).await.iter().map(String::as_str), a) {
                            let schemas = self::schemas(cat, &d).await;
                            out.extend(schemas.into_iter().map(|s| (s, Kind::Schema)));
                        }
                    }
                } else if let Some(d) = find(databases(cat).await.iter().map(String::as_str), a) {
                    tables(&mut out, objects(cat, &d, "").await);
                }
            }
        }
        [a, b] => {
            if has_schemas && place.names_databases() {
                if let Some(d) = find(databases(cat).await.iter().map(String::as_str), a) {
                    if let Some(s) = find(schemas(cat, &d).await.iter().map(String::as_str), b) {
                        tables(&mut out, objects(cat, &d, &s).await);
                    }
                }
            }
            if let Some((d, s, t)) = resolve(cat, place, spot.path.as_slice()).await {
                out.extend(columns(cat, &d, &s, &t).await.into_iter().map(|c| (c, Kind::Column)));
            }
        }
        path => {
            if let Some((d, s, t)) = resolve(cat, place, path).await {
                out.extend(columns(cat, &d, &s, &t).await.into_iter().map(|c| (c, Kind::Column)));
            }
        }
    }
    out
}

/// The candidates that begin with `prefix`, then those that have it elsewhere, each name once.
pub fn filter(candidates: Vec<(String, Kind)>, prefix: &str) -> Vec<(String, Kind)> {
    let p = prefix.to_lowercase();
    let mut seen = std::collections::HashSet::new();
    let unique: Vec<_> = candidates.into_iter().filter(|(n, _)| seen.insert(n.clone())).collect();
    let (mut first, mut then) = (Vec::new(), Vec::new());
    for (name, kind) in unique {
        let lower = name.to_lowercase();
        if lower.starts_with(&p) {
            first.push((name, kind));
        } else if !p.is_empty() && lower.contains(&p) {
            then.push((name, kind));
        }
    }
    first.extend(then);
    first.truncate(MAX_ITEMS);
    first
}

/// `name` as SQL has to write it: quoted when it is not a plain name, or when the engine
/// would change its case.
pub fn written(engine: Engine, name: &str) -> String {
    let plain = name.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$');
    let folds = match engine {
        Engine::Postgres => name.chars().any(char::is_uppercase),
        Engine::Oracle => name.chars().any(char::is_lowercase),
        _ => false,
    };
    if plain && !folds {
        return name.to_owned();
    }
    match engine {
        Engine::MySql => format!("`{}`", name.replace('`', "``")),
        Engine::SqlServer => format!("[{}]", name.replace(']', "]]")),
        _ => format!("\"{}\"", name.replace('"', "\"\"")),
    }
}

// --- The editor's side ---

/// The query editor's completion: one per editor, the catalog shared by the tab's editors.
pub struct SqlCompletion {
    pub engine: Engine,
    pub catalog: SharedCatalog,
    /// The database a run goes to, as the tab has it when the menu is asked for.
    pub current: Rc<dyn Fn(&App) -> String>,
}

impl CompletionProvider for SqlCompletion {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        _: CompletionContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<CompletionResponse>> {
        let source = text.to_string();
        let Some((spot, refs)) = read(&source, offset) else {
            return Task::ready(Ok(CompletionResponse::Array(Vec::new())));
        };
        let range = LspRange::new(text.offset_to_position(spot.start), text.offset_to_position(offset));
        let catalog = self.catalog.clone();
        let engine = self.engine;
        let database = (self.current)(cx);
        cx.spawn(async move |_| {
            let place = Place { engine, database: &database };
            let found = filter(candidates(&catalog, &place, &spot, &refs).await, &spot.prefix);
            let items = found
                .into_iter()
                .map(|(name, kind)| {
                    let (lsp_kind, detail) = match kind {
                        Kind::Column => (CompletionItemKind::FIELD, "column"),
                        Kind::Table => (CompletionItemKind::STRUCT, "table"),
                        Kind::View => (CompletionItemKind::INTERFACE, "view"),
                        Kind::Schema => (CompletionItemKind::MODULE, "schema"),
                        Kind::Database => (CompletionItemKind::MODULE, "database"),
                    };
                    CompletionItem {
                        text_edit: Some(CompletionTextEdit::Edit(TextEdit::new(range, written(engine, &name)))),
                        // As much of the name is marked as has been typed, when it begins with
                        // that; a name that has it further in is not marked.
                        filter_text: Some(if name.to_lowercase().starts_with(&spot.prefix.to_lowercase()) {
                            spot.prefix.clone()
                        } else {
                            String::new()
                        }),
                        label: name,
                        kind: Some(lsp_kind),
                        detail: Some(detail.to_owned()),
                        ..CompletionItem::default()
                    }
                })
                .collect();
            Ok(CompletionResponse::Array(items))
        })
    }

    fn is_completion_trigger(&self, _: usize, new_text: &str, _: &mut App) -> bool {
        let mut chars = new_text.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) => c == '.' || c == '_' || c.is_alphanumeric(),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(sql: &str) -> (Spot, Vec<TableRef>) {
        let caret = sql.find('|').expect("a caret");
        let text = sql.replacen('|', "", 1);
        read(&text, caret).expect("not in a string or comment")
    }

    fn spot(start: usize, path: &[&str], prefix: &str) -> Spot {
        Spot { start, path: path.iter().map(|s| (*s).to_owned()).collect(), prefix: prefix.to_owned() }
    }

    fn table(parts: &[&str], alias: Option<&str>) -> TableRef {
        TableRef { parts: parts.iter().map(|s| (*s).to_owned()).collect(), alias: alias.map(str::to_owned) }
    }

    #[test]
    fn the_name_being_typed_and_the_names_before_its_dots() {
        assert_eq!(at("SELECT cu|").0, spot(7, &[], "cu"));
        assert_eq!(at("SELECT o.|").0, spot(9, &["o"], ""));
        assert_eq!(at("SELECT o.cu| FROM t").0, spot(9, &["o"], "cu"));
        assert_eq!(at("SELECT * FROM shop.dbo.or|").0, spot(23, &["shop", "dbo"], "or"));
        assert_eq!(at("SELECT [my db].sales.|").0, spot(21, &["my db", "sales"], ""));
        assert_eq!(at("SELECT \"Big T\".\"Na|").0, spot(15, &["Big T"], "Na"));
        // Typing in the middle of a name completes what is before the caret.
        assert_eq!(at("SELECT cu|stomer").0, spot(7, &[], "cu"));
        // Space breaks a path: `o . x` is not written, and `a b.` is `b.`.
        assert_eq!(at("SELECT a b.|").0, spot(11, &["b"], ""));
        assert_eq!(at("SELECT |").0, spot(7, &[], ""));
        assert_eq!(at("SELECT Łó|").0, spot(7, &[], "Łó"));
    }

    #[test]
    fn nothing_is_offered_in_strings_and_comments() {
        let none = |sql: &str| {
            let caret = sql.find('|').unwrap();
            read(&sql.replacen('|', "", 1), caret).is_none()
        };
        assert!(none("SELECT 'a.b|"));
        assert!(none("SELECT 'it''s o.|'"));
        assert!(none("SELECT 1 -- o.|"));
        assert!(none("SELECT 1 -- o.|\nFROM t"));
        assert!(none("SELECT /* o.| */ 1"));
        assert!(!none("SELECT 'x' || o.|"));
        assert!(!none("SELECT 1 -- note\nFROM o.|"));
        assert!(!none("SELECT /* note */ o.|"));
    }

    #[test]
    fn the_statements_tables_and_their_aliases() {
        assert_eq!(
            at("SELECT o.| FROM shop.orders AS o, items JOIN customers c ON c.id = o.cust").1,
            vec![table(&["shop", "orders"], Some("o")), table(&["items"], None), table(&["customers"], Some("c"))]
        );
        assert_eq!(at("UPDATE orders SET x = | WHERE y").1, vec![table(&["orders"], None)]);
        assert_eq!(at("INSERT INTO [dbo].[t] (|").1, vec![table(&["dbo", "t"], None)]);
        assert_eq!(at("SELECT * FROM t WHERE |").1, vec![table(&["t"], None)]);
        assert_eq!(at("SELECT * FROM t LEFT JOIN u ON |").1, vec![table(&["t"], None), table(&["u"], None)]);
        // Only the statement the caret is in.
        assert_eq!(at("SELECT * FROM a; SELECT | FROM b; SELECT * FROM c").1, vec![table(&["b"], None)]);
        assert_eq!(
            at("SELECT o.| FROM orders o JOIN customers c ON c.id = o.cust, items").1,
            vec![table(&["orders"], Some("o")), table(&["customers"], Some("c")), table(&["items"], None)]
        );
        assert_eq!(
            at("SELECT * FROM (SELECT a, b FROM inner_t) x, t |").1,
            vec![table(&["inner_t"], None), table(&["t"], None)]
        );
        // A comma after the list has ended is no table.
        assert_eq!(at("SELECT * FROM t ORDER BY a, b|").1, vec![table(&["t"], None)]);
    }

    #[test]
    fn matches_that_begin_with_what_is_typed_come_first() {
        let list = vec![
            ("total".to_owned(), Kind::Column),
            ("Customer".to_owned(), Kind::Column),
            ("customers".to_owned(), Kind::Table),
            ("Customer".to_owned(), Kind::Table),
            ("order_customer".to_owned(), Kind::Table),
        ];
        assert_eq!(
            filter(list.clone(), "cus"),
            vec![
                ("Customer".to_owned(), Kind::Column),
                ("customers".to_owned(), Kind::Table),
                ("order_customer".to_owned(), Kind::Table),
            ]
        );
        assert_eq!(filter(list, "").len(), 4);
    }

    /// A SQLite session with `orders` and a view in `main`, and `other` attached with `items`.
    fn sqlite_catalog() -> (SharedCatalog, ony_db::Connection, Vec<std::path::PathBuf>) {
        use futures::executor::block_on;
        let stamp = format!("{}-{:?}", std::process::id(), std::time::SystemTime::now());
        let dir = std::env::temp_dir();
        let files: Vec<_> = ["main", "other"]
            .iter()
            .map(|n| dir.join(format!("ony-complete-{n}-{}.sqlite", stamp.replace([' ', ':', '.'], "-"))))
            .collect();
        for f in &files {
            std::fs::write(f, b"").unwrap();
        }
        let target = ony_db::Target {
            engine: Some(Engine::Sqlite),
            database: files[0].to_string_lossy().into_owned(),
            ..ony_db::Target::default()
        };
        let conn = block_on(ony_db::Connection::open(target)).unwrap().unwrap();
        let setup = format!(
            "CREATE TABLE orders (id INTEGER, customer TEXT, total REAL);
             CREATE VIEW big_orders AS SELECT id, total FROM orders;
             ATTACH '{}' AS other;
             CREATE TABLE other.items (sku TEXT, \"Unit Price\" REAL);",
            files[1].display()
        );
        let events = block_on(futures::StreamExt::collect::<Vec<_>>(conn.run(ony_db::Run {
            sql: setup,
            database: String::new(),
            limit: 10,
        })));
        assert!(matches!(events.last(), Some(ony_db::Event::Done { .. })), "{events:?}");
        let cat: SharedCatalog = Rc::new(RefCell::new(Some(Catalog::new(conn.lookup()))));
        (cat, conn, files)
    }

    #[test]
    fn names_come_from_the_session_for_where_the_caret_is() {
        use futures::executor::block_on;
        let (cat, _conn, files) = sqlite_catalog();
        let place = Place { engine: Engine::Sqlite, database: "main" };
        let names = |sql: &str| {
            let (spot, refs) = at(sql);
            filter(block_on(candidates(&cat, &place, &spot, &refs)), &spot.prefix)
        };
        let named = |list: Vec<(String, Kind)>| list.into_iter().map(|(n, _)| n).collect::<Vec<_>>();
        let col = |n: &str| (n.to_owned(), Kind::Column);
        // The columns of the statement's tables come first, then tables and databases.
        assert_eq!(
            names("SELECT | FROM orders"),
            vec![
                col("id"),
                col("customer"),
                col("total"),
                ("big_orders".to_owned(), Kind::View),
                ("orders".to_owned(), Kind::Table),
                ("main".to_owned(), Kind::Database),
                ("other".to_owned(), Kind::Database),
            ]
        );
        assert_eq!(named(names("SELECT cu| FROM orders")), ["customer"]);
        assert_eq!(named(names("SELECT o.| FROM orders AS o")), ["id", "customer", "total"]);
        assert_eq!(named(names("SELECT B.t| FROM Big_Orders b")), ["total"]);
        // A table the statement does not name yet is still known by its name.
        assert_eq!(named(names("SELECT orders.c|")), ["customer"]);
        assert_eq!(named(names("SELECT * FROM other.|")), ["items"]);
        assert_eq!(named(names("SELECT other.items.| FROM other.items")), ["sku", "Unit Price"]);
        assert_eq!(named(names("SELECT i.| FROM other.items i")), ["sku", "Unit Price"]);
        assert_eq!(named(names("SELECT nothing.|")), Vec::<String>::new());
        // What the session was asked is kept: the second time asks nothing.
        drop(_conn);
        assert_eq!(named(names("SELECT o.| FROM orders o")), ["id", "customer", "total"]);
        for f in files {
            let _ = std::fs::remove_file(f);
        }
    }

    #[test]
    fn names_are_quoted_where_the_engine_needs_it() {
        assert_eq!(written(Engine::Postgres, "orders"), "orders");
        assert_eq!(written(Engine::Postgres, "Customers"), "\"Customers\"");
        assert_eq!(written(Engine::Oracle, "ONY_ITEMS"), "ONY_ITEMS");
        assert_eq!(written(Engine::Oracle, "mixed"), "\"mixed\"");
        assert_eq!(written(Engine::MySql, "my table"), "`my table`");
        assert_eq!(written(Engine::SqlServer, "Order Details"), "[Order Details]");
        assert_eq!(written(Engine::SqlServer, "Customers"), "Customers");
        assert_eq!(written(Engine::Sqlite, "2nd"), "\"2nd\"");
    }
}
