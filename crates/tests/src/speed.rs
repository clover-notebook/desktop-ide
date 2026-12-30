//! How long a program takes. It starts many times, because no two runs are equal, and a
//! single one says little.

use std::cmp::Ordering;
use std::io;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic;
use std::thread;
use std::time::{Duration, Instant};

use clover_run::ending::Ending;
use clover_words::t;

use crate::inputs::Case;
use crate::run::{Launch, Running, prepared, signal};

/// People wait this long gladly, and quick programs run often enough in it.
const USUAL: Duration = Duration::from_secs(3);
/// A slow program has to do with fewer rounds.
const LONGEST: Duration = Duration::from_secs(30);
const FEWEST: usize = 10;
const FEWEST_SLOW: usize = 3;
const MOST: usize = 500;

/// Smaller differences can come from anything.
const NOTICEABLE: f64 = 0.02;

pub enum Told {
    /// One round, with all inputs.
    Round(Duration),
    Ended,
    Failed(String),
}

/// How the program gets what it needs, once for each input.
pub enum Inputs {
    /// What the project says, or nothing.
    One(Option<PathBuf>),
    Cases(Vec<Case>),
}

impl Running {
    /// Starts the program again and again until its speed is known.
    pub fn start_measuring(
        launch: Launch,
        inputs: Inputs,
        tell: impl Fn(Told) + Send + 'static,
    ) -> Self {
        let running = Self::new();
        let stop = running.stop.clone();
        thread::spawn(move || {
            let is_stopped = || stop.load(atomic::Ordering::Acquire);
            let mut spent = Duration::ZERO;
            let mut rounds = 0;
            // The first one also reads the program from the disk, so it doesn't count.
            let mut is_first = true;
            loop {
                let time = match round(&launch, &inputs, &is_stopped) {
                    Ok(Some(time)) => time,
                    Ok(None) => return,
                    Err(problem) => return tell(Told::Failed(problem)),
                };
                spent += time;
                if is_first && spent < USUAL {
                    is_first = false;
                    continue;
                }
                is_first = false;
                rounds += 1;
                tell(Told::Round(time));
                if is_enough(rounds, spent) {
                    return tell(Told::Ended);
                }
            }
        });
        running
    }
}

fn is_enough(rounds: usize, spent: Duration) -> bool {
    rounds >= MOST
        || (rounds >= FEWEST && spent >= USUAL)
        || (rounds >= FEWEST_SLOW && spent >= LONGEST)
}

/// Runs the program with every input once. Nothing comes back if someone stopped it.
fn round(
    launch: &Launch,
    inputs: &Inputs,
    is_stopped: &impl Fn() -> bool,
) -> Result<Option<Duration>, String> {
    let once = |file: Option<PathBuf>, case: Option<&Case>| {
        let failed = |error: io::Error| t!("The program can't start: {error}", error);
        let mut command = prepared(launch);
        command
            .args(case.iter().flat_map(|case| &case.arguments))
            .stdin(match file.and_then(|file| std::fs::File::open(file).ok()) {
                Some(file) => Stdio::from(file),
                None => Stdio::null(),
            })
            // Showing it would take longer than the program itself.
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let started = Instant::now();
        let mut child = command.spawn().map_err(failed)?;
        let status = loop {
            if let Some(status) = child.try_wait().map_err(failed)? {
                break status;
            }
            if is_stopped() {
                let _ = child.kill();
                let _ = child.wait();
                return Ok(None);
            }
            // Waiting costs at most a two hundredth of what it measures.
            let pause = started.elapsed() / 200;
            thread::sleep(pause.clamp(Duration::from_micros(20), Duration::from_millis(5)));
        };
        let time = started.elapsed();
        let ending = Ending::of(status.code(), signal(&launch.program, status));
        if ending.is_success() {
            return Ok(Some(time));
        }
        let title = ending.title();
        Err(match case {
            Some(case) => t!(
                "{title}, with the input “{name}”. Only a program that ends well can be measured.",
                title,
                name = case.name
            ),
            None => t!(
                "{title}. Only a program that ends well can be measured.",
                title
            ),
        })
    };
    let cases = match inputs {
        Inputs::One(file) => return once(file.clone(), None),
        Inputs::Cases(cases) => cases,
    };
    let mut all = Duration::ZERO;
    for case in cases {
        let file = crate::inputs::input_of(&case.folder, &case.name);
        match once(Some(file), Some(case))? {
            Some(time) => all += time,
            None => return Ok(None),
        }
    }
    Ok(Some(all))
}

/// How long the rounds of a program took.
#[derive(Clone, Debug, PartialEq)]
pub struct Speed {
    /// In seconds, the shortest first.
    times: Vec<f64>,
}

impl Speed {
    /// Nothing without at least one time.
    pub fn of(times: &[Duration]) -> Option<Self> {
        let mut times: Vec<_> = times.iter().map(Duration::as_secs_f64).collect();
        times.sort_by(f64::total_cmp);
        (!times.is_empty()).then_some(Self { times })
    }

    pub fn rounds(&self) -> usize {
        self.times.len()
    }

    /// The one in the middle. Unlike the average, it doesn't care about the few rounds in
    /// which the computer did something else.
    pub fn usual(&self) -> f64 {
        middle(&self.times)
    }

    pub fn shortest(&self) -> f64 {
        self.times[0]
    }

    pub fn longest(&self) -> f64 {
        self.times[self.times.len() - 1]
    }

