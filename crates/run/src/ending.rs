//! What it means that a program ended the way it did.

use std::path::Path;
use std::time::Duration;

use clover_words::{msg, t};

const MAYBE_ABORTED: &str = msg(
    "Unless the program chose this code itself, it stopped after a failed check, such as assert, \
     or an exception that nothing caught.",
);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ending {
    pub code: u32,
    /// The name of the signal that ended it, on macOS and Linux.
    pub signal: Option<String>,
    /// The user stopped it.
    pub stopped: bool,
}

impl Ending {
    /// From the numbers that a system gives.
    pub fn of(code: Option<i32>, signal: Option<i32>) -> Self {
        Self {
            // Windows has codes from 0xC0000000 for crashes.
            code: code.unwrap_or_default().cast_unsigned(),
            signal: signal.map(signal_name),
            stopped: false,
        }
    }

    /// WSL has no other way to tell the signal that ended a program than its code.
    pub fn with_signal_of(self, starter: &Path) -> Self {
        match clover_toolchain::wsl::signal(starter, i32::try_from(self.code).ok()) {
            Some(signal) => Self {
                stopped: self.stopped,
                ..Self::of(None, Some(signal))
            },
            None => self,
        }
    }

    pub fn is_success(&self) -> bool {
        self.code == 0 && self.signal.is_none() && !self.stopped
    }

    /// Such as "Finished" or "Ended with code 3".
    pub fn title(&self) -> String {
        if self.stopped || self.is_interrupted() {
            t("Stopped").to_owned()
        } else if self.is_success() {
            t("Finished").to_owned()
        } else if self.has_crashed() {
            t("Crashed").to_owned()
        } else {
            match &self.signal {
                Some(signal) => t!("Ended by a signal: {signal}", signal),
                // Codes of Windows itself, which people find under this name.
                None if self.code >= 0x8000_0000 => {
                    t!(
                        "Ended with code {code}",
                        code = format!("0x{:08X}", self.code)
                    )
                }
                None => t!("Ended with code {code}", code = self.code),
            }
        }
    }

    /// By Ctrl+C in the terminal.
    fn is_interrupted(&self) -> bool {
        let signal = self.signal.as_deref().map(|it| it.split(':').next());
        signal == Some(Some("Interrupt")) || self.code == 0xc000_013a
    }

    /// In plain words, what went wrong and where to look, if it is known.
    pub fn reason(&self) -> Option<&'static str> {
        self.crash()
            .or_else(|| self.maybe_aborted(cfg!(windows)).then(|| t(MAYBE_ABORTED)))
    }

    /// Windows says it only with a code that a program can also choose by itself.
    fn maybe_aborted(&self, is_windows: bool) -> bool {
        is_windows && self.code == 3 && self.signal.is_none() && !self.stopped
    }

    /// Whether it surely didn't end like this on purpose.
    pub fn has_crashed(&self) -> bool {
        self.crash().is_some()
    }

    fn crash(&self) -> Option<&'static str> {
        const MEMORY: &str = msg(
            "It used memory that isn't its own, often a null or old pointer, or an \
                              index past the end of an array. \"Run with checks\" shows the line.",
        );
        const DIVISION: &str = msg("It divided a whole number by zero.");
        const ABORT: &str = msg(
            "It ended itself after a failed check, such as assert, an exception that \
                             nothing caught or memory that was freed twice.",
        );
        const FREED: &str = msg(
            "It damaged its own memory, for example by freeing something twice or writing \
                             past the end of it. \"Run with checks\" shows the line.",
        );
        const INSTRUCTION: &str = msg(
            "It reached code that must never run, for example the end of a \
                                   function without its return.",
        );
        if self.stopped {
            return None;
        }
        if let Some(signal) = &self.signal {
            // macOS adds the number: "Segmentation fault: 11".
            return match signal.split(':').next().unwrap_or_default() {
                "Segmentation fault" | "Bus error" => Some(t(MEMORY)),
                "Floating point exception" | "Arithmetic exception" => Some(t(DIVISION)),
                "Aborted" | "Abort trap" => Some(t(ABORT)),
                "Illegal instruction" | "Trace/breakpoint trap" | "Trace/BPT trap" => {
                    Some(t(INSTRUCTION))
                }
                "Killed" => Some(t(
                    "The system ended it, usually because it used too much memory.",
                )),
                _ => None,
            };
        }
        // What Windows reports instead of a signal.
        match self.code {
            0xc000_0005 => Some(t(MEMORY)),
            0xc000_0374 => Some(t(FREED)),
            0xc000_0094 => Some(t(DIVISION)),
            0xc000_0409 => Some(t(ABORT)),
            0xc000_001d | 0x8000_0003 => Some(t(INSTRUCTION)),
            0xc000_00fd => Some(t(
                "It ran out of stack, usually because a function calls itself without end.",
            )),
            0xc000_0135 => Some(t(
                "A library file (DLL) that it needs isn't beside it or in the PATH.",
            )),
            0xc000_0139 => Some(t(
                "A library file (DLL) that it uses has another version than expected.",
            )),
            _ => None,
        }
    }
}

