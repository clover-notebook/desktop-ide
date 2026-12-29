//! What a macro or a constant expression becomes, one step after the other. The macros come
//! from the compiler, and so does the end of the last step.

mod expand;
mod tokens;

use clover_words::t;
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::compiler::Compiler;
use crate::language::Language;
use crate::process::{self, Finished};

pub use expand::{Macros, Step};
use tokens::{Kind, Token};

const BEGIN: &str = "#pragma clover_begin";
const END: &str = "#pragma clover_end";
/// Nobody's result, so that a comparison with it fails and the compiler says both.
const NEVER: &str = "735202611";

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
    /// What is selected, or only the cursor.
    pub selected: Range<usize>,
    /// An empty folder, or one that was used for this before.
    pub place: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    /// The code that it is about.
    pub code: String,
    pub range: Range<usize>,
    pub steps: Vec<Step>,
    /// How the compiler sees it in the end, if the steps don't lead there. This is so
    /// for names such as `__LINE__`, which only it knows.
    pub end: Option<String>,
    /// The number, if it is always the same.
    pub value: Option<String>,
}

pub fn explain(question: &Question) -> Result<Answer, String> {
    fs::create_dir_all(&question.place).map_err(|error| {
        let place = question.place.display();
        t!("{place} can't be used: {error}", place, error)
    })?;
    let all = tokens::read(&question.text);
    let start = match question.selected.is_empty() {
        true => {
            name_at(&all, question.selected.start).ok_or(t("Put the cursor on a name first."))?
        }
        false => question.selected.start,
    };
    let line = question.text[..start].rfind('\n').map_or(0, |at| at + 1);
    let before = &question.text[..first_of(&question.text, line)];
    let listed = question.preprocess(&(before.to_owned() + &closed(before)), "list", &["-dM"])?;
    let macros = expand::read_list(&listed.output);
    if macros.is_empty() {
        return Err(first_problem(&listed.errors));
    }
    let range = match question.selected.is_empty() {
        true => around(&all, start, &macros),
        false => question.selected.clone(),
    };
    let code = question.text[range.clone()].trim().to_owned();
    let (mut steps, is_all) = expand::steps(&code, &macros);
    let found = question.ends_as(before, line, &code)?;
    let reached = steps.last().map_or(code.as_str(), |step| &step.text);
    let is_right = expand::same_words(reached, &found);
    if !is_right && !is_all {
        steps.truncate(steps.len().min(20));
    }
    let answer = Answer {
        value: question.value(&all, &range, &code),
        end: (!is_right).then_some(found),
        code,
        range,
        steps,
    };
    if answer.steps.is_empty() && answer.end.is_none() && answer.value.is_none() {
        return Err(t!(
            "{code} has no macros, and its value is only known when the program runs.",
            code = short(&answer.code)
        ));
    }
    Ok(answer)
}

fn short(code: &str) -> String {
    let line = code.lines().next().unwrap_or_default();
    let mut words: String = line.chars().take(40).collect();
    if words.len() < code.len() {
        words.push('…');
    }
    words
}

/// Right after a name counts as on it.
fn name_at(all: &[Token], cursor: usize) -> Option<usize> {
    let mut near = all
        .iter()
        .filter(|it| it.kind == Kind::Name && it.range.start <= cursor && cursor <= it.range.end);
    Some(near.next()?.range.start)
}

/// The name at this place with the brackets that belong to it.
fn around(all: &[Token], start: usize, macros: &Macros) -> Range<usize> {
    let at = all.partition_point(|it| it.range.start < start);
    let name = &all[at];
    let takes_brackets = macros.get(&name.text).is_none_or(|known| known.is_call());
    let has_brackets = all.get(at + 1).is_some_and(|it| it.text == "(");
    if takes_brackets
        && has_brackets
        && let Some(end) = tokens::closing(all, at + 1)
    {
        return start..all[end].range.end;
    }
    name.range.clone()
}

/// The start of a line, and of those before it that go on in it.
fn first_of(text: &str, mut line: usize) -> usize {
    while let Some(before) = text[..line].strip_suffix('\n') {
        if !before.trim_end_matches('\r').ends_with('\\') {
            break;
        }
        line = before.rfind('\n').map_or(0, |at| at + 1);
    }
    line
}

/// One `#endif` for each condition that is still open. A header has at least one.
fn closed(text: &str) -> String {
    let mut depth = 0usize;
    for line in text.lines() {
        let Some(word) = line.trim_start().strip_prefix('#').map(str::trim_start) else {
            continue;
        };
        if word.starts_with("if") {
            depth += 1;
        } else if word.starts_with("endif") {
            depth = depth.saturating_sub(1);
        }
    }
    "\n#endif".repeat(depth) + "\n"
}

