//! Works out what a folder of files offers as a library: which headers programs
//! include, what has to be compiled and how. The rules are those of the web IDE.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::LazyLock;

use clover_toolchain::language::{self, Language};
use clover_words::t;
use regex::Regex;

use super::manifest::{self, Manifest};
use crate::pattern::{any_fits, fits};
use crate::recipe::Build;

/// The text of each file, by its path with `/`.
pub type Texts = BTreeMap<String, String>;

#[derive(Debug, Default)]
pub struct Library {
    pub name: String,
    pub version: Option<String>,
    pub description: Option<String>,
    pub license: Option<String>,
    pub documentation: Option<String>,
    /// As programs include them, the main one first.
    pub headers: Vec<String>,
    /// Whether programs in C can't include it.
    pub is_cpp: bool,
    /// Programs that show how to use it.
    pub examples: Vec<String>,
    /// Without patterns: these are the files themselves.
    pub build: Build,
    /// What its own files include and it doesn't have. It can be in another library.
    pub outside: BTreeSet<String>,
    /// Those of them that were in quotes, so they don't belong to the system.
    pub missing: Vec<String>,
    /// Where its files are, in the folder that someone chose.
    pub root: String,
}

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("the pattern is right")
}

macro_rules! patterns {
    ($($name:ident $text:expr;)+) => {
        $(static $name: LazyLock<Regex> = LazyLock::new(|| pattern($text));)+
    };
}

patterns! {
    // Folders that hold no part of the library itself.
    TESTS r"(?i)^(\..*|tests?|testing|unit-?tests?|bench(marks?)?|perf(ormance)?|fuzz(ing|ers?)?|node_modules|__MACOSX)$";
    EXTRAS r"(?i)^(docs?|tools?|scripts?|build|cmake.*|contrib|extras?|programs?|apps?|deprecated|oss-?fuzz)$";
    EXAMPLES r"(?i)^(examples?|demos?|samples?)$";
    CODE r"(?i)\.(c|cc|cpp|cxx|h|hh|hpp|hxx|h\+\+|c\+\+|inc|inl|ipp|tpp|tcc|txx|def|tbl|tab|x)$";
    README r"(?i)^readme(\.\w+)?$";
    LICENSE r"(?i)^(licen[cs]e|copying|unlicense)([.-].*)?$";
    HEADER r"(?i)\.(h|hh|hpp|hxx|h\+\+)$";
    CPP_HEADER r"(?i)\.(hh|hpp|hxx|h\+\+)$";
    STARTS_CODE r"(?i)^(include|src|source|lib)$";
    MAIN r"(?m)^[ \t]*(?:\w+[ \t]+)*main\s*\([^;{)]*\)\s*(?:->\s*int\s*)?\{";
    CONDITION r"(?m)^[ \t]*#[ \t]*(if|endif)";
    DIRECTIVE r"^\s*#\s*(\w+)\s*(.*)";
    IMPLEMENTATION r"(?m)^[ \t]*#[ \t]*if(?:def)?\b[^\n]*?\b([A-Za-z_]\w*_(?:IMPLEMENTATION|IMPL))\b";
    MODULE r"(?m)^\s*(export\s+)?module\s*[\w.:]*\s*;";
    // An extern "C" in a part for C++ alone, at most a few lines below its #if.
    FOR_BOTH r#"(?m)^[ \t]*#[ \t]*if[^\n]*__cplusplus[^\n]*\n(?:[^\n]*\n){0,4}?[^\n]*\bextern\s+"C""#;
    CPP20_WORDS r"(?m)^\s*(concept\s+\w+\s*=|requires\b|co_(await|return|yield)\b|consteval\b|constinit\b)";
    HEAD r"(?m)^#.*$|^.*\n[ \t]*(={3,}|-{3,})[ \t]*$";
    TAG r"<[^>]*>";
    PICTURE r"!\[[^\]]*\]\([^)]*\)";
    LINK r"\[([^\]]*)\]\([^)]*\)";
}

