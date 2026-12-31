//! What people choose about a build, in our words, and the compiler options
//! that they stand for.

use std::env;
use std::iter;
use std::path::{Path, PathBuf};

use clover_words::t;
use serde::{Deserialize, Serialize};

use crate::compiler::{Compiler, Family};
use crate::headers;
use crate::language::Language;

/// Tells `plot.h`, `picture.h` and `sound.h` that the app shows what a program draws.
pub const IN_APP: &str = "CLOVER_NOTEBOOK";

macro_rules! choices {
    ($(#[$note:meta])* $name:ident { $($(#[$default:tt])? $variant:ident = $id:literal, $label:literal;)+ }) => {
        $(#[$note])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum $name { $($(#[$default])? #[serde(rename = $id)] $variant,)+ }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant,)+];
            pub fn id(self) -> &'static str {
                match self { $(Self::$variant => $id,)+ }
            }
            pub fn label(self) -> &'static str {
                match self { $(Self::$variant => t($label),)+ }
            }
        }
    };
}

choices! {
    CStandard {
        C23 = "c23", "C23";
        #[default] C17 = "c17", "C17";
        C11 = "c11", "C11";
        C99 = "c99", "C99";
        C90 = "c90", "C90";
        Gnu23 = "gnu23", "GNU C23";
        Gnu17 = "gnu17", "GNU C17";
        Gnu11 = "gnu11", "GNU C11";
        Gnu99 = "gnu99", "GNU C99";
        Gnu90 = "gnu90", "GNU C90";
    }
}
choices! {
    CppStandard {
        Cpp26 = "c++26", "C++26";
        #[default] Cpp23 = "c++23", "C++23";
        Cpp20 = "c++20", "C++20";
        Cpp17 = "c++17", "C++17";
        Cpp14 = "c++14", "C++14";
        Cpp11 = "c++11", "C++11";
        Cpp03 = "c++03", "C++03";
        Cpp98 = "c++98", "C++98";
        Gnu26 = "gnu++26", "GNU C++26";
        Gnu23 = "gnu++23", "GNU C++23";
        Gnu20 = "gnu++20", "GNU C++20";
        Gnu17 = "gnu++17", "GNU C++17";
        Gnu14 = "gnu++14", "GNU C++14";
        Gnu11 = "gnu++11", "GNU C++11";
        Gnu03 = "gnu++03", "GNU C++03";
        Gnu98 = "gnu++98", "GNU C++98";
    }
}
choices! {
    /// How many warnings the compiler gives, as in the web IDE, so that nobody
    /// has to know its options to choose.
    Strictness {
        #[default] Relaxed = "relaxed", "Relaxed";
        Balanced = "balanced", "Balanced";
        Strict = "strict", "Strict";
        Expert = "expert", "Expert";
    }
}
choices! {
    Optimization {
        #[default] None = "0", "None, best for finding mistakes";
        Some = "1", "Some";
        Fast = "2", "Fast";
        Fastest = "3", "Fastest";
        Small = "s", "Small file";
    }
}

