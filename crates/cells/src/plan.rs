//! Makes one C or C++ program of the cells that ran and the one to run.
//!
//! Each code cell opens a block inside the block of the one before. So it sees the
//! variables of the earlier cells and can declare the same name again.

use clover_words::t;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::path::{Path, PathBuf};

use crate::file::{Kind, Mode};

/// The file of the lines around the cells, for the compiler and the debugger.
pub const OUTSIDE_OF_CELLS: &str = "clover-notebook";

/// Executions that a session can remember, and the bytes of all their code.
const MOST_STEPS: usize = 512;
const MOST_SOURCE: usize = 8 * 1024 * 1024;

/// A cell as it was when it ran. Its text can be another now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// The number of the cell, which stays when cells move.
    pub cell: u64,
    pub kind: Kind,
    pub source: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    All,
    /// By its place in the notebook. How much runs before depends on the mode.
    One(usize),
    /// Everything from the first cell to this one.
    Through(usize),
}

#[derive(Clone, Debug)]
pub struct Plan {
    /// What the session is made of once the program came to its end.
    pub steps: Vec<Step>,
    /// So many of them ran before and are silent now.
    pub replayed: usize,
    /// What the program writes after its last cell isn't shown.
    pub quiet_end: bool,
    /// The names in the messages of the compiler, one for each step.
    names: Vec<String>,
    is_cpp: bool,
    pub source: String,
}

impl Plan {
    /// `cells` are the cells now, and `past` is what the session consists of.
    pub fn new(
        cells: &[Step],
        which: Which,
        mode: Mode,
        past: &[Step],
        is_cpp: bool,
    ) -> Result<Self, String> {
        let nothing = || t("Choose a cell with code to run.").to_owned();
        let wanted = |index: usize| match which {
            Which::All => true,
            Which::One(one) if mode == Mode::Free => index == one,
            Which::One(last) | Which::Through(last) => index <= last,
        };
        if let Which::One(index) | Which::Through(index) = which
            && !cells.get(index).is_some_and(|cell| cell.kind.runs())
        {
            return Err(nothing());
        }
        let fresh = cells
            .iter()
            .enumerate()
            .filter(|(index, cell)| cell.kind.runs() && wanted(*index))
            .map(|(_, cell)| cell.clone());
        let goes_on = matches!(which, Which::One(_)) && mode == Mode::Free;
        let mut steps = if goes_on { past.to_vec() } else { Vec::new() };
        let replayed = steps.len();
        steps.extend(fresh);
        if steps.len() == replayed {
            return Err(nothing());
        }
        let length: usize = steps.iter().map(|step| step.source.len()).sum();
        if steps.len() > MOST_STEPS || length > MOST_SOURCE {
            return Err(
                t("This session has become too long. Restart it, or run all cells.").into(),
            );
        }
        let extension = if is_cpp { "cpp" } else { "c" };
        let names: Vec<_> = steps
            .iter()
            .enumerate()
            .map(
                |(index, step)| match cells.iter().position(|cell| cell == step) {
                    Some(place) => format!("cell-{}.{extension}", place + 1),
                    None => format!("execution-{}.{extension}", index + 1),
                },
            )
            .collect();
        let quiet_end = mode == Mode::Free;
        let source = write(&steps, &names, is_cpp, quiet_end, "#line 1");
        Ok(Self {
            steps,
            replayed,
            quiet_end,
            names,
            is_cpp,
            source,
        })
    }

    /// Gives the cells their whole paths, such as `/project/notes.ccnb/cell-3.c`, so
    /// that a debugger finds them. `named` has the name that it knows for a
    /// path, because one in WSL has others.
    pub fn for_debugger(&mut self, notebook: &Path, named: impl Fn(&str) -> String) {
        let names = self.names.iter();
        let names: Vec<_> = names
            .map(|name| {
                let path = named(&notebook.join(name).to_string_lossy());
                path.replace('\\', "\\\\").replace('"', "\\\"")
            })
            .collect();
        // Line 0 is what the compiler made up, and debuggers step over it.
        self.source = write(&self.steps, &names, self.is_cpp, self.quiet_end, "#line 0");
    }

