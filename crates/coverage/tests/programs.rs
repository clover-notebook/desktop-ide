//! Runs real programs and looks at which of their lines ran, with every compiler here.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use clover_coverage::{Coverage, Recorder, State};
use clover_toolchain::build::{Outcome, Request, build};
use clover_toolchain::compiler::{Compiler, find_all};
use clover_toolchain::options::{Optimization, Options};
use clover_toolchain::wsl;

const MAIN: &str = r#"#include <stdlib.h>
#include "fleet.h"
int main(int count, char **words) {
    int all = crew(3);
    if (count > 1)
        all += crew(-1);
    if (count > 2)
        abort();
    return all == 0;
}
"#;
const FLEET: &str = r#"#include "fleet.h"
int crew(int ships) {
    if (ships < 0) {
        return 0;
    }
    int all = 0;
    for (int i = 0; i < ships; i++)
        all += twice(i);
    return all;
}
int nobody(void) {
    return 1;
}
"#;
const HEADER: &str = "int crew(int ships);\nint nobody(void);\nstatic inline int twice(int it) {\n    return it * 2;\n}\n";

struct Built {
    compiler: Compiler,
    recorder: Recorder,
    program: PathBuf,
    code: PathBuf,
}

impl Built {
    fn run(&self, arguments: &[&str]) -> Option<Coverage> {
        let variables = self.recorder.start().unwrap();
        let known = variables.iter().cloned().collect();
        let (program, first) = self.compiler.launch(&self.program, &known);
        let mut command = Command::new(program);
        command.args(first).args(arguments).envs(variables);
        command.status().unwrap();
        let is_wanted = |path: &Path| path.starts_with(&self.code);
        let programs = std::slice::from_ref(&self.program);
        self.recorder.read(programs, &is_wanted).unwrap()
    }
}

/// `CLOVER_WSL` says that these tests are about the compilers in WSL.
fn found(included: &Path, safe_box: &Path) -> Vec<Compiler> {
    match std::env::var_os("CLOVER_WSL").is_some() {
        true => wsl::find(&std::env::temp_dir().join("clover-wsl.json")),
        false => find_all(included, safe_box),
    }
}