impl Strictness {
    pub fn detail(self) -> &'static str {
        match self {
            Self::Relaxed => t("Only likely mistakes, much like VS Code."),
            Self::Balanced => t("Also leftovers, such as unused variables."),
            Self::Strict => t("Also risky comparisons and unused parameters."),
            Self::Expert => t("Also every conversion that can lose a value."),
        }
    }

    pub fn flags(self) -> &'static [&'static str] {
        match self {
            // GCC only reports these two when it is asked to. Clang always does.
            Self::Relaxed => &["-Wno-switch", "-Wno-dangling-else"],
            Self::Balanced => &["-Wall"],
            Self::Strict => &["-Wall", "-Wextra"],
            Self::Expert => &["-Wall", "-Wextra", "-Wpedantic", "-Wconversion", "-Wshadow"],
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub c_standard: CStandard,
    pub cpp_standard: CppStandard,
    pub strictness: Strictness,
    pub optimization: Optimization,
    /// Stop at the first mistake with memory or arithmetic.
    pub checks: bool,
    /// Look for threads that get in each other's way. It can't go with other checks.
    #[serde(skip)]
    pub races: bool,
    /// Folders for `#include`, and values for `#define`, as people write them.
    pub include_folders: Vec<String>,
    pub defines: Vec<String>,
    /// Names for the linker, such as `sqlite3`.
    pub libraries: Vec<String>,
    /// Anything else, one option each.
    pub extra: Vec<String>,
    /// The debugger will look at it. A build has this for one run, so no file
    /// keeps it.
    #[serde(skip)]
    pub debugged: bool,
    /// Count how often each line runs, for one run too. See `crates/coverage`.
    #[serde(skip)]
    pub coverage: bool,
    /// Look which functions are running, for one run too. This is what `crates/profile`
    /// links into the program for it.
    #[serde(skip)]
    pub profiler: Option<PathBuf>,
    /// The same for who asks for memory and who gives it back.
    #[serde(skip)]
    pub memory: Option<PathBuf>,
    /// It is for other people: fast, and without the names and lines of the debugger, which
    /// make it large and name the folders of this computer.
    #[serde(skip)]
    pub shared: bool,
    /// It opens a window of its own. Windows would show a terminal behind it.
    #[serde(skip)]
    pub windowed: bool,
    /// Note which memory the program asks for, also for one run. This is what
    /// `crates/debug` links into the program for it.
    #[serde(skip)]
    pub heap: Option<PathBuf>,
    /// Lets `plot.h`, `picture.h` and `sound.h` draw in the app instead of saving a web
    /// page. This is what `crates/cells` links into the program for it.
    #[serde(skip)]
    pub drawings: Option<PathBuf>,
    /// Say which lines run at each moment. This is what `crates/profile` links into the
    /// program for it.
    #[serde(skip)]
    pub glow: Option<PathBuf>,
    /// Source files that belong to the program although nothing asks for them, such as
    /// tests that register themselves. Only a build tool knows them.
    #[serde(skip)]
    pub parts: Vec<PathBuf>,
    /// The libraries of the project. Its file has their names, not these places.
    #[serde(skip)]
    pub ready: Vec<Ready>,
}

/// A library that programs can use, see `crates/libraries`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ready {
    pub include: Vec<PathBuf>,
    pub defines: Vec<String>,
    /// Nothing for a library that is only headers.
    pub archive: Option<PathBuf>,
    /// Options for the linker.
    pub links: Vec<String>,
    /// It brings a `main` for programs without one, such as tests.
    pub has_main: bool,
    /// Another one means that its files changed, so programs with it are compiled again.
    pub version: String,
}

/// The functions for memory that `heap.c` in `crates/debug` has its own version of, and on
/// Windows also `memory.c` in `crates/profile`.
const WATCHED: [&str; 5] = ["malloc", "calloc", "realloc", "free", "strdup"];
/// On Windows these are missing, or a part of the program.
const WATCHED_ELSEWHERE: [&str; 8] = [
    "strndup",
    "aligned_alloc",
    "_Znwm",
    "_Znam",
    "_ZdlPv",
    "_ZdaPv",
    "_ZdlPvm",
    "_ZdaPvm",
];

/// On Windows, only the linker can put something in front of the functions of the system.
fn linked_for_memory(compiler: &Compiler, memory: &Path) -> Vec<String> {
    let names = WATCHED.iter().filter(|_| compiler.for_windows);
    let names = names.map(|name| format!("-Wl,--wrap={name}"));
    iter::once(memory.display().to_string())
        .chain(names)
        .collect()
}

