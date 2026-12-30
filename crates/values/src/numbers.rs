//! What a number in code is in other forms.

use std::ops::Range;

use crate::words::{Kind, split};

#[derive(Clone, Debug, PartialEq)]
pub struct Number {
    pub range: Range<usize>,
    pub value: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Whole {
        value: u128,
        base: u32,
    },
    Real {
        /// What the computer really keeps, written out.
        stored: String,
        /// Whether that is exactly what stands there.
        is_exact: bool,
    },
}

/// The number at this place of the code, or one that ends there.
pub fn at(code: &str, place: usize) -> Option<Number> {
    let word = split(code)
        .into_iter()
        .find(|word| word.kind == Kind::Number && word.range.contains(&place))?;
    let value = read(&code[word.range.clone()])?;
    Some(Number {
        range: word.range,
        value,
    })
}

/// None for one with an ending that isn't of the language, such as `5_km`.
pub fn read(text: &str) -> Option<Value> {
    let text = text.replace('\'', "").to_ascii_lowercase();
    let (base, digits) = if let Some(rest) = text.strip_prefix("0x") {
        (16, rest)
    } else if let Some(rest) = text.strip_prefix("0b") {
        (2, rest)
    } else if let Some(rest) = text.strip_prefix("0o") {
        (8, rest)
    } else {
        (10, text.as_str())
    };
    let is_real = digits.contains('.')
        || (base == 10 && digits.contains('e'))
        || (base == 16 && digits.contains('p'));
    if is_real {
        return real(digits, base);
    }
    let end = digits
        .find(|sign: char| !sign.is_digit(base))
        .unwrap_or(digits.len());
    let (digits, ending) = digits.split_at(end);
    if ![
        "", "u", "l", "ul", "lu", "ll", "ull", "llu", "z", "uz", "zu",
    ]
    .contains(&ending)
    {
        return None;
    }
    let is_old_octal = base == 10 && digits.len() > 1 && digits.starts_with('0');
    let base = if is_old_octal { 8 } else { base };
    let value = u128::from_str_radix(digits, base).ok()?;
    Some(Value::Whole { value, base })
}

fn real(digits: &str, base: u32) -> Option<Value> {
    if base == 16 {
        // Written for its exact bits, so there is nothing to tell about rounding.
        let value = hex_real(digits)?;
        return Some(Value::Real {
            stored: value.to_string(),
            is_exact: true,
        });
    }
    let end = digits
        .find(|sign: char| !(sign.is_ascii_digit() || ".e+-".contains(sign)))
        .unwrap_or(digits.len());
    let (digits, ending) = digits.split_at(end);
    let stored = match ending {
        "" => written(digits.parse().ok()?, 17),
        "f" | "f32" => written(f64::from(digits.parse::<f32>().ok()?), 12),
        "f64" => written(digits.parse().ok()?, 17),
        // How large these are depends on the compiler.
        _ => return None,
    };
    let is_exact = same(&stored, digits);
    Some(Value::Real { stored, is_exact })
}

/// With so many digits that a difference to what was written shows.
fn written(value: f64, digits: usize) -> String {
    if !value.is_finite() {
        return value.to_string();
    }
    let size = value.abs();
    if size != 0. && !(1e-5..1e15).contains(&size) {
        let text = format!("{value:.*e}", digits - 1);
        let (number, power) = text.split_once('e').unwrap_or((&text, "0"));
        return format!("{}e{power}", without_zeros(number));
    }
    // Zeros at the start don't count.
    let first = if size == 0. {
        0
    } else {
        size.log10().floor() as i32
    };
    let after = usize::try_from(digits as i32 - 1 - first).unwrap_or(0);
    without_zeros(&format!("{value:.after$}")).to_owned()
}

fn without_zeros(number: &str) -> &str {
    if !number.contains('.') {
        return number;
    }
    number.trim_end_matches('0').trim_end_matches('.')
}

/// Whether two numbers in decimal are the same, without rounding any.
fn same(one: &str, other: &str) -> bool {
    parts(one) == parts(other)
}

/// The digits without zeros around them, and where the point is.
fn parts(number: &str) -> (String, i64) {
    let (number, power) = number.split_once('e').unwrap_or((number, "0"));
    let power: i64 = power.parse().unwrap_or(0);
    let (whole, rest) = number.split_once('.').unwrap_or((number, ""));
    let all = format!("{whole}{rest}");
    let start = all.len() - all.trim_start_matches('0').len();
    let digits = all.trim_matches('0').to_owned();
    if digits.is_empty() {
        return (digits, 0);
    }
    (digits, whole.len() as i64 - start as i64 + power)
}

