//! Finds the compiler: the one that comes with the app first, then the ones
//! installed on the computer.

use clover_words::t;
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use crate::language::Language;
use crate::process;
use crate::visual_studio::{self, VisualStudio};
use crate::wsl::{self, Wsl};

/// Newer Linux systems spread the parts of a program further than the checks of older
/// compilers can follow, which then crash at the start. Containers can forbid to change it.
const AT_USUAL_PLACES: [&str; 3] = [
    "-c",
    r#"setarch -R true 2>/dev/null && exec setarch -R "$@"; exec "$@""#,
    "sh",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Clang,
    Gcc,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Compiler {
    pub family: Family,
    /// It came with the app.
    pub included: bool,
    pub c: PathBuf,
    pub cpp: PathBuf,
    /// Such as "18.1.3".
    pub version: String,
    pub major: u32,
    /// Such as "x86_64-w64-windows-gnu".
    pub target: String,
    pub for_windows: bool,
    /// The safe box. Its programs are WebAssembly and only run inside it, so they
    /// are no new programs for Windows to block. See `crates/safe-box`.
    pub boxed: bool,
    /// A folder with the libraries that every program can use, see `headers.rs`.
    pub headers: Option<PathBuf>,
    /// Clang uses its headers and libraries instead of its own.
    pub visual_studio: Option<VisualStudio>,
    /// It is in the Linux inside of Windows, and so are its programs.
    pub wsl: Option<wsl::Inside>,
}

impl Compiler {
    /// Starts it without options.
    pub fn command(&self, language: Language) -> Command {
        let mut command = process::command(self.for_language(language));
        command.args(self.base_flags()).envs(self.environment());
        if self.boxed {
            // One program that is both compilers.
            command.arg(match language {
                Language::C => "cc",
                Language::Cpp => "c++",
            });
        }
        command
    }

    /// Where it is, which also tells it from all others.
    pub fn place(&self) -> &Path {
        let of_studio = self.visual_studio.as_ref().map(|it| &*it.folder);
        of_studio.unwrap_or(&self.c)
    }

    /// The options that it needs each time. `command` has them already.
    pub fn base_flags(&self) -> Vec<String> {
        let studio = self.visual_studio.iter();
        studio
            .flat_map(|it| it.flags_for_clang(&self.target))
            .collect()
    }

    /// The same for Clang and clangd when they read code as this compiler would.
    pub fn flags_for_clang(&self, language: Language) -> Vec<String> {
        match &self.wsl {
            Some(inside) => inside.flags_for_clang(&self.target, language),
            None => self.base_flags(),
        }
    }

    /// Variables that it needs. `command` has them already.
    pub fn environment(&self) -> Vec<(&'static str, OsString)> {
        let studio = self.visual_studio.as_ref();
        studio.map(VisualStudio::environment).unwrap_or_default()
    }

    /// The programs for CMake and Meson. A project for Visual Studio asks which compiler it
    /// gets, and only knows what to do with the usual one.
    pub fn for_build_tools(&self) -> (&Path, &Path) {
        match &self.visual_studio {
            Some(studio) => (&studio.program, &studio.program),
            None => (&self.c, &self.cpp),
        }
    }

    /// The Linux inside of Windows that it belongs to.
    pub fn linux(&self) -> Option<Wsl> {
        self.wsl.as_ref().and_then(|_| Wsl::of(&self.c))
    }

    /// Why the debugger can't look into its programs.
    pub fn problem_with_debugging(&self) -> Option<&'static str> {
        if self.boxed {
            Some(t(
                "The debugger can't look into the safe box. Choose another compiler in Settings to debug this program.",
            ))
        } else {
            None
        }
    }

    /// Why a build of CMake or Meson can't look for mistakes or measure with it.
    pub fn problem_with_measuring(&self) -> Option<&'static str> {
        let is_known = self.visual_studio.is_none();
        (!is_known).then(|| t("CMake and Meson use the compiler of Visual Studio itself here, which can't do this. Choose another compiler in the menu beside Run or in Settings."))
    }

    /// What to start to run a program that it built: a file, and what comes
    /// before the program's own arguments. A program in the box or in WSL only gets
    /// the variables given here, none of the computer.
    pub fn launch(
        &self,
        program: &Path,
        environment: &BTreeMap<String, String>,
    ) -> (PathBuf, Vec<OsString>) {
        if !self.boxed {
            return self.launch_tool(program, environment);
        }
        let mut arguments = vec!["run".into()];
        for (name, value) in environment {
            arguments.extend(["--env".into(), format!("{name}={value}").into()]);
        }
        arguments.push(program.into());
        (self.c.clone(), arguments)
    }

    /// The same for a tool that starts programs, such as CTest.
    pub fn launch_tool(
        &self,
        tool: &Path,
        environment: &BTreeMap<String, String>,
    ) -> (PathBuf, Vec<OsString>) {
        let has_checks = environment.contains_key("TSAN_OPTIONS");
        let Some(wsl) = self.linux() else {
            if !has_checks || !cfg!(target_os = "linux") {
                return (tool.to_owned(), Vec::new());
            }
            let mut arguments: Vec<OsString> = AT_USUAL_PLACES.map(Into::into).into();
            arguments.push(tool.into());
            return ("/bin/sh".into(), arguments);
        };
        let mut variables = environment.clone();
        // Without it, Linux writes other letters than those of English as signs.
        let language = variables.entry("LANG".to_owned());
        language.or_insert_with(|| "C.UTF-8".to_owned());
        if !has_checks {
            return wsl.start(tool, variables);
        }
        let (program, mut arguments) = wsl.start(tool, variables);
        // The name of the tool is the last one. Quotes would get lost on the way there.
        let at = arguments.len() - 1;
        arguments.splice(at..at, ["setarch", "-R"].map(Into::into));
        (program, arguments)
    }

    pub fn for_language(&self, language: Language) -> &Path {
        match language {
            Language::C => &self.c,
            Language::Cpp => &self.cpp,
        }
    }

    pub fn name(&self) -> String {
        let family = match self.family {
            Family::Clang => "Clang",
            Family::Gcc => "GCC",
        };
        let place = if self.boxed {
            t(" in the safe box")
        } else {
            ""
        };
        let name = format!("{family} {}{place}", self.version);
        match (&self.visual_studio, &self.wsl) {
            (Some(studio), _) => t!("{name} with {studio}", name, studio = studio.name),
            (_, Some(wsl)) => t!("{name} in WSL ({system})", name, system = wsl.distribution),
            _ => name,
        }
    }

    /// Folders that programs need in `PATH` to find libraries of the compiler.
    pub fn library_folders(&self) -> Vec<PathBuf> {
        let Some(bin) = self.c.parent().filter(|_| self.for_windows) else {
            return Vec::new();
        };
        if let Some(studio) = &self.visual_studio {
            return studio.programs.clone();
        }
        let mut folders = vec![bin.to_owned()];
        if let Some(root) = bin.parent() {
            let architecture = self.target.split('-').next().unwrap_or_default();
            folders.push(root.join(format!("{architecture}-w64-mingw32")).join("bin"));
        }
        folders
    }

    /// Where a Mac without Apple's tools finds the ones that others start by name, such
    /// as `ar` and `xcrun`. Those in `/usr/bin` would only ask to install something.
    pub fn stand_ins(&self) -> Option<PathBuf> {
        let folder = self.c.parent()?.parent()?.join("stand-ins");
        let is_needed = cfg!(target_os = "macos") && folder.is_dir() && !apple_tools_installed();
        is_needed.then_some(folder)
    }

    #[cfg(test)]
    pub(crate) fn for_tests(family: Family, major: u32) -> Self {
        Self {
            family,
            included: false,
            c: "cc".into(),
            cpp: "c++".into(),
            version: major.to_string(),
            major,
            target: "x86_64-linux-gnu".into(),
            for_windows: false,
            boxed: false,
            headers: None,
            visual_studio: None,
            wsl: None,
        }
    }
}

