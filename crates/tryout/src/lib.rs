//! Calls one function of a program without its `main`. `read.rs` finds out what the function
//! takes, `harness.rs` writes a small program around the file, and `session.rs` keeps that
//! program running and asks it for one result after the other.

mod harness;
mod read;
mod session;

pub use harness::{NAME_C, NAME_CPP, write};
pub use read::{Function, Parameter, Shape, function_at, function_named};
pub use session::{Answer, Changed, End, Given, Result, Session};
