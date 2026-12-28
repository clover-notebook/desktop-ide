//! Which of our libraries a CMake project uses, and the lines that say so: the root file
//! includes `cmake/fmt.cmake`, and each program that wants it links `fmt`.

use std::ops::Range;

use crate::script::{Call, Script};
use crate::sources::{Added, List, insert, is_made};

/// The folder with the files of our libraries, beside the root file.
pub const FOLDER: &str = "cmake";
const KEYWORDS: [&str; 3] = ["PRIVATE", "PUBLIC", "INTERFACE"];

/// The libraries that this root file includes.
pub fn used(root: &str) -> Vec<String> {
    let script = Script::read(root);
    let calls = script.calls.iter();
    calls
        .filter_map(|call| included(&script, call))
        .map(str::to_owned)
        .collect()
}

fn included<'a>(script: &Script<'a>, call: &Call) -> Option<&'a str> {
    if script.name(call) != "include" {
        return None;
    }
    let path = script.argument(call, 0)?;
    let here = [
        "${CMAKE_SOURCE_DIR}/",
        "${CMAKE_CURRENT_SOURCE_DIR}/",
        "${PROJECT_SOURCE_DIR}/",
    ];
    let path = { here }
        .iter()
        .find_map(|here| path.strip_prefix(here))
        .unwrap_or(path);
    let inner = path.strip_prefix(FOLDER)?.strip_prefix('/')?;
    inner.strip_suffix(".cmake").filter(|id| !id.contains('/'))
}

/// The root file with a library. `None` if it isn't one: a root file names its project.
pub fn include(root: &str, id: &str) -> Option<String> {
    if used(root).iter().any(|known| known == id) {
        return Some(root.to_owned());
    }
    let script = Script::read(root);
    let end = ending(root);
    let line = format!("include({FOLDER}/{id}.cmake){end}");
    let outer = outside_of_blocks(&script);
    let last = outer.iter().rfind(|call| included(&script, call).is_some());
    if let Some(call) = last {
        return Some(put(root, line_after(root, call.inside.end), &line));
    }
    let project = outer.iter().find(|call| script.name(call) == "project")?;
    let makes = ["add_executable", "add_library", "add_subdirectory"];
    let first = outer
        .iter()
        .find(|call| makes.contains(&script.name(call).as_str()));
    Some(match first {
        Some(call) => put(root, above(root, call.name.start), &format!("{line}{end}")),
        None => put(
            root,
            line_after(root, project.inside.end),
            &format!("{end}{line}"),
        ),
    })
}

/// The file with `target` using a library. `None` if it doesn't make this target.
pub fn link(source: &str, target: &str, id: &str) -> Option<String> {
    let script = Script::read(source);
    let is_about = |call: &&Call| script.argument(call, 0) == Some(target);
    let makes = |call: &&Call| is_about(call) && is_made(&script, call);
    let maker = script.calls.iter().find(makes)?;
    let links = |call: &&Call| is_about(call) && script.name(call) == "target_link_libraries";
    let Some(call) = script.calls.iter().rfind(links) else {
        let start = source[..maker.name.start]
            .rfind('\n')
            .map_or(0, |at| at + 1);
        let indent = &source[start..maker.name.start];
        let indent = if indent.trim().is_empty() { indent } else { "" };
        let line = format!(
            "{indent}target_link_libraries({target} PRIVATE {id}){}",
            ending(source)
        );
        return Some(put(source, line_after(source, maker.inside.end), &line));
    };
    let words: Vec<_> = (0..call.arguments.len())
        .filter_map(|index| script.argument(call, index))
        .collect();
    let is_keyword = |word: &&str| KEYWORDS.contains(word);
    let private = words.iter().rposition(|word| *word == "PRIVATE");
    let (last, word) = match private {
        Some(start) => {
            let more = words[start + 1..].iter().position(is_keyword);
            (
                more.map_or(words.len(), |more| start + 1 + more) - 1,
                id.to_owned(),
            )
        }
        // Either all of them say who sees a library, or none does.
        None if words.iter().any(is_keyword) => (words.len() - 1, format!("PRIVATE {id}")),
        None => (words.len() - 1, id.to_owned()),
    };
    if words[1..].contains(&id) {
        return Some(source.to_owned());
    }
    if word != id {
        let argument = &call.arguments[last];
        let at = argument.range.end + usize::from(argument.quoted);
        return Some(put(source, at, &format!(" {word}")));
    }
    let list = List {
        call,
        last,
        prefix: "",
        has_headers: true,
    };
    match insert(&script, &list, &[word]) {
        Added::Text(text) => Some(text),
        _ => Some(source.to_owned()),
    }
}

/// The file without a library: neither the line that includes it nor any use of it.
pub fn without(source: &str, id: &str) -> String {
    let script = Script::read(source);
    let mut gone: Vec<Range<usize>> = Vec::new();
    for call in &script.calls {
        if included(&script, call) == Some(id) {
            gone.push(whole_lines(source, call));
        }
        if script.name(call) != "target_link_libraries" {
            continue;
        }
        let word = |index| script.argument(call, index).unwrap_or_default();
        let (ours, others): (Vec<usize>, Vec<usize>) =
            (1..call.arguments.len()).partition(|index| word(*index) == id);
        if ours.is_empty() {
            continue;
        }
        if others.iter().all(|index| KEYWORDS.contains(&word(*index))) {
            gone.push(whole_lines(source, call));
            continue;
        }
        for index in ours {
            let argument = &call.arguments[index];
            let quote = usize::from(argument.quoted);
            let start = argument.range.start - quote;
            let start = source[..start].trim_end().len();
            // The space before a comment that ends its line has to stay.
            gone.push(start..argument.range.end + quote);
        }
    }
    let mut text = source.to_owned();
    for range in gone.into_iter().rev() {
        text.replace_range(range, "");
    }
    text
}

