//! How fast programs were, one measurement below the other. What starts them is in
//! `workbench/speed.rs`.

use std::cmp::Ordering;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use clover_settings::commands::Command;
use clover_tests::speed::Speed;
use clover_words::{plural, t};
use gpui_kit::{prelude::*, *};

use crate::history_panel::clock;
use crate::look::{Look, c, look, u};
use crate::sides::Sides;
use crate::widgets::{column, command_button, hint, icon_button, row, text};

/// More of them only make the list long.
const MOST: usize = 50;

/// What was measured.
#[derive(Clone, PartialEq)]
pub struct Subject {
    pub main: PathBuf,
    /// The project can build several programs from one file.
    pub program: Option<String>,
    pub title: String,
    /// How many inputs each round tried. Without any, the program ran alone.
    pub inputs: usize,
}

#[derive(Clone)]
pub struct Build {
    /// Such as "-O2", or the kind of build that the project has.
    pub level: String,
    pub compiler: String,
}

struct Measured {
    subject: Subject,
    build: Build,
    when: SystemTime,
    speed: Speed,
}

#[derive(Default)]
pub struct SpeedPanel {
    /// The newest first.
    all: Vec<Measured>,
    /// What runs now, and how long its rounds took until now.
    now: Option<(Subject, Build, Vec<Duration>)>,
}

impl SpeedPanel {
    pub fn is_empty(&self) -> bool {
        self.all.is_empty() && self.now.is_none()
    }

    pub fn start(&mut self, subject: Subject, build: Build, cx: &mut Context<Self>) {
        self.now = Some((subject, build, Vec::new()));
        cx.notify();
    }

    pub fn add_round(&mut self, time: Duration, cx: &mut Context<Self>) {
        if let Some((.., times)) = &mut self.now {
            times.push(time);
            cx.notify();
        }
    }

    /// Keeps what is known, or forgets it if the program failed or someone stopped it.
    pub fn end(&mut self, is_whole: bool, cx: &mut Context<Self>) {
        let now = self.now.take().filter(|_| is_whole);
        if let Some((subject, build, times)) = now
            && let Some(speed) = Speed::of(&times)
        {
            let when = SystemTime::now();
            let measured = Measured {
                subject,
                build,
                when,
                speed,
            };
            self.all.insert(0, measured);
            self.all.truncate(MOST);
        }
        cx.notify();
    }

    /// The one before of the same program with the same inputs.
    fn before(&self, index: usize) -> Option<&Measured> {
        let subject = &self.all[index].subject;
        let mut older = self.all[index + 1..].iter();
        older.find(|older| older.subject == *subject)
    }

