//! Programs that read a file as if it were typed, like `app < numbers.txt`.
//!
//! The library that starts programs in a terminal always gives them the keyboard.
//! The shell of the system can replace it, and then makes way for the program.

use std::ffi::OsString;
use std::path::Path;

use portable_pty::CommandBuilder;

#[cfg(unix)]
pub fn from_file(program: &Path, arguments: &[OsString], file: &Path) -> CommandBuilder {
    let mut builder = CommandBuilder::new("/bin/sh");
    // `exec` keeps the process, so stopping it and its ending work as usual.
    builder.args(["-c", r#"file=$1; shift; exec "$@" < "$file""#, "sh"]);
    builder.arg(file);
    builder.arg(program);
    builder.args(arguments);
    builder
}

#[cfg(windows)]
pub fn from_file(program: &Path, arguments: &[OsString], file: &Path) -> CommandBuilder {
    // The line goes through a variable, because what is in one isn't changed on
    // the way to the shell.
    let mut builder =
        CommandBuilder::new(std::env::var_os("ComSpec").unwrap_or_else(|| "cmd.exe".into()));
    builder.args(["/d", "/v:off", "/c", "%CLOVER_NOTEBOOK_LINE%"]);
    builder.env("CLOVER_NOTEBOOK_LINE", line(program, arguments, file));
    builder
}

/// What cmd has to run. Paths can't have quotes in Windows, but arguments can.
#[cfg(any(windows, test))]
fn line(program: &Path, arguments: &[OsString], file: &Path) -> String {
    let mut line = format!("\"{}\"", program.display());
    for argument in arguments {
        line.push(' ');
        for char in quoted(&argument.to_string_lossy()).chars() {
            if "()^\"<>&|".contains(char) {
                line.push('^');
            }
            line.push(char);
        }
    }
    line + &format!(" < \"{}\"", file.display())
}

/// As programs for Windows take their arguments apart.
#[cfg(any(windows, test))]
fn quoted(argument: &str) -> String {
    // WSL takes `"-d"` for a word of its own shell and only knows `-d`.
    let has_gap = argument.contains([' ', '\t', '"', '\n']);
    if !has_gap && !argument.is_empty() {
        return argument.to_owned();
    }
    let mut text = String::from('"');
    let mut backslashes = 0;
    for char in argument.chars() {
        if char == '"' {
            // Backslashes only mean something in front of a quote.
            text.push_str(&"\\".repeat(backslashes + 1));
        }
        backslashes = if char == '\\' { backslashes + 1 } else { 0 };
        text.push(char);
    }
    text.push_str(&"\\".repeat(backslashes));
    text + "\""
}

/// Puts variables such as `%PATH%` in their places, as cmd does. Unknown ones stay.
pub fn with_variables(line: &str, value: impl Fn(&str) -> Option<String>) -> String {
    let mut text = String::new();
    let mut rest = line;
    while let Some(start) = rest.find('%') {
        let (before, after) = rest.split_at(start);
        text.push_str(before);
        let end = after[1..].find('%').map(|end| end + 1);
        let known = end.and_then(|end| Some((value(&after[1..end])?, end + 1)));
        let (written, length) = known.unwrap_or(("%".to_owned(), 1));
        text.push_str(&written);
        rest = &after[length..];
    }
    text + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_in_variables() {
        let value = |name: &str| (name == "HOME").then(|| "C:\\me".to_owned());
        let fill = |line: &str| with_variables(line, value);
        assert_eq!(fill("cd %HOME% & %HOME%\\a"), "cd C:\\me & C:\\me\\a");
        assert_eq!(fill("100% of %HOME% %x% 5%"), "100% of C:\\me %x% 5%");
    }

    #[test]
    fn writes_a_line_for_cmd() {
        let arguments = ["a b", r#"say "hi" & go"#, r"C:\x\", ""].map(OsString::from);
        let line = line(
            Path::new(r"C:\my & app.exe"),
            &arguments,
            Path::new("in 1.txt"),
        );
        assert_eq!(
            line,
            r#""C:\my & app.exe" ^"a b^" ^"say \^"hi\^" ^& go^" C:\x\ ^"^" < "in 1.txt""#
        );
    }
}
