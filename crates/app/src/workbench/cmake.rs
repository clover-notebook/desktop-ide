//! Building and starting what a CMake project has.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use async_channel::Receiver;
use clover_cmake::model::{Configuration, Kind, Model, Standard};
use clover_cmake::own;
use clover_cmake::project::{Outcome, Setup};
use clover_project::Project;
use clover_settings::commands::Command;
use clover_toolchain::build::Outcome as Built;
use clover_toolchain::compiler::Compiler;
use clover_toolchain::language::{self, Language};
use clover_toolchain::options::{CStandard, CppStandard, Options};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{prelude::*, *};

use super::run::{Goal, Plan, State, Target};
use super::{Panel, Workbench};
use crate::ask::{Answer, ask, failed, tell};
use crate::cmake::{CMake, CMakeEvent, Chosen, KINDS, State as Reading, Wanted, is_project, shelf};
use crate::preferences::Do;
use crate::terminal_view::took;

/// The name that CMake has for everything.
const ALL: &str = "all";
/// More answers don't fit in a question.
const MOST_ANSWERS: usize = 3;

/// What a build brings back, besides what it said.
struct Made {
    outcome: Outcome<()>,
    model: Option<Model>,
}

impl Workbench {
    fn chosen_cmake(&self) -> Chosen {
        let folder = self.folder.as_ref();
        let chosen = folder.and_then(|folder| self.session.cmake.get(folder));
        chosen.cloned().unwrap_or_default()
    }

    /// Tells the project what it is built with. Runs with everything that `set_up_code`
    /// follows.
    pub(super) fn follow_cmake(&mut self, compiler: &Compiler, cx: &mut Context<Self>) {
        let folder = self.folder.clone().filter(|folder| is_project(folder));
        let is_trusted = folder
            .as_ref()
            .is_some_and(|folder| self.session.is_trusted(folder));
        let wanted = folder.map(|folder| Wanted {
            folder,
            compiler: compiler.clone(),
            choice: self.chosen_cmake().choice(),
        });
        self.cmake
            .update(cx, |cmake, cx| cmake.follow(wanted, is_trusted, cx));
    }

    pub(super) fn cmake_commands(&self, cx: &App) -> Arc<Vec<serde_json::Value>> {
        let model = self.cmake.read(cx).model();
        model
            .map(|model| model.commands.clone())
            .unwrap_or_default()
    }

    pub(super) fn on_cmake(
        &mut self,
        _: &Entity<CMake>,
        _: &CMakeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_up_code(cx);
        for document in self.documents() {
            let path = document.read(cx).path.clone();
            self.mark_problems(&path, cx);
        }
        let cmake = self.cmake.read(cx);
        let is_known = cmake.model().is_some();
        if !is_known && cmake.state == Reading::Reading {
            return;
        }
        let Some((target, goal)) = self.runner.waiting_for_cmake.take() else {
            return;
        };
        if is_known || cmake.state == Reading::Missing {
            self.run_target(target, goal, window, cx);
        } else {
            self.show_panel(Panel::Problems, cx);
        }
    }

