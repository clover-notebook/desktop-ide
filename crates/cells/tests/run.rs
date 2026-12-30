//! Runs notebooks with every compiler of this computer.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::time::Duration;

use clover_cells::file::{Kind, Mode};
use clover_cells::media::{Picture, Sound};
use clover_cells::plan::{Plan, Step, Which};
use clover_cells::recorder::Drawn;
use clover_cells::run::{Ending, Event, Launch, Running};
use clover_cells::session::{self, Session};
use clover_cells::source;
use clover_cells::tutorial;
use clover_toolchain::build::{Outcome, Request, build};
use clover_toolchain::compiler::{Compiler, find_all};
use clover_toolchain::headers;
use clover_toolchain::options::Options;
use clover_toolchain::wsl;
use clover_words::Language;

struct Place {
    _folder: tempfile::TempDir,
    folder: PathBuf,
    compiler: Compiler,
    is_cpp: bool,
    session: Session,
    cells: Vec<Step>,
}

struct Result {
    /// The text of each step that showed any, with the number of its cell.
    texts: Vec<(u64, String)>,
    drawn: Vec<Drawn>,
    pictures: Vec<Picture>,
    sounds: Vec<Sound>,
    ending: Ending,
}

fn places(is_cpp: bool, cells: &[(Kind, &str)]) -> Vec<Place> {
    let folder = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .unwrap_or_default()
    };
    let found = match std::env::var_os("CLOVER_WSL").is_some() {
        // These tests are about the compilers in WSL then.
        true => wsl::find(&std::env::temp_dir().join("clover-wsl.json")),
        false => find_all(&folder("CLOVER_TOOLCHAIN"), &folder("CLOVER_SAFE_BOX")),
    };
    assert!(!found.is_empty(), "this test needs a compiler");
    let make = |mut compiler: Compiler| {
        let holder = tempfile::tempdir().unwrap();
        compiler.headers = Some(headers::unpack(holder.path()).unwrap());
        let folder = holder.path().join("mes données");
        fs::create_dir(&folder).unwrap();
        let cells = cells.iter().enumerate();
        Place {
            _folder: holder,
            folder,
            compiler,
            is_cpp,
            session: Session::default(),
            cells: cells
                .map(|(index, (kind, source))| Step {
                    cell: index as u64 + 1,
                    kind: *kind,
                    source: (*source).to_owned(),
                })
                .collect(),
        }
    };
    found.into_iter().map(make).collect()
}

impl Place {
    fn build(&self, plan: &Plan) -> Outcome {
        let output = self.folder.join("output");
        fs::create_dir_all(&output).unwrap();
        let extension = if self.is_cpp { "cpp" } else { "c" };
        let main = output.join(format!("notebook.{extension}"));
        let support = output.join("clover-support.c");
        fs::write(&main, &plan.source).unwrap();
        fs::write(&support, self.session.support(plan.replayed)).unwrap();
        let mut files = vec![main.clone(), support];
        for entry in fs::read_dir(&self.folder).unwrap() {
            files.push(entry.unwrap().path());
        }
        let mut defines = session::definitions(self.compiler.boxed);
        defines.push(session::IN_NOTEBOOK.to_owned());
        let options = Options {
            defines,
            extra: vec![format!("-iquote{}", self.folder.display())],
            ..Options::default()
        };
        build(&Request {
            compiler: &self.compiler,
            options: &options,
            main: &main,
            files: &files,
            folder: &self.folder,
            output: &output,
            stop: &AtomicBool::new(false),
        })
        .unwrap()
    }

    fn start(&self, plan: &Plan) -> (Running, mpsc::Receiver<Event>) {
        let program = match self.build(plan) {
            Outcome::Built {
                program, warnings, ..
            } => {
                assert!(warnings.is_empty(), "{warnings:?}");
                program
            }
            other => panic!("{}: {other:?}\n{}", self.compiler.name(), plan.source),
        };
        let (program, arguments) = self.compiler.launch(&program, &BTreeMap::new());
        let (sender, events) = mpsc::channel();
        let launch = Launch {
            program,
            arguments,
            folder: self.folder.clone(),
            environment: Vec::new(),
            search: self.compiler.library_folders(),
            replayed: plan.replayed,
            steps: plan.steps.len(),
            quiet_end: plan.quiet_end,
            input: if plan.replayed > 0 {
                self.session.input.clone()
            } else {
                Vec::new()
            },
        };
        let past = if plan.replayed > 0 {
            self.session.times.clone()
        } else {
            Vec::new()
        };
        let running = Running::start(launch, past, move |event| {
            let _ = sender.send(event);
        });
        (running.unwrap(), events)
    }

