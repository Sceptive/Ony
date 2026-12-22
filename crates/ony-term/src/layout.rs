// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! How the terminals of one tab share its space: a tree whose leaves are panes and whose
//! nodes split a rectangle in two, side by side or one above the other
//! (docs/ONY_TERMINAL_SPLIT_PLAN.md). Without any interface: the window turns it into
//! rectangles and draws a terminal in each.

/// A pane of a tab, unique within it.
pub type PaneId = u64;

/// Where a new pane goes, next to the one split.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Left,
    Right,
    Up,
    Down,
}

impl Side {
    pub const ALL: [Side; 4] = [Side::Left, Side::Right, Side::Up, Side::Down];

    fn axis(self) -> Axis {
        match self {
            Side::Left | Side::Right => Axis::Row,
            Side::Up | Side::Down => Axis::Column,
        }
    }

    /// Whether the new pane comes first, left or above.
    fn first(self) -> bool {
        matches!(self, Side::Left | Side::Up)
    }
}

/// How a split lays out its two parts.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Axis {
    /// Side by side: the first on the left.
    Row,
    /// One above the other: the first on top.
    Column,
}

/// A rectangle, in whatever unit the caller measures in.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    fn halves(self, axis: Axis, ratio: f32) -> (Rect, Rect) {
        match axis {
            Axis::Row => {
                let w = self.w * ratio;
                (Rect { w, ..self }, Rect { x: self.x + w, w: self.w - w, ..self })
            }
            Axis::Column => {
                let h = self.h * ratio;
                (Rect { h, ..self }, Rect { y: self.y + h, h: self.h - h, ..self })
            }
        }
    }

    fn along(self, axis: Axis) -> f32 {
        match axis {
            Axis::Row => self.w,
            Axis::Column => self.h,
        }
    }
}

/// The smallest a pane may be made, in the caller's unit.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Least {
    pub w: f32,
    pub h: f32,
}

impl Least {
    fn along(self, axis: Axis) -> f32 {
        match axis {
            Axis::Row => self.w,
            Axis::Column => self.h,
        }
    }
}

/// Which split, as the way down to it from the top: false is the first part, true the second.
pub type SplitPath = Vec<bool>;

/// Where two parts of a split meet, for dragging it.
#[derive(Clone, PartialEq, Debug)]
pub struct Divider {
    pub path: SplitPath,
    pub axis: Axis,
    /// Where the line is: its x for a row, its y for a column.
    pub at: f32,
    /// The space the split shares out.
    pub area: Rect,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Layout {
    Pane(PaneId),
    Split { axis: Axis, ratio: f32, first: Box<Layout>, second: Box<Layout> },
}

/// A ratio no drag or text can take past.
const EDGE: f32 = 0.05;

impl Layout {
    /// The panes, left to right and top to bottom.
    pub fn panes(&self) -> Vec<PaneId> {
        let mut out = Vec::new();
        self.collect(&mut out);
        out
    }

    fn collect(&self, out: &mut Vec<PaneId>) {
        match self {
            Layout::Pane(id) => out.push(*id),
            Layout::Split { first, second, .. } => {
                first.collect(out);
                second.collect(out);
            }
        }
    }

    pub fn contains(&self, pane: PaneId) -> bool {
        match self {
            Layout::Pane(id) => *id == pane,
            Layout::Split { first, second, .. } => first.contains(pane) || second.contains(pane),
        }
    }

    /// Puts `new` on `side` of `pane`, each with half of what `pane` had. False when `pane` is
    /// not here.
    pub fn split(&mut self, pane: PaneId, side: Side, new: PaneId) -> bool {
        match self {
            Layout::Pane(id) if *id == pane => {
                let (old, added) = (Box::new(Layout::Pane(pane)), Box::new(Layout::Pane(new)));
                let (first, second) = if side.first() { (added, old) } else { (old, added) };
                *self = Layout::Split { axis: side.axis(), ratio: 0.5, first, second };
                true
            }
            Layout::Pane(_) => false,
            Layout::Split { first, second, .. } => first.split(pane, side, new) || second.split(pane, side, new),
        }
    }

    /// Takes `pane` away; the other part of its split has the space. False when `pane` is not
    /// here, or is all there is: a layout always has a pane.
    pub fn close(&mut self, pane: PaneId) -> bool {
        let Layout::Split { first, second, .. } = self else { return false };
        let keep = if **first == Layout::Pane(pane) {
            second
        } else if **second == Layout::Pane(pane) {
            first
        } else {
            return first.close(pane) || second.close(pane);
        };
        *self = std::mem::replace(keep, Layout::Pane(0));
        true
    }

