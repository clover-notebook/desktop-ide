//! Reads what LLDB's `frame variable` prints with addresses and types.

/// A variable, or a part of one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Thing {
    /// `list`, `next` or `[2]`. Nothing for a part without a name.
    pub name: String,
    pub kind: String,
    pub address: Option<u64>,
    /// Nothing for what only has parts.
    pub value: String,
    pub parts: Vec<Thing>,
    /// It has more parts than these.
    pub more: bool,
    /// The name of the file and the line that declare it.
    pub declared: Option<(String, u32)>,
    /// A smart pointer of C++, which LLDB shows with the plain one inside.
    pub is_smart: bool,
    pub leads: Option<Leads>,
}

/// Where a pointer leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leads {
    Nowhere,
    /// To something that is shown.
    To(u64),
    /// To memory that the program gave back.
    Freed(u64),
    /// To something that nobody can say more about.
    Unknown(u64),
}

impl Thing {
    pub fn is_array(&self) -> bool {
        let mut parts = self.parts.iter();
        !self.parts.is_empty() && parts.all(|part| part.name.starts_with('['))
    }

    /// The address in a pointer, and nothing for anything else.
    pub fn pointer(&self) -> Option<u64> {
        let kind = self.kind.trim_end_matches("const").trim_end();
        if !kind.ends_with('*') || !self.parts.is_empty() {
            return None;
        }
        // LLDB writes NULL in C and nullptr in C++.
        let word = self.value.split_whitespace().next()?;
        match word {
            "NULL" | "nullptr" => Some(0),
            _ => u64::from_str_radix(word.strip_prefix("0x")?, 16).ok(),
        }
    }

    /// The text that a pointer to letters leads to.
    pub fn text(&self) -> Option<&str> {
        let start = self.value.find('"')?;
        self.kind.contains("char").then(|| &self.value[start..])
    }
}

/// All variables of an answer. What can't be read is left out.
pub fn read(answer: &str) -> Vec<Thing> {
    let mut open: Vec<Thing> = Vec::new();
    let mut all = Vec::new();
    for line in answer.lines() {
        let words = line.trim();
        match words {
            "}" => {
                if let Some(done) = open.pop() {
                    put(done, &mut open, &mut all);
                }
                continue;
            }
            "..." => {
                if let Some(around) = open.last_mut() {
                    around.more = true;
                }
                continue;
            }
            _ => {}
        }
        let Some((mut thing, is_open)) = one(line) else {
            continue;
        };
        if is_open {
            open.push(thing);
        } else {
            if thing.value == "{}" {
                thing.value.clear();
            }
            put(thing, &mut open, &mut all);
        }
    }
    all
}

fn put(mut thing: Thing, open: &mut [Thing], all: &mut Vec<Thing>) {
    // A smart pointer is a pointer.
    if let [part] = &mut thing.parts[..]
        && part.name == "pointer"
        && part.pointer().is_some()
    {
        thing.value = std::mem::take(&mut part.value);
        thing.kind = std::mem::take(&mut part.kind);
        thing.is_smart = true;
        thing.parts.clear();
    }
    match open.last_mut() {
        Some(around) => around.parts.push(thing),
        None => all.push(thing),
    }
}

/// `main.c:19: 0x00007fff:   (int [2]) [0] = {`, and whether parts follow.
fn one(line: &str) -> Option<(Thing, bool)> {
    let start = line.find('(')?;
    let mut thing = Thing::default();
    // The type has no such place in front of it when the value is in a register.
    for word in line[..start].trim().split(": ") {
        let word = word.trim_end_matches(':');
        if let Some(digits) = word.strip_prefix("0x") {
            thing.address = u64::from_str_radix(digits, 16).ok();
        } else if let Some((file, number)) = word.rsplit_once(':') {
            let line = number.parse().ok();
            thing.declared = line.map(|line| (file.to_owned(), line));
        }
    }
    let rest = &line[start..];
    let mut depth = 0;
    let end = rest.char_indices().find_map(|(at, letter)| {
        depth += match letter {
            '(' => 1,
            ')' => -1,
            _ => 0,
        };
        (depth == 0).then_some(at)
    })?;
    rest[1..end].clone_into(&mut thing.kind);
    let (name, value) = rest[end + 1..].split_once(" =")?;
    name.trim().clone_into(&mut thing.name);
    let value = value.trim();
    if value.starts_with('<') && value.ends_with('>') && value.contains("failed") {
        return None;
    }
    let is_open = value.ends_with('{');
    let value = value.strip_suffix('{').unwrap_or(value).trim_end();
    // `size=3 {` says how long something is, and the parts say the rest.
    value.clone_into(&mut thing.value);
    Some((thing, is_open))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_nested_values() {
        let answer = r#"a.c:18: 0x00007fffffff9a90: (Node *) list = 0x0000555555559330
a.c:19: 0x00007fffffff9a70: (int[2][2]) numbers = {
0x00007fffffff9a70:   (int[2]) [0] = {
0x00007fffffff9a70:     (int) [0] = 1
0x00007fffffff9a74:     (int) [1] = 2
  }
  ...
}
a.c:24: 0x00007fffffff9a18: (int (*)(const char *, const char *)) compare = 0x00007ffff7d9b0e0 (libc.so.6`strcmp)
0x00007fffffff9a20: (const char *) name = 0x0000555555556058 "a (b) = {"
0x00007fffffff9a30: (Box) empty = {}
: (Node) *box.first->next = <parent failed to evaluate: parent is NULL>
b.cpp:12: 0x00007fffffff9948: (std::unique_ptr<Tree>) root = nullptr {
0x00007fffffff9948:   (Tree *) pointer = nullptr
}
b.cpp:9: 0x00007fffffff9a20: (std::vector<int>) all = size=1 {
0x00005555555712b0:   (int) [0] = 3
}
"#;
        let all = read(answer);
        let names: Vec<_> = all.iter().map(|it| it.name.as_str()).collect();
        assert_eq!(
            names,
            ["list", "numbers", "compare", "name", "empty", "root", "all"]
        );
        assert_eq!(all[0].declared, Some(("a.c".to_owned(), 18)));
        assert_eq!(all[0].address, Some(0x7fff_ffff_9a90));
        assert_eq!(all[0].pointer(), Some(0x5555_5555_9330));
        assert!(all[1].is_array() && all[1].more);
        assert_eq!(all[1].parts[0].parts[1].value, "2");
        assert_eq!(all[2].kind, "int (*)(const char *, const char *)");
        assert_eq!(all[2].pointer(), None);
        assert_eq!(all[3].text(), Some(r#""a (b) = {""#));
        assert_eq!(all[4].value, "");
        assert_eq!((all[5].pointer(), all[5].is_smart), (Some(0), true));
        assert_eq!(all[6].value, "size=1");
    }
}
