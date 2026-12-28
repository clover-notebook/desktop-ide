//! Clang and its linker, themselves WebAssembly programs, behind the options that
//! every compiler has. So the app uses the box like any other compiler.

use wasmtime::Result;

use crate::engine::{self, Surroundings};
use crate::files::{BOX, Files, everything, name_of};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Language {
    C,
    Cpp,
}

/// Options for every file. An exception can pass through functions of C, so C
/// needs them too, and `setjmp` works the same way as exceptions do.
const ALWAYS: &[&str] = &[
    "--target=wasm32-wasip1",
    "-fwasm-exceptions",
    "-mllvm",
    "-wasm-use-legacy-eh=false",
    "-mllvm",
    "-wasm-enable-sjlj",
    "-mbulk-memory",
    // The library asks for these, and then offers signal() and clock().
    "-D_WASI_EMULATED_SIGNAL",
    "-D_WASI_EMULATED_PROCESS_CLOCKS",
    // The headers below are named one by one.
    "-nostdinc",
];

/// Room for the variables of functions, 8 MB as on Linux. The usual 64 KB are
/// quickly full. In front of all other memory, a program that needs more stops
/// instead of writing over its own variables.
const STACK: &[&str] = &["-z", "stack-size=8388608", "--stack-first"];

/// Does what `clang` or `clang++` would do with `arguments`, and returns its exit
/// code. Compiling and linking are separate, as the app always does them.
pub fn run(language: Language, arguments: &[String]) -> Result<i32> {
    let files = Files::find()?;
    let arguments = &with_full_paths(arguments)?;
    let compiles = ["-c", "-E", "-S", "-v", "--version", "-fsyntax-only"];
    let links = !arguments
        .iter()
        .any(|argument| compiles.contains(&argument.as_str()));
    let (tool, arguments) = if links {
        (
            "lld",
            linker_arguments(language, arguments, files.additions()?),
        )
    } else {
        ("clang", compiler_arguments(language, arguments))
    };

    let engine = engine::for_tools()?;
    let module = engine::prepared(&engine, &files.tool(tool))?;
    let mut folders = vec![files.folder()];
    let paths = arguments
        .iter()
        .map(|argument| with_folder(argument).map_or(argument.as_str(), |(_, folder)| folder));
    folders.extend(everything(paths));
    let surroundings = Surroundings {
        arguments,
        environment: Vec::new(),
        folders,
    };
    engine::run(&engine, &module, surroundings)
}

fn compiler_arguments(language: Language, arguments: &[String]) -> Vec<String> {
    let name = match language {
        Language::C => "clang",
        Language::Cpp => "clang++",
    };
    if let ["-v" | "--version"] = arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        return vec![name.into(), ALWAYS[0].into(), arguments[0].clone()];
    }
    let mut all: Vec<String> = [name].iter().chain(ALWAYS).map(|&one| one.into()).collect();
    all.extend_from_slice(arguments);
    // After the user's own folders, and in this order: each library goes on with
    // the next one's header of the same name.
    let mut headers = Vec::new();
    match language {
        Language::Cpp => headers.push("include/c++/v1"),
        Language::C if is_c23(arguments) => headers.push("c23"),
        Language::C => {}
    }
    headers.extend(["clang", "include"]);
    for folder in headers {
        all.extend(["-isystem".to_owned(), format!("{BOX}/{folder}")]);
    }
    all
}

fn is_c23(arguments: &[String]) -> bool {
    arguments
        .iter()
        .rfind(|argument| argument.starts_with("-std="))
        .is_some_and(|standard| standard.ends_with("23") || standard.ends_with("2x"))
}

/// Divides an option such as "-IC:/headers", which has its folder at the end.
fn with_folder(argument: &str) -> Option<(&str, &str)> {
    let options = ["-I", "-L", "-iquote"];
    let length = options
        .iter()
        .find(|&&option| argument.starts_with(option) && argument != option)?
        .len();
    Some(argument.split_at(length))
}

