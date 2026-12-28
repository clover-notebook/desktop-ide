//! Measures real programs, with every compiler here.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use clover_profile::{Node, Profile, Profiler};
use clover_toolchain::build::{Outcome, Request, build};
use clover_toolchain::compiler::{Compiler, find_all};
use clover_toolchain::options::Options;

struct Built {
    profiler: Profiler,
    program: PathBuf,
    code: PathBuf,
}

impl Built {
    fn run(&self, arguments: &[&str]) -> Option<Profile> {
        let variables = self.profiler.start().unwrap();
        let mut command = Command::new(&self.program);
        command.args(arguments).envs(variables).status().unwrap();
        let is_own = |path: &Path| path.starts_with(&self.code);
        self.profiler.read(&is_own).unwrap()
    }
}

fn with_every_compiler(files: &[(&str, &str)], check: impl Fn(&Compiler, &Built)) {
    let included = std::env::var_os("CLOVER_TOOLCHAIN").unwrap_or_default();
    let mut tried = 0;
    for compiler in find_all(Path::new(&included), Path::new("")) {
        // An accent and a space, as in many real folders.
        let folder = tempfile::Builder::new()
            .prefix("mesure été ")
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
        let profiler = Profiler::new(&compiler, &output).unwrap();
        let options = Options {
            profiler: Some(profiler.object.clone()),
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
        let Outcome::Built { program, .. } = outcome.unwrap() else {
            panic!("{} can't build it", compiler.name());
        };
        tried += 1;
        let built = Built {
            profiler,
            program,
            code,
        };
        check(&compiler, &built);
    }
    assert!(tried > 0, "there is no compiler here");
}

fn shares(profile: &Profile) -> String {
    let functions = profile.functions.iter().map(|function| {
        let share = |samples| (profile.share(samples) * 100.0).round();
        let (own, total) = (share(function.own), share(function.total));
        format!(
            "{own}% {total}% {} {:?} {:?}\n",
            function.name, function.library, function.place
        )
    });
    let looks = profile.looks;
    format!(
        "{looks} looks, {:?}\n{}",
        profile.worked,
        functions.collect::<String>()
    )
}

/// The names from `main` on, always to the function with the most time.
fn longest(profile: &Profile) -> Vec<&str> {
    let mut names = Vec::new();
    let mut node: &Node = &profile.root;
    while let Some(first) = node.children.first() {
        names.push(profile.functions[first.function].name.as_str());
        node = first;
    }
    names
}

/// Both functions work in turns, because a busy computer can become three times slower in
/// between, and then the later one would take the larger share.
const MAIN: &str = r#"#include <stdio.h>
#include <stdlib.h>
#include <string.h>
double heavy(long steps);
__attribute__((noinline)) static double light(long steps) {
    return heavy(steps) + 1;
}
static int compare(const void *a, const void *b) {
    return *(const int *)a - *(const int *)b;
}
__attribute__((noinline)) static int sorted(int count) {
    int *all = malloc(count * sizeof *all);
    unsigned next = 1;
    for (int i = 0; i < count; i++)
        all[i] = (next = next * 1103515245u + 12345u) >> 8;
    qsort(all, count, sizeof *all, compare);
    int first = all[0];
    free(all);
    return first;
}
int main(int count, char **words) {
    double sum = 0; for (int i = 0; i < 40; i++) sum += heavy(7500000) + light(2500000);
    printf("%f %d\n", sum, sorted(count > 1 ? 3000000 : 1000));
    if (count > 1 && !strcmp(words[1], "crash"))
        abort();
    return 0;
}
"#;
const HEAVY: &str = r#"double heavy(long steps) {
    double sum = 0;
    for (long i = 1; i < steps; i++)
        sum += 1.0 / i;
    return sum;
}
"#;

#[test]
fn finds_where_the_time_goes() {
    let files = [("main.c", MAIN), ("heavy.c", HEAVY)];
    with_every_compiler(&files, |compiler, built| {
        let profile = built.run(&[]).unwrap();
        let all = format!("{}: {}", compiler.name(), shares(&profile));
        println!("{all}");
        let of = |name: &str| {
            let function = profile.functions.iter().find(|it| it.name == name);
            function.unwrap_or_else(|| panic!("no {name}\n{all}"))
        };
        assert!(profile.looks > 30, "{all}");
        assert_eq!(profile.functions[0].name, "heavy", "{all}");
        assert!(profile.share(of("heavy").own) > 0.9, "{all}");
        assert!(profile.share(of("main").total) > 0.95, "{all}");
        let light = profile.share(of("light").total);
        assert!((0.15..0.35).contains(&light), "{all}");
        assert_eq!(longest(&profile), ["main", "heavy"], "{all}");
        let (path, line) = of("heavy").place.clone().unwrap();
        assert_eq!(path, built.code.join("heavy.c"));
        assert!((3..=4).contains(&line), "{all}");
        let lines = &profile.lines[&built.code.join("main.c")];
        assert!(profile.share(lines[&22]) > 0.9, "{all}");
    });
}

