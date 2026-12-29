//! Stops that belong to no line: in a function, and when a value changes. And programs
//! that ran before the debugger came.

use std::path::{Path, PathBuf};

use clover_debug::breakpoints::Function;
use clover_debug::followed::{self, Followed};
use clover_debug::running::Running;
use clover_debug::session::{Failure, Session};
use clover_debug::values::Variable;
use clover_words::t;
use gpui_kit::Context;

use super::{Cells, Debugger, DebuggerEvent, Picture};

impl Debugger {
    /// Looks into a program that already runs. It stays when the debugger goes.
    pub fn join(
        &mut self,
        debugger: &Path,
        program: &Running,
        folder: PathBuf,
        cx: &mut Context<Self>,
    ) -> std::io::Result<()> {
        let number = program.number;
        self.open(folder, Cells::default(), true, cx, |on_event| {
            Session::join(debugger, number, on_event)
        })
    }

    pub fn has_joined(&self) -> bool {
        self.run.as_ref().is_some_and(|run| run.has_joined)
    }

    // Functions.

    /// Adds it, or changes the one of this name.
    pub fn put_function(&mut self, function: Function, cx: &mut Context<Self>) {
        let same = |known: &&mut Function| known.name == function.name;
        match self.functions.iter_mut().find(same) {
            Some(known) => *known = function,
            None => self.functions.push(function),
        }
        self.functions_changed(cx);
    }

    pub fn remove_function(&mut self, name: &str, cx: &mut Context<Self>) {
        self.functions.retain(|known| known.name != name);
        self.functions_changed(cx);
    }

    pub(super) fn functions_changed(&mut self, cx: &mut Context<Self>) {
        self.functions.sort_by(|a, b| a.name.cmp(&b.name));
        self.send_functions(cx);
        cx.emit(DebuggerEvent::Remember);
        cx.notify();
    }

    pub(super) fn send_functions(&self, cx: &mut Context<Self>) {
        let Some(run) = &self.run else { return };
        let on = self.functions.iter().filter(|known| !known.off);
        let names: Vec<_> = match self.recording.is_going() {
            // The place from which every line counts. Notebooks start at a cell.
            true if self.cells.order.is_empty() => vec!["main".to_owned()],
            true => Vec::new(),
            false => on.map(|known| known.name.clone()).collect(),
        };
        // In a notebook, cells that only run again don't stop.
        let gate = self.cells.gate.as_deref().unwrap_or_default();
        let names_now = names.iter().map(String::as_str);
        let answer = run.session.stop_in_functions(names_now, gate);
        cx.spawn(async move |this, cx| {
            let Ok(answer) = answer.get().await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                let Some(run) = &mut this.run else { return };
                let found = names.into_iter().zip(answer.breakpoints);
                let missing = found.filter(|(_, placed)| !placed.verified);
                run.missing = missing.map(|(name, _)| name).collect();
                cx.notify();
            });
        })
        .detach();
    }

    /// Why the program won't stop there, if the debugger says so.
    pub fn trouble_with(&self, function: &Function) -> Option<&'static str> {
        let run = self.run.as_ref()?;
        (!function.off && run.missing.contains(&function.name))
            .then_some(t("This program has no function with this name."))
    }

    // Values.

    /// Stops the program from now on when this value of the shown function changes.
    pub fn stop_at_change(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(run) = self.run.as_ref().filter(|_| self.is_stopped()) else {
            return;
        };
        let Some(frame) = run.picture.as_ref().and_then(Picture::frame_id) else {
            return;
        };
        let answer = run.session.follow(name, frame);
        let name = name.to_owned();
        cx.spawn(async move |this, cx| {
            let answer = answer.get().await;
            let created = answer.map_err(|problem| problem.to_string());
            let created = created.and_then(|answer| followed::created(&answer.shown()));
            let _ = this.update(cx, |this, cx| match created {
                Ok(_) => {
                    if let Some(run) = &mut this.run {
                        run.follows = true;
                    }
                    this.look_again(cx);
                }
                Err(problem) => cx.emit(DebuggerEvent::Failed(t!(
                    "The program can't stop when {name} changes: {problem}",
                    name,
                    problem
                ))),
            });
        })
        .detach();
    }

    pub fn forget_change(&mut self, number: i64, cx: &mut Context<Self>) {
        let Some(run) = &self.run else { return };
        let answer = run.session.follow_no_more(number);
        cx.spawn(async move |this, cx| {
            let _ = answer.get().await;
            let _ = this.update(cx, |this, cx| this.look_again(cx));
        })
        .detach();
    }
}

/// How the debugger can call this variable, if it can find it again.
pub fn name_of(variable: &Variable) -> Option<&str> {
    let name = variable.evaluate_name.as_deref()?;
    // LLDB names one that is hidden by another with its place, which it can't read.
    (!name.is_empty() && !name.contains(" @ ")).then_some(name)
}

pub(super) async fn followed(session: &Session) -> Result<Vec<Followed>, Failure> {
    let list = session.followed().get().await?;
    Ok(followed::read(&list.shown()))
}

impl Picture {
    /// What changed, if the program stopped for that.
    pub fn words(&self) -> String {
        let number = self.stop.changed();
        let one = self.followed.iter().find(|one| Some(one.number) == number);
        match one.map(|one| (&one.name, &one.before, &one.now)) {
            Some((name, Some(before), Some(now))) => {
                t!("{name} changed from {before} to {now}", name, before, now)
            }
            Some((name, _, Some(now))) => t!("{name} changed to {now}", name, now),
            _ => self.stop.words(),
        }
    }
}
