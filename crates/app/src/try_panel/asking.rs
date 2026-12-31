//! Asks the program for the answer with the values in the fields, and for a curve.

use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use clover_tryout::{Answer, End, Given, Result, Session};

use super::axis::Range;
use super::words::words;

/// A function that needs longer for one answer isn't asked for a curve.
const TIME: Duration = Duration::from_secs(3);
/// The answer waits for the curve, so a slow function gets a part of it.
const TIME_OF_CURVE: Duration = Duration::from_millis(700);
/// A crash leaves a gap in the curve. After this many, nobody asks further.
const MOST_CRASHES: usize = 8;
/// More rows than this are a curve again.
const MOST_ROWS: usize = 8;

/// A program that was built for one function.
#[derive(Clone)]
pub struct Ready {
    pub start: Arc<dyn Fn() -> Command + Send + Sync>,
    /// Where it runs, so that it writes nothing into the project.
    pub folder: PathBuf,
}

/// The values along a curve.
#[derive(Clone, Debug)]
pub struct Along {
    pub field: usize,
    /// It can go on after the last value.
    pub range: Range,
    pub values: Vec<f64>,
    pub is_real: bool,
    /// Someone chose the step, so each value counts.
    pub has_step: bool,
}

#[derive(Clone, Debug)]
pub struct Curve {
    /// Which field changes along it.
    pub field: usize,
    pub low: f64,
    pub high: f64,
    pub has_step: bool,
    pub is_real: bool,
    /// What the function answers for each value. Nothing where it crashed.
    pub points: Vec<(f64, Option<f64>)>,
    /// Which part of a structure it shows. Empty for a number.
    pub part: String,
    /// For true and false and the names of an enum: what each has as its number. There is
    /// nothing between two of them.
    pub rows: Vec<(f64, String)>,
}

#[derive(Clone, Default)]
pub struct Shown {
    /// What was asked. While someone drags, the fields are ahead of it.
    pub given: Vec<Given>,
    pub answer: Option<std::result::Result<Answer, End>>,
    pub curve: Option<Curve>,
}

/// The curve has a program of its own. A function that counts its calls would answer
/// something else after each curve.
#[derive(Default)]
pub struct Sessions {
    answer: Option<Session>,
    curve: Option<Session>,
}

pub struct Question {
    pub ready: Ready,
    pub sessions: Arc<Mutex<Sessions>>,
    pub given: Vec<Given>,
    pub along: Option<Along>,
    /// The part of the answer that someone chose for the curve.
    pub part: Option<String>,
}

/// The part of an answer that a curve can show: the chosen one or the first number.
pub fn drawn<'a>(result: &'a Result, part: Option<&str>) -> Option<(String, &'a Result)> {
    let mut parts = result.parts();
    parts.retain(|(_, value)| value.number().is_some());
    let chosen = parts
        .iter()
        .position(|(name, _)| Some(name.as_str()) == part);
    let at = chosen.unwrap_or(0);
    (at < parts.len()).then(|| parts.swap_remove(at))
}

fn ask(
    ready: &Ready,
    slot: &mut Option<Session>,
    calls: &[Vec<Given>],
    time: Duration,
) -> (Vec<Answer>, End) {
    if slot.is_none() {
        let start = || Session::start((ready.start)(), &ready.folder);
        // Linux refuses a file that was only just written now and then.
        let started = start().or_else(|_| {
            std::thread::sleep(Duration::from_millis(60));
            start()
        });
        *slot = started.ok();
    }
    let Some(running) = slot.as_mut() else {
        return (Vec::new(), End::Crashed);
    };
    let (answers, end) = running.ask(calls, time);
    if end != End::Done {
        *slot = None;
    }
    (answers, end)
}

impl Question {
    pub fn ask(self) -> Shown {
        let mut sessions = self.sessions.lock().unwrap_or_else(|it| it.into_inner());
        let sessions = &mut *sessions;
        let one = std::slice::from_ref(&self.given);
        let (mut answers, end) = ask(&self.ready, &mut sessions.answer, one, TIME);
        let answer = match answers.pop() {
            Some(answer) => Ok(answer),
            None => Err(end),
        };
        let can_be_drawn = match &answer {
            // One that threw this time may answer for other values.
            Ok(Answer {
                result: Result::Threw(_) | Result::NullPointer | Result::Missing,
                ..
            }) => true,
            Ok(answer) => drawn(&answer.result, None).is_some(),
            Err(end) => *end != End::Late,
        };
        let along = self.along.as_ref().filter(|_| can_be_drawn);
        let curve = along.and_then(|along| self.curve(along, &mut sessions.curve));
        Shown {
            given: self.given,
            answer: Some(answer),
            curve,
        }
    }

