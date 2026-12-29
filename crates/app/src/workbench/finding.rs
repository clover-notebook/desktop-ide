//! Find in a file goes on after its bar is closed: the cursor is at the match, and
//! Find next looks for the same words again, also in another file.

use std::ops::Range;

use clover_settings::commands::Command;
use clover_words::t;
use gpui_kit::component::input::EditorState;
use gpui_kit::{prelude::*, *};

use super::Workbench;
use crate::ask::tell;
use crate::document::Document;
use crate::preferences::settings;

/// What someone looked for last, in any file.
#[derive(Clone, Default, PartialEq)]
struct Last {
    words: String,
    ignores_case: bool,
    whole_word: bool,
}

impl Global for Last {}

/// The words and which of the matches is chosen.
type Seen = Option<(Last, usize)>;

fn seen(editor: &EditorState) -> Seen {
    let search = editor.search_session();
    let last = Last {
        words: search.query.clone(),
        ignores_case: search.case_insensitive,
        whole_word: search.is_whole_word(),
    };
    search
        .open
        .then(|| (last, search.matcher.current_match_index()))
}

/// The bar of the toolkit leaves the cursor where it was before, so that people can't
/// change what they found. This puts it there once the bar closes.
pub fn follow(editor: &Entity<EditorState>, cx: &mut Context<Document>) -> Subscription {
    let mut opened: Seen = None;
    let mut before: Seen = None;
    cx.observe(editor, move |_, editor, cx| {
        let now = seen(editor.read(cx));
        match (&before, &now) {
            (None, Some(_)) => opened = now.clone(),
            (Some((last, _)), None) => {
                if !last.words.is_empty() {
                    cx.set_global(last.clone());
                }
                // Someone who only opened the bar stays where they are.
                if before != opened {
                    let matches = editor.read(cx).search_session();
                    let index = matches.matcher.current_match_index();
                    let chosen = matches.matcher.matched_ranges().get(index).cloned();
                    if let Some(chosen) = chosen {
                        editor.update(cx, |editor, cx| select(editor, chosen, cx));
                    }
                }
            }
            _ => {}
        }
        before = now;
    })
}

fn select(editor: &mut EditorState, range: Range<usize>, cx: &mut Context<EditorState>) {
    // For Vim, a selection would mean that every key changes it.
    let end = if settings(cx).editor.vim {
        range.start
    } else {
        range.end
    };
    editor.set_selected_range(range.start..end, cx);
}

/// The match after what is selected or the one before it, around the ends of the text.
fn next(matches: &[Range<usize>], chosen: &Range<usize>, is_forward: bool) -> Option<Range<usize>> {
    let found = if is_forward {
        let from = matches.partition_point(|found| found.start < chosen.end);
        matches.get(from).or(matches.first())
    } else {
        let until = matches.partition_point(|found| found.start < chosen.start);
        matches[..until].last().or(matches.last())
    };
    found.cloned()
}

impl Workbench {
    pub(super) fn find_again(
        &mut self,
        is_forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self.active_document() else {
            return;
        };
        let notebook = document.read(cx).notebook().cloned();
        if let Some(notebook) = notebook {
            let is_known = notebook.update(cx, |notebook, cx| {
                notebook.find_again(is_forward, window, cx)
            });
            if !is_known {
                self.run_command(Command::Find, window, cx);
            }
            return;
        }
        let Some(editor) = document.read(cx).editor().cloned() else {
            return;
        };
        let last = seen(editor.read(cx)).map(|(last, _)| last);
        let last = last.or_else(|| cx.try_global::<Last>().cloned());
        let Some(last) = last.filter(|last| !last.words.is_empty()) else {
            return self.run_command(Command::Find, window, cx);
        };
        let has_match = editor.update(cx, |editor, cx| {
            let is_open = editor.search_session().open;
            editor.set_search_whole_word(last.whole_word, cx);
            editor.set_search_query(last.words.clone(), last.ignores_case, cx);
            let matches = editor.search_session().matcher.matched_ranges();
            let mut chosen = editor.selected_range();
            if settings(cx).editor.vim {
                // There, only the start of the last match is chosen.
                chosen.end = chosen.end.max(chosen.start + 1);
            }
            let found = next(&matches, &chosen, is_forward);
            if !is_open {
                // Only the bar shows all matches.
                editor.close_search(cx);
            }
            let has_match = found.is_some();
            if let Some(found) = found {
                select(editor, found, cx);
            }
            has_match
        });
        if !has_match {
            tell(
                t!("“{words}” isn't in this file.", words = last.words),
                window,
                cx,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn goes_around_the_ends() {
        let matches = [2..4, 10..12, 20..22];
        assert_eq!(next(&matches, &(0..0), true), Some(2..4));
        assert_eq!(next(&matches, &(2..4), true), Some(10..12));
        assert_eq!(next(&matches, &(2..2), true), Some(2..4));
        assert_eq!(next(&matches, &(20..22), true), Some(2..4));
        assert_eq!(next(&matches, &(20..22), false), Some(10..12));
        assert_eq!(next(&matches, &(2..4), false), Some(20..22));
        assert_eq!(next(&[], &(2..4), true), None);
    }
}
