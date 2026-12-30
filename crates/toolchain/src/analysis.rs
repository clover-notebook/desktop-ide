//! Looks for mistakes that only happen on some ways through a program, such as memory
//! that is used after it was freed. The compiler follows these ways without running
//! anything, and says step by step how each mistake comes about.
//!
//! Clang and GCC both write what they find as SARIF, a form of JSON.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use clover_words::t;
use serde_json::Value;

use crate::compiler::{Compiler, Family};
use crate::diagnostics::{Diagnostic, Severity};
use crate::language::Language;
use crate::process;

/// The first GCC that writes the form that is read here.
const OLDEST_GCC: u32 = 13;
/// Nobody follows a longer way. Its end says the most.
const MOST_STEPS: usize = 14;

pub struct Question {
    pub compiler: Compiler,
    pub language: Language,
    /// The options of the file, without its name.
    pub flags: Vec<String>,
    /// Where the compiler starts.
    pub folder: PathBuf,
    /// The file as it is on the disk, or as `text` says.
    pub path: PathBuf,
    /// For a program that isn't in any file yet, such as the cells of a notebook. It is
    /// written to `path` first.
    pub text: Option<String>,
    /// A folder for what the compiler writes.
    pub place: PathBuf,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    /// Each way is in the notes of its mistake.
    Found(Vec<Diagnostic>),
    /// The compiler can't read the file, for example because it has mistakes.
    Unreadable,
    Stopped,
}

/// Why this compiler can't do it, in words for people.
pub fn problem_with(compiler: &Compiler, language: Language) -> Option<&'static str> {
    if compiler.boxed {
        return Some(t(
            "The compiler of the safe box can't look for these mistakes. Choose another one in the menu beside Run.",
        ));
    }
    match (compiler.family, language) {
        (Family::Clang, _) => None,
        (Family::Gcc, Language::Cpp) => Some(t(
            "GCC only finds these mistakes in C. For C++, choose Clang in the menu beside Run.",
        )),
        (Family::Gcc, Language::C) if compiler.major < OLDEST_GCC => Some(t(
            "This GCC is too old to look for these mistakes. Choose Clang, or GCC 13 or newer.",
        )),
        (Family::Gcc, Language::C) => None,
    }
}

pub fn look(question: &Question, stop: &AtomicBool) -> Result<Answer, String> {
    let Question {
        compiler, place, ..
    } = question;
    fs::create_dir_all(place).map_err(|error| {
        t!(
            "{folder} can't be used: {error}",
            folder = place.display(),
            error
        )
    })?;
    if let Some(text) = &question.text {
        fs::write(&question.path, text).map_err(|error| {
            t!(
                "{folder} can't be used: {error}",
                folder = place.display(),
                error
            )
        })?;
    }
    let file = place.join("found.sarif");
    // The answer about another file must not count for this one.
    let _ = fs::remove_file(&file);
    let mut command = compiler.command(question.language);
    command.current_dir(&question.folder).args(&question.flags);
    match compiler.family {
        Family::Clang => {
            let form = ["--analyze", "-Xclang", "-analyzer-output=sarif", "-o"];
            command.args(form).arg(&file);
        }
        Family::Gcc => {
            command.args([
                "-fanalyzer",
                // Every malloc without a test for null would be a warning.
                "-Wno-analyzer-possible-null-dereference",
                "-Wno-analyzer-possible-null-argument",
                "-fdiagnostics-format=sarif-stderr",
                "-c",
                "-o",
            ]);
            command.arg(place.join("unused.o"));
        }
    }
    // As the last one it wins over that of the project.
    command.arg("-Wno-error").arg(&question.path);
    let finished = process::run(command, stop).map_err(|error| {
        t!(
            "{compiler} can't be started: {error}",
            compiler = compiler.name(),
            error
        )
    })?;
    let Some(finished) = finished else {
        return Ok(Answer::Stopped);
    };
    let text = match compiler.family {
        Family::Clang => {
            let text = fs::read_to_string(&file).unwrap_or_default();
            let linux = compiler.linux();
            linux.map_or(text.clone(), |linux| linux.outside(&text))
        }
        Family::Gcc if finished.status.success() => finished.errors,
        Family::Gcc => String::new(),
    };
    let start = text.find('{').unwrap_or(text.len());
    // GCC can write another line after it.
    let mut values = serde_json::Deserializer::from_str(&text[start..]).into_iter::<Value>();
    let Some(Ok(read)) = values.next() else {
        return Ok(Answer::Unreadable);
    };
    let mut found = problems(&read, &question.folder);
    name_like(&question.path, &mut found);
    Ok(Answer::Found(found))
}

/// Clang writes the real name of a file, such as the long one of a short name on
/// Windows. The mistakes belong to the file under the name that it was asked with.
fn name_like(asked: &Path, found: &mut [Diagnostic]) {
    let Ok(real) = asked.canonicalize() else {
        return;
    };
    for problem in found {
        let notes = problem.notes.iter_mut().map(|note| &mut note.file);
        for file in notes.chain([&mut problem.file]) {
            if file.canonicalize().is_ok_and(|it| it == real) {
                *file = asked.to_owned();
            }
        }
    }
}

