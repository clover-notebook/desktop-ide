//! Finds the `#include` lines of a source file that nothing needs. clangd says where the
//! names in the file come from, and the compiler proves that the program stays the same.

use std::collections::HashSet;
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::thread;

use clover_words::t;

use crate::build::read_dependencies;
use crate::compiler::Compiler;
use crate::language::Language;
use crate::process::{self, Finished};

/// Some headers give these to everyone, so they aren't a reason for one of them.
const SHARED: [&str; 7] = [
    "size_t",
    "ptrdiff_t",
    "NULL",
    "nullptr_t",
    "max_align_t",
    "wchar_t",
    "ssize_t",
];

/// Every header has these.
const KEYWORDS: [&str; 24] = [
    "int", "char", "void", "return", "const", "static", "unsigned", "long", "short", "double",
    "float", "struct", "enum", "union", "typedef", "extern", "sizeof", "else", "for", "while",
    "define", "undef", "inline", "signed",
];

const OF_C: &str = "assert complex ctype errno fenv float inttypes iso646 limits locale math \
    setjmp signal stdalign stdarg stdatomic stdbit stdbool stdckdint stddef stdint stdio \
    stdlib stdnoreturn string tgmath threads time uchar wchar wctype";

pub struct Question {
    pub compiler: Compiler,
    pub language: Language,
    /// The options of the file, without its name.
    pub flags: Vec<String>,
    /// Where the compiler starts.
    pub folder: PathBuf,
    /// The file, which can have changes that nobody saved.
    pub path: PathBuf,
    pub text: String,
    /// A folder that nobody else uses.
    pub place: PathBuf,
}