    fn curve(&self, along: &Along, session: &mut Option<Session>) -> Option<Curve> {
        let calls: Vec<_> = along
            .values
            .iter()
            .map(|value| {
                let mut given = self.given.clone();
                given[along.field] = Given::Number(words(*value, along.is_real));
                given
            })
            .collect();
        let mut results: Vec<Option<Result>> = Vec::new();
        let mut crashes = 0;
        while results.len() < calls.len() {
            let rest = &calls[results.len()..];
            let (answers, end) = ask(&self.ready, session, rest, TIME_OF_CURVE);
            results.extend(answers.into_iter().map(|answer| Some(answer.result)));
            match end {
                End::Done => {}
                End::Crashed | End::Exited(_) if crashes < MOST_CRASHES => {
                    crashes += 1;
                    results.push(None);
                }
                _ => results.resize(calls.len(), None),
            }
        }
        curve_of(along, &results, self.part.as_deref())
    }
}

fn curve_of(along: &Along, results: &[Option<Result>], part: Option<&str>) -> Option<Curve> {
    // The same part everywhere, also where the first answers have none.
    let mut all = results.iter().flatten();
    let part = all.find_map(|result| drawn(result, part))?.0;
    let values: Vec<_> = results
        .iter()
        .map(|result| {
            let found = drawn(result.as_ref()?, Some(&part))?;
            (found.0 == part).then_some(found.1)
        })
        .collect();
    let rows = rows_of(&values);
    let numbers = values.iter().map(|value| value.and_then(|it| it.number()));
    Some(Curve {
        field: along.field,
        low: along.range.low,
        high: along.range.high,
        has_step: along.has_step,
        is_real: along.is_real,
        points: along.values.iter().copied().zip(numbers).collect(),
        part,
        rows,
    })
}

/// Nothing if the answers are numbers.
fn rows_of(values: &[Option<&Result>]) -> Vec<(f64, String)> {
    let mut rows = Vec::new();
    let mut has_names = false;
    for value in values.iter().flatten() {
        let row = match value {
            Result::Truth(_) => return vec![(0., "false".into()), (1., "true".into())],
            Result::Name(name, number) => {
                has_names = true;
                (*number as f64, name.clone())
            }
            // One between the others that has no name.
            value => match value.number() {
                Some(number) => (number, number.to_string()),
                None => continue,
            },
        };
        if !rows.contains(&row) {
            rows.push(row);
        }
        if rows.len() > MOST_ROWS {
            return Vec::new();
        }
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    if has_names { rows } else { Vec::new() }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn point(x: f64, is_in: bool) -> Option<Result> {
        Some(Result::Structure(vec![
            ("name".into(), Result::Text("a".into())),
            ("x".into(), Result::Real(x)),
            ("in".into(), Result::Truth(is_in)),
        ]))
    }

    fn along(count: usize) -> Along {
        Along {
            field: 0,
            range: Range {
                low: 0.,
                high: count as f64,
            },
            values: (0..count).map(|it| it as f64).collect(),
            is_real: false,
            has_step: false,
        }
    }

    #[test]
    fn draws_the_chosen_part_of_a_structure() {
        let results = [None, point(1.5, true), point(2., false)];
        let of = |part| curve_of(&along(3), &results, part).unwrap();
        let first = of(None);
        assert_eq!((first.part.as_str(), first.rows.len()), ("x", 0));
        let answers: Vec<_> = first.points.iter().map(|it| it.1).collect();
        assert_eq!(answers, [None, Some(1.5), Some(2.)]);
        let second = of(Some("in"));
        assert_eq!(second.rows[1], (1., "true".into()));
        assert_eq!(second.points[1], (1., Some(1.)));
        // It was a part of what the function gave before.
        assert_eq!(of(Some("gone")).part, "x");
        assert!(curve_of(&along(1), &[Some(Result::Nothing)], None).is_none());
    }

    #[test]
    fn names_have_rows() {
        let name = |name: &str, value| Some(Result::Name(name.into(), value));
        let results = [name("red", 5), name("blue", 1), name("red", 5)];
        let curve = curve_of(&along(3), &results, None).unwrap();
        assert_eq!(curve.rows, [(1., "blue".into()), (5., "red".into())]);
        let many: Vec<_> = (0..30).map(|it| name(&it.to_string(), it)).collect();
        assert!(curve_of(&along(30), &many, None).unwrap().rows.is_empty());
    }
}
