//! The lines that Boost.Test writes.

use std::time::Duration;

use crate::Failure;

#[derive(Debug, PartialEq, Eq)]
pub enum Line<'a> {
    Suite(&'a str),
    SuiteEnds,
    Test {
        file: &'a str,
        name: &'a str,
    },
    /// The first text is what the test wrote without ending its line.
    TestEnds(&'a str, Option<Duration>),
    Fails(&'a str, Failure),
    /// Boost talks about its own work.
    Other,
    Text,
}

/// `file` has the test that runs, if one does.
pub fn read<'a>(text: &'a str, file: Option<&str>) -> Line<'a> {
    let Some(file) = file else {
        return between_tests(text);
    };
    if let Some((before, rest)) = text.split_once(": Leaving test case \"") {
        let time = rest.rsplit_once("testing time: ").and_then(|(_, time)| {
            let time = time.trim().strip_suffix("us")?;
            time.parse().ok().map(Duration::from_micros)
        });
        return Line::TestEnds(split_at_file(before, file).0, time);
    }
    if let Some((before, rest)) = text.split_once("error: in \"")
        && let Some((_, message)) = rest.split_once("\": ")
        && let Some(before) = before.trim_end_matches("fatal ").strip_suffix(": ")
    {
        let (before, place) = split_at_file(before, file);
        let (file, line) = place_of(place).unwrap_or_default();
        return Line::Fails(
            before,
            Failure {
                file: file.to_owned(),
                line,
                message: message.trim_end().to_owned(),
            },
        );
    }
    let is_own = text.contains(": last checkpoint")
        || (text.starts_with("Test case ") && text.contains(" did not check any assertions"));
    if is_own { Line::Other } else { Line::Text }
}

fn between_tests(text: &str) -> Line<'_> {
    let name = |rest: &'_ str| rest.find('"').unwrap_or(rest.len());
    if let Some((place, rest)) = text.split_once(": Entering test case \"") {
        Line::Test {
            file: place_of(place).map_or(place, |(file, _)| file),
            name: &rest[..name(rest)],
        }
    } else if let Some((_, rest)) = text.split_once(": Entering test suite \"") {
        Line::Suite(&rest[..name(rest)])
    } else if text.contains(": Leaving test suite \"") {
        Line::SuiteEnds
    } else {
        Line::Text
    }
}

/// What a test wrote, and the place that Boost wrote behind it.
fn split_at_file<'a>(text: &'a str, file: &str) -> (&'a str, &'a str) {
    let own = ["unknown location(0)", "unknown location:0"];
    let nowhere = own.iter().find_map(|words| text.rfind(words));
    // A failure can also be in another file. Then nothing tells where its name starts.
    let at = nowhere.or_else(|| text.rfind(file).filter(|_| !file.is_empty()));
    text.split_at(at.unwrap_or(0))
}

/// Such as `list.cpp(12)`, or `list.cpp:12` on a Mac.
fn place_of(text: &str) -> Option<(&str, u32)> {
    let (file, line) = match text.strip_suffix(')') {
        Some(text) => text.rsplit_once('(')?,
        None => text.rsplit_once(':')?,
    };
    let line = line.parse().ok()?;
    // What was thrown has no place.
    Some(if line == 0 { ("", 0) } else { (file, line) })
}