/// Every compiler that works, the best one first. It starts each of them once,
/// so call it away from the window. The safe box is the last one, because the
/// programs of the others can do more.
pub fn find_all(included: &Path, safe_box: &Path) -> Vec<Compiler> {
    let mut found: Vec<Compiler> = Vec::new();
    let own = included.join("bin");
    let others = folders().into_iter().map(|folder| (folder, false));
    let places = std::iter::once((own, true)).chain(others);
    for (folder, included) in places {
        for (c, cpp) in [("clang", "clang++"), ("gcc", "g++")] {
            let (c, cpp) = (folder.join(file(c)), folder.join(file(cpp)));
            if !c.is_file() || !cpp.is_file() {
                continue;
            }
            // The same compiler often appears under several folders.
            let known = |known: &Compiler| same_file(&known.c, &c);
            if found.iter().any(known) {
                continue;
            }
            if let Some(compiler) = ask(c, cpp, included) {
                found.push(compiler);
            }
        }
    }
    // Within what the computer has, Clang explains mistakes the way we show them.
    found.sort_by_key(|compiler| (!compiler.included, compiler.family == Family::Gcc));
    let clang = found.iter().find(|one| one.family == Family::Clang);
    if let Some(clang) = clang.filter(|one| one.for_windows).cloned() {
        let all = visual_studio::find().into_iter();
        found.extend(all.map(|studio| studio.with(&clang)));
    }
    found.extend(find_box(safe_box));
    found
}

