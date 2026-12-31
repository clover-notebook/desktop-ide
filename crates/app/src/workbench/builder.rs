//! Building and starting what a project of CMake, Meson or Make has.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use async_channel::Receiver;
use clover_cmake::model::{Configuration, Kind, Standard};
use clover_cmake::own;
use clover_cmake::project::Outcome;
use clover_coverage::Recorder;
use clover_profile::Profiler;
use clover_project::Project;
use clover_settings::commands::Command;
use clover_toolchain::build::Outcome as Built;
use clover_toolchain::compiler::Compiler;
use clover_toolchain::language::{self, Language};
use clover_toolchain::options::{CStandard, CppStandard, Optimization, Options};
use clover_toolchain::reports::{Reporter, gather_lines};
use clover_words::t;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::{prelude::*, *};

use super::run::{Goal, ListedTests, Plan, State, Target};
use super::{Panel, Workbench};
use crate::ask::{Answer, ask, failed, tell};
use crate::builder::{
    ALL, Builder, BuilderEvent, Chosen, Extra, KINDS, Made, Setup, State as Reading, System,
    Wanted, kind_of, main_of, shelf,
};
use crate::preferences::Do;
use crate::widgets::menu_item;
use clover_run::ending::took;

/// More answers don't fit in a question.
const MOST_ANSWERS: usize = 3;

impl Workbench {
    fn chosen_build(&self) -> Chosen {
        let folder = self.folder.as_ref();
        let chosen = folder.and_then(|folder| self.session.cmake.get(folder));
        chosen.cloned().unwrap_or_default()
    }

    /// Tells the project what it is built with. Runs with everything that `set_up_code`
    /// follows.
    pub(super) fn follow_builder(&mut self, compiler: &Compiler, cx: &mut Context<Self>) {
        let folder = self.folder.clone();
        let system = folder.as_deref();
        let system = system.and_then(|folder| System::of(folder, Some(compiler)));
        let folder = folder.filter(|_| system.is_some());
        let is_trusted = folder
            .as_ref()
            .is_some_and(|folder| self.session.is_trusted(folder));
        let wanted = folder.zip(system).map(|(folder, system)| Wanted {
            system,
            folder,
            compiler: compiler.clone(),
            choice: self.chosen_build().choice(),
        });
        self.builder
            .update(cx, |builder, cx| builder.follow(wanted, is_trusted, cx));
    }

    /// What builds a folder with the chosen compiler.
    pub(super) fn system_of(&self, folder: &Path, cx: &App) -> Option<System> {
        System::that_builds(folder, self.compiler(cx))
    }

    pub(super) fn known_commands(&self, cx: &App) -> Arc<Vec<serde_json::Value>> {
        let model = self.builder.read(cx).model();
        model
            .map(|model| model.commands.clone())
            .unwrap_or_default()
    }

    pub(super) fn on_builder(
        &mut self,
        _: &Entity<Builder>,
        _: &BuilderEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_up_code(cx);
        for document in self.documents() {
            let path = document.read(cx).path.clone();
            self.mark_problems(&path, cx);
        }
        self.list_tests_again(cx);
        self.tests_after_reading(window, cx);
        let builder = self.builder.read(cx);
        let is_known = builder.model().is_some();
        if !is_known && builder.state == Reading::Reading {
            return;
        }
        let Some((target, goal)) = self.runner.waiting_for_tool.take() else {
            return;
        };
        if is_known || builder.state == Reading::Missing {
            self.run_prepared(target, goal, window, cx);
        } else {
            self.show_panel(Panel::Problems, cx);
        }
    }