/// The headers of C, which no library replaces.
const C_HEADERS: &[&str] = &[
    "assert.h",
    "complex.h",
    "ctype.h",
    "errno.h",
    "fenv.h",
    "float.h",
    "inttypes.h",
    "iso646.h",
    "limits.h",
    "locale.h",
    "math.h",
    "setjmp.h",
    "signal.h",
    "stdalign.h",
    "stdarg.h",
    "stdatomic.h",
    "stdbit.h",
    "stdbool.h",
    "stdckdint.h",
    "stddef.h",
    "stdint.h",
    "stdio.h",
    "stdlib.h",
    "stdnoreturn.h",
    "string.h",
    "tgmath.h",
    "threads.h",
    "time.h",
    "uchar.h",
    "wchar.h",
    "wctype.h",
];

/// The headers of C++ that are newer than C++17.
const NEW_HEADERS: &[(u8, &[&str])] = &[
    (
        20,
        &[
            "barrier",
            "bit",
            "compare",
            "concepts",
            "coroutine",
            "format",
            "latch",
            "numbers",
            "ranges",
            "semaphore",
            "source_location",
            "span",
            "stop_token",
            "syncstream",
            "version",
        ],
    ),
    (
        23,
        &[
            "expected",
            "flat_map",
            "flat_set",
            "generator",
            "mdspan",
            "print",
            "spanstream",
            "stacktrace",
            "stdfloat",
        ],
    ),
];

fn base(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// The folder that a file is in. Nothing for the main one.
fn dir(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

fn folders(path: &str) -> Vec<&str> {
    let mut parts: Vec<&str> = path.split('/').collect();
    parts.pop();
    parts
}

fn is_inside(path: &str, folder: &str) -> bool {
    folder.is_empty()
        || path
            .strip_prefix(folder)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// `path` as it is written in `folder`.
fn within<'a>(path: &'a str, folder: &str) -> &'a str {
    match folder {
        "" => path,
        folder => &path[folder.len() + 1..],
    }
}

/// Joins two paths and takes out `.` and `..`. One that leaves the library is no path
/// of it.
fn joined(folder: &str, path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in folder.split('/').chain(path.split('/')) {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => drop(parts.pop()),
            part => parts.push(part),
        }
    }
    parts.join("/")
}

fn is_source(path: &str) -> bool {
    language::of_source(Path::new(path)).is_some()
}

fn is_cpp_source(path: &str) -> bool {
    language::of_source(Path::new(path)) == Some(Language::Cpp)
}

/// Inside `include` and `src`, a folder such as `tools` is a part of the library.
fn before_code<'a>(folders: &'a [&'a str]) -> &'a [&'a str] {
    let is_code = |folder: &&str| {
        folder.eq_ignore_ascii_case("include") || folder.eq_ignore_ascii_case("src")
    };
    let at = folders.iter().position(is_code);
    &folders[..at.unwrap_or(folders.len())]
}

fn is_beside(path: &str) -> bool {
    let folders = folders(path);
    folders.iter().any(|folder| TESTS.is_match(folder))
        || before_code(&folders)
            .iter()
            .any(|folder| EXTRAS.is_match(folder))
}

fn is_in_examples(path: &str) -> bool {
    let folders = folders(path);
    before_code(&folders)
        .iter()
        .any(|folder| EXAMPLES.is_match(folder))
}

/// Whether to read a file at all, before the whole library is known.
pub fn may_belong(path: &str) -> bool {
    let name = base(path);
    CODE.is_match(name) || name == manifest::NAME || README.is_match(name) || LICENSE.is_match(name)
}

/// Whether nothing in this folder can belong to a library.
pub fn is_never_part(folder: &str) -> bool {
    TESTS.is_match(folder)
}

pub struct Include<'a> {
    pub name: &'a str,
    pub quoted: bool,
    /// Whether an `#if` decides about it. A guard around the whole file doesn't count.
    pub conditional: bool,
}

