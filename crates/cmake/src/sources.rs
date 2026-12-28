//! Adds source files to what a CMake file builds, the way its author would.

use std::ops::Range;

use crate::script::{Call, Script};

const HERE: [&str; 2] = ["${CMAKE_CURRENT_SOURCE_DIR}/", "${CMAKE_CURRENT_LIST_DIR}/"];
const SOURCES: [&str; 7] = [".c", ".cpp", ".cc", ".cxx", ".c++", ".m", ".mm"];
const HEADERS: [&str; 5] = [".h", ".hpp", ".hh", ".hxx", ".h++"];

#[derive(Debug, PartialEq, Eq)]
pub enum Added {
    /// The text with the new files.
    Text(String),
    /// The project takes every file of the folder by itself.
    Automatic,
    /// Only a person can tell where they belong.
    Unclear,
}

/// The programs and libraries that a file makes from sources.
pub fn targets(source: &str) -> Vec<String> {
    let script = Script::read(source);
    let makes = script.calls.iter().filter(|call| is_made(&script, call));
    let names = makes.filter_map(|call| script.argument(call, 0));
    names
        .filter(|name| !name.contains('$'))
        .map(str::to_owned)
        .collect()
}

pub(crate) fn is_made(script: &Script, call: &Call) -> bool {
    let name = script.name(call);
    let is_only_a_name = (1..call.arguments.len())
        .filter_map(|index| script.argument(call, index))
        .any(|word| ["ALIAS", "IMPORTED", "INTERFACE"].contains(&word));
    (name == "add_executable" || name == "add_library") && !is_only_a_name
}

/// A list of files, and the argument after which a new one goes.
pub(crate) struct List<'a> {
    pub call: &'a Call,
    pub last: usize,
    pub prefix: &'static str,
    pub has_headers: bool,
}

/// The files that a command names, if it names any.
fn list<'a>(script: &Script, call: &'a Call) -> Option<List<'a>> {
    let mut found = None;
    let mut has_headers = false;
    for index in 1..call.arguments.len() {
        let word = script.argument(call, index)?;
        let prefix = HERE.into_iter().find(|here| word.starts_with(here));
        let prefix = prefix.unwrap_or_default();
        let ends = |endings: &[&str]| endings.iter().any(|ending| word.ends_with(ending));
        if word[prefix.len()..].contains('$') || !(ends(&SOURCES) || ends(&HEADERS)) {
            continue;
        }
        has_headers |= ends(&HEADERS);
        found = Some((index, prefix));
    }
    let (last, prefix) = found?;
    Some(List {
        call,
        last,
        prefix,
        has_headers,
    })
}

/// The files of a target that are written out, as they are written. Those from its
/// variables count too.
pub fn files(source: &str, target: &str) -> Vec<String> {
    let script = Script::read(source);
    let mut files = Vec::new();
    let mut lists = Vec::new();
    for call in script
        .calls
        .iter()
        .filter(|call| is_of(&script, call, target))
    {
        for index in 1..call.arguments.len() {
            let word = script.argument(call, index).unwrap_or_default();
            match variable(word) {
                Some(name) => lists.push(name),
                None => files.push(word),
            }
        }
    }
    for call in &script.calls {
        let is_list = script.name(call) == "set"
            && script
                .argument(call, 0)
                .is_some_and(|name| lists.contains(&name));
        if is_list {
            let words = (1..call.arguments.len()).filter_map(|at| script.argument(call, at));
            files.extend(words);
        }
    }
    let plain = files.into_iter().map(|word| {
        let here = HERE.into_iter().find_map(|here| word.strip_prefix(here));
        here.unwrap_or(word)
    });
    let is_file = |word: &&str| {
        let ends = |ending: &&str| word.ends_with(ending);
        !word.contains('$') && (SOURCES.iter().any(ends) || HEADERS.iter().any(ends))
    };
    plain.filter(is_file).map(str::to_owned).collect()
}

fn is_of(script: &Script, call: &Call, target: &str) -> bool {
    script.argument(call, 0) == Some(target)
        && (is_made(script, call) || script.name(call) == "target_sources")
}

/// The name in a word that is only `${NAME}`.
fn variable(word: &str) -> Option<&str> {
    let name = word.strip_prefix("${")?.strip_suffix('}')?;
    (!name.contains('$')).then_some(name)
}

/// `files` are seen from the folder of the CMake file, with `/`. Headers only join a
/// list that has some.
pub fn add(source: &str, target: &str, files: &[String]) -> Added {
    let script = Script::read(source);
    let calls: Vec<&Call> = script
        .calls
        .iter()
        .filter(|call| is_of(&script, call, target))
        .collect();
    if let Some(list) = calls.iter().find_map(|call| list(&script, call)) {
        return insert(&script, &list, files);
    }
    // The files can be in a variable.
    let words = calls
        .iter()
        .flat_map(|call| (1..call.arguments.len()).filter_map(|at| script.argument(call, at)));
    let mut has_variable = false;
    for word in words {
        let Some(name) = variable(word) else {
            has_variable |= word.contains('$');
            continue;
        };
        has_variable = true;
        for call in &script.calls {
            let command = script.name(call);
            let first = script.argument(call, 0);
            if command == "file"
                && first.is_some_and(|first| first.starts_with("GLOB"))
                && script.argument(call, 1) == Some(name)
            {
                return Added::Automatic;
            }
            let is_list = (command == "set" && first == Some(name))
                || (command == "list" && script.argument(call, 1) == Some(name));
            if is_list && let Some(list) = list(&script, call) {
                return insert(&script, &list, files);
            }
        }
    }
    // A target without any file yet, such as `add_library(math STATIC)`.
    match calls.first() {
        Some(call) if !has_variable => {
            let list = List {
                call,
                last: call.arguments.len() - 1,
                prefix: "",
                has_headers: false,
            };
            insert(&script, &list, files)
        }
        _ => Added::Unclear,
    }
}