    /// What must be true for a breakpoint to count: nobody wants to stop in cells
    /// that only run again for this one.
    pub fn gate(&self) -> Option<String> {
        (self.replayed > 0).then(|| format!("clover_step >= {}", self.replayed))
    }

    /// The first line that does something, in the first cell with code or in the last
    /// one: its step, and the line counted from 1.
    pub fn first_line(&self, of_first: bool) -> Option<(usize, u32)> {
        let is_code = |index: &usize| self.steps[*index].kind == Kind::Code;
        let mut codes = (self.replayed..self.steps.len()).filter(is_code);
        let index = if of_first {
            codes.next()
        } else {
            codes.next_back()
        }?;
        let mut in_comment = false;
        for (text, line) in self.steps[index].source.lines().zip(1..) {
            let mut text = text.trim();
            loop {
                if in_comment {
                    let Some((_, rest)) = text.split_once("*/") else {
                        text = "";
                        break;
                    };
                    in_comment = false;
                    text = rest.trim_start();
                }
                let Some(rest) = text.strip_prefix("/*") else {
                    break;
                };
                in_comment = true;
                text = rest;
            }
            if !text.is_empty() && !text.starts_with("//") && !text.starts_with('#') {
                return Some((index, line));
            }
        }
        None
    }

    /// The paths of the steps, in the order in which they run.
    pub fn paths(&self, notebook: &Path) -> Vec<PathBuf> {
        let names = self.names.iter();
        names.map(|name| notebook.join(name)).collect()
    }

    /// Where each line of the program comes from, for tools that don't care for
    /// `#line`: the step, and the line counted from 1.
    pub fn origins(&self) -> Vec<Option<(usize, u32)>> {
        let steps = self.steps.iter();
        let counts: Vec<_> = steps.map(|step| step.source.lines().count()).collect();
        let mut here: Option<(usize, u32)> = None;
        let lines = self.source.lines().map(|line| {
            if let Some(place) = line.strip_prefix("#line ") {
                let (number, name) = place.split_once(' ')?;
                let step = self.step_of(name.trim_matches('"'));
                here = step.zip(number.parse().ok());
                return None;
            }
            let (step, number) = here.as_mut()?;
            let origin = (*step, *number);
            *number += 1;
            // The program goes on after a cell, as if the cell had more lines.
            (origin.1 as usize <= counts[origin.0]).then_some(origin)
        });
        lines.collect()
    }

    /// Finds the step that a message of the compiler is about. A cell can have run
    /// twice with the same text, and then the last one counts.
    pub fn step_of(&self, file: &str) -> Option<usize> {
        self.names.iter().rposition(|name| name == file)
    }
}

/// Whether a line is an `#include` that works at any place of the file.
pub(crate) fn is_include(line: &str) -> bool {
    let rest = line.trim_start().strip_prefix('#');
    let rest = rest.and_then(|rest| rest.trim_start().strip_prefix("include"));
    rest.is_some_and(|rest| rest.trim_start().starts_with(['<', '"']))
}

/// What every program starts with.
pub(crate) fn opening(is_cpp: bool) -> &'static str {
    if is_cpp {
        "#include <cstdio>\n#include <iostream>\n"
    } else {
        "#include <stdio.h>\n"
    }
}

