//! Builds a program, by ourselves or with the build tool of the project.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use clover_build::libraries::{
    Including, Others, collect, explain, headers_of_project, libraries_of,
};
use clover_build::system::{self, ALL, Extra, KINDS, Setup, System, Wanted};
use clover_build::{chosen, compilers, output_folder, places, turns};
use clover_cmake::model::{Configuration, Kind, Model, Target};
use clover_cmake::project::{Choice, Outcome as Made};
use clover_libraries::own::OwnShelf;
use clover_libraries::{Shelf, Watch};
use clover_project::tasks::{Around, Start, When};
use clover_project::{Program, Project};
use clover_settings::Settings;
use clover_toolchain::build::{Outcome, Request, build};
use clover_toolchain::compiler::{self, Compiler};
use clover_toolchain::diagnostics::{Diagnostic, Severity};
use clover_toolchain::options::{Optimization, Options};
use clover_words::t;

use crate::arguments::Choices;
use crate::find::{self, Own, Place};
use crate::{short, start};

pub struct Job {
    pub place: Place,
    pub project: Project,
    pub choices: Choices,
    pub settings: Settings,
    pub must_run: bool,
    /// The folder of the terminal.
    pub here: PathBuf,
    /// The tasks before a build ran. Tests can need many builds.
    pub is_prepared: Cell<bool>,
}

/// A program that is ready to start.
pub struct Built {
    pub program: PathBuf,
    /// The file with its function main, if that is known.
    pub main: Option<PathBuf>,
    pub compiler: Compiler,
    pub arguments: Vec<std::ffi::OsString>,
    pub folder: PathBuf,
    pub environment: BTreeMap<String, String>,
    pub input: Option<PathBuf>,
    /// Folders for `PATH` on Windows.
    pub search: Vec<PathBuf>,
    /// What starts the tests that the project lists.
    pub starter: Option<Starter>,
}

/// CTest or Meson.
pub struct Starter {
    pub program: PathBuf,
    pub place: PathBuf,
    pub configuration: String,
}

/// The one of the command, or that of the settings.
pub fn compiler(choices: &Choices, settings: &Settings) -> Result<Compiler, String> {
    if let Some(place) = &choices.compiler {
        return compiler::at(place);
    }
    let all = compilers(&settings.build.own_compilers);
    let compiler = chosen(&all, Path::new(&settings.build.compiler));
    let missing = || t("There is no compiler on this computer.").to_owned();
    compiler.cloned().ok_or_else(missing)
}

impl Job {
    /// Nothing if the code has mistakes. They are on the screen then.
    pub fn build(&self, system: Option<System>) -> Result<Option<Built>, String> {
        let compiler = self.compiler()?;
        if let Some(system) = system {
            let wanted = self.wanted(system, &compiler);
            let model = self.read(&wanted)?;
            let configuration = configuration(&model, &wanted)?;
            let named = find::of_tool(
                &self.place,
                &self.project,
                configuration,
                system,
                self.must_run,
            )?;
            if let Some(name) = named {
                return self.build_with_tool(&wanted, &name);
            }
        }
        let files = find::files_of(&self.place.folder);
        let own = find::own(&self.place, &self.project, &files)?;
        self.build_own(compiler, &own, None)
    }

    pub fn names_of_tool(&self, system: System) -> Result<Vec<String>, String> {
        let wanted = self.wanted(system, &self.compiler()?);
        let model = self.read(&wanted)?;
        let programs = configuration(&model, &wanted)?.programs();
        Ok(programs.map(|program| program.name.clone()).collect())
    }

    pub fn compiler(&self) -> Result<Compiler, String> {
        compiler(&self.choices, &self.settings)
    }

