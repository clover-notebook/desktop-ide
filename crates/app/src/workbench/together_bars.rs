//! What the window shows about the others all the time: a button at the top with who is
//! here, and lines over the code for questions and visits.

use clover_settings::commands::Command;
use clover_together::guest::Phase;
use clover_together::messages::Member;
use clover_words::{plural, t};
use gpui_kit::component::WindowExt;
use gpui_kit::{prelude::*, *};

use super::Workbench;
use crate::look::{Look, c, look, u};
use crate::movement::fade_in;
use crate::preferences::Do;
use crate::together::{Together, Visit, face, relay};
use crate::together_form::{answers, asking_words, ending_words};
use crate::widgets::{Reachable, column, hint, icon, main_button, quiet_button, row, text};

/// More faces don't fit beside Run.
const FACES: usize = 3;

impl Workbench {
    /// Who is here, or how to begin.
    pub(super) fn render_together(&self, cx: &App) -> Option<AnyElement> {
        let together = self.together.read(cx);
        let is_on = together.is_on() || together.is_starting;
        let can_share = self.folder.is_some() && together.visit.is_none() && relay().is_some();
        if !is_on && !can_share {
            return None;
        }
        let look = look(cx).clone();
        let seen = together.seen();
        let is_other = |member: &&Member| member.id != seen.me && !member.away;
        let others = seen.members.iter().filter(is_other);
        let others: Vec<_> = others.collect();
        // Before that, the window about it says how far it is.
        let is_working = together.is_host() || seen.phase == Some(Phase::In);
        let words = match (is_on, others.len()) {
            (false, _) => t("Code together").to_owned(),
            (true, 0) => t("Coding together: only you so far").to_owned(),
            (true, count) => plural(
                count + 1,
                "Coding together: {count} person",
                "Coding together: {count} people",
                &[],
            ),
        };
        let hover = c(look.hover);
        let faces = others
            .iter()
            .take(FACES)
            .enumerate()
            .map(|(index, member)| {
                let face = face(member, 21., cx).border_1().border_color(c(look.bar));
                let face = face.when(index > 0, |face| face.ml(u(-6.)));
                fade_in(face, ("face", member.id), cx)
            });
        let faces: Vec<_> = faces.collect();
        let more = (others.len() > FACES).then(|| {
            let words = format!("+{}", others.len() - FACES);
            text(words, 11.5, look.muted)
        });
        // Something waits for an answer, or nothing gets through.
        let needs_look = !seen.asking.is_empty() || (is_working && !seen.is_connected);
        let color = if seen.asking.is_empty() {
            look.warn
        } else {
            look.accent
        };
        let sign = needs_look.then(|| {
            div()
                .absolute()
                .top(u(2.))
                .right(u(2.))
                .size(u(7.))
                .rounded_full()
                .bg(c(color))
        });
        let symbol = others
            .is_empty()
            .then(|| icon("users", 16., if is_on { look.accent } else { look.soft }));
        let button = row()
            .id("together")
            .role(Role::Button)
            .reachable(cx)
            .aria_label(words.clone())
            .relative()
            .h(u(30.))
            .min_w(u(30.))
            .px(u(6.))
            .gap(u(5.))
            .flex_none()
            .justify_center()
            .rounded(u(8.))
            .hover(move |style| style.bg(hover))
            .children(symbol)
            .when(!faces.is_empty(), |button| {
                button.child(div().flex().items_center().children(faces))
            })
            .children(more)
            .children(sign)
            .tooltip(hint(words))
            .on_click(|_, window, cx| window.dispatch_action(Box::new(Do(Command::Together)), cx));
        Some(button.into_any_element())
    }

    /// What a screen reader says right away, wherever the keyboard is.
    pub(super) fn together_news(&self, cx: &App) -> String {
        let together = self.together.read(cx);
        let asking = together.seen().asking.first().map(asking_words);
        let lost = is_lost(together).then(|| lost_words(together).to_owned());
        let visit = self.visit_here(together);
        let visit = visit.map(|visit| visit_words(together, visit));
        asking.or(lost).or(visit).unwrap_or_default()
    }

