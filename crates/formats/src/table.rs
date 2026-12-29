//! Tables in text files, such as CSV. It follows RFC 4180 where it can, and shows
//! the rest as it is.

use clover_words::t;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::ops::Range;

/// What can be between two values, in the order of preference when several fit
/// equally well: `1,5;2,5` is two decimal numbers, so the comma comes last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Separator {
    Tab,
    Semicolon,
    Pipe,
    Comma,
}

impl Separator {
    pub const ALL: [Self; 4] = [Self::Tab, Self::Semicolon, Self::Pipe, Self::Comma];

    pub fn name(self) -> &'static str {
        match self {
            Self::Tab => t("Tab"),
            Self::Semicolon => t("Semicolon"),
            Self::Pipe => t("Pipe"),
            Self::Comma => t("Comma"),
        }
    }

    fn sign(self) -> u8 {
        match self {
            Self::Tab => b'\t',
            Self::Semicolon => b';',
            Self::Pipe => b'|',
            Self::Comma => b',',
        }
    }

    /// The one that divides the first rows most evenly.
    pub fn of(source: &str) -> Self {
        let mut best = Self::Comma;
        // The rows with the same number of values, of all rows.
        let mut most = (0, 1);
        for separator in Self::ALL {
            let mut counts = BTreeMap::new();
            let mut rows = 0;
            read_rows(source, separator, 100, |_, values| {
                if is_blank(source, values) {
                    return;
                }
                rows += 1;
                if values.len() > 1 {
                    *counts.entry(values.len()).or_insert(0) += 1;
                }
            });
            let same = counts.into_values().max().unwrap_or(0);
            if same * most.1 > most.0 * rows {
                (best, most) = (separator, (same, rows));
            }
        }
        best
    }
}

/// Where a value is in the text, with its quotes.
type Place = Range<usize>;

#[derive(Debug)]
struct Row {
    /// Where it starts, from 1. A value in quotes can have several lines.
    line: u32,
    first: usize,
}

#[derive(Debug)]
pub struct Table {
    source: String,
    rows: Vec<Row>,
    places: Vec<Place>,
    /// The line of a quote that is never closed.
    pub open_quote: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Column {
    pub name: String,
    /// The letters of its longest value.
    pub length: usize,
    pub is_number: bool,
}

impl Table {
    pub fn read(source: String, separator: Separator) -> Self {
        let (mut rows, mut places) = (Vec::new(), Vec::new());
        let open_quote = read_rows(&source, separator, usize::MAX, |line, values| {
            rows.push(Row {
                line,
                first: places.len(),
            });
            places.extend_from_slice(values);
        });
        Self {
            source,
            rows,
            places,
            open_quote,
        }
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn line(&self, row: usize) -> u32 {
        self.rows[row].line
    }

    fn places(&self, row: usize) -> &[Place] {
        let end = self.rows.get(row + 1);
        &self.places[self.rows[row].first..end.map_or(self.places.len(), |next| next.first)]
    }

    /// How many values a row has.
    pub fn width(&self, row: usize) -> usize {
        self.places(row).len()
    }

    /// Nothing where the row is shorter than others.
    pub fn value(&self, row: usize, column: usize) -> Option<Cow<'_, str>> {
        let place = self.places(row).get(column)?;
        Some(value(&self.source[place.clone()]))
    }

    fn values(&self, row: usize) -> impl Iterator<Item = Cow<'_, str>> {
        let places = self.places(row).iter();
        places.map(|place| value(&self.source[place.clone()]))
    }

    /// Whether the first row looks like the names of the columns.
    pub fn has_names(&self) -> bool {
        let is_name = |value: Cow<str>| !value.trim().is_empty() && !is_number(&value);
        self.len() > 1 && self.values(0).all(is_name)
    }

    /// `has_names` says whether the first row has the names.
    pub fn columns(&self, has_names: bool) -> Vec<Column> {
        let count = (0..self.len()).map(|row| self.width(row)).max();
        let mut columns: Vec<_> = (0..count.unwrap_or(0))
            .map(|column| {
                let name = self.value(0, column).filter(|_| has_names);
                let name = name.map(|name| name.trim().to_owned());
                let name = name.filter(|name| !name.is_empty());
                let name = name.unwrap_or_else(|| letters(column));
                Column {
                    length: name.chars().count(),
                    name,
                    is_number: true,
                }
            })
            .collect();
        let mut filled = vec![false; columns.len()];
        for row in usize::from(has_names)..self.len() {
            for ((column, filled), value) in
                columns.iter_mut().zip(&mut filled).zip(self.values(row))
            {
                column.length = column.length.max(value.chars().count());
                if !value.is_empty() && column.is_number {
                    *filled = true;
                    column.is_number = is_number(&value);
                }
            }
        }
        for (column, filled) in columns.iter_mut().zip(filled) {
            column.is_number &= filled;
        }
        columns
    }

