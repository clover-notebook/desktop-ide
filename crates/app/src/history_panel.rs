//! The versions of the open file, newest first.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use clover_words::t;
use clover_workspace::compare::{self, Change};
use clover_workspace::history::{History, Version};
use clover_workspace::text;
use gpui_kit::{prelude::*, *};
use jiff::ZonedDateTime;
use jiff::civil::Date;
use jiff::tz::TimeZone;

use crate::dates;
use crate::document::Stores;
use crate::look::{c, look, u};
use crate::sides::Sides;
use crate::widgets::{
    Reachable, changed_lines, column, file_icon, heading, icon, icon_button, paragraph, row,
    text as words,
};

pub enum HistoryEvent {
    /// Shows what changed between a version and the text now.
    Compare(PathBuf, Version),
    GoBack(PathBuf, Version),
    /// Opens a version as a new file.
    Copy(PathBuf, Version),
    /// The text that is being edited.
    ShowFile(PathBuf),
}

/// What the panel is about.
#[derive(Clone, Default, PartialEq)]
pub struct Subject {
    pub file: Option<PathBuf>,
    /// Its text now isn't saved, so it is no version yet.
    pub dirty: bool,
    /// The version that is being compared.
    pub compared: Option<SystemTime>,
}

/// A version never changes, so what changed between two is found once.
type Changes = HashMap<(SystemTime, SystemTime), Change>;

#[derive(Default)]
struct Found {
    versions: Vec<Version>,
    /// The newest version is what the disk has.
    newest_is_now: bool,
}

#[derive(Default)]
pub struct HistoryPanel {
    subject: Subject,
    /// Nothing until the versions were looked up.
    found: Option<Found>,
    changes: Changes,
    looking: Option<Task<()>>,
}

impl EventEmitter<HistoryEvent> for HistoryPanel {}

impl HistoryPanel {
    pub fn show(&mut self, subject: Subject, cx: &mut Context<Self>) {
        if self.subject == subject {
            return;
        }
        let other_file = self.subject.file != subject.file;
        self.subject = subject;
        if other_file {
            self.found = None;
            self.changes.clear();
            self.refresh(cx);
        }
        cx.notify();
    }

    /// Looks for new versions, in the background.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(file) = self.subject.file.clone() else {
            self.looking = None;
            return;
        };
        let history = cx.global::<Stores>().history.clone();
        let known = self.changes.clone();
        self.looking = Some(cx.spawn(async move |this, cx| {
            let work = cx
                .background_executor()
                .spawn(async move { find(&history, &file) });
            let found = work.await;
            let versions = found.versions.clone();
            let shown = this.update(cx, |this, cx| {
                this.found = Some(found);
                cx.notify();
            });
            if shown.is_err() {
                return;
            }
            // Comparing takes longer than listing, so the numbers come after.
            let work = cx
                .background_executor()
                .spawn(async move { compare_all(&versions, known) });
            let changes = work.await;
            let _ = this.update(cx, |this, cx| {
                this.changes = changes;
                cx.notify();
            });
        }));
    }

    fn render_version(
        &self,
        file: &Path,
        index: usize,
        found: &Found,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = look(cx).clone();
        let version = &found.versions[index];
        let is_now = index == 0 && found.newest_is_now && !self.subject.dirty;
        let compared = self.subject.compared == Some(version.when);
        let change = found
            .versions
            .get(index + 1)
            .and_then(|before| self.changes.get(&(before.when, version.when)));
        let this = cx.entity();
        let event = |make: fn(PathBuf, Version) -> HistoryEvent| {
            let (this, file, version) = (this.clone(), file.to_owned(), version.clone());
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                cx.stop_propagation();
                this.update(cx, |_, cx| cx.emit(make(file.clone(), version.clone())));
            }
        };
        let time = clock(version.when);
        let buttons = row()
            .absolute()
            .end(u(8.))
            .gap(u(2.))
            .bg(c(look.side))
            .rounded(u(7.))
            .invisible()
            .group_hover("version", |style| style.visible())
            .child(
                icon_button(("copy", index), "copy", t("Open as a new file"), cx)
                    .size(u(24.))
                    .on_click(event(HistoryEvent::Copy)),
            )
            .child(
                icon_button(
                    ("back", index),
                    "rotate-ccw",
                    t("Go back to this version"),
                    cx,
                )
                .size(u(24.))
                .on_click(event(HistoryEvent::GoBack)),
            );
        let line = self
            .line(("version", index), compared, cx)
            .aria_label(t!("Version of {time}", time))
            .child(words(time, 13., look.fg))
            .when_some(change, |line, change| {
                line.child(if *change == Change::default() {
                    words(t("same text"), 12., look.hint)
                } else {
                    changed_lines(*change, cx)
                })
            })
            .when(index + 1 == found.versions.len(), |line| {
                line.child(words(t("first version"), 12., look.hint))
            })
            .child(div().flex_1());
        if is_now {
            let file = file.to_owned();
            line.child(words(t("Now"), 12., look.accent))
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(HistoryEvent::ShowFile(file.clone()));
                }))
                .into_any_element()
        } else {
            line.child(buttons)
                .on_click(event(HistoryEvent::Compare))
                .into_any_element()
        }
    }

    fn line(&self, id: impl Into<ElementId>, marked: bool, cx: &App) -> Stateful<Div> {
        let look = look(cx);
        let hover = c(look.hover);
        row()
            .id(id)
            .group("version")
            .relative()
            .h(u(30.))
            .w_full()
            .flex_none()
            .px(u(14.))
            .gap(u(10.))
            .role(Role::Button)
            .reachable(cx)
            .when(marked, |line| line.bg(c(look.accent).opacity(0.14)))
            .hover(move |style| style.bg(hover))
    }
}