    /// The visit whose files are open now.
    fn visit_here<'a>(&self, together: &'a Together) -> Option<&'a Visit> {
        let visit = together.visit.as_ref().filter(|visit| !visit.is_coming)?;
        (self.folder.as_ref() == Some(&visit.root)).then_some(visit)
    }

    /// Everything about the others that has to be seen while working.
    pub(super) fn render_together_bars(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let look = look(cx).clone();
        let has_dialog = window.has_active_dialog(cx);
        let together = self.together.read(cx);
        let seen = together.seen().clone();
        let mut bars = Vec::new();
        // The window with all people asks the same.
        let asking = seen.asking.first().filter(|_| !has_dialog);
        if let Some(asking) = asking {
            let buttons = answers(asking, &self.together, cx);
            let bar = bar("users", asking_words(asking), &look).child(buttons);
            bars.push(fade_in(bar, ("asks", asking.connection), cx).into_any_element());
        }
        if is_lost(together) {
            let bar = bar("triangle-alert", lost_words(together).to_owned(), &look);
            bars.push(fade_in(bar, "lost", cx).into_any_element());
        }
        if let Some((person, file)) = &together.built_by {
            let words = match person.as_str() {
                "" => t!(
                    "Someone else changed {file}, which says how the project is built. Look at it before you use it.",
                    file
                ),
                _ => t!(
                    "{person} changed {file}, which says how the project is built. Look at it before you use it.",
                    person,
                    file
                ),
            };
            let path = together.root.as_ref().map(|root| root.join(file));
            let show = quiet_button("show-build", "", t("Look at it"), cx).h(u(26.));
            let show = show.on_click(cx.listener(move |this, _, window, cx| {
                if let Some(path) = path.as_ref().filter(|path| path.is_file()) {
                    this.open_file(path, window, cx);
                }
            }));
            let accept = main_button("use-build", "", t("Use it"), cx).h(u(26.));
            let accept = accept.on_click(cx.listener(|this, _, _, cx| this.use_other_build(cx)));
            let bar = bar("shield-alert", words, &look).child(show).child(accept);
            bars.push(fade_in(bar, "other-build", cx).into_any_element());
        }
        if let Some(visit) = self.visit_here(together) {
            let words = visit_words(together, visit);
            let keep = quiet_button("keep-visit", "", t("Keep a copy"), cx).h(u(26.));
            let keep = keep.on_click(cx.listener(|this, _, window, cx| {
                this.keep_visit(window, cx);
            }));
            let leave = match visit.ending {
                Some(_) => main_button("end-visit", "", t("Back to my work"), cx),
                None => quiet_button("end-visit", "", t("Leave"), cx),
            };
            let leave = leave.h(u(26.)).on_click(cx.listener(|this, _, window, cx| {
                match this.together.read(cx).is_on() {
                    true => this.leave_together(window, cx),
                    false => this.back_to_own_work(window, cx),
                }
            }));
            let bar = bar("users", words, &look).child(keep).child(leave);
            bars.push(fade_in(bar, "visit", cx).into_any_element());
        }
        bars
    }
}

fn is_lost(together: &Together) -> bool {
    let seen = together.seen();
    together.is_on() && !seen.is_connected && seen.members.len() > 1
}

fn lost_words(together: &Together) -> &'static str {
    match together.only_looks() {
        true => t("Connection lost. Clover Notebook keeps trying…"),
        false => t("Connection lost. What you write is sent once it is back…"),
    }
}

fn visit_words(together: &Together, visit: &Visit) -> String {
    let person = &visit.person;
    match visit.ending {
        Some(ending) => format!(
            "{} {}",
            ending_words(ending),
            t("These files stay on this computer for two weeks.")
        ),
        None if together.only_looks() => {
            t!(
                "You are in the project of {person} and can only look.",
                person
            )
        }
        None => t!("You are in the project of {person}.", person),
    }
}

fn bar(name: &str, words: String, look: &Look) -> Div {
    let line = text(words, 12.5, look.fg).whitespace_normal();
    row()
        .flex_none()
        .w_full()
        .px(u(14.))
        .py(u(6.))
        .gap(u(10.))
        .bg(c(look.accent).opacity(0.1))
        .border_b_1()
        .border_color(c(look.edge))
        .child(icon(name, 15., look.accent))
        .child(column().flex_1().min_w_0().child(line))
}
