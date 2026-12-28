//! Reads what CMake says about a project, and how far a build is.

use std::path::{Path, PathBuf};

use clover_toolchain::diagnostics::{Diagnostic, Severity};

const KINDS: [(&str, Severity); 5] = [
    ("CMake Error", Severity::Error),
    ("CMake Deprecation Error", Severity::Error),
    ("CMake Warning (dev)", Severity::Warning),
    ("CMake Warning", Severity::Warning),
    ("CMake Deprecation Warning", Severity::Warning),
];

/// CMake names files from `folder`, where the project is.
pub fn read(text: &str, folder: &Path) -> Vec<Diagnostic> {
    let mut found: Vec<Diagnostic> = Vec::new();
    let mut lines = text.lines().peekable();
    while let Some(line) = lines.next() {
        let start = KINDS.iter().find_map(|(words, severity)| {
            let rest = line.strip_prefix(words)?;
            // Not a word that only starts in the same way.
            rest.starts_with([':', ' ']).then_some((rest, *severity))
        });
        let Some((rest, severity)) = start else {
            continue;
        };
        let mut paragraphs = Paragraphs::default();
        let place = match rest.trim_start().strip_prefix("at ") {
            Some(place) => read_place(place, folder),
            None => {
                let words = rest.trim_start_matches([':', ' ']);
                match words.strip_prefix("in ") {
                    // "CMake Error in CMakeLists.txt:"
                    Some(file) => Some((folder.join(file.trim_end_matches(':')), 1)),
                    None => {
                        paragraphs.add(words);
                        None
                    }
                }
            }
        };
        // Its words are indented, or follow an empty line.
        while let Some(next) = lines.next_if(|next| next.is_empty() || next.starts_with("  ")) {
            paragraphs.add(next.trim());
        }
        let mut calls = Vec::new();
        if lines
            .next_if(|next| next.starts_with("Call Stack"))
            .is_some()
        {
            while let Some(next) = lines.next_if(|next| next.starts_with("  ")) {
                calls.extend(read_place(next.trim(), folder));
            }
        }
        // A module of CMake found the mistake, but the project has it.
        let is_ours = |(file, _): &&(PathBuf, u32)| file.starts_with(folder);
        let place = place
            .iter()
            .chain(&calls)
            .find(is_ours)
            .cloned()
            .or(place)
            .unwrap_or_default();
        let message = paragraphs.first_words();
        if message.is_empty() {
            continue;
        }
        let problem = Diagnostic {
            severity,
            file: place.0,
            line: place.1,
            column: place.1.min(1),
            ..Diagnostic::about_program(message)
        };
        if !found.contains(&problem) {
            found.push(problem);
        }
    }
    found
}

/// Such as `src/CMakeLists.txt:12 (add_executable):`.
fn read_place(text: &str, folder: &Path) -> Option<(PathBuf, u32)> {
    let text = text.trim_end_matches(':');
    let text = match text.rsplit_once(" (") {
        Some((place, _)) if text.ends_with(')') => place,
        _ => text,
    };
    let (file, line) = text.rsplit_once(':')?;
    Some((folder.join(file), line.parse().ok()?))
}

#[derive(Default)]
struct Paragraphs {
    all: Vec<String>,
    is_open: bool,
}

impl Paragraphs {
    fn add(&mut self, line: &str) {
        match self.all.last_mut() {
            _ if line.is_empty() => self.is_open = false,
            Some(last) if self.is_open => {
                last.push(' ');
                last.push_str(line);
            }
            _ => {
                self.all.push(line.to_owned());
                self.is_open = true;
            }
        }
    }

    /// The first paragraph says what is wrong. CMake gives names and other things a
    /// paragraph of their own, also in the middle of a sentence.
    fn first_words(&self) -> String {
        let mut words = String::new();
        for (index, paragraph) in self.all.iter().enumerate() {
            words.push_str(paragraph);
            let goes_on = |next: &String| {
                next.starts_with(|first: char| first == '"' || first.is_lowercase())
            };
            let is_whole = paragraph.ends_with(['.', '!', '?']);
            let has_more = !is_whole && self.all.get(index + 1).is_some_and(goes_on);
            if !paragraph.ends_with(':') && !has_more {
                break;
            }
            words.push(' ');
        }
        words.trim_end().to_owned()
    }
}

