//! Measures real programs, with every compiler here.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use clover_profile::{Memory, Node, Profile, Profiler, Read, What};
use clover_toolchain::build::{Outcome, Request, build};
use clover_toolchain::compiler::{Compiler, find_all};
use clover_toolchain::options::Options;
use clover_toolchain::wsl;

struct Built {
    compiler: Compiler,
    profiler: Profiler,
    program: PathBuf,
    code: PathBuf,
}

impl Built {
    fn run(&self, arguments: &[&str]) -> Option<Profile> {
        match self.read(arguments)? {
            Read::Time(profile) => Some(profile),
            Read::Memory(_) => panic!("nobody asked for its memory"),
        }
    }

    fn read(&self, arguments: &[&str]) -> Option<Read> {
        let variables = self.profiler.start().unwrap();
        let known = variables.iter().cloned().collect();
        let (program, first) = self.compiler.launch(&self.program, &known);
        let mut command = Command::new(program);
        command
            .args(first)
            .args(arguments)
            .envs(variables)
            .status()
            .unwrap();
        let is_own = |path: &Path| path.starts_with(&self.code);
        self.profiler.read(&is_own).unwrap()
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
    measured(What::Time, files, check);
}

fn measured(what: What, files: &[(&str, &str)], check: impl Fn(&Compiler, &Built)) {
    let included = std::env::var_os("CLOVER_TOOLCHAIN").unwrap_or_default();
    let mut tried = 0;
    for compiler in found(Path::new(&included), Path::new("")) {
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
        let profiler = Profiler::new(&compiler, &output, what).unwrap();
        let options = Options {
            profiler: (what == What::Time).then(|| profiler.object.clone()),
            memory: (what == What::Memory).then(|| profiler.object.clone()),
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
            other => panic!("{} can't build it: {other:#?}", compiler.name()),
        };
        tried += 1;
        let built = Built {
            compiler: compiler.clone(),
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

/// Compilers for the Mac leave out the lines of long stretches, such as unrolled loops.
#[cfg(target_os = "linux")]
#[test]
fn finds_long_stretches_without_lines() {
    let code = r#"
__attribute__((noinline)) static void busy(void) {
    for (int i = 0; i < 1500000; i++) {
        __asm__ volatile(".loc 1 0 0\n\t.rept 1000\n\tnop\n\t.endr");
    }
}

int main(void) {
    busy();
    return 0;
}
"#;
    with_every_compiler(&[("main.c", code)], |compiler, built| {
        let profile = built.run(&[]).unwrap();
        let all = format!("{}: {}", compiler.name(), shares(&profile));
        println!("{all}");
        let own = profile.functions.iter().filter(|it| it.library.is_none());
        let busy = own.clone().find(|it| it.name == "busy").expect(&all);
        assert!(profile.share(busy.own) > 0.9, "{all}");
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

/// Visual Studio has no pthread.h.
const THREADS: &str = r#"#ifdef _MSC_VER
#include <windows.h>
typedef HANDLE pthread_t;
typedef struct { void *(*work)(void *); void *kept; } Start;
static DWORD WINAPI begin(void *start) {
    Start *it = start;
    it->work(it->kept);
    return 0;
}
static void pthread_create(pthread_t *thread, void *kind, void *(*work)(void *), void *kept) {
    static Start all[4];
    static int count;
    (void)kind;
    all[count] = (Start){work, kept};
    *thread = CreateThread(NULL, 0, begin, &all[count++], 0, NULL);
}
static void pthread_join(pthread_t thread, void **result) {
    (void)result;
    WaitForSingleObject(thread, INFINITE);
}
#else
#include <pthread.h>
#endif
"#;

const ASKS: &str = r#"#include "threads.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
typedef struct { char *pixels; } Image;
__attribute__((noinline)) Image load(size_t size) {
    Image image = {malloc(size)};
    memset(image.pixels, 1, size);
    return image;
}
__attribute__((noinline)) static char *forgotten(void) {
    char *text = strdup("nobody gives this back");
    return text;
}
__attribute__((noinline)) static char *grown(void) {
    char *all = NULL;
    for (size_t size = 1; size <= 1000000; size *= 10)
        all = realloc(all, size);
    return all;
}
static void *many(void *kept) {
    void *volatile block;
    for (int i = 0; i < 50000; i++) {
        block = malloc(10 + i % 50);
        free(block);
    }
    return kept;
}
int main(int count, char **words) {
    Image first = load(3000000), second = load(2000000);
    free(first.pixels);
    free(second.pixels);
    char *all = grown();
    all[5] = 0;
    free(all);
    pthread_t threads[4];
    for (int i = 0; i < 4; i++)
        pthread_create(&threads[i], NULL, many, NULL);
    for (int i = 0; i < 4; i++)
        pthread_join(threads[i], NULL);
    char *text = forgotten();
    if (count > 1)
        abort();
    return text[0] == 'x';
}
"#;

fn memory(built: &Built, arguments: &[&str]) -> Memory {
    match built.read(arguments) {
        Some(Read::Memory(memory)) => *memory,
        _ => panic!("it asked for no memory"),
    }
}

fn bytes(profile: &Profile, name: &str) -> (u64, u64) {
    let found = profile.functions.iter().find(|it| it.name == name);
    found.map_or((0, 0), |it| (it.own, it.total))
}

#[test]
fn finds_who_asks_for_memory() {
    let files = [("main.c", ASKS), ("threads.h", THREADS)];
    measured(What::Memory, &files, |compiler, built| {
        for arguments in [&[][..], &["crash"]] {
            let found = memory(built, arguments);
            let peak = found.peak.profile.as_ref().unwrap();
            let all = found.all.profile.as_ref().unwrap();
            let left = found.left.profile.as_ref().unwrap();
            let often = found.often.as_ref().unwrap();
            let shown = format!("{} {}\n{found:#?}", compiler.name(), shares(peak));
            assert!(
                (5_000_000..5_100_000).contains(&found.peak.bytes),
                "{shown}"
            );
            assert_eq!(bytes(peak, "load"), (5_000_000, 5_000_000), "{shown}");
            assert_eq!(bytes(peak, "grown"), (0, 0), "{shown}");
            assert_eq!(bytes(all, "grown"), (1_111_111, 1_111_111), "{shown}");
            assert_eq!(bytes(left, "load"), (0, 0), "{shown}");
            assert_eq!(bytes(left, "forgotten").1, 23, "{shown}");
            assert_eq!(bytes(often, "many"), (200_000, 200_000), "{shown}");
            assert_eq!(bytes(often, "load"), (2, 2), "{shown}");
            assert_eq!(found.curve.iter().max(), Some(&found.peak.bytes), "{shown}");
            assert!(!found.is_full, "{shown}");
            let (path, line) = peak.functions[0].place.clone().unwrap();
            assert_eq!((path, line), (built.code.join("main.c"), 7), "{shown}");
        }
    });
}

#[test]
fn finds_memory_of_the_cpp_library() {
    let main = r#"#include <map>
#include <memory>
#include <string>
#include <vector>
struct Big { alignas(64) char bytes[6400]; };
__attribute__((noinline)) std::vector<std::string> lines(int count) {
    std::vector<std::string> all;
    for (int i = 0; i < count; i++)
        all.push_back(std::string(1000, 'x'));
    return all;
}
__attribute__((noinline)) std::map<int, int> tree(int count) {
    std::map<int, int> all;
    for (int i = 0; i < count; i++)
        all[i] = i;
    return all;
}
int main() {
    auto all = lines(1000);
    auto numbers = tree(5000);
    auto big = std::make_unique<Big>();
    return all[5].size() + numbers.size() + big->bytes[3] == 7;
}
"#;
    measured(What::Memory, &[("main.cpp", main)], |compiler, built| {
        let found = memory(built, &[]);
        let peak = found.peak.profile.as_ref().unwrap();
        let shown = format!("{} {}", compiler.name(), shares(peak));
        println!("{shown}");
        let (_, lines) = bytes(peak, "lines");
        assert!((1_000_000..1_100_000).contains(&lines), "{shown}");
        let (_, tree) = bytes(peak, "tree");
        assert!((150_000..400_000).contains(&tree), "{shown}");
        // Everything was given back, except what the library keeps for itself.
        let left = found.left.profile.as_ref();
        let of_main = left.map_or(0, |left| bytes(left, "main").1);
        assert_eq!(
            of_main,
            0,
            "{shown}\n{}",
            left.map_or(String::new(), shares)
        );
    });
}