pub fn includes(text: &str) -> Vec<Include<'_>> {
    let mut found = Vec::new();
    if !text.contains("include") {
        return found;
    }
    let (mut depth, mut is_guarded, mut previous) = (0, false, "");
    // Most lines are something else, and an expression takes long for each.
    let directives = text
        .lines()
        .filter(|line| line.trim_start().starts_with('#'));
    for line in directives {
        let Some(directive) = DIRECTIVE.captures(line) else {
            continue;
        };
        let (word, rest) = (
            &directive[1],
            directive.get(2).map_or("", |rest| rest.as_str()),
        );
        let first = rest.split_whitespace().next().unwrap_or_default();
        if word.starts_with("if") {
            depth += 1;
            previous = if word == "ifndef" { first } else { "" };
            continue;
        }
        match word {
            "endif" => {
                depth -= 1;
                if depth == 0 {
                    is_guarded = false;
                }
            }
            "define" if depth == 1 && !previous.is_empty() => is_guarded |= first == previous,
            "include" => {
                let end = match rest.chars().next() {
                    Some('"') => '"',
                    Some('<') => '>',
                    _ => continue,
                };
                if let Some((name, _)) = rest[1..].split_once(end) {
                    found.push(Include {
                        name,
                        quoted: end == '"',
                        conditional: depth > i32::from(is_guarded),
                    });
                }
            }
            _ => {}
        }
        previous = "";
    }
    found
}

/// A `main` that every build of the file has. Libraries often keep a small test program
/// behind an `#ifdef`.
fn is_program(text: &str) -> bool {
    MAIN.find(text).is_some_and(|main| {
        let words = CONDITION.captures_iter(&text[..main.start()]);
        let depth: i32 = words
            .map(|word| if &word[1] == "if" { 1 } else { -1 })
            .sum();
        depth <= 0
    })
}

/// The folder that all files share, unless it belongs to the library.
fn root_of(files: &Texts) -> String {
    let manifests = files.keys().filter(|path| base(path) == manifest::NAME);
    if let Some(path) = manifests.min_by_key(|path| path.len()) {
        return dir(path).to_owned();
    }
    let mut root = String::new();
    while let Some(path) = files.keys().next() {
        let Some((first, _)) = within(path, &root).split_once('/') else {
            break;
        };
        let next = joined(&root, first);
        if STARTS_CODE.is_match(first) || !files.keys().all(|path| is_inside(path, &next)) {
            break;
        }
        root = next;
    }
    root
}

fn describe(files: &Texts) -> Option<String> {
    let is_readme = |(path, _): &(&String, &String)| README.is_match(path);
    let (_, text) = files.iter().find(is_readme)?;
    // The first paragraph, without titles, badges, lists and code.
    let mut plain = String::new();
    let mut is_code = false;
    for line in text.lines() {
        if line.starts_with("```") || line.starts_with("~~~") {
            is_code = !is_code;
        } else if !is_code {
            plain.push_str(line);
            plain.push('\n');
        }
    }
    let plain = PICTURE.replace_all(&plain, "");
    let plain = LINK.replace_all(&plain, "$1");
    let plain = TAG.replace_all(&plain, "");
    let plain = HEAD.replace_all(&plain, "");
    let mut parts = Vec::new();
    let mut part = Vec::new();
    for line in plain.lines().chain([""]) {
        match line.trim() {
            "" => parts.push(std::mem::take(&mut part).join(" ")),
            words => part.push(words),
        }
    }
    let is_text = |part: &String| {
        let first = part.chars().next();
        let starts = |sign: char| sign.is_alphanumeric() || matches!(sign, '*' | '_' | '`' | '"');
        first.is_some_and(starts) && !part.starts_with("* ") && part.len() > 15
    };
    let part = parts.into_iter().find(is_text)?.replace(['*', '`'], "");
    Some(match part.char_indices().nth(200) {
        Some((end, _)) => format!("{}…", part[..end].trim_end()),
        None => part,
    })
}