impl Options {
    /// The options for one source file, without its name.
    pub fn compile_flags(&self, compiler: &Compiler, language: Language) -> Vec<String> {
        let standard = match language {
            Language::C => self.c_standard.id(),
            Language::Cpp => self.cpp_standard.id(),
        };
        // In optimized code, lines run in another order and variables are gone.
        let optimization = if self.debugged || self.coverage || self.glow.is_some() {
            Optimization::None
        } else if (self.shared || self.profiler.is_some())
            && self.optimization == Optimization::None
        {
            // Where slow code spends its time says little about the fast one.
            Optimization::Fast
        } else {
            self.optimization
        };
        let mut flags = vec![
            format!("-std={}", known_standard(compiler, standard)),
            format!("-O{}", optimization.id()),
        ];
        if !self.shared {
            // Names and lines for the debugger and for the reports of checks.
            flags.push("-g".to_owned());
            if compiler.visual_studio.is_some() {
                // Everything of ours that looks for lines and names reads this form.
                flags.push("-gdwarf".to_owned());
            }
        }
        if self.debugged && compiler.family == Family::Clang {
            // Without it, Clang leaves out what it expects in the C++ library's
            // own debug information, and a std::string can't be shown.
            flags.push("-fstandalone-debug".to_owned());
        }
        flags.extend(self.strictness.flags().iter().map(|&flag| flag.to_owned()));
        flags.extend(self.check_flags(compiler).into_iter().map(str::to_owned));
        flags.extend(
            self.coverage_flags(compiler)
                .iter()
                .map(|&it| it.to_owned()),
        );
        if self.glow.is_some() {
            // Without the last one, Clang leaves out blocks that others imply.
            flags.push("-fsanitize-coverage=trace-pc-guard,pc-table,no-prune".to_owned());
        }
        if self.is_measured() {
            flags.extend(FOR_PROFILER.iter().map(|&flag| flag.to_owned()));
        }
        if self.is_checked() {
            flags.push("-fno-omit-frame-pointer".to_owned());
            if needs_pdb(compiler) {
                flags.push("-gcodeview".to_owned());
            }
        }
        // Functions of the system such as usleep, and constants such as M_PI,
        // should not disappear with a standard that isn't a GNU one. Without a
        // value, programs can define the same names without a warning.
        flags.push("-D_DEFAULT_SOURCE=".to_owned());
        flags.push("-D_USE_MATH_DEFINES=".to_owned());
        if compiler.visual_studio.is_some() {
            // Its headers warn about most of the C library, such as strcpy and scanf.
            flags.push("-D_CRT_SECURE_NO_WARNINGS=".to_owned());
            flags.push("-D_CRT_NONSTDC_NO_WARNINGS=".to_owned());
        }
        if self.drawings.is_some() {
            flags.push(format!("-D{IN_APP}"));
        }
        flags.extend(self.defines.iter().map(|define| format!("-D{define}")));
        flags.extend(
            self.include_folders
                .iter()
                .map(|folder| format!("-I{folder}")),
        );
        flags.extend(self.extra.iter().cloned());
        for library in &self.ready {
            flags.extend(library.defines.iter().map(|define| format!("-D{define}")));
            for folder in &library.include {
                // After the folders of the project, and without warnings about code
                // that isn't theirs.
                flags.extend(["-isystem".to_owned(), folder.display().to_string()]);
            }
        }
        if let Some(headers) = &compiler.headers {
            // After all other folders, so that files of the project come first.
            flags.push("-idirafter".to_owned());
            flags.push(headers.display().to_string());
        }
        flags
    }

    pub fn link_flags(&self, compiler: &Compiler) -> Vec<String> {
        let mut flags: Vec<String> = self
            .check_flags(compiler)
            .into_iter()
            .chain(self.coverage_flags(compiler).iter().copied())
            .map(str::to_owned)
            .collect();
        let parts = self.profiler.iter().chain(&self.drawings).chain(&self.glow);
        flags.extend(parts.map(|it| it.display().to_string()));
        let draws = self.drawings.is_some() || self.defines.iter().any(|it| it == IN_APP);
        if let Some(headers) = &compiler.headers
            && draws
            && compiler.for_windows
            && compiler.family == Family::Gcc
        {
            let names = headers.join(headers::NAMES);
            flags.push(names.display().to_string());
        }
        if let Some(memory) = &self.memory {
            flags.extend(linked_for_memory(compiler, memory));
        }
        if self.shared {
            flags.push(without_names(compiler).to_owned());
        }
        if self.windowed && compiler.for_windows {
            flags.push("-mwindows".to_owned());
        }
        if let Some(heap) = &self.heap {
            flags.push(heap.display().to_string());
            // The linker of a Mac doesn't know this and doesn't need it.
            if compiler.for_windows || cfg!(not(target_os = "macos")) {
                let more = WATCHED_ELSEWHERE.iter().filter(|_| !compiler.for_windows);
                let names = WATCHED.iter().chain(more);
                flags.extend(names.map(|name| format!("-Wl,--wrap={name}")));
            }
        }
        // The linker takes only what the program uses. Libraries of the system come
        // after all that could need them.
        let archives = self
            .ready
            .iter()
            .filter_map(|library| library.archive.as_ref());
        flags.extend(archives.map(|path| path.display().to_string()));
        flags.extend(self.ready.iter().flat_map(|library| library.links.clone()));
        if compiler.for_windows {
            // The program then starts anywhere, without files of the compiler
            // beside it. The checks need theirs.
            if !self.is_checked() {
                flags.push("-static".to_owned());
            } else if needs_pdb(compiler) {
                // Without its folder, whose accents Windows reads wrongly.
                flags.push("-Wl,--pdb=,-Xlink=-pdbaltpath:%_PDB%".to_owned());
            }
        } else {
            flags.push("-lm".to_owned());
        }
        flags.extend(self.libraries.iter().map(|library| format!("-l{library}")));
        // Threads are a library of their own on Windows and older Linux systems, and
        // nobody should have to know that. A program without threads takes nothing of it.
        if !compiler.boxed && (compiler.for_windows || cfg!(not(target_os = "macos"))) {
            flags.push("-lpthread".to_owned());
        }
        match compiler.visual_studio {
            Some(_) => for_visual_studio(flags, !self.shared, helpers(compiler)),
            None => flags,
        }
    }

