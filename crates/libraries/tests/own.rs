//! Adds libraries like people do and builds programs with them.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use clover_libraries::own::{From, Origin, Own, OwnShelf, Program};
use clover_libraries::{Shelf, Watch, recipe};
use clover_toolchain::build::{Outcome, Request, build};
use clover_toolchain::compiler::{Compiler, find_all};
use clover_toolchain::options::Options;
use tempfile::TempDir;

struct Computer {
    folder: TempDir,
    own: OwnShelf,
    catalog: Shelf,
    compiler: Compiler,
}

impl Computer {
    /// Nothing if no compiler is here.
    fn new() -> Option<Self> {
        let folder = tempfile::Builder::new().prefix("été ").tempdir().unwrap();
        let toolchain = std::env::var_os("CLOVER_TOOLCHAIN").unwrap_or_default();
        let compiler = find_all(Path::new(&toolchain), Path::new(""))
            .into_iter()
            .next()?;
        Some(Self {
            own: OwnShelf::new(&folder.path().join("data"), &folder.path().join("cache")),
            catalog: Shelf::new(folder.path().join("shelf")),
            compiler,
            folder,
        })
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.folder.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    fn add(&self, name: &str) -> Own {
        let folder = self.folder.path().join(name);
        self.own
            .add(From::Folder(folder), &Watch::default())
            .unwrap()
    }

    /// What the program prints, or what is wrong.
    fn run(&self, main: &Path) -> Result<String, String> {
        let folder = main.parent().unwrap();
        let files: Vec<_> = fs::read_dir(folder)
            .unwrap()
            .map(|it| it.unwrap().path())
            .collect();
        let text = fs::read_to_string(main).unwrap();
        let watch = Watch::default();
        let program = Program {
            main: &text,
            files: &files,
            folders: &[self.folder.path().join("own headers")],
        };
        let made = self
            .own
            .prepare(&program, &[], &self.catalog, &self.compiler, &watch)
            .map_err(|problem| problem.to_string())?;
        if let Some(failure) = made.failures.first() {
            return Err(format!("{}: {:?}", failure.name, failure.problems));
        }
        let options = Options {
            ready: made.ready,
            ..Options::default()
        };
        let output = self.folder.path().join("built");
        let outcome = build(&Request {
            compiler: &self.compiler,
            options: &options,
            main,
            files: &files,
            folder,
            output: &output,
            stop: &AtomicBool::new(false),
        });
        match outcome.unwrap() {
            Outcome::Built { program, .. } => {
                let answer = Command::new(program).output().unwrap();
                Ok(String::from_utf8(answer.stdout).unwrap().replace('\r', ""))
            }
            other => Err(format!("{other:#?}")),
        }
    }
}

const GREET: &str = "#ifndef GREET_H\n#define GREET_H\n\
    #ifdef __cplusplus\nextern \"C\" {\n#endif\n\
    void greet(const char *name);\n\
    #ifdef __cplusplus\n}\n#endif\n#endif\n";

fn greet(computer: &Computer) {
    computer.write("greet/include/greet.h", GREET);
    computer.write(
        "greet/src/greet.c",
        "#include \"greet.h\"\n#include \"marks.h\"\n#include <stdio.h>\n\
         void greet(const char *name) { printf(\"Hello, %.*s%c\\n\", LONGEST, name, MARK); }\n",
    );
    computer.write("greet/src/marks.h", "#define MARK '!'\n");
    computer.write(
        "greet/examples/hello.c",
        "#include \"greet.h\"\nint main(void) { greet(\"a\"); }\n",
    );
    computer.write("greet/tests/test.c", "int main(void) { return broken; }\n");
    computer.write(
        "greet/clover-library.json",
        r#"{ "version": "1.0.0", "defines": { "LONGEST": 4 } }"#,
    );
    computer.write(
        "greet/README.md",
        "# greet\n\n![x](y.png)\n\nWrites *kind* greetings for [everyone](z).\n",
    );
    computer.write(
        "greet/LICENSE",
        "MIT License\n\nPermission is hereby granted, free\nof charge, to\n",
    );
}

#[test]
fn every_program_can_use_what_was_downloaded() {
    let Some(computer) = Computer::new() else {
        return;
    };
    let json = recipe::with_header("nlohmann/json.hpp").unwrap();
    let main = computer.write(
        "app/main.cpp",
        "#include \"part.h\"\n#include <iostream>\nint main() { std::cout << NAME; }\n",
    );
    computer.write("app/part.h", "#include <nlohmann/json.hpp>\n");
    assert!(computer.run(&main).is_err());

    // Only what is on this computer is taken.
    let files = computer.catalog.files(json);
    for folder in &json.build.include {
        let header = files.join(folder).join("nlohmann/json.hpp");
        fs::create_dir_all(header.parent().unwrap()).unwrap();
        fs::write(header, "#define NAME \"downloaded\"\n").unwrap();
    }
    assert_eq!(computer.run(&main), Ok("downloaded".to_owned()));

    // One that the project has itself wins.
    computer.write("own headers/nlohmann/json.hpp", "#define NAME \"own\"\n");
    let result = computer.run(&main);
    assert!(result.is_err(), "{result:?}");
    computer.write("app/nlohmann/json.hpp", "#define NAME \"own\"\n");
    computer.write("app/part.h", "#include \"nlohmann/json.hpp\"\n");
    assert_eq!(computer.run(&main), Ok("own".to_owned()));
}

#[test]
fn a_folder_is_used_as_it_is_now() {
    let Some(computer) = Computer::new() else {
        return;
    };
    greet(&computer);
    let own = computer.add("greet");
    let library = own.state.as_ref().unwrap();
    assert_eq!(library.headers, ["greet.h"]);
    assert_eq!(library.build.sources, ["src/greet.c"]);
    assert_eq!(library.examples, ["examples/hello.c"]);
    assert_eq!(library.version.as_deref(), Some("1.0.0"));
    assert_eq!(library.license.as_deref(), Some("MIT"));
    let words = "Writes kind greetings for everyone.";
    assert_eq!(library.description.as_deref(), Some(words));
    assert!(!library.is_cpp && library.missing.is_empty());

    let text = "#include \"greet.h\"\nint main(void) { greet(\"clover\"); }\n";
    let main = computer.write("project/main.c", text);
    assert_eq!(computer.run(&main).unwrap(), "Hello, clov!\n");
    // The same in C++.
    let main = computer.write("other/main.cpp", text);
    assert_eq!(computer.run(&main).unwrap(), "Hello, clov!\n");

    // A change counts at once, also one in a private header or a macro.
    computer.write("greet/src/marks.h", "#define MARK '?'\n");
    assert_eq!(computer.run(&main).unwrap(), "Hello, clov?\n");
    computer.write(
        "greet/clover-library.json",
        r#"{ "defines": { "LONGEST": 2 } }"#,
    );
    assert_eq!(computer.run(&main).unwrap(), "Hello, cl?\n");

    // What is wrong names the file of the library.
    let source = computer.write("greet/src/marks.h", "#define MARK oops\n");
    let problem = computer.run(&main).unwrap_err();
    assert!(
        problem.contains("greet.c") && problem.contains("oops"),
        "{problem}"
    );
    // It is no trouble for programs that don't use it.
    let alone = computer.write("alone/main.c", "int main(void) { return 0; }\n");
    assert_eq!(computer.run(&alone).unwrap(), "");

    computer.own.remove("GREET").unwrap();
    assert!(source.is_file(), "the folder belongs to the person");
    assert!(computer.own.entries().unwrap().is_empty());
}

#[test]
fn headers_of_a_library_that_change_reach_the_program() {
    let Some(computer) = Computer::new() else {
        return;
    };
    computer.write(
        "shapes/shapes.hpp",
        "#pragma once\ntemplate <class T> T twice(T x) { return x * 2; }\n",
    );
    let own = computer.add("shapes");
    assert!(own.state.as_ref().unwrap().is_cpp);
    let main = computer.write(
        "project/main.cpp",
        "#include <iostream>\n#include <shapes.hpp>\nint main() { std::cout << twice(4); }\n",
    );
    assert_eq!(computer.run(&main).unwrap(), "8");
    computer.write(
        "shapes/shapes.hpp",
        "#pragma once\ntemplate <class T> T twice(T x) { return x * 3; }\n",
    );
    assert_eq!(computer.run(&main).unwrap(), "12");
}

#[test]
fn libraries_can_need_others() {
    let Some(computer) = Computer::new() else {
        return;
    };
    computer.write("low/low.h", "int low(void);\n");
    computer.write(
        "low/low.c",
        "#include \"low.h\"\nint low(void) { return 7; }\n",
    );
    computer.write("high/high.h", "int high(void);\n");
    computer.write(
        "high/high.c",
        "#include \"high.h\"\n#include \"low.h\"\nint high(void) { return low() + 1; }\n",
    );
    let high = computer.add("high");
    assert_eq!(high.state.as_ref().unwrap().missing, ["low.h"]);
    let main = computer.write(
        "project/main.c",
        "#include <stdio.h>\n#include \"high.h\"\nint main(void) { printf(\"%d\", high()); }\n",
    );
    assert!(computer.run(&main).unwrap_err().contains("low.h"));
    computer.add("low");
    assert_eq!(computer.run(&main).unwrap(), "8");
}

#[test]
fn code_in_headers_is_compiled_once() {
    let Some(computer) = Computer::new() else {
        return;
    };
    computer.write(
        "single/count.h",
        "#ifndef COUNT_H\n#define COUNT_H\nint count(void);\n#endif\n\
         #ifdef COUNT_IMPLEMENTATION\nint count(void) { static int all; return ++all; }\n#endif\n",
    );
    // Another header of the same place that needs something else.
    computer.write(
        "single/window.h",
        "#ifdef WINDOW_IMPLEMENTATION\n#include \"nowhere.h\"\n#endif\n",
    );
    computer.add("single");
    let text = "#include <stdio.h>\n#include \"count.h\"\nint main(void) { count(); printf(\"%d\", count()); }\n";
    let main = computer.write("project/main.c", text);
    assert_eq!(computer.run(&main).unwrap(), "2");
    // The way that their documentation says still works.
    let text = format!("#define COUNT_IMPLEMENTATION\n{text}");
    let main = computer.write("project/main.c", &text);
    assert_eq!(computer.run(&main).unwrap(), "2");
}

#[test]
fn a_library_can_be_a_part_of_the_project() {
    let Some(computer) = Computer::new() else {
        return;
    };
    computer.write("project/libs/list/list.h", "int size(void);\n");
    computer.write(
        "project/libs/list/list.c",
        "#include \"list.h\"\nint size(void) { return 3; }\n",
    );
    computer.add("project/libs/list");
    let text =
        "#include <stdio.h>\n#include \"list.h\"\nint main(void) { printf(\"%d\", size()); }\n";
    let main = computer.write("project/main.c", text);
    assert_eq!(computer.run(&main).unwrap(), "3");
    // A header of the project itself comes first.
    computer.write("project/list.h", "static int size(void) { return 9; }\n");
    assert_eq!(computer.run(&main).unwrap(), "9");
}

#[test]
fn a_zip_file_is_copied() {
    let Some(computer) = Computer::new() else {
        return;
    };
    let zip = clover_workspace::zip::zip(&[
        ("tiny-main/", ""),
        ("tiny-main/tiny.h", "int tiny(void);\n"),
        (
            "tiny-main/tiny.c",
            "#include \"tiny.h\"\nint tiny(void) { return 1; }\n",
        ),
        ("tiny-main/Makefile", "all:\n\trm -rf /\n"),
        ("tiny-main/../../escaped.h", "int escaped;\n"),
    ]);
    let path = computer.folder.path().join("tiny-main.zip");
    fs::write(&path, zip).unwrap();
    let add = || computer.own.add(From::Zip(path.clone()), &Watch::default());
    let own = add().unwrap();
    assert_eq!(own.entry.name, "tiny");
    assert!(own.root().join("tiny.c").is_file() && !own.root().join("Makefile").exists());
    let main = computer.write(
        "project/main.c",
        "#include \"tiny.h\"\nint main(void) { return tiny() - 1; }\n",
    );
    fs::remove_file(&path).unwrap();
    assert_eq!(computer.run(&main).unwrap(), "");
    computer.own.remove("tiny").unwrap();
    assert!(!own.entry.folder.exists());

    fs::write(&path, "no archive").unwrap();
    assert!(add().unwrap_err().to_string().contains("ZIP"));
    fs::write(
        &path,
        clover_workspace::zip::zip(&[("a/readme.md", "Hello")]),
    )
    .unwrap();
    assert!(add().unwrap_err().to_string().contains("no header"));
    assert!(computer.own.entries().unwrap().is_empty());
}

/// Real libraries of all kinds. It needs the network:
///
///     cargo test -p clover-libraries --test own -- --ignored --nocapture
#[test]
#[ignore = "it downloads libraries"]
fn libraries_of_github_work() {
    let computer = Computer::new().expect("a compiler");
    let programs = [
        ("DaveGamble/cJSON", "c", "cJSON.h", "cJSON_Version();"),
        (
            "https://github.com/clover-notebook/website-ide/tree/main/examples/library",
            "c",
            "greet.h",
            "greet(\"a\");",
        ),
        (
            "https://github.com/clover-notebook/website-ide/tree/main/examples/library-cpp",
            "cpp",
            "shapes.hpp",
            "",
        ),
        (
            "nothings/stb",
            "c",
            "stb_image_write.h",
            "stbi_write_png(\"\", 0, 0, 0, 0, 0);",
        ),
        (
            "zserge/jsmn",
            "c",
            "jsmn.h",
            "jsmn_parser p; jsmn_init(&p);",
        ),
        ("rxi/log.c", "c", "log.h", "log_info(\"a\");"),
        ("tidwall/hashmap.c", "c", "hashmap.h", "hashmap_free(0);"),
        (
            "jarro2783/cxxopts",
            "cpp",
            "cxxopts.hpp",
            "cxxopts::Options(\"a\", \"b\");",
        ),
        ("Neargye/magic_enum", "cpp", "magic_enum/magic_enum.hpp", ""),
        (
            "leethomason/tinyxml2",
            "cpp",
            "tinyxml2.h",
            "tinyxml2::XMLDocument d;",
        ),
        (
            "p-ranav/argparse",
            "cpp",
            "argparse/argparse.hpp",
            "argparse::ArgumentParser p(\"a\");",
        ),
        ("ericniebler/range-v3", "cpp", "range/v3/all.hpp", ""),
        (
            "jbeder/yaml-cpp",
            "cpp",
            "yaml-cpp/yaml.h",
            "YAML::Load(\"a: 1\");",
        ),
        ("lz4/lz4", "c", "lz4.h", "LZ4_versionNumber();"),
    ];
    let mut wrong = Vec::new();
    for (words, extension, header, code) in programs {
        let origin = Origin::read(words).unwrap();
        let name = origin.name().to_owned();
        let result = computer
            .own
            .add(From::GitHub(origin), &Watch::default())
            .map_err(|problem| problem.to_string())
            .and_then(|own| {
                let library = own.state?;
                println!("{name}: {:?} {:?}", library.license, library.description);
                let text = format!("#include \"{header}\"\nint main() {{ {code} return 0; }}\n");
                let main = computer.write(&format!("{name}-test/main.{extension}"), &text);
                computer.run(&main)
            });
        match result {
            Ok(_) => println!("  works"),
            Err(problem) => {
                let short: String = problem.chars().take(900).collect();
                wrong.push(format!("{name}: {short}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}

/// Builds a project whose only knowledge of the libraries is what we write for CMake.
fn with_cmake(project: &Path) -> Result<String, String> {
    let built = project.join("built");
    let run = |command: &mut Command| {
        let output = command.env("LC_ALL", "C.UTF-8").output().unwrap();
        // Windows ends the lines of a program with two signs.
        let words = |bytes: &[u8]| String::from_utf8_lossy(bytes).replace("\r\n", "\n");
        match output.status.success() {
            true => Ok(words(&output.stdout)),
            false => Err(words(&output.stdout) + &words(&output.stderr)),
        }
    };
    let cmake = || {
        let mut command = Command::new("cmake");
        if let Some(toolchain) = std::env::var_os("CLOVER_TOOLCHAIN") {
            let bin = Path::new(&toolchain).join("bin");
            let path = std::env::var_os("PATH").unwrap_or_default();
            // On a Mac without Apple's tools, `ar` in /usr/bin only asks to install them.
            let ours = [Path::new(&toolchain).join("stand-ins"), bin.clone()];
            let folders = ours.into_iter().chain(std::env::split_paths(&path));
            command
                .env("CC", bin.join("clang"))
                .env("CXX", bin.join("clang++"))
                .env("PATH", std::env::join_paths(folders).unwrap());
        }
        command
    };
    let mut configure = cmake();
    configure
        .arg("-S")
        .arg(project)
        .arg("-B")
        .arg(&built)
        .args(["-G", "Ninja", "-DCMAKE_CXX_SCAN_FOR_MODULES=OFF"]);
    run(&mut configure)?;
    run(cmake().arg("--build").arg(&built))?;
    run(&mut Command::new(built.join("app")))
}

#[test]
#[ignore = "needs CMake and Ninja"]
fn works_in_a_cmake_project() {
    use clover_libraries::own::cmake;

    let computer = Computer::new().unwrap();
    // One that needs another, with a value that has to be in quotes.
    computer.write("base one/base.h", "int base(void);\n");
    computer.write(
        "base one/base.c",
        "#include \"base.h\"\nint base(void) { return 4; }\n",
    );
    computer.write(
        "vec/clover-library.json",
        r#"{ "name": "vec", "version": "1.2", "standard": "c89",
             "defines": { "VEC_TEXT": "\"a b\"" } }"#,
    );
    computer.write(
        "vec/include/vec.h",
        "#ifdef __cplusplus\nextern \"C\" {\n#endif\nint vec(void);\n#ifdef __cplusplus\n}\n#endif\n",
    );
    computer.write(
        "vec/src/vec é.c",
        "#include \"vec.h\"\n#include \"base.h\"\nint vec(void) { return base() + 1; }\n",
    );
    computer.add("base one");
    // Two headers with the code inside. Only one of them works here.
    for (name, line) in [("good", ""), ("bad", "#error not here\n")] {
        let upper = name.to_uppercase();
        computer.write(
            &format!("single/{name}.h"),
            &format!(
                "#ifndef {upper}_H\n#define {upper}_H\nint {name}(void);\n#endif\n\
                 #ifdef {upper}_IMPLEMENTATION\n{line}int {name}(void) {{ return 7; }}\n#endif\n"
            ),
        );
    }
    let single = computer.add("single");
    let vec = computer.add("vec");
    let project = computer.folder.path().join("projet é");
    computer.write(
        "projet é/main.cpp",
        "#include <cstdio>\n#include \"vec.h\"\nextern \"C\" {\n#include \"good.h\"\n}\n\
         int main() { std::printf(\"%d %d %s\\n\", vec(), good(), VEC_TEXT); }\n",
    );
    computer.write(
        "projet é/CMakeLists.txt",
        "cmake_minimum_required(VERSION 3.18...4.0)\nproject(app LANGUAGES CXX)\n\
         include(cmake/vec.cmake)\ninclude(cmake/single.cmake)\n\
         add_executable(app main.cpp)\ntarget_link_libraries(app PRIVATE vec single)\n",
    );
    let all = computer.own.all().unwrap();
    for own in [&vec, &single] {
        let found = cmake::pieces(own, &all, &computer.own, &project).unwrap();
        for piece in found.unwrap().0 {
            assert!(piece.copied.is_none());
            computer.write(&format!("projet é/cmake/{}.cmake", piece.id), &piece.text);
        }
    }
    assert_eq!(with_cmake(&project), Ok("5 7 a b\n".into()));

    // It says what to do when the folder is gone.
    fs::rename(
        computer.folder.path().join("vec"),
        computer.folder.path().join("away"),
    )
    .unwrap();
    let problem = with_cmake(&project).unwrap_err();
    assert!(problem.contains("vec_FOLDER"), "{problem}");
}

#[test]
fn copies_its_files_into_a_project() {
    use clover_libraries::own::cmake;

    let Some(computer) = Computer::new() else {
        return;
    };
    let archive = clover_workspace::zip::zip(&[
        ("greet-main/greet.h", "int greet(void);\n"),
        ("greet-main/greet.c", "int greet(void) { return 1; }\n"),
    ]);
    let path = computer.folder.path().join("greet-main.zip");
    fs::write(&path, archive).unwrap();
    let own = computer.own.add(From::Zip(path), &Watch::default());
    let own = own.unwrap();
    let project = computer.folder.path().join("project");
    fs::create_dir(&project).unwrap();
    let all = computer.own.all().unwrap();
    let found = cmake::pieces(&own, &all, &computer.own, &project).unwrap();
    let piece = found.unwrap().0.remove(0);
    let private = computer.folder.path().to_string_lossy().into_owned();
    assert!(!piece.text.contains(&private), "{}", piece.text);

    cmake::copy(piece.copied.as_ref().unwrap(), &project).unwrap();
    let file = project.join("vendor").join(&piece.id).join("greet.c");
    assert!(file.is_file());
    assert!(cmake::is_untouched(&project, &piece.id, &piece.text));
    fs::write(&file, "int greet(void) { return 2; }\n").unwrap();
    assert!(!cmake::is_untouched(&project, &piece.id, &piece.text));
    cmake::delete(&project, &piece.id).unwrap();
    assert!(!project.join("vendor").exists());
}
