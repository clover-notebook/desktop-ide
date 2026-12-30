//! Commands that change what is selected, or the selected lines.

use std::ops::Range;

use clover_settings::commands::Command;
use gpui_kit::component::input::{EditorState, RopeExt};
use gpui_kit::*;

use super::Workbench;
use crate::{brackets, edits, finish};

/// The selections before each one that was made larger, to go back.
#[derive(Default)]
pub struct Grown {
    editor: Option<EntityId>,
    before: Vec<Range<usize>>,
    now: Range<usize>,
}

impl Grown {
    fn fits(&self, editor: EntityId, now: &Range<usize>) -> bool {
        self.editor == Some(editor) && self.now == *now
    }
}

impl Workbench {
    pub(super) fn run_selection_command(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self.active_document() else {
            return;
        };
        let document = document.read(cx);
        let (sign, around) = (document.comment_sign(), document.block_comment_signs());
        let Some(editor) = document.editor_in_use(cx) else {
            return;
        };
        let tabs = document.tabs_of(editor.read(cx).text(), cx);
        let step = if tabs.hard_tabs {
            "\t".to_owned()
        } else {
            " ".repeat(tabs.tab_size)
        };
        let ending = document.path.extension().and_then(|ending| ending.to_str());
        let is_header = ending.is_some_and(|ending| ending.starts_with('h'));
        match command {
            Command::GrowSelection => self.grow_selection(&editor, sign, cx),
            Command::ShrinkSelection => self.shrink_selection(&editor, cx),
            Command::SelectNext => editor.update(cx, select_next),
            Command::SelectEverywhere => editor.update(cx, select_everywhere),
            Command::MatchingBracket => editor.update(cx, |editor, cx| {
                let source = editor.text().to_string();
                if let Some(at) = brackets::matching(&source, editor.cursor(), sign) {
                    let place = editor.text().offset_to_position(at);
                    editor.set_cursor_position(place, window, cx);
                }
            }),
            Command::DeleteLine => self.edit(window, cx, |text, at| {
                (!text.is_empty()).then(|| edits::delete_lines(text, at))
            }),
            Command::FinishLine => self.edit(window, cx, |text, at| {
                Some(finish::finish(text, at, &step, is_header))
            }),
            Command::JoinLines => self.edit(window, cx, edits::join_lines),
            Command::SortLines => self.edit(window, cx, edits::sort_lines),
            Command::ChangeCase => self.edit(window, cx, edits::change_case),
            Command::BlockComment => self.edit(window, cx, |text, at| {
                Some(match around {
                    Some(signs) => edits::block_comment(text, at, signs),
                    None => edits::toggle_comment(text, at, sign),
                })
            }),
            Command::FoldAll => editor.update(cx, |editor, cx| editor.fold_all(cx)),
            Command::UnfoldAll => editor.update(cx, |editor, cx| editor.unfold_all(cx)),
            _ => {}
        }
    }

    fn grow_selection(&mut self, editor: &Entity<EditorState>, sign: &str, cx: &mut App) {
        editor.update(cx, |state, cx| {
            let now = state.selected_range();
            let next = brackets::grow(&state.text().to_string(), &now, sign);
            if next == now {
                return;
            }
            if !self.grown.fits(editor.entity_id(), &now) {
                self.grown = Grown::default();
            }
            self.grown.editor = Some(editor.entity_id());
            self.grown.before.push(now);
            self.grown.now = next.clone();
            state.set_selected_range(next, cx);
        });
    }

    fn shrink_selection(&mut self, editor: &Entity<EditorState>, cx: &mut App) {
        editor.update(cx, |state, cx| {
            let now = state.selected_range();
            let before = match self.grown.fits(editor.entity_id(), &now) {
                true => self.grown.before.pop(),
                false => None,
            };
            let Some(before) = before else { return };
            self.grown.now = before.clone();
            state.set_selected_range(before, cx);
        });
    }
}

/// Every place where the words are, without those inside of longer names if a cursor
/// chose the name.
fn places(source: &str, words: &str, is_name: bool) -> Vec<Range<usize>> {
    let is_word = |letter: char| letter.is_alphanumeric() || letter == '_';
    let found = source.match_indices(words);
    let found = found.map(|(at, words)| at..at + words.len());
    found
        .filter(|range| {
            let before = source[..range.start].chars().next_back();
            let after = source[range.end..].chars().next();
            !is_name || !before.is_some_and(is_word) && !after.is_some_and(is_word)
        })
        .collect()
}

/// The name that a cursor touches, or nothing between names.
fn name_at(source: &str, at: usize) -> Option<Range<usize>> {
    let is_word = |letter: &char| letter.is_alphanumeric() || *letter == '_';
    let before = source[..at].chars().rev().take_while(is_word);
    let after = source[at..].chars().take_while(is_word);
    let start = at - before.map(char::len_utf8).sum::<usize>();
    let end = at + after.map(char::len_utf8).sum::<usize>();
    (start < end).then_some(start..end)
}

/// The first time it selects the name, and then one place more each time.
fn select_next(editor: &mut EditorState, cx: &mut Context<EditorState>) {
    let source = editor.text().to_string();
    let selected = editor.selections();
    let Some((last, _)) = selected.last().cloned() else {
        return;
    };
    if last.is_empty() {
        if let Some(name) = name_at(&source, last.start) {
            editor.set_selected_range(name, cx);
        }
        return;
    }
    let places = places(&source, &source[last.clone()], false);
    let is_free = |place: &&Range<usize>| {
        let mut selected = selected.iter();
        selected.all(|(range, _)| range.end <= place.start || place.end <= range.start)
    };
    let later = places.iter().filter(|place| place.start >= last.end);
    // From the start again, once the end was reached.
    let next = later.chain(&places).find(is_free);
    if let Some(next) = next {
        editor.add_selection(next.clone(), cx);
    }
}

fn select_everywhere(editor: &mut EditorState, cx: &mut Context<EditorState>) {
    let source = editor.text().to_string();
    let chosen = editor.selected_range();
    let is_name = chosen.is_empty();
    let chosen = match is_name {
        true => name_at(&source, chosen.start),
        false => Some(chosen),
    };
    let Some(chosen) = chosen else { return };
    let mut places = places(&source, &source[chosen.clone()], is_name);
    // The view stays where it is, at the first of them.
    if let Some(first) = places.iter().position(|place| *place == chosen) {
        places.rotate_left(first);
    }
    let places = places.into_iter().map(|place| (place, false)).collect();
    editor.set_selections(places, cx);
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn finds_places() {
        let source = "é = né + é; é_ = é";
        assert_eq!(places(source, "é", true), [0..2, 11..13, 21..23]);
        assert_eq!(places(source, "é", false).len(), 5);
        assert_eq!(name_at(source, 6), Some(5..8));
        assert_eq!(name_at(source, 3), None);
    }
}
