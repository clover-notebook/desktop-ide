//! Builds a program around the function at the cursor and keeps it in step with the code.

use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use clover_build::libraries::{Including, Others, headers_of_project, libraries_of};
use clover_toolchain::build::{Outcome, Request, build};
use clover_toolchain::compiler::Compiler;
use clover_toolchain::diagnostics::Diagnostic;
use clover_toolchain::language::{self, Language};
use clover_toolchain::options::Options;
use clover_toolchain::preprocess::preprocess;
use clover_tryout::{Function, NAME_C, NAME_CPP, Place, Types, function, place_at};
use clover_words::t;
use clover_workspace::files;
use gpui_kit::*;

use super::run::Goal;
use super::{Document, Workbench};
use crate::ask::{failed, tell};
use crate::places;
use crate::preferences::settings;
use crate::try_panel::{Ready, TryEvent, TryPanel};

/// So long after the last letter, the function is built again.
const PAUSE: Duration = Duration::from_millis(350);

/// The function that the panel is about.
pub(super) struct Trying {
    window: AnyWindowHandle,
    path: PathBuf,
    place: Place,
    /// The text of the last build.
    text: String,
    stop: Arc<AtomicBool>,
    task: Option<Task<()>>,
}

impl Drop for Trying {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn is_cpp(path: &Path, text: &str) -> bool {
    let language = language::of_source(path);
    language.unwrap_or_else(|| language::of_header(path, text)) == Language::Cpp
}

/// The first thing that is wrong, with its line.
fn first_problem(problems: &[Diagnostic], details: &str) -> String {
    use clover_toolchain::diagnostics::Severity;
    let mut errors = problems.iter().filter(|it| it.severity == Severity::Error);
    match errors.next() {
        Some(problem) if problem.line > 0 && !problem.file.ends_with(NAME_C) => {
            t!(
                "Line {line}: {problem}",
                line = problem.line,
                problem = problem.message
            )
        }
        Some(problem) => problem.message.clone(),
        None => details.lines().next().unwrap_or_default().to_owned(),
    }
}

impl Workbench {
    pub(super) fn try_panel(window: &Window, cx: &mut Context<Self>) -> Entity<TryPanel> {
        let panel = cx.new(|_| TryPanel::new());
        cx.subscribe_in(&panel, window, |this, _, event, window, cx| match event {
            TryEvent::Close => {
                this.trying = None;
                this.focus_editor(window, cx);
                cx.notify();
            }
        })
        .detach();
        panel
    }

    pub(super) fn try_function(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.active_document() else {
            return;
        };
        let read = document.read(cx);
        let Some(editor) = read.editor() else {
            return tell(
                t("Functions in a notebook can’t be tried yet. Run its cell instead."),
                window,
                cx,
            );
        };
        let (path, is_untitled) = (read.path.clone(), read.untitled);
        let (text, cursor) = {
            let editor = editor.read(cx);
            (editor.text().to_string(), editor.cursor())
        };
        let place = match place_at(&text, is_cpp(&path, &text), cursor) {
            Ok(place) => place,
            Err(why) => return tell(why, window, cx),
        };
        if !is_untitled && !self.session.is_trusted(&path) {
            let folder = self.project_folder(&path);
            let again = |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                this.try_function(window, cx);
            };
            return self.ask_trust(folder, Goal::Run, again, window, cx);
        }
        let is_same = self
            .trying
            .as_ref()
            .is_some_and(|it| (&it.path, &it.place) == (&path, &place));
        self.trying = Some(Trying {
            window: window.window_handle(),
            path,
            place: place.clone(),
            text: String::new(),
            stop: Arc::default(),
            task: None,
        });
        self.try_panel.update(cx, |panel, cx| {
            // The values of the same one stay.
            if !is_same {
                panel.close();
            }
            panel.open(&place.full_name, cx);
        });
        self.build_trial(text, window, cx);
    }

    pub(super) fn is_trying(&self, cx: &App) -> bool {
        let document = self.active_document();
        let path = document.as_ref().map(|it| &it.read(cx).path);
        self.trying
            .as_ref()
            .is_some_and(|it| Some(&it.path) == path)
    }

