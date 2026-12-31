//! Finds the tests of the project, builds and starts their programs one after the
//! other, and tells the panel how each went.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Instant, SystemTime};

pub(super) use clover_build::testing::is_of_others;
use clover_build::testing::{
    MOST_BYTES, Wanted, cases, explain, find_listed, find_named, found_in, is_own_source, jobs,
    only_program_of, program_of_listed, with_listed, without_place,
};
use clover_settings::commands::Command;
use clover_tests::find::{Found, Read, in_file};
use clover_tests::inputs;
use clover_tests::read::Event;
use clover_tests::run::{Launch, Running, Told};
use clover_tests::{Failure, Framework, Test};
use clover_toolchain::diagnostics::{Diagnostic, Severity};
use clover_words::t;
use gpui_kit::component::input::EditorState;
use gpui_kit::{prelude::*, *};

use super::coverage::Recording;
use super::run::{Goal, Plan, Target};
use super::{Panel, Side, Workbench};
use crate::ask::{failed, tell};
use crate::builder::{ALL, State as Reading};
use crate::comparison::Before;
use crate::debug_marks::Place;
use crate::document::Document;
use crate::test_signs;
use crate::tests_panel::{TestsEvent, TestsPanel};
use clover_run::ending::took;

type Job = clover_build::testing::Job<Target>;

#[derive(Clone)]
enum Which {
    All,
    Failed,
    Of(PathBuf, Option<Test>),
}

/// What the debugger starts instead of the whole program, once.
enum Debugged {
    /// With what makes a framework run only one test.
    Filter(String),
    /// As the project lists it.
    Listed(Test),
    /// With what is in the folder for this input.
    Input(PathBuf, Test),
}

/// What was read of a file, and of which version of it.
type Known = HashMap<PathBuf, (SystemTime, u64, Option<Read>)>;

#[derive(Default)]
pub struct Testing {
    waiting: VecDeque<Job>,
    current: Option<Job>,
    /// What to run once CMake has read the project.
    wanted: Option<Which>,
    program: Option<(Running, Task<()>)>,
    recording: Option<Recording>,
    started: Option<Instant>,
    /// The tasks before a build ran.
    pub(super) prepared: bool,
    /// What the compiler said about all programs of this run.
    problems: Vec<Diagnostic>,
    /// A library to offer once everything else ran.
    lacks: Option<(Vec<Diagnostic>, Target)>,
    /// The debugger starts with this one only.
    debugged: Option<Debugged>,
    /// The tests in the code, without what the project lists.
    in_code: Vec<(PathBuf, Found)>,
    known: Arc<Mutex<Known>>,
    /// The list of files that was looked through last.
    looked_at: Option<Arc<Vec<PathBuf>>>,
    looking: Option<Task<()>>,
}

impl Testing {
    fn is_active(&self) -> bool {
        self.current.is_some() || !self.waiting.is_empty() || self.wanted.is_some()
    }

    /// Whether a program with tests runs now.
    pub fn is_running(&self) -> bool {
        self.program.is_some()
    }
}

