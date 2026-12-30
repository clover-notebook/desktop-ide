//! Finds tests, builds their programs one after the other and says how each test went.
//! This is what someone asked for, so it goes to the usual output.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use clover_build::system::{ALL, System};
use clover_build::testing::{
    MOST_BYTES, Wanted, cases, explain, find_named, found_in, is_own_source, jobs, only_program_of,
    with_listed, without_place,
};
use clover_cmake::model::{Configuration, Kind};
use clover_run::ending::took;
use clover_tests::find::{Found, in_file};
use clover_tests::inputs;
use clover_tests::read::Event;
use clover_tests::run::{Launch, Running, Told};
use clover_tests::{Failure, Framework, Report, State, Test};
use clover_words::{plural, t};

use crate::build::{Built, Job};
use crate::find::{self, Named, Own};
use crate::short;

type Tests = clover_build::testing::Job<Target>;

/// What to build for some tests.
#[derive(Clone, PartialEq)]
enum Target {
    Own(PathBuf),
    /// Known to CMake, Make or Meson.
    OfTool(String),
}

/// How many passed, failed and were skipped.
#[derive(Default)]
struct Count([usize; 3]);

pub fn run(job: &Job, system: Option<System>) -> Result<ExitCode, String> {
    let started = Instant::now();
    let compiler = job.compiler()?;
    let root = &job.place.folder;
    let model = match system {
        Some(system) => {
            let wanted = job.wanted(system, &compiler);
            Some((job.read(&wanted)?, wanted))
        }
        None => None,
    };
    let known = match &model {
        Some((model, wanted)) => Some(crate::build::configuration(model, wanted)?),
        None => None,
    };
    let files = find::files_of(root);
    let mut found = look_through(&files, root);
    if let Some((configuration, system)) = known.zip(system) {
        found = with_listed(found, system, configuration, root);
    }
    let wanted = choose(&found, job.place.named.as_ref(), &job.here)?;
    let jobs = jobs(
        &found,
        wanted,
        job.place.named.is_none(),
        |file, it| target_of(file, it, known),
        |tests| {
            let one = known.and_then(|known| only_program_of(known, tests));
            Target::OfTool(one.unwrap_or_else(|| ALL.to_owned()))
        },
    );
    let mut count = Count::default();
    for tests in jobs {
        let built = match (&tests.target, &model) {
            (Target::OfTool(name), Some((_, wanted))) => job.build_with_tool(wanted, name),
            (Target::OfTool(_), None) => unreachable!("only a build tool has targets"),
            (Target::Own(main), _) => job.build_own(
                compiler.clone(),
                &Own {
                    program: job.project.program_of(root, main).map(|it| it.name.clone()),
                    main: main.clone(),
                },
                None,
            ),
        };
        let problem = match built {
            Ok(Some(built)) => start(&tests, built, &files, &mut count).err(),
            // The compiler said it already.
            Ok(None) => Some(String::new()),
            Err(problem) => Some(problem),
        };
        if let Some(problem) = problem {
            count.0[1] += 1;
            for file in &tests.files {
                println!("✗ {}", short(file));
            }
            tell(&[without_place(problem)]);
        }
    }
    let [passed, failed, skipped] = count.0;
    println!("\n{} ({})", count.in_words(), took(started.elapsed()));
    // Nothing that ran is no proof of anything.
    match failed > 0 || passed + skipped == 0 {
        true => Ok(ExitCode::FAILURE),
        false => Ok(ExitCode::SUCCESS),
    }
}

fn look_through(files: &[PathBuf], root: &Path) -> Vec<(PathBuf, Found)> {
    let own = files.iter().filter(|path| is_own_source(path, root));
    let read = own.filter_map(|path| {
        let is_written = fs::metadata(path).is_ok_and(|about| about.len() <= MOST_BYTES);
        let bytes = is_written.then(|| fs::read(path).ok()).flatten()?;
        let read = in_file(path, &String::from_utf8_lossy(&bytes))?;
        Some((path.clone(), read))
    });
    let mut read: Vec<_> = read.collect();
    read.sort_by(|(a, _), (b, _)| a.cmp(b));
    found_in(read, files.iter().filter(|path| is_own_source(path, root)))
}

