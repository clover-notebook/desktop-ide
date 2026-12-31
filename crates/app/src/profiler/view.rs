//! The questions that the panel answers about a program, and how it says their numbers.

use std::time::Duration;

use clover_words::{msg, t};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Time,
    /// The memory when there was the most of it.
    Peak,
    Left,
    All,
    /// How often it asked for memory.
    Often,
}

impl View {
    pub fn name(self) -> &'static str {
        t(match self {
            Self::Time => msg("Time"),
            Self::Peak => msg("At the peak"),
            Self::Left => msg("Never given back"),
            Self::All => msg("In total"),
            Self::Often => msg("How often"),
        })
    }

    pub fn meaning(self) -> &'static str {
        t(match self {
            Self::Time => msg("Where the time went"),
            Self::Peak => msg("What was in use when the program had the most memory"),
            Self::Left => msg("What the program still had at its end"),
            Self::All => msg("Everything that the program asked for, also what it gave back"),
            Self::Often => {
                msg("How many times the program asked for memory. Each time takes a moment.")
            }
        })
    }

    /// Below the picture while the mouse is elsewhere.
    pub fn help(self) -> &'static str {
        t(match self {
            Self::Time => msg(
                "The wider a function, the more time. Click to go nearer, double-click for the code.",
            ),
            _ => msg(
                "The wider a function, the more memory. Click to go nearer, double-click for the code.",
            ),
        })
    }

    /// When there is nothing to draw.
    pub fn nothing(self) -> &'static str {
        t(match self {
            Self::Left => msg("The program gave everything back."),
            _ => msg("The program asked for no memory."),
        })
    }

    pub fn sorts_own(self) -> &'static str {
        t(match self {
            Self::Time => msg("Sort by the time in the function itself"),
            _ => msg("Sort by the memory that the function itself asked for"),
        })
    }

    pub fn sorts_total(self) -> &'static str {
        t(match self {
            Self::Time => msg("Sort by the time with everything that the function called"),
            _ => msg("Sort by the memory with everything that the function called"),
        })
    }

    pub fn share(self, percent: String, amount: String, own: String) -> String {
        match self {
            Self::Time => t!(
                "{percent} of the time, {duration}, {own}",
                percent,
                duration = amount,
                own
            ),
            Self::Often => t!(
                "{percent} of the requests, {amount}, {own}",
                percent,
                amount,
                own
            ),
            _ => t!(
                "{percent} of the memory, {amount}, {own}",
                percent,
                amount,
                own
            ),
        }
    }
}

pub fn duration(time: Duration) -> String {
    match time.as_secs_f64() {
        seconds if seconds >= 100. => t!("{seconds} s", seconds = format!("{seconds:.0}")),
        seconds if seconds >= 1. => t!("{seconds} s", seconds = format!("{seconds:.2}")),
        seconds => t!(
            "{milliseconds} ms",
            milliseconds = format!("{:.0}", seconds * 1000.)
        ),
    }
}

pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut size = bytes as f64 / 1000.;
    let mut unit = 0;
    while size >= 999.5 && unit + 1 < UNITS.len() {
        size /= 1000.;
        unit += 1;
    }
    match size {
        size if size >= 99.95 => format!("{size:.0} {}", UNITS[unit]),
        size => format!("{size:.1} {}", UNITS[unit]),
    }
}

/// 12345 as `12.3k`, because the exact one says no more.
pub fn times(count: u64) -> String {
    let short = match count {
        ..10_000 => count.to_string(),
        10_000..1_000_000 => format!("{:.1}k", count as f64 / 1e3),
        _ => format!("{:.1}M", count as f64 / 1e6),
    };
    format!("{short} ×")
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn numbers_are_short() {
        let sizes = [0, 999, 1_000, 65_536, 999_960, 5_000_000, 123_456_789_000].map(size);
        assert_eq!(
            sizes,
            [
                "0 B", "999 B", "1.0 KB", "65.5 KB", "1.0 MB", "5.0 MB", "123 GB"
            ]
        );
        assert_eq!(
            [7, 12_345, 2_500_000].map(times),
            ["7 ×", "12.3k ×", "2.5M ×"]
        );
        let times = [0.0123, 1.234, 250.].map(|it| duration(Duration::from_secs_f64(it)));
        assert_eq!(times, ["12 ms", "1.23 s", "250 s"]);
    }
}