fn license(files: &Texts) -> Option<String> {
    let is_license = |(path, _): &(&String, &String)| LICENSE.is_match(path);
    let (_, text) = files.iter().find(is_license)?;
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = text.to_lowercase();
    let known = [
        ("apache license", "Apache 2.0"),
        ("affero general public", "AGPL"),
        ("lesser general public", "LGPL"),
        ("general public license", "GPL"),
        ("mozilla public", "MPL 2.0"),
        ("boost software license", "Boost"),
        ("permission is hereby granted, free of charge", "MIT"),
        ("redistribution and use in source and binary", "BSD"),
        ("provided 'as-is'", "zlib"),
        ("public domain", t("Public domain")),
        ("permission to use, copy, modify, and", "ISC"),
    ];
    let known = known.iter().find(|(words, _)| text.contains(words));
    Some(
        known
            .map_or(t("See its license"), |(_, name)| name)
            .to_owned(),
    )
}

/// The folders for `#include`, and the headers as programs write them.
fn public(
    paths: &[&str],
    include: Option<&[String]>,
) -> Result<(Vec<String>, Vec<String>), String> {
    let headers: Vec<&str> = paths
        .iter()
        .copied()
        .filter(|path| HEADER.is_match(path))
        .collect();
    let below = |folder: &str| -> Vec<String> {
        let inside = headers.iter().filter(|path| is_inside(path, folder));
        inside.map(|path| within(path, folder).to_owned()).collect()
    };
    let beside = |folder: &str| -> Vec<String> {
        let inside = headers.iter().filter(|path| dir(path) == folder);
        inside.map(|path| within(path, folder).to_owned()).collect()
    };
    if let Some(include) = include {
        let folders: Vec<String> = include.iter().map(|folder| joined("", folder)).collect();
        let mut all = Vec::new();
        for folder in &folders {
            let found = below(folder);
            if found.is_empty() {
                let name = if folder.is_empty() { "." } else { folder };
                return Err(t!(
                    "{file}: the folder “{name}” in “include” has no headers.",
                    file = manifest::NAME,
                    name
                ));
            }
            all.extend(found);
        }
        return Ok((folders, all));
    }
    let in_include = below("include");
    if !in_include.is_empty() {
        return Ok((vec!["include".into()], in_include));
    }
    let on_top = beside("");
    if !on_top.is_empty() {
        return Ok((vec![String::new()], on_top));
    }
    let folders = headers.iter().map(|path| dir(path));
    let nearest = folders.min_by_key(|folder| (folder.split('/').count(), folder.to_string()));
    Ok(match nearest {
        None => Default::default(),
        // Some are included as "name/name.h" instead.
        Some(folder) => (vec![folder.to_owned(), String::new()], beside(folder)),
    })
}

/// "greet.h" for the library "greet", then "json.hpp" for "ada_json" and "CLI/CLI.hpp",
/// which is named like its folder. Otherwise the one nearest to the top.
fn sorted(mut headers: Vec<String>, name: &str) -> Vec<String> {
    let plain = |text: &str| -> String {
        let letters = text.chars().filter(char::is_ascii_alphanumeric);
        letters.collect::<String>().to_lowercase()
    };
    let wanted = plain(name);
    let wanted = wanted.strip_prefix("lib").unwrap_or(&wanted);
    let rank = |header: &str| {
        let name = base(header);
        let stem = plain(name.rsplit_once('.').map_or(name, |(stem, _)| stem));
        if stem == wanted || stem.strip_prefix("lib") == Some(wanted) {
            0
        } else if stem.len() > 2 && wanted.ends_with(&stem) {
            1
        } else if stem == plain(base(dir(header))) || stem == "all" {
            2
        } else {
            3
        }
    };
    headers.sort_by_cached_key(|header| (rank(header), header.split('/').count(), header.clone()));
    headers.dedup();
    headers
}