/// The files to run, with only some of their tests if a word chose them.
fn choose(
    found: &[(PathBuf, Found)],
    named: Option<&Named>,
    here: &Path,
) -> Result<Vec<Wanted>, String> {
    let whole = |(path, _): &(PathBuf, Found)| (path.clone(), None);
    let (chosen, missing): (Vec<_>, _) = match named {
        None => (
            found.iter().map(whole).collect(),
            t("There are no tests here yet.").to_owned(),
        ),
        Some(Named::File(file)) => (
            {
                let inputs = inputs::folder_of(file);
                let own = found.iter().filter(|it| it.0 == *file || it.0 == inputs);
                own.map(whole).collect()
            },
            t("Clover Notebook finds no test in this file.").to_owned(),
        ),
        Some(Named::Program(word)) => {
            // A folder of the project counts as a word until now.
            let folder = find::plain(&here.join(word));
            let inside = found.iter().filter(|(path, _)| path.starts_with(&folder));
            let with_word = || {
                let some = found.iter().map(|(path, it)| {
                    let tests = it.tests.iter();
                    // Their one test has no name of its own.
                    let is_named =
                        it.framework == Framework::Plain && short(path).contains(word.as_str());
                    let named =
                        tests.filter(|test| is_named || test.full_name().contains(word.as_str()));
                    (path.clone(), Some(named.cloned().collect::<Vec<_>>()))
                });
                some.filter(|(_, tests)| tests.as_ref().is_some_and(|it| !it.is_empty()))
                    .collect()
            };
            let chosen = match folder.is_dir() {
                true => inside.map(whole).collect(),
                false => with_word(),
            };
            (
                chosen,
                t!("There is no test with “{word}” in its name.", word),
            )
        }
    };
    match chosen.is_empty() {
        true => Err(missing),
        false => Ok(chosen),
    }
}

fn target_of(file: &Path, found: &Found, known: Option<&Configuration>) -> Target {
    if found.framework.is_listed() {
        let one = known.and_then(|known| only_program_of(known, &found.tests));
        return Target::OfTool(one.unwrap_or_else(|| ALL.to_owned()));
    }
    // Inputs are in a folder beside their program.
    let source = inputs::source_of(file).filter(|_| found.framework == Framework::Inputs);
    let file = source.as_deref().unwrap_or(file);
    let target = known.and_then(|known| known.target_of(file));
    match target.filter(|target| target.kind == Kind::Program) {
        Some(target) => Target::OfTool(target.name.clone()),
        None => Target::Own(file.to_owned()),
    }
}

/// Runs one program to its end.
fn start(tests: &Tests, built: Built, files: &[PathBuf], count: &mut Count) -> Result<(), String> {
    let launch = launch(tests, built)?;
    let cases = match tests.framework {
        Framework::Inputs => Some(cases(&tests.files, &tests_of(tests))?),
        _ => None,
    };
    let place = launch.folder.clone();
    let (sender, told) = mpsc::channel();
    let hear = move |it| {
        let _ = sender.send(it);
    };
    let running = match cases {
        Some(cases) => Ok(Running::start_cases(launch, cases, hear)),
        None => Running::start(tests.framework, launch, hear),
    };
    // It stops the program once nobody has it.
    let _running =
        running.map_err(|error| t!("The program with these tests can't start: {error}", error))?;
    let mut has_failed = false;
    for told in told {
        match told {
            Told::Test(Event::Started(_)) => {}
            Told::Test(Event::Ended(mut report)) => {
                for failure in &mut report.failures {
                    failure.file = find_named(files, &failure.file, &place);
                }
                has_failed |= report.state == State::Failed;
                count.add(report.state);
                show(&report, tests);
            }
            Told::Ended(ending, output) => {
                if !ending.is_success() && !has_failed {
                    count.0[1] += 1;
                    println!("✗ {}", names_of(tests));
                    tell(&[explain(&ending, &output)]);
                }
                break;
            }
        }
    }
    Ok(())
}

