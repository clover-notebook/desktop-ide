//! New files for the code of a project, written the way that its other files are.

use std::path::{Path, PathBuf};

use clover_project::includes;
use clover_toolchain::language::{self, Language};
use clover_toolchain::options::CppStandard;
use clover_words::t;

use crate::names;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A header and its source file.
    Pair,
    Class,
    Header,
    Source,
}

impl Kind {
    pub const ALL: [Self; 4] = [Self::Pair, Self::Class, Self::Header, Self::Source];

    pub fn has_header(self) -> bool {
        self != Self::Source
    }

    pub fn has_source(self) -> bool {
        self != Self::Header
    }
}

/// How a project writes its files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    pub source: &'static str,
    pub header: &'static str,
    /// `#pragma once`, not the three lines with a macro.
    pub once: bool,
    /// Files are called `HttpServer`, not `http_server`.
    pub capitals: bool,
}

/// The ending that most files have. The first of them wins if none has more.
fn most(paths: &[&str], endings: &[&'static str]) -> &'static str {
    let count = |ending: &str| {
        let has_it = |path: &&&str| path.rsplit_once('.').is_some_and(|it| it.1 == ending);
        paths.iter().filter(has_it).count()
    };
    let mut best = endings[0];
    for ending in &endings[1..] {
        if count(ending) > count(best) {
            best = ending;
        }
    }
    best
}

impl Style {
    /// `paths` are the files of the project, and `headers` the texts of some headers.
    pub fn of(language: Language, paths: &[&str], headers: &[String]) -> Self {
        let is_cpp = language == Language::Cpp;
        let has_c = paths.iter().any(|path| path.ends_with(".c"));
        let header = match (is_cpp, has_c) {
            (false, _) => "h",
            // Beside C, `.h` says nothing about how the C++ headers are called.
            (true, true) => most(paths, &["hpp", "hh", "hxx"]),
            (true, false) => most(paths, &["hpp", "h", "hh", "hxx"]),
        };
        let once = headers
            .iter()
            .filter(|text| text.contains("#pragma once"))
            .count();
        let guarded = headers
            .iter()
            .filter(|text| !text.contains("#pragma once") && text.contains("#ifndef"))
            .count();
        let stems = paths.iter().filter_map(|path| {
            let name = path.rsplit('/').next()?;
            let (stem, ending) = name.rsplit_once('.')?;
            let is_code = ["c", "cpp", "cc", "cxx", "h", "hpp", "hh", "hxx"].contains(&ending);
            (is_code && stem != "main").then_some(stem)
        });
        let (capital, all) = stems.fold((0, 0), |(capital, all), stem| {
            let is_capital = stem.starts_with(|first: char| first.is_ascii_uppercase());
            (capital + usize::from(is_capital), all + 1)
        });
        Self {
            source: if is_cpp {
                most(paths, &["cpp", "cc", "cxx"])
            } else {
                "c"
            },
            header,
            once: if once == guarded {
                is_cpp
            } else {
                once > guarded
            },
            capitals: capital * 2 > all,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Wish {
    pub kind: Kind,
    /// Of the class, or of the files.
    pub name: String,
    pub language: Language,
    /// Such as `game::parts`, or nothing.
    pub namespace: String,
    pub style: Style,
    /// One step to the right.
    pub indent: String,
    pub cpp_standard: CppStandard,
}

/// A standard of this kind, also with the additions of GNU.
fn is_one_of(standard: CppStandard, years: &[&str]) -> bool {
    years.iter().any(|year| standard.id().ends_with(year))
}

/// Where new files go: the folder for sources and the one for headers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folders {
    pub source: PathBuf,
    pub header: PathBuf,
}

impl Folders {
    /// Proposes them for someone who is in `folder`. `files` are those of the project.
    pub fn of(root: &Path, folder: &Path, files: &[PathBuf]) -> Self {
        let places = |is_wanted: fn(&Path) -> bool| {
            let mut places: Vec<&Path> = files
                .iter()
                .filter(|path| is_wanted(path))
                .filter_map(|path| path.parent())
                .collect();
            places.sort();
            places.dedup();
            places
        };
        let sources = places(|path| language::of_source(path).is_some());
        let headers = places(language::is_header);
        let only = |places: &[&Path]| match places {
            [place] => Some(place.to_path_buf()),
            _ => None,
        };
        let has = |places: &[&Path], folder: &Path| places.contains(&folder);
        // Nobody is anywhere yet, so the code of the project says more.
        let is_outside = folder == root && !has(&sources, root) && !has(&headers, root);
        let folder = match is_outside {
            true => {
                let usual = root.join("src");
                let usual = sources
                    .iter()
                    .any(|it| it.starts_with(&usual))
                    .then_some(usual);
                usual.or(only(&sources)).unwrap_or(folder.to_owned())
            }
            false => folder.to_owned(),
        };
        let (has_sources, has_headers) = (has(&sources, &folder), has(&headers, &folder));
        let include = root.join("include");
        // Between `include` and the headers there is often the name of the project.
        let of_headers = only(&headers).filter(|place| place.starts_with(&include));
        let of_headers = of_headers.or(include.is_dir().then_some(include));
        Self {
            header: match of_headers {
                Some(place) if has_sources && !has_headers => place,
                _ => folder.clone(),
            },
            source: match only(&sources) {
                Some(place) if has_headers && !has_sources => place,
                _ => folder,
            },
        }
    }
}

/// Every new file with its text, headers first.
pub fn files(
    wish: &Wish,
    folders: &Folders,
    include_folders: &[PathBuf],
) -> Vec<(PathBuf, String)> {
    let mut files = Vec::new();
    let mut include = None;
    if wish.kind.has_header() {
        let path = folders.header.join(header_name(wish));
        include = includes::name_from(&folders.source, &path, include_folders);
        files.push((path, header(wish)));
    }
    if wish.kind.has_source() {
        let path = folders.source.join(source_name(wish));
        files.push((path, source(wish, include.as_deref())));
    }
    files
}

/// Why a name can't be used, if it can't.
pub fn problem(wish: &Wish) -> Option<String> {
    let name = wish.name.as_str();
    if name.is_empty() {
        return Some(t("Write a name.").into());
    }
    if wish.kind == Kind::Class {
        if !names::is_word(name) {
            return Some(t("A class can only have letters, digits and _ in its name.").into());
        }
        if names::is_keyword(name) {
            return Some(t!("“{name}” already means something in C++.", name));
        }
    } else if let Some(problem) = clover_workspace::names::problem(name) {
        return Some(problem.into());
    }
    if wish.kind.has_header() && names::is_standard_header(&stem(wish)) {
        let stem = stem(wish);
        return Some(t!(
            "C has a header called {stem}.h, which programs could find in its place. Choose another name.",
            stem
        ));
    }
    let mut parts = wish.namespace.split("::");
    let is_fine = |part: &str| names::is_word(part) && !names::is_keyword(part);
    if !wish.namespace.is_empty() && !parts.all(is_fine) {
        return Some("Write a namespace such as game or game::parts.".into());
    }
    None
}

/// The name of the files, without an ending.
pub fn stem(wish: &Wish) -> String {
    if wish.kind != Kind::Class || wish.style.capitals {
        return wish.name.clone();
    }
    let letters: Vec<char> = wish.name.chars().collect();
    let mut stem = String::new();
    for (at, letter) in letters.iter().enumerate() {
        let before = at.checked_sub(1).map(|at| letters[at]);
        let after = letters.get(at + 1);
        // "HTTPServer" is "http_server".
        let is_start = letter.is_ascii_uppercase()
            && before.is_some_and(|before| {
                before.is_ascii_lowercase()
                    || before.is_ascii_digit()
                    || (before.is_ascii_uppercase() && after.is_some_and(char::is_ascii_lowercase))
            });
        if is_start {
            stem.push('_');
        }
        stem.push(letter.to_ascii_lowercase());
    }
    stem
}

pub fn header_name(wish: &Wish) -> String {
    format!("{}.{}", stem(wish), wish.style.header)
}

pub fn source_name(wish: &Wish) -> String {
    format!("{}.{}", stem(wish), wish.style.source)
}

/// The lines around everything that a namespace holds.
fn within(wish: &Wish, inside: &str) -> String {
    let namespace = &wish.namespace;
    if namespace.is_empty() || wish.language == Language::C {
        return inside.to_owned();
    }
    let inside = if inside.is_empty() {
        "\n".to_owned()
    } else {
        format!("\n{inside}\n")
    };
    // C++17 brought names with `::` here.
    let joins = !is_one_of(wish.cpp_standard, &["98", "03", "11", "14"]);
    if joins || !namespace.contains("::") {
        return format!("namespace {namespace} {{\n{inside}}} // namespace {namespace}\n");
    }
    let parts: Vec<&str> = namespace.split("::").collect();
    let open: String = parts
        .iter()
        .map(|part| format!("namespace {part} {{\n"))
        .collect();
    let close: String = parts
        .iter()
        .rev()
        .map(|part| format!("}} // namespace {part}\n"))
        .collect();
    format!("{open}{inside}{close}")
}

pub fn header(wish: &Wish) -> String {
    let inside = if wish.kind == Kind::Class {
        let (name, indent) = (&wish.name, &wish.indent);
        format!("class {name} {{\npublic:\n{indent}{name}();\n\nprivate:\n}};\n")
    } else {
        String::new()
    };
    let inside = within(wish, &inside);
    if wish.style.once {
        return format!("#pragma once\n\n{inside}");
    }
    let guard: String = header_name(wish)
        .chars()
        .map(|letter| match letter {
            _ if letter.is_ascii_alphanumeric() => letter.to_ascii_uppercase(),
            _ => '_',
        })
        .collect();
    // A macro can't start with a digit, and names with _ and a capital belong to C.
    let guard = match guard.trim_start_matches('_') {
        rest if rest.starts_with(|first: char| first.is_ascii_digit()) => format!("FILE_{rest}"),
        rest => rest.to_owned(),
    };
    let inside = if inside.is_empty() {
        String::new()
    } else {
        format!("{inside}\n")
    };
    format!("#ifndef {guard}\n#define {guard}\n\n{inside}#endif\n")
}

/// `include` is how the source file reaches its header, if it has one.
pub fn source(wish: &Wish, include: Option<&str>) -> String {
    let inside = if wish.kind == Kind::Class {
        let name = &wish.name;
        let body = match is_one_of(wish.cpp_standard, &["98", "03"]) {
            true => "{}",
            false => "= default;",
        };
        format!("{name}::{name}() {body}\n")
    } else {
        String::new()
    };
    let inside = within(wish, &inside);
    match include {
        Some(path) if inside.is_empty() => format!("#include \"{path}\"\n"),
        Some(path) => format!("#include \"{path}\"\n\n{inside}"),
        None => inside,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wish(kind: Kind, name: &str, language: Language) -> Wish {
        Wish {
            kind,
            name: name.into(),
            language,
            namespace: String::new(),
            style: Style::of(language, &[], &[]),
            indent: "    ".into(),
            cpp_standard: CppStandard::default(),
        }
    }

    #[test]
    fn follows_the_files_of_the_project() {
        let usual = Style::of(Language::Cpp, &[], &[]);
        assert_eq!(
            (usual.source, usual.header, usual.once),
            ("cpp", "hpp", true)
        );
        let paths = [
            "src/HttpServer.cc",
            "src/HttpServer.h",
            "src/Page.cc",
            "src/main.cc",
        ];
        let headers = ["#ifndef A\n#define A\n#endif\n".to_owned()];
        assert_eq!(
            Style::of(Language::Cpp, &paths, &headers),
            Style {
                source: "cc",
                header: "h",
                once: false,
                capitals: true,
            }
        );
        // The headers of the C part say nothing about C++.
        let mixed = Style::of(Language::Cpp, &["a.c", "a.h", "b.h", "c.cpp"], &[]);
        assert_eq!(mixed.header, "hpp");
        let c = Style::of(Language::C, &["a.c", "b.cpp"], &[]);
        assert_eq!((c.source, c.header, c.once), ("c", "h", false));
    }

    #[test]
    fn proposes_the_folders_that_the_project_uses() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        let of = |at: &str, files: &[&str]| {
            let files: Vec<_> = files.iter().map(|file| root.join(file)).collect();
            let found = Folders::of(root, &root.join(at), &files);
            let short = |path: &Path| {
                let path = path.strip_prefix(root).unwrap().to_str().unwrap();
                path.replace('\\', "/").trim_end_matches('/').to_owned()
            };
            (short(&found.source), short(&found.header))
        };
        let pair = |source: &str, header: &str| (source.to_owned(), header.to_owned());
        assert_eq!(of("", &[]), pair("", ""));
        assert_eq!(of("", &["main.c"]), pair("", ""));
        assert_eq!(of("", &["src/main.c", "tests/a.c"]), pair("src", "src"));
        assert_eq!(of("", &["code/main.c"]), pair("code", "code"));
        assert_eq!(of("src/new", &["src/main.c"]), pair("src/new", "src/new"));
        let apart = ["src/main.c", "include/game/a.h"];
        assert_eq!(of("src", &apart), pair("src", "include/game"));
        assert_eq!(of("include/game", &apart), pair("src", "include/game"));
        assert_eq!(
            of("src", &["src/main.c", "src/a.h", "include/b.h"]),
            pair("src", "src")
        );
        std::fs::create_dir(root.join("include")).unwrap();
        assert_eq!(of("", &["src/main.c"]), pair("src", "include"));
    }

    #[test]
    fn writes_a_class() {
        let mut class = wish(Kind::Class, "HTTPServer2", Language::Cpp);
        assert_eq!(header_name(&class), "http_server2.hpp");
        assert_eq!(
            header(&class),
            "#pragma once\n\nclass HTTPServer2 {\npublic:\n    HTTPServer2();\n\nprivate:\n};\n"
        );
        class.namespace = "web::parts".into();
        assert_eq!(
            source(&class, Some("http_server2.hpp")),
            "#include \"http_server2.hpp\"\n\nnamespace web::parts {\n\nHTTPServer2::HTTPServer2() = default;\n\n} // namespace web::parts\n"
        );
        class.cpp_standard = CppStandard::Cpp11;
        assert!(source(&class, None).starts_with("namespace web {\nnamespace parts {\n"));
        class.style.capitals = true;
        assert_eq!(source_name(&class), "HTTPServer2.cpp");
    }

    #[test]
    fn writes_a_header_and_its_source() {
        let pair = wish(Kind::Pair, "3d-ball", Language::C);
        assert_eq!(
            header(&pair),
            "#ifndef FILE_3D_BALL_H\n#define FILE_3D_BALL_H\n\n#endif\n"
        );
        assert_eq!(source(&pair, Some("3d-ball.h")), "#include \"3d-ball.h\"\n");
        assert_eq!(source(&wish(Kind::Source, "a", Language::C), None), "");
    }

    #[test]
    fn says_why_a_name_does_not_work() {
        for (kind, name) in [
            (Kind::Pair, ""),
            (Kind::Pair, "a/b"),
            (Kind::Header, "math"),
            (Kind::Class, "class"),
            (Kind::Class, "Été"),
            (Kind::Class, "2D"),
            (Kind::Class, "String"),
        ] {
            assert!(
                problem(&wish(kind, name, Language::Cpp)).is_some(),
                "{name}"
            );
        }
        for (kind, name) in [
            (Kind::Source, "math"),
            (Kind::Pair, "été 2"),
            (Kind::Class, "Ball"),
        ] {
            assert_eq!(problem(&wish(kind, name, Language::Cpp)), None, "{name}");
        }
        let mut class = wish(Kind::Class, "Ball", Language::Cpp);
        for (namespace, is_fine) in [
            ("a::b", true),
            ("a::", false),
            ("a b", false),
            ("int", false),
        ] {
            class.namespace = namespace.into();
            assert_eq!(problem(&class).is_none(), is_fine, "{namespace}");
        }
    }
}