    /// The rows that have more or fewer values than the first.
    pub fn uneven(&self) -> Vec<usize> {
        let rows = 1..self.len();
        rows.filter(|row| {
            self.width(*row) != self.width(0) && !is_blank(&self.source, self.places(*row))
        })
        .collect()
    }

    /// The rows from `first` on with these words in a value, in any case.
    pub fn find(&self, words: &str, first: usize) -> Vec<usize> {
        let words = words.to_lowercase();
        let has = |value: Cow<str>| value.to_lowercase().contains(&words);
        (first..self.len())
            .filter(|row| words.is_empty() || self.values(*row).any(has))
            .collect()
    }

    /// Puts rows in the order of a column. Numbers count as numbers, and rows
    /// without a value come last.
    pub fn sort(&self, rows: &mut [usize], column: usize, is_down: bool) {
        #[derive(PartialEq, PartialOrd)]
        enum Key {
            Number(f64),
            Text(String),
            Nothing,
        }
        let key = |row: usize| match self.value(row, column) {
            Some(value) if !value.trim().is_empty() => match number(&value) {
                Some(number) => Key::Number(number),
                None => Key::Text(value.to_lowercase()),
            },
            _ => Key::Nothing,
        };
        let mut keyed: Vec<_> = rows.iter().map(|row| (key(*row), *row)).collect();
        keyed.sort_by(|(a, _), (b, _)| {
            let order = match (a, b) {
                // NaN is in no order, and comes after all numbers.
                (Key::Number(a), Key::Number(b)) => a
                    .partial_cmp(b)
                    .unwrap_or_else(|| a.is_nan().cmp(&b.is_nan())),
                _ => a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal),
            };
            let is_last = matches!(a, Key::Nothing) || matches!(b, Key::Nothing);
            if is_down && !is_last {
                order.reverse()
            } else {
                order
            }
        });
        for (row, (_, sorted)) in rows.iter_mut().zip(keyed) {
            *row = sorted;
        }
    }
}

/// Calls `found` with the line and the values of each row. Returns the line of a
/// quote that is never closed.
fn read_rows(
    source: &str,
    separator: Separator,
    most: usize,
    mut found: impl FnMut(u32, &[Place]),
) -> Option<u32> {
    let bytes = source.as_bytes();
    let sign = separator.sign();
    let mut values = Vec::new();
    let mut open_quote = None;
    let (mut at, mut line) = (0, 1);
    for _ in 0..most {
        if at >= bytes.len() {
            break;
        }
        let first_line = line;
        values.clear();
        loop {
            let start = at;
            // A quote only means something at the start of a value.
            if bytes.get(at) == Some(&b'"') {
                at += 1;
                loop {
                    match bytes.get(at) {
                        None => {
                            open_quote = Some(first_line);
                            break;
                        }
                        Some(b'"') if bytes.get(at + 1) == Some(&b'"') => at += 2,
                        Some(b'"') => {
                            at += 1;
                            break;
                        }
                        Some(letter) => {
                            line += u32::from(*letter == b'\n');
                            at += 1;
                        }
                    }
                }
            }
            let rest = &bytes[at..];
            let end = rest.iter().position(|b| *b == sign || *b == b'\n');
            at += end.unwrap_or(rest.len());
            values.push(start..at);
            if bytes.get(at) != Some(&sign) {
                break;
            }
            at += 1;
        }
        found(first_line, &values);
        at += 1;
        line += 1;
    }
    open_quote
}

/// The value that is written like this.
fn value(written: &str) -> Cow<'_, str> {
    let Some(inside) = written.strip_prefix('"') else {
        return written.into();
    };
    let mut value = String::with_capacity(inside.len());
    let mut rest = inside;
    while let Some(quote) = rest.find('"') {
        value.push_str(&rest[..quote]);
        rest = &rest[quote + 1..];
        match rest.strip_prefix('"') {
            Some(after) => {
                value.push('"');
                rest = after;
            }
            // What follows the closing quote belongs to the value too.
            None => break,
        }
    }
    value.push_str(rest);
    value.into()
}

fn is_blank(source: &str, places: &[Place]) -> bool {
    matches!(places, [only] if value(&source[only.clone()]).trim().is_empty())
}

/// Also what `printf` writes for special values, decimal commas and percent.
fn number(value: &str) -> Option<f64> {
    let value = value.trim();
    let value = value.strip_suffix('%').unwrap_or(value).trim_end();
    let plain = value.strip_prefix(['+', '-']).unwrap_or(value);
    let is_word = ["nan", "inf", "infinity"]
        .iter()
        .any(|word| plain.eq_ignore_ascii_case(word));
    if !is_word && !plain.starts_with(|first: char| first.is_ascii_digit() || ".,".contains(first))
    {
        return None;
    }
    if value.contains(',') {
        if value.contains('.') {
            return None;
        }
        return value.replacen(',', ".", 1).parse().ok();
    }
    value.parse().ok()
}

fn is_number(value: &str) -> bool {
    number(value).is_some()
}

