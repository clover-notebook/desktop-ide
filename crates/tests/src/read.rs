//! Turns what the program of some tests writes into how each test went.

use std::path::Path;
use std::time::Duration;

use clover_run::ending::Ending;
use clover_words::t;

use crate::boost::{self, Line};
use crate::ctest;
use crate::meson::{self, Meson};
use crate::xml::{self, Piece};
use crate::{Failure, Framework, Report, State};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Started(String),
    Ended(Report),
}

/// A program can write without end.
const MOST_OUTPUT: usize = 100_000;

pub struct Reader {
    form: Form,
    current: Option<Report>,
    /// GoogleTest or Boost is still explaining the last failure.
    explains: bool,
    events: Vec<Event>,
    /// What belongs to no test.
    outside: String,
}

enum Form {
    Lines(Framework),
    Xml(Box<Xml>),
    Boost(Boost),
    CTest(CTest),
    Meson(Meson),
}

#[derive(Default)]
struct CTest {
    /// The number of the test that runs.
    number: String,
    /// CTest still says how it starts it.
    introduces: bool,
}

#[derive(Default)]
struct Boost {
    /// Those that are open, from the outermost.
    suites: Vec<String>,
    /// Where the test is that runs.
    file: String,
}

#[derive(Default)]
struct Xml {
    reader: xml::Reader,
    /// The tag whose text is being read.
    inside: Option<String>,
    text: String,
    /// The tag of a check, and what failed in it, until all about it was read.
    check: Option<(String, Option<Failure>)>,
    /// Said before a check, to explain it.
    notes: Vec<String>,
}

impl Reader {
    pub fn new(framework: Framework) -> Self {
        Self {
            form: match framework {
                Framework::Catch2 | Framework::Doctest => Form::Xml(Box::default()),
                Framework::Boost => Form::Boost(Boost::default()),
                Framework::CTest => Form::CTest(CTest::default()),
                Framework::Meson => Form::Meson(Meson::default()),
                lines => Form::Lines(lines),
            },
            current: None,
            explains: false,
            events: Vec::new(),
            outside: String::new(),
        }
    }

    /// Takes a line with its end, if it has one.
    pub fn read(&mut self, line: &str) -> Vec<Event> {
        match &mut self.form {
            Form::Lines(framework) => match framework {
                Framework::GoogleTest => self.read_google(line),
                Framework::Unity => self.read_unity(line),
                _ => self.write(line),
            },
            Form::Boost(_) => self.read_boost(line),
            Form::CTest(_) => self.read_ctest(line),
            Form::Meson(_) => self.read_meson(line),
            Form::Xml(xml) => {
                for piece in xml.reader.read(line) {
                    self.read_piece(piece);
                }
            }
        }
        std::mem::take(&mut self.events)
    }

    /// After the program ended. A test that was still running is the one that failed then.
    /// Also gives what belongs to no test.
    pub fn finish(mut self, ending: &Ending) -> (Vec<Event>, String) {
        if let Form::Xml(xml) = &mut self.form {
            let rest = xml.reader.rest();
            self.write(&rest);
        }
        if ending.stopped {
            return (self.events, self.outside);
        }
        if matches!(self.form, Form::Lines(Framework::Plain)) {
            self.read_plain(ending);
        } else if let Some(mut report) = self.current.take() {
            report.failures.push(Failure {
                message: match ending.is_success() {
                    true => t("The program ended in the middle of this test.").to_owned(),
                    false => explain(ending),
                },
                ..Failure::default()
            });
            report.state = State::Failed;
            self.events.push(Event::Ended(report));
        }
        (self.events, self.outside)
    }

    /// The whole program is one test.
    fn read_plain(&mut self, ending: &Ending) {
        let output = std::mem::take(&mut self.outside);
        let mut failures = Vec::new();
        let is_fine = ending.is_success();
        if !is_fine {
            failures.extend(output.lines().filter_map(place_in));
            failures.push(Failure {
                message: explain(ending),
                ..Failure::default()
            });
        }
        self.events.push(Event::Ended(Report {
            name: String::new(),
            state: match is_fine {
                true => State::Passed,
                false => State::Failed,
            },
            time: None,
            failures,
            output,
            printed: None,
        }));
    }

