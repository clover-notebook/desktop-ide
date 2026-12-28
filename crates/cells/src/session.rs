//! What a notebook remembers between two runs in Free mode: the cells that ran,
//! and what they got from outside.
//!
//! Every run is a new program. The cells that ran before run again without showing
//! anything, and get the same input and the same time as then.

use crate::plan::Step;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Session {
    pub steps: Vec<Step>,
    /// What was typed.
    pub input: Vec<u8>,
    /// What the clocks said.
    pub times: Vec<i64>,
}

impl Session {
    /// The C file that every notebook program gets. It tells where a cell starts,
    /// and gives the past its time back.
    pub fn support(&self, replayed: usize) -> String {
        let times: Vec<_> = self.times.iter().map(|time| format!("{time}LL")).collect();
        format!(
            "{SUPPORT_START}static const int clover_replayed = {replayed};\n\
             static const long long clover_past[] = {{ {}0 }};\n\
             static const int clover_past_count = {};\n{SUPPORT}{DRAWINGS}",
            times
                .iter()
                .map(|time| format!("{time}, "))
                .collect::<String>(),
            times.len(),
        )
    }
}

/// The compiler treats what follows like a header of the system, about which it
/// gives no warnings.
const SUPPORT_START: &str = "# 1 \"clover-support.c\" 3\n";
const SUPPORT: &str = include_str!("support.c");
const DRAWINGS: &str = include_str!("drawings.c");

/// Names that programs find under another one, where the support file can't take
/// their place directly.
pub fn renamed(is_boxed: bool) -> &'static [&'static str] {
    if is_boxed {
        &[
            "time",
            "clock",
            "clock_gettime",
            "gettimeofday",
            "timespec_get",
        ]
    } else {
        &[]
    }
}

/// Such a name could show in a message.
pub fn plain_message(message: &str) -> String {
    message.replace("clover_taken_", "")
}

/// Warnings that would only disturb: a later cell can use what this one declares, and
/// can declare the same name again.
pub const QUIET: [&str; 4] = [
    "-Wno-unused-variable",
    "-Wno-unused-but-set-variable",
    "-Wno-unused-function",
    "-Wno-shadow",
];

/// Line 0 is an extension that every compiler for a debugger has, see
/// `Plan::for_debugger`.
pub const QUIET_LINE_0: &str = "-Wno-pedantic";

/// Tells the libraries of Clover Notebook that they are in a notebook.
pub const IN_NOTEBOOK: &str = "CLOVER_NOTEBOOK";

/// The options that rename them.
pub fn definitions(is_boxed: bool) -> Vec<String> {
    let names = renamed(is_boxed).iter();
    names
        .map(|name| format!("{name}=clover_taken_{name}"))
        .collect()
}