fn find(history: &History, file: &Path) -> Found {
    let versions = history.versions(file);
    let newest = versions.first().and_then(|newest| newest.read().ok());
    Found {
        newest_is_now: newest.is_some() && newest == std::fs::read(file).ok(),
        versions,
    }
}

fn compare_all(versions: &[Version], mut known: Changes) -> Changes {
    let read = |version: &Version| Some(text::decode(&version.read().ok()?)?.source);
    let mut changes = Changes::new();
    // The text of the last version that was read, which the next pair needs too.
    let mut last: Option<(SystemTime, Option<String>)> = None;
    for pair in versions.windows(2) {
        let (after, before) = (&pair[0], &pair[1]);
        let key = (before.when, after.when);
        if let Some(change) = known.remove(&key) {
            changes.insert(key, change);
            continue;
        }
        let after = match last.take() {
            Some((when, text)) if when == after.when => text,
            _ => read(after),
        };
        let text = read(before);
        if let (Some(before), Some(after)) = (&text, &after) {
            changes.insert(key, compare::count(before, after));
        }
        last = Some((before.when, text));
    }
    changes
}

fn local(when: SystemTime) -> Option<ZonedDateTime> {
    Some(
        jiff::Timestamp::try_from(when)
            .ok()?
            .to_zoned_datetime(TimeZone::system()),
    )
}

/// Such as "14:05".
pub fn clock(when: SystemTime) -> String {
    local(when)
        .map(|when| when.strftime("%H:%M").to_string())
        .unwrap_or_default()
}

/// Such as "Yesterday" or "24 December".
pub fn day(when: SystemTime) -> String {
    local(when)
        .map(|when| day_name(when.date(), ZonedDateTime::now().date()))
        .unwrap_or_default()
}

fn day_name(day: Date, today: Date) -> String {
    if day == today {
        t("Today").into()
    } else if today.yesterday().is_ok_and(|yesterday| yesterday == day) {
        t("Yesterday").into()
    } else if day.year() == today.year() {
        dates::day_and_month(day)
    } else {
        dates::full(day)
    }
}

impl Render for HistoryPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let note = |words: &'static str| {
            div()
                .px(u(14.))
                .py(u(6.))
                .child(paragraph(words, 12.5, look.muted))
        };
        let mut list = column()
            .id("versions")
            .flex_1()
            .min_h_0()
            .pb(u(12.))
            .overflow_y_scroll();
        match (&self.subject.file, &self.found) {
            (None, _) => {
                list = list.child(note(
                    t("Open a saved file to see its earlier versions. The app keeps one each time it saves."),
                ));
            }
            (Some(_), None) => {}
            (Some(file), Some(found)) => {
                let name = file.file_name().unwrap_or_default().to_string_lossy();
                list = list.child(
                    row()
                        .px(u(14.))
                        .pb(u(6.))
                        .gap(u(8.))
                        .child(file_icon(&name, 14., cx))
                        .child(words(name.into_owned(), 13., look.soft).truncate()),
                );
                if self.subject.dirty {
                    let file = file.clone();
                    let line = self
                        .line("unsaved", false, cx)
                        .child(words(t("Not saved yet"), 13., look.fg))
                        .child(div().flex_1())
                        .child(words(t("Now"), 12., look.accent))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(HistoryEvent::ShowFile(file.clone()));
                        }));
                    list = list.child(line);
                }
                if found.versions.is_empty() {
                    list = list.child(note(
                        t("No earlier versions yet. The app keeps one each time it saves this file, for 90 days, and only on this computer."),
                    ));
                }
                let mut last = String::new();
                for (index, version) in found.versions.iter().enumerate() {
                    let day = day(version.when);
                    if day != last {
                        list = list.child(
                            row()
                                .px(u(14.))
                                .pt(u(10.))
                                .pb(u(4.))
                                .gap(u(6.))
                                .child(icon("clock", 12., look.hint))
                                .child(words(day.clone(), 12., look.muted)),
                        );
                        last = day;
                    }
                    list = list.child(self.render_version(file, index, found, cx));
                }
            }
        }
        column()
            .size_full()
            .child(
                row()
                    .h(u(38.))
                    .flex_none()
                    .px(u(14.))
                    .child(heading(t("History"), cx)),
            )
            .child(list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    use jiff::civil::date;

    #[test]
    fn names_days() {
        let today = date(2027, 1, 1);
        assert_eq!(day_name(today, today), "Today");
        assert_eq!(day_name(date(2026, 12, 31), today), "Yesterday");
        assert_eq!(day_name(date(2026, 12, 24), today), "24 December 2026");
        assert_eq!(day_name(date(2027, 1, 1), date(2027, 3, 1)), "1 January");
    }

    #[test]
    fn compares_each_version_with_the_one_before() {
        let folder = tempfile::tempdir().unwrap();
        let history = History::new(folder.path().join("history"));
        let file = folder.path().join("main.c");
        for text in ["a\n", "a\nb\n", "c\nb\n"] {
            history.keep(&file, text.as_bytes()).unwrap();
            // Versions are named after the millisecond.
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
        std::fs::write(&file, "c\nb\n").unwrap();
        let found = find(&history, &file);
        assert!(found.newest_is_now);
        let changes = compare_all(&found.versions, Changes::new());
        let of = |index: usize| {
            let key = (found.versions[index + 1].when, found.versions[index].when);
            let change = changes[&key];
            (change.added, change.removed)
        };
        assert_eq!((of(0), of(1)), ((1, 1), (1, 0)));
        std::fs::write(&file, "changed outside").unwrap();
        assert!(!find(&history, &file).newest_is_now);
    }
}
