//! Ordinary programs that draw, with every compiler of this computer.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::time::Duration;

use clover_cells::alone::{self, Event, Reading};
use clover_cells::charts::Data;
use clover_toolchain::build::{Outcome, Request, build};
use clover_toolchain::compiler::{Compiler, find_all};
use clover_toolchain::headers;
use clover_toolchain::options::Options;
use clover_toolchain::part;

struct Place {
    folder: PathBuf,
    compiler: Compiler,
    options: Options,
    _holder: tempfile::TempDir,
}

fn places() -> Vec<Place> {
    let toolchain = std::env::var_os("CLOVER_TOOLCHAIN").map(PathBuf::from);
    let found = find_all(&toolchain.unwrap_or_default(), Path::new(""));
    assert!(!found.is_empty(), "this test needs a compiler");
    let make = |mut compiler: Compiler| {
        let holder = tempfile::tempdir().unwrap();
        compiler.headers = Some(headers::unpack(holder.path()).unwrap());
        let folder = holder.path().join("mes données");
        let parts = holder.path().join("parts");
        let object = part::object(&compiler, &parts, "drawings", alone::SOURCE, &[]).unwrap();
        Place {
            folder,
            compiler,
            options: Options {
                drawings: Some(object),
                ..Options::default()
            },
            _holder: holder,
        }
    };
    found.into_iter().map(make).collect()
}

impl Place {
    fn build(&self, files: &[(&str, &str)]) -> PathBuf {
        fs::create_dir_all(&self.folder).unwrap();
        let write = |(name, text): &(&str, &str)| {
            let path = self.folder.join(name);
            fs::write(&path, text).unwrap();
            path
        };
        let files: Vec<_> = files.iter().map(write).collect();
        let outcome = build(&Request {
            compiler: &self.compiler,
            options: &self.options,
            main: &files[0],
            files: &files,
            folder: &self.folder,
            output: &self.folder.join("out"),
            stop: &AtomicBool::new(false),
        });
        match outcome.unwrap() {
            Outcome::Built { program, .. } => program,
            other => panic!("{}: {other:?}", self.compiler.name()),
        }
    }

    /// Everything it drew, and what it wrote.
    fn run(&self, program: &Path) -> (Vec<Event>, String) {
        let path = alone::prepare().unwrap();
        let (sender, receiver) = mpsc::channel();
        let reading = Reading::start(&path, move |event| {
            let _ = sender.send(event);
        });
        let reading = reading.unwrap();
        let done = Command::new(program)
            .current_dir(&self.folder)
            .env(alone::VARIABLE, &path)
            .output()
            .unwrap();
        reading.end();
        let events: Vec<_> = receiver.iter().collect();
        // The channel closes before the file goes.
        for _ in 0..100 {
            if !path.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!path.exists());
        (events, String::from_utf8(done.stdout).unwrap())
    }
}

const DRAWS: &str = "#include <picture.h>\n#include <plot.h>\n#include <sound.h>\n#include <stdio.h>\n\
static unsigned char pixels[700 * 700 * 4];\n\
int main(void) {\n\
    float wave[] = {0.5f, -0.5f};\n\
    printf(\"hello\\n\");\n\
    for (int i = 0; i < 1000; i++) plot(\"é\", i, i * 2);\n\
    plot_chart(\"Bars\", 0, \"y\");\n\
    plot_bar(\"s\", \"a\", 1.5);\n\
    show_picture(\"P\", pixels, 700, 700, 4);\n\
    play_sound(0, wave, 1, 2, 8000);\n\
    return 0;\n\
}\n";

#[test]
fn ordinary_programs_draw() {
    for place in places() {
        for name in ["main.c", "main.cpp"] {
            let program = place.build(&[(name, DRAWS)]);
            let (events, text) = place.run(&program);
            assert_eq!(text.trim_end(), "hello");
            let charts = events.iter().rev().find_map(|event| match event {
                Event::Charts(charts) => Some(charts),
                _ => None,
            });
            let charts = charts.unwrap();
            assert_eq!(charts.len(), 2);
            let Data::Lines(lines) = &charts[0].data else {
                panic!("{:?}", charts[0]);
            };
            assert_eq!((&*lines[0].name, lines[0].values.len()), ("é", 1000));
            assert_eq!(charts[1].titles.title.as_deref(), Some("Bars"));
            let count = |wanted: fn(&Event) -> bool| events.iter().filter(|it| wanted(it)).count();
            assert_eq!(count(|it| matches!(it, Event::Picture(_))), 1);
            assert_eq!(count(|it| matches!(it, Event::Sound(_))), 1);
            assert_eq!(count(|it| matches!(it, Event::Refused(_))), 0);
            // It would have saved a web page without us.
            assert!(!place.folder.join("clover-output.html").exists());
            // Nothing happens when nobody reads it.
            let mut alone = Command::new(&program);
            assert!(
                alone
                    .env_remove(alone::VARIABLE)
                    .output()
                    .unwrap()
                    .status
                    .success()
            );
        }
    }
}

#[test]
fn says_what_is_wrong_and_goes_on() {
    let source = "#include <picture.h>\n#include <stdio.h>\n\
int main(void) { show_picture(\"\", 0, 0, 5, 3); printf(\"on\"); return 0; }\n";
    for place in places() {
        let (events, text) = place.run(&place.build(&[("main.c", source)]));
        let [Event::Refused(why)] = &events[..] else {
            panic!("{events:?}");
        };
        assert!(why.contains("4,096"), "{why}");
        assert_eq!(text, "on");
    }
}

/// The names are common, so a program can have functions of its own with them.
#[test]
fn a_program_can_have_its_own_plot() {
    let main = "#include <stdio.h>\n#include \"plot.h\"\nint main(void) { printf(\"%d\", plot(2)); return 0; }\n";
    let files = [
        ("main.c", main),
        ("plot.h", "int plot(int x);\n"),
        (
            "plot.c",
            "#include \"plot.h\"\nint plot(int x) { return x + 1; }\n",
        ),
    ];
    for place in places() {
        let (events, text) = place.run(&place.build(&files));
        assert_eq!((events, &*text), (vec![], "3"));
    }
}

/// The file that gives them their names with GCC on Windows is a list of its own.
#[test]
fn every_function_has_a_name_for_the_linker() {
    let names = include_str!("../../toolchain/src/drawings.ld");
    let functions: Vec<_> = alone::SOURCE.split("void OURS(").skip(1).collect();
    assert_eq!(functions.len(), 8);
    for function in functions {
        let name = function.split(')').next().unwrap();
        assert!(
            names.contains(&format!("({name} = clover_{name});")),
            "{name}"
        );
    }
}