/// A name in the file that belongs to another one.
#[derive(Clone, Debug, Default)]
pub struct Name {
    pub word: String,
    /// The header that clangd names for it, as in the `#include` line.
    pub header: Option<String>,
    /// The files that declare it.
    pub places: Vec<PathBuf>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tidied {
    pub text: String,
    /// The headers that went, such as `<string.h>`.
    pub removed: Vec<String>,
    pub is_sorted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Include {
    /// The whole line with its end.
    line: Range<usize>,
    /// With its quotes or brackets.
    name: String,
    /// It depends on a condition, or someone wrote that it has to stay.
    is_fixed: bool,
}

impl Include {
    fn is_standard(&self) -> bool {
        let name = self.name.strip_prefix('<');
        let Some(name) = name.and_then(|name| name.strip_suffix('>')) else {
            return false;
        };
        match name.strip_suffix(".h") {
            Some(name) => OF_C.split_whitespace().any(|known| known == name),
            None => !name.contains(['/', '.']),
        }
    }
}

fn list(text: &str) -> Vec<Include> {
    let (mut all, mut at, mut depth) = (Vec::new(), 0, 0usize);
    let mut is_comment = false;
    for line in text.split_inclusive('\n') {
        let range = at..at + line.len();
        at = range.end;
        let was_comment = is_comment;
        is_comment = ends_in_comment(line, is_comment);
        let word = line.trim_start().strip_prefix('#').map(str::trim_start);
        let Some(word) = word.filter(|_| !was_comment) else {
            continue;
        };
        if word.starts_with("if") {
            depth += 1;
        } else if word.starts_with("endif") {
            depth = depth.saturating_sub(1);
        } else if let Some(rest) = word.strip_prefix("include") {
            let rest = rest.trim();
            let end = match rest.chars().next() {
                Some('<') => '>',
                Some('"') => '"',
                _ => continue,
            };
            let Some(length) = rest[1..].find(end) else {
                continue;
            };
            let (name, after) = rest.split_at(length + 2);
            all.push(Include {
                line: range,
                name: name.to_owned(),
                is_fixed: depth > 0 || after.contains("keep") || is_comment,
            });
        }
    }
    all
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|letter: char| !letter.is_alphanumeric() && letter != '_')
        .filter(|word| word.len() > 2 && !word.starts_with(|first: char| first.is_ascii_digit()))
}

/// The words in code that depends on an `#if`.
fn conditional_words(text: &str) -> HashSet<&str> {
    let (mut found, mut depth) = (HashSet::new(), 0usize);
    for line in text.lines() {
        match line.trim_start().strip_prefix('#').map(str::trim_start) {
            Some(word) if word.starts_with("if") => depth += 1,
            Some(word) if word.starts_with("endif") => depth = depth.saturating_sub(1),
            Some(word) if word.starts_with("el") || word.starts_with("include") => {}
            _ if depth > 0 => {
                let code = line.split("//").next().unwrap_or_default();
                found.extend(words(code).filter(|word| !KEYWORDS.contains(word)));
            }
            _ => {}
        }
    }
    found
}

fn ends_in_comment(line: &str, mut is_inside: bool) -> bool {
    let mut rest = line;
    loop {
        let (sign, length) = match is_inside {
            true => (rest.find("*/"), 2),
            false => {
                let end = rest.find("//").unwrap_or(rest.len());
                (rest[..end].find("/*"), 2)
            }
        };
        let Some(at) = sign else { return is_inside };
        rest = &rest[at + length..];
        is_inside = !is_inside;
    }
}

/// Removes what nothing needs, and puts headers of the standard library that stand below
/// each other in order. The order of others can matter, so it stays.
pub fn tidy(question: &Question, names: &[Name]) -> Result<Tidied, String> {
    fs::create_dir_all(&question.place).map_err(|error| {
        let place = question.place.display();
        t!("{place} can't be used: {error}", place, error)
    })?;
    let all = list(&question.text);
    // clangd and the compiler can write the same path in two ways.
    let mut names = names.to_vec();
    for place in names.iter_mut().flat_map(|name| &mut name.places) {
        if let Ok(real) = place.canonicalize() {
            *place = real;
        }
    }
    let mut unneeded = question.unneeded(&all, &names);
    let before = question.compile(&question.text)?;
    let before = before.map_err(|errors| first_problem(&errors))?;
    let is_same = |gone: &[&Include]| -> Result<bool, String> {
        // An empty line keeps the numbers of all others.
        let mut text = question.text.clone();
        for include in gone.iter().rev() {
            text.replace_range(include.line.clone(), "\n");
        }
        // The standard library may start itself in each file that includes it, such as
        // <iostream> for std::cout, which nobody misses.
        let only_standard = gone.iter().all(|include| include.is_standard());
        Ok(question
            .compile(&text)?
            .is_ok_and(|after| only_standard || after == before))
    };
    if !unneeded.is_empty() && !is_same(&unneeded)? {
        let mut kept: Vec<&Include> = Vec::new();
        for include in unneeded {
            kept.push(include);
            if !is_same(&kept)? {
                kept.pop();
            }
        }
        unneeded = kept;
    }
    let removed = unneeded.iter().map(|include| include.name.clone());
    let mut answer = Tidied {
        removed: removed.collect(),
        text: without(&question.text, &unneeded),
        is_sorted: false,
    };
    let sorted = sorted(&answer.text);
    if sorted != answer.text && question.compile(&sorted)?.is_ok() {
        answer.text = sorted;
        answer.is_sorted = true;
    }
    Ok(answer)
}

/// Takes the lines out, and one of two empty lines that meet there.
fn without(text: &str, gone: &[&Include]) -> String {
    let mut text = text.to_owned();
    for include in gone.iter().rev() {
        let Range { start, mut end } = include.line.clone();
        let before = text[..start].lines().next_back().unwrap_or_default();
        let after = text[end..].split_inclusive('\n').next().unwrap_or_default();
        if before.trim().is_empty() && after.trim().is_empty() {
            end += after.len();
        }
        text.replace_range(start..end, "");
    }
    text
}

fn sorted(text: &str) -> String {
    let mut text = text.to_owned();
    let all = list(&text);
    let is_free = |include: &&Include| include.is_standard() && !include.is_fixed;
    let mut at = 0;
    while at < all.len() {
        let mut group: Vec<&Include> = Vec::new();
        for include in all[at..].iter().take_while(is_free) {
            if group
                .last()
                .is_some_and(|last| last.line.end != include.line.start)
            {
                break;
            }
            group.push(include);
        }
        at += group.len().max(1);
        let (Some(first), Some(last)) = (group.first(), group.last()) else {
            continue;
        };
        let range = first.line.start..last.line.end;
        // The last line of a file can lack its end.
        if !text[range.clone()].ends_with('\n') {
            continue;
        }
        group.sort_by(|one, other| one.name.cmp(&other.name));
        let lines: String = group
            .iter()
            .map(|include| &text[include.line.clone()])
            .collect();
        text.replace_range(range, &lines);
    }
    text
}

impl Question {
    fn unneeded<'a>(&self, all: &'a [Include], names: &[Name]) -> Vec<&'a Include> {
        let reached: Vec<_> = thread::scope(|scope| {
            let started = all
                .iter()
                .enumerate()
                .map(|(index, include)| scope.spawn(move || self.reached(index, include)));
            let started: Vec<_> = started.collect();
            let ended = started.into_iter().map(|it| it.join().ok().flatten());
            ended.collect()
        });
        // The same one twice is needed at most once.
        let first = |index: usize| {
            let include = &all[index];
            let mut others = all[..index].iter().filter(|other| !other.is_fixed);
            include.is_fixed || others.all(|other| other.name != include.name)
        };
        let stem = self.path.file_stem().unwrap_or_default();
        let mut needed: Vec<bool> = all
            .iter()
            .zip(&reached)
            .map(|(include, reached)| {
                let name = include.name.trim_matches(['<', '>', '"']);
                let is_own = !include.is_standard() && Path::new(name).file_stem() == Some(stem);
                include.is_fixed || reached.is_none() || is_own
            })
            .collect();
        let gives = |index: usize, name: &Name| {
            let files = reached[index].as_ref();
            let named = name.header.as_ref() == Some(&all[index].name);
            named
                || files.is_some_and(|files| name.places.iter().any(|place| files.contains(place)))
        };
        let (shared, own): (Vec<_>, Vec<_>) = names
            .iter()
            .partition(|name| SHARED.contains(&name.word.as_str()));
        for name in own.into_iter().chain(shared) {
            let givers: Vec<_> = (0..all.len())
                .filter(|&index| first(index) && gives(index, name))
                .collect();
            let is_shared = SHARED.contains(&name.word.as_str());
            if is_shared && givers.iter().any(|&index| needed[index]) {
                continue;
            }
            let named = givers
                .iter()
                .find(|&&index| name.header.as_ref() == Some(&all[index].name));
            // The one that brings the least besides it was most likely meant.
            let size = |index: &&usize| reached[**index].as_ref().map_or(usize::MAX, HashSet::len);
            if let Some(&index) = named.or_else(|| givers.iter().min_by_key(size)) {
                needed[index] = true;
            }
        }
        // clangd only knows the names of code that counts here. On another system it can be
        // other code, which needs its headers too.
        let known: HashSet<_> = names.iter().map(|name| name.word.as_str()).collect();
        let mut hidden = conditional_words(&self.text);
        hidden.retain(|word| !known.contains(word));
        if !hidden.is_empty() {
            for (needed, reached) in needed.iter_mut().zip(&reached) {
                let files = reached.iter().flatten().filter(|_| !*needed);
                let mut texts = files.filter_map(|file| fs::read(file).ok());
                let is_there = texts.any(|text| {
                    let text = String::from_utf8_lossy(&text);
                    words(&text).any(|word| hidden.contains(word))
                });
                *needed |= is_there;
            }
        }
        let gone = (0..all.len()).filter(|&index| !needed[index] || !first(index));
        gone.map(|index| &all[index]).collect()
    }

    /// All files that come with a header, or `None` if it can't stand alone.
    fn reached(&self, index: usize, include: &Include) -> Option<HashSet<PathBuf>> {
        // Definitions before it can decide what it includes.
        let before = self.text[..include.line.start].lines();
        let defined =
            before.filter(|line| line.trim_start().starts_with("#define") && !line.ends_with('\\'));
        let defined: String = defined.map(|line| format!("{line}\n")).collect();
        let text = format!("{defined}#include {}\n", include.name);
        let place = self.place.join(format!("header-{index}"));
        let finished = self.run(&place, &text, &["-M".as_ref()]).ok()?;
        let files = finished
            .status
            .success()
            .then(|| read_dependencies(&finished.output))?;
        let files = files.iter().map(|file| self.folder.join(file));
        Some(files.filter_map(|file| file.canonicalize().ok()).collect())
    }

    /// What the compiler makes of a text, or its mistakes.
    fn compile(&self, text: &str) -> Result<Result<Vec<u8>, String>, String> {
        let object = self.place.join("made.o");
        let _ = fs::remove_file(&object);
        let mut flags: Vec<&std::ffi::OsStr> = vec!["-c".as_ref(), "-g0".as_ref(), "-o".as_ref()];
        flags.push(object.as_os_str());
        if self.language == Language::C {
            // Older ones only warn, and guess what it could be.
            flags.push("-Werror=implicit-function-declaration".as_ref());
        }
        let finished = self.run(&self.place.join("whole"), text, &flags)?;
        if !finished.status.success() {
            return Ok(Err(finished.errors));
        }
        let mut made = fs::read(&object).map_err(|error| error.to_string())?;
        // The files of Windows can note the time.
        if !made.starts_with(b"\x7fELF") && made.len() > 8 && self.compiler.for_windows {
            made[4..8].fill(0);
        }
        Ok(Ok(made))
    }

    fn run(
        &self,
        place: &Path,
        text: &str,
        flags: &[&std::ffi::OsStr],
    ) -> Result<Finished, String> {
        let ending = match self.language {
            Language::C => "c",
            Language::Cpp => "cpp",
        };
        let file = place.with_extension(ending);
        fs::write(&file, text).map_err(|error| {
            t!(
                "{file} can't be written: {error}",
                file = file.display(),
                error
            )
        })?;
        let mut command = self.compiler.command(self.language);
        command.current_dir(&self.folder).args(&self.flags);
        if let Some(folder) = self.path.parent() {
            // The headers beside the real file.
            command.arg("-iquote").arg(folder);
        }
        command.arg("-w").args(flags).arg(&file);
        let finished = process::run(command, &AtomicBool::new(false)).map_err(|error| {
            t!(
                "{compiler} can't be started: {error}",
                compiler = self.compiler.name(),
                error
            )
        })?;
        Ok(finished.expect("nothing stops it"))
    }
}

