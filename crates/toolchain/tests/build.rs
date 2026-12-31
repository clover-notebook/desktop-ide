//! Builds real programs with the compilers of this computer.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use clover_toolchain::advice::Sample;
use clover_toolchain::build::{Outcome, Request, build};
use clover_toolchain::compiler::{Compiler, Family, find_all};
use clover_toolchain::diagnostics::Severity;
use clover_toolchain::language::Language;
use clover_toolchain::options::{CStandard, CppStandard, Options, Ready, Strictness};
use clover_toolchain::reports::{Reporter, Reports};
use clover_toolchain::wsl;

struct Project {
    folder: tempfile::TempDir,
    files: Vec<PathBuf>,
}

impl Project {
    fn new(files: &[(&str, &str)]) -> Self {
        // An accent and a space, as in many real folders.
        let folder = tempfile::Builder::new()
            .prefix("projet été ")
            .tempdir()
            .unwrap();
        let mut project = Self {
            folder,
            files: Vec::new(),
        };
        for (name, text) in files {
            project.write(name, text);
        }
        project
    }

    fn write(&mut self, name: &str, text: &str) {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        if !self.files.contains(&path) {
            self.files.push(path);
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        name.split('/')
            .fold(self.folder.path().join("code"), |path, part| {
                path.join(part)
            })
    }

    fn build(&self, compiler: &Compiler, main: &str, options: &Options) -> Outcome {
        build(&Request {
            compiler,
            options,
            main: &self.path(main),
            files: &self.files,
            folder: &self.path("."),
            output: &self
                .folder
                .path()
                .join("built")
                .join(format!("{:?} {}", compiler.family, compiler.boxed)),
            stop: &AtomicBool::new(false),
        })
        .unwrap()
    }

    fn sources(&self, outcome: &Outcome) -> Vec<String> {
        let Outcome::Built { sources, .. } = outcome else {
            panic!("not built: {outcome:#?}")
        };
        let root = self.folder.path().join("code");
        let name = |path: &PathBuf| {
            path.strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        };
        let mut names: Vec<_> = sources.iter().map(name).collect();
        names[1..].sort();
        names
    }
}

fn output(compiler: &Compiler, outcome: &Outcome) -> String {
    output_with(compiler, outcome, Vec::<(&str, &str)>::new())
}

fn output_with(
    compiler: &Compiler,
    outcome: &Outcome,
    environment: impl IntoIterator<Item = (impl Into<String>, impl Into<String>)>,
) -> String {
    let Outcome::Built { program, .. } = outcome else {
        panic!("not built: {outcome:#?}")
    };
    let mut path = compiler.library_folders();
    path.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
    let environment = environment.into_iter();
    let environment = environment
        .map(|(name, value)| (name.into(), value.into()))
        .collect();
    let (program, arguments) = compiler.launch(program, &environment);
    let run = Command::new(program)
        .args(arguments)
        .env("PATH", std::env::join_paths(path).unwrap())
        .envs(environment)
        .output()
        .unwrap();
    format!(
        "{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    )
    .replace('\r', "")
}

fn compilers() -> Vec<Compiler> {
    let included = std::env::var_os("CLOVER_TOOLCHAIN").unwrap_or_default();
    let safe_box = std::env::var_os("CLOVER_SAFE_BOX").unwrap_or_default();
    if std::env::var_os("CLOVER_WSL").is_some() {
        // These tests are about the compilers in WSL then.
        let found = wsl::find(&std::env::temp_dir().join("clover-wsl.json"));
        assert!(!found.is_empty(), "WSL has no compiler");
        return found;
    }
    let found = find_all(Path::new(&included), Path::new(&safe_box));
    assert!(
        safe_box.is_empty() || found.iter().any(|compiler| compiler.boxed),
        "the safe box doesn't answer"
    );
    assert!(!found.is_empty(), "the tests need clang or gcc");
    found
}

#[test]
fn finds_the_files_that_a_c_program_needs() {
    let mut project = Project::new(&[
        (
            "main.c",
            "#include <stdio.h>\n#include \"src/list.h\"\nint main(void) { printf(\"%d\\n\", total()); }\n",
        ),
        ("src/list.h", "int total(void);\n"),
        (
            "src/list.c",
            "#include \"list.h\"\nextern int start;\nint step(void);\nint total(void) { return start + step(); }\n",
        ),
        ("src/start.c", "int start = 40;\n"),
        ("src/step.c", "int step(void) { return 2; }\n"),
        ("old/list.c", "int total(void) { return -1; }\n"),
        (
            "other.c",
            "#include <stdio.h>\nint total(void);\nint main(void) { printf(\"other\"); }\n",
        ),
        ("broken.c", "int total(void) { return }\n"),
    ]);
    for compiler in compilers() {
        let outcome = project.build(&compiler, "main.c", &Options::default());
        assert_eq!(
            project.sources(&outcome),
            ["main.c", "src/list.c", "src/start.c", "src/step.c"]
        );
        assert_eq!(output(&compiler, &outcome), "42\n");
    }
    // Only what changed is compiled again, and nothing old is kept.
    project.write("src/step.c", "int step(void) { return 3; }\n");
    for compiler in compilers() {
        let outcome = project.build(&compiler, "main.c", &Options::default());
        assert_eq!(output(&compiler, &outcome), "43\n");
    }
}

#[test]
fn finds_the_files_that_a_cpp_program_needs() {
    let project = Project::new(&[
        (
            "main.cpp",
            "#include <iostream>\n#include \"circle.hpp\"\nint main() { shapes::Circle c{2}; std::cout << c.area() << plain() << '\\n'; }\n",
        ),
        (
            "circle.hpp",
            "#include <vector>\nnamespace shapes { class Circle { public: Circle(int r); virtual ~Circle(); int area() const; private: std::vector<int> r; }; }\nextern \"C\" int plain(void);\n",
        ),
        (
            "circle.cpp",
            "#include \"circle.hpp\"\nnamespace shapes { Circle::Circle(int r) : r{r} {} Circle::~Circle() = default; int Circle::area() const { return 3 * r[0]; } }\n",
        ),
        ("plain.c", "int plain(void) { return 7; }\n"),
        (
            "unrelated.cpp",
            "#include <vector>\nstd::vector<int> numbers() { return {}; }\n",
        ),
    ]);
    for compiler in compilers() {
        let outcome = project.build(&compiler, "main.cpp", &Options::default());
        assert_eq!(
            project.sources(&outcome),
            ["main.cpp", "circle.cpp", "plain.c"]
        );
        assert_eq!(output(&compiler, &outcome), "67\n");
    }
}

#[test]
fn global_objects_can_print_before_main() {
    // On a Mac, the C++ library is a part of the program and would start after it.
    let loud = |name: &str| {
        format!(
            "#include <iostream>\nstruct Loud {{ Loud() {{ std::cout << \"{name} \"; }} ~Loud() {{ std::cout << \"end\\n\"; }} }};\nstatic Loud loud;\n"
        )
    };
    let main = loud("start") + "int part();\nint main() { std::cout << part() << ' '; }\n";
    let part = "#include <iostream>\nstatic const bool ready = static_cast<bool>(std::cout << \"\");\nint part() { return ready; }\n";
    let project = Project::new(&[("main.cpp", &main), ("part.cpp", part)]);
    for compiler in compilers() {
        let outcome = project.build(&compiler, "main.cpp", &Options::default());
        assert_eq!(output(&compiler, &outcome), "start 1 end\n", "{compiler:?}");
    }
}

#[test]
fn says_what_is_wrong_and_where() {
    let project = Project::new(&[
        (
            "main.c",
            "int area(int);\nint main(void) {\n  return area(2);\n}\n",
        ),
        (
            "syntax.c",
            "int main(void) {\n  int unused;\n  return x;\n}\n",
        ),
        (
            "uses.c",
            "int helper(void);\nint main(void) { return helper(); }\n",
        ),
        ("helper.c", "int helper(void) { return y; }\n"),
    ]);
    let strict = Options {
        strictness: Strictness::Strict,
        ..Options::default()
    };
    for compiler in compilers() {
        let Outcome::Failed { problems, details } = project.build(&compiler, "main.c", &strict)
        else {
            panic!("it can't be built")
        };
        assert_eq!(
            problems[0].message,
            "\"area\" is used, but no file of this project defines it."
        );
        assert_eq!(
            (problems[0].file.clone(), problems[0].line),
            (project.path("main.c"), 3)
        );
        assert!(details.contains("area"));

        let Outcome::Failed { problems, .. } = project.build(&compiler, "syntax.c", &strict) else {
            panic!("it can't be built")
        };
        let error = problems
            .iter()
            .find(|problem| problem.severity == Severity::Error)
            .unwrap();
        assert_eq!((error.line, error.column), (3, 10));

        let Outcome::Failed { problems, .. } = project.build(&compiler, "uses.c", &strict) else {
            panic!("it can't be built")
        };
        assert_eq!(problems[0].file, project.path("helper.c"), "{problems:#?}");
    }
}

#[test]
fn remembers_warnings_of_files_it_does_not_compile_again() {
    let project = Project::new(&[("main.c", "int main(void) { int left; return 0; }\n")]);
    let options = Options {
        strictness: Strictness::Balanced,
        ..Options::default()
    };
    let compiler = &compilers()[0];
    // A file saved in the same moment is never trusted, so wait for the clock.
    std::thread::sleep(std::time::Duration::from_millis(50));
    let first = project.build(compiler, "main.c", &options);
    let second = project.build(compiler, "main.c", &options);
    assert_eq!(first, second);
    let Outcome::Built { warnings, .. } = second else {
        panic!("not built")
    };
    assert_eq!(warnings.len(), 1);
}

#[test]
fn offers_the_programs_that_use_a_file_without_main() {
    let project = Project::new(&[
        ("list.c", "int total(void) { return 1; }\n"),
        ("a.c", "int main(void) { return 0; }\n"),
        (
            "b.c",
            "int total(void);\nint main(void) { return total(); }\n",
        ),
        ("readme.md", "main total"),
    ]);
    let Outcome::NoMain { programs } =
        project.build(&compilers()[0], "list.c", &Options::default())
    else {
        panic!("it has no main")
    };
    // The other one has nothing to do with it.
    assert_eq!(programs, [project.path("b.c")]);
}

#[test]
fn uses_libraries_and_the_main_of_one() {
    let project = Project::new(&[
        (
            "checks.c",
            "#include <answers.h>\nint check(void) { return answer(LEVEL); }\n",
        ),
        // The program that is tested has a main of its own.
        ("app.c", "int main(void) { return 0; }\n"),
        ("helper.c", "int help(void) { return 0; }\n"),
        (
            "helped.c",
            "int help(void);\nint main(void) { return help(); }\n",
        ),
    ]);
    let library = project.folder.path().join("library");
    fs::create_dir_all(library.join("include")).unwrap();
    let header = "static int unused;\nint answer(int level);\n";
    fs::write(library.join("include/answers.h"), header).unwrap();
    let source = library.join("answers.c");
    let code = "#include <stdio.h>\nint check(void);\nint answer(int level) { return level * 6; }\nint main(void) { printf(\"%d\\n\", check()); return 0; }\n";
    fs::write(&source, code).unwrap();
    for compiler in compilers() {
        let object = library.join(format!("{:?} {}.o", compiler.family, compiler.boxed));
        let mut command = compiler.command(Language::C);
        command.arg("-c").arg(&source).arg("-o").arg(&object);
        let (mut command, _) = wsl::wrap(command);
        assert!(command.status().unwrap().success());
        let mut options = Options {
            ready: vec![Ready {
                include: vec![library.join("include")],
                defines: vec!["LEVEL=7".into()],
                archive: Some(object),
                links: Vec::new(),
                has_main: true,
                version: String::new(),
            }],
            ..Options::default()
        };
        let outcome = project.build(&compiler, "checks.c", &options);
        assert_eq!(output(&compiler, &outcome), "42\n");
        // Its header has a mistake that only its makers can correct.
        assert!(matches!(outcome, Outcome::Built { warnings, .. } if warnings.is_empty()));
        let outcome = project.build(&compiler, "helper.c", &options);
        assert!(matches!(outcome, Outcome::NoMain { .. }));

        options.ready[0].has_main = false;
        let outcome = project.build(&compiler, "checks.c", &options);
        assert!(matches!(outcome, Outcome::NoMain { .. }));
    }
}

#[test]
fn builds_every_standard() {
    let project = Project::new(&[
        (
            "main.c",
            "#include <stdio.h>\nint main(void) { printf(\"%ld\", __STDC_VERSION__ + 0L); return 0; }\n",
        ),
        (
            "main.cpp",
            "#include <cstdio>\nint main() { std::printf(\"%ld\", __cplusplus); return 0; }\n",
        ),
    ]);
    let all = compilers();
    // The best one, and the safe box.
    for compiler in all
        .iter()
        .take(1)
        .chain(all.iter().skip(1).filter(|one| one.boxed))
    {
        for &c_standard in CStandard::ALL {
            // C90 has no version number, which is an error only there.
            if c_standard.id().ends_with("90") {
                continue;
            }
            let outcome = project.build(
                compiler,
                "main.c",
                &Options {
                    c_standard,
                    ..Options::default()
                },
            );
            let version: u32 = output(compiler, &outcome).parse().unwrap();
            let year: u32 = c_standard.id()[c_standard.id().len() - 2..]
                .parse()
                .unwrap();
            let expected = if year == 99 {
                199_901..199_902
            } else {
                (2000 + year) * 100..(2001 + year) * 100
            };
            // Compilers used a provisional number for C23.
            assert!(
                expected.contains(&version) || (year == 23 && version > 201_710),
                "{c_standard:?}: {version}"
            );
        }
        let mut versions = Vec::new();
        for &cpp_standard in &CppStandard::ALL[..7] {
            let outcome = project.build(
                compiler,
                "main.cpp",
                &Options {
                    cpp_standard,
                    ..Options::default()
                },
            );
            versions.push(output(compiler, &outcome).parse::<u32>().unwrap());
        }
        assert!(
            versions.is_sorted_by(|newer, older| newer > older),
            "{versions:?}"
        );
    }
}

#[test]
fn checks_run_programs_of_several_files() {
    let project = Project::new(&[
        ("lamp.h", "#pragma once\nconst char *name(int number);\n"),
        (
            "lamp.c",
            "#include \"lamp.h\"\nint asked;\nconst char *name(int number) { asked++; return number ? \"red\" : \"green\"; }\n",
        ),
        (
            "main.c",
            "#include <stdio.h>\n#include \"lamp.h\"\nint lamps = 1;\nint main(void) { puts(name(lamps)); return 0; }\n",
        ),
    ]);
    let options = Options {
        checks: true,
        ..Options::default()
    };
    for compiler in compilers() {
        let outcome = project.build(&compiler, "main.c", &options);
        // Some systems install the compiler without its checks.
        if let Outcome::Failed { problems, .. } = &outcome
            && problems[0].message.contains("without its checks")
            && !compiler.included
        {
            continue;
        }
        assert_eq!(project.sources(&outcome), ["main.c", "lamp.c"]);
        assert_eq!(output(&compiler, &outcome), "red\n");
    }
}

/// Programs with one mistake each, its line, and words that explain it.
const MISTAKES: [(&str, u32, &str); 8] = [
    (
        "#include <stdlib.h>\nint main(int count, char **names) {\n  int *a = malloc(4);\n  a[count] = 1;\n  free(a);\n  return 0;\n}\n",
        4,
        "writes memory after the end of a block of 4 bytes",
    ),
    (
        "#include <stdlib.h>\nstatic void drop(int *a) {\n  free(a);\n}\nint main(int count, char **names) {\n  int *a = malloc(16);\n  a[0] = count;\n  drop(a);\n  return a[0];\n}\n",
        9,
        "reads memory that was freed before",
    ),
    (
        "#include <stdlib.h>\nint main(int count, char **names) {\n  char *volatile a = malloc(16);\n  free(a);\n  if (count) free(a);\n  return 0;\n}\n",
        5,
        "frees memory that was freed before",
    ),
    (
        "#include <string.h>\nint main(int count, char **names) {\n  char name[4];\n  const char *volatile text = \"much too long\";\n  strcpy(name, text);\n  return name[0] == count;\n}\n",
        5,
        "after the end of a local variable",
    ),
    (
        "int main(int count, char **names) {\n  int most = 2147483647;\n  most += count;\n  return most == 3;\n}\n",
        3,
        "integer overflow",
    ),
    (
        "int main(int count, char **names) {\n  int *none = 0;\n  if (count > 5) none = &count;\n  return *none;\n}\n",
        4,
        "null pointer",
    ),
    (
        "int table[4];\nint main(int count, char **names) {\n  int *volatile first = table;\n  return first[count + 3];\n}\n",
        4,
        "after the end of table",
    ),
    (
        "int main(int count, char **names) {\n  return 7 / (count - 1);\n}\n",
        2,
        "zero",
    ),
];

/// Runs a program with checks, and reads what they found in this project.
fn reports(
    compiler: &Compiler,
    project: &Project,
    outcome: &Outcome,
    options: &Options,
) -> Reports {
    assert!(options.has_reports(compiler));
    let Outcome::Built { program, .. } = outcome else {
        panic!("not built: {outcome:#?}")
    };
    let known = options.environment(compiler);
    let reporter = Reporter::new(compiler, program.parent().unwrap());
    let find = |name: &str| {
        let known = known.iter().find(|(other, _)| *other == name);
        known.map(|(_, value)| value.to_string())
    };
    let more = reporter.start(find).unwrap();
    let said = output_with(compiler, outcome, more);
    let own = |path: &Path| {
        let path = project.path(path.file_name()?.to_str()?);
        path.is_file().then_some(path)
    };
    reporter.read(&said, &own).unwrap()
}

#[test]
fn checks_explain_mistakes_at_their_lines() {
    let options = Options {
        checks: true,
        ..Options::default()
    };
    let mut caught = 0;
    for compiler in compilers() {
        if !options.has_reports(&compiler) {
            continue;
        }
        for (source, line, words) in MISTAKES {
            let project = Project::new(&[("main.c", source)]);
            let outcome = project.build(&compiler, "main.c", &options);
            // Some systems install the compiler without its checks.
            if let Outcome::Failed { problems, .. } = &outcome
                && !compiler.included
            {
                let first = &problems[0].message;
                assert!(first.contains("without its checks"), "{problems:?}");
                continue;
            }
            let found = reports(&compiler, &project, &outcome, &options);
            let first = found.problems.first();
            let is_right = first.is_some_and(|it| it.line == line && it.message.contains(words));
            assert!(
                is_right,
                "{}: {words}, line {line}\n{found:#?}",
                compiler.name()
            );
            caught += 1;
        }
    }
    assert!(
        caught > 0 || cfg!(windows),
        "no compiler of this computer has the checks"
    );
}

#[test]
fn checks_find_races_between_threads() {
    let source = "#include <pthread.h>\nint total;\nvoid *work(void *none) {\n  for (int i = 0; i < 1000; i++)\n    total++;\n  return none;\n}\nint main(void) {\n  pthread_t one, two;\n  pthread_create(&one, 0, work, 0);\n  pthread_create(&two, 0, work, 0);\n  pthread_join(one, 0);\n  pthread_join(two, 0);\n  return 0;\n}\n";
    let options = Options {
        races: true,
        ..Options::default()
    };
    for compiler in compilers() {
        if Options::problem_with_races(&compiler).is_some() {
            continue;
        }
        let project = Project::new(&[("main.c", source)]);
        let outcome = project.build(&compiler, "main.c", &options);
        if matches!(outcome, Outcome::Failed { .. }) && !compiler.included {
            continue;
        }
        let found = reports(&compiler, &project, &outcome, &options);
        // Some kernels place programs where the check can't work.
        if found.text.contains("unexpected memory mapping") {
            continue;
        }
        let first = found.problems.first();
        let is_right = first.is_some_and(|it| it.line == 5 && it.message.contains("Two threads"));
        assert!(is_right, "{}: {found:#?}", compiler.name());
    }
}

#[test]
fn the_safe_box_stops_mistakes_and_keeps_programs_in_their_folder() {
    let Some(safe_box) = compilers().into_iter().find(|compiler| compiler.boxed) else {
        return;
    };
    let project = Project::new(&[
        (
            "sum.c",
            "#include <stdio.h>\nint main(int count, char **names) {\n  int most = 2147483647;\n  puts(\"before\");\n  most += count;\n  return most;\n}\n",
        ),
        (
            "main.cpp",
            "#include <fstream>\n#include <iostream>\n#include <stdexcept>\nint main() {\n  std::cout << std::ifstream(\"/etc/hosts\").is_open() << std::ifstream(\"C:/Windows/win.ini\").is_open()\n            << std::ifstream(__FILE__).is_open() << std::endl;\n  throw std::runtime_error(\"nobody catches it\");\n}\n",
        ),
    ]);
    let checked = Options {
        checks: true,
        ..Options::default()
    };
    let text = output(&safe_box, &project.build(&safe_box, "sum.c", &checked));
    assert!(text.starts_with("before\n"), "{text}");
    assert!(text.contains("sum.c:5 in main"), "{text}");

    let outcome = project.build(&safe_box, "main.cpp", &Options::default());
    let text = output(&safe_box, &outcome);
    assert!(text.starts_with("000\n"), "{text}");
    assert!(text.contains("what():  nobody catches it"), "{text}");
}

#[test]
fn a_weak_function_is_used_until_a_program_has_its_own() {
    let library = "int first(void) { return 0; }\n\
                   __attribute__((weak)) int size(void) { return 1; }\n\
                   __attribute__((weak)) int color(void) { return 2; }\n\
                   int both(void) { return size() * 10 + color(); }\n";
    let main = "#include <stdio.h>\nint size(void);\nint color(void);\nint both(void);\n\
                int main(void) { printf(\"%d %d %d\", size(), color(), both()); }\n";
    let own = "int size(void) { return 7; }\n";
    let project = Project::new(&[
        ("main.c", main),
        ("own.c", &format!("{main}{own}")),
        ("library.c", library),
    ]);
    for compiler in compilers() {
        let outcome = project.build(&compiler, "main.c", &Options::default());
        assert_eq!(output(&compiler, &outcome), "1 2 12");
        let outcome = project.build(&compiler, "own.c", &Options::default());
        assert_eq!(output(&compiler, &outcome), "7 2 72");
    }
}

#[test]
fn large_libraries_of_cpp_are_read_quickly() {
    let main = "#include <cstdio>\n#include <utility>\n\
                template <std::size_t N> int part() { return int(N) % 2; }\n\
                template <std::size_t... N> int sum(std::index_sequence<N...>) {\n\
                    int all[] = {part<N>()...};\n    int sum = 0;\n\
                    for (int one : all) sum += one;\n    return sum;\n}\n\
                int main() { std::printf(\"%d\", sum(std::make_index_sequence<3000>())); }\n";
    let project = Project::new(&[("main.cpp", main)]);
    for compiler in compilers() {
        let start = Instant::now();
        let outcome = project.build(&compiler, "main.cpp", &Options::default());
        let time = start.elapsed();
        assert_eq!(output(&compiler, &outcome), "1500");
        assert!(
            time < Duration::from_secs(60),
            "{}: {time:?}",
            compiler.name()
        );
    }
}

#[test]
fn takes_files_that_nothing_asks_for_if_a_build_tool_has_them() {
    let main = "#include <cstdio>\nint tests = 0;\nint main() { std::printf(\"%d\", tests); }\n";
    let test = "extern int tests;\nstatic int added = ++tests;\n";
    let project = Project::new(&[("main.cpp", main), ("a.cpp", test), ("b.cpp", test)]);
    for compiler in compilers() {
        let alone = project.build(&compiler, "main.cpp", &Options::default());
        assert_eq!(output(&compiler, &alone), "0");
        let options = Options {
            parts: ["main.cpp", "a.cpp", "b.cpp"]
                .map(|it| project.path(it))
                .to_vec(),
            ..Options::default()
        };
        let whole = project.build(&compiler, "main.cpp", &options);
        assert_eq!(output(&compiler, &whole), "2");
    }
}

#[test]
fn a_wrong_option_is_explained() {
    let project = Project::new(&[("main.c", "int main(void) { return 0; }\n")]);
    let options = Options {
        extra: vec!["-std=nothing".into()],
        ..Options::default()
    };
    let Outcome::Failed { problems, .. } = project.build(&compilers()[0], "main.c", &options)
    else {
        panic!("it can't be built")
    };
    assert!(problems[0].message.contains("nothing"), "{problems:?}");
}

#[test]
fn has_functions_of_the_system_in_every_standard() {
    let project = Project::new(&[(
        "main.c",
        "#define _USE_MATH_DEFINES\n#include <math.h>\n#include <string.h>\n#include <stdio.h>\n#include <unistd.h>\nint main(void) {\n  usleep(1);\n  printf(\"%.2f %s\", M_PI, strdup(\"ok\"));\n  return 0;\n}\n",
    )]);
    for compiler in compilers() {
        if compiler.visual_studio.is_some() {
            // Its library has no unistd.h.
            continue;
        }
        let outcome = project.build(&compiler, "main.c", &Options::default());
        assert!(
            matches!(&outcome, Outcome::Built { warnings, .. } if warnings.is_empty()),
            "{outcome:#?}"
        );
        assert_eq!(output(&compiler, &outcome), "3.14 ok");
    }
}

/// The setup window shows these messages, so they have to be true.
#[test]
fn the_examples_get_exactly_the_warnings_that_the_app_shows() {
    let compilers = compilers();
    let Some(clang) = compilers.iter().find(|one| one.family == Family::Clang) else {
        return;
    };
    for (language, name) in [(Language::C, "main.c"), (Language::Cpp, "main.cpp")] {
        let sample = Sample::of(language);
        let code = format!("{}\n", sample.code);
        let project = Project::new(&[(name, &code)]);
        for &strictness in Strictness::ALL {
            let options = Options {
                strictness,
                ..Options::default()
            };
            let Outcome::Built { warnings, .. } = project.build(clang, name, &options) else {
                panic!("{name} doesn't build");
            };
            let mut found: Vec<_> = warnings
                .iter()
                .map(|one| (one.line, one.message.as_str()))
                .collect();
            let mut shown: Vec<_> = sample
                .findings(strictness)
                .map(|one| (one.line as _, one.message))
                .collect();
            found.sort_unstable();
            shown.sort_unstable();
            assert_eq!(found, shown, "{name}, {strictness:?}");
        }
    }
}

/// GitHub's Windows has Visual Studio. The other tests here use it too, as one more compiler.
#[cfg(windows)]
#[test]
fn uses_what_visual_studio_brings() {
    let compiler = compilers()
        .into_iter()
        .find(|it| it.visual_studio.is_some());
    let Some(compiler) = compiler else {
        let is_needed =
            std::env::var_os("CI").is_some() && std::env::var_os("CLOVER_WSL").is_none();
        assert!(!is_needed, "Visual Studio is missing");
        return;
    };
    println!("{}", compiler.name());
    let project = Project::new(&[
        (
            "main.cpp",
            "#include <windows.h>\n#include <print>\n#include <vector>\n#include \"area.h\"\n\
             #ifndef _MSC_VER\n#error \"not like Visual Studio\"\n#endif\n\
             int main() {\n    std::vector<int> all{1, 2};\n    \
             std::println(\"{} {}\", all.size(), shape::area(3));\n}\n",
        ),
        ("area.h", "namespace shape { int area(int side); }\n"),
        (
            "area.cpp",
            "#include \"area.h\"\nint shape::area(int side) { return side * side; }\n",
        ),
        (
            "window.c",
            "#include <windows.h>\n#include <stdio.h>\n\
             int main(void) { return GetConsoleWindow() != NULL; }\n",
        ),
        (
            "alone.cpp",
            "namespace shape { double width(int); }\n\
             int main() {\n    return static_cast<int>(shape::width(2));\n}\n",
        ),
    ]);
    let options = Options::default();
    let built = project.build(&compiler, "main.cpp", &options);
    assert_eq!(project.sources(&built), ["main.cpp", "area.cpp"]);
    assert_eq!(output(&compiler, &built).trim(), "2 9");

    let windowed = Options {
        windowed: true,
        ..Options::default()
    };
    let built = project.build(&compiler, "window.c", &windowed);
    assert!(matches!(built, Outcome::Built { .. }), "{built:#?}");

    let built = project.build(&compiler, "alone.cpp", &options);
    let Outcome::Failed { problems, .. } = built else {
        panic!("{built:#?}")
    };
    assert_eq!((problems.len(), problems[0].line), (1, 3), "{problems:#?}");
    assert!(
        problems[0].message.contains("shape::width"),
        "{problems:#?}"
    );
}
