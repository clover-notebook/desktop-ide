//! The C and C++ compiler: finding it, choosing its options, building a program
//! from the source files it needs and reading what the compiler says.

pub mod advice;
pub mod analysis;
pub mod build;
pub mod compiler;
pub mod diagnostics;
pub mod headers;
pub mod includes;
pub mod language;
pub mod macros;
pub mod missing;
mod objects;
pub mod options;
pub mod outline;
pub mod parallel;
pub mod part;
pub mod paths;
pub mod preprocess;
pub mod process;
pub mod reports;
pub mod visual_studio;
pub mod words;
pub mod wsl;