/// Programs in the box have no current folder, so paths are completed here. Other
/// values stay as they are, such as one for `#define`.
fn with_full_paths(arguments: &[String]) -> Result<Vec<String>> {
    let not_a_path = [
        "-x", "-D", "-U", "-MT", "-MQ", "-mllvm", "-Xclang", "-target",
    ];
    let mut full = Vec::new();
    let mut before = "";
    for argument in arguments {
        let (option, path) = with_folder(argument).unwrap_or(("", argument));
        let is_path = !path.starts_with('-') && !not_a_path.contains(&before);
        full.push(if is_path {
            let path = std::path::absolute(path)?;
            format!("{option}{}", name_of(&path.to_string_lossy()))
        } else {
            argument.clone()
        });
        before = argument;
    }
    Ok(full)
}

fn linker_arguments(
    language: Language,
    arguments: &[String],
    additions: Vec<String>,
) -> Vec<String> {
    let mut all: Vec<String> = ["wasm-ld"]
        .iter()
        .chain(STACK)
        .map(|&one| one.into())
        .collect();
    all.push(format!("-L{BOX}/lib"));
    all.push(format!("{BOX}/lib/crt1-command.o"));
    all.push(format!("{BOX}/lib/start.o"));
    if language == Language::Cpp {
        all.push(format!("{BOX}/lib/start-cpp.o"));
        // Catches what main lets through, see support/start.cpp.
        all.push("--wrap=__main_void".into());
    }
    // Those that the linker doesn't know are about compiling. The math is part of
    // the C library.
    let for_linker = |argument: &&String| {
        !argument.starts_with('-')
            || (argument.starts_with("-l") && *argument != "-lm")
            || argument.starts_with("-L")
            || *argument == "-o"
    };
    all.extend(arguments.iter().filter(for_linker).cloned());
    // A program only gets the ones that it uses, and can have its own function
    // of the same name.
    all.push("--start-lib".into());
    all.extend(additions);
    all.push("--end-lib".into());
    let cpp: &[&str] = match language {
        Language::C => &[],
        Language::Cpp => &["c++experimental", "c++", "c++abi", "unwind"],
    };
    let libraries = [
        "setjmp",
        "wasi-emulated-signal",
        "wasi-emulated-process-clocks",
        "c-printscan-long-double",
        "c",
        "clang_rt.builtins",
    ];
    let names = cpp.iter().chain(&libraries);
    all.extend(names.map(|name| format!("-l{name}")));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(arguments: &[&str]) -> Vec<String> {
        arguments.iter().map(|&one| one.into()).collect()
    }

    #[test]
    fn puts_our_headers_after_the_users() {
        let all = compiler_arguments(Language::C, &list(&["-std=c23", "-Imine", "-c", "a.c"]));
        let place = |wanted: &str| all.iter().position(|one| one == wanted).unwrap();
        assert!(place("-Imine") < place("/safe-box/c23"));
        assert!(place("/safe-box/c23") < place("/safe-box/include"));
        let older = compiler_arguments(Language::C, &list(&["-std=c17", "-c", "a.c"]));
        assert!(!older.contains(&"/safe-box/c23".to_owned()));
    }

    #[test]
    fn completes_only_paths() {
        let given = list(&["-Dplace=a\\b", "-x", "c", "-Iinclude", "-o", "a.o", "a b.c"]);
        let full = with_full_paths(&given).unwrap();
        assert_eq!(full[..3], given[..3]);
        assert!(full[3].starts_with("-I") && full[3].ends_with("/include"));
        assert!(full[5].len() > "/a.o".len() && full[5].ends_with("/a.o"));
        assert!(full[6].ends_with("/a b.c"));
        let quoted = with_full_paths(&list(&["-iquotemine"])).unwrap();
        assert!(quoted[0].starts_with("-iquote") && quoted[0].ends_with("/mine"));
        assert_eq!(with_folder("-iquoteC:/a"), Some(("-iquote", "C:/a")));
    }

    #[test]
    fn gives_the_linker_only_what_it_knows() {
        let arguments = list(&[
            "a.o",
            "-o",
            "a.wasm",
            "-lm",
            "-fsanitize=undefined",
            "-lown",
        ]);
        let all = linker_arguments(Language::C, &arguments, Vec::new());
        for wanted in ["a.o", "-o", "a.wasm", "-lown"] {
            assert!(all.contains(&wanted.to_owned()), "{wanted}");
        }
        assert!(
            !all.iter()
                .any(|one| one == "-lm" || one.contains("sanitize"))
        );
    }
}
