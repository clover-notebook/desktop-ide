//! The window that shows where a name is defined without going there.

use std::ops::Range;
use std::path::Path;
use std::rc::Rc;

use clover_words::t;
use gpui_kit::component::{ActiveTheme, WindowExt};
use gpui_kit::{prelude::*, *};

use crate::brackets::blocks;
use crate::document::language_name;
use crate::look::{c, colored, look, u, zoom};
use crate::sides::Sides;
use crate::spoken::spoken;
use crate::widgets::{Titled, code_row, column, main_button, row, text};

/// A longer definition is easier to read in its file.
const MOST: usize = 300;

/// `line` is the one with the name, counted from 0.
pub fn open(
    source: &str,
    path: &Path,
    name: &str,
    line: usize,
    go: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let lines = around(source, line);
    let number = lines.start;
    let count = lines.len();
    let shown: Vec<&str> = source.lines().skip(number).take(count).collect();
    let shown = without_margin(&shown);
    let language = language_name(path, source);
    let colors = colored(language, &shown, &cx.theme().highlight_theme);
    let colors = colors.into_iter().map(|(range, style)| {
        let color = Some(rgb(style.color).into());
        let style = HighlightStyle {
            color,
            ..Default::default()
        };
        (range, style)
    });
    let colors: Vec<_> = colors.collect();
    let place = format!("{name}:{}", line + 1);
    let numbers: Vec<_> = (number + 1..=number + count)
        .map(|it| it.to_string())
        .collect();
    let numbers = numbers.join("\n");
    let go = Rc::new(go);
    window.open_dialog(cx, move |dialog, _, cx| {
        let look = look(cx).clone();
        let words = |words: String| {
            div()
                .font(look.code_font.clone())
                .text_size(u(13.))
                .line_height(relative(1.5))
                .whitespace_nowrap()
                .child(StyledText::new(words).with_highlights(Vec::new()))
        };
        let code = div()
            .font(look.code_font.clone())
            .text_size(u(13.))
            .line_height(relative(1.5))
            .whitespace_nowrap()
            .text_color(c(look.fg))
            .child(spoken(
                &shown.clone().into(),
                StyledText::new(shown.clone()).with_highlights(colors.clone()),
            ));
        let go = go.clone();
        dialog.w(px(760. * zoom(cx))).titled(t("Definition")).child(
            column()
                .gap(u(14.))
                .child(text(place.clone(), 12., look.muted))
                .child(
                    div()
                        .id("definition")
                        .max_h(u(420.))
                        .overflow_scroll()
                        .rounded(u(8.))
                        .bg(c(look.bg))
                        .border_1()
                        .border_color(c(look.line))
                        .p(u(12.))
                        .child(
                            code_row()
                                .items_start()
                                .gap(u(16.))
                                .child(words(numbers.clone()).text_color(c(look.hint)).text_right())
                                .child(code),
                        ),
                )
                .child(
                    row()
                        .at_end()
                        .child(main_button("go", "", t("Go there"), cx).on_click(
                            move |_, window, cx| {
                                window.close_dialog(cx);
                                go(window, cx);
                            },
                        )),
                ),
        )
    });
}

/// The lines of the whole definition, with the comment above it.
fn around(source: &str, line: usize) -> Range<usize> {
    let lines: Vec<&str> = source.lines().collect();
    if lines.is_empty() {
        return 0..0;
    }
    let line = line.min(lines.len() - 1);
    let is_open = |text: &str| !text.trim_end().ends_with([';', '}']) && !text.trim().is_empty();
    // The braces that begin in this statement, not those around it.
    let blocks = blocks(source, "//");
    let mut own = blocks.iter().filter(|block| {
        let head = block.start..line;
        block.start <= line
            && line <= block.end
            && head.clone().all(|line| is_open(lines[line]))
            && !lines[head].iter().any(|line| line.contains('{'))
    });
    let (mut start, end) = match own.next_back() {
        Some(block) => (block.start, block.end),
        None if lines[line].trim_start().starts_with('#') => {
            let is_last = |line: &usize| !lines[*line].trim_end().ends_with('\\');
            let end = (line..lines.len()).find(is_last);
            (line, end.unwrap_or(line))
        }
        None => {
            let end = (line..lines.len()).find(|line| !is_open(lines[*line]));
            (line, end.unwrap_or(line))
        }
    };
    while start > 0 {
        let above = lines[start - 1].trim_start();
        if !["//", "/*", "*", "template"]
            .iter()
            .any(|sign| above.starts_with(sign))
        {
            break;
        }
        start -= 1;
    }
    start..(end + 1).min(start + MOST).max(line + 1)
}

/// The lines without the spaces that all of them begin with.
fn without_margin(lines: &[&str]) -> String {
    let full = lines.iter().filter(|line| !line.trim().is_empty());
    let margin = full.map(|line| line.len() - line.trim_start_matches([' ', '\t']).len());
    let margin = margin.min().unwrap_or(0);
    let lines = lines.iter().map(|line| line.get(margin..).unwrap_or(""));
    let lines: Vec<_> = lines.map(|line| line.replace('\t', "    ")).collect();
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn finds_a_whole_definition() {
        let source = "int a;\n// adds\nint add(int a,\n        int b)\n{\n    return a;\n}\nstruct P {\n    int x;\n    int y;\n};\n#define TWO(a) \\\n    a a\nint b =\n    1;\n";
        assert_eq!(around(source, 0), 0..1);
        assert_eq!(around(source, 2), 1..7);
        assert_eq!(around(source, 7), 7..11);
        assert_eq!(around(source, 8), 8..9);
        assert_eq!(around(source, 11), 11..13);
        assert_eq!(around(source, 13), 13..15);
        assert_eq!(around("", 3), 0..0);
    }

    #[test]
    fn removes_the_margin() {
        assert_eq!(without_margin(&["  a", "", "    b"]), "a\n\n  b");
    }
}