    pub(super) fn read_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.builder.read(cx).state {
            Reading::None => tell(
                t("Open a folder with a CMakeLists.txt, a meson.build or a Makefile first."),
                window,
                cx,
            ),
            Reading::Untrusted => {
                let folder = self.folder.clone().unwrap_or_default();
                // Trusting the folder is enough to have it read.
                self.ask_trust(folder, Goal::Build, |_, _, _| {}, window, cx);
            }
            _ => {
                let saved = self.save_all(cx);
                cx.spawn(async move |this, cx| {
                    saved.await;
                    let _ = this.update(cx, |this, cx| {
                        this.builder
                            .update(cx, |builder, cx| builder.read_again(cx));
                    });
                })
                .detach();
            }
        }
    }

    pub(super) fn build_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self
            .folder
            .clone()
            .filter(|folder| self.system_of(folder, cx).is_some());
        let Some(folder) = folder else {
            let words = t(
                "This is only for folders with a CMakeLists.txt, a meson.build or a Makefile. Build compiles the program of the open file.",
            );
            return tell(words, window, cx);
        };
        self.run_target(Target::of_tool(&folder, ALL), Goal::Build, window, cx);
    }

    /// What Run starts if someone chose a program of the project.
    pub(super) fn chosen_target(&self, cx: &App) -> Option<Target> {
        let folder = self
            .folder
            .as_ref()
            .filter(|folder| self.system_of(folder, cx).is_some())?;
        Some(Target::of_tool(folder, &self.chosen_build().target?))
    }

    fn choose_build(&mut self, change: impl FnOnce(&mut Chosen), cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        change(self.session.cmake.entry(folder).or_default());
        self.save_session(cx);
        // Another way to build has another folder and other options.
        self.set_up_code(cx);
        cx.notify();
    }

    pub(super) fn choose_target(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        if name.is_some()
            && let Some(folder) = &self.folder
        {
            self.session.programs.remove(folder);
        }
        if name.is_some() || self.chosen_build().target.is_some() {
            self.choose_build(|chosen| chosen.target = name, cx);
        }
    }

    /// The name of the program that is made of a file.
    pub(super) fn target_of(&self, file: &Path, cx: &App) -> Option<String> {
        let builder = self.builder.read(cx);
        let target = builder.configuration()?.target_of(file)?;
        (target.kind == Kind::Program).then(|| target.name.clone())
    }

    /// Builds with CMake, Meson or Make what belongs to its project. The answer is what the app
    /// has to build itself instead, such as a program that the project doesn't know.
    pub(super) fn build_with_tool(
        &mut self,
        target: &Target,
        goal: Goal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Target> {
        let folder = self.folder.clone();
        let Some(folder) = folder.filter(|folder| target.main.starts_with(folder)) else {
            return Some(target.clone());
        };
        let project = match clover_project::load(&folder) {
            Ok(project) => project,
            Err(problem) => {
                failed(problem, window, cx);
                return None;
            }
        };
        let named = match (&target.built_as, &target.program) {
            (Some(name), _) => Some(name.clone()),
            (None, Some(program)) => {
                let name = project.program(program).map(|it| it.target.clone());
                match name.filter(|name| !name.is_empty()) {
                    Some(name) => Some(name),
                    // The project says itself how to build this one.
                    None => return Some(target.clone()),
                }
            }
            (None, None) => None,
        };
        let builder = self.builder.read(cx);
        let is_needed = named.is_some();
        let system = builder.system().unwrap_or(System::CMake);
        match builder.state {
            Reading::None | Reading::Untrusted => {
                if is_needed {
                    let words = t(
                        "This program needs the file of this folder that says how to build it, which can't be used now.",
                    );
                    failed(words, window, cx);
                }
                return (!is_needed).then(|| target.clone());
            }
            Reading::Missing => {
                if is_needed {
                    self.offer_tools(Some((target.clone(), goal)), window, cx);
                }
                return (!is_needed).then(|| target.clone());
            }
            _ => {}
        }
        let Some(configuration) = builder.configuration().cloned() else {
            // It is still being read, or it had a mistake that may be gone now.
            let is_reading = builder.state == Reading::Reading;
            if system == System::List && !is_reading {
                // The list only helps. Its mistake is among the problems.
                return Some(target.clone());
            }
            self.runner.waiting_for_tool = Some((target.clone(), goal));
            if !is_reading {
                self.builder
                    .update(cx, |builder, cx| builder.read_again(cx));
            }
            return None;
        };
        let name = match named {
            Some(name) if name == ALL || configuration.target(&name).is_some() => name,
            Some(name) => {
                let system = system.name();
                let words = t!(
                    "{system} doesn't build “{name}” in this project anymore. Choose another program in the menu beside Run.",
                    system,
                    name
                );
                failed(words, window, cx);
                return None;
            }
            None => {
                let Some(found) = configuration.target_of(&target.main) else {
                    return Some(target.clone());
                };
                if found.kind == Kind::Program || goal == Goal::Build {
                    found.name.clone()
                } else {
                    // A library can't run, but a program that uses it can.
                    let title = t!("This file belongs to the library {name}", name = found.name);
                    match self.likely_program(&configuration) {
                        Some(name) => name,
                        None => {
                            self.ask_target(title, &folder, &configuration, goal, window, cx);
                            return None;
                        }
                    }
                }
            }
        };
        let own = Target {
            program: target.program.clone(),
            ..Target::of_tool(&folder, &name)
        };
        if system.is_only_read() {
            // One after the other would hide the mistakes of all but the last.
            let chosen = match name == ALL {
                true => self.likely_program(&configuration),
                false => Some(name.clone()),
            };
            let known = chosen.and_then(|name| configuration.target(&name));
            let Some(known) = known else {
                let title = t("Which program do you want to build?").to_owned();
                self.ask_target(title, &folder, &configuration, goal, window, cx);
                return None;
            };
            if known.kind != Kind::Program {
                let words = t!(
                    "{name} is a library. It is built as a part of each program that uses it, so build or run one of these.",
                    name = known.name
                );
                tell(words, window, cx);
                return None;
            }
            return Some(Target {
                main: main_of(known).unwrap_or(target.main.clone()),
                program: target.program.clone(),
                built_as: None,
            });
        }
        if system == System::Make && self.is_only_ours(&name, goal, cx) {
            let main = self.main_of(&name, cx).unwrap_or(target.main.clone());
            return Some(Target {
                main,
                program: target.program.clone(),
                built_as: None,
            });
        }
        if goal == Goal::RunBoxed {
            let words = t(
                "The safe box only runs programs that Clover Notebook builds itself, without CMake or Meson. Use Run or Run with checks instead.",
            );
            failed(words, window, cx);
            return None;
        }
        if goal == Goal::Debug && self.offer_debug_kind(&own, window, cx) {
            return None;
        }
        self.start_tool(own, &target.main, &folder, &project, goal, window, cx);
        None
    }

    /// A Makefile has its options written down, so nobody can add the checks, the
    /// counting of lines or what the debugger and the profiler need. The app builds the program itself then,
    /// beside the one of Make.
    fn is_only_ours(&self, name: &str, goal: Goal, cx: &App) -> bool {
        let builder = self.builder.read(cx);
        let helps = || {
            let target = builder.configuration()?.target(name)?;
            Some(builder.model()?.helps_debuggers(&target.sources))
        };
        match goal {
            Goal::RunBoxed
            | Goal::RunChecked
            | Goal::RunRaces
            | Goal::RunGlowing
            | Goal::RunProfiled
            | Goal::RunMemory => true,
            goal if self.counts_lines(goal) => true,
            Goal::Debug => helps() == Some(false),
            _ => false,
        }
    }

    /// What a Makefile, a project of another IDE or a list of commands says about the code of a program that the app builds itself.
    pub(super) fn add_known_options(&self, main: &Path, options: &mut Options, cx: &App) {
        let builder = self.builder.read(cx);
        match (builder.system(), builder.model()) {
            (Some(System::Make | System::Other(_)), _) => {}
            (Some(System::List), Some(model)) => {
                return clover_make::list::add_listed_options(model, main, options);
            }
            _ => return,
        }
        let known = builder.configuration().and_then(|it| it.target_of(main));
        if let Some((target, model)) = known.zip(builder.model()) {
            clover_make::add_options(model, target, options);
            let is_release = kind_of(&self.chosen_build().choice()) == KINDS[1].0;
            if matches!(builder.system(), Some(System::Other(_)))
                && is_release
                && options.optimization == Optimization::None
            {
                options.optimization = Optimization::Fast;
            }
        }
    }

    /// Only the project knows what its presets are for, so the app doesn't change one. But
    /// a debugger that never stops anywhere needs an explanation.
    fn offer_debug_kind(
        &self,
        target: &Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(preset) = self.chosen_build().preset else {
            return false;
        };
        let builder = self.builder.read(cx);
        let name = target.built_as.as_deref().unwrap_or_default();
        let sources = builder.configuration().and_then(|it| it.target(name));
        let sources = sources.map(|target| &target.sources);
        let is_fine = builder.model().zip(sources);
        if is_fine.is_none_or(|(model, sources)| model.helps_debuggers(sources)) {
            return false;
        }
        let shown = builder.presets.iter().find(|it| it.name == preset);
        let shown = shown.map_or(preset, |it| it.label.clone());
        let (this, target) = (cx.entity(), target.clone());
        let switch = Answer::new(t("Debug without the preset"), move |window, cx| {
            this.update(cx, |this, cx| {
                let kind = Some(KINDS[0].0.to_owned());
                this.choose_build(|chosen| (chosen.kind, chosen.preset) = (kind, None), cx);
                this.run_target(target.clone(), Goal::Debug, window, cx);
            });
        });
        ask(
            t!("“{shown}” can't be debugged", shown),
            t(
                "This preset leaves out what a debugger needs, so it would never stop at a breakpoint. The kind “Debug” in the menu beside Run has it, with the usual options of the project.",
            ),
            vec![Answer::close(t("Cancel")), switch.main()],
            window,
            cx,
        );
        true
    }

    /// Asks before it downloads what this computer lacks. `waiting` runs afterwards.
    pub(super) fn offer_tools(
        &self,
        waiting: Option<(Target, Goal)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let folder = self.folder.as_deref();
        let system = folder.and_then(|folder| self.system_of(folder, cx));
        let in_linux = system.zip(self.compiler(cx));
        let in_linux = in_linux.and_then(|(system, compiler)| system.missing_in_linux(compiler));
        if let Some(words) = in_linux {
            return failed(words, window, cx);
        }
        let packages = self.builder.read(cx).missing();
        let Some(first) = packages.first() else {
            return explain_missing(window, cx);
        };
        let name = first.name;
        let size: u64 = packages.iter().map(|package| package.size).sum();
        let old = self.builder.read(cx).too_old();
        let what = match packages.len() {
            _ if let Some((needed, version)) = old.filter(|_| first.name == "CMake") => t!(
                "This project needs CMake {needed} or newer, and this computer has {version}. Clover Notebook can download a newer one.",
                needed,
                version
            ),
            1 => t("CMake is on this computer, but not a program that starts the compilers for it. Clover Notebook can download Ninja, which does.").to_owned(),
            _ => t("CMake says how this project is built, but it isn't on this computer. Clover Notebook can download it, together with Ninja, which starts the compilers.").to_owned(),
        };
        let detail = t!(
            "{what} That is {amount} MB, once. Only this app uses it, and nothing else on the computer changes.",
            what,
            amount = format!("{:.1}", size as f64 / 1e6)
        );
        let this = cx.entity();
        let get = Answer::new(t!("Get {name}", name), move |window, cx| {
            this.update(cx, |this, cx| this.get_tools(waiting.clone(), window, cx));
        });
        let title = t!("This project needs {name}", name);
        let answers = vec![Answer::close(t("Cancel")), get.main()];
        ask(title, detail, answers, window, cx);
    }

    /// Looks like a build, so that Stop ends it too.
    fn get_tools(
        &mut self,
        waiting: Option<(Target, Goal)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.runner.is_building() {
            return;
        }
        let packages = self.builder.read(cx).missing();
        let Some(name) = packages.first().map(|package| package.name) else {
            return;
        };
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let (send, steps) = async_channel::unbounded();
        self.runner.state = State::Building;
        self.runner.progress = Some(t!("Downloading {name}…", name));
        let work = cx.background_executor().spawn(async move {
            let last = Cell::new(0);
            own::get(&packages, &shelf(), &stopped, |percent| {
                if last.replace(percent) != percent {
                    let _ = send.try_send(percent);
                }
            })
        });
        self.show_steps(t!("Downloading {name}", name), steps, cx);
        let task = cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.runner.building = None;
                this.runner.progress = None;
                this.runner.state = State::Idle;
                match result {
                    Ok(()) => {
                        this.runner.waiting_for_tool = waiting;
                        this.builder
                            .update(cx, |builder, cx| builder.read_again(cx));
                    }
                    Err(own::Problem::Stopped) => {}
                    Err(problem) => failed(
                        t!("{name} isn't here yet. {problem}", name, problem),
                        window,
                        cx,
                    ),
                }
                cx.notify();
            });
        });
        self.runner.building = Some((stop, task));
        cx.notify();
    }

    /// Shows in the status bar how far something is.
    fn show_steps(&self, act: String, steps: Receiver<u8>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            while let Ok(percent) = steps.recv().await {
                let _ = this.update(cx, |this, cx| {
                    if this.runner.is_building() {
                        this.runner.progress = Some(format!("{act}, {percent} %"));
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// Without CMake the app builds what it can by itself. When that fails, the reason is
    /// more likely this than a mistake in the code.
    pub(super) fn misses_tool(
        &self,
        target: &Target,
        goal: Goal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let folder = self.folder.as_ref();
        let is_missing = self.builder.read(cx).state == Reading::Missing
            && folder.is_some_and(|folder| target.main.starts_with(folder));
        if is_missing {
            self.offer_tools(Some((target.clone(), goal)), window, cx);
        }
        is_missing
    }

    /// The one that ran before, or the only one there is.
    pub(super) fn likely_program(&self, configuration: &Configuration) -> Option<String> {
        let last = self.runner.last.as_ref();
        let last = last.and_then(|last| last.built_as.as_ref());
        let mut programs = configuration.programs().map(|program| &program.name);
        let is_there = |last: &&String| configuration.programs().any(|it| it.name == **last);
        let only = programs.next().filter(|_| programs.next().is_none());
        last.filter(is_there).or(only).cloned()
    }

    /// For Run while no file is open that could tell what to run.
    pub(super) fn run_some_target(
        &mut self,
        goal: Goal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let folder = self.folder.as_deref();
        if folder
            .and_then(|folder| self.system_of(folder, cx))
            .is_none()
        {
            return false;
        }
        if self.builder.read(cx).state == Reading::Missing {
            self.offer_tools(None, window, cx);
            return true;
        }
        if self.builder.read(cx).state == Reading::Untrusted {
            self.read_project(window, cx);
            return true;
        }
        let configuration = self.builder.read(cx).configuration().cloned();
        let Some((folder, configuration)) = self.folder.clone().zip(configuration) else {
            return false;
        };
        match self.likely_program(&configuration) {
            Some(name) => self.run_target(Target::of_tool(&folder, &name), goal, window, cx),
            None => {
                let title = t("Which program do you want to run?").to_owned();
                self.ask_target(title, &folder, &configuration, goal, window, cx);
            }
        }
        true
    }

    fn ask_target(
        &mut self,
        title: String,
        folder: &Path,
        configuration: &Configuration,
        goal: Goal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity();
        let count = configuration.programs().count();
        let mut answers = vec![Answer::close(t("Cancel"))];
        for program in configuration.programs().take(MOST_ANSWERS) {
            let name = &program.name;
            let (this, target) = (this.clone(), Target::of_tool(folder, name));
            let act = match goal {
                Goal::Build => t!("Build {name}", name),
                _ => t!("Run {name}", name),
            };
            answers.push(Answer::new(act, move |window, cx| {
                this.update(cx, |this, cx| {
                    this.run_target(target.clone(), goal, window, cx)
                });
            }));
        }
        let detail = match count {
            0 => t("This project builds no program that could run."),
            count if count > MOST_ANSWERS => t(
                "Choose the program that you want in the menu beside Run. There are more than fit here.",
            ),
            _ => t("Choose a program of the project."),
        };
        let last = answers.pop().expect("there is always one");
        answers.push(last.main());
        ask(title, detail, answers, window, cx);
    }

    #[allow(clippy::too_many_arguments)]
    fn start_tool(
        &mut self,
        target: Target,
        file: &Path,
        folder: &Path,
        project: &Project,
        goal: Goal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = target.built_as.clone().unwrap_or_default();
        let builder = self.builder.read(cx);
        let counts_lines = self.counts_lines(goal);
        let setup = builder.setup(match goal {
            Goal::Debug => Extra::Debugger,
            Goal::RunChecked => Extra::Checks,
            Goal::RunRaces => Extra::Races,
            Goal::RunProfiled => Extra::Profiler,
            Goal::RunMemory => Extra::Memory,
            Goal::Share => Extra::Shared,
            _ if counts_lines => Extra::Coverage,
            _ => Extra::Nothing,
        });
        let Some(setup) = setup else {
            return self.offer_tools(Some((target, goal)), window, cx);
        };
        let turns = builder.turns.clone();
        // The arguments that someone wrote down for it.
        let program = match &target.program {
            Some(name) => project.program(name),
            None => {
                let mut all = project.programs.iter().flatten();
                all.find(|program| program.target == name)
                    .or_else(|| project.program_of(folder, file))
            }
        };
        let title = program.map_or(name.clone(), |program| program.name.clone());
        let mut plan = match Plan::new(target, title, folder, program, setup.compiler().clone()) {
            Ok(plan) => plan,
            Err(problem) => return failed(problem, window, cx),
        };
        plan.level = self
            .chosen_build()
            .preset
            .clone()
            .unwrap_or_else(|| self.chosen_build().kind().to_owned());
        plan.tool_place = Some(setup.place().to_owned());
        let looks_inside = counts_lines
            || goal.measures().is_some()
            || matches!(goal, Goal::RunChecked | Goal::RunRaces);
        if looks_inside
            && !matches!(setup, Setup::Make(..))
            && let Some(why) = setup.compiler().problem_with_measuring()
        {
            return failed(why, window, cx);
        }
        if counts_lines {
            match Recorder::new(setup.compiler(), setup.place()) {
                Ok(recorder) => plan.recorder = Some(recorder),
                Err(why) => return failed(why, window, cx),
            }
        }
        if let Some(what) = goal.measures() {
            match Profiler::new(setup.compiler(), setup.place(), what) {
                Ok(profiler) => plan.profiler = Some(profiler),
                Err(why) => return failed(why, window, cx),
            }
        }
        if matches!(goal, Goal::RunChecked | Goal::RunRaces) {
            let checked = Options {
                checks: goal == Goal::RunChecked,
                races: goal == Goal::RunRaces,
                ..Options::default()
            };
            if goal == Goal::RunRaces
                && let Some(why) = Options::problem_with_races(setup.compiler())
            {
                return failed(why, window, cx);
            }
            if checked.has_reports(setup.compiler()) {
                plan.reporter = Some(Reporter::new(setup.compiler(), setup.place()));
            }
            for (name, value) in checked.environment(setup.compiler()) {
                let value = value.to_owned();
                plan.environment.entry(name.to_owned()).or_insert(value);
            }
        }
        if !matches!(goal, Goal::Build | Goal::Test) {
            self.runner.last = Some(plan.target.clone());
            self.last_cells = None;
        }
        let shown = match name.as_str() {
            ALL => "everything".to_owned(),
            name => name.to_owned(),
        };
        self.runner.state = State::Building;
        self.runner.progress = Some(t!("Building {shown}…", shown));
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let started = Instant::now();
        let (send, steps) = async_channel::unbounded();
        let (making, wanted) = (setup.clone(), name.clone());
        let checked = plan.reporter.is_some().then(|| {
            let configuration = self.builder.read(cx).configuration();
            configuration.map(|it| it.name.clone()).unwrap_or_default()
        });
        let work = cx.background_executor().spawn(async move {
            let made = turns.take(making.place(), || {
                making.build(&wanted, &stopped, |percent| {
                    let _ = send.try_send(percent);
                })
            });
            if let (Ok(made), Some(kind)) = (&made, checked)
                && let Some(built) = made.model.as_ref().and_then(|it| it.configuration(&kind))
                && let Some(program) = built.target(&wanted).and_then(|it| it.file.as_deref())
            {
                gather_lines(making.compiler(), program, &stopped);
            }
            made
        });
        self.show_steps(t!("Building {shown}", shown), steps, cx);
        let task = cx.spawn_in(window, async move |this, cx| {
            let made = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.runner.building = None;
                this.runner.progress = None;
                let time = took(started.elapsed());
                let outcome = made.map(|made| this.take_made(made, &name, &setup, &mut plan, cx));
                this.built(outcome, plan, goal, time, window, cx);
                cx.notify();
            });
        });
        self.runner.building = Some((stop, task));
        cx.notify();
    }

    /// Turns the answer of such a build into the one of our own builds.
    fn take_made(
        &mut self,
        made: Made,
        name: &str,
        setup: &Setup,
        plan: &mut Plan,
        cx: &mut Context<Self>,
    ) -> Built {
        let configuration = made.model.as_ref().and_then(|model| {
            let kind = self.builder.read(cx).configuration()?.name.clone();
            model.configuration(&kind).cloned()
        });
        // A build with checks is another one, which nobody else needs to know.
        let is_usual = self
            .builder
            .read(cx)
            .setup(Extra::Nothing)
            .is_some_and(|usual| usual.place() == setup.place());
        if let Some(model) = made.model.filter(|_| is_usual) {
            self.builder
                .update(cx, |builder, cx| builder.use_model(model, cx));
        }
        match made.outcome {
            Outcome::Stopped => Built::Stopped,
            Outcome::Failed { problems, details } => Built::Failed { problems, details },
            Outcome::Done { warnings, .. } => {
                let target = configuration.as_ref().and_then(|it| it.target(name));
                let program = target.and_then(|target| target.file.clone());
                if let Some((starter, known)) = setup.test_starter().zip(configuration.as_ref()) {
                    plan.listed = Some(ListedTests {
                        starter,
                        place: setup.place().to_owned(),
                        configuration: known.name.clone(),
                        tests: known.tests.clone(),
                    });
                }
                plan.search = configuration.map_or(Vec::new(), |it| it.library_folders());
                Built::Built {
                    program: program.unwrap_or_default(),
                    sources: Vec::new(),
                    warnings,
                }
            }
        }
    }

    /// What the menu beside Run has for a project that says itself which programs it has.
    pub(super) fn builder_menu(
        &self,
        mut menu: PopupMenu,
        project: &Project,
        this: &Entity<Self>,
        cx: &App,
    ) -> PopupMenu {
        let builder = self.builder.read(cx);
        let read = |words: &'static str| menu_item(words).action(Box::new(Do(Command::ReadCMake)));
        let folder = self.folder.as_deref();
        let Some(system) = folder.and_then(|folder| self.system_of(folder, cx)) else {
            return menu;
        };
        match builder.state {
            Reading::None => return menu,
            Reading::Untrusted => {
                return menu
                    .separator()
                    .item(read(t("Show the programs of this project…")));
            }
            Reading::Missing => {
                let this = this.clone();
                let offer = move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    this.update(cx, |this, cx| this.offer_tools(None, window, cx));
                };
                let words = menu_item(t("This project needs CMake…")).on_click(offer);
                return menu.separator().item(words);
            }
            _ => {}
        }
        let chosen = self.chosen_build();
        let choose = |change: Box<dyn Fn(&mut Chosen)>| {
            let this = this.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| {
                    this.choose_build(|chosen| change(chosen), cx)
                });
            }
        };
        menu = menu.separator().label(match system {
            System::CMake => t("CMake programs"),
            System::Meson => t("Meson programs"),
            System::Make | System::List => t("Programs of the Makefile"),
            System::Other(ide) => ide.name(),
        });
        let has_own = |name: &str| {
            let mut all = project.programs.iter().flatten();
            // With the same name, it is this one with its arguments.
            all.any(|program| program.target == name && program.name == name)
        };
        let programs = builder.configuration().into_iter();
        let programs = programs.flat_map(|it| it.programs());
        let mut is_empty = true;
        for program in programs.filter(|program| !has_own(&program.name)) {
            is_empty = false;
            let (this, name) = (this.clone(), program.name.clone());
            menu = menu.item(
                menu_item(name.clone())
                    .checked(chosen.target.as_ref() == Some(&name))
                    .on_click(move |_, _, cx| {
                        this.update(cx, |this, cx| this.choose_target(Some(name.clone()), cx));
                    }),
            );
        }
        if builder.state == Reading::Failed {
            let this = this.clone();
            menu = menu.item(
                menu_item(t("The project can't be read. Show why")).on_click(move |_, _, cx| {
                    this.update(cx, |this, cx| this.show_panel(Panel::Problems, cx));
                }),
            );
        } else if is_empty {
            let words = match builder.model() {
                None => t("Reading the project…"),
                Some(_) => t("None besides those above"),
            };
            menu = menu.item(menu_item(words).disabled(true));
        }
        if matches!(system, System::Make | System::List) {
            return menu.separator().item(read(t("Read the project again")));
        }
        menu = menu.separator().label(match system {
            System::Other(_) => t("How it is built").to_owned(),
            _ => t!("How {name} builds", name = system.name()),
        });
        // The two that other IDEs give every new project.
        let kinds = match system {
            System::Other(_) => &KINDS[..2],
            _ => &KINDS[..],
        };
        for &(kind, label) in kinds {
            let is_chosen = chosen.preset.is_none() && chosen.kind() == kind;
            let change = move |chosen: &mut Chosen| {
                (chosen.kind, chosen.preset) = (Some(kind.to_owned()), None);
            };
            menu = menu.item(
                menu_item(t(label))
                    .checked(is_chosen)
                    .on_click(choose(Box::new(change))),
            );
        }
        if !builder.presets.is_empty() {
            menu = menu.label(t("Presets of the project"));
        }
        for preset in &builder.presets {
            let name = preset.name.clone();
            let is_chosen = chosen.preset.as_ref() == Some(&name);
            let change = move |chosen: &mut Chosen| chosen.preset = Some(name.clone());
            menu = menu.item(
                menu_item(preset.label.clone())
                    .checked(is_chosen)
                    .on_click(choose(Box::new(change))),
            );
        }
        menu.separator().item(read(t("Read the project again")))
    }

    /// The standard that the project compiles a file with, for the status bar.
    pub(super) fn known_standard(&self, file: &Path, cx: &App) -> Option<&'static str> {
        let model = self.builder.read(cx).model()?;
        Some(match model.standard_of(file)? {
            Standard::Named(id) => {
                let mut c = CStandard::ALL.iter();
                let mut cpp = CppStandard::ALL.iter();
                let label = c.find(|it| it.id() == id).map(|it| it.label());
                label.or_else(|| cpp.find(|it| it.id() == id).map(|it| it.label()))?
            }
            // The one of the compiler, which changes with its version.
            Standard::Usual => match language::of_source(file)? {
                Language::C => "C",
                Language::Cpp => "C++",
            },
        })
    }

    /// For the status bar.
    pub(super) fn builder_status(&self, cx: &App) -> Option<String> {
        let builder = self.builder.read(cx);
        match builder.state {
            Reading::Reading => Some(t("Reading the project…").to_owned()),
            Reading::Missing => {
                let packages = builder.missing();
                let name = match (builder.too_old(), packages.first()) {
                    (Some((needed, _)), _) => format!("CMake {needed}"),
                    (None, Some(package)) => package.name.to_owned(),
                    (None, None) => "CMake".to_owned(),
                };
                Some(t!("This project needs {name}", name))
            }
            _ => None,
        }
    }

    pub(super) fn lacks_tools(&self, cx: &App) -> bool {
        self.builder.read(cx).state == Reading::Missing
    }

    /// The file of a program with `main`, for the web IDE and for people who look.
    pub(super) fn main_of(&self, target: &str, cx: &App) -> Option<PathBuf> {
        let builder = self.builder.read(cx);
        main_of(builder.configuration()?.target(target)?)
    }
}

/// For systems without a package.
fn explain_missing(window: &mut Window, cx: &mut App) {
    ask(
        t("This project needs CMake"),
        t(
            "This project is built with CMake and Ninja, which aren't on this computer. Install them with the package manager of your system. Then choose “Read the project again” in the Build menu.",
        ),
        vec![Answer::close("OK").main()],
        window,
        cx,
    );
}
