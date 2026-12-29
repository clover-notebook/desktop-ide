//! The bytes of a stopped program, as LLDB prints them.

/// Bytes that follow each other.
use clover_words::t;
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    pub start: u64,
    pub bytes: Vec<u8>,
}

impl Memory {
    /// The byte at this place, if it was read.
    pub fn at(&self, address: u64) -> Option<u8> {
        let index = usize::try_from(address.checked_sub(self.start)?).ok()?;
        self.bytes.get(index).copied()
    }
}

/// Reads what `memory read` printed, or says why it couldn't.
pub fn read(answer: &str) -> Result<Memory, String> {
    let mut memory: Option<Memory> = None;
    let mut readable = usize::MAX;
    for line in answer.lines() {
        // The program has less there. LLDB fills the rest with zeros.
        if let Some((_, rest)) = line.split_once("Not all bytes (") {
            let count = rest.split('/').next().and_then(|count| count.parse().ok());
            readable = count.unwrap_or(readable);
            continue;
        }
        let Some((address, bytes)) = line.split_once(": ") else {
            continue;
        };
        let Some(address) = address_of(address) else {
            continue;
        };
        let bytes = bytes.split_whitespace().map_while(|byte| {
            let digits = byte.strip_prefix("0x")?;
            u8::from_str_radix(digits, 16).ok()
        });
        let memory = memory.get_or_insert(Memory {
            start: address,
            bytes: Vec::new(),
        });
        memory.bytes.extend(bytes);
    }
    let mut memory = memory.ok_or_else(|| problem_of(answer))?;
    memory.bytes.truncate(readable);
    match memory.bytes.is_empty() {
        true => Err(t("The program has no memory there.").to_owned()),
        false => Ok(memory),
    }
}

fn problem_of(answer: &str) -> String {
    let problem = answer.lines().find_map(|line| line.strip_prefix("error: "));
    match problem {
        Some(problem) if problem.starts_with("memory read failed") => {
            t("The program has no memory there.").to_owned()
        }
        Some(problem) if problem.starts_with("invalid start address") => {
            t("The debugger finds nothing with this name here.").to_owned()
        }
        Some(problem) => problem.to_owned(),
        None => t("The debugger gave no answer.").to_owned(),
    }
}

/// An address such as `0x5555555592a0`.
pub fn address_of(words: &str) -> Option<u64> {
    u64::from_str_radix(words.trim().strip_prefix("0x")?, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_bytes() {
        let answer = "(lldb) memory read --format x\n\
            0x5555555592a0: 0x20 0x60 0x55\n\
            0x5555555592a3: 0x66 0xff\n";
        let memory = read(answer).unwrap();
        assert_eq!(memory.start, 0x5555_5555_92a0);
        assert_eq!(memory.bytes, [0x20, 0x60, 0x55, 0x66, 0xff]);
        assert_eq!(memory.at(0x5555_5555_92a4), Some(0xff));
        assert_eq!(memory.at(0x5555_5555_92a5), None);
        assert_eq!(memory.at(0), None);
    }

    #[test]
    fn leaves_out_what_is_not_there() {
        let answer = "0xff0: 0x01 0x02 0x00 0x00\n\
            warning: Not all bytes (2/4) were able to be read from 0xff0.\n";
        assert_eq!(read(answer).unwrap().bytes, [1, 2]);
        let refused = read("error: memory read failed for 0x0\n").unwrap_err();
        assert_eq!(refused, "The program has no memory there.");
        let refused = read("error: invalid start address expression.\n").unwrap_err();
        assert_eq!(refused, "The debugger finds nothing with this name here.");
    }
}