    fn write(&mut self, text: &str) {
        let output = match &mut self.current {
            Some(report) => &mut report.output,
            None => &mut self.outside,
        };
        if output.len() < MOST_OUTPUT {
            output.push_str(text);
        }
    }

    fn start(&mut self, name: &str) {
        self.current = Some(Report {
            name: name.to_owned(),
            state: State::Passed,
            time: None,
            failures: Vec::new(),
            output: String::new(),
            printed: None,
        });
        self.events.push(Event::Started(name.to_owned()));
    }

    fn end(&mut self, state: State, time: Option<Duration>) {
        if let Some(mut report) = self.current.take() {
            // XML indents its tags.
            report.output.truncate(report.output.trim_end().len());
            (report.state, report.time) = (state, time);
            self.events.push(Event::Ended(report));
        }
    }

    fn read_google(&mut self, line: &str) {
        if let Some((before, name)) = line.split_once("[ RUN      ] ") {
            self.write(before);
            return self.start(name.trim());
        }
        let Some(report) = &self.current else {
            return self.write(line);
        };
        // A test can write without ending its line.
        let ends = [
            ("[       OK ] ", State::Passed),
            ("[  FAILED  ] ", State::Failed),
            ("[  SKIPPED ] ", State::Skipped),
        ];
        for (sign, state) in ends {
            if let Some((before, rest)) = line.split_once(sign)
                && rest.starts_with(&report.name)
            {
                self.write(before);
                let time = rest.rsplit_once('(').and_then(|(_, time)| {
                    let time = time.trim().strip_suffix(" ms)")?;
                    time.parse().ok().map(Duration::from_millis)
                });
                return self.end(state, time);
            }
        }
        let text = line.trim_end();
        if let Some(failure) = google_failure(text) {
            self.explains = true;
            if let Some(report) = &mut self.current {
                report.failures.push(failure);
            }
        } else if self.explains {
            // Until an empty line.
            self.explains = !text.is_empty();
            let report = self.current.as_mut();
            if let Some(failure) = report.and_then(|report| report.failures.last_mut()) {
                add_line(&mut failure.message, text);
            }
        } else {
            self.write(line);
        }
    }

    fn read_boost(&mut self, line: &str) {
        let Form::Boost(state) = &mut self.form else {
            return;
        };
        let is_running = self.current.is_some();
        match boost::read(line, is_running.then_some(state.file.as_str())) {
            Line::Suite(name) => state.suites.push(name.to_owned()),
            Line::SuiteEnds => {
                state.suites.pop();
            }
            Line::Test { file, name } => {
                state.file = file.to_owned();
                let suites = state.suites.iter().map(String::as_str);
                let name = suites.chain([name]).collect::<Vec<_>>().join("/");
                self.explains = false;
                self.start(&name);
            }
            Line::TestEnds(before, time) => {
                self.write(before);
                let report = self.current.as_ref();
                let is_fine = report.is_some_and(|report| report.failures.is_empty());
                let state = if is_fine {
                    State::Passed
                } else {
                    State::Failed
                };
                self.end(state, time);
            }
            Line::Fails(before, failure) => {
                self.write(before);
                self.explains = true;
                if let Some(report) = &mut self.current {
                    report.failures.push(failure);
                }
            }
            Line::Other => {}
            Line::Text => {
                let report = self.current.as_mut().filter(|_| self.explains);
                match report.and_then(|report| report.failures.last_mut()) {
                    // Boost doesn't say where its explanation ends.
                    Some(failure) if failure.message.len() < MOST_OUTPUT => {
                        add_line(&mut failure.message, line.trim_end());
                    }
                    _ => self.write(line),
                }
            }
        }
    }