fn first_problem(errors: &str) -> String {
    let problem = errors.lines().find_map(|line| line.split_once("error: "));
    let words = problem.map_or(errors, |(_, words)| words);
    t!("Correct the mistakes in the file first: {words}", words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_lines() {
        let text = "/* old\n#include <a.h>\n*/\n#include <b.h> // needed\n#  include \"c d.h\"\n\
                    #ifdef X\n#include <e.h>\n#endif\n#include <f.h> // keep\n#include NAME\n";
        let found: Vec<_> = list(text)
            .into_iter()
            .map(|include| (include.name, include.is_fixed))
            .collect();
        let expected = [
            ("<b.h>", false),
            ("\"c d.h\"", false),
            ("<e.h>", true),
            ("<f.h>", true),
        ];
        assert_eq!(
            found,
            expected.map(|(name, fixed)| (name.to_owned(), fixed))
        );
    }

    #[test]
    fn sorts_only_the_standard_library() {
        let text = "#include <vector>\n#include <cmath> // sin\n#include <windows.h>\n\
                    #include <b.h>\n#include <a.h>\n\n#include <time.h>\n#include <math.h>\n";
        let expected = "#include <cmath> // sin\n#include <vector>\n#include <windows.h>\n\
                        #include <b.h>\n#include <a.h>\n\n#include <math.h>\n#include <time.h>\n";
        assert_eq!(sorted(text), expected);
    }

    #[test]
    fn leaves_no_gap() {
        let text = "// Mine\n\n#include <a.h>\n\n#include <b.h>\nint x;\n";
        let all = list(text);
        assert_eq!(
            without(text, &[&all[0]]),
            "// Mine\n\n#include <b.h>\nint x;\n"
        );
        assert_eq!(
            without(text, &[&all[1]]),
            "// Mine\n\n#include <a.h>\n\nint x;\n"
        );
        assert_eq!(without(text, &[&all[0], &all[1]]), "// Mine\n\nint x;\n");
    }
}