impl Question {
    fn run(&self, text: &str, name: &str, flags: &[&str]) -> Result<Finished, String> {
        let ending = match self.language {
            Language::C => "c",
            Language::Cpp => "cpp",
        };
        let file = self.place.join(format!("{name}.{ending}"));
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
        // Mistakes elsewhere in the file don't matter here.
        command.arg("-w").args(flags).arg(&file);
        let finished = process::run(command, &AtomicBool::new(false));
        let finished = finished.map_err(|error| {
            t!(
                "{compiler} can't be started: {error}",
                compiler = self.compiler.name(),
                error
            )
        })?;
        Ok(finished.expect("nothing stops it"))
    }

    fn preprocess(&self, text: &str, name: &str, flags: &[&str]) -> Result<Finished, String> {
        self.run(text, name, &[&["-E", "-P"], flags].concat())
    }

    /// What the compiler makes of the code at this line.
    fn ends_as(&self, before: &str, line: usize, code: &str) -> Result<String, String> {
        let number = self.text[..line].matches('\n').count() + 1;
        let path = self.path.display().to_string();
        let path = path.replace('\\', "\\\\").replace('"', "\\\"");
        let text = format!(
            "{before}\n{BEGIN}\n#line {number} \"{path}\"\n{code}\n{END}{}",
            closed(before)
        );
        let finished = self.preprocess(&text, "end", &[])?;
        let inside = finished.output.split_once(BEGIN);
        let inside = inside.and_then(|(_, rest)| rest.split_once(END));
        let (inside, _) = inside.ok_or_else(|| first_problem(&finished.errors))?;
        let lines = inside.lines().filter(|line| !line.starts_with('#'));
        let words: Vec<&str> = lines.map(str::trim).filter(|it| !it.is_empty()).collect();
        Ok(words.join(" "))
    }

    /// Has the compiler compare it with a number, because its complaint names both.
    fn value(&self, all: &[Token], range: &Range<usize>, code: &str) -> Option<String> {
        // The statement before it ends here, so that all variables are known.
        let mut depth = 0i32;
        let mut end = 0;
        for token in all.iter().take_while(|it| it.range.end <= range.start) {
            match token.text.as_str() {
                "(" | "[" => depth += 1,
                ")" | "]" => depth -= 1,
                ";" | "{" | "}" if depth <= 0 => end = token.range.end,
                _ => {}
            }
        }
        let word = match self.language {
            Language::C => "_Static_assert",
            Language::Cpp => "static_assert",
        };
        let before = &self.text[..end];
        let open = closed(before);
        let text = format!("{before}\n{word}(({code}\n) == {NEVER}, \"clover\");{open}");
        let finished = self.run(
            &text,
            "value",
            &["-fsyntax-only", "-fdiagnostics-color=never"],
        );
        read_value(&finished.ok()?.errors)
    }
}

fn read_value(errors: &str) -> Option<String> {
    let end = format!(" == {NEVER}");
    errors.lines().find_map(|line| {
        // Clang and GCC. The quotes of GCC depend on the letters of the system.
        let (_, rest) = ["evaluates to ", "comparison reduces to "]
            .iter()
            .find_map(|words| line.split_once(words))?;
        let value = rest.split_once(&end)?.0;
        Some(value.trim_start_matches(['\'', '‘', '(']).to_owned())
    })
}

fn first_problem(errors: &str) -> String {
    let problem = errors.lines().find_map(|line| line.split_once("error: "));
    match problem {
        Some((_, words)) => t!("The compiler can't read the code before it: {words}", words),
        None => t("The code here is left out by a condition such as #if.").into(),
    }
}

/// The options in an entry of `compile_commands.json`, without the compiler and the files.
pub fn flags_of(command: &[String], file: &Path) -> Vec<String> {
    let mut flags = Vec::new();
    let mut all = command.iter().skip(1);
    while let Some(flag) = all.next() {
        match flag.as_str() {
            "-c" | "-MD" | "-MMD" | "-MP" | "--" => {}
            "-o" | "-MF" | "-MT" | "-MQ" => drop(all.next()),
            name if Path::new(name).file_name() == file.file_name() => {}
            _ => flags.push(flag.clone()),
        }
    }
    flags
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closes_what_is_open() {
        assert_eq!(
            closed("#ifndef A\n#if B\n#else\n# endif\n #ifdef C\n"),
            "\n#endif\n#endif\n"
        );
    }

    #[test]
    fn reads_the_options_of_a_command() {
        let words = |text: &str| -> Vec<String> { text.split(' ').map(Into::into).collect() };
        let command = words("cc -DA=1 -Iinclude -o x.o -MF x.d -c /p/x.c -O2");
        assert_eq!(
            flags_of(&command, Path::new("/p/x.c")),
            words("-DA=1 -Iinclude -O2")
        );
    }
}
