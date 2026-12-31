//! Tasks: commands that a project keeps, run by hand or around each build.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use clover_project::tasks::{self, Around, Start, Step, When};
use clover_run::ending::Ending;
use clover_run::terminal::Command as Launch;
use clover_settings::commands::Command;
use clover_words::{msg, t};
use gpui_kit::{prelude::*, *};

use super::Workbench;
use super::run::{Goal, Plan, State, Target};
use crate::ask::{failed, tell};
use crate::palette::Mode;
use crate::task_form;
use crate::terminal_view::Purpose;

/// What someone can choose in the list.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Which {
    Own(String),
    OfVsCode(String),
    New,
}

/// One line of the list.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Entry {
    pub which: Which,
    pub detail: String,
}

impl Entry {
    pub fn name(&self) -> &str {
        match &self.which {
            Which::Own(name) | Which::OfVsCode(name) => name,
            Which::New => t("New task…"),
        }
    }
}

fn detail_of(when: When, command: &str) -> String {
    // The list has one line for each.
    const LONGEST: usize = 60;
    let mut command = command.split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some((end, _)) = command.char_indices().nth(LONGEST) {
        command.truncate(end);
        command.push('…');
    }
    match when {
        When::Asked => command,
        When::BeforeBuild => t!("{command}   before each build", command),
        When::AfterBuild => t!("{command}   after each build", command),
    }
}

impl Workbench {
    pub(super) fn run_task_command(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.folder.clone() else {
            return tell(t("Open the folder of your project first."), window, cx);
        };
        if command == Command::RepeatTask {
            return match self.last_task.clone() {
                Some(last) => self.run_task(&last, window, cx),
                None => tell(t("No task ran yet."), window, cx),
            };
        }
        let is_change = command == Command::ChangeTask;
        let project = match clover_project::load(&folder) {
            Ok(project) => project,
            Err(problem) => return failed(problem, window, cx),
        };
        let own = project.tasks.iter().map(|task| Entry {
            which: Which::Own(task.name.clone()),
            detail: detail_of(task.when, &task.command),
        });
        let mut list: Vec<_> = own.collect();
        if !is_change {
            match tasks::of_vs_code(&folder) {
                Ok(all) => list.extend(all.names().into_iter().map(|(name, command)| Entry {
                    which: Which::OfVsCode(name),
                    detail: t!(
                        "{words}   from VS Code",
                        words = detail_of(When::Asked, &command)
                    ),
                })),
                Err(problem) => failed(problem, window, cx),
            }
        }
        if list.is_empty() {
            return task_form::open(folder, None, Default::default(), window, cx);
        }
        list.push(Entry {
            which: Which::New,
            detail: String::new(),
        });
        self.open_palette(Mode::Tasks(list, is_change), window, cx);
    }

    /// Someone chose it in the list, to run or to change it.
    pub(super) fn use_task(
        &mut self,
        which: &Which,
        is_change: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        match which {
            Which::New => task_form::open(folder, None, Default::default(), window, cx),
            Which::Own(name) if is_change => {
                let project = clover_project::load(&folder).unwrap_or_default();
                let task = project.tasks.into_iter().find(|task| task.name == *name);
                if let Some(task) = task {
                    task_form::open(folder, Some(name.clone()), task, window, cx);
                }
            }
            which => self.run_task(which, window, cx),
        }
    }