impl Workbench {
    /// Keeps the panel up to date while people see it. Runs after every change here.
    pub(super) fn follow_tests(&mut self, cx: &mut Context<Self>) {
        let looked_at = self.testing.looked_at.as_ref();
        let is_new = looked_at.is_none_or(|files| !Arc::ptr_eq(files, &self.files));
        if self.side != Some(Side::Tests) || !is_new {
            return;
        }
        let work = self.find_tests(cx);
        self.testing.looking = Some(cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |this, cx| this.show_tests(found, cx));
        }));
    }

    /// Shows the signs of tests in this document.
    pub(super) fn follow_test_signs(
        &mut self,
        document: &Entity<Document>,
        editor: &Entity<EditorState>,
        place: Place,
        cx: &mut Context<Self>,
    ) {
        let root = self.folder.as_deref().unwrap_or(Path::new(""));
        if !is_own_source(&document.read(cx).path, root) {
            return;
        }
        let signs = test_signs::follow(editor, place, &self.tests, &self.bookmarks, cx);
        cx.observe(&signs, |_, _, cx| cx.notify()).detach();
        self.test_signs.insert(document.entity_id(), signs);
    }

    /// CMake has read the project, which can list other tests now.
    pub(super) fn list_tests_again(&mut self, cx: &mut Context<Self>) {
        if self.testing.looked_at.is_some() {
            self.show_tests(self.testing.in_code.clone(), cx);
        }
    }

    fn show_tests(&mut self, found: Vec<(PathBuf, Found)>, cx: &mut Context<Self>) {
        let root = self.folder.clone();
        self.testing.in_code = found.clone();
        let builder = self.builder.read(cx);
        let found = match (builder.system(), builder.configuration()) {
            (Some(system), Some(configuration)) => {
                let root = root.as_deref().unwrap_or(Path::new(""));
                with_listed(found, system, configuration, root)
            }
            _ => found,
        };
        self.tests
            .update(cx, |panel, cx| panel.set_tests(root, found, cx));
    }

    /// Reads only files that changed since the last time.
    pub(super) fn find_tests(&mut self, cx: &mut Context<Self>) -> Task<Vec<(PathBuf, Found)>> {
        self.testing.looked_at = Some(self.files.clone());
        let files = self.files.clone();
        let root = self.folder.clone().unwrap_or_default();
        // A file can be open without a folder.
        let open = self.active_document().and_then(|document| {
            let document = document.read(cx);
            let is_known = document.untitled || self.files.contains(&document.path);
            (!is_known).then(|| document.path.clone())
        });
        let known = self.testing.known.clone();
        cx.background_executor().spawn(async move {
            let mut known = known.lock().unwrap_or_else(PoisonError::into_inner);
            let mut before = std::mem::take(&mut *known);
            let files = files.iter().chain(&open);
            let own: Vec<_> = files.filter(|path| is_own_source(path, &root)).collect();
            let mut read = Vec::new();
            for &path in &own {
                let Ok(about) = std::fs::metadata(path) else {
                    continue;
                };
                let changed = about.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                let entry = match before.remove(path) {
                    Some(entry) if (entry.0, entry.1) == (changed, about.len()) => entry,
                    _ if about.len() > MOST_BYTES => continue,
                    _ => {
                        let bytes = std::fs::read(path).unwrap_or_default();
                        let text = String::from_utf8_lossy(&bytes);
                        (changed, about.len(), in_file(path, &text))
                    }
                };
                read.extend(entry.2.clone().map(|read| (path.clone(), read)));
                known.insert(path.clone(), entry);
            }
            read.sort_by(|(a, _), (b, _)| a.cmp(b));
            found_in(read, own)
        })
    }

    pub(super) fn run_test_command(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            Command::Tests if self.side == Some(Side::Tests) => {
                self.side = None;
                self.focus_editor(window, cx);
            }
            Command::Tests => self.show_side(Side::Tests, cx),
            Command::RunTests => self.run_tests(Which::All, window, cx),
            Command::RunTestsCovered => self.run_covered_tests(window, cx),
            Command::RunFailedTests => self.run_failed_tests(window, cx),
            _ => {
                let Some((file, line)) = self.test_place_here(cx) else {
                    return tell(t("Put the cursor in a test first."), window, cx);
                };
                self.with_tests(window, cx, move |this, window, cx| {
                    let files = this.tests.read(cx).files();
                    let found = files.iter().find(|(path, _)| *path == file);
                    let found = found.map(|(_, found)| found.clone());
                    // The last one that starts at the cursor or above it.
                    let test = found.as_ref().and_then(|found| {
                        let tests = found.tests.iter();
                        let above = tests.filter(|test| test.line <= line);
                        above.max_by_key(|test| test.line).or(found.tests.first())
                    });
                    let Some(test) = test.cloned() else {
                        let words = t("Clover Notebook finds no test in this file.");
                        return tell(words, window, cx);
                    };
                    match command {
                        Command::DebugTestHere => this.debug_test(&file, &test, window, cx),
                        _ => {
                            this.count_lines_of_tests(false);
                            this.start_tests(Which::Of(file, Some(test)), window, cx);
                        }
                    }
                });
            }
        }
    }

    /// The line of the cursor, in code or where a project lists its tests.
    fn test_place_here(&self, cx: &App) -> Option<(PathBuf, u32)> {
        if let Some(place) = self.breakpoint_here(cx) {
            return Some((place.file, place.line));
        }
        let document = self.active_document()?.read(cx);
        let line = document.editor_in_use(cx)?.read(cx).cursor_position().line + 1;
        clover_cmake::is_part(&document.path).then(|| (document.path.clone(), line))
    }

    pub(super) fn on_tests(
        &mut self,
        _: &Entity<TestsPanel>,
        event: &TestsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            TestsEvent::Run(file, test) => {
                self.run_tests(Which::Of(file.clone(), test.clone()), window, cx);
            }
            TestsEvent::Debug(file, test) => self.debug_test(file, test, window, cx),
            TestsEvent::Open(file, line) => self.go_to_place(file, *line, 1, window, cx),
            TestsEvent::AddInput(folder) => {
                if let Some(source) = inputs::source_of(folder) {
                    self.ask_for_input(&source, window, cx);
                }
            }
            TestsEvent::Accept(folder, test, printed) => {
                self.accept_output(folder, test, printed, window, cx);
            }
            TestsEvent::Compare(folder, test, printed) => {
                let expected = inputs::output_of(folder, &test.name);
                self.compare(&expected, Before::Printed(printed.clone()), window, cx);
            }
        }
    }

    /// Those that run already go on as they started.
    fn count_lines_of_tests(&mut self, on: bool) {
        if !self.testing.is_active() && !self.runner.is_building() {
            self.recorded.of_tests = on;
        }
    }

    /// Runs one input that was just made.
    pub(super) fn try_input(
        &mut self,
        folder: PathBuf,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let test = Test {
            suite: None,
            name,
            kind: clover_tests::Kind::Single,
            line: 1,
        };
        self.run_tests(Which::Of(folder, Some(test)), window, cx);
    }

    fn run_covered_tests(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.with_tests(window, cx, |this, window, cx| {
            this.count_lines_of_tests(true);
            this.start_tests(Which::All, window, cx);
        });
    }

    pub(super) fn run_failed_tests(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_tests(Which::Failed, window, cx);
    }

    fn run_tests(&mut self, which: Which, window: &mut Window, cx: &mut Context<Self>) {
        self.with_tests(window, cx, move |this, window, cx| {
            this.count_lines_of_tests(false);
            this.start_tests(which, window, cx);
        });
    }

    /// Saves everything and looks for the tests as they are now.
    fn with_tests(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let saved = self.save_all(cx);
        cx.spawn_in(window, async move |this, cx| {
            if !saved.await {
                return;
            }
            let Ok(work) = this.update(cx, |this, cx| this.find_tests(cx)) else {
                return;
            };
            let found = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.show_tests(found, cx);
                then(this, window, cx);
            });
        })
        .detach();
    }

    fn start_tests(&mut self, which: Which, window: &mut Window, cx: &mut Context<Self>) {
        if self.runner.is_building() || self.testing.is_active() {
            return;
        }
        self.show_side(Side::Tests, cx);
        let files = self.tests.read(cx).files();
        let is_built = self.folder.as_deref();
        let is_built = is_built.and_then(|folder| self.system_of(folder, cx));
        let first = match &which {
            Which::Of(file, _) => Some(file.clone()),
            _ => files.first().map(|(file, _)| file.clone()),
        };
        // The project can list tests that nobody sees before it was read.
        let folder = self.folder.as_ref().filter(|_| is_built.is_some());
        let Some(first) = first.or(folder.map(|folder| folder.join(clover_cmake::FILE_NAME)))
        else {
            return tell(t("There are no tests here yet."), window, cx);
        };
        if !self.session.is_trusted(&first) {
            let folder = self.folder_to_trust(&first);
            let again = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                this.start_tests(which.clone(), window, cx);
            };
            return self.ask_trust(folder, Goal::Test, again, window, cx);
        }
        if self.waits_for_look(cx) {
            let again = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                this.start_tests(which.clone(), window, cx);
            };
            return self.ask_about_build(again, window, cx);
        }
        // Without the project, nobody knows which files belong to one program.
        if is_built.is_some() && self.builder.read(cx).state == Reading::Reading {
            self.testing.wanted = Some(which);
            return;
        }
        if self.tests.read(cx).files().is_empty() {
            return tell(t("There are no tests here yet."), window, cx);
        }
        let jobs = self.jobs_of(&which, cx);
        if jobs.is_empty() {
            return tell(t("No test failed the last time."), window, cx);
        }
        if self.recorded.of_tests {
            self.forget_coverage(cx);
            self.forget_profile(cx);
        }
        self.testing.problems.clear();
        self.testing.lacks = None;
        self.testing.prepared = false;
        self.testing.started = Some(Instant::now());
        self.tests.update(cx, |panel, cx| {
            panel.started_all(cx);
            for job in &jobs {
                for file in &job.files {
                    panel.wait_for(file, chosen_of(job, file, panel).as_deref(), cx);
                }
            }
        });
        self.testing.waiting = jobs.into();
        self.next_tests(window, cx);
    }

    /// Goes on once the project was read.
    pub(super) fn tests_after_reading(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.builder.read(cx).state != Reading::Reading
            && let Some(which) = self.testing.wanted.take()
        {
            self.start_tests(which, window, cx);
        }
    }

    /// What builds and starts the tests of a file.
    fn target_of_tests(&self, file: &Path, cx: &App) -> Target {
        let mut files = self.tests.read(cx).files().iter();
        let found = files.find(|(path, _)| path == file);
        if let Some((_, found)) = found.as_ref().filter(|(_, it)| it.framework.is_listed()) {
            return self.target_of_listed(&found.tests, cx);
        }
        // Inputs are in a folder beside their program.
        let source = found.and_then(|(path, found)| {
            let has_inputs = found.framework == Framework::Inputs;
            has_inputs.then(|| inputs::source_of(path)).flatten()
        });
        let file = source.as_deref().unwrap_or(file);
        match self.folder.as_ref().zip(self.target_of(file, cx)) {
            Some((folder, name)) => Target::of_tool(folder, &name),
            None => file.to_owned().into(),
        }
    }

    /// The one program that these listed tests start, or everything.
    fn target_of_listed(&self, tests: &[Test], cx: &App) -> Target {
        let configuration = self.builder.read(cx).configuration();
        let one = configuration.and_then(|it| only_program_of(it, tests));
        let folder = self.folder.clone().unwrap_or_default();
        Target::of_tool(&folder, one.as_deref().unwrap_or(ALL))
    }

    fn jobs_of(&self, which: &Which, cx: &App) -> Vec<Job> {
        let panel = self.tests.read(cx);
        let wanted: Vec<Wanted> = match which {
            Which::All => {
                let files = panel.files().iter();
                files.map(|(path, _)| (path.clone(), None)).collect()
            }
            Which::Failed => {
                let failed = panel.failed().into_iter();
                failed.map(|(path, tests)| (path, Some(tests))).collect()
            }
            Which::Of(file, test) => {
                vec![(file.clone(), test.clone().map(|test| vec![test]))]
            }
        };
        jobs(
            panel.files(),
            wanted,
            matches!(which, Which::All),
            |file, _| self.target_of_tests(file, cx),
            |tests| self.target_of_listed(tests, cx),
        )
    }

    /// Builds the next program. Called whenever a build or a program ended.
    pub(super) fn next_tests(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Another build goes first, and calls this at its end.
        if self.testing.current.is_some() || self.runner.is_building() {
            return;
        }
        if let Some(job) = self.testing.waiting.pop_front() {
            let target = job.target.clone();
            self.testing.current = Some(job);
            return self.run_target(target, Goal::Test, window, cx);
        }
        let Some(started) = self.testing.started.take() else {
            return;
        };
        let time = Some(took(started.elapsed()));
        self.tests.update(cx, |panel, cx| panel.ended_all(time, cx));
        if let Some((problems, target)) = self.testing.lacks.take()
            && !self.misses_tool(&target, Goal::Test, window, cx)
        {
            self.offer_library(&problems, target, Goal::Test, window, cx);
        }
    }

    /// A build that never started already said why.
    pub(super) fn give_up_unbuilt_tests(&mut self, cx: &mut Context<Self>) {
        let is_coming = self.runner.is_building()
            || self.runner.waiting_for_tool.is_some()
            || self.testing.is_running();
        if self.testing.current.is_some() && !is_coming {
            self.stop_tests(cx);
        }
    }

    pub(super) fn stop_tests(&mut self, cx: &mut Context<Self>) {
        self.testing.waiting.clear();
        self.testing.wanted = None;
        self.testing.current = None;
        self.testing.lacks = None;
        // Dropping it ends the program.
        self.testing.program = None;
        if self.testing.started.take().is_some() {
            self.tests.update(cx, |panel, cx| panel.ended_all(None, cx));
        }
    }

    /// All problems of this run, so that the next build doesn't hide them.
    pub(super) fn all_test_problems(&mut self, new: &[Diagnostic]) -> Vec<Diagnostic> {
        for problem in new {
            if !self.testing.problems.contains(problem) {
                self.testing.problems.push(problem.clone());
            }
        }
        self.testing.problems.clone()
    }

    /// The tests that were being built. After a question, such as the one about a
    /// library, the run before is over, and this is a new one.
    fn current_job(&mut self, target: &Target, cx: &mut Context<Self>) -> Option<Job> {
        if let Some(job) = &self.testing.current {
            return Some(job.clone());
        }
        let files = self.tests.read(cx).files().iter();
        let own = files.filter(|(path, _)| {
            let of_tests = self.target_of_tests(path, cx);
            of_tests == *target || *path == target.main
        });
        let own: Vec<_> = own.cloned().collect();
        let job = Job {
            target: target.clone(),
            framework: own.first()?.1.framework,
            files: own.into_iter().map(|(path, _)| path).collect(),
            chosen: None,
        };
        self.testing.current = Some(job.clone());
        self.testing.started = Some(Instant::now());
        self.tests.update(cx, |panel, cx| {
            panel.started_all(cx);
            for file in &job.files {
                panel.wait_for(file, None, cx);
            }
        });
        Some(job)
    }

    pub(super) fn tests_built(
        &mut self,
        program: PathBuf,
        mut plan: Plan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(job) = self.current_job(&plan.target, cx) else {
            return;
        };
        if job.framework.is_listed() {
            return self.start_listed(job, plan, window, cx);
        }
        let root = self.folder.clone().unwrap_or(plan.folder.clone());
        self.testing.recording = match plan.record(&program, &root) {
            Ok(recording) => recording,
            Err(problem) => return self.end_job(&job, vec![without_place(problem)], window, cx),
        };
        let search = plan.library_folders();
        let chosen: Option<Vec<&Test>> = job.chosen.as_ref().map(|all| all.iter().collect());
        let (program, mut arguments) = plan.compiler.launch(&program, &plan.environment);
        arguments.extend(plan.arguments.into_iter().map(Into::into));
        let of_framework = job.framework.arguments(chosen.as_deref());
        arguments.extend(of_framework.into_iter().map(Into::into));
        let launch = Launch {
            program,
            arguments,
            folder: plan.place.clone(),
            environment: plan.environment.into_iter().collect(),
            search,
        };
        if job.framework == Framework::Inputs {
            let tests = job.chosen.clone().unwrap_or_else(|| {
                let files = self.tests.read(cx).files().iter();
                let own = files.filter(|(path, _)| job.files.contains(path));
                own.flat_map(|(_, found)| found.tests.clone()).collect()
            });
            let cases = match cases(&job.files, &tests) {
                Ok(cases) => cases,
                Err(problem) => {
                    return self.end_job(&job, vec![without_place(problem)], window, cx);
                }
            };
            return self.follow_job(job, plan.place, window, cx, |tell| {
                Ok(Running::start_cases(launch, cases, tell))
            });
        }
        self.start_job(job, launch, window, cx);
    }

    /// CTest or Meson starts the programs, with what the project says about each.
    fn start_listed(
        &mut self,
        job: Job,
        mut plan: Plan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(listed) = plan.listed.take() else {
            let words = t("The project didn't say how to start these tests.").to_owned();
            return self.end_job(&job, vec![without_place(words)], window, cx);
        };
        let chosen: Vec<&Test> = job.chosen.iter().flatten().collect();
        let programs = chosen
            .iter()
            .filter_map(|test| find_listed(&listed.tests, test));
        let programs = programs.map(|test| test.program.clone());
        // A script or a tool of the computer counts nothing.
        let programs = programs.filter(|path| path.starts_with(&listed.place) && path.is_file());
        let programs: BTreeSet<PathBuf> = programs.collect();
        let root = self.folder.clone().unwrap_or(plan.folder.clone());
        self.testing.recording = match plan.record(Path::new(""), &root) {
            Ok(recording) => recording.map(|it| it.with_programs(programs.into_iter().collect())),
            Err(problem) => return self.end_job(&job, vec![without_place(problem)], window, cx),
        };
        let mut arguments = job.framework.arguments(Some(&chosen));
        if job.framework == Framework::CTest && !listed.configuration.is_empty() {
            arguments.extend(["-C".to_owned(), listed.configuration]);
        }
        let search = plan.library_folders();
        // Colors would hide the results from us.
        let plain = [
            ("CLICOLOR_FORCE", "0"),
            // Python would write in the old letters of Windows.
            ("PYTHONIOENCODING", "utf-8"),
        ];
        let plain = plain.map(|(name, value)| (name.to_owned(), value.to_owned()));
        let environment = plan.environment.into_iter().chain(plain).collect();
        let (program, mut first) = plan.compiler.launch_tool(&listed.starter, &environment);
        first.extend(arguments.into_iter().map(Into::into));
        let launch = Launch {
            program,
            arguments: first,
            folder: listed.place,
            environment: environment.into_iter().collect(),
            search,
        };
        self.start_job(job, launch, window, cx);
    }

    fn start_job(&mut self, job: Job, launch: Launch, window: &mut Window, cx: &mut Context<Self>) {
        let place = launch.folder.clone();
        let framework = job.framework;
        self.follow_job(job, place, window, cx, |tell| {
            Running::start(framework, launch, tell)
        });
    }

    fn follow_job(
        &mut self,
        job: Job,
        place: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
        start: impl FnOnce(Box<dyn Fn(Told) + Send>) -> std::io::Result<Running>,
    ) {
        let (sender, told) = async_channel::unbounded();
        let running = start(Box::new(move |it| {
            let _ = sender.try_send(it);
        }));
        let running = match running {
            Ok(running) => running,
            Err(error) => {
                let words = t!("The program with these tests can't start: {error}", error);
                return self.end_job(&job, vec![without_place(words)], window, cx);
            }
        };
        let task = cx.spawn_in(window, async move |this, cx| {
            while let Ok(first) = told.recv().await {
                // Many tests can end in the time of one picture.
                let mut news = vec![first];
                while let Ok(more) = told.try_recv() {
                    news.push(more);
                }
                let done = this.update_in(cx, |this, window, cx| {
                    this.hear_tests(news, &job, &place, window, cx);
                });
                if done.is_err() {
                    return;
                }
            }
        });
        self.testing.program = Some((running, task));
        cx.notify();
    }

    fn hear_tests(
        &mut self,
        news: Vec<Told>,
        job: &Job,
        place: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for told in news {
            match told {
                Told::Test(Event::Started(name)) => {
                    self.tests
                        .update(cx, |panel, cx| panel.started(&job.files, &name, cx));
                }
                Told::Test(Event::Ended(mut report)) => {
                    for failure in &mut report.failures {
                        failure.file = find_named(&self.files, &failure.file, place);
                    }
                    self.tests
                        .update(cx, |panel, cx| panel.ended(&job.files, report, cx));
                }
                Told::Ended(ending, output) => {
                    // Its task runs this, so it can only be forgotten afterwards.
                    if let Some((running, task)) = self.testing.program.take() {
                        drop(running);
                        task.detach();
                    }
                    let is_explained =
                        ending.is_success() || self.tests.read(cx).has_failed(&job.files);
                    let failures = match is_explained {
                        true => Vec::new(),
                        false => vec![explain(&ending, &output)],
                    };
                    let Some(recording) = self.testing.recording.take() else {
                        return self.end_job(job, failures, window, cx);
                    };
                    // The next program could write to the same place.
                    let read = self.read_counted(recording, cx);
                    let job = job.clone();
                    cx.spawn_in(window, async move |this, cx| {
                        let problem = read.await;
                        let _ = this.update_in(cx, |this, window, cx| {
                            this.end_counted_job(&job, failures, problem, window, cx);
                        });
                    })
                    .detach();
                }
            }
        }
    }

    fn end_counted_job(
        &mut self,
        job: &Job,
        failures: Vec<Failure>,
        problem: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.testing.current.is_none() {
            // Someone stopped the tests meanwhile.
            return;
        }
        if let Some(problem) = problem {
            failed(problem, window, cx);
        }
        self.end_job(job, failures, window, cx);
        if self.testing.current.is_none() {
            self.show_panel(Panel::Coverage, cx);
        }
    }

    fn end_job(
        &mut self,
        job: &Job,
        failures: Vec<Failure>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.testing.current = None;
        self.tests
            .update(cx, |panel, cx| panel.finished(&job.files, failures, cx));
        self.next_tests(window, cx);
        cx.notify();
    }

    /// Their program can't be built, but the others still can.
    pub(super) fn tests_not_built(
        &mut self,
        target: &Target,
        problems: Vec<Diagnostic>,
        words: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(job) = self.current_job(target, cx) else {
            return;
        };
        let errors = problems.iter().filter(|it| it.severity == Severity::Error);
        let mut failures = vec![without_place(words.to_owned())];
        // The rest is in the list of problems.
        failures.extend(errors.take(3).map(|problem| Failure {
            file: problem.file.to_string_lossy().into_owned(),
            line: problem.line,
            message: problem.message.clone(),
        }));
        if self.testing.lacks.is_none() {
            self.testing.lacks = Some((problems, target.clone()));
        }
        self.end_job(&job, failures, window, cx);
    }

    fn debug_test(
        &mut self,
        file: &Path,
        test: &Test,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.testing.is_active() {
            return;
        }
        if self.debugger.read(cx).state().is_some() {
            return failed(t("The debugger is busy. Stop it first."), window, cx);
        }
        let files = self.tests.read(cx).files().iter();
        let framework = files
            .clone()
            .find_map(|(path, found)| (path == file).then_some(found.framework));
        let is_listed = framework.is_some_and(Framework::is_listed);
        let filter = framework.and_then(|framework| framework.filter(&[test]));
        let (target, debugged) = if is_listed {
            let Some(program) = self
                .builder
                .read(cx)
                .configuration()
                .and_then(|it| program_of_listed(it, test))
            else {
                let words = t(
                    "This test starts no program of the project, so there is nothing for the debugger.",
                );
                return tell(words, window, cx);
            };
            let folder = self.folder.clone().unwrap_or_default();
            let target = Target::of_tool(&folder, &program);
            (target, Some(Debugged::Listed(test.clone())))
        } else {
            let target = self.target_of_tests(file, cx);
            let has_inputs = framework == Some(Framework::Inputs);
            let input = has_inputs.then(|| Debugged::Input(file.to_owned(), test.clone()));
            (target, input.or(filter.map(Debugged::Filter)))
        };
        // Without a breakpoint, the test would be over before anyone sees it.
        let (file, line) = match target.built_as.as_ref().filter(|_| is_listed) {
            None => {
                match inputs::source_of(file).filter(|_| framework == Some(Framework::Inputs)) {
                    Some(source) => {
                        let line = first_line(&source, line_of_main(&source));
                        (source, line)
                    }
                    None => (file.to_owned(), first_line(file, test.line)),
                }
            }
            Some(program) => {
                let main = self.main_of(program, cx).unwrap_or_default();
                let line = first_line(&main, line_of_main(&main));
                (main, line)
            }
        };
        let folder = self.folder.clone().unwrap_or_default();
        self.debugger.update(cx, |debugger, _| {
            debugger.forget_cursor();
            // Those of other projects don't stop it.
            let mut known = debugger.breakpoints.iter();
            if !known.any(|known| !known.off && known.file.starts_with(&folder)) {
                debugger.stop_first_at(&file, line);
            }
        });
        self.run_target(target, Goal::Debug, window, cx);
        self.testing.debugged = debugged;
    }

    /// Has the debugger start only the chosen test, once.
    pub(super) fn take_debugged_test(&mut self, plan: &mut Plan) {
        match self.testing.debugged.take() {
            None => {}
            Some(Debugged::Filter(filter)) => plan.arguments.push(filter),
            Some(Debugged::Input(folder, test)) => {
                let input = inputs::input_of(&folder, &test.name);
                plan.input = input.is_file().then_some(input);
                if let Ok(cases) = cases(&[folder], &[test]) {
                    let more = cases.into_iter().flat_map(|case| case.arguments);
                    plan.arguments
                        .extend(more.filter_map(|it| it.into_string().ok()));
                }
            }
            Some(Debugged::Listed(test)) => {
                let listed = plan.listed.as_ref();
                let listed = listed.and_then(|listed| find_listed(&listed.tests, &test));
                if let Some(listed) = listed.cloned() {
                    plan.arguments = listed.arguments;
                    plan.place = listed.folder;
                    plan.environment.extend(listed.environment);
                }
            }
        }
    }

    pub(super) fn forget_debugged_test(&mut self) {
        self.testing.debugged = None;
    }
}