    fn read_ctest(&mut self, line: &str) {
        let Form::CTest(state) = &mut self.form else {
            return;
        };
        let running = self.current.as_ref();
        let running = running.map(|report| (state.number.as_str(), report.name.as_str()));
        match ctest::read(line, running) {
            ctest::Line::Starts(number, name) => {
                (state.number, state.introduces) = (number.to_owned(), true);
                self.start(name);
            }
            ctest::Line::Text(text) => {
                let is_about = |about: &&str| text.starts_with(*about);
                // Variables come below their title.
                state.introduces &= text.starts_with(' ') || ctest::ABOUT.iter().any(is_about);
                if !state.introduces {
                    self.write(text);
                }
            }
            ctest::Line::Ends(state, time, why) => {
                self.explain_end(why);
                self.end(state, time);
            }
            // It says why it can't start one, for example.
            ctest::Line::Other => {
                if self.current.is_none() {
                    self.write(line);
                }
            }
        }
    }

    fn read_meson(&mut self, line: &str) {
        let Form::Meson(state) = &mut self.form else {
            return;
        };
        match state.read(line) {
            meson::Line::Starts(name) => self.start(name),
            meson::Line::Text(text) => self.write(text),
            meson::Line::Ends(state, time, why) => {
                self.explain_end(why);
                self.end(state, time);
            }
            meson::Line::Other => {
                if self.current.is_none() {
                    self.write(line);
                }
            }
        }
    }

    /// Why a test failed, after the places that it named itself.
    fn explain_end(&mut self, why: Option<String>) {
        if let Some((report, why)) = self.current.as_mut().zip(why) {
            let places = report.output.lines().filter_map(place_in);
            report.failures.extend(places);
            report.failures.push(Failure {
                message: why,
                ..Failure::default()
            });
        }
    }

    /// Such as `tests/list.c:12:test_grows:FAIL: Expected 1 Was 2`.
    fn read_unity(&mut self, line: &str) {
        let text = line.trim_end();
        let ends = [
            (":PASS", State::Passed),
            (":FAIL", State::Failed),
            (":IGNORE", State::Skipped),
        ];
        let found = ends.into_iter().find_map(|(sign, state)| {
            let (place, message) = text.split_once(sign)?;
            if !(message.is_empty() || message.starts_with([':', ' '])) {
                return None;
            }
            // From the end, because paths of Windows have a colon too.
            let mut parts = place.rsplitn(3, ':');
            let name = parts.next()?;
            let line = parts.next()?.parse().ok()?;
            let file = parts.next()?.to_owned();
            let message = message.trim_start_matches([':', ' ']).to_owned();
            Some((
                name.to_owned(),
                state,
                Failure {
                    file,
                    line,
                    message,
                },
            ))
        });
        let Some((name, state, failure)) = found else {
            return self.write(line);
        };
        self.start(&name);
        // What it wrote came before its name.
        let output = std::mem::take(&mut self.outside);
        if let Some(report) = &mut self.current {
            report.output = output;
            if state == State::Failed || !failure.message.is_empty() {
                report.failures.push(failure);
            }
        }
        self.end(state, None);
    }