#[test]
fn keeps_what_a_crashed_program_did() {
    let files = [("main.c", MAIN), ("heavy.c", HEAVY)];
    with_every_compiler(&files, |compiler, built| {
        let profile = built.run(&["crash"]).unwrap();
        let all = format!("{}: {}", compiler.name(), shares(&profile));
        println!("{all}");
        // The library calls this one, and it is still found below the one that asked.
        let index = |name: &str| profile.functions.iter().position(|it| it.name == name);
        let (sorted, compare) = (index("sorted").unwrap(), index("compare"));
        let main = &profile.root.children[0];
        let sorted = main.children.iter().find(|it| it.function == sorted);
        let sorted = sorted.unwrap_or_else(|| panic!("{all}"));
        assert!(profile.share(sorted.total) > 0.1, "{all}");
        let sort = &sorted.children[0];
        let library = &profile.functions[sort.function];
        assert!(library.library.is_some(), "{all}");
        assert!(
            sort.children.iter().any(|it| Some(it.function) == compare),
            "{all}"
        );
    });
}

#[test]
fn knows_templates_threads_and_the_library() {
    let main = r#"#include <algorithm>
#include <cmath>
#include <string>
#include <thread>
#include <vector>
template <class T>
__attribute__((noinline)) T total(const std::vector<T> &all) {
    T sum = 0;
    for (int round = 0; round < 400; round++)
        for (T one : all) sum += one / (round + 1);
    return sum;
}
struct Work {
    double result = 0;
    __attribute__((noinline)) void operator()() {
        for (int i = 1; i < 30000000; i++) result += std::sqrt(static_cast<double>(i));
    }
};
int main() {
    std::vector<double> many(400000, 1.5);
    std::vector<float> few(400000, 1.5f);
    Work work;
    std::thread other(std::ref(work));
    double sum = total(many) + total(few);
    other.join();
    std::vector<std::string> words;
    for (int i = 0; i < 400000; i++) words.push_back(std::to_string(i * 7919LL % 400000) + " and more letters");
    std::sort(words.begin(), words.end());
    return sum + work.result > 0 && !words.empty() ? 0 : 1;
}
"#;
    with_every_compiler(&[("main.cpp", main)], |compiler, built| {
        let profile = built.run(&[]).unwrap();
        let all = format!("{}: {}", compiler.name(), shares(&profile));
        println!("{all}");
        let of = |name: &str| profile.functions.iter().find(|it| it.name == name);
        assert!(profile.share(of("total").unwrap().own) > 0.1, "{all}");
        let work = of("Work::operator()").unwrap_or_else(|| panic!("{all}"));
        assert!(profile.share(work.own) > 0.02, "{all}");
        let main = of("main").unwrap_or_else(|| panic!("{all}"));
        assert!(profile.share(main.total) > 0.5, "{all}");
        // The thread doesn't start in `main`.
        let starts = profile.root.children.iter();
        let starts: Vec<_> = starts
            .map(|it| &profile.functions[it.function].name)
            .collect();
        assert!(starts.contains(&&"Work::operator()".to_owned()), "{all}");
    });
}

#[test]
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn names_what_a_library_keeps_secret() {
    let code = "#include <math.h>\n#include <stdio.h>\n#include <time.h>\n\
        int main(void) {\n\
        double all = 0;\n\
        for (int i = 1; clock() < CLOCKS_PER_SEC / 3; i++)\n\
        for (int k = 1; k < 9999; k++) all += pow(i + k, 0.37);\n\
        printf(\"%f\\n\", all);\n\
        }\n";
    with_every_compiler(&[("main.c", code)], |_, built| {
        let profile = built.run(&[]).expect("it ran for long enough");
        let all = shares(&profile);
        let pow = profile.functions.iter().find(|it| it.name == "pow");
        assert!(profile.share(pow.expect(&all).own) > 0.5, "{all}");
    });
}