    fn is_measured(&self) -> bool {
        self.profiler.is_some() || self.memory.is_some()
    }

    fn is_checked(&self) -> bool {
        self.checks || self.races
    }

    /// Why this compiler can't look for races between threads.
    pub fn problem_with_races(compiler: &Compiler) -> Option<&'static str> {
        if compiler.boxed {
            return Some(t(
                "The safe box has no threads. Choose another compiler to check them.",
            ));
        }
        // Neither Clang nor GCC has this check there.
        compiler.for_windows.then_some(t("No compiler for Windows can check threads yet. It works on Linux and macOS, and also in WSL."))
    }

    /// Whether a program with these options writes reports, for `Reporter`.
    pub fn has_reports(&self, compiler: &Compiler) -> bool {
        let is_silent = compiler.boxed || has_no_checks(compiler);
        self.is_checked() && !is_silent
    }

    /// The checks for a build that another tool makes: options for the compiler and for
    /// the linker.
    pub fn flags_of_checks(compiler: &Compiler, races: bool) -> (Vec<String>, Vec<String>) {
        let options = Self {
            checks: !races,
            races,
            ..Self::default()
        };
        let checks = options.check_flags(compiler).into_iter().map(str::to_owned);
        let link: Vec<String> = checks.collect();
        let mut compile = link.clone();
        compile.extend(["-g".to_owned(), "-fno-omit-frame-pointer".to_owned()]);
        let mut link = link;
        if needs_pdb(compiler) {
            compile.push("-gcodeview".to_owned());
            link.push("-Wl,--pdb=".to_owned());
        }
        (compile, link)
    }

    /// The same for a build that counts how often each line runs.
    pub fn flags_of_coverage(compiler: &Compiler) -> (Vec<String>, Vec<String>) {
        let options = Self {
            coverage: true,
            ..Self::default()
        };
        let flags = options.coverage_flags(compiler).iter();
        let flags: Vec<_> = flags.map(|&flag| flag.to_owned()).collect();
        (flags.clone(), flags)
    }

    /// The same for a build that is measured, see `Options::profiler`.
    pub fn flags_of_profiler(profiler: &Path) -> (Vec<String>, Vec<String>) {
        let mut compile: Vec<_> = FOR_PROFILER.iter().map(|&flag| flag.to_owned()).collect();
        compile.push("-g".to_owned());
        (compile, vec![profiler.display().to_string()])
    }

    /// The same for one whose memory is measured, see `Options::memory`.
    pub fn flags_of_memory(compiler: &Compiler, memory: &Path) -> (Vec<String>, Vec<String>) {
        let (compile, _) = Self::flags_of_profiler(memory);
        (compile, linked_for_memory(compiler, memory))
    }

    /// The options for the linker of a build that is for other people. The libraries of the
    /// project are beside the program then.
    pub fn flags_of_shared(compiler: &Compiler) -> Vec<String> {
        let mut flags = vec![without_names(compiler).to_owned()];
        if cfg!(target_os = "macos") {
            flags.push("-Wl,-rpath,@executable_path".to_owned());
        } else if !compiler.for_windows {
            // These options go through a shell, which would look for a variable.
            flags.push(r"-Wl,-rpath,\$ORIGIN".to_owned());
        }
        flags
    }

    /// Variables that a program built with these options runs with.
    pub fn environment(&self, compiler: &Compiler) -> Vec<(&'static str, &'static str)> {
        if self.checks && needs_pdb(compiler) {
            // Windows itself then finds the lines. The tool of the compiler
            // finds none in folders with accents, and can't read a PDB.
            vec![("ASAN_OPTIONS", "external_symbolizer_path=")]
        } else {
            Vec::new()
        }
    }

    fn coverage_flags(&self, compiler: &Compiler) -> &'static [&'static str] {
        match (self.coverage, compiler.family) {
            (false, _) => &[],
            (true, Family::Clang) => &["-fprofile-instr-generate", "-fcoverage-mapping"],
            (true, Family::Gcc) => &["--coverage"],
        }
    }

    fn check_flags(&self, compiler: &Compiler) -> Vec<&'static str> {
        if self.checks && compiler.boxed {
            // A mistake stops the program, and the box then says where. It has no
            // checks of memory, but the C++ library looks at every index.
            return vec![
                "-fsanitize=undefined",
                "-fsanitize-trap=undefined",
                "-D_LIBCPP_HARDENING_MODE=_LIBCPP_HARDENING_MODE_EXTENSIVE",
            ];
        }
        if self.races {
            return vec!["-fsanitize=thread"];
        }
        match (self.checks, compiler.family, has_no_checks(compiler)) {
            (false, ..) => Vec::new(),
            (true, Family::Clang, true) => {
                vec!["-fsanitize=undefined", "-fsanitize-trap=undefined"]
            }
            // GCC for Windows comes without the libraries for the checks.
            (true, Family::Gcc, true) => {
                vec!["-fsanitize=undefined", "-fsanitize-undefined-trap-on-error"]
            }
            // Apple's Clang keeps global variables without a value in a common place,
            // where the check for memory doesn't see them.
            (true, ..) => vec![
                "-fsanitize=address,undefined",
                "-fno-sanitize-recover=all",
                "-fno-common",
            ],
        }
    }
}

