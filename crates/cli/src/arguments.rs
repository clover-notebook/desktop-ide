//! What someone typed after `clover`.

use std::ffi::OsString;
use std::path::PathBuf;

use clover_words::t;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Build,
    Run,
    Test,
    Time,
    List,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Choices {
    /// A file, a folder or the name of a program.
    pub what: Option<OsString>,
    pub checks: bool,
    pub fast: bool,
    /// Measure it again, made fast.
    pub compare: bool,
    pub compiler: Option<PathBuf>,
    /// Everything after `--`, for the program.
    pub arguments: Vec<OsString>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Asked {
    Help,
    Version,
    Do(Act, Choices),
}

pub fn read(words: impl IntoIterator<Item = OsString>) -> Result<Asked, String> {
    let mut words = words.into_iter();
    let Some(first) = words.next() else {
        return Ok(Asked::Help);
    };
    let act = match first.to_str() {
        Some("build") => Act::Build,
        Some("run") => Act::Run,
        Some("test") => Act::Test,
        Some("time") => Act::Time,
        Some("list") => Act::List,
        Some("help" | "--help" | "-h") => return Ok(Asked::Help),
        Some("version" | "--version" | "-V") => return Ok(Asked::Version),
        _ => {
            let word = first.display();
            return Err(t!("“{word}” isn't a command of clover.", word));
        }
    };
    let mut choices = Choices::default();
    while let Some(word) = words.next() {
        match word.to_str() {
            Some("--") => {
                if !matches!(act, Act::Run | Act::Time) {
                    return Err(
                        t("Only “run” and “time” take arguments for the program.").to_owned()
                    );
                }
                choices.arguments = words.collect();
                break;
            }
            Some("--help" | "-h") => return Ok(Asked::Help),
            Some("--checks") => choices.checks = true,
            Some("--fast") => choices.fast = true,
            Some("--compare") if act == Act::Time => choices.compare = true,
            Some("--compiler") => {
                let place = words.next();
                let missing =
                    || t("Write the place of the compiler after “--compiler”.").to_owned();
                choices.compiler = Some(place.ok_or_else(missing)?.into());
            }
            Some(option) if option.starts_with('-') && option.len() > 1 => {
                return Err(t!("“{option}” isn't an option of clover.", option));
            }
            _ if choices.what.is_none() => choices.what = Some(word),
            _ => {
                let word = word.display();
                return Err(t!(
                    "“{word}” is too much. Arguments for the program come after “--”.",
                    word
                ));
            }
        }
    }
    Ok(Asked::Do(act, choices))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(line: &str) -> Result<Asked, String> {
        read(line.split_whitespace().map(OsString::from))
    }

    #[test]
    fn reads_what_someone_typed() {
        assert_eq!(asked(""), Ok(Asked::Help));
        assert_eq!(asked("run --help"), Ok(Asked::Help));
        let Ok(Asked::Do(Act::Run, choices)) = asked("run --checks main.c -- -x --checks a") else {
            panic!()
        };
        assert_eq!(choices.what, Some("main.c".into()));
        assert_eq!(choices.arguments, ["-x", "--checks", "a"]);
        assert!(choices.checks && !choices.fast);
        let Ok(Asked::Do(Act::Build, choices)) = asked("build --compiler /x/cc --fast") else {
            panic!()
        };
        assert_eq!(choices.compiler, Some("/x/cc".into()));
        assert!(choices.fast && choices.what.is_none());
        let Ok(Asked::Do(Act::Time, choices)) = asked("time a.c --compare -- 9") else {
            panic!()
        };
        assert!(choices.compare && choices.arguments == ["9"]);
    }

    #[test]
    fn says_what_it_does_not_know() {
        for line in [
            "bild",
            "build --quick",
            "run a.c b.c",
            "build -- x",
            "run --compare",
            "build --compiler",
        ] {
            assert!(asked(line).is_err(), "{line}");
        }
    }
}
