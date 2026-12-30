//! Tests of a project: where they are, how to run some of them, and what they say.
//! Nothing here builds a program. See `workbench/testing.rs` in the app.

use clover_words::t;
use std::time::Duration;

mod boost;
mod ctest;
pub mod find;
pub mod inputs;
mod meson;
pub mod place;
pub mod read;
pub mod run;
pub mod speed;
mod words;
pub mod write;
mod xml;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Framework {
    GoogleTest,
    Catch2,
    Doctest,
    Boost,
    Unity,
    /// Whatever a project of CMake lists. CTest starts the programs.
    CTest,
    /// Whatever a project of Meson lists. Meson starts the programs.
    Meson,
    /// Inputs for a program, and what it has to print for each.
    Inputs,
    /// A program that ends with 0 if everything was as expected.
    Plain,
}

impl Framework {
    pub fn name(self) -> &'static str {
        match self {
            Self::GoogleTest => "GoogleTest",
            Self::Catch2 => "Catch2",
            Self::Doctest => "doctest",
            Self::Boost => "Boost.Test",
            Self::Unity => "Unity",
            Self::CTest => "CTest",
            Self::Meson => "Meson",
            Self::Inputs => t("Inputs"),
            Self::Plain => t("Program"),
        }
    }

    /// The project lists its tests, and the tool that builds it starts them.
    pub fn is_listed(self) -> bool {
        matches!(self, Self::CTest | Self::Meson)
    }

    /// Its programs can run only some of their tests.
    pub fn can_choose(self) -> bool {
        !matches!(self, Self::Unity | Self::Plain)
    }

    /// What makes a program write its results so that `read` understands them.
    /// Without `chosen`, all tests run.
    pub fn arguments(self, chosen: Option<&[&Test]>) -> Vec<String> {
        let mut arguments: Vec<String> = match self {
            Self::GoogleTest => vec!["--gtest_color=no".into()],
            // As in the file, not in another order each time.
            Self::Catch2 => ["-r", "xml", "-d", "yes", "--order", "decl"]
                .map(String::from)
                .into(),
            Self::Doctest => vec!["-r=xml".into(), "-d=true".into()],
            // In lines, because its XML is one long line that comes at the end.
            Self::Boost => [
                "--log_level=test_suite",
                "--report_level=no",
                "--color_output=no",
            ]
            .map(String::from)
            .into(),
            // With all that they write, one after the other.
            Self::CTest => ["-V", "-j", "1"].map(String::from).into(),
            Self::Meson => ["test", "--no-rebuild", "--verbose", "--num-processes", "1"]
                .map(String::from)
                .into(),
            Self::Unity | Self::Inputs | Self::Plain => return Vec::new(),
        };
        if self == Self::Meson {
            let names = chosen.iter().flat_map(|chosen| chosen.iter());
            let names: Vec<_> = names.map(|test| test.pattern(self)).collect();
            // As below, Windows takes only so many.
            if names.iter().map(|name| name.len() + 3).sum::<usize>() < 30_000 {
                arguments.extend(names);
            }
            return arguments;
        }
        if let Some(filter) = chosen.and_then(|chosen| self.filter(chosen)) {
            if self == Self::CTest {
                arguments.push("-R".into());
            }
            arguments.push(filter);
        }
        arguments
    }

    /// The argument for a program that someone looks at, such as in the debugger.
    pub fn filter(self, chosen: &[&Test]) -> Option<String> {
        let names: Vec<_> = chosen.iter().map(|test| test.pattern(self)).collect();
        let filter = match self {
            Self::GoogleTest => format!("--gtest_filter={}", names.join(":")),
            Self::Catch2 => names.join(","),
            Self::Doctest => format!("-tc={}", names.join(",")),
            Self::Boost => format!("--run_test={}", names.join(":")),
            Self::CTest => format!("^({})$", names.join("|")),
            Self::Meson | Self::Unity | Self::Inputs | Self::Plain => return None,
        };
        // Windows takes at most 32,767 letters. Then all of them run.
        (filter.len() < 30_000).then_some(filter)
    }
}