    fn run(&mut self, which: Which, mode: Mode, typed: &str) -> Result {
        if !matches!(which, Which::One(_)) || mode == Mode::TopToBottom {
            self.session = Session::default();
        }
        let plan = Plan::new(&self.cells, which, mode, &self.session.steps, self.is_cpp).unwrap();
        let (running, events) = self.start(&plan);
        for line in typed.lines() {
            running.send(line);
        }
        let mut texts: Vec<(u64, String)> = Vec::new();
        let (mut drawn, mut pictures, mut sounds) = (Vec::new(), Vec::new(), Vec::new());
        loop {
            match events.recv_timeout(Duration::from_secs(60)).unwrap() {
                Event::Step(step) if step < plan.steps.len() => {
                    texts.push((plan.steps[step].cell, String::new()));
                }
                Event::Step(_) | Event::TooMuch => {}
                Event::Text(text) => match texts.last_mut() {
                    Some(last) => last.1.push_str(&text),
                    None => texts.push((0, text)),
                },
                Event::Drawn(one) => drawn.push(one),
                Event::Picture(one) => pictures.push(one),
                Event::Sound(one) => sounds.push(one),
                Event::Ended(ending) => {
                    if ending.is_complete && mode == Mode::Free {
                        self.session = Session {
                            steps: plan.steps,
                            input: ending.input.clone(),
                            times: ending.times.clone(),
                        };
                    }
                    texts.retain(|(_, text)| !text.is_empty());
                    return Result {
                        texts,
                        drawn,
                        pictures,
                        sounds,
                        ending,
                    };
                }
            }
        }
    }

    fn one(&mut self, index: usize) -> String {
        let result = self.run(Which::One(index), Mode::Free, "");
        assert!(result.ending.is_complete, "{:?}", result.ending);
        result.texts.into_iter().map(|(_, text)| text).collect()
    }
}

use Kind::{Code, Declarations, Markdown};

#[test]
fn free_mode_goes_on_from_what_ran_last() {
    let cells = [
        (Markdown, "# Été"),
        (Declarations, "static int twice(int x) { return 2 * x; }"),
        (Code, "int x = 3;\nprintf(\"one é\\n\");"),
        (Code, "printf(\"%d\", twice(x));"),
        (Code, "x = 8;"),
    ];
    for mut place in places(false, &cells) {
        assert_eq!(place.one(1), "");
        assert_eq!(place.one(2), "one é\n");
        assert_eq!(place.one(3), "6");
        assert_eq!(place.one(4), "");
        assert_eq!(place.one(3), "16");
        let all = place.run(Which::All, Mode::Free, "");
        assert_eq!(all.texts, [(3, "one é\n".into()), (4, "6".into())]);
        assert_eq!(all.ending.code, Some(0));
        let through = place.run(Which::One(3), Mode::TopToBottom, "");
        assert_eq!(through.texts.len(), 2);
    }
}

#[test]
fn the_past_gets_the_same_input_and_time() {
    let cells = [
        (
            Code,
            "int number;\nprintf(\"Number? \");\nscanf(\"%d\", &number);",
        ),
        (
            Code,
            "#include <time.h>\nlong then = (long)time(NULL);\nprintf(\"%ld %d\", then, clock() >= 0);",
        ),
        (Code, "printf(\"%d %ld\", number, then);"),
        (
            Code,
            "int more;\nscanf(\"%d\", &more);\nprintf(\"%d %d\", number, more);",
        ),
    ];
    for mut place in places(false, &cells) {
        let first = place.run(Which::One(0), Mode::Free, "42");
        assert_eq!(first.texts, [(1, "Number? ".into())]);
        let then = place.one(1);
        let then = then.split(' ').next().unwrap().to_owned();
        assert!(then.parse::<i64>().unwrap() > 1_700_000_000, "{then}");
        std::thread::sleep(Duration::from_millis(1100));
        assert_eq!(
            place.one(2),
            format!("42 {then}"),
            "{}",
            place.compiler.name()
        );
        let last = place.run(Which::One(3), Mode::Free, "7");
        assert_eq!(last.texts, [(4, "42 7".into())]);
        assert_eq!(place.session.input, b"42\n7\n");
    }
}

