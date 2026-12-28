//! Moments as GitHub writes them.

/// Turns `2026-12-28T01:08:09Z` into seconds since 1970. GitHub always uses UTC.
pub fn seconds(written: &str) -> i64 {
    let number = |range: std::ops::Range<usize>| -> i64 {
        let digits = written.get(range).and_then(|digits| digits.parse().ok());
        digits.unwrap_or(0)
    };
    let (year, month, day) = (number(0..4), number(5..7), number(8..10));
    // A year that starts in March has its leap day at the end.
    let (year, month) = if month < 3 {
        (year - 1, month + 9)
    } else {
        (year, month - 3)
    };
    let days = 365 * year + year / 4 - year / 100 + year / 400 + (153 * month + 2) / 5 + day;
    // The days before 1970, counted in the same way.
    let days = days - 719_469;
    days * 86_400 + number(11..13) * 3600 + number(14..16) * 60 + number(17..19)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_moments() {
        assert_eq!(seconds("1970-01-01T00:00:00Z"), 0);
        assert_eq!(seconds("2000-02-29T12:30:05Z"), 951_827_405);
        assert_eq!(seconds("2024-02-29T00:00:00Z"), 1_709_164_800);
        assert_eq!(seconds("2026-12-28T01:07:36Z"), 1_798_420_056);
    }
}