fn list<'a>(value: &'a Value, name: &str) -> &'a [Value] {
    value[name].as_array().map_or(&[], Vec::as_slice)
}

fn problems(read: &Value, folder: &Path) -> Vec<Diagnostic> {
    let mut texts = Texts::default();
    let mut found = Vec::new();
    for run in list(read, "runs") {
        for result in list(run, "results") {
            let rule = result["ruleId"].as_str().unwrap_or_default();
            // GCC also repeats its usual warnings here, which a build shows.
            let is_usual = rule.starts_with('-') && !rule.starts_with("-Wanalyzer");
            let place = result["locations"].get(0);
            let Some(place) = place.filter(|_| !is_usual) else {
                continue;
            };
            let Some(mut problem) = texts.message(&result["message"], place, folder) else {
                continue;
            };
            let line = texts.line(&problem.file, problem.line);
            let above = problem.line.saturating_sub(1);
            if is_accepted(line, "NOLINT", rule)
                || is_accepted(texts.line(&problem.file, above), "NOLINTNEXTLINE", rule)
            {
                continue;
            }
            // A value that nobody reads harms nobody.
            problem.severity = match rule.starts_with("deadcode.") {
                true => Severity::Note,
                false => Severity::Warning,
            };
            problem.option = Some(match rule.strip_prefix('-') {
                Some(_) => rule.to_owned(),
                None => format!("clang-analyzer-{rule}"),
            });
            problem.notes = texts.way(result, folder, &problem);
            found.push(problem);
        }
    }
    found
}

/// The comments that accept advice of Clang-Tidy also work here: `NOLINT` for everything
/// on a line, and `NOLINT(clang-analyzer-unix.Malloc)` or `NOLINT(clang-analyzer-*)`.
fn is_accepted(line: &str, word: &str, rule: &str) -> bool {
    let Some((_, rest)) = line.split_once(word) else {
        return false;
    };
    let Some(rest) = rest.strip_prefix('(') else {
        // Not the start of another word, such as NOLINTBEGIN.
        return !rest.starts_with(|next: char| next.is_alphanumeric());
    };
    let rules = rest.split(')').next().unwrap_or_default();
    rules.split(',').map(str::trim).any(|accepted| {
        let accepted = accepted.strip_prefix("clang-analyzer-").unwrap_or(accepted);
        match accepted.strip_suffix('*') {
            Some(start) => rule.starts_with(start),
            None => accepted == rule,
        }
    })
}

/// The files that messages are about, to know where a column is in bytes.
#[derive(Default)]
struct Texts(HashMap<PathBuf, String>);

impl Texts {
    fn line(&mut self, file: &Path, number: u32) -> &str {
        let text = self.0.entry(file.to_owned()).or_insert_with(|| {
            let bytes = fs::read(file).unwrap_or_default();
            String::from_utf8_lossy(&bytes).into_owned()
        });
        let line = (number as usize).checked_sub(1);
        line.and_then(|line| text.lines().nth(line))
            .unwrap_or_default()
    }

    fn message(&mut self, words: &Value, place: &Value, folder: &Path) -> Option<Diagnostic> {
        let place = &place["physicalLocation"];
        let file = path_of(place["artifactLocation"]["uri"].as_str()?, folder);
        let region = &place["region"];
        let number = |name: &str| region[name].as_u64().and_then(|it| u32::try_from(it).ok());
        let line = number("startLine")?;
        let text = self.line(&file, line);
        let column = in_bytes(text, number("startColumn").unwrap_or(1));
        let end = number("endColumn").filter(|_| number("endLine").is_none_or(|end| end == line));
        let end = end.map(|end| in_bytes(text, end));
        Some(Diagnostic {
            severity: Severity::Note,
            line,
            column,
            end: end.filter(|end| *end > column).map(|end| (line, end)),
            message: words["text"].as_str()?.to_owned(),
            option: None,
            notes: Vec::new(),
            file,
        })
    }

    /// The steps that lead to the mistake, without the last one, which says it again.
    fn way(&mut self, result: &Value, folder: &Path, problem: &Diagnostic) -> Vec<Diagnostic> {
        let flow = result["codeFlows"].get(0);
        let flow = flow.and_then(|flow| flow["threadFlows"].get(0));
        let Some(flow) = flow else {
            return Vec::new();
        };
        let mut steps: Vec<Diagnostic> = Vec::new();
        for step in list(flow, "locations") {
            if step["importance"] == "unimportant" {
                continue;
            }
            let place = &step["location"];
            let Some(step) = self.message(&place["message"], place, folder) else {
                continue;
            };
            let is_again = steps.last().is_some_and(|last| *last == step)
                || (step.message == problem.message && step.line == problem.line);
            if !is_again {
                steps.push(step);
            }
        }
        let left_out = steps.len().saturating_sub(MOST_STEPS);
        steps.drain(..left_out);
        for (index, step) in steps.iter_mut().enumerate() {
            step.message = format!("{}. {}", left_out + index + 1, step.message);
        }
        steps
    }
}

