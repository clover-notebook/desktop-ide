//! The lines that Meson writes around what the tests write themselves.

use clover_words::t;
use std::time::Duration;

use crate::State;

pub enum Line<'a> {
    /// With its name.
    Starts(&'a str),
    /// What a test wrote.
    Text(&'a str),
    Ends(State, Option<Duration>, Option<String>),
    Other,
}

/// What a line of signs around the output is made of.
const SIGN: char = '―';

/// Where Meson is in a test.
#[derive(Default)]
pub struct Meson {
    /// Such as "2/8 levels - boats:deep".
    label: String,
    is_running: bool,
    /// Between the two lines of signs.
    is_output: bool,
}

impl Meson {
    pub fn read<'a>(&mut self, line: &'a str) -> Line<'a> {
        let text = line.trim_end();
        if self.is_output {
            // It follows directly if the output has no end of line.
            let own = text.trim_end_matches(SIGN);
            let signs = (text.len() - own.len()) / SIGN.len_utf8();
            if signs < 10 {
                return Line::Text(line);
            }
            self.is_output = false;
            return if own.is_empty() {
                Line::Other
            } else {
                Line::Text(own)
            };
        }
        if !self.is_running {
            let Some(label) = text.strip_suffix("RUNNING").map(str::trim_end) else {
                return Line::Other;
            };
            let Some(name) = name_in(label) else {
                return Line::Other;
            };
            self.label = label.to_owned();
            self.is_running = true;
            return Line::Starts(name);
        }
        if text.starts_with(SIGN) && text.ends_with(SIGN) {
            self.is_output = true;
            return Line::Other;
        }
        let end = text.strip_prefix(self.label.as_str()).map(str::trim_start);
        match end.and_then(end_of) {
            Some(end) => {
                self.is_running = false;
                end
            }
            None => Line::Other,
        }
    }
}

/// Names have no colon. Meson 1.8 writes the project and the suites as in
/// "boats:levels / deep", and 1.13 as in "levels - boats:deep".
fn name_in(label: &str) -> Option<&str> {
    let (count, rest) = label.trim_start().split_once(' ')?;
    let (at, all) = count.split_once('/')?;
    if [at, all]
        .iter()
        .any(|number| number.parse::<u32>().is_err())
    {
        return None;
    }
    let rest = rest.trim_start();
    if let Some((_, name)) = rest.split_once(" / ") {
        return Some(name);
    }
    Some(rest.split_once(':').map_or(rest, |(_, name)| name))
}

/// Such as `FAIL            0.00s   killed by signal 6 SIGABRT`.
fn end_of<'a>(text: &str) -> Option<Line<'a>> {
    let (word, rest) = text.split_once(' ').unwrap_or((text, ""));
    let rest = rest.trim();
    let (time, more) = rest.split_once(' ').unwrap_or((rest, ""));
    let more = more.trim();
    let time = time.strip_suffix('s').and_then(|time| time.parse().ok());
    let time = time.and_then(|time| Duration::try_from_secs_f64(time).ok());
    let (state, why) = match word {
        "OK" | "EXPECTEDFAIL" => (State::Passed, None),
        "SKIP" | "IGNORED" => (State::Skipped, None),
        "UNEXPECTEDPASS" => (
            State::Failed,
            Some(t("It should fail, as the project says, but it passed.").to_owned()),
        ),
        "TIMEOUT" => (
            State::Failed,
            Some(t("It took longer than the project allows.").to_owned()),
        ),
        "INTERRUPT" => (State::Failed, Some(t("It was stopped.").to_owned())),
        "FAIL" | "ERROR" => (State::Failed, Some(explain(more))),
        _ => return None,
    };
    Some(Line::Ends(state, time, why))
}

fn explain(more: &str) -> String {
    let more = more.trim_matches(['(', ')']);
    let memory = t("The program crashed: it used memory that isn't its own.");
    if let Some(signal) = more.strip_prefix("killed by signal ") {
        return match signal.split(' ').nth(1).unwrap_or_default() {
            "SIGABRT" => t("The program stopped itself, for example because of an assert.").into(),
            "SIGSEGV" | "SIGBUS" => memory.into(),
            "SIGFPE" => t("The program crashed: it calculated something impossible, such as a division by zero.").into(),
            _ => t!("The program crashed: {signal}", signal),
        };
    }
    match more.strip_prefix("exit status ") {
        // How Windows says it.
        Some("3221225477") => memory.into(),
        Some(code) => t!("The program ended with {code} instead of 0.", code),
        None if more.is_empty() => t("It didn't end as the project expects.").into(),
        None => more.to_owned(),
    }
}