/// The chosen inputs, or all.
fn tests_of(tests: &Tests) -> Vec<Test> {
    match &tests.chosen {
        Some(chosen) => chosen.clone(),
        None => {
            let sources = tests.files.iter().filter_map(|it| inputs::source_of(it));
            let found = inputs::find(&sources.collect::<Vec<_>>());
            found.into_iter().flat_map(|(_, it)| it.tests).collect()
        }
    }
}

fn launch(tests: &Tests, built: Built) -> Result<Launch, String> {
    let chosen: Option<Vec<&Test>> = tests.chosen.as_ref().map(|all| all.iter().collect());
    let mut of_framework = tests.framework.arguments(chosen.as_deref());
    if tests.framework.is_listed() {
        let missing = || t("The project didn't say how to start these tests.").to_owned();
        let starter = built.starter.ok_or_else(missing)?;
        if tests.framework == Framework::CTest && !starter.configuration.is_empty() {
            of_framework.extend(["-C".to_owned(), starter.configuration]);
        }
        // Colors would hide the results, and Python writes in the old letters of Windows.
        let plain = [("CLICOLOR_FORCE", "0"), ("PYTHONIOENCODING", "utf-8")];
        let plain = plain.map(|(name, value)| (name.to_owned(), value.to_owned()));
        let environment = built.environment.into_iter().chain(plain).collect();
        let (program, mut arguments) = built.compiler.launch_tool(&starter.program, &environment);
        arguments.extend(of_framework.into_iter().map(Into::into));
        return Ok(Launch {
            program,
            arguments,
            folder: starter.place,
            environment: environment.into_iter().collect(),
            search: built.search,
        });
    }
    let (program, mut arguments) = built.compiler.launch(&built.program, &built.environment);
    arguments.extend(built.arguments);
    arguments.extend(of_framework.into_iter().map(Into::into));
    Ok(Launch {
        program,
        arguments,
        folder: built.folder,
        environment: built.environment.into_iter().collect(),
        search: built.search,
    })
}

fn show(report: &Report, tests: &Tests) {
    let sign = match report.state {
        State::Passed => "✓",
        State::Failed => "✗",
        State::Skipped => "–",
    };
    let name = match tests.framework {
        // It has one test, whose name says nothing.
        Framework::Plain => names_of(tests),
        Framework::Inputs => format!("{}, {}", names_of(tests), report.name),
        _ => report.name.clone(),
    };
    let time = report
        .time
        .filter(|time| *time >= Duration::from_millis(100));
    let time = time.map_or(String::new(), |time| format!(" ({})", took(time)));
    println!("{sign} {name}{time}");
    if report.state != State::Failed {
        return;
    }
    tell(&report.failures);
    for line in report.output.trim_end().lines() {
        println!("    {line}");
    }
}

fn names_of(tests: &Tests) -> String {
    let names: Vec<_> = tests.files.iter().map(|file| short(file)).collect();
    names.join(", ")
}

/// In the form of a compiler, so that editors can jump there.
fn tell(failures: &[Failure]) {
    for failure in failures {
        if failure.file.is_empty() {
            for line in failure.message.lines() {
                println!("    {line}");
            }
            continue;
        }
        let place = short(Path::new(&failure.file));
        println!("{place}:{}: error: {}", failure.line, failure.message);
    }
}

impl Count {
    fn add(&mut self, state: State) {
        self.0[match state {
            State::Passed => 0,
            State::Failed => 1,
            State::Skipped => 2,
        }] += 1;
    }

    fn in_words(&self) -> String {
        let [passed, failed, skipped] = self.0;
        let parts = [
            (
                failed,
                plural(failed, "{count} failed", "{count} failed", &[]),
            ),
            (
                passed,
                plural(passed, "{count} passed", "{count} passed", &[]),
            ),
            (
                skipped,
                plural(skipped, "{count} skipped", "{count} skipped", &[]),
            ),
        ];
        let parts = parts.into_iter().filter(|(count, _)| *count > 0);
        let parts: Vec<_> = parts.map(|(_, words)| words).collect();
        match parts.is_empty() {
            true => t("No test ran.").to_owned(),
            false => parts.join(", "),
        }
    }
}
