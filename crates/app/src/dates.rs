//! Days in the words and the order of the language in use.

use clover_words::{msg, t};
use jiff::civil::Date;

// Some languages change the name of a month when it stands beside a day.
const MONTHS: [&str; 12] = [
    msg("January||in a date"),
    msg("February||in a date"),
    msg("March||in a date"),
    msg("April||in a date"),
    msg("May||in a date"),
    msg("June||in a date"),
    msg("July||in a date"),
    msg("August||in a date"),
    msg("September||in a date"),
    msg("October||in a date"),
    msg("November||in a date"),
    msg("December||in a date"),
];

/// Such as "24 December".
pub fn day_and_month(date: Date) -> String {
    t!("{day} {month}", day = number(date), month = month(date))
}

/// Such as "24 December 2026".
pub fn full(date: Date) -> String {
    t!(
        "{day} {month} {year}",
        day = number(date),
        month = month(date),
        year = date.year()
    )
}

/// French and Italian write the first day of a month in another way.
fn number(date: Date) -> String {
    match date.day() {
        1 => t("1||first day of a month").into(),
        day => day.to_string(),
    }
}

fn month(date: Date) -> &'static str {
    t(MONTHS[date.month() as usize - 1])
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use jiff::civil::date;

    #[test]
    fn writes_dates() {
        assert_eq!(super::day_and_month(date(2026, 1, 3)), "3 January");
        assert_eq!(super::day_and_month(date(2026, 5, 1)), "1 May");
        assert_eq!(super::full(date(2026, 12, 24)), "24 December 2026");
    }
}
