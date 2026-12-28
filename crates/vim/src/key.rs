//! One key, and how Vim writes keys down, such as `<Esc>` and `<C-r>`.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Char(char),
    Ctrl(char),
    Escape,
    Enter,
    Tab,
    BackTab,
    Backspace,
    Delete,
    Insert,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
}

const NAMES: &[(&str, Key)] = &[
    ("Esc", Key::Escape),
    ("CR", Key::Enter),
    ("Enter", Key::Enter),
    ("Return", Key::Enter),
    ("Tab", Key::Tab),
    ("S-Tab", Key::BackTab),
    ("BS", Key::Backspace),
    ("Del", Key::Delete),
    ("Insert", Key::Insert),
    ("Left", Key::Left),
    ("Right", Key::Right),
    ("Up", Key::Up),
    ("Down", Key::Down),
    ("Home", Key::Home),
    ("End", Key::End),
    ("PageUp", Key::PageUp),
    ("PageDown", Key::PageDown),
    ("Space", Key::Char(' ')),
    ("lt", Key::Char('<')),
];

/// Reads keys such as `ciw<C-r>0<Esc>`. What isn't a name stands for itself.
pub fn read(text: &str) -> Vec<Key> {
    let mut keys = Vec::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let named = rest.strip_prefix('<').and_then(|inner| {
            let (name, after) = inner.split_once('>')?;
            Some((named(name)?, after))
        });
        match named {
            Some((key, after)) => {
                keys.push(key);
                rest = after;
            }
            None => {
                keys.push(of_char(first));
                rest = &rest[first.len_utf8()..];
            }
        }
    }
    keys
}

fn named(name: &str) -> Option<Key> {
    let known = NAMES
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(name));
    if let Some((_, key)) = known {
        return Some(*key);
    }
    let control = name
        .strip_prefix("C-")
        .or_else(|| name.strip_prefix("c-"))?;
    let mut chars = control.chars();
    let letter = chars.next()?.to_ascii_lowercase();
    chars.next().is_none().then_some(Key::Ctrl(letter))
}

fn of_char(letter: char) -> Key {
    match letter {
        '\n' | '\r' => Key::Enter,
        '\t' => Key::Tab,
        '\u{1b}' => Key::Escape,
        '\u{8}' => Key::Backspace,
        '\u{1}'..='\u{1a}' => Key::Ctrl((b'a' + letter as u8 - 1) as char),
        _ => Key::Char(letter),
    }
}

/// The other way round, for what is still being typed and for macros in registers.
pub fn write(keys: &[Key]) -> String {
    let mut text = String::new();
    for key in keys {
        match key {
            Key::Char('<') => text.push_str("<lt>"),
            Key::Char(letter) => text.push(*letter),
            Key::Ctrl(letter) => text.push_str(&format!("<C-{letter}>")),
            named => {
                let name = NAMES.iter().find(|(_, known)| known == named);
                text.push_str(&format!("<{}>", name.map_or("", |(name, _)| name)));
            }
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_can_be_written_and_read() {
        let keys = [
            Key::Char('c'),
            Key::Ctrl('r'),
            Key::Char('<'),
            Key::Escape,
            Key::Char('é'),
            Key::BackTab,
        ];
        assert_eq!(write(&keys), "c<C-r><lt><Esc>é<S-Tab>");
        assert_eq!(read(&write(&keys)), keys);
        assert_eq!(
            read("a<b\n"),
            [Key::Char('a'), Key::Char('<'), Key::Char('b'), Key::Enter]
        );
    }
}