    /// Someone changed the code. After a pause, the panel shows what the function does now.
    pub(super) fn follow_trial(&mut self, document: &Entity<Document>, cx: &mut Context<Self>) {
        let path = document.read(cx).path.clone();
        let Some(trying) = self.trying.as_mut().filter(|it| it.path == path) else {
            return;
        };
        let document = document.downgrade();
        trying.stop.store(true, Ordering::Relaxed);
        let window = trying.window;
        trying.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let _ = cx.update_window(window, |_, window, cx| {
                let Some((this, document)) = this.upgrade().zip(document.upgrade()) else {
                    return;
                };
                let Some(editor) = document.read(cx).editor().cloned() else {
                    return;
                };
                let text = editor.read(cx).text().to_string();
                this.update(cx, |this, cx| this.try_again(text, window, cx));
            });
        }));
    }

    fn try_again(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.trying.as_ref().is_none_or(|it| it.text == text) {
            return;
        }
        self.build_trial(text, window, cx);
    }

    fn build_trial(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(compiler) = self.compiler(cx).cloned() else {
            self.trying = None;
            return self.explain_missing_compiler(Goal::Run, window, cx);
        };
        let Some(trying) = &self.trying else { return };
        let (path, place) = (trying.path.clone(), trying.place.clone());
        let handle = trying.window;
        let folder = self.project_folder(&path);
        let project = match clover_project::load(&folder) {
            Ok(project) => project,
            Err(problem) => return failed(problem, window, cx),
        };
        let mut options = project.options(&folder, &settings(cx).build.options);
        self.add_known_options(&path, &mut options, cx);
        if let Some(beside) = path.parent() {
            // The text is built at another place, but finds the headers beside the file.
            let beside = beside.to_string_lossy().into_owned();
            options.include_folders.insert(0, beside);
        }
        options.checks = false;
        options.extra.push("-w".to_owned());
        let known = self.folder.as_ref() == Some(&folder);
        let files = known.then(|| self.files.clone());
        let stop = Arc::new(AtomicBool::new(false));
        let libraries = match libraries_of(&project) {
            Ok(ids) => self.libraries.update(cx, |libraries, cx| {
                let program = Including {
                    main: text.clone(),
                    folders: headers_of_project(&options, &folder),
                    others: match &files {
                        Some(files) => Others::Known(files.clone()),
                        None => Others::In(folder.clone()),
                    },
                };
                libraries.prepare(ids, Some(program), &compiler, stop.clone(), cx)
            }),
            Err(problem) => return failed(problem, window, cx),
        };
        let trial = Trial {
            is_cpp: is_cpp(&path, &text),
            output: place_of(&path, &compiler),
            compiler,
            path,
            text: text.clone(),
            place,
            folder,
            files,
            stop: stop.clone(),
        };
        self.try_panel
            .update(cx, |panel, cx| panel.start_building(cx));
        let work = cx.background_executor().spawn(async move {
            match libraries.await {
                Ok(ready) => {
                    options.ready.splice(0..0, ready);
                    let (function, types) = trial.read(&options)?;
                    Ok((trial, options, function, types))
                }
                Err(Outcome::Failed { problems, details }) => {
                    Err(Some(first_problem(&problems, &details)))
                }
                Err(_) => Err(None),
            }
        });
        let panel = self.try_panel.clone();
        let task = cx.spawn(async move |_, cx| {
            let built = match work.await {
                Ok((trial, options, function, types)) => {
                    // The fields are there while the program for them is built.
                    let shown = function.clone();
                    let _ = cx.update_window(handle, |_, window, cx| {
                        panel.update(cx, |panel, cx| panel.show(shown, window, cx));
                    });
                    let work = async move { trial.build(&options, &function, &types) };
                    cx.background_executor().spawn(work).await
                }
                Err(problem) => Err(problem),
            };
            panel.update(cx, |panel, cx| match built {
                Ok(ready) => panel.use_program(ready, cx),
                Err(Some(problem)) => panel.fail(problem, cx),
                // The next build is on its way.
                Err(None) => {}
            });
        });
        if let Some(trying) = &mut self.trying {
            trying.text = text;
            trying.stop = stop;
            trying.task = Some(task);
        }
        cx.notify();
    }
}

/// Each file has its own place, for each compiler.
fn place_of(path: &Path, compiler: &Compiler) -> PathBuf {
    let mut hasher = DefaultHasher::new();
    (path, &compiler.c, &compiler.version, &compiler.target).hash(&mut hasher);
    let name = format!("{:016x}", hasher.finish());
    places::cache().join("tried").join(name)
}

