//! A Markdown file as people read it. It follows the text in the editor.

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use clover_markdown::find_heading;
use gpui_kit::component::input::{EditorState, InputEvent};
use gpui_kit::component::text::{TextView, TextViewState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{prelude::*, *};
use serde::{Deserialize, Serialize};

use crate::document::{replace_text, same_place};
use crate::look::u;
use crate::markdown::{self, Folders, Link, OnLink};

/// Long enough to not read a long text again after every key.
const PAUSE: Duration = Duration::from_millis(120);
const FRAME: Duration = Duration::from_millis(16);
/// Longer lines are hard to read.
const WIDEST: f32 = 900.;
const LINE: f32 = 40.;

/// What is seen of a file that has a page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Shown {
    Text,
    Both,
    #[default]
    Page,
}

pub enum PageEvent {
    /// A file on this computer, and the place in it.
    Open(PathBuf, Option<String>),
}

/// Where the page goes once it knows how long it is.
enum Goal {
    /// The part of the way down.
    Part(f64),
    Heading(String),
}

pub struct MarkdownPage {
    editor: Entity<EditorState>,
    view: Entity<TextViewState>,
    pub folders: Folders,
    /// The text is seen too.
    pub is_beside: bool,
    goal: Option<Goal>,
    /// How far down the editor was when the page last followed it.
    followed: f64,
    reading: Option<Task<()>>,
    width: Pixels,
    _changes: [Subscription; 2],
}

impl EventEmitter<PageEvent> for MarkdownPage {}

impl Focusable for MarkdownPage {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.view.read(cx).focus_handle().clone()
    }
}

impl MarkdownPage {
    pub fn new(editor: Entity<EditorState>, folders: Folders, cx: &mut Context<Self>) -> Self {
        let source = editor.read(cx).text().to_string();
        let changes = [
            cx.subscribe(&editor, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.read_soon(cx);
                }
            }),
            cx.observe(&editor, |this, _, cx| this.follow(cx)),
        ];
        let followed = part_of(&editor, cx);
        Self {
            view: cx.new(|cx| TextViewState::markdown(&source, cx)),
            editor,
            folders,
            is_beside: false,
            goal: (followed > 0.).then_some(Goal::Part(followed)),
            followed,
            reading: None,
            width: px(0.),
            _changes: changes,
        }
    }

    fn read_soon(&mut self, cx: &mut Context<Self>) {
        self.reading = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let _ = this.update(cx, |this, cx| {
                let source = this.editor.read(cx).text().to_string();
                this.view.update(cx, |view, cx| view.set_text(&source, cx));
            });
        }));
    }

    /// Scrolls with the editor beside it.
    fn follow(&mut self, cx: &mut Context<Self>) {
        if !self.is_beside {
            return;
        }
        let part = part_of(&self.editor, cx);
        if (part - self.followed).abs() > 0.000_1 {
            self.followed = part;
            self.goal = Some(Goal::Part(part));
            cx.notify();
        }
    }

    pub fn go_to_heading(&mut self, name: String, cx: &mut Context<Self>) {
        self.goal = Some(Goal::Heading(name));
        cx.notify();
    }

    /// Takes the editor to where the page was scrolled, before only the text is seen.
    pub fn leave(&self, cx: &mut App) {
        let part = self.part(cx);
        if (part - self.followed).abs() < 0.01 {
            return;
        }
        // An editor that was never seen only knows its height once it is drawn.
        let editor = self.editor.downgrade();
        cx.spawn(async move |cx| {
            for _ in 0..20 {
                let is_there = editor.update(cx, |editor, cx| {
                    let most = scrolled_at_the_end(editor);
                    editor.set_scroll_y_f64(-part * most, cx);
                    cx.notify();
                    most > 0.
                });
                if is_there.unwrap_or(true) {
                    return;
                }
                cx.background_executor().timer(FRAME).await;
            }
        })
        .detach();
    }

    fn part(&self, cx: &App) -> f64 {
        let list = self.view.read(cx).list_state();
        let most = list.max_offset_for_scrollbar().y;
        let now = -list.scroll_px_offset_for_scrollbar().y;
        if most > px(0.) {
            f64::from(now / most)
        } else {
            0.
        }
    }

    /// Returns false while the page isn't laid out yet.
    fn reach(&mut self, cx: &mut Context<Self>) -> bool {
        let view = self.view.read(cx);
        let list = view.list_state();
        if view.is_parsing() || list.viewport_bounds().size.height == px(0.) {
            return false;
        }
        match self.goal.take() {
            Some(Goal::Part(part)) => {
                let most = list.max_offset_for_scrollbar().y;
                list.set_offset_from_scrollbar(point(px(0.), -most * part as f32));
            }
            Some(Goal::Heading(name)) => {
                let source = self.editor.read(cx).text().to_string();
                let Some(at) = find_heading(&source, &name) else {
                    return true;
                };
                let Some(place) = view.rendered_text().range_for_source(at..at + 1) else {
                    return true;
                };
                // From the end, so that the heading is at the top of the window.
                let most = list.max_offset_for_scrollbar().y;
                list.set_offset_from_scrollbar(point(px(0.), -most));
                self.view.update(cx, |view, cx| {
                    let _ = view.reveal_range(place, cx);
                });
            }
            None => {}
        }
        true
    }

    fn follow_link(&mut self, address: &str, cx: &mut Context<Self>) {
        match self.folders.link(address) {
            Link::Here(name) => self.go_to_heading(name, cx),
            Link::File(path, place) => cx.emit(PageEvent::Open(path, place)),
            Link::Web => cx.open_url(address),
            Link::Unknown => {}
        }
    }

    fn check(
        &self,
        mark: Range<usize>,
        checked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let source = self.editor.read(cx).text().to_string();
        if let Some(text) = checked_text(&source, mark, checked) {
            replace_text(&self.editor, text, same_place, window, cx);
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let keys = &event.keystroke;
        let held = keys.modifiers;
        if held.control || held.alt || held.platform {
            return;
        }
        let list = self.view.read(cx).list_state();
        let screen = list.viewport_bounds().size.height * 0.9;
        match keys.key.as_str() {
            "down" => list.scroll_by(px(LINE)),
            "up" => list.scroll_by(px(-LINE)),
            "space" if held.shift => list.scroll_by(-screen),
            "pagedown" | "space" => list.scroll_by(screen),
            "pageup" => list.scroll_by(-screen),
            "home" => list.set_offset_from_scrollbar(point(px(0.), px(0.))),
            "end" => {
                let most = list.max_offset_for_scrollbar().y;
                list.set_offset_from_scrollbar(point(px(0.), -most));
            }
            _ => return,
        }
        cx.stop_propagation();
        self.view.update(cx, |_, cx| cx.notify());
    }
}

