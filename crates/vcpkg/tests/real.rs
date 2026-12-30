//! Gets the list, builds libraries of vcpkg and programs with them, and removes them
//! again. It needs the network, CMake, Ninja, Git and some minutes:
//!
//!     cargo test -p clover-vcpkg --test real -- --ignored --nocapture
//!
//! `CLOVER_PORTS=curl,opus` only builds these. `CLOVER_SHELF` keeps the files.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use clover_cmake::tools;
use clover_libraries::Watch;
use clover_toolchain::build::{Outcome, Request, build};
use clover_toolchain::compiler::{Compiler, find_all};
use clover_toolchain::options::{Options, Ready};
use clover_toolchain::process;
use clover_vcpkg::{Port, Vcpkg, search, system};

const PROGRAMS: &[(&str, &str, &str, &str)] = &[
    (
        "zlib",
        "main.c",
        "#include <stdio.h>\n#include <string.h>\n#include <zlib.h>\n\
         int main(void) {\n    unsigned char out[100];\n    uLongf size = sizeof out;\n    \
         const char *text = \"clover clover clover\";\n    \
         int result = compress(out, &size, (const Bytef *)text, strlen(text));\n    \
         printf(\"%d %d\\n\", result, size < strlen(text));\n}\n",
        "0 1",
    ),
    (
        "jsoncpp",
        "main.cpp",
        "#include <iostream>\n#include <json/json.h>\n\
         int main() {\n    Json::Value value;\n    value[\"leaves\"] = 4;\n    \
         std::cout << value[\"leaves\"].asInt() << '\\n';\n}\n",
        "4",
    ),
    // It needs the first one, and threads.
    (
        "libpng",
        "main.c",
        "#include <png.h>\n#include <stdio.h>\n\
         int main(void) {\n    \
         png_structp png = png_create_write_struct(PNG_LIBPNG_VER_STRING, 0, 0, 0);\n    \
         puts(png ? \"ready\" : \"no\");\n    png_destroy_write_struct(&png, 0);\n}\n",
        "ready",
    ),
];

fn tools() -> Vec<PathBuf> {
    let found = tools::find(&[], None).expect("CMake is needed");
    let git = clover_git::program::find(Path::new("/")).expect("Git is needed");
    let ninja = found.ninja.clone();
    let programs = [Some(found.cmake), ninja, Some(git)];
    let folders = programs.iter().flatten().filter_map(|it| it.parent());
    folders.map(Path::to_owned).collect()
}

fn output(compiler: &Compiler, ready: Ready, name: &str, source: &str) -> String {
    let place = tempfile::Builder::new()
        .prefix("projet été ")
        .tempdir()
        .unwrap();
    let main = place.path().join(name);
    fs::write(&main, source).unwrap();
    let options = Options {
        ready: vec![ready],
        ..Options::default()
    };
    let stop = AtomicBool::new(false);
    let outcome = build(&Request {
        compiler,
        options: &options,
        main: &main,
        files: std::slice::from_ref(&main),
        folder: place.path(),
        output: &place.path().join("built"),
        stop: &stop,
    });
    let program = match outcome.unwrap() {
        Outcome::Built { program, .. } => program,
        Outcome::Failed { problems, details } => panic!("{problems:#?}\n{details}"),
        _ => panic!("nothing was built"),
    };
    let mut path = compiler.library_folders();
    path.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
    let mut command = process::command(&program);
    command.env("PATH", env::join_paths(path).unwrap());
    let finished = process::run(command, &stop);
    finished.unwrap().unwrap().output.trim().to_owned()
}

#[test]
#[ignore = "needs the network"]
fn builds_real_libraries() {
    let kept = env::var_os("CLOVER_SHELF").map(PathBuf::from);
    let folder = tempfile::Builder::new()
        .prefix("shelf é ")
        .tempdir()
        .unwrap();
    let vcpkg = Vcpkg::new(kept.as_deref().unwrap_or(folder.path()));
    vcpkg.get(&Watch::default()).unwrap();
    let ports = vcpkg.ports().unwrap();
    assert!(ports.len() > 2_000, "{}", ports.len());
    assert_eq!(search(&ports, "zlib")[0].name, "zlib");

    let wanted = env::var("CLOVER_PORTS").ok();
    let included = env::var_os("CLOVER_TOOLCHAIN").unwrap_or_default();
    let mut compilers = find_all(Path::new(&included), Path::new(""));
    compilers.retain(Vcpkg::builds_with);
    assert!(!compilers.is_empty(), "this computer has no compiler");
    for compiler in compilers {
        println!("== {} {}", compiler.name(), compiler.target);
        try_with(&compiler, &vcpkg, &ports, wanted.as_deref());
    }
}

fn try_with(compiler: &Compiler, vcpkg: &Vcpkg, ports: &[Port], wanted: Option<&str>) {
    let install = |name: &str| {
        let port = ports.iter().find(|port| port.name == name).unwrap();
        assert!(Vcpkg::fits(port, compiler), "{name}");
        let result = vcpkg.install(port, compiler, &tools(), &Watch::default());
        if let Err(failure) = result {
            panic!("{}\n{}", failure.problem, failure.log);
        }
        let installed = vcpkg.installed(compiler);
        let header = installed.packages[name]
            .main_header(name)
            .map(str::to_owned);
        println!("{name}: {header:?}");
    };
    if let Some(wanted) = wanted {
        wanted.split(',').for_each(install);
        return;
    }
    for (name, main, source, expected) in PROGRAMS {
        install(name);
        let includes = source.lines().filter_map(|line| {
            let name = line.strip_prefix("#include <")?;
            name.strip_suffix('>')
        });
        let ready = vcpkg
            .installed(compiler)
            .ready_for(includes, system(compiler))
            .unwrap();
        assert_eq!(output(compiler, ready, main, source), *expected, "{name}");
    }

    // The one that another needs stays, and goes with it.
    vcpkg.remove("zlib", compiler).unwrap();
    assert!(vcpkg.installed(compiler).has_header("zlib.h"));
    vcpkg.remove("libpng", compiler).unwrap();
    let left = vcpkg.installed(compiler);
    assert!(!left.has_header("zlib.h") && left.has_header("json/json.h"));
    vcpkg.remove("jsoncpp", compiler).unwrap();
    assert!(vcpkg.installed(compiler).packages.is_empty());
}