#[test]
fn cpp_objects_live_on() {
    let cells = [
        (
            Declarations,
            "#include <string>\nusing namespace std;\nstruct Loud { string name; ~Loud() { cout << \"bye \" << name; } };",
        ),
        (
            Code,
            "#include <vector>\nvector<int> list{1, 2};\nLoud loud{\"é\"};",
        ),
        (
            Code,
            "for (int each : list) cout << each << ' ';\n{ Loud inner{\"in\"}; }",
        ),
        (Code, "throw 5;"),
    ];
    for mut place in places(true, &cells) {
        assert_eq!(place.one(0), "");
        assert_eq!(place.one(1), "");
        assert_eq!(place.one(2), "1 2 bye in");
        let thrown = place.run(Which::One(3), Mode::Free, "");
        assert!(!thrown.ending.is_complete);
        // What went wrong didn't change the session.
        assert_eq!(place.one(2), "1 2 bye in");
        let whole = place.run(Which::Through(2), Mode::TopToBottom, "");
        assert_eq!(whole.texts, [(3, "1 2 bye inbye é".into())]);
    }
}

#[test]
fn a_cell_can_end_the_program() {
    let cells = [
        (Code, "printf(\"a\");\nreturn 0;"),
        (Code, "int *p = NULL;\n*p = 1;"),
    ];
    for mut place in places(false, &cells) {
        let left = place.run(Which::One(0), Mode::Free, "");
        assert_eq!(left.texts, [(1, "a".into())]);
        assert!(!left.ending.is_complete && left.ending.code == Some(0));
        let plan = Plan::new(
            &[Step {
                cell: 1,
                kind: Code,
                source: "for (;;) printf(\"x\");".into(),
            }],
            Which::All,
            Mode::Free,
            &[],
            false,
        );
        let (running, events) = place.start(&plan.unwrap());
        std::thread::sleep(Duration::from_millis(300));
        running.stop();
        let ending = events.iter().find_map(|event| match event {
            Event::Ended(ending) => Some(ending),
            _ => None,
        });
        assert!(ending.unwrap().stopped);
    }
}

#[test]
fn uses_the_files_of_the_project() {
    let cells = [(Code, "#include \"list.h\"\nprintf(\"%d\", sum(2, 3));")];
    for mut place in places(false, &cells) {
        fs::write(place.folder.join("list.h"), "int sum(int a, int b);\n").unwrap();
        fs::write(
            place.folder.join("list.c"),
            "#include \"list.h\"\nint sum(int a, int b) { return a + b; }\n",
        )
        .unwrap();
        assert_eq!(place.one(0), "5");
    }
}

#[test]
fn mistakes_name_the_cell_and_its_line() {
    let cells = [
        (Code, "int x = 3;"),
        (Code, "#include <math.h>\nx = missing;"),
    ];
    for mut place in places(false, &cells) {
        place.one(0);
        let past = place.session.steps.clone();
        let plan = Plan::new(&place.cells, Which::One(1), Mode::Free, &past, false).unwrap();
        let Outcome::Failed { problems, .. } = place.build(&plan) else {
            panic!("it has a mistake");
        };
        let name = problems[0].file.file_name().unwrap().to_str().unwrap();
        assert_eq!(
            (plan.step_of(name), problems[0].line, problems[0].column),
            (Some(1), 2, 5)
        );
        assert!(Path::new(name).extension().is_some());
    }
}

#[test]
fn cells_draw_and_play() {
    let cells = [
        (
            Code,
            "#include <plot.h>\n#include <stats.h>\nfor (int i = 0; i < 3; i++) plot(\"é\", i, i * i);\nplot_chart(\"Bars\", NULL, \"y\");\nplot_bar(\"s\", \"a\", 1.5);",
        ),
        (
            Code,
            "#include \"picture.h\"\nstatic unsigned char pixels[700 * 700 * 4];\npixels[1] = 9;\nprintf(\"a\");\nshow_picture(\"P\", pixels, 700, 700, 4);\nprintf(\"b\");",
        ),
        (
            Code,
            "#include <sound.h>\nfloat wave[] = {0.5f, -0.5f};\nplay_sound(NULL, wave, 1, 2, 8000);",
        ),
        (
            Code,
            "show_picture(\"\", pixels, 0, 5, 3);\nfor (;;) printf(\"x\");",
        ),
    ];
    for is_cpp in [false, true] {
        for mut place in places(is_cpp, &cells) {
            let first = place.run(Which::One(0), Mode::Free, "");
            assert!(first.ending.is_complete, "{:?}", first.ending);
            let [drawn] = &first.drawn[..] else {
                panic!("{:?}", first.drawn);
            };
            assert_eq!(drawn.series[0].name, "é");
            assert_eq!(drawn.series[0].values, [(0., 0.), (1., 1.), (2., 4.)]);
            assert_eq!(drawn.charts[0].titles.y.as_deref(), Some("y"));
            // What ran before doesn't draw again.
            let second = place.run(Which::One(1), Mode::Free, "");
            assert_eq!(second.drawn, []);
            assert_eq!(second.texts, [(2, "ab".into())]);
            assert_eq!(second.pictures.len(), 1);
            let third = place.run(Which::One(2), Mode::Free, "");
            assert_eq!(third.pictures, []);
            assert_eq!(third.sounds[0].samples, [16384, -16384]);
            // A mistake ends the program, even one that would never end.
            let wrong = place.run(Which::One(3), Mode::Free, "");
            assert!(wrong.ending.refused.unwrap().contains("4,096"));
            assert_eq!(wrong.texts, []);
        }
    }
}

