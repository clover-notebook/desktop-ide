//! What the compiler made of a function, as LLDB prints it.

use crate::memory::address_of;
use clover_words::t;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    /// A line of the code, before the instructions that do it.
    Code {
        number: u32,
        words: String,
    },
    Instruction(Instruction),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instruction {
    pub address: u64,
    /// How far it is from the start of the function.
    pub offset: Option<u64>,
    /// What it does, such as `mov`.
    pub name: String,
    /// With what, such as `eax, dword ptr [rbp - 0x14]`.
    pub parts: String,
    /// What LLDB knows about it, such as the variable or function that it uses.
    pub note: String,
    /// It comes next.
    pub is_next: bool,
}

/// Reads what `disassemble` printed, or says why it couldn't.
pub fn read(answer: &str) -> Result<Vec<Line>, String> {
    let lines: Vec<_> = answer.lines().filter_map(read_line).collect();
    if lines
        .iter()
        .any(|line| matches!(line, Line::Instruction(_)))
    {
        return Ok(lines);
    }
    let problem = answer.lines().find_map(|line| line.strip_prefix("error: "));
    Err(problem
        .unwrap_or(t("The debugger gave no answer."))
        .to_owned())
}

fn read_line(line: &str) -> Option<Line> {
    let trimmed = line.trim_start();
    let (is_marked, rest) = match trimmed.strip_prefix("->") {
        Some(rest) => (true, rest.trim_start()),
        None => (false, trimmed),
    };
    if !rest.starts_with("0x") {
        // `** 14  	    for (…) {`, or with an arrow if it comes next.
        let rest = match is_marked {
            true => rest,
            false => rest.strip_prefix("**")?.trim_start(),
        };
        let digits = rest.find(|letter: char| !letter.is_ascii_digit());
        let (number, words) = rest.split_at(digits.unwrap_or(rest.len()));
        let words = words.trim_start_matches(' ');
        return Some(Line::Code {
            number: number.parse().ok()?,
            words: words.strip_prefix('\t').unwrap_or(words).to_owned(),
        });
    }
    let (place, words) = rest.split_once(':')?;
    let (address, offset) = match place.split_once(" <+") {
        Some((address, offset)) => (address, offset.strip_suffix('>')?.parse().ok()),
        None => (place, None),
    };
    let (words, note) = words.split_once(';').unwrap_or((words, ""));
    let words = words.trim();
    let (name, parts) = words.split_once(char::is_whitespace).unwrap_or((words, ""));
    Some(Line::Instruction(Instruction {
        address: address_of(address)?,
        offset,
        name: name.to_owned(),
        parts: parts.trim_start().to_owned(),
        note: note.trim().to_owned(),
        is_next: is_marked,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_code_and_instructions() {
        let answer = "(lldb) disassemble --frame --mixed\n\n\
** 12  \tstatic int count(const struct Boat *boats, int size) {\n\n\
tide`count:\n    0x555555555270 <+0>:   push   rbp\n\n\
-> 14  \t    for (int i = 0; i < size; i++) {\n\n\
->  0x555555555282 <+18>:  mov    dword ptr [rbp - 0x14], 0x0\n\
    0x55555555528f <+31>:  jge    0x5555555552f6            ; <+134> at tide.c:19:12\n\
    0x555555555290:  ret\n";
        let instruction = |address, offset, name: &str, parts: &str, note: &str, is_next| {
            Line::Instruction(Instruction {
                address,
                offset,
                name: name.into(),
                parts: parts.into(),
                note: note.into(),
                is_next,
            })
        };
        let code = |number, words: &str| Line::Code {
            number,
            words: words.into(),
        };
        let expected = [
            code(12, "static int count(const struct Boat *boats, int size) {"),
            instruction(0x5555_5555_5270, Some(0), "push", "rbp", "", false),
            code(14, "    for (int i = 0; i < size; i++) {"),
            instruction(
                0x5555_5555_5282,
                Some(18),
                "mov",
                "dword ptr [rbp - 0x14], 0x0",
                "",
                true,
            ),
            instruction(
                0x5555_5555_528f,
                Some(31),
                "jge",
                "0x5555555552f6",
                "<+134> at tide.c:19:12",
                false,
            ),
            instruction(0x5555_5555_5290, None, "ret", "", "", false),
        ];
        assert_eq!(read(answer).unwrap(), expected);
    }

    #[test]
    fn says_why_there_are_none() {
        let refused = read("(lldb) disassemble\nerror: no frame\n");
        assert_eq!(refused, Err("no frame".into()));
    }
}