/// In Free mode, objects of C++ live on for the next cell (`lives_on`). So the last
/// step ends before they are destroyed, and nothing of that is shown. `ours` stands
/// before each line that isn't from a cell.
fn write(steps: &[Step], names: &[String], is_cpp: bool, lives_on: bool, ours: &str) -> String {
    let mut before = String::new();
    let mut inside = String::new();
    before.push_str(opening(is_cpp));
    before.push_str(if is_cpp {
        "extern \"C\" void clover_cell(int);\n"
    } else {
        "void clover_cell(int);\n"
    });
    // Streams have a place of their own for text once a program separates them
    // from those of C.
    let flush = if is_cpp { "std::cout.flush(); " } else { "" };
    let mark = |index: usize| format!("{flush}fflush(NULL); clover_cell({index});\n");
    // A cell with declarations counts once, as it was when it ran last, at the
    // place where it ran first.
    let mut latest = HashMap::new();
    for (index, step) in steps.iter().enumerate() {
        if step.kind == Kind::Declarations {
            latest.insert(step.cell, index);
        }
    }
    let mut written = HashSet::new();
    let mut open = 0;
    for (index, step) in steps.iter().enumerate() {
        if index > 0 && ours != "#line 1" {
            // The line after a cell would look like one of its own.
            let _ = writeln!(inside, "{ours} \"{OUTSIDE_OF_CELLS}\"");
        }
        inside.push_str(&mark(index));
        if step.kind == Kind::Declarations {
            if written.insert(step.cell) {
                let latest = latest[&step.cell];
                let (name, source) = (&names[latest], &steps[latest].source);
                let _ = write!(before, "#line 1 \"{name}\"\n{source}\n");
            }
            continue;
        }
        let name = &names[index];
        let _ = write!(inside, "{{\n#line 1 \"{name}\"\n");
        for (number, line) in step.source.lines().enumerate() {
            if is_include(line) {
                let _ = write!(before, "#line {} \"{name}\"\n{line}\n", number + 1);
            } else {
                inside.push_str(line);
            }
            inside.push('\n');
        }
        open += 1;
    }
    // A return or exit inside of a cell never comes here. Such a program can't be
    // continued with another cell.
    let (end, close) = (mark(steps.len()), format!("{}\n", "}".repeat(open)));
    let end = if is_cpp && lives_on {
        end + &close
    } else {
        close + &end
    };
    // Without a line of its own, `main` would have none at all.
    format!(
        "{before}#line 1 \"{OUTSIDE_OF_CELLS}\"\nint main(int argc, char **argv) {{\n(void)argc; (void)argv;\n{inside}{ours} \"{OUTSIDE_OF_CELLS}\"\n{end}return 0;\n}}\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(cell: u64, kind: Kind, source: &str) -> Step {
        Step {
            cell,
            kind,
            source: source.into(),
        }
    }

    fn cells() -> Vec<Step> {
        vec![
            step(1, Kind::Markdown, "# Title"),
            step(2, Kind::Declarations, "int twice(int x) { return 2 * x; }"),
            step(3, Kind::Code, "#include <math.h>\nint x = 3;"),
            step(4, Kind::Code, "printf(\"%d\", x);"),
        ]
    }

    #[test]
    fn knows_where_each_line_comes_from() {
        let cell = |cell, source: &str| Step {
            cell,
            source: source.into(),
            kind: Kind::Code,
        };
        let cells = [cell(1, "#include <math.h>\nint a = 1;"), cell(2, "a++;")];
        let plan = Plan::new(&cells, Which::All, Mode::TopToBottom, &[], false).unwrap();
        let lines: Vec<_> = plan.source.lines().zip(plan.origins()).collect();
        let known: Vec<_> = lines
            .into_iter()
            .filter(|(_, from)| from.is_some())
            .collect();
        let expected = [
            ("#include <math.h>", Some((0, 1))),
            ("", Some((0, 1))),
            ("int a = 1;", Some((0, 2))),
            ("a++;", Some((1, 1))),
        ];
        assert_eq!(known, expected);
    }

    #[test]
    fn free_mode_adds_one_cell_to_the_past() {
        let cells = cells();
        let past = [cells[1].clone(), cells[2].clone()];
        let plan = Plan::new(&cells, Which::One(3), Mode::Free, &past, false).unwrap();
        assert_eq!((plan.steps.len(), plan.replayed), (3, 2));
        assert_eq!(plan.step_of("cell-4.c"), Some(2));
        assert_eq!(plan.step_of("cell-1.c"), None);
        let include = plan.source.find("#include <math.h>").unwrap();
        assert!(include < plan.source.find("int main").unwrap());
        // It keeps its line, so that messages name the right one.
        assert!(plan.source.contains("#line 1 \"cell-3.c\"\n\nint x = 3;"));
    }

    #[test]
    fn a_debugger_finds_the_cells() {
        let mut cells = cells();
        cells[3].source = "/* Shows\n it */ // now\n\n  puts(\"a\");".into();
        let past = [cells[1].clone(), cells[2].clone()];
        let mut plan = Plan::new(&cells, Which::One(3), Mode::Free, &past, false).unwrap();
        let notebook = Path::new("/my \"notes\"/a.ccnb");
        plan.for_debugger(notebook, str::to_owned);
        // In a text of C, a backslash is written twice.
        let between = if cfg!(windows) { r"\\" } else { "/" };
        let line = format!(r#"#line 1 "/my \"notes\"/a.ccnb{between}cell-4.c""#);
        assert!(plan.source.contains(&line), "{}", plan.source);
        assert_eq!(plan.gate().unwrap(), "clover_step >= 2");
        assert_eq!(plan.paths(notebook)[2], notebook.join("cell-4.c"));
        assert_eq!(plan.first_line(true), Some((2, 4)));
        let whole = Plan::new(&cells, Which::All, Mode::Free, &past, false).unwrap();
        assert_eq!(whole.gate(), None);
        assert_eq!(whole.first_line(true), Some((1, 2)));
        assert_eq!(whole.first_line(false), Some((2, 4)));
    }

    #[test]
    fn top_to_bottom_starts_again() {
        let cells = cells();
        let past = [cells[2].clone()];
        let run = |which, mode| Plan::new(&cells, which, mode, &past, false).unwrap();
        let plan = run(Which::One(2), Mode::TopToBottom);
        assert_eq!((plan.steps.len(), plan.replayed), (2, 0));
        assert_eq!(run(Which::Through(2), Mode::Free).steps.len(), 2);
        assert_eq!(run(Which::All, Mode::Free).steps.len(), 3);
    }

    #[test]
    fn a_changed_cell_keeps_its_past_text() {
        let mut cells = cells();
        let past = [cells[1].clone(), cells[2].clone()];
        cells[2].source = "int x = 4;".into();
        let plan = Plan::new(&cells, Which::One(3), Mode::Free, &past, true).unwrap();
        assert!(plan.source.contains("#line 1 \"execution-2.cpp\""));
        assert!(plan.source.contains("int x = 3;") && !plan.source.contains("int x = 4;"));
    }

    #[test]
    fn uses_the_last_declarations_at_their_first_place() {
        let mut cells = cells();
        let past = [cells[1].clone(), cells[2].clone()];
        cells[1].source = "int twice(int x) { return x + x; }".into();
        let plan = Plan::new(&cells, Which::One(1), Mode::Free, &past, false).unwrap();
        assert_eq!(plan.source.matches("int twice").count(), 1);
        assert!(plan.source.contains("x + x"));
    }

    #[test]
    fn needs_a_cell_with_code() {
        let cells = cells();
        let wrong = |which| Plan::new(&cells, which, Mode::Free, &[], false).is_err();
        assert!(wrong(Which::One(0)) && wrong(Which::One(9)) && wrong(Which::Through(0)));
        assert!(Plan::new(&cells[..1], Which::All, Mode::Free, &[], false).is_err());
        let past = vec![cells[2].clone(); MOST_STEPS];
        assert!(Plan::new(&cells, Which::One(2), Mode::Free, &past, false).is_err());
    }
}
