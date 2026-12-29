//! Notebooks in a terminal: all cells run from the first to the last, as with "Run all"
//! in the window. The file stays as it is.

use std::io::{BufRead, Write, stderr, stdin, stdout};
use std::path::Path;
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, mpsc};

use clover_build::notebook::{Work, messages, set_options};
use clover_build::{output_folder, turns};
use clover_cells::file::Notebook;
use clover_cells::plan::{Plan, Step, Which};
use clover_cells::run::{self, Event, Launch, Running};
use clover_cells::session::{self, Session};
use clover_run::ending::Ending;
use clover_toolchain::build::{Outcome, Request, build};
use clover_toolchain::compiler::Compiler;
use clover_toolchain::options::Options;
use clover_words::{plural, t};

use crate::build::{Job, show};
use crate::{find, start};

pub fn run(job: &Job, path: &Path) -> Result<ExitCode, String> {
    let folder = &job.place.folder;
    let bytes = std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let notebook = Notebook::read(&String::from_utf8_lossy(&bytes))?;
    let is_cpp = notebook.is_cpp(path);
    let cells: Vec<Step> = (0..)
        .zip(&notebook.cells)
        .map(|(cell, it)| Step {
            cell,
            kind: it.kind,
            source: it.source.clone(),
        })
        .collect();
    let plan = Plan::new(&cells, Which::All, notebook.execution_mode, &[], is_cpp)?;
    let compiler = job.compiler()?;
    let mut options = job.options();
    let output = output_folder(path, &options, compiler.boxed);
    options.defines.extend(session::definitions(compiler.boxed));
    set_options(&mut options, path, folder);
    let files = Arc::new(find::files_of(folder));
    let work = Work {
        source: plan.source.clone(),
        support: Session::default().support(0),
        is_cpp,
        is_untitled: false,
        listed: Some(files.clone()),
        output: output.clone(),
    };
    let ready = job.add_libraries(&mut options, plan.source.clone(), files, &compiler)?;
    let outcome = match ready {
        Ok(()) => turns().take(&output, || {
            let (main, files) = work.prepare(folder)?;
            build(&Request {
                compiler: &compiler,
                options: &options,
                main: &main,
                files: &files,
                folder,
                output: &output,
                stop: &AtomicBool::new(false),
            })
        }),
        Err(outcome) => Ok(outcome),
    };
    let outcome = outcome.map_err(|error| t!("The compiler can't start: {error}", error))?;
    match outcome {
        Outcome::Built {
            program, warnings, ..
        } => {
            show(&messages(warnings, &plan, path), "");
            match job.must_run {
                true => launch(job, &plan, &program, &compiler, &options),
                false => Ok(ExitCode::SUCCESS),
            }
        }
        Outcome::Failed { problems, details } => {
            show(&messages(problems, &plan, path), &details);
            Ok(ExitCode::FAILURE)
        }
        Outcome::Stopped | Outcome::NoMain { .. } => Ok(ExitCode::FAILURE),
    }
}

fn launch(
    job: &Job,
    plan: &Plan,
    program: &Path,
    compiler: &Compiler,
    options: &Options,
) -> Result<ExitCode, String> {
    let environment = options.environment(compiler).into_iter();
    let environment = environment.map(|(name, value)| (name.to_owned(), value.to_owned()));
    let environment = environment.collect();
    let (program, mut arguments) = compiler.launch(program, &environment);
    arguments.extend(job.choices.arguments.iter().cloned());
    let launch = Launch {
        program: program.clone(),
        arguments,
        folder: job.place.folder.clone(),
        environment: environment.into_iter().collect(),
        search: compiler.library_folders(),
        replayed: 0,
        steps: plan.steps.len(),
        quiet_end: plan.quiet_end,
        input: Vec::new(),
    };
    let (send, events) = mpsc::channel();
    let running = Running::start(launch, Vec::new(), move |event| {
        let _ = send.send(event);
    });
    let running = Arc::new(running.map_err(|error| start::explain(&error, &program))?);
    pass_on_input(running.clone());
    let mut drawings = 0;
    for event in events {
        match event {
            // Who reads can stop before the end, as `head` does.
            Event::Text(text) if write(&text).is_err() => running.stop(),
            Event::TooMuch => {
                let most = run::MOST_TEXT / 1024 / 1024;
                let words = t!(
                    "\n[More than {most} MB of text. The rest isn't shown.]\n",
                    most
                );
                eprint!("{words}");
            }
            Event::Picture(_) | Event::Sound(_) => drawings += 1,
            Event::Drawn(drawn) => {
                drawings += drawn.charts.len() + usize::from(!drawn.series.is_empty());
            }
            Event::Ended(ending) => return Ok(end(&ending, drawings)),
            Event::Text(_) | Event::Step(_) => {}
        }
    }
    Ok(ExitCode::FAILURE)
}

/// Line by line, as the program gets it in the window. The thread waits for the next one
/// when the program ends, and ends with us.
fn pass_on_input(running: Arc<Running>) {
    std::thread::spawn(move || {
        for line in stdin().lock().split(b'\n') {
            let Ok(line) = line else { break };
            let line = String::from_utf8_lossy(&line);
            running.send(line.trim_end_matches('\r'));
        }
        running.end_input();
    });
}

fn write(text: &str) -> std::io::Result<()> {
    let mut out = stdout().lock();
    out.write_all(text.as_bytes())?;
    out.flush()
}

fn end(ending: &run::Ending, drawings: usize) -> ExitCode {
    let say = |words: String| {
        let _ = writeln!(stderr(), "{words}");
    };
    if drawings > 0 {
        say(plural(
            drawings,
            "This notebook drew {count} chart, picture or sound. The window shows it.",
            "This notebook drew {count} charts, pictures or sounds. The window shows them.",
            &[],
        ));
    }
    if let Some(problem) = &ending.refused {
        say(problem.clone());
        return ExitCode::FAILURE;
    }
    if let Some(signal) = ending.signal.filter(|_| !ending.stopped) {
        let ended = Ending::of(None, Some(signal));
        let reason = ended.reason().unwrap_or_default();
        say(format!("{}. {reason}", ended.title()));
        // As a shell says it.
        return u8::try_from(128 + signal).map_or(ExitCode::FAILURE, Into::into);
    }
    match ending.code {
        Some(0) => ExitCode::SUCCESS,
        Some(code) => u8::try_from(code).map_or(ExitCode::FAILURE, Into::into),
        None => ExitCode::FAILURE,
    }
}
