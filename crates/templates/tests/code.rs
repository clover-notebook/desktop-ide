//! Compiles new classes, headers and source files in old and new standards.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use clover_templates::code::{Folders, Kind, Style, Wish, files};
use clover_toolchain::build::{Outcome, Request, build};
use clover_toolchain::compiler::find_all;
use clover_toolchain::language::Language;
use clover_toolchain::options::{CStandard, CppStandard, Options, Strictness};

fn try_it(wish: &Wish, main: &str, options: &Options) {
    let folder = tempfile::Builder::new().prefix("été 2 ").tempdir().unwrap();
    let root = folder.path();
    let folders = Folders {
        source: root.join("src"),
        header: root.join("include").join("game"),
    };
    let mut all = files(wish, &folders, &[root.join("include")]);
    if wish.kind == Kind::Pair {
        // What someone writes next.
        let (header, source) = (&mut all[0].1, "int answer(void) { return 42; }\n");
        let end = header.rfind("\n#endif").unwrap_or(header.len());
        header.insert_str(end, "int answer(void);\n");
        all[1].1 += source;
    }
    all.push((folders.source.join("main.cpp"), main.into()));
    if wish.language == Language::C {
        all.last_mut().unwrap().0.set_extension("c");
    }
    for (path, text) in &all {
        clover_workspace::files::create_file(path, text).unwrap();
    }
    let options = clover_project::Project::default().options(root, options);
    let paths: Vec<PathBuf> = all.iter().map(|(path, _)| path.clone()).collect();
    let of = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .unwrap_or_default()
    };
    let compilers = find_all(&of("CLOVER_TOOLCHAIN"), &of("CLOVER_SAFE_BOX"));
    assert!(!compilers.is_empty(), "this computer has no compiler");
    for compiler in &compilers {
        let outcome = build(&Request {
            compiler,
            options: &options,
            main: &all.last().unwrap().0,
            files: &paths,
            folder: root,
            output: &root.join("out").join("program"),
            stop: &AtomicBool::new(false),
        });
        let is_fine =
            matches!(&outcome, Ok(Outcome::Built { warnings, .. }) if warnings.is_empty());
        assert!(
            is_fine,
            "{wish:?} with {}: {outcome:#?}\n{all:#?}",
            compiler.name()
        );
    }
}

fn wish(kind: Kind, language: Language, once: bool) -> Wish {
    Wish {
        kind,
        name: "PlayerCard".into(),
        language,
        namespace: String::new(),
        style: Style {
            once,
            ..Style::of(language, &[], &[])
        },
        indent: "\t".into(),
        cpp_standard: CppStandard::default(),
    }
}

#[test]
fn classes_compile_in_every_namespace() {
    let standards = [CppStandard::Cpp98, CppStandard::Cpp11, CppStandard::Cpp17];
    for (index, cpp_standard) in standards.into_iter().enumerate() {
        for namespace in ["", "game", "game::parts"] {
            let class = Wish {
                namespace: namespace.into(),
                cpp_standard,
                ..wish(Kind::Class, Language::Cpp, index % 2 == 0)
            };
            let name = [namespace, "PlayerCard"].join("::");
            let main = format!(
                "#include \"game/player_card.hpp\"\n\nint main() {{\n    {} card;\n    (void)card;\n}}\n",
                name.trim_start_matches("::")
            );
            let options = Options {
                cpp_standard,
                strictness: Strictness::Expert,
                ..Options::default()
            };
            try_it(&class, &main, &options);
        }
    }
}

#[test]
fn headers_in_c_compile_with_their_source() {
    for (c_standard, once) in [(CStandard::C90, false), (CStandard::C17, true)] {
        let main = "#include \"game/PlayerCard.h\"\n#include \"game/PlayerCard.h\"\n\nint main(void) {\n    return answer() - 42;\n}\n";
        let options = Options {
            c_standard,
            strictness: Strictness::Expert,
            ..Options::default()
        };
        try_it(&wish(Kind::Pair, Language::C, once), main, &options);
    }
}