/// Whether the libraries for the checks are missing, so that a mistake only stops the
/// program. GCC for Windows never has them, and those of our Clang don't go together with
/// the libraries of Visual Studio.
fn has_no_checks(compiler: &Compiler) -> bool {
    compiler.for_windows && (compiler.family == Family::Gcc || compiler.visual_studio.is_some())
}

/// The options for the linker in the words of the one of Visual Studio, which LLD then
/// speaks. Many come from projects and libraries that were written for GCC.
fn for_visual_studio(flags: Vec<String>, has_names: bool, helpers: Option<PathBuf>) -> Vec<String> {
    let mut changed = vec!["-fuse-ld=lld".to_owned()];
    if has_names {
        changed.push("-Wl,-debug:dwarf".to_owned());
    }
    for flag in flags {
        match flag.as_str() {
            // It finds the right start by itself, and these libraries don't exist.
            "-static" | "-municode" | "-lm" | "-lpthread" | "-lmingw32" | "-Wl,-s" => {}
            "-mwindows" => changed.push("-Wl,-subsystem:windows".to_owned()),
            _ => match flag.strip_prefix("-Wl,--wrap=") {
                Some(name) => changed.push(format!("-Wl,-wrap:{name}")),
                None => changed.push(flag),
            },
        }
    }
    changed.extend(OF_WINDOWS.map(|name| format!("-l{name}")));
    changed.extend(helpers.map(|it| it.display().to_string()));
    changed
}

/// The libraries of Windows that every project of Visual Studio gets, as compilers for MinGW
/// give them too. A program only keeps those that it uses.
const OF_WINDOWS: [&str; 10] = [
    "kernel32", "user32", "gdi32", "winspool", "comdlg32", "advapi32", "shell32", "ole32",
    "oleaut32", "uuid",
];