/// The compilers whose names have a version, such as `gcc-12`, and those whose places
/// someone gave. `known` are the ones that `find_all` found.
pub fn find_others(known: &[Compiler], own: &[PathBuf]) -> Vec<Compiler> {
    let mut found: Vec<Compiler> = Vec::new();
    let is_new = |found: &[Compiler], c: &Path| {
        let mut all = known.iter().chain(found);
        !all.any(|compiler| same_file(&compiler.c, c))
    };
    for (c, cpp) in folders().iter().flat_map(|folder| versioned(folder)) {
        if is_new(&found, &c)
            && let Some(compiler) = ask(c, cpp, false)
        {
            found.push(compiler);
        }
    }
    found.sort_by_key(|compiler| (compiler.family == Family::Gcc, Reverse(compiler.major)));
    for path in own {
        if let Ok(compiler) = at(path)
            && is_new(&found, &compiler.c)
        {
            found.push(compiler);
        }
    }
    found
}

/// The compilers in a folder that are called like `clang-17` or `gcc-12`.
fn versioned(folder: &Path) -> Vec<(PathBuf, PathBuf)> {
    let names = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut names: Vec<_> = names
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| {
            let name = name.strip_suffix(env::consts::EXE_SUFFIX).unwrap_or(name);
            let version = name
                .strip_prefix("clang-")
                .or_else(|| name.strip_prefix("gcc-"));
            version.is_some_and(|version| {
                version.starts_with(|first: char| first.is_ascii_digit())
                    && version.chars().all(|it| it.is_ascii_digit() || it == '.')
            })
        })
        .collect();
    names.sort();
    let pairs = names.iter().filter_map(|name| pair(&folder.join(name)));
    pairs.collect()
}

/// The compilers of C and C++ that belong together, by the place of one of them.
fn pair(path: &Path) -> Option<(PathBuf, PathBuf)> {
    let name = path.file_name()?.to_str()?;
    let end = env::consts::EXE_SUFFIX;
    let name = name.strip_suffix(end).unwrap_or(name);
    let (c, cpp) = [("clang", "clang++"), ("gcc", "g++"), ("cc", "c++")]
        .into_iter()
        .find_map(|(c, cpp)| {
            // The longer name first, because it can contain the other.
            if name.contains(cpp) {
                Some((name.replacen(cpp, c, 1), name.to_owned()))
            } else if name.contains(c) {
                Some((name.to_owned(), name.replacen(c, cpp, 1)))
            } else {
                None
            }
        })?;
    let place = |name: String| path.with_file_name(format!("{name}{end}"));
    let (c, cpp) = (place(c), place(cpp));
    (c.is_file() && cpp.is_file()).then_some((c, cpp))
}

/// The compiler at a place that someone gave, or why it can't be used.
pub fn at(path: &Path) -> Result<Compiler, String> {
    let shown = path.display();
    if !path.is_absolute() {
        return Err(t("Write the whole path of the compiler.").to_owned());
    }
    // Windows shows names without their ending.
    let path = match path.is_file() {
        true => path.to_owned(),
        false => path.with_file_name(file(
            &path.file_name().unwrap_or_default().to_string_lossy(),
        )),
    };
    if !path.is_file() {
        return Err(t!("There is no program {shown}.", shown));
    }
    let (c, cpp) = pair(&path).ok_or_else(|| {
        t!("{shown} is not a compiler that Clover Notebook knows. It needs Clang or GCC, with the ones for C and C++ side by side, such as gcc and g++.", shown)
    })?;
    let compiler = ask(c, cpp, false).ok_or_else(|| {
        t!("{shown} doesn't answer like Clang or GCC. Visual Studio is found by itself when it has its tools for C++.", shown)
    })?;
    if !makes_programs_for_here(&compiler) {
        return Err(t!(
            "{shown} makes programs for {system}, which can't run on this computer.",
            shown,
            system = compiler.target
        ));
    }
    Ok(compiler)
}

