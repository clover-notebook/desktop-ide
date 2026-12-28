//! Small pieces that every part of the window uses.

use clover_settings::commands::Command;
use clover_settings::themes::Color;
use clover_workspace::compare::Change;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{prelude::*, *};

use crate::look::{c, look, u};
use crate::preferences::{Do, shortcut};

pub fn row() -> Div {
    div().flex().items_center()
}

pub fn column() -> Div {
    div().flex().flex_col()
}

pub fn icon(name: &str, size: f32, color: Color) -> Svg {
    svg()
        .path(SharedString::from(format!("icons/{name}.svg")))
        .size(u(size))
        .flex_none()
        .text_color(c(color))
}

pub fn text(words: impl Into<SharedString>, size: f32, color: Color) -> Div {
    div()
        .text_size(u(size))
        .text_color(c(color))
        .whitespace_nowrap()
        .child(words.into())
}

/// Text that continues on the next line.
pub fn paragraph(words: impl Into<SharedString>, size: f32, color: Color) -> Div {
    div()
        .text_size(u(size))
        .line_height(relative(1.5))
        .text_color(c(color))
        .child(words.into())
}

/// How many lines a change added and removed, such as "+3 −1".
pub fn changed_lines(change: Change, cx: &App) -> Div {
    let look = look(cx);
    let count = |sign: char, lines: usize, color| {
        (lines > 0)
            .then(|| text(format!("{sign}{lines}"), 11.5, color).font(look.code_font.clone()))
    };
    row()
        .flex_none()
        .gap(u(6.))
        .children(count('+', change.added, look.accent))
        .children(count('−', change.removed, look.bad))
}

/// The title of a panel.
pub fn heading(words: &str, cx: &App) -> Div {
    text(words.to_uppercase(), 11., look(cx).muted)
        .font(look(cx).code_font.clone())
        .font_weight(FontWeight::MEDIUM)
}

pub fn logo(size: f32, cx: &App) -> Div {
    let look = look(cx);
    // The colors of the brand, in every theme.
    let hearts = Color(if look.dark { 0x0ae2_a2ff } else { 0x0083_5dff });
    let part = |path: &'static str, color| {
        svg()
            .path(path)
            .absolute()
            .size(u(size))
            .text_color(c(color))
    };
    div()
        .relative()
        .size(u(size))
        .flex_none()
        .child(part("clover/c.svg", look.fg))
        .child(part("clover/hearts.svg", hearts))
}

/// What a button says when the pointer rests on it, with its shortcut.
pub fn hint_of(words: &str, command: Option<Command>, cx: &App) -> SharedString {
    match command.and_then(|command| shortcut(command, cx)) {
        Some(keys) => format!("{words}  ({keys})").into(),
        None => words.to_owned().into(),
    }
}

pub fn hint(words: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let words = words.into();
    move |window, cx| Tooltip::new(words.clone()).build(window, cx)
}

/// A square button with an icon. The caller says what a click does.
pub fn icon_button(id: impl Into<ElementId>, name: &str, words: &str, cx: &App) -> Stateful<Div> {
    bare_button(id, name, words, cx).tooltip(hint(words.to_owned()))
}

fn bare_button(id: impl Into<ElementId>, name: &str, words: &str, cx: &App) -> Stateful<Div> {
    let look = look(cx);
    let hover = c(look.hover);
    row()
        .id(id)
        .justify_center()
        .size(u(28.))
        .flex_none()
        .rounded(u(7.))
        .hover(move |style| style.bg(hover))
        .role(Role::Button)
        .aria_label(words.to_owned())
        .child(icon(name, 16., look.muted))
}

/// What people see under the pointer while they move something.
pub fn carried(name: SharedString, cx: &App) -> Div {
    let look = look(cx);
    let label = row()
        .h(u(32.))
        .px(u(13.))
        .rounded(u(8.))
        .bg(c(look.panel))
        .border_1()
        .border_color(c(look.line))
        .child(text(name, 13., look.fg));
    // Beside the pointer, so that the place under it stays readable.
    div().pl(u(16.)).pt(u(12.)).child(label)
}

/// A square button that runs a command.
pub fn command_button(name: &str, command: Command, cx: &App) -> Stateful<Div> {
    let words = command.label().trim_end_matches('…');
    bare_button(command.id(), name, words, cx)
        .tooltip(hint(hint_of(words, Some(command), cx)))
        .on_click(move |_, window, cx| window.dispatch_action(Box::new(Do(command)), cx))
}

/// Shows which button the keyboard is on.
fn ring(color: Color) -> impl FnOnce(StyleRefinement) -> StyleRefinement {
    move |style| style.border_1().border_color(c(color))
}

/// The main button of a place, filled with the color of the theme.
pub fn main_button(id: impl Into<ElementId>, name: &str, words: &str, cx: &App) -> Stateful<Div> {
    let look = look(cx);
    let hover = c(look.solid_hover);
    row()
        .id(id)
        .gap(u(8.))
        .h(u(30.))
        .px(u(14.))
        .flex_none()
        .rounded(u(8.))
        .bg(c(look.solid))
        .hover(move |style| style.bg(hover))
        .role(Role::Button)
        .aria_label(words.to_owned())
        .focus_visible(ring(look.fg))
        .when(!name.is_empty(), |button| {
            button.child(icon(name, 14., look.on_solid))
        })
        .child(text(words.to_owned(), 13., look.on_solid).font_weight(FontWeight::SEMIBOLD))
}

pub fn quiet_button(id: impl Into<ElementId>, name: &str, words: &str, cx: &App) -> Stateful<Div> {
    let look = look(cx);
    let hover = c(look.hover);
    row()
        .id(id)
        .gap(u(8.))
        .h(u(30.))
        .px(u(12.))
        .flex_none()
        .rounded(u(8.))
        .border_1()
        .border_color(c(look.line))
        .hover(move |style| style.bg(hover))
        .role(Role::Button)
        .aria_label(words.to_owned())
        .focus_visible(ring(look.accent))
        .when(!name.is_empty(), |button| {
            button.child(icon(name, 14., look.soft))
        })
        .child(text(words.to_owned(), 13., look.fg))
}

/// The sign of a file, by its name.
pub fn file_icon(name: &str, size: f32, cx: &App) -> AnyElement {
    let look = look(cx);
    let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);
    let letters = |first: &'static str, second: &'static str, color: Color| {
        let font = look.code_font.clone();
        row()
            .w(u(size))
            .flex_none()
            .child(
                text(first, size * 0.8, color)
                    .font(font.clone())
                    .font_weight(FontWeight::BOLD),
            )
            .child(text(second, size * 0.58, color).font(font))
            .into_any_element()
    };
    let sign = |name: &str| icon(name, size, look.muted).into_any_element();
    match (name, extension.to_ascii_lowercase().as_str()) {
        ("CMakeLists.txt" | "meson.build" | "Makefile" | "makefile" | "GNUmakefile", _)
        | (_, "cmake" | "mk") => sign("file-cog"),
        (_, "c") => letters("C", "", look.type_),
        (_, "cpp" | "cc" | "cxx" | "c++" | "cppm" | "ixx") => letters("C", "+", look.type_),
        (_, "h" | "hpp" | "hh" | "hxx" | "h++" | "inl" | "ipp") => letters("H", "", look.meta),
        (_, "ccnb" | "cppcnb") => logo(size, cx).into_any_element(),
        (_, "json" | "jsonc") => sign("file-braces"),
        (_, "md" | "txt" | "pdf" | "log") => sign("file-text"),
        (_, "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "svg" | "ico") => sign("image"),
        _ => sign("file"),
    }
}
