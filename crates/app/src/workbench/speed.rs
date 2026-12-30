//! Measures how fast a program is, also with several optimizations one after the other.

use std::collections::VecDeque;
use std::path::PathBuf;

use clover_build::testing::cases;
use clover_tests::inputs;
use clover_tests::run::{Launch, Running};
use clover_tests::speed::{Inputs, Told};
use clover_toolchain::options::{Optimization, Options};
use clover_words::t;
use gpui_kit::*;

use super::run::{Goal, NO_MAIN, Plan, Target};
use super::{Panel, Workbench};
use crate::ask::{failed, tell};
use crate::speed_panel::{Build, Subject};

/// Those that people choose between, the slowest first.
const LEVELS: [Optimization; 4] = [
    Optimization::None,
    Optimization::Some,
    Optimization::Fast,
    Optimization::Fastest,
];

#[derive(Default)]
pub struct Measuring {
    running: Option<(Running, Task<()>)>,
    /// The levels to try after this one, with what to build.
    waiting: VecDeque<Optimization>,
    target: Option<Target>,
    /// Takes the place of what the person chose, for one build.
    level: Option<Optimization>,
}

impl Measuring {
    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    pub fn stop(&mut self) {
        *self = Self::default();
    }

    /// What this build is for.
    pub fn set_level(&self, options: &mut Options) {
        if let Some(level) = self.level {
            options.optimization = level;
        }
    }
}

impl Workbench {
    pub(super) fn run_timed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.speed.is_running() || self.runner.is_building() {
            return;
        }
        self.speed.stop();
        self.run(Goal::Time, window, cx);
    }

    /// Measures the same program at each level, so that people see what one brings.
    pub(super) fn compare_levels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.speed.is_running() || self.runner.is_building() {
            return;
        }
        let target = match self.chosen_program(cx) {
            Ok(chosen) => chosen.or_else(|| self.open_program(cx)),
            Err(problem) => return failed(problem, window, cx),
        };
        let Some(target) = target else {
            return tell(t(NO_MAIN), window, cx);
        };
        self.speed.stop();
        self.speed.waiting = LEVELS.into();
        self.speed.target = Some(target);
        self.measure_next(window, cx);
    }

    fn measure_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = self.speed.waiting.pop_front();
        if let Some((level, target)) = next.zip(self.speed.target.clone()) {
            self.speed.level = Some(level);
            self.run_target(target, Goal::Time, window, cx);
        } else {
            self.speed.stop();
        }
    }

    pub(super) fn measure_speed(
        &mut self,
        program: PathBuf,
        plan: Plan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let folder = inputs::folder_of(&plan.target.main);
        let tests = inputs::find([&plan.target.main]);
        let tests: Vec<_> = tests.into_iter().flat_map(|(_, it)| it.tests).collect();
        let subject = Subject {
            main: plan.target.main.clone(),
            program: plan.target.program.clone().or(plan.target.built_as.clone()),
            title: plan.title.clone(),
            inputs: tests.len(),
        };
        let input = match tests.is_empty() {
            true => Inputs::One(plan.input.clone()),
            false => match cases(&[folder], &tests) {
                Ok(cases) => Inputs::Cases(cases),
                Err(problem) => return failed(problem, window, cx),
            },
        };
        let build = Build {
            level: plan.level.clone(),
            compiler: plan.compiler.name(),
        };
        let search = plan.library_folders();
        let (program, mut arguments) = plan.compiler.launch(&program, &plan.environment);
        arguments.extend(plan.arguments.into_iter().map(Into::into));
        let launch = Launch {
            program,
            arguments,
            folder: plan.place,
            environment: plan.environment.into_iter().collect(),
            search,
        };
        self.speeds
            .update(cx, |panel, cx| panel.start(subject, build, cx));
        self.show_panel(Panel::Speed, cx);
        let (sender, told) = async_channel::unbounded();
        let running = Running::start_measuring(launch, input, move |it| {
            let _ = sender.try_send(it);
        });
        let task = cx.spawn_in(window, async move |this, cx| {
            while let Ok(told) = told.recv().await {
                let done = this.update_in(cx, |this, window, cx| {
                    this.hear_speed(told, window, cx);
                });
                if done.is_err() {
                    return;
                }
            }
        });
        self.speed.running = Some((running, task));
        cx.notify();
    }

    fn hear_speed(&mut self, told: Told, window: &mut Window, cx: &mut Context<Self>) {
        if let Told::Round(time) = told {
            return self
                .speeds
                .update(cx, |panel, cx| panel.add_round(time, cx));
        }
        // Its task runs this, so it can only be forgotten afterwards.
        if let Some((_, task)) = self.speed.running.take() {
            task.detach();
        }
        let is_whole = matches!(told, Told::Ended);
        self.speeds.update(cx, |panel, cx| panel.end(is_whole, cx));
        match told {
            Told::Failed(problem) => {
                self.speed.stop();
                failed(problem, window, cx);
            }
            _ => self.measure_next(window, cx),
        }
        cx.notify();
    }

    pub(super) fn stop_measuring(&mut self, cx: &mut Context<Self>) {
        let was_running = self.speed.is_running();
        self.speed.stop();
        if was_running {
            self.speeds.update(cx, |panel, cx| panel.end(false, cx));
        }
    }
}