/// Which tests of a file belong to a job, unless it is all of them.
fn chosen_of(job: &Job, file: &Path, panel: &TestsPanel) -> Option<Vec<Test>> {
    let chosen = job.chosen.as_ref()?;
    let (_, found) = panel.files().iter().find(|(path, _)| path == file)?;
    let own = found.tests.iter().filter(|test| chosen.contains(test));
    let own: Vec<_> = own.cloned().collect();
    (own.len() < found.tests.len()).then_some(own)
}

fn line_of_main(file: &Path) -> u32 {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let mut lines = text.lines();
    let at = lines.position(|line| line.contains("main(") || line.contains("main ("));
    at.map_or(1, |at| at as u32 + 1)
}

/// The line with the first statement of a test, which starts at `line`.
fn first_line(file: &Path, line: u32) -> u32 {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let from = (line as usize).saturating_sub(1);
    let mut lines = text.lines().enumerate().skip(from);
    let Some((_, opening)) = lines.find(|(_, text)| text.contains('{')) else {
        return line;
    };
    // The test can be written on one line.
    if !opening.trim_end().ends_with('{') {
        return line;
    }
    let is_code = |text: &str| !text.trim().is_empty() && !text.trim().starts_with("//");
    let first = lines.find(|(_, text)| is_code(text));
    first.map_or(line, |(at, _)| at as u32 + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn finds_where_a_test_really_starts() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a.cc");
        std::fs::write(
            &file,
            "TEST(A, B)\n{\n\n    // why\n    check();\n}\nTEST(A, C) { check(); }\n",
        )
        .unwrap();
        assert_eq!(first_line(&file, 1), 5);
        assert_eq!(first_line(&file, 7), 7);
    }
}