/// How the names that a program reports come from the one in the code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Single,
    /// Once for each value.
    Values,
    /// Once for each type.
    Types,
}

/// A test as it is written in the code.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Test {
    pub suite: Option<String>,
    pub name: String,
    pub kind: Kind,
    /// Counted from 1.
    pub line: u32,
}

impl Test {
    /// With its suite, as its program says it.
    pub fn full_name(&self) -> String {
        match &self.suite {
            Some(suite) => format!("{suite}.{}", self.name),
            None => self.name.clone(),
        }
    }

    /// Whether a program means this test, or one that it made of it.
    pub fn is_called(&self, reported: &str) -> bool {
        let reported = reported.trim();
        let Some(suite) = &self.suite else {
            let rest = reported.strip_prefix(self.name.as_str());
            return match self.kind {
                Kind::Single => rest == Some(""),
                // Boost makes a suite of it.
                Kind::Values => rest.is_some_and(|rest| rest.starts_with("/_")),
                // Catch2 writes "name - int" and doctest "name<int>".
                _ => rest.is_some_and(|rest| rest.starts_with(" - ") || rest.starts_with('<')),
            };
        };
        match self.kind {
            Kind::Single => reported == self.full_name(),
            Kind::Values => {
                let name = self.full_name() + "/";
                reported.starts_with(&name) || reported.contains(&format!("/{name}"))
            }
            Kind::Types => reported.split_once('.').is_some_and(|(place, name)| {
                let start = format!("{suite}/");
                name == self.name
                    && (place.starts_with(&start) || place.contains(&format!("/{start}")))
            }),
        }
    }

    fn pattern(&self, framework: Framework) -> String {
        let escaped = |special: &[char]| {
            let mut name = String::new();
            for letter in self.name.chars() {
                if special.contains(&letter) {
                    name.push('\\');
                }
                name.push(letter);
            }
            name
        };
        let suite = self.suite.as_deref().unwrap_or_default();
        match (framework, self.kind) {
            (Framework::Catch2, kind) => {
                let name = escaped(&['\\', '"', ',', '[', ']', '*']);
                match kind {
                    Kind::Single => format!("\"{name}\""),
                    _ => format!("\"{name} - *\""),
                }
            }
            (Framework::Doctest, kind) => {
                let name = escaped(&['\\', ',']);
                // It puts spaces before the names of scenarios.
                let start = if name.starts_with("Scenario") {
                    "*"
                } else {
                    ""
                };
                match kind {
                    Kind::Single => format!("{start}{name}"),
                    _ => format!("{name}<*"),
                }
            }
            (Framework::CTest, _) => {
                escaped(&['\\', '^', '$', '.', '[', ']', '|', '(', ')', '*', '+', '?'])
            }
            // Signs with a meaning lose it in a set of one.
            (Framework::Meson, _) => self
                .name
                .chars()
                .map(|letter| match letter {
                    '*' | '?' | '[' => format!("[{letter}]"),
                    _ => letter.to_string(),
                })
                .collect(),
            (Framework::Boost, Kind::Types) => format!("{}<*", self.name),
            (Framework::Boost, _) => self.name.clone(),
            (_, Kind::Single) => self.full_name(),
            (_, Kind::Values) => format!("*{}/*", self.full_name()),
            (_, Kind::Types) => format!("*{suite}/*.{}", self.name),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Passed,
    Failed,
    Skipped,
}

/// Something that wasn't as expected.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Failure {
    /// As the compiler was given it, so it can be a part of a path. Empty if nobody knows.
    pub file: String,
    pub line: u32,
    pub message: String,
}

/// How a test went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub name: String,
    pub state: State,
    pub time: Option<Duration>,
    pub failures: Vec<Failure>,
    /// What the code itself wrote meanwhile.
    pub output: String,
    /// What a program printed for an input, if it could become the expected output.
    pub printed: Option<String>,
}