    /// Where the middle half of all rounds lies.
    pub fn half(&self) -> (f64, f64) {
        let last = self.times.len() - 1;
        (self.times[last / 4], self.times[last - last / 4])
    }

    /// How far the true middle can be from the one that was found.
    fn doubt(&self) -> f64 {
        let usual = self.usual();
        let mut away: Vec<_> = self.times.iter().map(|time| (time - usual).abs()).collect();
        away.sort_by(f64::total_cmp);
        // These two factors make a standard error of the median from the usual distance.
        1.4826 * middle(&away) * 1.2533 / (self.times.len() as f64).sqrt()
    }

    /// Whether this is less, more or the same as `before`, and how many times.
    pub fn compared(&self, before: &Self) -> (Ordering, f64) {
        let (now, then) = (self.usual(), before.usual());
        let doubt = 3. * self.doubt().hypot(before.doubt());
        let is_same = (now - then).abs() <= doubt.max(NOTICEABLE * then);
        let (order, times) = match now < then {
            true => (Ordering::Less, then / now),
            false => (Ordering::Greater, now / then),
        };
        match is_same || !times.is_finite() {
            true => (Ordering::Equal, 1.),
            false => (order, times),
        }
    }
}

/// Such as "850 µs", "12.4 ms" or "1.25 s".
pub fn in_words(seconds: f64) -> String {
    let (amount, unit) = match seconds {
        ..0.001 => (seconds * 1e6, "µs"),
        ..1. => (seconds * 1e3, "ms"),
        _ => (seconds, "s"),
    };
    let digits = match amount {
        ..10. => 2,
        ..100. => 1,
        _ => 0,
    };
    format!("{amount:.digits$} {unit}")
}

fn middle(sorted: &[f64]) -> f64 {
    let half = sorted.len() / 2;
    match sorted.len() % 2 {
        1 => sorted[half],
        _ => f64::midpoint(sorted[half - 1], sorted[half]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn speed(millis: &[f64]) -> Speed {
        let times = millis
            .iter()
            .map(|millis| Duration::from_secs_f64(millis / 1000.));
        Speed::of(&times.collect::<Vec<_>>()).unwrap()
    }

    #[test]
    fn slow_rounds_dont_change_what_is_usual() {
        let calm = speed(&[10., 10.1, 9.9, 10., 10.2]);
        let disturbed = speed(&[10., 10.1, 95., 10., 10.2]);
        assert!((calm.usual() - disturbed.usual()).abs() < 0.0002);
        assert_eq!(calm.compared(&disturbed).0, Ordering::Equal);
        assert!((disturbed.longest() - 0.095).abs() < 1e-9);
        assert_eq!(Speed::of(&[]), None);
    }

    #[test]
    fn tells_faster_from_slower() {
        let slow = speed(&[20., 20.2, 19.8, 20., 20.1, 19.9]);
        let fast = speed(&[10., 10.1, 9.9, 10., 10.1, 9.9]);
        let (order, times) = fast.compared(&slow);
        assert_eq!(order, Ordering::Less);
        assert!((times - 2.).abs() < 0.05);
        assert_eq!(slow.compared(&fast).0, Ordering::Greater);
        // One percent is nothing that anyone should act on.
        let near = speed(&[10.1, 10.2, 10., 10.1, 10.2, 10.]);
        assert_eq!(near.compared(&fast).0, Ordering::Equal);
        // Nor is more, when the rounds differ that much among themselves.
        let one = speed(&[8., 12., 9., 11., 10., 14.]);
        let other = speed(&[9., 13., 10., 12., 11., 15.]);
        assert_eq!(one.compared(&other).0, Ordering::Equal);
    }

    #[test]
    fn writes_times_with_three_digits() {
        assert_eq!(in_words(0.00085), "850 µs");
        assert_eq!(in_words(0.01244), "12.4 ms");
        assert_eq!(in_words(0.0034), "3.40 ms");
        assert_eq!(in_words(0.25), "250 ms");
        assert_eq!(in_words(1.254), "1.25 s");
    }

    #[test]
    fn slow_programs_run_less_often() {
        let seconds = Duration::from_secs;
        assert!(!is_enough(9, seconds(3)));
        assert!(is_enough(10, seconds(3)));
        assert!(is_enough(3, seconds(30)));
        assert!(!is_enough(2, seconds(40)));
        assert!(is_enough(MOST, seconds(1)));
    }

    #[cfg(unix)]
    fn measure(script: &str) -> Vec<Told> {
        let launch = Launch {
            program: "sh".into(),
            arguments: vec!["-c".into(), script.into()],
            folder: std::env::temp_dir(),
            environment: Vec::new(),
            search: Vec::new(),
        };
        let (sender, told) = std::sync::mpsc::channel();
        let _running = Running::start_measuring(launch, Inputs::One(None), move |it| {
            let _ = sender.send(it);
        });
        told.iter().collect()
    }

    #[cfg(unix)]
    #[test]
    fn measures_a_real_program() {
        let told = measure("sleep 0.2");
        let times: Vec<_> = told
            .iter()
            .filter_map(|told| match told {
                Told::Round(time) => Some(*time),
                _ => None,
            })
            .collect();
        assert!(matches!(told.last(), Some(Told::Ended)));
        assert!(times.len() >= FEWEST);
        // A busy computer can only make it slower.
        assert!(Speed::of(&times).unwrap().shortest() >= 0.2);
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_fails_isnt_measured() {
        let told = measure("exit 3");
        assert_eq!(told.len(), 1);
        assert!(matches!(told[0], Told::Failed(_)));
    }
}