fn makes_programs_for_here(compiler: &Compiler) -> bool {
    let mut parts = compiler.target.split('-');
    let processor = parts.next().unwrap_or_default();
    let fits = match env::consts::ARCH {
        "x86_64" => matches!(
            processor,
            "x86_64" | "amd64" | "i386" | "i486" | "i586" | "i686"
        ),
        // Windows and macOS there also run programs for the others.
        "aarch64" if cfg!(target_os = "linux") => matches!(processor, "aarch64" | "arm64"),
        _ => true,
    };
    let has_system = !parts.any(|part| matches!(part, "none" | "elf" | "eabi"));
    fits && has_system && compiler.for_windows == cfg!(windows)
}

fn find_box(folder: &Path) -> Option<Compiler> {
    let program = folder.join(file("clover-box"));
    if !program.is_file() {
        return None;
    }
    let mut command = process::command(&program);
    command.args(["cc", "-v"]);
    let text = answer(command)?;
    let found = describe(&text, program.clone(), program, true)?;
    Some(Compiler {
        boxed: true,
        ..found
    })
}

fn file(name: &str) -> String {
    format!("{name}{}", env::consts::EXE_SUFFIX)
}

fn folders() -> Vec<PathBuf> {
    let path = env::var_os("PATH").unwrap_or_default();
    env::split_paths(&path).chain(usual_folders()).collect()
}

/// Programs opened from the desktop often get a shorter `PATH` than a terminal.
fn usual_folders() -> Vec<PathBuf> {
    let folders: &[&str] = if cfg!(windows) {
        &[
            r"C:\Program Files\LLVM\bin",
            r"C:\msys64\ucrt64\bin",
            r"C:\msys64\mingw64\bin",
        ]
    } else {
        &["/usr/bin", "/usr/local/bin", "/opt/homebrew/opt/llvm/bin"]
    };
    folders.iter().map(PathBuf::from).collect()
}