    /// `known` is what a project of another IDE says about this program.
    pub fn build_own(
        &self,
        compiler: Compiler,
        own: &Own,
        known: Option<(&Model, &Target)>,
    ) -> Result<Option<Built>, String> {
        let folder = &self.place.folder;
        self.run_tasks(When::BeforeBuild, &own.main, None)?;
        // One of them may have made a source file.
        let files = find::files_of(folder);
        let mut options = self.options();
        if let Some((model, target)) = known {
            clover_make::add_options(model, target, &mut options);
        }
        let text = fs::read_to_string(&own.main).unwrap_or_default();
        let listed = Arc::new(files.clone());
        if let Err(outcome) = self.add_libraries(&mut options, text, listed, &compiler)? {
            self.answer(outcome, &own.main)?;
            return Ok(None);
        }
        let output = output_folder(&own.main, &options, compiler.boxed);
        let stop = AtomicBool::new(false);
        let outcome = turns().take(&output, || {
            build(&Request {
                compiler: &compiler,
                options: &options,
                main: &own.main,
                files: &files,
                folder,
                output: &output,
                stop: &stop,
            })
        });
        let outcome = outcome.map_err(|error| t!("The compiler can't start: {error}", error))?;
        let Some(program) = self.answer(outcome, &own.main)? else {
            return Ok(None);
        };
        self.run_tasks(When::AfterBuild, &own.main, Some(&program))?;
        let described = own
            .program
            .as_ref()
            .and_then(|name| self.project.program(name));
        let mut built = self.ready(program, compiler, described, &options)?;
        built.main = Some(own.main.clone());
        Ok(Some(built))
    }

    pub fn options(&self) -> Options {
        let mut options = self
            .project
            .options(&self.place.folder, &self.settings.build.options);
        options.checks |= self.choices.checks;
        if self.choices.fast {
            options.optimization = Optimization::Fast;
        }
        options
    }

    /// Downloads and builds what the program needs. The inner error is what to say instead
    /// of a build.
    pub fn add_libraries(
        &self,
        options: &mut Options,
        main: String,
        files: Arc<Vec<PathBuf>>,
        compiler: &Compiler,
    ) -> Result<Result<(), Outcome>, String> {
        let program = Including {
            main,
            folders: headers_of_project(options, &self.place.folder),
            others: Others::Known(files),
        };
        let watch = Watch::default();
        let shelf = Shelf::new(places::downloads().join(places::LIBRARIES));
        let own_shelf = OwnShelf::new(&places::data(), &places::cache());
        let ids = libraries_of(&self.project)?;
        let ready = while_telling(&watch, || {
            collect(&ids, Some(program), (&shelf, &own_shelf), compiler, &watch)
        });
        Ok(match ready {
            Ok((ready, _)) => {
                options.ready.splice(0..0, ready);
                Ok(())
            }
            Err(problem) => Err(explain(&problem, watch.library())),
        })
    }

    /// Says what the compiler said. The answer is the program, if there is one.
    fn answer(&self, outcome: Outcome, main: &Path) -> Result<Option<PathBuf>, String> {
        match outcome {
            Outcome::Built {
                program, warnings, ..
            } => {
                show(&warnings, "");
                Ok(Some(program))
            }
            Outcome::Failed { problems, details } => {
                show(&problems, &details);
                Ok(None)
            }
            Outcome::NoMain { programs } => {
                let mut words = t!("{file} has no function main.", file = short(main));
                if !programs.is_empty() {
                    words = format!("{words} {}", t("These programs use it:"));
                    for program in programs {
                        words = format!("{words}\n  {}", short(&program));
                    }
                }
                Err(words)
            }
            Outcome::Stopped => Ok(None),
        }
    }

    /// Everything about how the program starts.
    fn ready(
        &self,
        program: PathBuf,
        compiler: Compiler,
        described: Option<&Program>,
        options: &Options,
    ) -> Result<Built, String> {
        let mut built = Built {
            search: compiler.library_folders(),
            program,
            main: None,
            arguments: Vec::new(),
            // Programs that nobody described start where the person is, as every other
            // program in a terminal does.
            folder: self.here.clone(),
            environment: BTreeMap::new(),
            input: None,
            starter: None,
            compiler,
        };
        // Nothing of it matters for a build.
        if let Some(described) = described.filter(|_| self.must_run) {
            let launch = described.launch(&self.place.folder)?;
            built.arguments = launch.arguments.into_iter().map(Into::into).collect();
            built.folder = launch.folder;
            built.environment = launch.environment;
            built.input = launch.input;
        }
        if !self.choices.arguments.is_empty() {
            built.arguments.clone_from(&self.choices.arguments);
        }
        for (name, value) in options.environment(&built.compiler) {
            let value = value.to_owned();
            built.environment.entry(name.to_owned()).or_insert(value);
        }
        Ok(built)
    }