/// How much of a build is done, in percent, if this line of Ninja or Make says so.
pub fn percent(line: &str) -> Option<u8> {
    let (inside, _) = line.strip_prefix('[')?.split_once(']')?;
    if let Some(percent) = inside.trim().strip_suffix('%') {
        return percent.parse().ok();
    }
    let (done, all) = inside.split_once('/')?;
    let (done, all): (u64, u64) = (done.trim().parse().ok()?, all.trim().parse().ok()?);
    u8::try_from(done * 100 / all.max(1)).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_place_and_the_reason() {
        let text = "\
-- Detecting C compile features - done
CMake Error at CMakeLists.txt:5 (add_executable):
  Cannot find source file:

    nope.c

  Tried extensions .c .C .c++


CMake Warning (dev) at sub/CMakeLists.txt:2 (message):
  Two lines of
  one thought.
This warning is for project developers.  Use -Wno-dev to suppress it.

CMake Error at CMakeLists.txt:9:
  Parse error.  Function missing ending \")\".  End of file reached.


-- Configuring incomplete, errors occurred!
";
        let found = read(text, Path::new("/p"));
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].file, Path::new("/p/CMakeLists.txt"));
        assert_eq!((found[0].line, found[0].column), (5, 1));
        assert_eq!(found[0].message, "Cannot find source file: nope.c");
        assert_eq!(found[1].severity, Severity::Warning);
        assert_eq!(found[1].message, "Two lines of one thought.");
        assert_eq!(found[2].line, 9);
    }

    #[test]
    fn blames_the_project_and_not_a_module() {
        let text = "\
CMake Error at /usr/share/cmake-3.28/Modules/FindPackageHandleStandardArgs.cmake:230 (message):
  Could NOT find ZLIB (missing: ZLIB_LIBRARY ZLIB_INCLUDE_DIR)
Call Stack (most recent call first):
  /usr/share/cmake-3.28/Modules/FindZLIB.cmake:199 (FIND_PACKAGE_HANDLE_STANDARD_ARGS)
  cmake/libraries.cmake:3 (find_package)
  CMakeLists.txt:12 (include)
";
        let found = read(text, Path::new("/p"));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].file, Path::new("/p/cmake/libraries.cmake"));
        assert_eq!(found[0].line, 3);
        assert!(found[0].message.starts_with("Could NOT find ZLIB"));
    }

    #[test]
    fn puts_a_sentence_with_a_name_together() {
        let text = "\
CMake Error at /usr/share/cmake-3.28/Modules/CMakeTestCCompiler.cmake:67 (message):
  The C compiler

    \"/usr/bin/clang\"

  is not able to compile a simple test program.

  It fails with the following output:

    Change Dir: '/tmp'
Call Stack (most recent call first):
  CMakeLists.txt:2 (project)
";
        let found = read(text, Path::new("/p"));
        assert_eq!(
            found[0].message,
            "The C compiler \"/usr/bin/clang\" is not able to compile a simple test program."
        );
        assert_eq!(found[0].line, 2);
    }

    #[test]
    fn reads_messages_without_a_place() {
        let text = "CMake Error: The source directory \"/p\" does not exist.\nCMake Errors are bad";
        let found = read(text, Path::new("/p"));
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].line, found[0].file.as_os_str().len()), (0, 0));
    }

    #[test]
    fn knows_how_far_a_build_is() {
        assert_eq!(percent("[3/12] Building C object a.o"), Some(25));
        assert_eq!(percent("[ 45%] Building C object a.o"), Some(45));
        assert_eq!(percent("[wrong] text"), None);
        assert_eq!(percent("main.c:1:2: error: x"), None);
    }
}
