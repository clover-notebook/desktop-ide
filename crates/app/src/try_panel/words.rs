//! Values as people type them, and results as code would have them.

use clover_cells::drawing::pretty;
use clover_tryout::{Given, Result, Shape};
use clover_words::t;

/// The last part of a name such as `art::Color::red`.
pub fn last(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}

pub fn words(value: f64, is_real: bool) -> String {
    match is_real {
        // Without the last digits, which only come from the way there.
        true => {
            let short = format!("{value:.10}");
            let short = short.trim_end_matches('0').trim_end_matches('.');
            if short == "-0" { "0" } else { short }.to_owned()
        }
        false => format!("{:.0}", value.round()),
    }
}

/// What someone typed, if it fits.
pub fn read(shape: &Shape, written: &str) -> Option<Given> {
    let number = |word: &str| {
        let word = word.trim();
        let mut letters = word.trim_matches('\'').chars();
        if let (true, Some(letter), None) = (word.starts_with('\''), letters.next(), letters.next())
        {
            return Some(u32::from(letter).to_string());
        }
        let is_whole = word.parse::<i128>().is_ok();
        let is_real = word.parse::<f64>().is_ok();
        (is_whole || is_real).then(|| word.trim_start_matches('+').to_owned())
    };
    match shape {
        Shape::Number { .. } | Shape::Truth { .. } | Shape::Choice { .. } => {
            number(written).map(Given::Number)
        }
        Shape::Text(_) => Some(Given::Text(written.to_owned())),
        Shape::List { .. } => {
            let words = written.split([',', ' ', ';']).filter(|it| !it.is_empty());
            words.map(number).collect::<Option<_>>().map(Given::List)
        }
        // It has parts, which each have a field.
        Shape::Structure { .. } => None,
    }
}

pub fn shown(result: &Result) -> String {
    let joined = |all: Vec<String>| format!("{{{}}}", all.join(", "));
    match result {
        Result::Nothing => String::new(),
        Result::Real(value) => real(*value),
        Result::Whole(value) => value.to_string(),
        Result::Truth(value) => value.to_string(),
        Result::Letter(value) if value.is_ascii_graphic() => {
            format!("'{}' ({value})", char::from(*value))
        }
        Result::Letter(value) => value.to_string(),
        Result::Text(words) => format!("\"{words}\""),
        Result::Printed(words) => words.clone(),
        Result::Name(name, _) => name.clone(),
        Result::NullPointer => "NULL".into(),
        Result::Missing => "nullopt".into(),
        Result::Pointer(value) => format!("→ {}", shown(value)),
        Result::List(values) => joined(values.iter().map(inside).collect()),
        Result::Structure(fields) => {
            let fields = fields.iter();
            joined(
                fields
                    .map(|(name, value)| format!("{name} = {}", inside(value)))
                    .collect(),
            )
        }
        Result::Other => t("something that can’t be shown here").into(),
        Result::Threw(words) if words.is_empty() => t("It threw an exception.").into(),
        Result::Threw(words) => t!("It threw an exception: {words}", words),
    }
}

/// The same between others, where there is no room for a sentence.
pub fn inside(result: &Result) -> String {
    match result {
        Result::Other => "…".into(),
        result => shown(result),
    }
}

fn real(value: f64) -> String {
    let short = format!("{value:.6}");
    let size = value.abs();
    match size == 0. || (1e-4..1e12).contains(&size) {
        true => short.trim_end_matches('0').trim_end_matches('.').to_owned(),
        false => pretty(value),
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use clover_tryout::ListKind;

    use super::*;

    fn number(is_real: bool) -> Shape {
        Shape::Number {
            type_name: "int".into(),
            is_real,
            is_unsigned: false,
        }
    }

    #[test]
    fn reads_what_someone_types() {
        let is = |words: &str| Some(Given::Number(words.into()));
        assert_eq!(read(&number(false), " 12 "), is("12"));
        assert_eq!(read(&number(false), "'a'"), is("97"));
        assert_eq!(read(&number(true), "-1.5e3"), is("-1.5e3"));
        assert_eq!(read(&number(true), "1."), is("1."));
        assert_eq!(read(&number(true), "1.5x"), None);
        assert_eq!(read(&number(true), ""), None);
        let list = Shape::List {
            type_name: "int".into(),
            element: "int".into(),
            kind: ListKind::Pointer,
        };
        let values = Given::List(vec!["1".into(), "-2".into(), "3".into()]);
        assert_eq!(read(&list, "1, -2 3,"), Some(values));
        assert_eq!(read(&list, ""), Some(Given::List(Vec::new())));
        assert_eq!(read(&list, "1, x"), None);
    }

    #[test]
    fn writes_numbers_short() {
        assert_eq!(words(0.1 + 0.2, true), "0.3");
        assert_eq!(words(-0., true), "0");
        assert_eq!(words(4.6, false), "5");
        assert_eq!(real(2.5), "2.5");
    }

    #[test]
    fn writes_structures_as_code() {
        let point = Result::Structure(vec![
            ("x".into(), Result::Real(1.)),
            ("next".into(), Result::Other),
        ]);
        let list = Result::List(vec![point, Result::NullPointer]);
        assert_eq!(shown(&list), "{{x = 1, next = …}, NULL}");
    }
}
