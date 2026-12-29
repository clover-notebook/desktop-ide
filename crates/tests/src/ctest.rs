//! The lines that CTest writes around what the tests write themselves.

use clover_words::t;
use std::time::Duration;

use crate::State;

pub enum Line<'a> {
    /// With its number, which starts the lines that it writes.
    Starts(&'a str, &'a str),
    /// What a test wrote.
    Text(&'a str),
    Ends(State, Option<Duration>, Option<String>),
    Other,
}

/// What CTest says about a test before it starts.
pub const ABOUT: &[&str] = &[
    "Test command:",
    "Working Directory:",
    "Test timeout computed to be:",
    "Environment variables:",
];

/// `running` is the number and the name of the test that runs.
pub fn read<'a>(line: &'a str, running: Option<(&str, &str)>) -> Line<'a> {
    let text = line.trim();
    if let Some((number, name)) = running {
        let own = line
            .strip_prefix(number)
            .and_then(|it| it.strip_prefix(':'));
        if let Some(own) = own {
            return Line::Text(own.strip_prefix(' ').unwrap_or(own));
        }
        return end_of(text, number, name).unwrap_or(Line::Other);
    }
    let start = text.strip_prefix("Start ").map(str::trim_start);
    match start.and_then(|start| start.split_once(": ")) {
        Some((number, name)) if number.parse::<u32>().is_ok() => Line::Starts(number, name),
        _ => Line::Other,
    }
}

/// Such as `1/3 Test #1: floats ......***Failed    0.01 sec`.
fn end_of<'a>(text: &str, number: &str, name: &str) -> Option<Line<'a>> {
    let (_, rest) = text.split_once(" Test ")?;
    let rest = rest.trim_start().strip_prefix('#')?;
    let rest = rest.strip_prefix(number)?.strip_prefix(": ")?;
    let rest = rest.strip_prefix(name)?.trim_start_matches([' ', '.']);
    let timed = rest.strip_suffix(" sec").and_then(|it| it.rsplit_once(' '));
    let (words, time) = match timed {
        Some((words, time)) => (words.trim(), time.parse().ok()),
        None => (rest, None),
    };
    let (state, why) = meaning(words);
    let time = time.and_then(|time| Duration::try_from_secs_f64(time).ok());
    Some(Line::Ends(state, time, why))
}

fn meaning(words: &str) -> (State, Option<String>) {
    let (before, sign) = words.split_once("***").unwrap_or(("", words));
    let why = match sign {
        "Passed" => return (State::Passed, None),
        "Skipped" | "Not Run (Disabled)" => return (State::Skipped, None),
        "Timeout" => t("It took longer than the project allows.").to_owned(),
        "Not Run" => t("CTest couldn't start it. Its program isn't there, or another test that has to go first failed.").to_owned(),
        _ if before == "Subprocess aborted" => {
            t("The program stopped itself, for example because of an assert.").to_owned()
        }
        _ => match (sign.strip_prefix("Exception:"), sign.strip_prefix("Failed")) {
            (Some(what), _) => match what.trim() {
                "SegFault" => t("The program crashed: it used memory that isn't its own.").to_owned(),
                "Numerical" => {
                    t("The program crashed: it calculated something impossible, such as a division by zero.").to_owned()
                }
                what => t!("The program crashed: {what}", what),
            },
            (_, Some("")) => t("It didn't end as the project expects.").to_owned(),
            (_, Some(more)) => more.trim().to_owned(),
            _ => sign.to_owned(),
        },
    };
    (State::Failed, Some(why))
}
