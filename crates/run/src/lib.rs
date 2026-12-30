//! Runs programs and shells in a terminal, and explains how they ended or why
//! they could not start. It knows nothing about windows.

pub mod blocked;
pub mod ending;
mod input;
pub mod keys;
#[cfg(windows)]
mod letters;
pub mod links;
pub mod named;
pub mod screen;
pub mod terminal;
