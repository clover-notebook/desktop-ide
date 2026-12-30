//! `clover`: builds and runs projects from a terminal, with the same compiler, settings and
//! libraries as the window. What it says goes to the error output, so that the output of a
//! program stays alone.

mod arguments;
mod build;
mod find;
mod notebook;
mod start;
mod test;
mod time;

use std::path::Path;
use std::process::ExitCode;

use clover_build::{places, system};
use clover_cells::file::is_notebook;
use clover_settings::store;
use clover_words::{Language, set_language, t};

use arguments::{Act, Asked};
use find::Named;

/// As for most tools: something was wrong with the words, not with the program.
const WRONG_WORDS: u8 = 2;

fn main() -> ExitCode {
    let loaded = store::load(&places::data().join("settings.json"));
    let settings = loaded.settings;
    places::set_downloads(&settings.build.downloads);
    use_language(&settings.appearance.language);
    let asked = match arguments::read(std::env::args_os().skip(1)) {
        Ok(asked) => asked,
        Err(problem) => {
            eprintln!("{problem}\n{}", t("“clover help” shows what it can do."));
            return WRONG_WORDS.into();
        }
    };
    let (act, choices) = match asked {
        Asked::Help => {
            println!("{}", help());
            return ExitCode::SUCCESS;
        }
        Asked::Version => {
            println!("Clover Notebook {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Asked::Do(act, choices) => (act, choices),
    };
    for problem in loaded.problems {
        eprintln!("{problem}");
    }
    match act_on(act, choices, settings) {
        Ok(code) => code,
        Err(problem) => {
            eprintln!("{problem}");
            ExitCode::FAILURE
        }
    }
}

fn act_on(
    act: Act,
    choices: arguments::Choices,
    settings: clover_settings::Settings,
) -> Result<ExitCode, String> {
    let here = std::env::current_dir().map_err(|error| error.to_string())?;
    let mut place = find::place(choices.what.as_deref(), &here);
    if act == Act::Test {
        place = place.of_tests(&here);
    }
    let project = clover_project::load(&place.folder)?;
    // Only a compiler in WSL makes a difference, and to find it takes a moment.
    let is_other =
        clover_make::is_project(&place.folder) || clover_meson::is_project(&place.folder);
    let compiler = match cfg!(windows) && is_other {
        true => Some(build::compiler(&choices, &settings)?),
        false => None,
    };
    let system = system::System::that_builds(&place.folder, compiler.as_ref());
    if act == Act::List && system.is_none() {
        let files = find::files_of(&place.folder);
        list(&find::own_names(&place, &project, &files));
        return Ok(ExitCode::SUCCESS);
    }
    let job = build::Job {
        place,
        project,
        choices,
        settings,
        must_run: matches!(act, Act::Run | Act::Test | Act::Time),
        here,
        is_prepared: false.into(),
    };
    if act == Act::List {
        list(&job.names_of_tool(system.expect("asked above"))?);
        return Ok(ExitCode::SUCCESS);
    }
    if act == Act::Test {
        return test::run(&job, system);
    }
    if let Some(Named::File(path)) = &job.place.named
        && is_notebook(path)
    {
        if act == Act::Time {
            return Err(t("Only programs can be measured, not notebooks.").to_owned());
        }
        return notebook::run(&job, path);
    }
    if act == Act::Time {
        return time::run(job, system);
    }
    let Some(built) = job.build(system)? else {
        return Ok(ExitCode::FAILURE);
    };
    match act {
        Act::Run => start::run(built),
        _ => Ok(ExitCode::SUCCESS),
    }
}

/// The one of the settings, or of the computer.
fn use_language(id: &str) {
    let of_system = || Language::of_system(&sys_locale::get_locale()?);
    let language = Language::of_id(id).or_else(of_system);
    set_language(language.unwrap_or(Language::English));
}

fn help() -> String {
    let lines = [
        ("clover build [WHAT]", t("Build it")),
        ("clover run [WHAT] [-- ARGUMENTS]", t("Build it and run it")),
        ("clover test [WHAT]", t("Build the tests and run them")),
        (
            "clover time [WHAT] [-- ARGUMENTS]",
            t("Build it and measure how fast it is"),
        ),
        ("clover list", t("Show the programs of this folder")),
        ("", ""),
        (
            "WHAT",
            t("A file, a folder or the name of a program. Without it, the project of this folder"),
        ),
        (
            "",
            t("After “test”, also a part of the names of some tests"),
        ),
        (
            "--checks",
            t("Stop at the first mistake with memory or arithmetic"),
        ),
        ("--fast", t("Let the compiler make it fast")),
        (
            "--compare",
            t("After “time”, measure it again with “--fast”"),
        ),
        ("--compiler PLACE", t("Use this compiler")),
    ];
    let mut text = format!(
        "{}\n",
        t("Builds and runs C and C++ programs like Clover Notebook does.")
    );
    for (words, meaning) in lines {
        text.push('\n');
        text += format!("  {words:<34}{meaning}").trim_end();
    }
    text
}

/// A path as people would type it here.
fn short(path: &Path) -> String {
    let here = std::env::current_dir().unwrap_or_default();
    let short = path.strip_prefix(here).unwrap_or(path);
    short.to_string_lossy().into_owned()
}

fn list(names: &[String]) {
    for name in names {
        println!("{name}");
    }
    if names.is_empty() {
        // Not a name, so it stays out of what another program reads.
        eprintln!("{}", t("This project has no program to run."));
    }
}