#[test]
fn a_program_can_have_its_own_plot() {
    let cells = [
        (Declarations, "int plot(int x) { return x + 1; }"),
        (Code, "printf(\"%d\", plot(2));"),
        (
            Code,
            "#include <picture.h>\nunsigned char dot[] = {9};\nshow_picture(\"P\", dot, 1, 1, 1);",
        ),
    ];
    for mut place in places(false, &cells) {
        assert_eq!(place.one(0), "");
        assert_eq!(place.one(1), "3");
        let drawn = place.run(Which::One(2), Mode::Free, "");
        assert_eq!(drawn.pictures.len(), 1);
    }
}

/// The file must do what the notebook does, without anything of ours beside it.
#[test]
fn a_notebook_becomes_a_source_file() {
    let c = [
        (Markdown, "# Squares\nOf the *first* numbers."),
        (Code, "int i = 3;\nprintf(\"%d\\n\", i * i);"),
        (Declarations, "static int twice(int x) { return 2 * x; }"),
        (
            Code,
            "#include <string.h>\nint i = 4;\nprintf(\"%d %zu\\n\", twice(i), strlen(\"é\"));",
        ),
    ];
    let cpp = [
        (Code, "#include <vector>\nstd::vector<int> all{1, 2};"),
        (Code, "for (int one : all) std::cout << one << '\\n';"),
        (Code, "std::cout << R\"(a\n  b)\" << '\\n';"),
    ];
    for (is_cpp, cells, expected) in [
        (false, &c[..], "9\n8 2\n"),
        (true, &cpp[..], "1\n2\na\n  b\n"),
    ] {
        for mut place in places(is_cpp, cells) {
            let result = place.run(Which::All, Mode::TopToBottom, "");
            let all: String = result.texts.into_iter().map(|(_, text)| text).collect();
            assert_eq!(all.replace('\r', ""), expected, "{}", place.compiler.name());

            let mut plan =
                Plan::new(&place.cells, Which::All, Mode::TopToBottom, &[], is_cpp).unwrap();
            plan.source = source::write(cells.iter().copied(), is_cpp);
            let (_running, events) = place.start(&plan);
            let mut written = String::new();
            loop {
                match events.recv_timeout(Duration::from_secs(60)).unwrap() {
                    Event::Text(text) => written.push_str(&text),
                    Event::Ended(_) => break,
                    _ => {}
                }
            }
            assert_eq!(written.replace('\r', ""), expected, "{}", plan.source);
        }
    }
}

#[test]
fn the_tutorial_works() {
    let notebook = tutorial::notebook(Language::English, &[]);
    let cells = notebook.cells.iter();
    let cells: Vec<_> = cells.map(|cell| (cell.kind, &*cell.source)).collect();
    for mut place in places(false, &cells) {
        let result = place.run(Which::All, Mode::TopToBottom, "41\n");
        let texts: Vec<_> = result
            .texts
            .iter()
            .map(|(_, text)| text.replace('\r', ""))
            .collect();
        let all = texts.concat();
        for expected in [
            "Hello from a cell!\n",
            "5 x 7 = 35\n",
            "Now I have 5 apples.\n",
            "The Clover Field: 200 pages left\n",
            "\"notebook\" has 8 letters.\nThe square root of 2 is 1.4142.\n",
            "Next year you will be 42.\n",
            "Average: 19.3 degrees\nWarmest: Sat with 23.5 degrees\n",
            "Sat  23.5  above average\n",
        ] {
            assert!(
                all.contains(expected),
                "{}: {expected} in {all}",
                place.compiler.name()
            );
        }
        assert_eq!(result.drawn.len(), 1);
        assert!(result.ending.is_complete);
    }
}