    pub fn wanted(&self, system: System, compiler: &Compiler) -> Wanted {
        let kind = if self.choices.fast {
            "Release"
        } else {
            KINDS[0].0
        };
        Wanted {
            system,
            folder: self.place.folder.clone(),
            compiler: compiler.clone(),
            choice: Choice::Kind(kind.to_owned()),
        }
    }

    /// What the project is made of.
    pub fn read(&self, wanted: &Wanted) -> Result<Model, String> {
        let name = wanted.system.name();
        let stop = AtomicBool::new(false);
        let answer = system::ask(wanted, &turns(), &stop);
        let answer =
            answer.map_err(|error| t!("{name} can't read the project: {error}", name, error))?;
        match answer.outcome {
            Some(Made::Done { result, warnings }) => {
                show(&warnings, "");
                Ok(result)
            }
            Some(Made::Failed { problems, details }) => {
                show(&problems, &details);
                Err(t!("{name} can't read the project.", name))
            }
            None if answer.tools.is_some() => Err(t!(
                "This project needs a newer {name}. Open it in Clover Notebook once, which can download it.",
                name
            )),
            Some(Made::Stopped) | None => Err(t!(
                "{name} isn't on this computer. Open the project in Clover Notebook once, which can download it.",
                name
            )),
        }
    }

    /// Builds what a project of another IDE describes. It says nothing about how to start
    /// that IDE, and nobody needs it for this.
    fn build_described(&self, wanted: &Wanted, name: &str) -> Result<Option<Built>, String> {
        let model = self.read(wanted)?;
        let configuration = configuration(&model, wanted)?;
        let targets: Vec<&Target> = match name {
            ALL => configuration.programs().collect(),
            name => configuration.target(name).into_iter().collect(),
        };
        let mut last = Err(t("This project has no program to run.").to_owned());
        for target in targets {
            if target.kind != Kind::Program {
                return Err(t!(
                    "{name} is a library. It is built as a part of each program that uses it, so build or run one of these.",
                    name = target.name
                ));
            }
            let mut described = self.project.programs.iter().flatten();
            let described = described.find(|program| program.target == target.name);
            let own = Own {
                main: system::main_of(target)
                    .ok_or_else(|| t("This project has no program to run.").to_owned())?,
                program: described.map(|program| program.name.clone()),
            };
            last = self.build_own(wanted.compiler.clone(), &own, Some((&model, target)));
            if !matches!(last, Ok(Some(_))) {
                break;
            }
        }
        last
    }

    pub fn build_with_tool(&self, wanted: &Wanted, name: &str) -> Result<Option<Built>, String> {
        if wanted.system.is_only_read() {
            return self.build_described(wanted, name);
        }
        let extra = match self.choices.checks {
            true => Extra::Checks,
            false => Extra::Nothing,
        };
        if extra == Extra::Checks && wanted.system == System::Make {
            return Err(t(
                "A Makefile has its options written down, so the checks can't be added here. The window builds such a program itself.",
            )
            .to_owned());
        }
        if extra == Extra::Checks
            && let Some(why) = wanted.compiler.problem_with_measuring()
        {
            return Err(why.to_owned());
        }
        let tools = system::find_tools_for(wanted);
        let setup: Setup = wanted.setup(tools.as_ref(), extra).ok_or_else(|| {
            let in_linux = wanted.system.missing_in_linux(&wanted.compiler);
            in_linux.unwrap_or_else(|| {
                t!(
                    "{name} isn't on this computer.",
                    name = wanted.system.name()
                )
            })
        })?;
        let file = wanted.folder.join(clover_cmake::FILE_NAME);
        self.run_tasks(When::BeforeBuild, &file, None)?;
        let stop = AtomicBool::new(false);
        let made = turns().take(setup.place(), || setup.build(name, &stop, |_| {}));
        let made = made.map_err(|error| error.to_string())?;
        match made.outcome {
            Made::Done { warnings, .. } => show(&warnings, ""),
            Made::Failed { problems, details } => {
                show(&problems, &details);
                return Ok(None);
            }
            Made::Stopped => return Ok(None),
        }
        // Make doesn't read again for a build.
        let model = match made.model {
            Some(model) => model,
            None => self.read(wanted)?,
        };
        let configuration = configuration(&model, wanted)?;
        let target = configuration.target(name);
        let program = target.and_then(|target| target.file.clone());
        if name != ALL {
            self.run_tasks(When::AfterBuild, &file, program.as_deref())?;
        }
        let mut described = self.project.programs.iter().flatten();
        let described = described.find(|program| program.target == name);
        let options = Options {
            checks: self.choices.checks,
            ..Options::default()
        };
        let compiler = setup.compiler().clone();
        let mut built = self.ready(program.unwrap_or_default(), compiler, described, &options)?;
        built.main = target.and_then(system::main_of);
        built.search.extend(configuration.library_folders());
        built.starter = setup.test_starter().map(|program| Starter {
            program,
            place: setup.place().to_owned(),
            configuration: configuration.name.clone(),
        });
        Ok(Some(built))
    }

