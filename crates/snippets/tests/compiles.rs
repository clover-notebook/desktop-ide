//! Compiles every snippet of the app as someone gets it, in old and new standards.

use std::fmt::Write;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use clover_snippets::body::{Context, expand};
use clover_snippets::builtin;
use clover_toolchain::build::{Outcome, Request, build};
use clover_toolchain::compiler::find_all;
use clover_toolchain::options::{CStandard, CppStandard, Options, Strictness};

/// Those that belong outside of functions.
const OUTSIDE: &[&str] = &[
    "fn", "struct", "enum", "inc", "incl", "guard", "once", "def", "ifdef", "class", "ns", "tem",
];

fn try_all(is_cpp: bool, year: u32, options: &Options) {
    let context = Context {
        step: "\t".into(),
        selection: "count = count + 1;".into(),
        ..Context::default()
    };
    let names = "int condition = 0, count = 3, value = 1, items[3] = {1, 2, 3}";
    let mut source = String::from(if is_cpp {
        "#include <exception>\n#include <iostream>\n#include <memory>\nstruct Type {};\n"
    } else {
        "#include <stdio.h>\n#include <stdlib.h>\n"
    });
    let mut starts = Vec::new();
    let own_name = regex::Regex::new(r"\b(Name|name|NAME|HEADER_H)\b").unwrap();
    for (index, snippet) in builtin::all(is_cpp, year).iter().enumerate() {
        let word = snippet.words.first().map(String::as_str);
        let mut text = expand(&snippet.body, &context).text;
        match word {
            // The header isn't there, and a file has only one of these.
            Some("incl" | "once") => continue,
            Some("main" | "mainargs") => {
                starts.push(text);
                continue;
            }
            // A template needs what comes after it.
            Some("tem") => text += "struct Of { T value; };",
            Some("enum") => text = text.replacen('\t', &format!("\tFIRST{index}"), 1),
            Some("switch") => text = text.replace("first", "1"),
            Some("lam") => text = format!("auto call = {text};\n(void)call;"),
            Some("cout") => text = text.replace("<<  <<", "<< 1 <<"),
            Some("alloc") => text += "\nfree(values);",
            _ => {}
        }
        // The names of functions and types would meet otherwise.
        let is_outside = word.is_some_and(|word| OUTSIDE.contains(&word));
        if is_outside {
            let text = own_name.replace_all(&text, format!("${{1}}{index}"));
            let _ = writeln!(source, "{text}\n");
        } else if snippet.name == "namespace" {
            let text = text.replace("count = count + 1;", "extern int count;");
            let _ = writeln!(source, "{text}\n");
        } else {
            // C before 1999 only knows declarations at the start.
            let _ = writeln!(
                source,
                "int try{index}(void);\nint try{index}(void)\n{{\n{names}, i = 0;\n(void)condition; (void)count; (void)value; (void)items; (void)i;\n{text}\nreturn 0;\n}}\n"
            );
        }
    }
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    let of = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .unwrap_or_default()
    };
    let compilers = find_all(&of("CLOVER_TOOLCHAIN"), &of("CLOVER_SAFE_BOX"));
    assert!(!compilers.is_empty(), "this computer has no compiler");
    for (index, start) in starts.iter().enumerate() {
        let main = root.join(format!("try{index}.{}", if is_cpp { "cpp" } else { "c" }));
        let source = format!("{source}\n{start}\n").replace(
            "(int argc, char *argv[])\n{",
            "(int argc, char *argv[])\n{\n(void)argc; (void)argv;",
        );
        clover_workspace::files::create_file(&main, &source).unwrap();
        for compiler in &compilers {
            let outcome = build(&Request {
                compiler,
                options: &clover_project::Project::default().options(root, options),
                main: &main,
                files: std::slice::from_ref(&main),
                folder: root,
                output: &root.join("out").join("program"),
                stop: &AtomicBool::new(false),
            });
            let is_fine = matches!(&outcome, Ok(Outcome::Built { .. }));
            assert!(is_fine, "{}: {outcome:#?}\n{source}", compiler.name());
        }
    }
}

#[test]
fn every_snippet_is_right() {
    for (standard, year) in [(CStandard::C90, 1990), (CStandard::C23, 2023)] {
        let options = Options {
            c_standard: standard,
            strictness: Strictness::Relaxed,
            ..Options::default()
        };
        try_all(false, year, &options);
    }
    for standard in [CppStandard::Cpp14, CppStandard::Cpp23] {
        let options = Options {
            cpp_standard: standard,
            strictness: Strictness::Relaxed,
            ..Options::default()
        };
        try_all(true, 2023, &options);
    }
}
