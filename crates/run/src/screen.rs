//! What a terminal shows right now, ready to be drawn.

use alacritty_terminal::Term;
use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::vte::ansi::{Color as AnsiColor, CursorShape, NamedColor};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Color {
    /// The usual color of text or of the background.
    #[default]
    Default,
    /// One of the 256 colors of terminals. The first 16 belong to the theme.
    Indexed(u8),
    Rgb(u8, u8, u8),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub text: Color,
    pub background: Color,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikeout: bool,
    /// Text and background change places.
    pub inverse: bool,
    pub selected: bool,
}

/// Neighboring characters that look the same.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Run {
    pub column: usize,
    /// How many columns it takes, since some characters are two wide.
    pub width: usize,
    pub text: String,
    pub style: Style,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorKind {
    Block,
    Bar,
    Underline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    pub line: usize,
    pub column: usize,
    pub kind: CursorKind,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Screen {
    pub columns: usize,
    pub lines: Vec<Vec<Run>>,
    pub cursor: Option<Cursor>,
    /// How many lines are above the screen, and how far up it shows.
    pub history: usize,
    pub scrolled: usize,
}

/// A line of output, which can take several lines of the screen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub text: String,
    /// The line and column of each character. Lines count from the first one that the
    /// terminal still knows.
    places: Vec<(usize, usize)>,
}

/// The lines and columns where something was found, with its last character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Match {
    pub from: (usize, usize),
    pub to: (usize, usize),
}

impl Screen {
    /// Whether a line goes beyond this part of the width, such as 0.5 for its middle.
    pub fn reaches(&self, part: f32) -> bool {
        let limit = self.columns as f32 * part;
        self.lines.iter().flatten().any(|run| {
            let width = match run.style.background {
                Color::Default if !run.style.inverse => run.text.trim_end().chars().count(),
                _ => run.width,
            };
            width > 0 && (run.column + width) as f32 > limit
        })
    }

    /// The text of each line, without the empty ones at the end.
    pub fn text_lines(&self) -> Vec<String> {
        let lines = self.lines.iter().map(|runs| {
            let mut line = String::new();
            let mut column = 0;
            for run in runs {
                line.extend(std::iter::repeat_n(' ', run.column.saturating_sub(column)));
                line += &run.text;
                column = run.column + run.width;
            }
            line.trim_end().to_owned()
        });
        let mut lines: Vec<_> = lines.collect();
        let count = lines.iter().rposition(|line| !line.is_empty());
        lines.truncate(count.map_or(0, |last| last + 1));
        lines
    }

    /// What is on the screen after this place. Lines count from the first one that the
    /// terminal still knows.
    pub fn text_since(&self, line: usize, column: usize) -> String {
        let first = line.saturating_sub(self.history);
        let mut lines = self.text_lines();
        lines.drain(..first.min(lines.len()));
        // Further up, all of the first line is new.
        if let Some(start) = lines.first_mut().filter(|_| line >= self.history) {
            *start = start.chars().skip(column).collect();
        }
        lines.join("\n").trim_matches('\n').to_owned()
    }
}

impl Match {
    /// The columns that it takes in a line.
    pub fn columns(&self, line: usize, columns: usize) -> Option<std::ops::Range<usize>> {
        if !(self.from.0..=self.to.0).contains(&line) {
            return None;
        }
        let start = if line == self.from.0 { self.from.1 } else { 0 };
        let end = if line == self.to.0 {
            self.to.1 + 1
        } else {
            columns
        };
        Some(start..end)
    }
}

impl Row {
    pub(crate) fn contains(&self, line: usize) -> bool {
        let lines = self.places.first().zip(self.places.last());
        lines.is_some_and(|(first, last)| (first.0..=last.0).contains(&line))
    }

    /// The byte of the text that is at this place, or nothing behind its end.
    pub fn offset(&self, line: usize, column: usize) -> Option<usize> {
        let at = self
            .places
            .partition_point(|place| *place <= (line, column));
        let place = self.places.get(at.checked_sub(1)?)?;
        let is_there = place.0 == line && column - place.1 < 2;
        let (offset, _) = self.text.char_indices().nth(at - 1)?;
        is_there.then_some(offset)
    }

