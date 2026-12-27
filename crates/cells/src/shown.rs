//! What people see of the text that a program wrote.

/// Colors and the like are left out, and what a program writes over with `\r`, such
/// as a counter, shows only its last state.
pub fn shown(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    // Where the line begins that is written now.
    let mut line = 0;
    let mut starts_again = false;
    while let Some(char) = chars.next() {
        match char {
            '\x1b' => match chars.next() {
                Some('[') => {
                    while chars
                        .next()
                        .is_some_and(|char| !('@'..='~').contains(&char))
                    {}
                }
                Some(']') => {
                    while let Some(char) = chars.next() {
                        if char == '\x07' {
                            break;
                        }
                        if char == '\x1b' {
                            chars.next_if_eq(&'\\');
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\n' => {
                starts_again = false;
                result.push('\n');
                line = result.len();
            }
            '\r' => starts_again = true,
            '\x08' => {
                if result.len() > line {
                    result.pop();
                }
            }
            '\t' => result.push('\t'),
            char if char.is_control() => {}
            char => {
                if std::mem::take(&mut starts_again) {
                    result.truncate(line);
                }
                result.push(char);
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::shown;

    #[test]
    fn leaves_out_what_only_a_terminal_understands() {
        assert_eq!(shown("a\r\nb\r\n"), "a\nb\n");
        assert_eq!(shown("10 %\r20 %\rdone\n"), "done\n");
        assert_eq!(shown("\x1b[1;31mred\x1b[0m é\x07"), "red é");
        assert_eq!(shown("\x1b]0;title\x07x\x1b]0;y\x1b\\z"), "xz");
        assert_eq!(shown("ab\x08c\n\x08d\te"), "ac\nd\te");
        assert_eq!(shown("unfinished\x1b["), "unfinished");
    }
}
