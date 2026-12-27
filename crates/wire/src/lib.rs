//! How messages travel to a language server and to a debugger: JSON after a line
//! that says how long it is. VS Code made both protocols.

use std::io::{self, BufRead, Write};

use serde_json::Value;

/// One answer can hold all places of a common name, but not this much.
const LARGEST_MESSAGE: usize = 256 * 1024 * 1024;

pub fn write(output: &mut impl Write, message: &Value) -> io::Result<()> {
    let text = message.to_string();
    write!(output, "Content-Length: {}\r\n\r\n{text}", text.len())?;
    output.flush()
}

/// `None` at the end, and for anything that isn't a message.
pub fn read(input: &mut impl BufRead) -> Option<Value> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if input.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse::<usize>().ok();
        }
    }
    let mut text = vec![0; length.filter(|&length| length <= LARGEST_MESSAGE)?];
    input.read_exact(&mut text).ok()?;
    // Values of a program can hold any bytes, and not every debugger repairs them.
    serde_json::from_str(&String::from_utf8_lossy(&text)).ok()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reads_what_it_writes() {
        let mut bytes = Vec::new();
        for text in ["été 🍀", ""] {
            write(&mut bytes, &json!({ "text": text })).unwrap();
        }
        let mut input = bytes.as_slice();
        assert_eq!(read(&mut input).unwrap()["text"], "été 🍀");
        assert_eq!(read(&mut input).unwrap()["text"], "");
        assert_eq!(read(&mut input), None);
    }

    #[test]
    fn stops_at_nonsense() {
        for text in [
            "hello",
            "\r\n\r\n",
            "Content-Length: 99999999999\r\n\r\n{}",
            "Content-Length: 9\r\n\r\n{}",
        ] {
            assert_eq!(read(&mut text.as_bytes()), None, "{text:?}");
        }
    }

    #[test]
    fn repairs_letters_that_are_none() {
        let message = b"Content-Length: 12\r\n\r\n{\"text\":\"\xff\"}";
        assert_eq!(read(&mut message.as_slice()).unwrap()["text"], "\u{fffd}");
    }
}