fn hex_real(digits: &str) -> Option<f64> {
    let (number, power) = digits.split_once('p').unwrap_or((digits, "0"));
    let power = power.trim_end_matches(['f', 'l']).parse::<i32>().ok()?;
    let (whole, rest) = number.split_once('.').unwrap_or((number, ""));
    let all = format!("{whole}{rest}");
    if all.is_empty() || all.len() > 14 {
        return None;
    }
    let value = u64::from_str_radix(&all, 16).ok()? as f64;
    Some(value * 2f64.powi(power - 4 * rest.len() as i32))
}

/// `0b1010'0101`, in groups that are easy to count.
pub fn bits(value: u128) -> String {
    let digits = format!("{value:b}");
    let width = digits.len().next_multiple_of(4);
    let digits = format!("{digits:0>width$}");
    let groups: Vec<&str> = (0..width)
        .step_by(4)
        .map(|at| &digits[at..at + 4])
        .collect();
    groups.join(" ")
}

/// `1 234 567`, with a narrow space that stays on the line.
pub fn grouped(value: u128) -> String {
    let digits = value.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push('\u{202f}');
        }
        text.push(digit);
    }
    text
}

/// `64 KiB`, if it is a round size of memory.
pub fn size(value: u128) -> Option<String> {
    let units = ["KiB", "MiB", "GiB", "TiB"];
    let mut found = None;
    let mut rest = value;
    for unit in units {
        if rest == 0 || !rest.is_multiple_of(1024) {
            break;
        }
        rest /= 1024;
        found = Some(format!("{rest} {unit}"));
    }
    found
}

/// The letter with this number, if people can see it.
pub fn letter(value: u128) -> Option<char> {
    let letter = char::from_u32(u32::try_from(value).ok()?)?;
    let is_seen = letter.is_ascii_graphic() || (letter.is_alphabetic() && value < 0x3000);
    is_seen.then_some(letter)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn whole(text: &str) -> Option<(u128, u32)> {
        match read(text)? {
            Value::Whole { value, base } => Some((value, base)),
            Value::Real { .. } => None,
        }
    }

    fn stored(text: &str) -> (String, bool) {
        match read(text) {
            Some(Value::Real { stored, is_exact }) => (stored, is_exact),
            other => panic!("{text}: {other:?}"),
        }
    }

    #[test]
    fn reads_whole_numbers() {
        assert_eq!(whole("255"), Some((255, 10)));
        assert_eq!(whole("0xFFu"), Some((255, 16)));
        assert_eq!(whole("0b1010'0101"), Some((165, 2)));
        assert_eq!(whole("0755"), Some((493, 8)));
        assert_eq!(whole("0"), Some((0, 10)));
        assert_eq!(whole("1'000'000ULL"), Some((1_000_000, 10)));
        assert_eq!(whole("0xEF"), Some((239, 16)));
        assert_eq!(whole("12_km"), None);
        assert_eq!(whole("089"), None);
        assert_eq!(whole("99999999999999999999999999999999999999999"), None);
    }

    #[test]
    fn tells_what_is_really_kept() {
        assert_eq!(stored("0.5"), ("0.5".into(), true));
        assert_eq!(stored("1e3"), ("1000".into(), true));
        assert_eq!(stored("0.1"), ("0.10000000000000001".into(), false));
        assert_eq!(stored("0.1f"), ("0.10000000149".into(), false));
        assert_eq!(stored("16777217.0f"), ("16777216".into(), false));
        assert_eq!(stored("1.50f"), ("1.5".into(), true));
        assert_eq!(stored("0.0"), ("0".into(), true));
        assert_eq!(stored("6.02e23"), ("6.02e23".into(), true));
        assert_eq!(stored("0x1.8p1"), ("3".into(), true));
        assert_eq!(read("1.0L"), None);
    }

    #[test]
    fn writes_other_forms() {
        assert_eq!(bits(5), "0101");
        assert_eq!(bits(0), "0000");
        assert_eq!(bits(0x1ff), "0001 1111 1111");
        assert_eq!(grouped(1_234_567), "1\u{202f}234\u{202f}567");
        assert_eq!(size(65536).as_deref(), Some("64 KiB"));
        assert_eq!(size(16 << 20).as_deref(), Some("16 MiB"));
        assert_eq!(size(1000), None);
        assert_eq!(size(0), None);
        assert_eq!(letter(65), Some('A'));
        assert_eq!(letter(10), None);
    }

    #[test]
    fn finds_the_number_at_a_place() {
        let code = "int size = 0x40; // 12";
        assert_eq!(at(code, 13).map(|it| it.range), Some(11..15));
        assert_eq!(at(code, 20), None);
        assert_eq!(at("x86", 2), None);
    }
}
