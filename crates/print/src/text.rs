//! What a file puts on paper: its lines, in blocks. A notebook has one block for each
//! cell and each output, and other files have a single one.

use clover_page::{Style, Styles};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Code,
    Note,
    Output,
}

/// A line as it is printed, and where its parts with a look of their own end.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    pub parts: Vec<(usize, Option<Style>)>,
}

#[derive(Clone, Debug)]
pub struct Block {
    pub kind: Kind,
    pub label: Option<String>,
    pub lines: Vec<Line>,
}

#[derive(Clone, Debug)]
pub struct Section {
    /// Its path in the project, with `/` between folders.
    pub name: String,
    pub blocks: Vec<Block>,
}

impl Block {
    pub fn new(
        kind: Kind,
        label: Option<String>,
        text: &str,
        styles: &Styles,
        tab_width: usize,
    ) -> Self {
        Self {
            kind,
            label,
            lines: lines(text, styles, tab_width),
        }
    }
}

impl Section {
    /// How many lines someone wrote in it, so without outputs.
    pub fn written(&self) -> usize {
        let written = self.blocks.iter().filter(|it| it.kind != Kind::Output);
        written.map(|it| it.lines.len()).sum()
    }
}

/// How many columns a character takes in a code font.
pub fn width(letter: char) -> usize {
    match letter as u32 {
        0..0x300 => 1,
        // Accents that belong to the letter before, and marks that nobody sees.
        0x300..=0x36f
        | 0x483..=0x489
        | 0x591..=0x5bd
        | 0x610..=0x61a
        | 0x64b..=0x65f
        | 0x200b..=0x200f
        | 0x202a..=0x202e
        | 0x2060..=0x206f
        | 0x20d0..=0x20ff
        | 0x3099..=0x309a
        | 0xfe00..=0xfe0f
        | 0xfe20..=0xfe2f
        | 0xfeff
        | 0xe0000..=0xe0fff => 0,
        0x1100..=0x115f
        | 0x231a..=0x231b
        | 0x23e9..=0x23ec
        | 0x26a1
        | 0x2705
        | 0x2728
        | 0x274c
        | 0x2753..=0x2755
        | 0x2757
        | 0x2b50
        | 0x2e80..=0x303e
        | 0x3041..=0xa4cf
        | 0xac00..=0xd7a3
        | 0xf900..=0xfaff
        | 0xfe30..=0xfe6f
        | 0xff00..=0xff60
        | 0xffe0..=0xffe6
        | 0x1f300..=0x1f64f
        | 0x1f680..=0x1f6ff
        | 0x1f900..=0x1faff
        | 0x20000..=0x3fffd => 2,
        _ => 1,
    }
}

pub fn columns(text: &str) -> usize {
    text.chars().map(width).sum()
}

/// Characters without a shape get the symbol that stands for them.
fn printable(letter: char) -> char {
    match letter {
        '\0'..='\x1f' => char::from_u32(0x2400 + letter as u32).unwrap_or('\u{fffd}'),
        '\x7f'..='\u{9f}' | '\u{2028}' | '\u{2029}' | '\u{fffe}' | '\u{ffff}' => '\u{fffd}',
        _ => letter,
    }
}

fn lines(text: &str, styles: &Styles, tab_width: usize) -> Vec<Line> {
    if text.is_empty() {
        return Vec::new();
    }
    let text = text.strip_suffix('\n').unwrap_or(text);
    let mut styles = styles.iter().peekable();
    let mut start = 0;
    let lines = text.split('\n').map(|written| {
        let mut line = Line::default();
        let mut column = 0;
        for (at, letter) in written.trim_end_matches('\r').char_indices() {
            let at = start + at;
            while styles.next_if(|(range, _)| range.end <= at).is_some() {}
            let style = styles.peek().filter(|(range, _)| range.contains(&at));
            let style = style.map(|(_, style)| *style);
            if letter == '\t' {
                // A tab stop would move with the line numbers.
                let spaces = tab_width - column % tab_width;
                line.text.extend(std::iter::repeat_n(' ', spaces));
                column += spaces;
            } else {
                line.text.push(printable(letter));
                column += width(letter);
            }
            match line.parts.last_mut() {
                Some((end, last)) if *last == style => *end = line.text.len(),
                _ => line.parts.push((line.text.len(), style)),
            }
        }
        start += written.len() + 1;
        line
    });
    lines.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Style = Style {
        color: 0xff_0000,
        is_italic: false,
        is_bold: false,
    };

    #[test]
    fn keeps_the_colors_when_tabs_become_spaces() {
        let lines = lines("a\tint\r\n\n\tx\n", &vec![(2..5, RED), (9..10, RED)], 4);
        let texts: Vec<_> = lines.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(texts, ["a   int", "", "    x"]);
        assert_eq!(lines[0].parts, [(4, None), (7, Some(RED))]);
        assert_eq!(lines[2].parts, [(4, None), (5, Some(RED))]);
    }

    #[test]
    fn a_color_can_go_over_several_lines() {
        let lines = lines("/* é\n b */ c", &vec![(0..11, RED)], 4);
        assert_eq!(lines[0].parts, [(5, Some(RED))]);
        assert_eq!(lines[1].parts, [(5, Some(RED)), (7, None)]);
    }

    #[test]
    fn everything_has_a_shape() {
        let lines = lines("a\u{0}\u{1b}[0m\u{7f}", &Vec::new(), 4);
        assert_eq!(lines[0].text, "a\u{2400}\u{241b}[0m\u{fffd}");
        assert!(super::lines("", &Vec::new(), 4).is_empty());
        assert_eq!(super::lines("\n", &Vec::new(), 4).len(), 1);
        assert_eq!(columns("né日本e\u{301}"), 7);
    }
}