    pub(super) fn read_cmake(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.cmake.read(cx).state {
            Reading::None => tell("Open a folder with a CMakeLists.txt first.", window, cx),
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
                        this.cmake.update(cx, |cmake, cx| cmake.read_again(cx));
                    });
                })
                .detach();
            }
        }
    }

    pub(super) fn build_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.folder.clone().filter(|folder| is_project(folder));
        let Some(folder) = folder else {
            let words = "This is only for folders with a CMakeLists.txt. Build compiles the program of the open file.";
            return tell(words, window, cx);
        };
        self.run_target(Target::of_cmake(&folder, ALL), Goal::Build, window, cx);
    }

    /// What Run starts if someone chose a program of CMake.
    pub(super) fn chosen_target(&self) -> Option<Target> {
        let folder = self.folder.as_ref().filter(|folder| is_project(folder))?;
        Some(Target::of_cmake(folder, &self.chosen_cmake().target?))
    }

    fn choose_cmake(&mut self, change: impl FnOnce(&mut Chosen), cx: &mut Context<Self>) {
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
        if name.is_some() || self.chosen_cmake().target.is_some() {
            self.choose_cmake(|chosen| chosen.target = name, cx);
        }
    }

    /// The name of the program that CMake makes of a file.
    pub(super) fn target_of(&self, file: &Path, cx: &App) -> Option<String> {
        let cmake = self.cmake.read(cx);
        let target = cmake.configuration()?.target_of(file)?;
        (target.kind == Kind::Program).then(|| target.name.clone())
    }

    /// Builds with CMake what belongs to its project. The answer is `false` for programs
    /// that it doesn't know, which the app builds itself.
    pub(super) fn build_with_cmake(
        &mut self,
        target: &Target,
        goal: Goal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let folder = self.folder.clone();
        let Some(folder) = folder.filter(|folder| target.main.starts_with(folder)) else {
            return false;
        };
        let project = match clover_project::load(&folder) {
            Ok(project) => project,
            Err(problem) => {
                failed(problem, window, cx);
                return true;
            }
        };
        let named = match (&target.cmake, &target.program) {
            (Some(name), _) => Some(name.clone()),
            (None, Some(program)) => {
                let name = project.program(program).map(|it| it.target.clone());
                match name.filter(|name| !name.is_empty()) {
                    Some(name) => Some(name),
                    // The project says itself how to build this one.
                    None => return false,
                }
            }
            (None, None) => None,
        };
        let cmake = self.cmake.read(cx);
        let is_needed = named.is_some();
        match cmake.state {
            Reading::None | Reading::Untrusted => {
                if is_needed {
                    let words = "CMake builds this program, but this folder has no CMakeLists.txt.";
                    failed(words, window, cx);
                }
                return is_needed;
            }
            Reading::Missing => {
                if is_needed {
                    self.offer_tools(Some((target.clone(), goal)), window, cx);
                }
                return is_needed;
            }
            _ => {}
        }
        let Some(configuration) = cmake.configuration().cloned() else {
            // It is still being read, or it had a mistake that may be gone now.
            let is_reading = cmake.state == Reading::Reading;
            self.runner.waiting_for_cmake = Some((target.clone(), goal));
            if !is_reading {
                self.cmake.update(cx, |cmake, cx| cmake.read_again(cx));
            }
            return true;
        };
        let name = match named {
            Some(name) if name == ALL || configuration.target(&name).is_some() => name,
            Some(name) => {
                let words = format!(
                    "CMake doesn't build “{name}” in this project anymore. Choose another program in the menu beside Run."
                );
                failed(words, window, cx);
                return true;
            }
            None => {
                let Some(found) = configuration.target_of(&target.main) else {
                    return false;
                };
                if found.kind == Kind::Program || goal == Goal::Build {
                    found.name.clone()
                } else {
                    // A library can't run, but a program that uses it can.
                    let title = format!("This file belongs to the library {}", found.name);
                    match self.likely_program(&configuration) {
                        Some(name) => name,
                        None => {
                            self.ask_target(title, &folder, &configuration, goal, window, cx);
                            return true;
                        }
                    }
                }
            }
        };
        let own = Target {
            program: target.program.clone(),
            ..Target::of_cmake(&folder, &name)
        };
        if goal == Goal::RunBoxed {
            let words = "The safe box only runs programs that Clover Notebook builds itself, without CMake. Use Run or Run with checks instead.";
            failed(words, window, cx);
            return true;
        }
        if goal == Goal::Debug && self.offer_debug_kind(&own, window, cx) {
            return true;
        }
        self.start_cmake(own, &target.main, &folder, &project, goal, window, cx);
        true
    }

    /// Only the project knows what its presets are for, so the app doesn't change one. But
    /// a debugger that never stops anywhere needs an explanation.
    fn offer_debug_kind(
        &self,
        target: &Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(preset) = self.chosen_cmake().preset else {
            return false;
        };
        let cmake = self.cmake.read(cx);
        let name = target.cmake.as_deref().unwrap_or_default();
        let sources = cmake.configuration().and_then(|it| it.target(name));
        let sources = sources.map(|target| &target.sources);
        let is_fine = cmake.model().zip(sources);
        if is_fine.is_none_or(|(model, sources)| model.helps_debuggers(sources)) {
            return false;
        }
        let shown = cmake.presets.iter().find(|it| it.name == preset);
        let shown = shown.map_or(preset, |it| it.label.clone());
        let (this, target) = (cx.entity(), target.clone());
        let switch = Answer::new("Debug without the preset", move |window, cx| {
            this.update(cx, |this, cx| {
                let kind = Some(KINDS[0].0.to_owned());
                this.choose_cmake(|chosen| (chosen.kind, chosen.preset) = (kind, None), cx);
                this.run_target(target.clone(), Goal::Debug, window, cx);
            });
        });
        ask(
            format!("“{shown}” can't be debugged"),
            "This preset leaves out what a debugger needs, so it would never stop at a breakpoint. The kind “Debug” in the menu beside Run has it, with the usual options of the project.",
            vec![Answer::close("Cancel"), switch.main()],
            window,
            cx,
        );
        true
    }

    /// Asks before it downloads what this computer lacks. `waiting` runs afterwards.
    fn offer_tools(
        &self,
        waiting: Option<(Target, Goal)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let packages = self.cmake.read(cx).missing();
        let Some(first) = packages.first() else {
            return explain_missing(window, cx);
        };
        let name = first.name;
        let size: u64 = packages.iter().map(|package| package.size).sum();
        let what = match packages.len() {
            1 => "CMake is on this computer, but not a program that starts the compilers for it. Clover Notebook can download Ninja, which does.".to_owned(),
            _ => "CMake says how this project is built, but it isn't on this computer. Clover Notebook can download it, together with Ninja, which starts the compilers.".to_owned(),
        };
        let detail = format!(
            "{what} That is {:.1} MB, once. Only this app uses it, and nothing else on the computer changes.",
            size as f64 / 1e6
        );
        let this = cx.entity();
        let get = Answer::new(format!("Get {name}"), move |window, cx| {
            this.update(cx, |this, cx| this.get_tools(waiting.clone(), window, cx));
        });
        let title = format!("This project needs {name}");
        let answers = vec![Answer::close("Cancel"), get.main()];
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
        let packages = self.cmake.read(cx).missing();
        let Some(name) = packages.first().map(|package| package.name) else {
            return;
        };
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let (send, steps) = async_channel::unbounded();
        self.runner.state = State::Building;
        self.runner.progress = Some(format!("Downloading {name}…"));
        let work = cx.background_executor().spawn(async move {
            let last = Cell::new(0);
            own::get(&packages, &shelf(), &stopped, |percent| {
                if last.replace(percent) != percent {
                    let _ = send.try_send(percent);
                }
            })
        });
        self.show_steps(format!("Downloading {name}"), steps, cx);
        let task = cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.runner.building = None;
                this.runner.progress = None;
                this.runner.state = State::Idle;
                match result {
                    Ok(()) => {
                        this.runner.waiting_for_cmake = waiting;
                        this.cmake.update(cx, |cmake, cx| cmake.read_again(cx));
                    }
                    Err(own::Problem::Stopped) => {}
                    Err(problem) => failed(format!("{name} isn't here yet. {problem}"), window, cx),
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
    pub(super) fn misses_cmake(
        &self,
        target: &Target,
        goal: Goal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let folder = self.folder.as_ref();
        let is_missing = self.cmake.read(cx).state == Reading::Missing
            && folder.is_some_and(|folder| target.main.starts_with(folder));
        if is_missing {
            self.offer_tools(Some((target.clone(), goal)), window, cx);
        }
        is_missing
    }

    /// The one that ran before, or the only one there is.
    fn likely_program(&self, configuration: &Configuration) -> Option<String> {
        let last = self.runner.last.as_ref();
        let last = last.and_then(|last| last.cmake.as_ref());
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
        if self.cmake.read(cx).state == Reading::Missing {
            self.offer_tools(None, window, cx);
            return true;
        }
        let configuration = self.cmake.read(cx).configuration().cloned();
        let Some((folder, configuration)) = self.folder.clone().zip(configuration) else {
            return false;
        };
        match self.likely_program(&configuration) {
            Some(name) => self.run_target(Target::of_cmake(&folder, &name), goal, window, cx),
            None => {
                let title = "Which program do you want to run?".to_owned();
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
        let mut answers = vec![Answer::close("Cancel")];
        for program in configuration.programs().take(MOST_ANSWERS) {
            let name = &program.name;
            let (this, target) = (this.clone(), Target::of_cmake(folder, name));
            answers.push(Answer::new(format!("Run {name}"), move |window, cx| {
                this.update(cx, |this, cx| {
                    this.run_target(target.clone(), goal, window, cx)
                });
            }));
        }
        let detail = match count {
            0 => "This project builds no program that could run.",
            count if count > MOST_ANSWERS => {
                "Choose the program that you want in the menu beside Run. There are more than fit here."
            }
            _ => "Choose a program of the project.",
        };
        let last = answers.pop().expect("there is always one");
        answers.push(last.main());
        ask(title, detail, answers, window, cx);
    }

    #[allow(clippy::too_many_arguments)]
    fn start_cmake(
        &mut self,
        target: Target,
        file: &Path,
        folder: &Path,
        project: &Project,
        goal: Goal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = target.cmake.clone().unwrap_or_default();
        let cmake = self.cmake.read(cx);
        let setup = cmake.setup(goal == Goal::Debug, goal == Goal::RunChecked);
        let Some(setup) = setup else {
            return self.offer_tools(Some((target, goal)), window, cx);
        };
        let turns = cmake.turns.clone();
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
        let mut plan = match Plan::new(target, title, folder, program, setup.compiler.clone()) {
            Ok(plan) => plan,
            Err(problem) => return failed(problem, window, cx),
        };
        if goal == Goal::RunChecked {
            let checked = Options {
                checks: true,
                ..Options::default()
            };
            for (name, value) in checked.environment(&setup.compiler) {
                let value = value.to_owned();
                plan.environment.entry(name.to_owned()).or_insert(value);
            }
        }
        if goal != Goal::Build {
            self.runner.last = Some(plan.target.clone());
            self.last_cells = None;
        }
        let shown = match name.as_str() {
            ALL => "everything".to_owned(),
            name => name.to_owned(),
        };
        self.runner.state = State::Building;
        self.runner.progress = Some(format!("Building {shown}…"));
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let started = Instant::now();
        let (send, steps) = async_channel::unbounded();
        let (making, wanted) = (setup.clone(), name.clone());
        let work = cx.background_executor().spawn(async move {
            turns.take(&making.place, || {
                make(&making, &wanted, &stopped, |percent| {
                    let _ = send.try_send(percent);
                })
            })
        });
        self.show_steps(format!("Building {shown}"), steps, cx);
        let task = cx.spawn_in(window, async move |this, cx| {
            let made = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.runner.building = None;
                this.runner.progress = None;
                let time = took(started.elapsed());
                let outcome = made.map(|made| this.take_cmake(made, &name, &setup, &mut plan, cx));
                this.built(outcome, plan, goal, time, window, cx);
                cx.notify();
            });
        });
        self.runner.building = Some((stop, task));
        cx.notify();
    }

    /// Turns the answer of CMake into the one of our own builds.
    fn take_cmake(
        &mut self,
        made: Made,
        name: &str,
        setup: &Setup,
        plan: &mut Plan,
        cx: &mut Context<Self>,
    ) -> Built {
        let configuration = made.model.as_ref().and_then(|model| {
            let kind = self.cmake.read(cx).configuration()?.name.clone();
            model.configuration(&kind).cloned()
        });
        // A build with checks is another one, which nobody else needs to know.
        let is_usual = self
            .cmake
            .read(cx)
            .setup(false, false)
            .is_some_and(|usual| usual.place == setup.place);
        if let Some(model) = made.model.filter(|_| is_usual) {
            self.cmake
                .update(cx, |cmake, cx| cmake.use_model(model, cx));
        }
        match made.outcome {
            Outcome::Stopped => Built::Stopped,
            Outcome::Failed { problems, details } => Built::Failed { problems, details },
            Outcome::Done { warnings, .. } => {
                let target = configuration.as_ref().and_then(|it| it.target(name));
                let program = target.and_then(|target| target.file.clone());
                plan.search = configuration.map_or(Vec::new(), |it| it.library_folders());
                Built::Built {
                    program: program.unwrap_or_default(),
                    sources: Vec::new(),
                    warnings,
                }
            }
        }
    }

    /// What the menu beside Run has for a CMake project.
    pub(super) fn cmake_menu(
        &self,
        mut menu: PopupMenu,
        project: &Project,
        this: &Entity<Self>,
        cx: &App,
    ) -> PopupMenu {
        let cmake = self.cmake.read(cx);
        let read = |words: &'static str| {
            PopupMenuItem::new(words).action(Box::new(Do(Command::ReadCMake)))
        };
        match cmake.state {
            Reading::None => return menu,
            Reading::Untrusted => {
                return menu.separator().item(read("Show the programs of CMake…"));
            }
            Reading::Missing => {
                let this = this.clone();
                let offer = move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    this.update(cx, |this, cx| this.offer_tools(None, window, cx));
                };
                let words = PopupMenuItem::new("This project needs CMake…").on_click(offer);
                return menu.separator().item(words);
            }
            _ => {}
        }
        let chosen = self.chosen_cmake();
        let choose = |change: Box<dyn Fn(&mut Chosen)>| {
            let this = this.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| {
                    this.choose_cmake(|chosen| change(chosen), cx)
                });
            }
        };
        menu = menu.separator().label("CMake programs");
        let has_own = |name: &str| {
            let mut all = project.programs.iter().flatten();
            // With the same name, it is this one with its arguments.
            all.any(|program| program.target == name && program.name == name)
        };
        let programs = cmake.configuration().into_iter();
        let programs = programs.flat_map(|it| it.programs());
        let mut is_empty = true;
        for program in programs.filter(|program| !has_own(&program.name)) {
            is_empty = false;
            let (this, name) = (this.clone(), program.name.clone());
            menu = menu.item(
                PopupMenuItem::new(name.clone())
                    .checked(chosen.target.as_ref() == Some(&name))
                    .on_click(move |_, _, cx| {
                        this.update(cx, |this, cx| this.choose_target(Some(name.clone()), cx));
                    }),
            );
        }
        if cmake.state == Reading::Failed {
            let this = this.clone();
            menu = menu.item(
                PopupMenuItem::new("CMake can't read it. Show why").on_click(move |_, _, cx| {
                    this.update(cx, |this, cx| this.show_panel(Panel::Problems, cx));
                }),
            );
        } else if is_empty {
            let words = match cmake.model() {
                None => "Reading the project…",
                Some(_) => "None besides those above",
            };
            menu = menu.item(PopupMenuItem::new(words).disabled(true));
        }
        menu = menu.separator().label("How CMake builds");
        for (kind, label) in KINDS {
            let is_chosen = chosen.preset.is_none() && chosen.kind() == kind;
            let change = move |chosen: &mut Chosen| {
                (chosen.kind, chosen.preset) = (Some(kind.to_owned()), None);
            };
            menu = menu.item(
                PopupMenuItem::new(label)
                    .checked(is_chosen)
                    .on_click(choose(Box::new(change))),
            );
        }
        if !cmake.presets.is_empty() {
            menu = menu.label("Presets of the project");
        }
        for preset in &cmake.presets {
            let name = preset.name.clone();
            let is_chosen = chosen.preset.as_ref() == Some(&name);
            let change = move |chosen: &mut Chosen| chosen.preset = Some(name.clone());
            menu = menu.item(
                PopupMenuItem::new(preset.label.clone())
                    .checked(is_chosen)
                    .on_click(choose(Box::new(change))),
            );
        }
        menu.separator().item(read("Read the project again"))
    }

    /// The standard that CMake compiles a file with, for the status bar.
    pub(super) fn cmake_standard(&self, file: &Path, cx: &App) -> Option<&'static str> {
        let model = self.cmake.read(cx).model()?;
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
    pub(super) fn cmake_status(&self, cx: &App) -> Option<&'static str> {
        let cmake = self.cmake.read(cx);
        match cmake.state {
            Reading::Reading => Some("Reading the CMake project…"),
            Reading::Missing => Some("This project needs CMake"),
            _ => None,
        }
    }

    /// The file of a program with `main`, for the web IDE and for people who look.
    pub(super) fn main_of(&self, target: &str, cx: &App) -> Option<PathBuf> {
        let cmake = self.cmake.read(cx);
        let target = cmake.configuration()?.target(target)?;
        let has_main = |file: &&PathBuf| {
            let text = std::fs::read_to_string(file).unwrap_or_default();
            text.contains("main(") || text.contains("main (")
        };
        let found = target.sources.iter().find(has_main);
        found.or(target.sources.first()).cloned()
    }
}

