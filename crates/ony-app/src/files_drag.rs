// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Dragging in the file manager: rows to the other pane or into a folder of either, and files
//! from the system's file manager into a pane. A drag always copies; what is in the way is
//! asked about as after F5.

use std::any::Any;

use ony_sftp::{Item, Work};

use super::*;
use crate::sidebar::DragPreview;

/// Rows on their way. What goes is found at the drop, by name: the list may have been read
/// again since the row was drawn.
pub(super) struct DraggedFiles {
    pane: u64,
    folder: PlacePath,
    name: Name,
}

/// Where in a pane a drop lands.
#[derive(Clone)]
pub(super) enum Landing {
    /// The folder it shows.
    Pane,
    /// One of the folders in it.
    Folder(Name),
    /// The row `..`.
    Up,
}

impl FilesView {
    /// The entries a drag takes: the marked ones when it began on one of them, or that one.
    fn dragged(&self, d: &DraggedFiles) -> Vec<&Entry> {
        let p = &self.panes[self.side(d.pane)];
        if p.folder.as_ref() != Some(&d.folder) {
            return Vec::new();
        }
        if p.list.is_marked(&d.name) {
            return p.list.chosen();
        }
        (0..p.list.len()).filter_map(|i| p.list.entry_at(i)).filter(|e| e.name == d.name).collect()
    }

    fn landing(&self, pane: u64, at: &Landing) -> Option<PlacePath> {
        let (place, folder) = self.panes[self.side(pane)].at_work()?;
        match at {
            Landing::Pane => Some(folder),
            Landing::Folder(name) => place.join(&folder, name).ok(),
            Landing::Up => place.parent(&folder),
        }
    }

    fn can_drop(&self, pane: u64, at: &Landing, value: &dyn Any) -> bool {
        if self.landing(pane, at).is_none() {
            return false;
        }
        let Some(d) = value.downcast_ref::<DraggedFiles>() else { return value.is::<ExternalPaths>() };
        match at {
            // Where they are already.
            Landing::Pane => d.pane != pane,
            // Not into itself.
            Landing::Folder(name) => d.pane != pane || self.dragged(d).iter().all(|e| e.name != *name),
            Landing::Up => true,
        }
    }

    fn drop_rows(&mut self, pane: u64, at: &Landing, d: &DraggedFiles, window: &mut Window, cx: &mut Context<Self>) {
        let (from, to) = (&self.panes[self.side(d.pane)], &self.panes[self.side(pane)]);
        let (Some(place), Some(into)) = (from.place.as_ref(), self.landing(pane, at)) else { return };
        let item = |e: &&Entry| Some(Item { path: place.join(&d.folder, &e.name).ok()?, into: into.clone() });
        let spec = Spec {
            work: Work::Copy,
            from: from.shows,
            to: to.shows,
            from_name: from.name.clone(),
            to_name: to.name.clone(),
            folder: d.folder.clone(),
            items: self.dragged(d).iter().filter_map(item).collect(),
            marked: from.list.is_marked(&d.name),
        };
        self.drop_spec(spec, window, cx);
    }

    /// Files from another program.
    fn drop_paths(
        &mut self,
        pane: u64,
        at: &Landing,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(into) = self.landing(pane, at) else { return };
        let side = self.side(pane);
        self.activate(side, cx);
        let found: Result<Vec<PlacePath>, Error> = paths.paths().iter().map(|p| PlacePath::local(p)).collect();
        let found = match found {
            Ok(found) => found,
            Err(e) => return self.say(side, why(&e), cx),
        };
        let to = &self.panes[side];
        let spec = Spec {
            work: Work::Copy,
            from: Where::Here,
            to: to.shows,
            from_name: t("Ony.Files.Here").into(),
            to_name: to.name.clone(),
            folder: into.clone(),
            items: found.into_iter().map(|path| Item { path, into: into.clone() }).collect(),
            marked: false,
        };
        self.drop_spec(spec, window, cx);
    }

    fn drop_spec(&mut self, spec: Spec, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        if !spec.items.is_empty() {
            self.begin(spec, cx);
        }
    }

    /// Lets an entry's row be dragged.
    pub(super) fn draggable<E: StatefulInteractiveElement>(
        &self,
        row: E,
        pane: u64,
        name: &Name,
        cx: &mut Context<Self>,
    ) -> E {
        let Some(folder) = self.panes[self.side(pane)].folder.clone() else { return row };
        let view = cx.entity().downgrade();
        row.on_drag(DraggedFiles { pane, folder, name: name.clone() }, move |d, _, _, cx| {
            let count = view.upgrade().map_or(0, |v| v.read(cx).dragged(d).len());
            let label = if count > 1 { tf("Ony.Files.Items", &[&count.to_string()]) } else { d.name.display() };
            cx.new(|_| DragPreview(label.into()))
        })
    }

    /// GPUI takes the pointer to be nowhere while the keyboard was used last, and a drag from
    /// another program does not count as the mouse: after typing here, a file dropped from there
    /// would be ignored. So the drag is followed by a movement that does count.
    pub(super) fn wake_pointer(e: &DragMoveEvent<ExternalPaths>, window: &mut Window, cx: &mut App) {
        if window.last_input_was_keyboard() {
            let moved = e.event.clone();
            window.defer(cx, move |window, cx| {
                window.dispatch_event(moved.to_platform_input(), cx);
            });
        }
    }

    /// Lets files be dropped on a part of a pane.
    pub(super) fn droppable<E: StatefulInteractiveElement>(
        &self,
        part: E,
        pane: u64,
        at: Landing,
        cx: &mut Context<Self>,
    ) -> E {
        // A row stands out from the pane around it, which is lit up as well.
        let strength = if matches!(at, Landing::Pane) { 0.4 } else { 1. };
        let view = cx.entity().downgrade();
        let (rows, paths, asked) = (at.clone(), at.clone(), at);
        part.can_drop(move |value, _, cx| view.upgrade().is_some_and(|v| v.read(cx).can_drop(pane, &asked, value)))
            .drag_over::<DraggedFiles>(move |s, _, _, cx| s.bg(cx.theme().drop_target.opacity(strength)))
            .drag_over::<ExternalPaths>(move |s, _, _, cx| s.bg(cx.theme().drop_target.opacity(strength)))
            .on_drop(cx.listener(move |v, d: &DraggedFiles, window, cx| v.drop_rows(pane, &rows, d, window, cx)))
            .on_drop(cx.listener(move |v, d: &ExternalPaths, window, cx| v.drop_paths(pane, &paths, d, window, cx)))
    }
}
