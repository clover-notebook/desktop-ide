//! The copies of the source files, in which numbers can change.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::{fs, io};

use clover_toolchain::diagnostics::Diagnostic;
use clover_toolchain::language::{self, Language};
use serde_json::json;

use crate::find::{Number, Role, find};
use crate::literal::Value;

/// More would only be data.
const MOST_IN_FILE: usize = 3000;

/// A file with its numbers.
#[derive(Clone, Debug)]
pub struct Source {
    pub path: PathBuf,
    pub text: String,
    /// Each with its place on the board.
    pub numbers: Vec<(usize, Number)>,
}

/// Everything about one build with live numbers.
#[derive(Clone, Debug)]
pub struct Build {
    pub sources: Vec<Source>,
    /// What the board has at first.
    pub values: Vec<Value>,
    folder: PathBuf,
}

impl Build {
    /// Reads the files. `folder` is for the copies and belongs to the app.
    pub fn new<'a>(files: impl IntoIterator<Item = &'a Path>, folder: &Path) -> Self {
        let mut build = Self {
            sources: Vec::new(),
            values: Vec::new(),
            folder: folder.to_owned(),
        };
        for path in files {
            let of_source = language::of_source(path);
            if of_source.is_none() && !language::is_header(path) {
                continue;
            }
            let Ok(text) = fs::read_to_string(path) else {
                continue;
            };
            // The parser for C++ also reads the headers of C.
            let found = find(&text, of_source != Some(Language::C));
            if found.is_empty() || found.len() > MOST_IN_FILE {
                continue;
            }
            let numbers = found.into_iter().map(|number| {
                build.values.push(number.literal.value);
                (build.values.len() - 1, number)
            });
            let numbers = numbers.collect();
            build.sources.push(Source {
                path: path.to_owned(),
                text,
                numbers,
            });
        }
        build
    }

    /// Writes the copies, and gives the options with which a compiler reads them.
    pub fn write(&self) -> io::Result<Vec<String>> {
        fs::create_dir_all(&self.folder)?;
        let header = self.folder.join("live.h");
        fs::write(&header, include_str!("live.h"))?;
        let mut hasher = DefaultHasher::new();
        let mut files = Vec::new();
        for (index, source) in self.sources.iter().enumerate() {
            let text = source.with_questions();
            (&source.path, &text).hash(&mut hasher);
            let ending = source.path.extension().unwrap_or_default();
            let copy = self.folder.join(index.to_string()).with_extension(ending);
            fs::write(&copy, text)?;
            files.push(json!({
                "type": "file",
                "name": source.path.to_string_lossy(),
                "external-contents": copy.to_string_lossy(),
            }));
        }
        // The name is another one for other copies, so that they are compiled again.
        let list = self.folder.join(format!("{:016x}.json", hasher.finish()));
        let content = json!({
            "version": 0,
            "case-sensitive": !cfg!(windows),
            "use-external-names": false,
            "roots": files,
        });
        fs::write(&list, content.to_string())?;
        Ok(vec![
            "-ivfsoverlay".to_owned(),
            list.to_string_lossy().into_owned(),
            "-include".to_owned(),
            header.to_string_lossy().into_owned(),
            // Of a number that can change, nobody knows that it fits.
            "-Wno-narrowing".to_owned(),
            // The copies are longer than the code, so the places in a line are wrong.
            "-w".to_owned(),
        ])
    }

    /// Takes the numbers back that these mistakes are about. Says whether another try makes
    /// sense.
    pub fn give_up(&mut self, problems: &[Diagnostic]) -> bool {
        let mut lines: HashMap<&Path, BTreeSet<u32>> = HashMap::new();
        for problem in problems {
            for place in std::iter::once(problem).chain(&problem.notes) {
                lines.entry(&place.file).or_default().insert(place.line);
            }
        }
        // A compiler doesn't always say where a name on such a line comes from.
        let mut words: HashSet<String> = HashSet::new();
        for source in &self.sources {
            let Some(named) = lines.get(source.path.as_path()) else {
                continue;
            };
            let text = source.text.lines().zip(1..);
            for (line, _) in text.filter(|(_, number)| named.contains(number)) {
                let is_part = |it: char| it.is_alphanumeric() || it == '_';
                words.extend(line.split(|it| !is_part(it)).map(str::to_owned));
            }
        }
        let is_named = |source: &Source, number: &Number| {
            let line = line_of(&source.text, number.range.start);
            let named = lines.get(source.path.as_path());
            named.is_some_and(|named| named.contains(&line))
                || number.name().is_some_and(|name| words.contains(name))
        };
        let is_in_file = |source: &Source, _: &Number| lines.contains_key(source.path.as_path());
        // The real mistake may be somewhere else, so everything goes before the last try.
        self.remove(is_named) || self.remove(is_in_file) || self.remove(|_, _| true)
    }

    fn remove(&mut self, is_bad: impl Fn(&Source, &Number) -> bool) -> bool {
        let count = |sources: &[Source]| sources.iter().map(|it| it.numbers.len()).sum::<usize>();
        let before = count(&self.sources);
        for source in &mut self.sources {
            let mut numbers = std::mem::take(&mut source.numbers);
            numbers.retain(|(_, number)| !is_bad(source, number));
            source.numbers = numbers;
        }
        count(&self.sources) < before
    }
}

fn line_of(text: &str, offset: usize) -> u32 {
    text[..offset].matches('\n').count() as u32 + 1
}

impl Source {
    /// The text with a question in the place of each number, on the same lines.
    fn with_questions(&self) -> String {
        let mut changes: Vec<(std::ops::Range<usize>, String)> = Vec::new();
        for (slot, number) in &self.numbers {
            let usual = &self.text[number.range.clone()];
            let question = format!("{}({slot}u, {usual})", number.literal.kind.reader());
            changes.push(match &number.role {
                Role::Used(_) | Role::Macro(_) => (number.range.clone(), question),
                Role::Constant { name, of_type, end } => {
                    // The line after a macro has the number after its own.
                    let line = line_of(&self.text, *end);
                    let ending = match self.text[*end..].starts_with('\n') {
                        true => "",
                        false => "\n",
                    };
                    let line =
                        format!("\n#line {line}\n#define {name} (({of_type}){question}){ending}");
                    (*end..*end, line)
                }
            });
        }
        changes.sort_by_key(|(range, _)| (range.start, range.end));
        let mut written = String::with_capacity(self.text.len() * 2);
        let mut last = 0;
        for (range, new) in changes {
            written.push_str(&self.text[last..range.start]);
            written.push_str(&new);
            last = range.end;
        }
        written.push_str(&self.text[last..]);
        written
    }
}