    /// Each pane's rectangle in `area`.
    pub fn rects(&self, area: Rect) -> Vec<(PaneId, Rect)> {
        let mut out = Vec::new();
        self.place(area, &mut out, &mut Vec::new(), &mut Vec::new());
        out
    }

    /// Where the parts of each split meet in `area`.
    pub fn dividers(&self, area: Rect) -> Vec<Divider> {
        let mut out = Vec::new();
        self.place(area, &mut Vec::new(), &mut out, &mut Vec::new());
        out
    }

    fn place(&self, area: Rect, panes: &mut Vec<(PaneId, Rect)>, lines: &mut Vec<Divider>, path: &mut SplitPath) {
        match self {
            Layout::Pane(id) => panes.push((*id, area)),
            Layout::Split { axis, ratio, first, second } => {
                let (a, b) = area.halves(*axis, *ratio);
                let at = match axis {
                    Axis::Row => b.x,
                    Axis::Column => b.y,
                };
                lines.push(Divider { path: path.clone(), axis: *axis, at, area });
                path.push(false);
                first.place(a, panes, lines, path);
                path.pop();
                path.push(true);
                second.place(b, panes, lines, path);
                path.pop();
            }
        }
    }

    /// Whether splitting `pane` toward `side` in `area` leaves both halves at least `least`.
    pub fn can_split(&self, pane: PaneId, side: Side, area: Rect, least: Least) -> bool {
        let Some((_, r)) = self.rects(area).into_iter().find(|(id, _)| *id == pane) else { return false };
        let axis = side.axis();
        r.along(axis) / 2.0 >= least.along(axis) && r.w >= least.w && r.h >= least.h
    }

    /// The least space this needs along `axis`.
    fn least_along(&self, axis: Axis, least: Least) -> f32 {
        match self {
            Layout::Pane(_) => least.along(axis),
            Layout::Split { axis: a, first, second, .. } if *a == axis => {
                first.least_along(axis, least) + second.least_along(axis, least)
            }
            Layout::Split { first, second, .. } => first.least_along(axis, least).max(second.least_along(axis, least)),
        }
    }

    fn at_mut(&mut self, path: &[bool]) -> Option<&mut Layout> {
        let Some((step, rest)) = path.split_first() else { return Some(self) };
        match self {
            Layout::Split { first, second, .. } => if *step { second } else { first }.at_mut(rest),
            Layout::Pane(_) => None,
        }
    }

    /// Moves the line of the split at `path` so that its first part has `ratio` of `area`
    /// (the split's own area, as [`Divider::area`] gives it), as far as both parts keep at
    /// least `least` per pane.
    pub fn resize(&mut self, path: &[bool], ratio: f32, area: Rect, least: Least) {
        let Some(Layout::Split { axis, ratio: r, first, second }) = self.at_mut(path) else { return };
        let total = area.along(*axis);
        if total <= 0.0 {
            return;
        }
        let low = (first.least_along(*axis, least) / total).max(EDGE);
        let high = (1.0 - second.least_along(*axis, least) / total).min(1.0 - EDGE);
        if low > high {
            return;
        }
        *r = ratio.clamp(low, high);
    }

    /// The split at `path` shares its space equally again.
    pub fn even(&mut self, path: &[bool]) {
        if let Some(Layout::Split { ratio, .. }) = self.at_mut(path) {
            *ratio = 0.5;
        }
    }

    /// The pane next to `pane` toward `side` in `area`: among those that touch it on that
    /// side, the one beside its middle, or else nearest to it.
    pub fn neighbour(&self, pane: PaneId, side: Side, area: Rect) -> Option<PaneId> {
        let rects = self.rects(area);
        let (_, from) = *rects.iter().find(|(id, _)| *id == pane)?;
        let near = |a: f32, b: f32| (a - b).abs() <= 0.5;
        let (mid_x, mid_y) = (from.x + from.w / 2.0, from.y + from.h / 2.0);
        rects
            .iter()
            .filter(|(id, _)| *id != pane)
            .filter_map(|(id, r)| {
                let (touches, lo, hi, mid) = match side {
                    Side::Left => (near(r.x + r.w, from.x), r.y, r.y + r.h, mid_y),
                    Side::Right => (near(r.x, from.x + from.w), r.y, r.y + r.h, mid_y),
                    Side::Up => (near(r.y + r.h, from.y), r.x, r.x + r.w, mid_x),
                    Side::Down => (near(r.y, from.y + from.h), r.x, r.x + r.w, mid_x),
                };
                let (from_lo, from_hi) = match side {
                    Side::Left | Side::Right => (from.y, from.y + from.h),
                    Side::Up | Side::Down => (from.x, from.x + from.w),
                };
                let overlaps = lo < from_hi && hi > from_lo;
                // How far the middle is from this one's span: 0 when it is beside it.
                let off = if mid < lo {
                    lo - mid
                } else if mid > hi {
                    mid - hi
                } else {
                    0.0
                };
                (touches && overlaps).then_some((off, *id))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, id)| id)
    }

