//! The tests that a project lists with `add_test`. CMake writes them into files for
//! CTest, which say more than CTest itself tells before everything is built.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use clover_toolchain::wsl::Wsl;

use crate::FILE_NAME;
use crate::script::{Argument, Script};

const LIST: &str = "CTestTestfile.cmake";
/// Folders in folders. More is a mistake in the list.
const DEEPEST: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub name: String,
    /// It can also be a script or a tool of the computer.
    pub program: PathBuf,
    pub arguments: Vec<String>,
    /// Where the project adds it.
    pub file: PathBuf,
    /// Counted from 1.
    pub line: u32,
    /// Where it starts.
    pub folder: PathBuf,
    pub environment: Vec<(String, String)>,
}

/// The tests of one configuration, such as "Debug". `place` is where CMake writes.
pub fn read(source: &Path, place: &Path, configuration: &str, wsl: Option<&Wsl>) -> Vec<Listed> {
    let mut found = Vec::new();
    read_folder(source, place, configuration, wsl, 0, &mut found);
    // CMake can write the real folder behind a link, and nobody else knows that name.
    for given in [source, place] {
        let Some(real) = given.canonicalize().ok().filter(|real| real != given) else {
            continue;
        };
        for test in &mut found {
            for path in [&mut test.program, &mut test.file, &mut test.folder] {
                if let Ok(inside) = path.strip_prefix(&real) {
                    *path = given.join(inside);
                }
            }
        }
    }
    found
}

fn read_folder(
    source: &Path,
    place: &Path,
    configuration: &str,
    wsl: Option<&Wsl>,
    depth: usize,
    found: &mut Vec<Listed>,
) {
    let Ok(text) = fs::read_to_string(place.join(LIST)) else {
        return;
    };
    let text = match wsl {
        Some(wsl) => wsl.outside(&text),
        None => text,
    };
    let folders = read_list(&text, source, place, configuration, found);
    if depth < DEEPEST {
        for folder in folders {
            // The folders of a build are like those of the project.
            let source = source.join(&folder);
            read_folder(
                &source,
                &place.join(folder),
                configuration,
                wsl,
                depth + 1,
                found,
            );
        }
    }
}