    /// Where bytes of the text are on the screen.
    pub fn place(&self, range: std::ops::Range<usize>) -> Option<Match> {
        let first = self.text.get(..range.start)?.chars().count();
        let length = self.text.get(range)?.chars().count();
        Some(Match {
            from: *self.places.get(first)?,
            to: *self.places.get((first + length).checked_sub(1)?)?,
        })
    }

    pub(crate) fn find(&self, words: &str, match_case: bool) -> Vec<Match> {
        let simple = |sign: char| match match_case {
            true => sign,
            false => sign.to_lowercase().next().unwrap_or(sign),
        };
        let wanted: Vec<char> = words.chars().map(simple).collect();
        let text: Vec<char> = self.text.chars().map(simple).collect();
        let (mut found, mut at) = (Vec::new(), 0);
        while !wanted.is_empty() && at + wanted.len() <= text.len() {
            if text[at..].starts_with(&wanted) {
                let (from, to) = (self.places[at], self.places[at + wanted.len() - 1]);
                found.push(Match { from, to });
                at += wanted.len();
            } else {
                at += 1;
            }
        }
        found
    }
}

/// All lines of output, or only the one that has this line of the screen.
pub(crate) fn rows<T: EventListener>(term: &Term<T>, around: Option<Line>) -> Vec<Row> {
    let grid = term.grid();
    let (first, last) = (term.topmost_line(), term.bottommost_line());
    let goes_on = |line: Line| {
        grid[line][term.last_column()]
            .flags
            .contains(Flags::WRAPLINE)
    };
    let mut line = around.unwrap_or(first);
    while line > first && goes_on(line - 1) {
        line -= 1;
    }
    let (mut rows, mut row) = (Vec::new(), Row::default());
    while line <= last {
        for column in 0..term.columns() {
            let cell = &grid[line][Column(column)];
            let is_half = Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER;
            if cell.flags.intersects(is_half) {
                continue;
            }
            row.text.push(match cell.c {
                '\t' | '\0' => ' ',
                sign => sign,
            });
            row.places.push(((line - first.0).0 as usize, column));
        }
        if !goes_on(line) {
            let length = row.text.trim_end().chars().count();
            row.text.truncate(row.text.trim_end().len());
            // An empty line still has a place of its own.
            row.places.truncate(length.max(1));
            rows.push(std::mem::take(&mut row));
            if around.is_some() {
                return rows;
            }
        }
        line += 1;
    }
    if !row.places.is_empty() {
        rows.push(row);
    }
    rows
}

pub(crate) fn read<T: EventListener>(term: &Term<T>) -> Screen {
    let content = term.renderable_content();
    let offset = content.display_offset;
    let mut lines: Vec<Vec<Run>> = vec![Vec::new(); term.screen_lines()];
    for cell in content.display_iter {
        let Ok(line) = usize::try_from(cell.point.line.0 + offset as i32) else {
            continue;
        };
        let Some(runs) = lines.get_mut(line) else {
            continue;
        };
        let flags = cell.flags;
        // The second half of a wide character.
        if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
            continue;
        }
        let style = Style {
            text: color(cell.fg),
            background: color(cell.bg),
            bold: flags.contains(Flags::BOLD),
            dim: flags.contains(Flags::DIM),
            italic: flags.contains(Flags::ITALIC),
            underline: flags.intersects(Flags::ALL_UNDERLINES),
            strikeout: flags.contains(Flags::STRIKEOUT),
            inverse: flags.contains(Flags::INVERSE),
            selected: content
                .selection
                .is_some_and(|selection| selection.contains(cell.point)),
        };
        let column = cell.point.column.0;
        let is_wide = flags.contains(Flags::WIDE_CHAR);
        let width = if is_wide { 2 } else { 1 };
        let char = match cell.c {
            _ if flags.contains(Flags::HIDDEN) => ' ',
            '\t' | '\0' => ' ',
            char => char,
        };
        let joins = |run: &&mut Run| {
            // Fonts can draw a wide or special character with another width,
            // which must not move the rest of the line.
            run.style == style
                && char.is_ascii()
                && run.text.is_ascii()
                && run.column + run.width == column
        };
        match runs.last_mut().filter(joins) {
            Some(run) => {
                run.text.push(char);
                run.width += width;
            }
            None => runs.push(Run {
                column,
                width,
                text: char.to_string(),
                style,
            }),
        }
        if let (Some(run), Some(marks)) = (runs.last_mut(), cell.zerowidth()) {
            run.text.extend(marks);
        }
    }
    for runs in &mut lines {
        // Most of a screen is empty.
        while runs.last().is_some_and(|run| {
            run.text.chars().all(|char| char == ' ')
                && run.style
                    == Style {
                        text: run.style.text,
                        ..Style::default()
                    }
        }) {
            runs.pop();
        }
    }

    let kind = match content.cursor.shape {
        CursorShape::Hidden => None,
        CursorShape::Beam => Some(CursorKind::Bar),
        CursorShape::Underline => Some(CursorKind::Underline),
        CursorShape::Block | CursorShape::HollowBlock => Some(CursorKind::Block),
    };
    let line = usize::try_from(content.cursor.point.line.0 + offset as i32).ok();
    let shown = content.mode.contains(TermMode::SHOW_CURSOR);
    Screen {
        columns: term.columns(),
        cursor: kind
            .zip(line.filter(|line| shown && *line < lines.len()))
            .map(|(kind, line)| Cursor {
                line,
                column: content.cursor.point.column.0,
                kind,
            }),
        lines,
        history: term.history_size(),
        scrolled: offset,
    }
}