struct Trial {
    path: PathBuf,
    text: String,
    is_cpp: bool,
    place: Place,
    compiler: Compiler,
    folder: PathBuf,
    /// All in the folder while nobody knows them.
    files: Option<Arc<Vec<PathBuf>>>,
    output: PathBuf,
    stop: Arc<AtomicBool>,
}

impl Trial {
    /// What the function takes. Nothing as a problem means that someone stopped it.
    fn read(&self, options: &Options) -> Result<(Function, Types), Option<String>> {
        let (language, name) = match self.is_cpp {
            true => (Language::Cpp, "look.cpp"),
            false => (Language::C, "look.c"),
        };
        let look = self.output.join(name);
        let written = fs::create_dir_all(&self.output).and_then(|()| fs::write(&look, &self.text));
        written.map_err(|error| Some(error.to_string()))?;
        let (compiler, folder) = (&self.compiler, &self.folder);
        let all = preprocess(compiler, options, language, &look, folder, &self.stop);
        if self.stop.load(Ordering::Relaxed) {
            return Err(None);
        }
        // The build says what is wrong with an `#include`, and the file may be enough here.
        let all = all.ok().flatten();
        let types = Types::read(all.as_deref().unwrap_or(&self.text), self.is_cpp);
        let gone = || Err(t("This function has another name now, or it is gone.").to_owned());
        let function = function(&self.text, &self.place, &types).unwrap_or_else(gone);
        Ok((function.map_err(Some)?, types))
    }

    fn build(
        self,
        options: &Options,
        function: &Function,
        types: &Types,
    ) -> Result<Ready, Option<String>> {
        let text = clover_tryout::write(&self.path, &self.text, function, types);
        let main = self
            .output
            .join(if self.is_cpp { NAME_CPP } else { NAME_C });
        let written = fs::create_dir_all(&self.output).and_then(|()| fs::write(&main, text));
        written.map_err(|error| Some(error.to_string()))?;
        // The file itself is in the text already.
        let mut files = match &self.files {
            Some(files) => files.to_vec(),
            None => {
                let found = files::list(&self.folder);
                let found = found.map_err(|error| Some(error.to_string()))?;
                let files = found.into_iter().filter(|it| !it.is_folder);
                files.map(|it| it.path).collect::<Vec<_>>()
            }
        };
        files.retain(|path| *path != self.path);
        files.push(main.clone());
        let outcome = build(&Request {
            compiler: &self.compiler,
            options,
            main: &main,
            files: &files,
            folder: &self.folder,
            output: &self.output.join("built"),
            stop: &self.stop,
        });
        let built = match outcome {
            Ok(Outcome::Built { program, .. }) => program,
            Ok(Outcome::Failed { problems, details }) => {
                return Err(Some(first_problem(&problems, &details)));
            }
            Ok(Outcome::Stopped | Outcome::NoMain { .. }) => return Err(None),
            Err(error) => return Err(Some(error.to_string())),
        };
        let program = self
            .apart(&built)
            .map_err(|error| Some(error.to_string()))?;
        let environment: BTreeMap<_, _> = options
            .environment(&self.compiler)
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect();
        let compiler = self.compiler;
        Ok(Ready {
            start: Arc::new(move || {
                let (program, arguments) = compiler.launch(&program, &environment);
                let mut command = Command::new(program);
                command.args(arguments).envs(&environment);
                command
            }),
            folder: self.output.join("place"),
        })
    }

    /// The program before may still run, and then Windows lets nobody replace its file. So
    /// each build gets a name of its own, and the older ones go once they can.
    fn apart(&self, built: &Path) -> std::io::Result<PathBuf> {
        let folder = self.output.join("programs");
        fs::create_dir_all(&folder)?;
        for old in fs::read_dir(&folder)?.flatten() {
            let _ = fs::remove_file(old.path());
        }
        let mut hasher = DefaultHasher::new();
        (&self.text, std::time::SystemTime::now()).hash(&mut hasher);
        let end = built.extension().unwrap_or_default().to_string_lossy();
        let name = format!("try-{:016x}.{end}", hasher.finish());
        let program = folder.join(name.trim_end_matches('.'));
        fs::copy(built, &program)?;
        Ok(program)
    }
}