pub(crate) fn insert(script: &Script, list: &List, files: &[String]) -> Added {
    let source = script.source;
    let arguments = &list.call.arguments;
    let whole = |index: usize| -> Range<usize> {
        let argument = &arguments[index];
        let quote = usize::from(argument.quoted);
        argument.range.start - quote..(argument.range.end + quote).min(source.len())
    };
    let last = whole(list.last);
    // One file on each line stays so.
    let line = source[..last.start].rfind('\n').map_or(0, |at| at + 1);
    let indent = &source[line..last.start];
    let is_alone = !indent.is_empty() && indent.trim().is_empty();
    let mut at = last.end;
    if is_alone {
        let rest = source[at..].lines().next().unwrap_or_default();
        // What someone wrote about the last file stays beside it.
        if rest.trim_start().starts_with('#') {
            at += rest.len();
        }
    }
    let between = if is_alone {
        let end = if source.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        format!("{end}{indent}")
    } else {
        " ".to_owned()
    };
    let mut text = source[..at].to_owned();
    let mut is_new = false;
    for file in files {
        let is_header = HEADERS.iter().any(|ending| file.ends_with(ending));
        let name = format!("{}{file}", list.prefix);
        let is_there = (1..arguments.len()).any(|it| script.argument(list.call, it) == Some(&name));
        if is_there || (is_header && !list.has_headers) {
            continue;
        }
        is_new = true;
        text += &between;
        if name.contains([' ', ';', '(', ')', '#', '"', '\\']) {
            text += &format!("\"{name}\"");
        } else {
            text += &name;
        }
    }
    if !is_new {
        return Added::Automatic;
    }
    text += &source[at..];
    Added::Text(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn added(source: &str, target: &str) -> String {
        let files = ["src/ball.hpp".to_owned(), "src/ball.cpp".to_owned()];
        match add(source, target, &files) {
            Added::Text(text) => text,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn keeps_the_way_that_a_list_is_written() {
        assert_eq!(
            added("add_executable(app src/main.cpp)\n", "app"),
            "add_executable(app src/main.cpp src/ball.cpp)\n"
        );
        assert_eq!(
            added(
                "add_library(math STATIC)\nadd_executable(app\n    src/main.cpp # the start\n)\n",
                "app"
            ),
            "add_library(math STATIC)\nadd_executable(app\n    src/main.cpp # the start\n    src/ball.cpp\n)\n"
        );
        assert_eq!(
            added("add_executable(app\r\n\t\"src/a b.cpp\"\r\n)", "app"),
            "add_executable(app\r\n\t\"src/a b.cpp\"\r\n\tsrc/ball.cpp\r\n)"
        );
        // Headers go where others are.
        assert_eq!(
            added("add_library(m m.h m.cpp)", "m"),
            "add_library(m m.h m.cpp src/ball.hpp src/ball.cpp)"
        );
        assert_eq!(
            added("add_library(m STATIC)", "m"),
            "add_library(m STATIC src/ball.cpp)"
        );
        assert_eq!(
            added("add_library(m ${CMAKE_CURRENT_SOURCE_DIR}/m.cpp)", "m"),
            "add_library(m ${CMAKE_CURRENT_SOURCE_DIR}/m.cpp ${CMAKE_CURRENT_SOURCE_DIR}/src/ball.cpp)"
        );
    }

    #[test]
    fn finds_the_files_of_a_target_elsewhere() {
        assert_eq!(
            added("set(FILES\n  a.cpp\n)\nadd_executable(app ${FILES})", "app"),
            "set(FILES\n  a.cpp\n  src/ball.cpp\n)\nadd_executable(app ${FILES})"
        );
        assert_eq!(
            added("add_library(m)\ntarget_sources(m PRIVATE m.cpp)", "m"),
            "add_library(m)\ntarget_sources(m PRIVATE m.cpp src/ball.cpp)"
        );
        let files = ["ball.cpp".to_owned()];
        let globbed = "file(GLOB FILES *.cpp)\nadd_executable(app ${FILES})";
        assert_eq!(add(globbed, "app", &files), Added::Automatic);
        for unclear in [
            "add_executable(app ${FROM_ELSEWHERE})",
            "add_library(other a.c)",
        ] {
            assert_eq!(add(unclear, "app", &files), Added::Unclear, "{unclear}");
        }
    }

    #[test]
    fn lists_what_is_made_from_sources() {
        let source = "add_executable(app a.c)\nadd_library(m STATIC m.c)\nadd_library(n ALIAS m)\nadd_library(h INTERFACE)\nadd_executable(${NAME} b.c)";
        assert_eq!(targets(source), ["app", "m"]);
        let source = "set(LIST b/c.c $<X:y.c>)\nadd_executable(app WIN32 a.c ${LIST} ${CMAKE_CURRENT_SOURCE_DIR}/d.h)";
        assert_eq!(files(source, "app"), ["a.c", "d.h", "b/c.c"]);
    }
}