fn with_every_compiler(files: &[(&str, &str)], check: impl Fn(&Compiler, &Built)) {
    let included = std::env::var_os("CLOVER_TOOLCHAIN").unwrap_or_default();
    let mut tried = 0;
    for compiler in found(Path::new(&included), Path::new("")) {
        // An accent and a space, as in many real folders.
        let folder = tempfile::Builder::new()
            .prefix("flotte été ")
            .tempdir()
            .unwrap();
        let folder = folder.path().canonicalize().unwrap();
        // Windows adds a beginning that GCC can't read.
        let shown = folder.to_string_lossy().into_owned();
        let folder = PathBuf::from(shown.strip_prefix(r"\\?\").unwrap_or(&shown));
        let (code, output) = (folder.join("code"), folder.join("out"));
        fs::create_dir_all(&code).unwrap();
        let paths = files.iter().map(|(name, text)| {
            fs::write(code.join(name), text).unwrap();
            code.join(name)
        });
        let paths: Vec<_> = paths.collect();
        let recorder = match Recorder::new(&compiler, &output) {
            Ok(recorder) => recorder,
            Err(why) => {
                println!("Not tried with {}: {why}", compiler.name());
                continue;
            }
        };
        let options = Options {
            coverage: true,
            optimization: Optimization::Fast,
            ..Options::default()
        };
        let outcome = build(&Request {
            compiler: &compiler,
            options: &options,
            main: &paths[0],
            files: &paths,
            folder: &code,
            output: &output,
            stop: &AtomicBool::new(false),
        });
        let program = match outcome.unwrap() {
            Outcome::Built { program, .. } => program,
            Outcome::Failed { problems, .. }
                if problems
                    .iter()
                    .any(|it| it.message.contains("to count which")) =>
            {
                println!("Not tried with {}: no runtime", compiler.name());
                continue;
            }
            other => panic!("{}: {other:?}", compiler.name()),
        };
        tried += 1;
        let built = Built {
            compiler: compiler.clone(),
            recorder,
            program,
            code,
        };
        check(&compiler, &built);
    }
    assert!(tried > 0, "no compiler here can count lines");
}

#[test]
fn knows_which_lines_ran() {
    let files = [("main.c", MAIN), ("fleet.c", FLEET), ("fleet.h", HEADER)];
    with_every_compiler(&files, |compiler, built| {
        let name = compiler.name();
        let state = |all: &Coverage, file: &str, line: u32| {
            all.files[&built.code.join(file)]
                .get(&line)
                .map(|it| it.state())
        };
        let first = built
            .run(&[])
            .unwrap_or_else(|| panic!("{name} wrote nothing down"));
        assert_eq!(first.files.len(), 3, "{name}: {first:?}");
        assert_eq!(first.files[&built.code.join("fleet.c")][&8].count, 3);
        assert_eq!(first.files[&built.code.join("fleet.h")][&4].count, 3);
        for (file, line, expected) in [
            ("main.c", 1, None),
            ("main.c", 4, Some(State::Reached)),
            ("main.c", 5, Some(State::Partly)),
            ("main.c", 6, Some(State::Missed)),
            ("fleet.c", 3, Some(State::Partly)),
            ("fleet.c", 4, Some(State::Missed)),
            ("fleet.c", 7, Some(State::Reached)),
            ("fleet.c", 12, Some(State::Missed)),
        ] {
            assert_eq!(state(&first, file, line), expected, "{name}, {file}:{line}");
        }
        // Only the last run counts.
        let mut second = built.run(&["more"]).unwrap();
        assert_eq!(second.files[&built.code.join("fleet.c")][&8].count, 3);
        assert_eq!(state(&second, "fleet.c", 4), Some(State::Reached));
        second.add(first);
        assert_eq!(state(&second, "main.c", 5), Some(State::Reached));
        assert_eq!(second.files[&built.code.join("fleet.c")][&8].count, 6);
        // It writes nothing down when it crashes.
        assert_eq!(built.run(&["more", "and more"]), None, "{name}");
    });
}

#[test]
fn understands_cpp() {
    let main = r#"#include <stdexcept>
#include <string>
template <class T>
T larger(T a, T b) {
    return a > b ? a : b;
}
int main() {
    std::string name = larger<std::string>("Ada", "Ken");
    int most = larger(3, 2);
    try {
        if (most == 3) throw std::runtime_error(name);
        most = 0;
    } catch (const std::exception &) {
        most++;
    }
    return most == 4 ? 0 : 1;
}
"#;
    with_every_compiler(&[("main.cpp", main)], |compiler, built| {
        let name = compiler.name();
        let all = built
            .run(&[])
            .unwrap_or_else(|| panic!("{name} wrote nothing down"));
        assert_eq!(all.files.len(), 1);
        let lines = &all.files[&built.code.join("main.cpp")];
        // Two copies of the template, with another outcome each.
        assert_eq!(
            (lines[&5].count, lines[&5].state()),
            (2, State::Reached),
            "{name}"
        );
        // Its calls can throw, but that isn't a condition.
        assert_eq!(lines[&8].state(), State::Reached, "{name}: {:?}", lines[&8]);
        assert_eq!(lines[&11].state(), State::Partly, "{name}");
        assert_eq!(lines[&12].state(), State::Missed, "{name}");
        assert_eq!(lines[&14].state(), State::Reached, "{name}");
    });
}

/// Tests of CTest are often several programs, which run after each other.
#[test]
fn adds_what_several_programs_did() {
    let other = "int main(void) {\n    return 0;\n}\n";
    // Clang adds up functions of the same name that look the same, also of two programs.
    let second = "int main(int count, char **all) {\n    return count > 5 ? 1 : 0;\n}\n";
    let files = [("main.c", other), ("second.c", second)];
    with_every_compiler(&files, |compiler, built| {
        let second = built.code.join("second.c");
        let options = Options {
            coverage: true,
            ..Options::default()
        };
        let outcome = build(&Request {
            compiler,
            options: &options,
            main: &second,
            files: std::slice::from_ref(&second),
            folder: &built.code,
            output: built.recorder.output(),
            stop: &AtomicBool::new(false),
        });
        let Outcome::Built { program, .. } = outcome.unwrap() else {
            panic!("{}", compiler.name())
        };
        let programs = [built.program.clone(), program];
        let variables = built.recorder.start().unwrap();
        for program in &programs {
            let known = variables.iter().cloned().collect();
            let (program, first) = compiler.launch(program, &known);
            let mut command = Command::new(program);
            command.args(first).envs(variables.clone());
            command.status().unwrap();
        }
        let is_wanted = |path: &Path| path.starts_with(&built.code);
        let all = built.recorder.read(&programs, &is_wanted).unwrap().unwrap();
        for file in ["main.c", "second.c"] {
            let lines = &all.files[&built.code.join(file)];
            assert_eq!(lines[&2].count, 1, "{} {file}", compiler.name());
        }
    });
}