/// The lines of a command. An empty one after it goes too, if there is one before.
fn whole_lines(source: &str, call: &Call) -> Range<usize> {
    let start = source[..call.name.start].rfind('\n').map_or(0, |at| at + 1);
    let mut end = line_after(source, call.inside.end);
    let is_alone = source[start..call.name.start].trim().is_empty();
    if !is_alone {
        return call.name.start..(call.inside.end + 1).min(source.len());
    }
    let is_empty_before = source[..start]
        .lines()
        .next_back()
        .is_none_or(str::is_empty);
    let next = source[end..].split_inclusive('\n').next().unwrap_or("");
    if is_empty_before && next.trim().is_empty() {
        end += next.len();
    }
    start..end
}

fn outside_of_blocks<'a>(script: &'a Script) -> Vec<&'a Call> {
    let blocks = ["if", "foreach", "while", "function", "macro", "block"];
    let mut depth = 0_usize;
    let mut found = Vec::new();
    for call in &script.calls {
        let name = script.name(call);
        if blocks.contains(&name.as_str()) {
            depth += 1;
        } else if name
            .strip_prefix("end")
            .is_some_and(|it| blocks.contains(&it))
        {
            depth = depth.saturating_sub(1);
        } else if depth == 0 {
            found.push(call);
        }
    }
    found
}

fn ending(source: &str) -> &'static str {
    if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

fn put(source: &str, at: usize, new: &str) -> String {
    let (before, after) = source.split_at(at);
    let is_open = !before.is_empty() && !before.ends_with('\n') && new.ends_with('\n');
    let start = if is_open { ending(source) } else { "" };
    format!("{before}{start}{new}{after}")
}

/// The start of the line after this place.
fn line_after(source: &str, place: usize) -> usize {
    let rest = source.get(place..).and_then(|rest| rest.find('\n'));
    rest.map_or(source.len(), |end| place + end + 1)
}

/// The start of the line, or of the comments right above it.
fn above(source: &str, place: usize) -> usize {
    let mut start = source[..place].rfind('\n').map_or(0, |at| at + 1);
    while start > 0 {
        let before = source[..start - 1].rfind('\n').map_or(0, |at| at + 1);
        if !source[before..start].trim_start().starts_with('#') {
            break;
        }
        start = before;
    }
    start
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = "\
cmake_minimum_required(VERSION 3.21)
project(boats LANGUAGES CXX)

if(MSVC)
    add_library(helper STATIC helper.cpp)
endif()

# The program itself.
add_executable(boats
    src/main.cpp
)
";

    #[test]
    fn adds_and_removes_a_library() {
        let with = include(ROOT, "fmt").unwrap();
        assert!(
            with.contains("endif()\n\ninclude(cmake/fmt.cmake)\n\n# The program"),
            "{with}"
        );
        let both = include(&with, "json").unwrap();
        assert!(both.contains("include(cmake/fmt.cmake)\ninclude(cmake/json.cmake)\n\n#"));
        assert_eq!(used(&both), ["fmt", "json"]);
        assert_eq!(include(&both, "fmt").unwrap(), both);

        let linked = link(&both, "boats", "fmt").unwrap();
        assert!(linked.ends_with(")\ntarget_link_libraries(boats PRIVATE fmt)\n"));
        let linked = link(&linked, "boats", "json").unwrap();
        assert!(linked.ends_with("(boats PRIVATE fmt json)\n"), "{linked}");
        assert_eq!(link(&linked, "boats", "json").unwrap(), linked);

        let less = without(&linked, "fmt");
        assert!(less.ends_with("(boats PRIVATE json)\n"), "{less}");
        assert_eq!(without(&less, "json"), ROOT);
    }

    #[test]
    fn follows_the_way_a_file_is_written() {
        let source =
            |links: &str| format!("add_executable(a a.c)\ntarget_link_libraries({links})\n");
        let linked = |links: &str| {
            let text = link(&source(links), "a", "x").unwrap();
            text.lines().skip(1).collect::<Vec<_>>().join("\n")
        };
        assert_eq!(linked("a m"), "target_link_libraries(a m x)");
        assert_eq!(
            linked("a PUBLIC m"),
            "target_link_libraries(a PUBLIC m PRIVATE x)"
        );
        assert_eq!(
            linked("a PRIVATE m PUBLIC n"),
            "target_link_libraries(a PRIVATE m x PUBLIC n)"
        );
        assert_eq!(
            linked("a PRIVATE\n    m\n    n\n"),
            "target_link_libraries(a PRIVATE\n    m\n    n\n    x\n)"
        );
        assert_eq!(link(&source("a m"), "b", "x"), None);
        assert_eq!(include("add_library(a a.c)\n", "x"), None);
    }

    #[test]
    fn works_in_small_and_in_foreign_files() {
        let small = "project(a C)\r\n";
        assert_eq!(
            include(small, "x").unwrap(),
            "project(a C)\r\n\r\ninclude(cmake/x.cmake)\r\n"
        );
        let open = "project(a C)\nadd_executable(a a.c)";
        let linked = link(open, "a", "x").unwrap();
        assert!(linked.ends_with("a.c)\ntarget_link_libraries(a PRIVATE x)\n"));
        assert_eq!(used("include(cmake/a/b.cmake)\ninclude(CTest)\n"), [""; 0]);
        assert_eq!(used("include(${CMAKE_SOURCE_DIR}/cmake/x.cmake)\n"), ["x"]);
    }
}
