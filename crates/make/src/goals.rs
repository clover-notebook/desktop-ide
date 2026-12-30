//! What someone can ask Make for, from the list that `make -p` prints.

/// Files that Make knows how to make, and the goal it has by itself.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Goals {
    pub usual: Option<String>,
    pub files: Vec<String>,
    /// Make and the compiler are in WSL, whose programs have no ending.
    pub for_linux: bool,
}

/// Endings of files that are only steps on the way to a program.
const STEPS: [&str; 6] = [".o", ".obj", ".d", ".s", ".i", ".lo"];

pub fn read(text: &str) -> Goals {
    let mut goals = Goals::default();
    let mut names_of_acts = Vec::new();
    let mut before = "";
    let mut current: Option<&str> = None;
    for line in text.lines() {
        if let Some(name) = line.strip_prefix(".DEFAULT_GOAL :=") {
            goals.usual = Some(name.trim().to_owned()).filter(|name| !name.is_empty());
        } else if let Some(names) = line.strip_prefix(".PHONY:") {
            names_of_acts.extend(names.split_whitespace().map(str::to_owned));
        } else if line.starts_with('#') {
            // "recipe to execute" in new versions, "commands to execute" in old ones.
            if line.contains(" to execute")
                && let Some(name) = current.take()
            {
                goals.files.push(name.to_owned());
            }
        } else if line.is_empty() {
            current = None;
        } else if !line.starts_with(['\t', ' ', '.'])
            && before != "# Not a target:"
            && let Some((name, _)) = line.split_once(':')
        {
            let is_step = STEPS.iter().any(|ending| name.ends_with(ending));
            let is_plain = !name.contains(['%', '=', ' ', '$', '(']);
            current = (is_plain && !is_step).then_some(name);
        }
        before = line;
    }
    goals.files.retain(|name| !names_of_acts.contains(name));
    goals
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_list_of_make() {
        let text = "\
# GNU Make 4.3
# Variables
.DEFAULT_GOAL := all
CC := clang

# Implicit Rules

%.o: %.c
#  recipe to execute (from 'Makefile', line 9):
\t$(CC) -c $<

# Files

# Not a target:
util.c:
#  Implicit rule search has been done.

all: game
#  Phony target (prerequisite of .PHONY).

game: main.o
#  Implicit rule search has not been done.
#  recipe to execute (from 'Makefile', line 4):
\t$(CC) $^ -o $@

main.o: main.c
#  recipe to execute (from 'Makefile', line 7):
\tcc -c main.c

clean:
#  Phony target (prerequisite of .PHONY).
#  recipe to execute (from 'Makefile', line 12):
\trm -f game

Makefile:
#  Last modified 2026-12-28

.PHONY: all clean
";
        let goals = read(text);
        assert_eq!(goals.usual.as_deref(), Some("all"));
        assert_eq!(goals.files, ["game"]);
    }
}
