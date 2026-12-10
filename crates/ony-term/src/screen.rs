// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! What is on the terminal's screen, with colours resolved to RGB: all the interface needs to
//! draw it, taken under the terminal's lock and then drawn without it.

use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::TermMode;
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Rgb};
use alacritty_terminal::Term;

/// A colour as red, green and blue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb8(pub u8, pub u8, pub u8);

impl From<Rgb> for Rgb8 {
    fn from(c: Rgb) -> Rgb8 {
        Rgb8(c.r, c.g, c.b)
    }
}

/// The colours a theme sets: the 16 ANSI colours, and the default foreground and background.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Theme {
    pub foreground: Rgb8,
    pub background: Rgb8,
    pub cursor: Rgb8,
    pub ansi: [Rgb8; 16],
}

impl Default for Theme {
    /// xterm's colours on a dark background.
    fn default() -> Theme {
        let h = |v: u32| Rgb8((v >> 16) as u8, (v >> 8) as u8, v as u8);
        Theme {
            foreground: h(0xe5e5e5),
            background: h(0x1d1f21),
            cursor: h(0xe5e5e5),
            ansi: [
                h(0x000000),
                h(0xcd0000),
                h(0x00cd00),
                h(0xcdcd00),
                h(0x0000ee),
                h(0xcd00cd),
                h(0x00cdcd),
                h(0xe5e5e5),
                h(0x7f7f7f),
                h(0xff0000),
                h(0x00ff00),
                h(0xffff00),
                h(0x5c5cff),
                h(0xff00ff),
                h(0x00ffff),
                h(0xffffff),
            ],
        }
    }
}

impl Theme {
    /// The 256-colour palette: the theme's 16, then the 6×6×6 cube and the grey ramp.
    pub fn indexed(&self, i: u8) -> Rgb8 {
        match i {
            0..=15 => self.ansi[i as usize],
            16..=231 => {
                let i = i - 16;
                let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
                Rgb8(level(i / 36), level((i / 6) % 6), level(i % 6))
            }
            _ => {
                let v = 8 + (i - 232) * 10;
                Rgb8(v, v, v)
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub c: char,
    pub fg: Rgb8,
    pub bg: Rgb8,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikeout: bool,
    /// A wide character takes this cell and the next; the next is then a spacer, not drawn.
    pub wide: bool,
    pub selected: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorStyle {
    Block,
    Underline,
    Bar,
    Hidden,
}

#[derive(Clone, Debug)]
pub struct Screen {
    pub columns: usize,
    pub lines: usize,
    /// `lines` rows of `columns` cells; spacer cells after wide characters are `' '`.
    pub cells: Vec<Vec<Cell>>,
    pub cursor: (usize, usize),
    pub cursor_style: CursorStyle,
    pub background: Rgb8,
    pub cursor_color: Rgb8,
    /// How far the view is scrolled back into history; 0 at the bottom.
    pub display_offset: usize,
    pub mode: TermMode,
}

impl Screen {
    /// The text of one row, without trailing spaces. For tests and accessibility.
    pub fn row_text(&self, line: usize) -> String {
        self.cells[line].iter().map(|c| c.c).collect::<String>().trim_end().to_owned()
    }

    pub fn text(&self) -> String {
        (0..self.lines).map(|l| self.row_text(l)).collect::<Vec<_>>().join("\n")
    }
}

fn resolve(color: Color, colors: &alacritty_terminal::term::color::Colors, theme: &Theme) -> Rgb8 {
    match color {
        Color::Spec(rgb) => rgb.into(),
        Color::Indexed(i) => colors[i as usize].map(Rgb8::from).unwrap_or_else(|| theme.indexed(i)),
        Color::Named(n) => colors[n].map(Rgb8::from).unwrap_or_else(|| named(n, theme)),
    }
}

fn named(n: NamedColor, theme: &Theme) -> Rgb8 {
    match n {
        NamedColor::Foreground | NamedColor::BrightForeground => theme.foreground,
        NamedColor::Background => theme.background,
        NamedColor::Cursor => theme.cursor,
        NamedColor::DimForeground => {
            let Rgb8(r, g, b) = theme.foreground;
            Rgb8(r / 3 * 2, g / 3 * 2, b / 3 * 2)
        }
        other => {
            let i = other as usize;
            if i < 16 {
                theme.ansi[i]
            } else if (NamedColor::DimBlack as usize..=NamedColor::DimWhite as usize).contains(&i) {
                let Rgb8(r, g, b) = theme.ansi[i - NamedColor::DimBlack as usize];
                Rgb8(r / 3 * 2, g / 3 * 2, b / 3 * 2)
            } else {
                theme.foreground
            }
        }
    }
}

pub fn snapshot<T: EventListener>(term: &Term<T>, theme: &Theme) -> Screen {
    let content = term.renderable_content();
    let (columns, lines) = (term.grid().columns(), term.grid().screen_lines());
    let colors = content.colors;
    let blank = Cell {
        c: ' ',
        fg: theme.foreground,
        bg: theme.background,
        bold: false,
        italic: false,
        underline: false,
        strikeout: false,
        wide: false,
        selected: false,
    };
    let mut cells = vec![vec![blank; columns]; lines];
    let offset = content.display_offset as i32;
    let selection = content.selection;
    for indexed in content.display_iter {
        let row = indexed.point.line.0 + offset;
        let col = indexed.point.column.0;
        if row < 0 || row as usize >= lines || col >= columns {
            continue;
        }
        let cell = &indexed.cell;
        let flags = cell.flags;
        let mut fg = resolve(cell.fg, colors, theme);
        let mut bg = resolve(cell.bg, colors, theme);
        if flags.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        if flags.contains(Flags::HIDDEN) {
            fg = bg;
        }
        let spacer = flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER);
        cells[row as usize][col] = Cell {
            c: if spacer { ' ' } else { cell.c },
            fg,
            bg,
            bold: flags.contains(Flags::BOLD),
            italic: flags.contains(Flags::ITALIC),
            underline: flags.intersects(Flags::ALL_UNDERLINES),
            strikeout: flags.contains(Flags::STRIKEOUT),
            wide: flags.contains(Flags::WIDE_CHAR),
            selected: selection.is_some_and(|s| s.contains(indexed.point)),
        };
    }
    let cursor_row = content.cursor.point.line.0 + offset;
    let style = match content.cursor.shape {
        CursorShape::Block | CursorShape::HollowBlock => CursorStyle::Block,
        CursorShape::Underline => CursorStyle::Underline,
        CursorShape::Beam => CursorStyle::Bar,
        CursorShape::Hidden => CursorStyle::Hidden,
    };
    let visible = cursor_row >= 0 && (cursor_row as usize) < lines;
    Screen {
        columns,
        lines,
        cells,
        cursor: (cursor_row.max(0) as usize, content.cursor.point.column.0),
        cursor_style: if visible { style } else { CursorStyle::Hidden },
        background: theme.background,
        cursor_color: colors[NamedColor::Cursor].map(Rgb8::from).unwrap_or(theme.cursor),
        display_offset: content.display_offset,
        mode: content.mode,
    }
}