    /// The layout as text, for the preferences: `p` for a pane, `r<ratio>(a,b)` for a row,
    /// `c<ratio>(a,b)` for a column. Panes are in the order of [`Layout::panes`].
    pub fn to_text(&self) -> String {
        match self {
            Layout::Pane(_) => "p".to_owned(),
            Layout::Split { axis, ratio, first, second } => {
                let a = if *axis == Axis::Row { 'r' } else { 'c' };
                format!("{a}{:.3}({},{})", ratio, first.to_text(), second.to_text())
            }
        }
    }

    /// The layout [`Layout::to_text`] wrote, its panes numbered by `next` in order. None for
    /// anything else, a newer release's form included: the caller then starts one pane.
    pub fn from_text(text: &str, next: &mut dyn FnMut() -> PaneId) -> Option<Layout> {
        let mut rest = text.as_bytes();
        let layout = Layout::read(&mut rest, next, 0)?;
        rest.is_empty().then_some(layout)
    }

    fn read(s: &mut &[u8], next: &mut dyn FnMut() -> PaneId, depth: usize) -> Option<Layout> {
        // Deep enough for any layout of a few dozen panes, and no deeper.
        if depth > 32 {
            return None;
        }
        let (&kind, rest) = s.split_first()?;
        *s = rest;
        let axis = match kind {
            b'p' => return Some(Layout::Pane(next())),
            b'r' => Axis::Row,
            b'c' => Axis::Column,
            _ => return None,
        };
        let open = s.iter().position(|b| *b == b'(')?;
        let ratio: f32 = std::str::from_utf8(&s[..open]).ok()?.parse().ok()?;
        if !(EDGE..=1.0 - EDGE).contains(&ratio) {
            return None;
        }
        *s = &s[open + 1..];
        let first = Layout::read(s, next, depth + 1)?;
        *s = s.strip_prefix(b",")?;
        let second = Layout::read(s, next, depth + 1)?;
        *s = s.strip_prefix(b")")?;
        Some(Layout::Split { axis, ratio, first: Box::new(first), second: Box::new(second) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect { x: 0.0, y: 0.0, w: 800.0, h: 600.0 };
    const LEAST: Least = Least { w: 100.0, h: 50.0 };

    fn rect_of(l: &Layout, pane: PaneId) -> Rect {
        l.rects(AREA).into_iter().find(|(id, _)| *id == pane).unwrap().1
    }

    #[test]
    fn each_side_puts_the_new_pane_there_with_half_the_space() {
        for side in Side::ALL {
            let mut l = Layout::Pane(1);
            assert!(l.split(1, side, 2));
            let (old, new) = (rect_of(&l, 1), rect_of(&l, 2));
            let expected = match side {
                Side::Left => (Rect::new(400.0, 0.0, 400.0, 600.0), Rect::new(0.0, 0.0, 400.0, 600.0)),
                Side::Right => (Rect::new(0.0, 0.0, 400.0, 600.0), Rect::new(400.0, 0.0, 400.0, 600.0)),
                Side::Up => (Rect::new(0.0, 300.0, 800.0, 300.0), Rect::new(0.0, 0.0, 800.0, 300.0)),
                Side::Down => (Rect::new(0.0, 0.0, 800.0, 300.0), Rect::new(0.0, 300.0, 800.0, 300.0)),
            };
            assert_eq!((old, new), expected, "{side:?}");
        }
    }

    #[test]
    fn a_split_inside_a_split_takes_only_its_panes_space() {
        let mut l = Layout::Pane(1);
        l.split(1, Side::Right, 2);
        l.split(2, Side::Down, 3);
        assert_eq!(l.panes(), vec![1, 2, 3]);
        assert_eq!(rect_of(&l, 1), Rect::new(0.0, 0.0, 400.0, 600.0));
        assert_eq!(rect_of(&l, 2), Rect::new(400.0, 0.0, 400.0, 300.0));
        assert_eq!(rect_of(&l, 3), Rect::new(400.0, 300.0, 400.0, 300.0));
        assert!(!l.split(9, Side::Left, 4), "no such pane");
        assert_eq!(l.panes(), vec![1, 2, 3]);
    }

    #[test]
    fn closing_gives_the_space_to_the_other_part() {
        let mut l = Layout::Pane(1);
        l.split(1, Side::Right, 2);
        l.split(2, Side::Down, 3);
        // The second part of a split, then the first, then the last one there is.
        assert!(l.close(3));
        assert_eq!(rect_of(&l, 2), Rect::new(400.0, 0.0, 400.0, 600.0));
        assert!(l.close(1));
        assert_eq!(l, Layout::Pane(2));
        assert!(!l.close(2), "a layout keeps a pane");
        assert!(!l.close(7));

        // Inside a split of its own, deep down.
        let mut l = Layout::Pane(1);
        l.split(1, Side::Down, 2);
        l.split(1, Side::Right, 3);
        l.split(3, Side::Up, 4);
        assert!(l.close(4));
        assert_eq!(l.panes(), vec![1, 3, 2]);
        assert_eq!(rect_of(&l, 3), Rect::new(400.0, 0.0, 400.0, 300.0));
    }

    #[test]
    fn neighbours_in_every_direction() {
        // 1 | 2
        //   |---
        //   | 3
        let mut l = Layout::Pane(1);
        l.split(1, Side::Right, 2);
        l.split(2, Side::Down, 3);
        assert_eq!(l.neighbour(1, Side::Right, AREA), Some(2), "beside its middle: 2 and 3 meet there, 2 is first");
        assert_eq!(l.neighbour(3, Side::Left, AREA), Some(1));
        assert_eq!(l.neighbour(2, Side::Down, AREA), Some(3));
        assert_eq!(l.neighbour(3, Side::Up, AREA), Some(2));
        assert_eq!(l.neighbour(1, Side::Left, AREA), None);
        assert_eq!(l.neighbour(2, Side::Right, AREA), None);

        // An uneven one: the lower right is narrow, and the middle of the left is beside it.
        let mut l = Layout::Pane(1);
        l.split(1, Side::Right, 2);
        l.split(2, Side::Down, 3);
        l.resize(&[true], 0.2, Rect::new(400.0, 0.0, 400.0, 600.0), LEAST);
        assert_eq!(l.neighbour(1, Side::Right, AREA), Some(3), "the one beside the middle");
    }

    #[test]
    fn a_split_or_a_drag_keeps_panes_at_least_their_least() {
        let mut l = Layout::Pane(1);
        let small = Rect::new(0.0, 0.0, 150.0, 600.0);
        assert!(!l.can_split(1, Side::Right, small, LEAST), "75 wide each");
        assert!(l.can_split(1, Side::Down, small, LEAST));
        assert!(!l.can_split(9, Side::Down, small, LEAST));

        l.split(1, Side::Right, 2);
        l.split(2, Side::Right, 3);
        // The first part has one pane, the second two side by side: 100 and 200 at least.
        l.resize(&[], 0.95, AREA, LEAST);
        assert_eq!(rect_of(&l, 1).w, 600.0);
        l.resize(&[], 0.0, AREA, LEAST);
        assert_eq!(rect_of(&l, 1).w, 100.0);
        l.even(&[]);
        assert_eq!(rect_of(&l, 1).w, 400.0);
        // A path to no split does nothing.
        l.resize(&[false, true], 0.9, AREA, LEAST);
        assert_eq!(rect_of(&l, 1).w, 400.0);
    }

    #[test]
    fn dividers_are_where_the_parts_meet() {
        let mut l = Layout::Pane(1);
        l.split(1, Side::Right, 2);
        l.split(2, Side::Down, 3);
        let d = l.dividers(AREA);
        assert_eq!(d.len(), 2);
        assert_eq!((d[0].path.clone(), d[0].axis, d[0].at), (vec![], Axis::Row, 400.0));
        assert_eq!((d[1].path.clone(), d[1].axis, d[1].at), (vec![true], Axis::Column, 300.0));
        assert_eq!(d[1].area, Rect::new(400.0, 0.0, 400.0, 600.0));
    }

    #[test]
    fn the_text_round_trip_and_text_this_release_cannot_read() {
        let mut l = Layout::Pane(10);
        l.split(10, Side::Right, 11);
        l.split(11, Side::Down, 12);
        l.resize(&[], 0.25, AREA, LEAST);
        let text = l.to_text();
        assert_eq!(text, "r0.250(p,c0.500(p,p))");
        let mut n = 0;
        let back = Layout::from_text(&text, &mut || {
            n += 1;
            n
        })
        .unwrap();
        assert_eq!(back.panes(), vec![1, 2, 3]);
        assert_eq!(back.to_text(), text);

        let mut next = || 1;
        for bad in [
            "",
            "q",
            "x0.5(p,p)",
            "r0.5(p,p",
            "r0.5(p)",
            "r0.5(p,p)p",
            "r1.5(p,p)",
            "rNaN(p,p)",
            "r0.5(p,t0.5(p,p))",
            &"r0.5(p,".repeat(40),
        ] {
            assert_eq!(Layout::from_text(bad, &mut next), None, "{bad:?}");
        }
    }
}