/// Clang's own functions for what no processor can do at once, such as dividing numbers of
/// 128 bits. The libraries of Visual Studio don't have them.
fn helpers(compiler: &Compiler) -> Option<PathBuf> {
    let place = compiler.c.parent()?.parent()?;
    let place = place.join(format!("lib/clang/{}/lib/windows", compiler.major));
    let kind = env::consts::ARCH;
    let names = ["libclang_rt.builtins-", "clang_rt.builtins-"];
    let files = names.iter().zip([".a", ".lib"]);
    let mut files = files.map(|(start, end)| place.join(format!("{start}{kind}{end}")));
    files.find(|file| file.is_file())
}

/// Leaves out the names of functions, which only a debugger needs.
fn without_names(compiler: &Compiler) -> &'static str {
    match cfg!(target_os = "macos") && !compiler.for_windows {
        true => "-Wl,-S",
        false => "-Wl,-s",
    }
}

/// Every function stays findable while it waits for one that it called.
const FOR_PROFILER: &[&str] = &["-fno-omit-frame-pointer", "-fno-optimize-sibling-calls"];

/// On Windows the reports of the checks only name files and lines if those are in
/// a PDB file beside the program.
fn needs_pdb(compiler: &Compiler) -> bool {
    compiler.for_windows && compiler.family == Family::Clang && !has_no_checks(compiler)
}

/// Older compilers know the newest standards by their working names. The C++ library of Visual
/// Studio needs C++14, which is also the oldest that its own compiler has.
fn known_standard(compiler: &Compiler, standard: &'static str) -> String {
    if compiler.visual_studio.is_some() {
        match standard {
            "c++98" | "c++03" | "c++11" => return "c++14".to_owned(),
            "gnu++98" | "gnu++03" | "gnu++11" => return "gnu++14".to_owned(),
            _ => {}
        }
    }
    let (c23, cpp23, cpp26) = match compiler.family {
        Family::Clang => (18, 17, 17),
        Family::Gcc => (14, 11, 14),
    };
    for (published, working, since) in [("c23", "c2x", c23), ("gnu23", "gnu2x", c23)] {
        if standard == published && compiler.major < since {
            return working.to_owned();
        }
    }
    for (published, working, since) in [("++23", "++2b", cpp23), ("++26", "++2c", cpp26)] {
        if standard.ends_with(published) && compiler.major < since {
            return standard.replace(published, working);
        }
    }
    standard.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compiler(family: Family, major: u32) -> Compiler {
        Compiler::for_tests(family, major)
    }

    #[test]
    fn names_standards_as_the_compiler_knows_them() {
        assert_eq!(known_standard(&compiler(Family::Gcc, 13), "gnu23"), "gnu2x");
        assert_eq!(
            known_standard(&compiler(Family::Gcc, 13), "gnu++26"),
            "gnu++2c"
        );
        assert_eq!(
            known_standard(&compiler(Family::Clang, 22), "c++26"),
            "c++26"
        );
        assert_eq!(known_standard(&compiler(Family::Clang, 22), "c23"), "c23");
    }

    #[test]
    fn debugs_code_as_it_was_written() {
        let options = Options {
            optimization: Optimization::Fast,
            debugged: true,
            ..Options::default()
        };
        let clang = options.compile_flags(&compiler(Family::Clang, 22), Language::Cpp);
        assert_eq!(clang[1..4], ["-O0", "-g", "-fstandalone-debug"]);
        let gcc = options.compile_flags(&compiler(Family::Gcc, 14), Language::Cpp);
        assert_eq!(gcc[1..3], ["-O0", "-g"]);
        assert!(!gcc.contains(&"-fstandalone-debug".to_owned()));
    }

    #[test]
    fn puts_what_people_wrote_last() {
        let options = Options {
            defines: vec!["LEVEL=2".into()],
            include_folders: vec!["include folder".into()],
            extra: vec!["-Wno-shadow".into()],
            ..Options::default()
        };
        let flags = options.compile_flags(&compiler(Family::Clang, 22), Language::Cpp);
        assert_eq!(flags[0], "-std=c++23");
        assert_eq!(
            flags[flags.len() - 3..],
            ["-DLEVEL=2", "-Iinclude folder", "-Wno-shadow"]
        );
    }
}