    fn run_task(&mut self, which: &Which, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let which = which.clone();
        if !self.session.is_trusted(&folder) {
            let again = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                this.run_task(&which, window, cx);
            };
            return self.ask_trust(folder, Goal::Run, again, window, cx);
        }
        if self.waits_for_look(cx) {
            let again = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                this.run_task(&which, window, cx);
            };
            return self.ask_about_build(again, window, cx);
        }
        let around = self.around(folder.clone(), None, None, cx);
        let steps = match &which {
            Which::Own(name) => clover_project::load(&folder).and_then(|project| {
                let task = project.tasks.iter().find(|task| task.name == *name);
                let task = task.ok_or(t!("The project has no task “{name}” anymore.", name))?;
                Ok(vec![task.step(&around)?])
            }),
            Which::OfVsCode(name) => {
                tasks::of_vs_code(&folder).and_then(|all| all.steps(name, &around))
            }
            Which::New => return,
        };
        let steps = match steps {
            Ok(steps) => steps,
            Err(problem) => return failed(problem, window, cx),
        };
        self.last_task = Some(which);
        let saved = self.save_all(cx);
        cx.spawn_in(window, async move |this, cx| {
            if !saved.await {
                return;
            }
            for step in steps {
                let started = this.update_in(cx, |this, window, cx| {
                    let ending = this.start_step(step, window, cx);
                    this.reveal_terminal(window, cx);
                    ending
                });
                let Ok(Some(ending)) = started else { return };
                // The terminal says what went wrong.
                if !ending.recv().await.is_ok_and(|ending| ending.is_success()) {
                    return;
                }
            }
        })
        .detach();
    }

    fn around(
        &self,
        project: PathBuf,
        main: Option<PathBuf>,
        program: Option<PathBuf>,
        cx: &App,
    ) -> Around {
        let open = self.active_document().map(|document| document.read(cx));
        let open = open.filter(|document| !document.untitled);
        Around {
            project,
            file: open.map(|document| document.path.clone()).or(main),
            line: self.place(cx).map_or(1, |place| place.line),
            program,
        }
    }

    /// Starts one in a tab of its own. What comes back says how it ends, or nothing if
    /// its tab is closed or used again before.
    fn start_step(
        &mut self,
        step: Step,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<async_channel::Receiver<Ending>> {
        let mut command = match step.start {
            Start::Line(line) => Launch::line(&line, step.folder),
            Start::Program(program, arguments) => Launch {
                program: program.into(),
                arguments: arguments.into_iter().map(Into::into).collect(),
                folder: step.folder,
                ..Launch::default()
            },
        };
        let own = step.environment.into_iter();
        command
            .environment
            .extend(own.map(|(name, value)| (name.into(), value.into())));
        if let Err(error) =
            self.start_named_terminal(step.name.clone(), Purpose::Task, &command, cx)
        {
            let words = t!(
                "“{name}” can't start: {why}",
                name = step.name,
                why = error.message
            );
            failed(words, window, cx);
            return None;
        }
        let terminal = &self.terminals[self.terminal];
        Some(terminal.update(cx, |terminal, _| terminal.wait()))
    }

    /// The tasks of the project around a build of this program.
    fn steps_around(
        &self,
        when: When,
        target: &Target,
        program: Option<PathBuf>,
        cx: &App,
    ) -> Result<Vec<Step>, String> {
        let folder = self.project_folder(&target.main);
        let project = clover_project::load(&folder)?;
        if project.tasks_for(when).next().is_none() {
            return Ok(Vec::new());
        }
        let around = self.around(folder, Some(target.main.clone()), program, cx);
        project
            .tasks_for(when)
            .map(|task| task.step(&around))
            .collect()
    }

    /// Runs them one after the other. This is a part of the build, so Stop ends it.
    /// `lost` says what doesn't happen when one fails.
    async fn run_around_build(
        this: &WeakEntity<Self>,
        steps: Vec<Step>,
        lost: &'static str,
        cx: &mut AsyncWindowContext,
    ) -> bool {
        let stop = Arc::new(AtomicBool::new(false));
        let mut went_well = true;
        for step in steps {
            let name = step.name.clone();
            let started = this.update_in(cx, |this, window, cx| {
                this.runner.state = State::Building;
                this.runner.progress = Some(t!("Running {name}…", name));
                this.runner.building = Some((stop.clone(), Task::ready(())));
                cx.notify();
                let ending = this.start_step(step, window, cx)?;
                let terminal = this.terminals[this.terminal].downgrade();
                this.runner.task = Some(terminal.clone());
                Some((ending, terminal))
            });
            let Ok(started) = started else { return false };
            let ending = match &started {
                Some((ending, _)) => ending.recv().await.ok(),
                None => None,
            };
            let was_stopped = stop.load(Ordering::Relaxed);
            if !was_stopped && ending.as_ref().is_some_and(Ending::is_success) {
                continue;
            }
            went_well = false;
            let _ = this.update_in(cx, |this, window, cx| {
                this.runner.state = State::Idle;
                let is_failure = ending.is_some_and(|ending| !ending.stopped);
                if was_stopped || !is_failure {
                    return;
                }
                this.runner.state =
                    State::Done(clover_words::fill(t(lost), &[("name", &name)]), false);
                let tab = started.and_then(|(_, terminal)| {
                    let mut all = this.terminals.iter();
                    all.position(|tab| tab.entity_id() == terminal.entity_id())
                });
                if let Some(tab) = tab {
                    this.terminal = tab;
                    this.reveal_terminal(window, cx);
                }
            });
            break;
        }
        let _ = this.update(cx, |this, cx| {
            this.runner.building = None;
            this.runner.progress = None;
            this.runner.task = None;
            cx.notify();
        });
        went_well
    }

    /// What the project wants to happen before a build. Whether it can go on.
    pub(super) async fn prepare_build(
        this: &WeakEntity<Self>,
        target: &Target,
        goal: Goal,
        cx: &mut AsyncWindowContext,
    ) -> bool {
        let steps = this.update_in(cx, |this, window, cx| {
            // Each program with tests is a build of its own.
            let was_done =
                goal == Goal::Test && std::mem::replace(&mut this.testing.prepared, true);
            if was_done {
                return Some(Vec::new());
            }
            let steps = this.steps_around(When::BeforeBuild, target, None, cx);
            steps.map_err(|problem| failed(problem, window, cx)).ok()
        });
        let Ok(Some(steps)) = steps else { return false };
        if steps.is_empty() {
            return true;
        }
        if !Self::run_around_build(this, steps, t("nothing was built"), cx).await {
            return false;
        }
        // A source file that one of them made belongs to the program.
        if let Ok(files) = this.update(cx, |this, cx| this.read_files(cx)) {
            files.await;
        }
        true
    }

    /// What the project wants to happen once a program is built, and then what the
    /// build was for.
    pub(super) fn finish_build(
        &mut self,
        program: PathBuf,
        plan: Plan,
        goal: Goal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let steps = match goal {
            Goal::Test => Ok(Vec::new()),
            _ => self.steps_around(When::AfterBuild, &plan.target, Some(program.clone()), cx),
        };
        let steps = match steps {
            Ok(steps) => steps,
            Err(problem) => return failed(problem, window, cx),
        };
        if steps.is_empty() {
            return self.use_program(program, plan, goal, window, cx);
        }
        let built = self.runner.state.clone();
        // Taken at once, so that nothing else starts before the first one does.
        self.runner.building = Some((Arc::default(), Task::ready(())));
        let lost = match goal {
            Goal::Build | Goal::Share => msg("“{name}” failed, so the build isn't complete"),
            _ => msg("“{name}” failed, so the program didn't start"),
        };
        cx.spawn_in(window, async move |this, cx| {
            let went_well = Self::run_around_build(&this, steps, lost, cx).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if went_well {
                    this.runner.state = built;
                    this.use_program(program, plan, goal, window, cx);
                }
                // They wait for every build.
                this.next_tests(window, cx);
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn keeps_the_list_short() {
        assert_eq!(detail_of(When::Asked, "a\n  b"), "a b");
        let long = detail_of(When::BeforeBuild, &"é ".repeat(100));
        assert!(long.ends_with("…   before each build") && long.chars().count() < 90);
    }
}