/// Runs away from the window. A build of its own kind has to read the project first.
fn make(
    setup: &Setup,
    name: &str,
    stop: &AtomicBool,
    on_percent: impl FnMut(u8),
) -> std::io::Result<Made> {
    let mut said = Vec::new();
    if !setup.is_read() {
        match setup.read(stop)? {
            Outcome::Done { warnings, .. } => said = warnings,
            Outcome::Failed { problems, details } => {
                return Ok(Made {
                    outcome: Outcome::Failed { problems, details },
                    model: None,
                });
            }
            Outcome::Stopped => {
                return Ok(Made {
                    outcome: Outcome::Stopped,
                    model: None,
                });
            }
        }
    }
    let kind = crate::cmake::kind_of(&setup.choice);
    let model = setup.model()?;
    let kind = model.configuration(kind).map(|it| it.name.clone());
    let kind = kind.unwrap_or_default();
    let target = Some(name).filter(|name| *name != ALL);
    let mut outcome = setup.build(&kind, target, stop, on_percent)?;
    if let Outcome::Done { warnings, .. } = &mut outcome {
        warnings.splice(0..0, said);
    }
    Ok(Made {
        outcome,
        model: Some(setup.model().unwrap_or(model)),
    })
}

/// For systems without a package.
fn explain_missing(window: &mut Window, cx: &mut App) {
    ask(
        "This project needs CMake",
        "This project is built with CMake and Ninja, which aren't on this computer. Install them with the package manager of your system. Then choose “Read the CMake project again” in the Build menu.",
        vec![Answer::close("OK").main()],
        window,
        cx,
    );
}