    /// What the project wants to happen around each build.
    fn run_tasks(&self, when: When, file: &Path, program: Option<&Path>) -> Result<(), String> {
        if when == When::BeforeBuild && self.is_prepared.replace(true) {
            return Ok(());
        }
        let around = Around {
            project: self.place.folder.clone(),
            file: Some(file.to_owned()),
            line: 1,
            program: program.map(Path::to_owned),
        };
        for task in self.project.tasks_for(when) {
            let step = task.step(&around)?;
            eprintln!("{}", t!("Running {name}…", name = step.name));
            let Start::Line(line) = step.start else {
                continue;
            };
            if !start::line(&line, step.folder)? {
                return Err(t!("“{name}” failed.", name = step.name));
            }
        }
        Ok(())
    }
}

pub fn configuration<'a>(model: &'a Model, wanted: &Wanted) -> Result<&'a Configuration, String> {
    let found = model.configuration(system::kind_of(&wanted.choice));
    found.ok_or_else(|| {
        let name = wanted.system.name();
        t!("{name} can't read the project.", name)
    })
}

/// Names each library that is downloaded or built, which can take minutes.
fn while_telling<T: Send>(watch: &Watch, work: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|scope| {
        let work = scope.spawn(work);
        let mut told = None;
        while !work.is_finished() {
            let now = watch.library().map(|it| (it.name, watch.is_building()));
            if now != told {
                if let Some((name, is_building)) = &now {
                    let act = match is_building {
                        true => t("Building"),
                        false => t("Downloading"),
                    };
                    eprintln!("{act} {name}");
                }
                told = now;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        work.join().expect("no thread fails")
    })
}

/// In the form that other tools read: the file, the line, the column, the kind, the words.
pub fn show(problems: &[Diagnostic], details: &str) {
    for problem in problems {
        eprintln!("{}", line_of(problem));
        for note in &problem.notes {
            eprintln!("{}", line_of(note));
        }
    }
    if !details.is_empty() && !problems.iter().any(|it| !it.file.as_os_str().is_empty()) {
        eprintln!("{}", details.trim_end());
    }
}

fn line_of(problem: &Diagnostic) -> String {
    let kind = match problem.severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Note => "note",
    };
    let option = problem.option.as_ref();
    let option = option.map_or(String::new(), |option| format!(" [{option}]"));
    let words = format!("{kind}: {}{option}", problem.message);
    if problem.file.as_os_str().is_empty() {
        return words;
    }
    let place = format!("{}:{}", short(&problem.file), problem.line);
    match problem.column {
        0 => format!("{place}: {words}"),
        column => format!("{place}:{column}: {words}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_mistakes_as_compilers_do() {
        let mut problem = Diagnostic::about_program("nothing defines f".into());
        assert_eq!(line_of(&problem), "error: nothing defines f");
        (problem.file, problem.line, problem.column) = ("/x y/a.c".into(), 3, 7);
        problem.severity = Severity::Warning;
        problem.option = Some("-Wunused".into());
        assert_eq!(
            line_of(&problem),
            "/x y/a.c:3:7: warning: nothing defines f [-Wunused]"
        );
    }
}