/// The files to compile when no manifest says so. Projects keep other programs and
/// copies of other libraries beside their own files.
fn likely_sources(paths: Vec<String>, header_folder: &str, is_single_file: bool) -> Vec<String> {
    // A single-file library is complete, whatever other folders hold.
    if is_single_file {
        let mut paths = paths;
        paths.retain(|path| dir(path) == header_folder);
        return paths;
    }
    let is_likely = |path: &String| {
        let folders = ["src", "source", "lib", header_folder];
        folders
            .iter()
            .any(|folder| !folder.is_empty() && is_inside(path, folder))
            || (header_folder.is_empty() && dir(path).is_empty())
    };
    match paths.iter().any(is_likely) {
        true => paths.into_iter().filter(is_likely).collect(),
        false => paths,
    }
}

fn is_header_of_cpp(name: &str) -> bool {
    !name.contains(['.', '/'])
}

/// The standard that the files ask for: C++17, or the one that brought a header that
/// they include or a word that they use.
fn needed_cpp(files: &[(&str, &str)]) -> String {
    let mut year = 17;
    for (path, text) in files {
        if (HEADER.is_match(path) || is_cpp_source(path)) && CPP20_WORDS.is_match(text) {
            year = year.max(20);
        }
        for include in includes(text).iter().filter(|it| !it.conditional) {
            let news = NEW_HEADERS.iter();
            let since = news.filter(|(_, names)| names.contains(&include.name));
            year = since.map(|(since, _)| *since).fold(year, u8::max);
        }
    }
    format!("gnu++{year}")
}

/// Whether only C++ can include this library. A header for both languages puts its
/// functions in `extern "C"`, and without that no program in C can call a C++ file.
fn is_for_cpp(
    header: &str,
    files: &[(&str, &str)],
    folders: &[String],
    sources: &[String],
) -> bool {
    let text = |path: &str| files.iter().find(|(name, _)| *name == path).map(|it| it.1);
    let Some(main) = text(header) else {
        return false;
    };
    if CPP_HEADER.is_match(header) {
        return true;
    }
    if FOR_BOTH.is_match(main) {
        return false;
    }
    if sources.iter().any(|path| is_cpp_source(path)) {
        return true;
    }
    // Many headers of C++ end in .h, and some only include the others.
    let mut found = vec![header.to_owned()];
    let mut next = 0;
    while let Some(path) = found.get(next).cloned() {
        next += 1;
        let text = text(&path).unwrap_or_default();
        if language::of_header(Path::new(&path), text) == Language::Cpp {
            return true;
        }
        for include in includes(text).iter().filter(|it| !it.conditional) {
            if is_header_of_cpp(include.name) {
                return true;
            }
            let places = [dir(&path)]
                .into_iter()
                .chain(folders.iter().map(String::as_str));
            let places: Vec<_> = places.map(|folder| joined(folder, include.name)).collect();
            let inner = files
                .iter()
                .find(|(path, _)| places.iter().any(|it| it == path));
            if let Some((path, _)) = inner
                && !found.iter().any(|known| known == path)
            {
                found.push((*path).to_owned());
            }
        }
    }
    false
}

/// What the files of the library include besides its public headers.
#[derive(Default)]
struct Inner {
    /// Projects tell their build tool where headers are. Here the includes themselves say
    /// it: the folder that has the file is the one they mean.
    folders: Vec<String>,
    outside: BTreeSet<String>,
    missing: BTreeSet<String>,
}

fn inner(files: &[(&str, &str)], public: &[String]) -> Inner {
    let paths: BTreeSet<&str> = files.iter().map(|(path, _)| *path).collect();
    let mut inner = Inner::default();
    for (path, text) in files {
        for include in includes(text) {
            let name = include.name;
            let has = |folder: &str| paths.contains(joined(folder, name).as_str());
            let is_known = (include.quoted && has(dir(path)))
                || public
                    .iter()
                    .chain(&inner.folders)
                    .any(|folder| has(folder));
            if is_known || C_HEADERS.contains(&name) || is_header_of_cpp(name) {
                continue;
            }
            let end = format!("/{name}");
            let others = paths
                .iter()
                .filter(|other| **other == name || other.ends_with(&end));
            if let Some(other) = others.min_by_key(|other| other.len()) {
                let folder = other[..other.len() - name.len()].trim_end_matches('/');
                inner.folders.push(folder.to_owned());
                continue;
            }
            inner.outside.insert(name.to_owned());
            if include.quoted && !include.conditional {
                inner.missing.insert(name.to_owned());
            }
        }
    }
    inner
}