/// A, B … Z, AA, as in a spreadsheet.
fn letters(column: usize) -> String {
    let last = char::from(b'A' + (column % 26) as u8);
    let mut name = if column < 26 {
        String::new()
    } else {
        letters(column / 26 - 1)
    };
    name.push(last);
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(source: &str) -> Table {
        Table::read(source.to_owned(), Separator::Comma)
    }

    fn values(table: &Table) -> Vec<Vec<String>> {
        (0..table.len())
            .map(|row| table.values(row).map(Cow::into_owned).collect())
            .collect()
    }

    #[test]
    fn keeps_the_exact_text() {
        assert_eq!(values(&table("a,b\n é ,\n")), [["a", "b"], [" é ", ""]]);
        assert_eq!(values(&table("a,b\n1,2")), values(&table("a,b\n1,2\n")));
        assert!(table("").is_empty());
        assert_eq!(values(&table("a\n\nb\n")), [["a"], [""], ["b"]]);
        let other = Table::read("a;b,c".into(), Separator::Semicolon);
        assert_eq!(values(&other), [["a", "b,c"]]);
        // A comma at the very end starts one more value.
        assert_eq!(values(&table("a,")), [["a", ""]]);
    }

    #[test]
    fn quotes_protect_what_is_inside() {
        let table =
            table("\"a, b\",\"say \"\"hi\"\"\"\n\"two\nlines\",x\nlast,\"\"\n5\" pipe,\"a\"b\n");
        assert_eq!(
            values(&table),
            [
                ["a, b", "say \"hi\""],
                ["two\nlines", "x"],
                ["last", ""],
                ["5\" pipe", "ab"]
            ]
        );
        let lines: Vec<_> = (0..4).map(|row| table.line(row)).collect();
        assert_eq!(lines, [1, 2, 4, 5]);
        assert_eq!(table.open_quote, None);
    }

    #[test]
    fn tells_of_a_quote_without_end() {
        let open = table("a,b\n1,\"open\n2,3\n");
        assert_eq!(open.open_quote, Some(2));
        assert_eq!(open.value(1, 1).unwrap(), "open\n2,3\n");
        assert_eq!(table("\"").open_quote, Some(1));
    }

    #[test]
    fn finds_the_separator() {
        for (source, separator) in [
            ("a,b\n1,2\n", Separator::Comma),
            ("x;y\n1,5;2,5\n", Separator::Semicolon),
            ("1,5;2,5\n3,5;4,5\n", Separator::Semicolon),
            ("a\tb\n1, 2\t3\n", Separator::Tab),
            ("a|b\n1|2\n", Separator::Pipe),
            ("name,note\nx,\"a;b\"\ny,c;d\n", Separator::Comma),
            ("one column\n", Separator::Comma),
            ("", Separator::Comma),
        ] {
            assert_eq!(Separator::of(source), separator, "{source}");
        }
    }

    #[test]
    fn knows_names_and_numbers() {
        assert!(table("t,v\n0,1\n").has_names());
        assert!(!table("0,1\n2,3\n").has_names());
        assert!(!table("only,row\n").has_names());
        for number in ["1", "-2.5e-3", ".5", "1,5", "12 %", "nan", "-inf", " 7 "] {
            assert!(is_number(number), "{number}");
        }
        for text in ["", "1a", "2026-12-22", "-", "e5", ".", "1,2,3", "1.000,5"] {
            assert!(!is_number(text), "{text}");
        }
        let columns = table("id,,empty\n1,x,\n22,,\n3,long,,extra\n").columns(true);
        let column = |name: &str, length, is_number| Column {
            name: name.into(),
            length,
            is_number,
        };
        assert_eq!(
            columns,
            [
                column("id", 2, true),
                column("B", 4, false),
                column("empty", 5, false),
                column("D", 5, false)
            ]
        );
        let names: Vec<_> = [0, 25, 26, 701, 702].map(letters).into();
        assert_eq!(names, ["A", "Z", "AA", "ZZ", "AAA"]);
    }

    #[test]
    fn finds_and_sorts_rows() {
        let table = table("a,b\n10,x\n\n9,É\n,z\n-1,y,5\n");
        assert_eq!(table.uneven(), [5]);
        assert_eq!(table.find("é", 1), [3]);
        let mut rows = table.find("", 1);
        table.sort(&mut rows, 0, false);
        assert_eq!(rows, [5, 3, 1, 2, 4]);
        table.sort(&mut rows, 0, true);
        assert_eq!(rows, [1, 3, 5, 2, 4]);
        table.sort(&mut rows, 1, false);
        assert_eq!(rows, [1, 5, 4, 3, 2]);
    }

    #[test]
    fn reads_large_tables() {
        let source = "1,2,3,4\n".repeat(500_000);
        assert_eq!(Separator::of(&source), Separator::Comma);
        let table = Table::read(source, Separator::Comma);
        assert_eq!((table.len(), table.columns(false).len()), (500_000, 4));
    }
}
