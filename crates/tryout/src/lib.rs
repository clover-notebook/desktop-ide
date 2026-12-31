//! Calls one function of a program without its `main`. `types.rs` knows the structures and
//! enums of the program, `read.rs` finds out what the function takes, `harness.rs` writes a
//! small program around the file, and `session.rs` keeps that program running and asks it
//! for one result after the other.

mod harness;
mod read;
mod session;
mod types;

pub use harness::{NAME_C, NAME_CPP, write};
pub use read::{
    Compared, Function, Leaf, ListKind, Parameter, Place, Shape, TextKind, function, place_at,
};
pub use session::{Answer, Changed, End, Given, Result, Session};
pub use types::Types;