/// The files that `sources` of a manifest means.
fn chosen_sources(
    patterns: &[String],
    own: &[(&str, &str)],
    programs: &BTreeSet<&str>,
) -> Result<Vec<String>, String> {
    let mut found: Vec<String> = Vec::new();
    for pattern in patterns {
        let pattern = pattern.trim_start_matches("./");
        let paths = own.iter().map(|(path, _)| *path);
        let list: Vec<_> = paths
            .filter(|path| is_source(path) && fits(pattern, path))
            .collect();
        if list.is_empty() {
            return Err(t!(
                "{file}: no source file fits “{pattern}” in “sources”.",
                file = manifest::NAME,
                pattern
            ));
        }
        for path in list {
            if programs.contains(path) {
                return Err(t!(
                    "{path} has a main function, so it can't be part of a library. Take it out of “sources” in {file}.",
                    path,
                    file = manifest::NAME
                ));
            }
            if !found.iter().any(|known| known == path) {
                found.push(path.to_owned());
            }
        }
    }
    Ok(found)
}

/// Single-file libraries keep their code in the header, behind a macro. These are small
/// source files that turn it on.
fn implementations(
    headers: &[String],
    text_of: impl Fn(&str) -> Option<String>,
    sources: &[&str],
    is_cpp: bool,
) -> BTreeMap<String, String> {
    let mut written = BTreeMap::new();
    for header in headers {
        let text = text_of(header).unwrap_or_default();
        let Some(found) = IMPLEMENTATION.captures(&text) else {
            continue;
        };
        let name = &found[1];
        // One of its own source files can do it already.
        let is_defined = pattern(&format!(r"(?m)^[ \t]*#[ \t]*define[ \t]+{name}\b"));
        if sources.iter().any(|text| is_defined.is_match(text)) {
            continue;
        }
        let stem: String = header
            .chars()
            .map(|sign| {
                if sign.is_ascii_alphanumeric() {
                    sign
                } else {
                    '_'
                }
            })
            .collect();
        let extension = if is_cpp { "cpp" } else { "c" };
        written.insert(
            format!("clover_{stem}.{extension}"),
            format!("#define {name}\n#include \"{header}\"\n"),
        );
    }
    written
}

fn clean_name(name: &str) -> String {
    let is_kept = |sign: char| sign.is_alphanumeric() || " _.+-".contains(sign);
    let name: String = name
        .chars()
        .map(|sign| if is_kept(sign) { sign } else { '-' })
        .collect();
    let name = name.trim_matches([' ', '.', '-', '+']);
    let name: String = name.chars().take(48).collect();
    if name.is_empty() {
        "library".into()
    } else {
        name
    }
}