/// Letters are counted from 1.
fn in_bytes(line: &str, letter: u32) -> u32 {
    let before = line.chars().take((letter as usize).saturating_sub(1));
    before.map(char::len_utf8).sum::<usize>() as u32 + 1
}

/// `file:///home/a%20b/c.c`, `file:///C:/a.c`, `file:///C:///a.c` as Clang writes it on
/// Windows, or a name beside the folder.
fn path_of(address: &str, folder: &Path) -> PathBuf {
    let path = decoded(address.strip_prefix("file://").unwrap_or(address));
    let has_drive = path.starts_with('/') && path.as_bytes().get(2) == Some(&b':');
    if !has_drive {
        return folder.join(path);
    }
    let (drive, rest) = path[1..].split_at(2);
    folder.join(format!("{drive}/{}", rest.trim_start_matches('/')))
}

fn decoded(address: &str) -> String {
    let mut bytes = Vec::with_capacity(address.len());
    let mut rest = address.as_bytes();
    while let [first, more @ ..] = rest {
        let code = more
            .get(..2)
            .and_then(|code| std::str::from_utf8(code).ok());
        let code = code.and_then(|code| u8::from_str_radix(code, 16).ok());
        let code = code.filter(|_| *first == b'%');
        bytes.push(code.unwrap_or(*first));
        rest = if code.is_some() { &more[2..] } else { more };
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn finds_the_file_behind_an_address() {
        let folder = Path::new("/p");
        assert_eq!(path_of("a.c", folder), Path::new("/p/a.c"));
        let address = "file:///home/%C3%A9t%C3%A9%20a/100%25.c";
        assert_eq!(path_of(address, folder), Path::new("/home/été a/100%.c"));
        assert_eq!(path_of("file:///C:/a/b.c", folder), folder.join("C:/a/b.c"));
        let address = "file:///C:///a%20b/b.c";
        assert_eq!(
            path_of(address, folder).to_str(),
            folder.join("C:/a b/b.c").to_str()
        );
        assert_eq!(decoded("50% %zz"), "50% %zz");
    }

    #[cfg(unix)]
    #[test]
    fn gives_a_file_the_name_that_it_was_asked_with() {
        let folder = tempfile::tempdir().unwrap();
        let (real, short) = (
            folder.path().join("long name"),
            folder.path().join("LONG~1"),
        );
        fs::create_dir(&real).unwrap();
        fs::write(real.join("a.c"), "").unwrap();
        std::os::unix::fs::symlink(&real, &short).unwrap();
        let at = |file: &Path| Diagnostic {
            file: file.to_owned(),
            ..Diagnostic::about_program("It crashes".into())
        };
        let mut found = [at(&real.join("a.c"))];
        found[0].notes = vec![at(&real.join("a.c")), at(Path::new("/usr/b.h"))];
        name_like(&short.join("a.c"), &mut found);
        assert_eq!(found[0].file, short.join("a.c"));
        assert_eq!(found[0].notes[0].file, short.join("a.c"));
        assert_eq!(found[0].notes[1].file, Path::new("/usr/b.h"));
    }

    #[test]
    fn knows_what_a_person_accepted() {
        let rule = "unix.Malloc";
        let accepts = |line| is_accepted(line, "NOLINT", rule);
        assert!(accepts("free(a); // NOLINT"));
        assert!(accepts(
            "free(a); /* NOLINT(x, clang-analyzer-unix.Malloc) */"
        ));
        assert!(accepts("free(a); // NOLINT(clang-analyzer-*)"));
        assert!(!accepts("free(a); // NOLINT(clang-analyzer-core.*)"));
        assert!(!accepts("free(a); // NOLINTNEXTLINE"));
        assert!(!accepts("free(a);"));
        assert!(is_accepted("// NOLINTNEXTLINE", "NOLINTNEXTLINE", rule));
    }

    #[test]
    fn keeps_the_end_of_a_long_way() {
        let place = |line: u32| {
            json!({ "physicalLocation": {
                "artifactLocation": { "uri": "gone.c" },
                "region": { "startLine": line, "startColumn": 2 }
            }})
        };
        let step = |line: u32| {
            let mut location = place(line);
            location["message"] = json!({ "text": format!("At {line}") });
            json!({ "location": location })
        };
        let steps: Vec<_> = (1..=20).map(step).collect();
        let read = json!({ "runs": [{ "results": [
            { "ruleId": "-Wunused", "message": { "text": "no" }, "locations": [place(1)] },
            {
                "ruleId": "core.X", "message": { "text": "At 20" }, "locations": [place(20)],
                "codeFlows": [{ "threadFlows": [{ "locations": steps }] }]
            },
        ]}]});
        let found = problems(&read, Path::new("/p"));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].option.as_deref(), Some("clang-analyzer-core.X"));
        let notes: Vec<_> = found[0]
            .notes
            .iter()
            .map(|it| it.message.as_str())
            .collect();
        assert_eq!(notes.len(), MOST_STEPS);
        assert_eq!((notes[0], notes[13]), ("6. At 6", "19. At 19"));
    }
}
