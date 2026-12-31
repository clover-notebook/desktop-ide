//! Lets the numbers in the code change a program while it runs.
//!
//! The program is built from copies of its files in which each number is a question, such as
//! `clover_live_float(7, 900.0f)`. The answers are on a board, a small file that the program
//! and the app both have in their memory. The compiler believes that it reads the real files,
//! so names, lines and mistakes stay the same, and the files themselves are never touched.
//!
//! Which numbers the compiler has to know can't be told from the text alone, because a macro
//! can end up anywhere. So [`Build::give_up`] takes those back that it complains about.

mod board;
mod copies;
mod find;
mod literal;

pub use board::{Board, VARIABLE};
pub use copies::{Build, Source};
pub use find::{Number, find};
pub use literal::{Kind, Literal, Value};

/// What `clover-toolchain` links into the program.
pub const SOURCE: &str = concat!(include_str!("live.h"), "\n", include_str!("live.c"));
