//! What a terminal sends to a program when someone presses a key.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
}

/// `key` is the name of a key, such as "enter", "up" or "a". `typed` is the text
/// it writes, if any. `application_cursor` is a mode that programs turn on.
pub fn encode(
    key: &str,
    typed: Option<&str>,
    modifiers: Modifiers,
    application_cursor: bool,
) -> Option<Vec<u8>> {
    let Modifiers {
        control,
        alt,
        shift,
    } = modifiers;
    // 1 + shift, alt and control as bits, by the convention of xterm.
    let number = 1 + u8::from(shift) + 2 * u8::from(alt) + 4 * u8::from(control);
    let letter = |letter: char| {
        Some(if number > 1 {
            format!("\x1b[1;{number}{letter}").into_bytes()
        } else if application_cursor || matches!(letter, 'P'..='S') {
            format!("\x1bO{letter}").into_bytes()
        } else {
            format!("\x1b[{letter}").into_bytes()
        })
    };
    let tilde = |code: u8| {
        Some(if number > 1 {
            format!("\x1b[{code};{number}~").into_bytes()
        } else {
            format!("\x1b[{code}~").into_bytes()
        })
    };
    let with_alt = |bytes: &[u8]| {
        let mut all = if alt { vec![0x1b] } else { Vec::new() };
        all.extend_from_slice(bytes);
        Some(all)
    };
    match key {
        "up" => letter('A'),
        "down" => letter('B'),
        "right" => letter('C'),
        "left" => letter('D'),
        "home" => letter('H'),
        "end" => letter('F'),
        "f1" => letter('P'),
        "f2" => letter('Q'),
        "f3" => letter('R'),
        "f4" => letter('S'),
        "insert" => tilde(2),
        "delete" => tilde(3),
        "pageup" => tilde(5),
        "pagedown" => tilde(6),
        "f5" => tilde(15),
        "f6" => tilde(17),
        "f7" => tilde(18),
        "f8" => tilde(19),
        "f9" => tilde(20),
        "f10" => tilde(21),
        "f11" => tilde(23),
        "f12" => tilde(24),
        "enter" => with_alt(b"\r"),
        "escape" => with_alt(b"\x1b"),
        "tab" if shift => Some(b"\x1b[Z".to_vec()),
        "tab" => with_alt(b"\t"),
        "backspace" if control => with_alt(b"\x08"),
        "backspace" => with_alt(b"\x7f"),
        "space" if control => with_alt(b"\0"),
        // AltGr reaches us as Control and Alt with the character it writes.
        _ if control && !(alt && typed.is_some()) => {
            let mut chars = key.chars();
            let (Some(char), None) = (chars.next(), chars.next()) else {
                return None;
            };
            match char.to_ascii_lowercase() {
                char @ 'a'..='z' => with_alt(&[char as u8 - b'a' + 1]),
                '[' | '3' => with_alt(b"\x1b"),
                '\\' | '4' => with_alt(b"\x1c"),
                ']' | '5' => with_alt(b"\x1d"),
                '^' | '6' => with_alt(b"\x1e"),
                '_' | '-' | '/' | '7' => with_alt(b"\x1f"),
                '2' | '@' => with_alt(b"\0"),
                _ => None,
            }
        }
        _ => {
            let text = typed?;
            if alt && !control {
                with_alt(text.as_bytes())
            } else {
                Some(text.as_bytes().to_vec())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(key: &str, control: bool, alt: bool, shift: bool) -> Vec<u8> {
        encode(
            key,
            None,
            Modifiers {
                control,
                alt,
                shift,
            },
            false,
        )
        .unwrap()
    }

    #[test]
    fn follows_xterm() {
        assert_eq!(press("up", false, false, false), b"\x1b[A");
        assert_eq!(
            encode("up", None, Modifiers::default(), true).unwrap(),
            b"\x1bOA"
        );
        assert_eq!(press("left", true, false, false), b"\x1b[1;5D");
        assert_eq!(press("f1", false, false, false), b"\x1bOP");
        assert_eq!(press("delete", false, false, true), b"\x1b[3;2~");
        assert_eq!(press("c", true, false, false), b"\x03");
        assert_eq!(press("enter", false, true, false), b"\x1b\r");
        assert_eq!(press("tab", false, false, true), b"\x1b[Z");
    }

    #[test]
    fn writes_text() {
        let type_it = |key, text, control, alt| {
            encode(
                key,
                Some(text),
                Modifiers {
                    control,
                    alt,
                    shift: false,
                },
                false,
            )
        };
        assert_eq!(type_it("e", "é", false, false).unwrap(), "é".as_bytes());
        assert_eq!(type_it("b", "b", false, true).unwrap(), b"\x1bb");
        // AltGr and Q write @ on a German keyboard.
        assert_eq!(type_it("q", "@", true, true).unwrap(), b"@");
        assert_eq!(encode("shift", None, Modifiers::default(), false), None);
    }
}