impl Render for MarkdownPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.goal.is_some() && !self.reach(cx) {
            let this = cx.weak_entity();
            window.on_next_frame(move |_, cx| {
                let _ = this.update(cx, |_, cx| cx.notify());
            });
        }
        let folders = self.folders.clone();
        let (link, task) = (cx.weak_entity(), cx.weak_entity());
        let on_link: OnLink = Arc::new(move |address, _, cx| {
            let _ = link.update(cx, |this, cx| this.follow_link(address, cx));
        });
        let side = ((self.width - u(WIDEST).to_pixels(window.rem_size())) / 2.)
            .max(u(28.).to_pixels(window.rem_size()));
        let view = markdown::dressed(TextView::new(&self.view), folders, Some(on_link), cx)
            .scrollable(true)
            .size_full()
            .px(side)
            .link_tooltip(|address, window, cx| Tooltip::new(address.clone()).build(window, cx))
            .on_task_toggle(move |event, window, cx| {
                let _ = task.update(cx, |this, cx| {
                    this.check(event.marker_range(), event.checked(), window, cx);
                });
            });
        let measured = cx.weak_entity();
        // The page is in the middle, but it scrolls with its whole width.
        let measure = canvas(
            move |bounds, window, cx| {
                window.defer(cx, move |_, cx| {
                    let _ = measured.update(cx, |this, cx| {
                        if this.width != bounds.size.width {
                            this.width = bounds.size.width;
                            cx.notify();
                        }
                    });
                });
            },
            |_, (), _, _| {},
        );
        div()
            .id("markdown-page")
            .relative()
            .size_full()
            .on_key_down(cx.listener(Self::on_key))
            .on_scroll(cx.listener(move |this, event: &ScrollEvent, window, cx| {
                let list = this.view.read(cx).list_state();
                // Over the page, it scrolls by itself.
                let across = event.position.x - list.viewport_bounds().left();
                if across < px(0.) || across > list.viewport_bounds().size.width {
                    list.scroll_by(-event.delta.pixel_delta(window.line_height()).y);
                    this.view.update(cx, |_, cx| cx.notify());
                }
            }))
            .child(measure.absolute().inset_0())
            .child(view)
    }
}

/// How far down the editor is, from 0 to 1.
fn part_of(editor: &Entity<EditorState>, cx: &App) -> f64 {
    let editor = editor.read(cx);
    let most = scrolled_at_the_end(editor);
    if most > 1. {
        (-editor.scroll_y_f64() / most).clamp(0., 1.)
    } else {
        0.
    }
}

/// How far the editor is scrolled when its last line is at the lower edge.
fn scrolled_at_the_end(editor: &EditorState) -> f64 {
    let (Some(rows), Some(line)) = (editor.visible_row_range(), editor.line_height()) else {
        return 0.;
    };
    let visible = rows.len() as f64 * f64::from(f32::from(line));
    // An editor can scroll on for half its height.
    (editor.content_height_f64() - visible * 1.5).max(0.)
}

/// The text after a click on a checkbox. The page can be older than the text, so
/// nothing happens where there is no checkbox anymore.
fn checked_text(source: &str, mark: Range<usize>, checked: bool) -> Option<String> {
    let known = source.get(mark.clone())?;
    if !matches!(known, "[ ]" | "[x]" | "[X]") {
        return None;
    }
    let mut text = source.to_owned();
    text.replace_range(mark, if checked { "[x]" } else { "[ ]" });
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn checks_a_task() {
        let source = "- [ ] é\n- [x] b\n";
        assert_eq!(
            checked_text(source, 2..5, true).as_deref(),
            Some("- [x] é\n- [x] b\n")
        );
        assert_eq!(
            checked_text(source, 11..14, false).as_deref(),
            Some("- [ ] é\n- [ ] b\n")
        );
        assert_eq!(checked_text(source, 3..6, true), None);
        assert_eq!(checked_text(source, 90..93, true), None);
    }
}