    fn read_piece(&mut self, piece: Piece) {
        let Form::Xml(xml) = &mut self.form else {
            return;
        };
        match piece {
            Piece::Text(text) => {
                if xml.inside.is_some() {
                    xml.text.push_str(&text);
                } else if !text.trim().is_empty() {
                    let text = text.trim_start_matches([' ', '\n']).to_owned();
                    self.write(&text);
                }
            }
            Piece::Open(tag, mut values) => {
                let mut value = |name: &str| values.remove(name).unwrap_or_default();
                match tag.as_str() {
                    // doctest also lists those that it leaves out.
                    "TestCase" if value("skipped") != "true" => {
                        let name = value("name");
                        self.start(name.trim());
                    }
                    "Expression"
                    | "Exception"
                    | "Failure"
                    | "FatalErrorCondition"
                    | "Skip"
                    | "Message" => {
                        xml.text.clear();
                        // An exception can also come inside a check.
                        if xml.check.is_none() {
                            let is_fine =
                                value("success") == "true" || value("type").starts_with("WARN");
                            let failure = Failure {
                                file: value("filename"),
                                line: value("line").parse().unwrap_or_default(),
                                message: String::new(),
                            };
                            xml.check = Some((tag.clone(), (!is_fine).then_some(failure)));
                        }
                        xml.inside = Some(tag);
                    }
                    "Original" | "Expanded" | "Info" | "Text" => {
                        xml.text.clear();
                        xml.inside = Some(tag);
                    }
                    "OverallResult" | "OverallResultsAsserts" => {
                        // Old versions of doctest don't say it.
                        let success = value("success") + &value("test_case_success");
                        let is_skipped = !matches!(value("skips").as_str(), "" | "0");
                        let time = value("durationInSeconds") + &value("duration");
                        if let Some(report) = &mut self.current {
                            report.time = time
                                .parse()
                                .ok()
                                .and_then(|time| Duration::try_from_secs_f64(time).ok());
                            let is_fine = match success.as_str() {
                                "" => report.failures.is_empty(),
                                success => success == "true",
                            };
                            report.state = match (is_fine, is_skipped) {
                                (false, _) => State::Failed,
                                (true, true) => State::Skipped,
                                (true, false) => State::Passed,
                            };
                        }
                    }
                    _ => {}
                }
            }
            Piece::Close(tag) => {
                let text = std::mem::take(&mut xml.text);
                let text = text.trim();
                xml.inside = None;
                match tag.as_str() {
                    "TestCase" => {
                        xml.notes.clear();
                        if let Some(report) = &self.current {
                            let (state, time) = (report.state, report.time);
                            self.end(state, time);
                        }
                    }
                    "Info" => xml.notes.push(text.to_owned()),
                    _ => {
                        let Some((outer, failure)) = &mut xml.check else {
                            return;
                        };
                        if let Some(failure) = failure {
                            add_line(&mut failure.message, text);
                        }
                        if *outer != tag {
                            return;
                        }
                        let failure = xml.check.take().and_then(|(_, failure)| failure);
                        let notes = std::mem::take(&mut xml.notes);
                        // doctest says this before the exception itself.
                        let failure = failure
                            .filter(|it| !it.message.starts_with("exception thrown in subc"));
                        if let (Some(mut failure), Some(report)) = (failure, &mut self.current) {
                            for note in notes {
                                add_line(&mut failure.message, &note);
                            }
                            // Catch2 starts over for each part of a test.
                            if !report.failures.contains(&failure) {
                                report.failures.push(failure);
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Such as `list.cc:12: Failure`, or `list.cc(12): error: …` with the compiler of
/// Visual Studio. A test that is skipped says why in the same way.
fn google_failure(text: &str) -> Option<Failure> {
    if let Some(message) = text.strip_prefix("unknown file: error: ") {
        return Some(Failure {
            file: String::new(),
            line: 0,
            message: message.to_owned(),
        });
    }
    let ends = [": Failure", ": Skipped"];
    let (place, message) = match ends.iter().find_map(|end| text.strip_suffix(end)) {
        Some(place) => (place, ""),
        None => {
            let at = text.find("): error: ")?;
            (&text[..=at], &text[at + "): error: ".len()..])
        }
    };
    let (file, line) = match place.strip_suffix(')') {
        Some(place) => place.rsplit_once('(')?,
        // An exception that nothing caught is in an "unknown file".
        None => place.rsplit_once(':').unwrap_or(("", "0")),
    };
    Some(Failure {
        file: file.to_owned(),
        line: line.parse().ok()?,
        message: message.to_owned(),
    })
}

fn explain(ending: &Ending) -> String {
    match ending.reason() {
        Some(reason) => format!("{}. {reason}", ending.title()),
        None => format!("{}.", ending.title()),
    }
}

/// The place that a line names, as `assert` and many small checks write it.
fn place_in(text: &str) -> Option<Failure> {
    let failure = |file: &str, line: &str| {
        let file = file.trim();
        let is_code = Path::new(file)
            .extension()
            .is_some_and(|it| it.to_string_lossy().starts_with(['c', 'C', 'h', 'H']));
        Some(Failure {
            file: is_code.then(|| file.to_owned())?,
            line: line.parse().ok()?,
            message: text.trim().to_owned(),
        })
    };
    // On Windows and macOS: "Assertion failed: x, file list.c, line 12".
    if let Some((_, place)) = text.split_once(", file ")
        && let Some((file, line)) = place.rsplit_once(", line ")
    {
        return failure(file, line.trim_end_matches(['.', ' ']));
    }
    // Elsewhere: "program: list.c:12: main: Assertion `x' failed."
    text.match_indices(':').find_map(|(at, _)| {
        let rest = &text[at + 1..];
        let digits = rest.find(|letter: char| !letter.is_ascii_digit())?;
        rest[digits..].starts_with(':').then_some(())?;
        let file = &text[..at];
        let file = file.rsplit_once(": ").map_or(file, |(_, file)| file);
        failure(file, &rest[..digits])
    })
}

fn add_line(text: &mut String, line: &str) {
    // What was written and what it came to are often the same.
    let is_filler = line.starts_with("{Unknown expression after");
    if line.is_empty() || is_filler || text.lines().last() == Some(line) {
        return;
    }
    if !text.is_empty() {
        text.push('\n');
    }
    text.push_str(line);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(framework: Framework, text: &str, ending: &Ending) -> (Vec<Report>, String) {
        let mut reader = Reader::new(framework);
        let mut events: Vec<_> = text
            .split_inclusive('\n')
            .flat_map(|line| reader.read(line))
            .collect();
        let (last, outside) = reader.finish(ending);
        events.extend(last);
        let reports = events.into_iter().filter_map(|event| match event {
            Event::Ended(report) => Some(report),
            Event::Started(_) => None,
        });
        (reports.collect(), outside)
    }

    fn crash() -> Ending {
        Ending {
            signal: Some("Segmentation fault".into()),
            ..Ending::default()
        }
    }

    #[test]
    fn reads_what_boost_writes() {
        let text = "Running 5 test cases...\nEntering test module \"all\"\n\
            t.cpp(8): Entering test case \"grows\"\nno endt.cpp(8): Leaving test case \"grows\"; testing time: 34us\n\
            t.cpp(9): Entering test suite \"list\"\nt.cpp(10): Entering test case \"ends\"\na message\n\
            xt.cpp(14): error: in \"list/ends\": check size == 3 has failed [2 != 3]\n\
            Failure occurred in a following context:\n    a note\n\
            unknown location(0): fatal error: in \"list/ends\": std::runtime_error: broken\n\
            t.cpp(15): last checkpoint\nt.cpp(10): Leaving test case \"ends\"; testing time: 157us\n\
            t.cpp(18): Test case \"list/waits\" is skipped because disabled\n\
            t.cpp(9): Leaving test suite \"list\"; testing time: 237us\n\
            t.cpp:26: Entering test suite \"values\"\nt.cpp:26: Entering test case \"_0\"\n\
            t.cpp:26: error: in \"values/_0\": no\n";
        let (reports, _) = read(Framework::Boost, text, &crash());
        let names: Vec<_> = reports
            .iter()
            .map(|it| (it.name.as_str(), it.state))
            .collect();
        let expected = [
            ("grows", State::Passed),
            ("list/ends", State::Failed),
            ("values/_0", State::Failed),
        ];
        assert_eq!(names, expected);
        assert_eq!(reports[0].output, "no end");
        assert_eq!(reports[0].time, Some(Duration::from_micros(34)));
        assert_eq!(reports[1].output, "a message\nx");
        let [first, second] = &reports[1].failures[..] else {
            panic!("{reports:?}")
        };
        assert_eq!((first.file.as_str(), first.line), ("t.cpp", 14));
        assert!(
            first
                .message
                .starts_with("check size == 3 has failed [2 != 3]\n")
        );
        assert!(first.message.ends_with("a note"));
        assert_eq!((second.file.as_str(), second.line), ("", 0));
        assert_eq!(second.message, "std::runtime_error: broken");
        assert_eq!(reports[2].failures[0].line, 26);
        assert_eq!(reports[2].failures.len(), 2, "the crash counts too");
    }

    #[test]
    fn reads_what_googletest_writes() {
        let text = "Note: filter\n[ RUN      ] List.Grows\nhello[       OK ] List.Grows (12 ms)\n\
            [ RUN      ] List.Ends\nC:\\p\\list.cc(7): error: Expected equality of these values:\n  1\n  2\n\n\
            more\nt/list.cc:9: Failure\nExpected: (a) < (b)\n\n[  FAILED  ] List.Ends (0 ms)\n\
            [ RUN      ] List.Waits\nt/list.cc:3: Skipped\nlater\n\n[  SKIPPED ] List.Waits (0 ms)\n\
            [  FAILED  ] 1 test, listed below:\n[ RUN      ] List.Breaks\n";
        let (reports, outside) = read(Framework::GoogleTest, text, &crash());
        assert_eq!(reports.len(), 4);
        assert_eq!(reports[0].output, "hello");
        assert_eq!(reports[0].time, Some(Duration::from_millis(12)));
        let [first, second] = &reports[1].failures[..] else {
            panic!("{reports:?}")
        };
        assert_eq!((first.file.as_str(), first.line), ("C:\\p\\list.cc", 7));
        assert_eq!(
            first.message,
            "Expected equality of these values:\n  1\n  2"
        );
        assert_eq!((second.file.as_str(), second.line), ("t/list.cc", 9));
        assert_eq!(reports[1].output, "more");
        assert_eq!(reports[2].state, State::Skipped);
        assert_eq!(reports[3].state, State::Failed);
        assert!(reports[3].failures[0].message.starts_with("Crashed. "));
        assert!(outside.contains("Note") && outside.contains("listed below"));

        // As it says it when Visual Studio is used.
        let text = "[ RUN      ] List.Ends\n\
            unknown file: error: C++ exception with description \"broken\" thrown.\n\n\
            [  FAILED  ] List.Ends (0 ms)\n";
        let (reports, _) = read(Framework::GoogleTest, text, &Ending::of(Some(1), None));
        let failure = &reports[0].failures[0];
        assert_eq!((failure.file.as_str(), failure.line), ("", 0));
        assert!(failure.message.contains("\"broken\""));
    }

    #[test]
    fn reads_unity_from_the_right() {
        let text = "hi\nC:\\t\\list.c:4:grows:PASS\nlist.c:9:ends:FAIL: Expected 1 Was 2: no\n\
            list.c:12:waits:IGNORE\n3 Tests 1 Failures 1 Ignored\nFAIL\n";
        let (reports, _) = read(Framework::Unity, text, &Ending::of(Some(1), None));
        let states: Vec<_> = reports
            .iter()
            .map(|it| (it.name.as_str(), it.state))
            .collect();
        let expected = [
            ("grows", State::Passed),
            ("ends", State::Failed),
            ("waits", State::Skipped),
        ];
        assert_eq!(states, expected);
        assert_eq!(reports[0].output, "hi");
        assert_eq!(reports[1].failures[0].message, "Expected 1 Was 2: no");
        assert_eq!(reports[1].failures[0].line, 9);
    }

    #[test]
    fn finds_the_place_of_a_failed_assert() {
        let lines = [
            "words: my tests/words.c:12: main: Assertion `x == 1' failed.",
            "Assertion failed: (x == 1), function main, file my tests/words.c, line 12.",
            "Assertion failed: x == 1, file my tests/words.c, line 12",
            "my tests/words.c:12: expected 1",
        ];
        for line in lines {
            let (reports, _) = read(Framework::Plain, line, &Ending::of(Some(3), None));
            let failures = &reports[0].failures;
            assert_eq!(failures.len(), 2, "{line}");
            assert_eq!(
                (failures[0].file.as_str(), failures[0].line),
                ("my tests/words.c", 12)
            );
        }
        assert_eq!(place_in("at 12:30:11 it ended"), None);
        let (reports, _) = read(Framework::Plain, lines[0], &Ending::default());
        assert_eq!(reports[0].state, State::Passed);
    }

    #[test]
    fn reads_meson() {
        let new = "ninja: no work to do.
1/6 reef:shallow water    RUNNING       
>>> TIDE=low /b/tests/shallow 3
――――――――――――――――――― ✀  ―――――――――――――――――――
depth 6 low
1/6 reef:shallow water    OK    1.00s
―――――――――――――――――――――――――――――――――――――――――
1/6 reef:shallow water    OK              0.02s

2/6 levels - reef:level 4 RUNNING       
>>> /b/tests/shallow 4
――――――――――――――――――― ✀  ―――――――――――――――――――
―――――――――――――――――――――――――――――――――――――――――
2/6 levels - reef:level 4 EXPECTEDFAIL    0.00s   exit status 1

3/6 reef:fails            RUNNING       
>>> /b/tests/bad 'a b'
――――――――――――――――――― ✀  ―――――――――――――――――――
tests/bad.c:7: it leaks
no end―――――――――――――――――――――――――――――――――――――――――
3/6 reef:fails            FAIL            0.00s   exit status 1

4/6 reef:crashes          RUNNING       
4/6 reef:crashes          FAIL            0.00s   killed by signal 6 SIGABRT

5/6 reef:slow             RUNNING       
5/6 reef:slow             TIMEOUT         1.00s   killed by signal 15 SIGTERM

6/6 reef:skipped          RUNNING       
6/6 reef:skipped          SKIP            0.00s   exit status 77


Summary of Failures:

3/6 reef:fails            FAIL            0.00s   exit status 1
";
        // Meson 1.8 has the suites elsewhere.
        let old = new
            .replace("levels - reef:level 4", "reef:levels / level 4")
            .replace("reef:fails", "reef / fails");
        for text in [new, old.as_str()] {
            let (reports, _) = read(Framework::Meson, text, &Ending::of(Some(1), None));
            let states: Vec<_> = reports
                .iter()
                .map(|it| (it.name.as_str(), it.state))
                .collect();
            assert_eq!(
                states,
                [
                    ("shallow water", State::Passed),
                    ("level 4", State::Passed),
                    ("fails", State::Failed),
                    ("crashes", State::Failed),
                    ("slow", State::Failed),
                    ("skipped", State::Skipped),
                ]
            );
            assert_eq!(reports[0].time, Some(Duration::from_millis(20)));
            assert_eq!(
                reports[0].output,
                "depth 6 low\n1/6 reef:shallow water    OK    1.00s"
            );
            assert_eq!(reports[2].output, "tests/bad.c:7: it leaks\nno end");
            assert_eq!(reports[2].failures[0].line, 7);
            assert!(reports[3].failures[0].message.contains("assert"));
            assert!(reports[4].failures[0].message.contains("longer"));
        }
    }

    #[test]
    fn reads_ctest() {
        let text = "UpdateCTestConfiguration  from :/b/DartConfiguration.tcl
test 1
      Start  1: floats

1: Test command: /b/boat \"0\"
1: Working Directory: /b
1: Test timeout computed to be: 10000000
1: Environment variables: 
1:  A=B
1: code 0
1:   1/2 Test #1: floats ...   Passed 1.00 sec
 1/11 Test  #1: floats ...........................   Passed    0.02 sec
test 2
      Start  2: a. (deep)
2: Test command: /b/boat
2: src/boat.c:12: it leaks
 2/11 Test  #2: a. (deep) ........................***Failed  Required regular expression not found. Regex=[ok
]  0.00 sec
 2/11 Test  #2: a. (deep) ........................***Failed    0.00 sec
      Start  4: off
 4/11 Test  #4: off ..............................***Not Run (Disabled)   0.00 sec
      Start  5: crash
 5/11 Test  #5: crash ............................Subprocess aborted***Exception:   0.00 sec
      Start  6: slow
 6/11 Test  #6: slow .............................***Timeout   1.00 sec
      Start  7: ghost
Could not find executable /b/late
 7/11 Test  #7: ghost ............................***Not Run   0.00 sec

The following tests FAILED:
";
        let (reports, _) = read(Framework::CTest, text, &Ending::of(Some(8), None));
        println!("{reports:#?}");
        let states: Vec<_> = reports
            .iter()
            .map(|it| (it.name.as_str(), it.state))
            .collect();
        assert_eq!(
            states,
            [
                ("floats", State::Passed),
                ("a. (deep)", State::Failed),
                ("off", State::Skipped),
                ("crash", State::Failed),
                ("slow", State::Failed),
                ("ghost", State::Failed),
            ]
        );
        assert_eq!(reports[0].time, Some(Duration::from_millis(20)));
        let output = "code 0\n  1/2 Test #1: floats ...   Passed 1.00 sec";
        assert_eq!(reports[0].output, output);
        let first = &reports[1].failures[0];
        assert_eq!((first.file.as_str(), first.line), ("src/boat.c", 12));
        assert!(reports[3].failures[0].message.contains("assert"));
    }
}