/// As the terminal calls them.
fn signal_name(number: i32) -> String {
    let bus = if cfg!(target_os = "macos") { 10 } else { 7 };
    let name = match number {
        2 => "Interrupt",
        4 => "Illegal instruction",
        5 => "Trace/breakpoint trap",
        6 => "Aborted",
        8 => "Floating point exception",
        9 => "Killed",
        11 => "Segmentation fault",
        15 => "Terminated",
        number if number == bus => "Bus error",
        number => return number.to_string(),
    };
    name.to_owned()
}

/// Such as "0.4 ms", "0.52 s" or "3 min 12 s".
pub fn took(time: Duration) -> String {
    let milliseconds = time.as_secs_f64() * 1000.;
    if milliseconds < 99.5 {
        let digits = usize::from(milliseconds < 9.95);
        return t!(
            "{milliseconds} ms",
            milliseconds = format!("{milliseconds:.digits$}")
        );
    }
    match time.as_secs() {
        0..=9 => t!(
            "{seconds} s",
            seconds = format!("{:.2}", time.as_secs_f32())
        ),
        10..=59 => t!(
            "{seconds} s",
            seconds = format!("{:.1}", time.as_secs_f32())
        ),
        seconds => t!(
            "{minutes} min {seconds} s",
            minutes = seconds / 60,
            seconds = seconds % 60
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::{Ending, took};
    use std::time::Duration;

    #[test]
    fn knows_what_the_person_did() {
        let title = |code, signal| Ending::of(code, signal).title();
        assert_eq!(title(None, Some(2)), "Stopped");
        assert_eq!(title(Some(0xc000_013a_u32.cast_signed()), None), "Stopped");
        assert_eq!(title(Some(3), None), "Ended with code 3");
        let odd = 0xc000_0142_u32.cast_signed();
        assert_eq!(title(Some(odd), None), "Ended with code 0xC0000142");
        let twice = Ending::of(Some(0xc000_0374_u32.cast_signed()), None);
        assert_eq!(twice.title(), "Crashed");
        assert!(twice.reason().unwrap().contains("freeing something twice"));
    }

    #[test]
    fn explains_crashes_and_nothing_else() {
        let signal = |name: &str| Ending {
            code: 1,
            signal: Some(name.into()),
            stopped: false,
        };
        assert_eq!(signal("Segmentation fault: 11").title(), "Crashed");
        assert_eq!(
            signal("Terminated").title(),
            "Ended by a signal: Terminated"
        );
        let code = |code| Ending {
            code,
            ..Ending::default()
        };
        assert_eq!(code(0).title(), "Finished");
        assert_eq!(code(3).title(), "Ended with code 3");
        assert_eq!(code(3).crash(), None);
        assert!(code(3).maybe_aborted(true) && !code(4).maybe_aborted(true));
        assert!(!code(3).maybe_aborted(false));
        assert_eq!(code(3).reason().is_some(), cfg!(windows));
        assert!(code(0xc000_0005).reason().unwrap().contains("memory"));
        let stopped = Ending {
            stopped: true,
            ..signal("Killed")
        };
        assert_eq!(
            (stopped.title().as_str(), stopped.reason()),
            ("Stopped", None)
        );
    }

    #[test]
    fn says_how_long_it_took() {
        assert_eq!(took(Duration::from_micros(420)), "0.4 ms");
        assert_eq!(took(Duration::from_micros(9_970)), "10 ms");
        assert_eq!(took(Duration::from_millis(20)), "20 ms");
        assert_eq!(took(Duration::from_millis(520)), "0.52 s");
        assert_eq!(took(Duration::from_millis(12_340)), "12.3 s");
        assert_eq!(took(Duration::from_secs(192)), "3 min 12 s");
    }
}