    fn render_line(&self, index: usize, longest: f64, look: &Look) -> impl IntoElement + use<> {
        let measured = &self.all[index];
        let speed = &measured.speed;
        let (from, to) = speed.half();
        let part = |time: f64| relative((time / longest) as f32);
        let verdict = self.before(index).map(|before| {
            let (order, times) = speed.compared(&before.speed);
            let level = Some(&before.build.level).filter(|it| **it != measured.build.level);
            let times = format!("{times:.2}");
            match (order, level) {
                (Ordering::Less, None) => {
                    (t!("{times} times faster than before", times), look.accent)
                }
                (Ordering::Less, Some(level)) => (
                    t!("{times} times faster than with {level}", times, level),
                    look.accent,
                ),
                (Ordering::Greater, None) => {
                    (t!("{times} times slower than before", times), look.warn)
                }
                (Ordering::Greater, Some(level)) => (
                    t!("{times} times slower than with {level}", times, level),
                    look.warn,
                ),
                (Ordering::Equal, None) => (t("As fast as before").to_owned(), look.muted),
                (Ordering::Equal, Some(level)) => {
                    (t!("As fast as with {level}", level), look.muted)
                }
            }
        });
        let title = &measured.subject.title;
        let what = match measured.subject.inputs {
            0 => title.clone(),
            inputs => {
                let inputs = plural(inputs, "{count} input", "{count} inputs", &[]);
                format!("{title}, {inputs}")
            }
        };
        let Build { level, compiler } = &measured.build;
        let build = format!("{level}, {compiler}");
        let rounds = plural(speed.rounds(), "{count} run", "{count} runs", &[]);
        let details = t!(
            "{rounds}, from {shortest} to {longest}. Half of them took {from} to {to}.",
            rounds,
            shortest = in_words(speed.shortest()),
            longest = in_words(speed.longest()),
            from = in_words(from),
            to = in_words(to)
        );
        let hover = c(look.hover);
        row()
            .id(("speed", index))
            .h(u(30.))
            .w_full()
            .px(u(16.))
            .gap(u(14.))
            .hover(move |style| style.bg(hover))
            .tooltip(hint(details))
            .child(
                text(in_words(speed.usual()), 13., look.fg)
                    .w(u(76.))
                    .flex_none(),
            )
            .child(
                div()
                    .relative()
                    .w(u(220.))
                    .h(u(8.))
                    .flex_none()
                    .rounded(u(4.))
                    .bg(c(look.hover))
                    .child(
                        div()
                            .h_full()
                            .rounded(u(4.))
                            .w(part(speed.usual()))
                            .bg(c(look.accent)),
                    )
                    // How much the rounds differ.
                    .child(
                        div()
                            .absolute()
                            .top(u(-2.))
                            .h(u(12.))
                            .start(part(from))
                            .w(part(to - from))
                            .min_w(u(1.5))
                            .bg(c(look.fg).opacity(0.35)),
                    ),
            )
            .child(text(what, 12.5, look.soft).min_w_0().truncate())
            .child(text(build, 12., look.muted).flex_none())
            .child(text(clock(measured.when), 12., look.hint).flex_none())
            .child(div().flex_1())
            .children(verdict.map(|(words, color)| text(words, 12.5, color).flex_none()))
    }
}

/// Such as "850 µs", "12.4 ms" or "1.25 s".
fn in_words(seconds: f64) -> String {
    let (amount, unit) = match seconds {
        ..0.001 => (seconds * 1e6, "µs"),
        ..1. => (seconds * 1e3, "ms"),
        _ => (seconds, "s"),
    };
    let digits = match amount {
        ..10. => 2,
        ..100. => 1,
        _ => 0,
    };
    format!("{amount:.digits$} {unit}")
}

impl Render for SpeedPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let about = match &self.now {
            Some((subject, build, times)) => {
                let runs = plural(times.len(), "{count} run", "{count} runs", &[]);
                let title = subject.title.clone();
                t!("Measuring {title}, {level}: {runs}", title, level = build.level, runs)
            }
            None => t("The time of one run, from its start to its end. The program runs until its speed is known.").to_owned(),
        };
        let is_running = self.now.is_some();
        let head = row()
            .flex_none()
            .h(u(34.))
            .px(u(16.))
            .gap(u(6.))
            .child(text(about, 12.5, look.muted).flex_1().min_w_0().truncate())
            .map(|head| match is_running {
                true => head.child(command_button("square", Command::Stop, cx)),
                false => {
                    head.child(command_button("rotate-ccw", Command::RunTimed, cx))
                        .child(command_button("gauge", Command::CompareLevels, cx))
                        .child(
                            icon_button("forget-speed", "trash", t("Forget these times"), cx)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.all.clear();
                                    cx.notify();
                                })),
                        )
                }
            });
        let times = self.all.iter().map(|it| it.speed.half().1);
        let longest = times.fold(f64::MIN_POSITIVE, f64::max);
        let lines: Vec<_> = (0..self.all.len())
            .map(|index| self.render_line(index, longest, &look))
            .collect();
        column().size_full().child(head).child(
            div()
                .id("speeds")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .children(lines),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn writes_times_with_three_digits() {
        assert_eq!(in_words(0.00085), "850 µs");
        assert_eq!(in_words(0.01244), "12.4 ms");
        assert_eq!(in_words(0.0034), "3.40 ms");
        assert_eq!(in_words(0.25), "250 ms");
        assert_eq!(in_words(1.254), "1.25 s");
    }
}