/// Adds the tests of one list, and gives the folders with more of them.
fn read_list(
    text: &str,
    source: &Path,
    place: &Path,
    configuration: &str,
    found: &mut Vec<Listed>,
) -> Vec<String> {
    let script = Script::read(text);
    let mut folders = Vec::new();
    let mut own: HashMap<String, usize> = HashMap::new();
    // With several configurations, each has its lines.
    let mut is_ours = true;
    for call in &script.calls {
        let values = call.arguments.iter();
        let mut values = values.map(|argument| plain(argument, &script));
        match script.name(call).as_str() {
            "if" | "elseif" => {
                let words: Vec<_> = values.collect();
                is_ours = match &words[..] {
                    [what, _, pattern] if what == "CTEST_CONFIGURATION_TYPE" => {
                        letters_of(pattern).eq_ignore_ascii_case(configuration)
                    }
                    _ => true,
                };
            }
            "else" => is_ours = false,
            "endif" => is_ours = true,
            _ if !is_ours => {}
            "subdirs" => folders.extend(values),
            "add_test" => {
                let Some(name) = values.next() else { continue };
                let program = values.next().filter(|word| word != "NOT_AVAILABLE");
                let Some(program) = program else { continue };
                own.insert(name.clone(), found.len());
                found.push(Listed {
                    name,
                    program: program.into(),
                    arguments: values.collect(),
                    file: source.join(FILE_NAME),
                    line: 1,
                    folder: place.to_owned(),
                    environment: Vec::new(),
                });
            }
            "set_tests_properties" => {
                let test = values.next().and_then(|name| own.get(&name).copied());
                let Some(test) = test else { continue };
                let mut values = values.skip_while(|word| word != "PROPERTIES").skip(1);
                while let (Some(name), Some(value)) = (values.next(), values.next()) {
                    match name.as_str() {
                        "ENVIRONMENT" => {
                            let pairs = value.split(';').filter_map(|it| it.split_once('='));
                            let pairs = pairs.map(|(name, value)| (name.into(), value.into()));
                            found[test].environment = pairs.collect();
                        }
                        "WORKING_DIRECTORY" => found[test].folder = place.join(value),
                        "_BACKTRACE_TRIPLES" => {
                            if let Some((file, line)) = place_in(&value) {
                                (found[test].file, found[test].line) = (file, line);
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    folders
}

/// Without the signs that keep a letter from having a meaning.
fn plain(argument: &Argument, script: &Script) -> String {
    let text = script.text(&argument.range);
    let is_bracket = script.source[..argument.range.start].ends_with('[');
    if is_bracket || !text.contains('\\') {
        return text.to_owned();
    }
    let mut plain = String::new();
    let mut letters = text.chars();
    while let Some(letter) = letters.next() {
        plain.push(match letter {
            '\\' => match letters.next() {
                Some('n') => '\n',
                Some('t') => '\t',
                Some(other) => other,
                None => '\\',
            },
            letter => letter,
        });
    }
    plain
}

/// The word in a pattern such as `^([Dd][Ee][Bb][Uu][Gg])$`.
fn letters_of(pattern: &str) -> String {
    let groups = pattern.split('[').skip(1);
    groups.filter_map(|group| group.chars().next()).collect()
}

/// From `file;line;command;…`, the innermost first. The outermost is what someone wrote
/// for this test, such as a call of an own function.
fn place_in(triples: &str) -> Option<(PathBuf, u32)> {
    let parts: Vec<_> = triples.split(';').collect();
    let mut places = parts.as_chunks::<3>().0.iter().filter_map(|part| {
        let line = part[1].parse().ok().filter(|line| *line > 0)?;
        let is_way = matches!(
            part[2].to_lowercase().as_str(),
            "include" | "add_subdirectory" | "find_package" | "fetchcontent_makeavailable"
        );
        (!is_way).then(|| (PathBuf::from(part[0]), line))
    });
    places.next_back()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_text(text: &str, configuration: &str) -> (Vec<Listed>, Vec<String>) {
        let mut found = Vec::new();
        let (source, place) = (Path::new("/p"), Path::new("/b"));
        let folders = read_list(text, source, place, configuration, &mut found);
        (found, folders)
    }

    #[test]
    fn reads_the_list_of_cmake() {
        let text = r#"# CMake generated
add_test(floats "/b/boat" "0")
set_tests_properties(floats PROPERTIES  TIMEOUT "1" _BACKTRACE_TRIPLES "/p/tests.cmake;3;add_test;/p/tests.cmake;9;boat_test;/p/CMakeLists.txt;4;include;/p/CMakeLists.txt;0;")
add_test([=[sinks (deep)]=] "/b/boat" "a b;c" "q\"x" "" "C:\\x")
set_tests_properties([=[sinks (deep)]=] PROPERTIES WORKING_DIRECTORY "/p/data" ENVIRONMENT "A=1;B=x=y")
add_test(gone NOT_AVAILABLE)
subdirs("sub/a")
"#;
        let (found, folders) = read_text(text, "Debug");
        assert_eq!(folders, ["sub/a"]);
        let [floats, sinks] = &found[..] else {
            panic!("{found:?}")
        };
        assert_eq!(floats.program, Path::new("/b/boat"));
        assert_eq!(floats.arguments, ["0"]);
        assert_eq!(
            (&*floats.file, floats.line),
            (Path::new("/p/tests.cmake"), 9)
        );
        assert_eq!(floats.folder, Path::new("/b"));
        assert_eq!(sinks.name, "sinks (deep)");
        assert_eq!(sinks.arguments, ["a b;c", "q\"x", "", "C:\\x"]);
        assert_eq!(sinks.folder, Path::new("/p/data"));
        let pair = |name: &str, value: &str| (name.to_owned(), value.to_owned());
        assert_eq!(sinks.environment, [pair("A", "1"), pair("B", "x=y")]);
        assert_eq!(
            (&*sinks.file, sinks.line),
            (Path::new("/p/CMakeLists.txt"), 1)
        );
    }

    #[test]
    fn reads_only_one_configuration() {
        let text = r#"if(CTEST_CONFIGURATION_TYPE MATCHES "^([Dd][Ee][Bb][Uu][Gg])$")
  add_test([=[floats]=] "/b/Debug/boat")
elseif(CTEST_CONFIGURATION_TYPE MATCHES "^([Rr][Ee][Ll][Ee][Aa][Ss][Ee])$")
  add_test([=[floats]=] "/b/Release/boat")
else()
  add_test([=[floats]=] NOT_AVAILABLE)
endif()
add_test(always "/b/boat")
"#;
        let (found, _) = read_text(text, "Release");
        let programs: Vec<_> = found.iter().map(|test| test.program.as_path()).collect();
        assert_eq!(
            programs,
            [Path::new("/b/Release/boat"), Path::new("/b/boat")]
        );
    }
}