/// `suggested` is the name of the folder or the file. The error is what to fix.
pub fn read(all: &Texts, suggested: &str) -> Result<Library, String> {
    let root = root_of(all);
    let all: Texts = all
        .iter()
        .filter(|(path, _)| is_inside(path, &root))
        .map(|(path, text)| (within(path, &root).to_owned(), text.clone()))
        .filter(|(path, _)| !is_beside(path))
        .collect();
    let manifest = match all.get(manifest::NAME) {
        Some(text) => manifest::read(text)?,
        None => Manifest::default(),
    };
    let own: Vec<(&str, &str)> = all
        .iter()
        .filter(|(path, _)| CODE.is_match(path) && !is_in_examples(path))
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    let programs: BTreeSet<&str> = own
        .iter()
        .filter(|(path, text)| is_source(path) && is_program(text))
        .map(|(path, _)| *path)
        .collect();
    let kept: Vec<(&str, &str)> = own
        .iter()
        .copied()
        .filter(|(path, _)| !programs.contains(path))
        .collect();
    let paths: Vec<&str> = kept.iter().map(|(path, _)| *path).collect();

    let (folders, mut available) = public(&paths, manifest.include.as_deref())?;
    // The C library always comes first, so offering these would mislead.
    available.retain(|header| !C_HEADERS.contains(&header.as_str()));
    let name = clean_name(manifest.name.as_deref().unwrap_or(suggested));
    let headers = match manifest.headers {
        Some(chosen) if !chosen.is_empty() => {
            if let Some(unknown) = chosen.iter().find(|header| !available.contains(header)) {
                return Err(t!(
                    "{file}: “{unknown}” in “headers” isn't there. Write it as programs include it.",
                    file = manifest::NAME,
                    unknown
                ));
            }
            chosen
        }
        _ => sorted(available, &name),
    };
    let Some(main) = headers.first() else {
        return Err(t("There is no header here. A library needs at least one .h or .hpp file that programs can include.").into());
    };
    let path_of = |header: &str| {
        let mut places = folders.iter().map(|folder| joined(folder, header));
        places.find(|path| paths.contains(&path.as_str()))
    };
    let text_of = |header: &str| all.get(&path_of(header)?).cloned();
    let is_single_file =
        |header: &String| text_of(header).is_some_and(|text| IMPLEMENTATION.is_match(&text));

    let sources = match &manifest.sources {
        Some(patterns) => chosen_sources(patterns, &own, &programs)?,
        None => {
            // Files that others include whole are compiled as a part of these. Some have an
            // #if around it to borrow parts of a file that is compiled by itself too.
            let mut included = BTreeSet::new();
            for (path, text) in &kept {
                let always = includes(text).into_iter().filter(|it| !it.conditional);
                included.extend(always.map(|it| joined(dir(path), it.name)));
            }
            let is_compiled = |(path, text): &&(&str, &str)| {
                // Libraries that have a module of C++ also work with headers alone.
                is_source(path) && !(is_cpp_source(path) && MODULE.is_match(text))
            };
            let code = kept.iter().filter(is_compiled);
            let code = code.map(|(path, _)| (*path).to_owned()).collect();
            let header_folder = folders.first().map_or("", String::as_str);
            let is_single = headers.iter().any(is_single_file);
            let mut sources = likely_sources(code, header_folder, is_single);
            sources.retain(|path| !included.contains(path));
            sources
        }
    };
    let is_cpp = path_of(main).is_some_and(|path| is_for_cpp(&path, &kept, &folders, &sources));
    let texts: Vec<&str> = sources
        .iter()
        .filter_map(|path| all.get(path).map(String::as_str))
        .collect();
    let written = implementations(&headers, text_of, &texts, is_cpp);

    let is_example = |path: &str| match &manifest.examples {
        Some(patterns) => any_fits(patterns, path),
        None => {
            let name = base(path).to_lowercase();
            let starts = ["example", "demo", "sample"];
            is_in_examples(path)
                || (dir(path).is_empty() && starts.iter().any(|word| name.starts_with(word)))
        }
    };
    let examples = all
        .iter()
        .filter(|(path, text)| is_source(path) && is_example(path) && is_program(text))
        .map(|(path, _)| path.clone())
        .take(20)
        .collect();
    let inner = inner(&kept, &folders);
    let has_cpp = kept
        .iter()
        .any(|(path, _)| is_cpp_source(path) || CPP_HEADER.is_match(path));
    let build = Build {
        include: folders,
        inside: inner.folders,
        sources,
        written,
        defines: manifest.defines,
        c_standard: manifest.c_standard,
        cpp_standard: manifest
            .cpp_standard
            .or_else(|| has_cpp.then(|| needed_cpp(&kept))),
        ..Build::default()
    };
    Ok(Library {
        name,
        version: manifest.version,
        description: manifest.description.or_else(|| describe(&all)),
        license: manifest.license.or_else(|| license(&all)),
        documentation: manifest.documentation,
        headers,
        is_cpp,
        examples,
        build,
        outside: inner.outside,
        missing: inner.missing.into_iter().collect(),
        root,
    })
}
