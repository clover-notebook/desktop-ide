//! A finished program for other people: one ZIP file with the program, the libraries that
//! it loads, the pictures and other files that it opens, and the licenses of the libraries
//! in it. It knows nothing about windows.

mod contents;
mod needs;
mod write;

pub use contents::{Content, find};
pub use needs::{Needs, needs};
pub use write::{Notice, Parcel, Written, licenses_in};