fn color(color: AnsiColor) -> Color {
    match color {
        AnsiColor::Indexed(index) => Color::Indexed(index),
        AnsiColor::Spec(rgb) => Color::Rgb(rgb.r, rgb.g, rgb.b),
        AnsiColor::Named(name) => match name as usize {
            index @ 0..=15 => Color::Indexed(index as u8),
            // The dim colors are the first eight with the flag for dim text.
            index
                if (NamedColor::DimBlack as usize..=NamedColor::DimWhite as usize)
                    .contains(&index) =>
            {
                Color::Indexed((index - NamedColor::DimBlack as usize) as u8)
            }
            _ => Color::Default,
        },
    }
}

/// The red, green and blue of the colors after the first 16, which are the same
/// in every terminal.
pub fn fixed_color(index: u8) -> (u8, u8, u8) {
    let level = |step: u8| if step == 0 { 0 } else { 55 + step * 40 };
    match index {
        232.. => {
            let gray = 8 + (index - 232) * 10;
            (gray, gray, gray)
        }
        _ => {
            let cube = index.saturating_sub(16);
            (level(cube / 36), level(cube / 6 % 6), level(cube % 6))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Color, Run, Screen, Style, fixed_color};

    #[test]
    fn finds_what_is_new() {
        let run = |column, text: &str| Run {
            column,
            width: text.len(),
            text: text.to_owned(),
            style: Style::default(),
        };
        let screen = Screen {
            columns: 20,
            lines: vec![
                vec![run(0, "one "), run(6, "two  ")],
                vec![run(0, "Number: 5")],
                vec![run(0, "five")],
                Vec::new(),
            ],
            history: 10,
            ..Screen::default()
        };
        assert_eq!(screen.text_lines(), ["one   two", "Number: 5", "five"]);
        assert_eq!(screen.text_since(0, 3), "one   two\nNumber: 5\nfive");
        assert_eq!(screen.text_since(11, 9), "five");
        assert_eq!(screen.text_since(12, 0), "five");
        assert_eq!(screen.text_since(12, 4), "");
        assert_eq!(screen.text_since(40, 0), "");
    }

    #[test]
    fn knows_how_far_the_output_goes() {
        let screen = |text: &str, background| Screen {
            columns: 100,
            lines: vec![
                Vec::new(),
                vec![Run {
                    column: 10,
                    width: text.len(),
                    text: text.to_owned(),
                    style: Style {
                        background,
                        ..Style::default()
                    },
                }],
            ],
            ..Screen::default()
        };
        assert!(!Screen::default().reaches(0.5));
        assert!(!screen(&"a".repeat(40), Color::Default).reaches(0.5));
        assert!(screen(&"a".repeat(41), Color::Default).reaches(0.5));
        // Spaces only count when they have a color.
        assert!(!screen(&" ".repeat(80), Color::Default).reaches(0.5));
        assert!(screen(&" ".repeat(80), Color::Indexed(4)).reaches(0.5));
    }

    #[test]
    fn knows_the_fixed_colors() {
        assert_eq!(fixed_color(16), (0, 0, 0));
        assert_eq!(fixed_color(196), (255, 0, 0));
        assert_eq!(fixed_color(231), (255, 255, 255));
        assert_eq!(fixed_color(255), (238, 238, 238));
    }
}