fn same_file(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

fn ask(c: PathBuf, cpp: PathBuf, included: bool) -> Option<Compiler> {
    let mut command = process::command(&c);
    command.arg("-v");
    if is_only_an_installer(&c) {
        return None;
    }
    describe(&answer(command)?, c, cpp, included)
}

fn answer(command: Command) -> Option<String> {
    let answer = process::run(command, &AtomicBool::new(false)).ok()??;
    let text = format!("{}\n{}", answer.output, answer.errors);
    answer.status.success().then_some(text)
}

/// On a Mac without Apple's tools, `/usr/bin/clang`, `git`, `make` and others exist but
/// only open an installer, which must not happen just because the app looks around.
pub fn is_only_an_installer(program: &Path) -> bool {
    cfg!(target_os = "macos") && program.starts_with("/usr/bin") && !apple_tools_installed()
}

pub fn apple_tools_installed() -> bool {
    let mut command = process::command(Path::new("/usr/bin/xcode-select"));
    command.arg("-p");
    process::run(command, &AtomicBool::new(false))
        .ok()
        .flatten()
        .is_some_and(|answer| answer.status.success())
}

pub(crate) fn describe(text: &str, c: PathBuf, cpp: PathBuf, included: bool) -> Option<Compiler> {
    // "Ubuntu clang version 18.1.3 (1)" or "gcc version 13.3.0 (Ubuntu 13.3.0)".
    let (family, line) = text.lines().find_map(|line| {
        if line.contains("clang version ") {
            Some((Family::Clang, line))
        } else if line.starts_with("gcc version ") {
            Some((Family::Gcc, line))
        } else {
            None
        }
    })?;
    let version: String = line
        .split("version ")
        .nth(1)?
        .chars()
        .take_while(|char| char.is_ascii_digit() || *char == '.')
        .collect();
    let major = version.split('.').next()?.parse().ok()?;
    let target = text
        .lines()
        .find_map(|line| line.strip_prefix("Target: "))
        .unwrap_or_default()
        .trim()
        .to_owned();
    // Visual Studio's own headers and linker need other options.
    if target.contains("msvc") {
        return None;
    }
    Some(Compiler {
        family,
        included,
        c,
        cpp,
        version,
        major,
        for_windows: target.contains("windows") || target.contains("mingw"),
        target,
        boxed: false,
        headers: None,
        visual_studio: None,
        wsl: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Option<Compiler> {
        describe(text, "/x/bin/cc".into(), "/x/bin/c++".into(), true)
    }

    #[test]
    fn reads_what_compilers_say_about_themselves() {
        let clang =
            read("Ubuntu clang version 18.1.3 (1ubuntu1)\nTarget: x86_64-pc-linux-gnu\n").unwrap();
        assert_eq!((clang.name().as_str(), clang.major), ("Clang 18.1.3", 18));
        assert!(clang.library_folders().is_empty());
        let gcc = read("Target: x86_64-linux-gnu\ngcc version 13.3.0 (Ubuntu 13.3.0-6)\n").unwrap();
        assert_eq!(gcc.name(), "GCC 13.3.0");
        let mingw =
            read("clang version 21.1.8 (https://x)\nTarget: x86_64-w64-windows-gnu\r\n").unwrap();
        assert!(mingw.for_windows);
        assert_eq!(
            mingw.library_folders()[1],
            Path::new("/x/x86_64-w64-mingw32/bin")
        );
        assert!(read("clang version 19.1.0\nTarget: x86_64-pc-windows-msvc").is_none());
        assert!(read("something else").is_none());
    }

    #[cfg(unix)]
    #[test]
    fn finds_compilers_with_a_version_and_those_that_someone_chose() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let place = |name: &str| folder.path().join(name);
        // Another program writes them. A file that this one has open can get into a
        // program that another test starts right then, and Linux doesn't run a file
        // that someone may still write.
        let make = |name: &str, says: &str| {
            fs::write(place("text"), format!("#!/bin/sh\necho '{says}'\n")).unwrap();
            let mut copy = Command::new("cp");
            let copied = copy.arg(place("text")).arg(place(name)).status().unwrap();
            assert!(copied.success());
            fs::set_permissions(place(name), fs::Permissions::from_mode(0o755)).unwrap();
        };
        let here = format!("gcc version 12.2.0\nTarget: {}-any-os", env::consts::ARCH);
        for name in ["gcc-12", "g++-12", "gcc-ar-12", "clang-17", "clang-tidy-17"] {
            make(name, &here);
        }
        // Without its C++ half, clang-17 is of no use.
        let pairs = versioned(folder.path());
        assert_eq!(pairs, [(place("gcc-12"), place("g++-12"))]);

        let chosen = at(&place("g++-12")).unwrap();
        assert_eq!((chosen.c.clone(), chosen.major), (place("gcc-12"), 12));
        let found = find_others(&[], &[place("gcc-12"), place("missing")]);
        assert!(found.iter().any(|compiler| compiler.c == place("gcc-12")));
        assert!(!find_others(std::slice::from_ref(&chosen), &[place("gcc-12")]).contains(&chosen));

        for name in ["arm-none-eabi-gcc", "arm-none-eabi-g++"] {
            make(name, "gcc version 13.2.1\nTarget: arm-none-eabi");
        }
        make("x86-gcc", "hello");
        make("x86-g++", "hello");
        for (name, reason) in [
            ("arm-none-eabi-gcc", "can't run on this computer"),
            ("x86-gcc", "doesn't answer"),
            ("clang-tidy-17", "is not a compiler"),
            ("tcc-1", "no program"),
        ] {
            let said = at(&place(name)).unwrap_err();
            assert!(said.contains(reason), "{name}: {said}");
        }
        assert!(at(Path::new("gcc")).is_err());
    }

    #[test]
    fn finds_the_compiler_of_this_computer() {
        let found = find_all(Path::new("/nowhere"), Path::new("/nowhere"));
        assert!(!found.is_empty(), "the tests need clang or gcc");
        let mut unique = found.clone();
        unique.dedup_by(|a, b| same_file(&a.c, &b.c));
        assert_eq!(unique, found);
    }
}
