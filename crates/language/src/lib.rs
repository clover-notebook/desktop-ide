//! What the editor knows about code. clangd reads it, in a program of its own, and
//! this part starts it, tells it about every change and asks it questions.

pub mod advice;
pub mod clangd;
pub mod convert;
pub mod database;
pub mod format;
pub mod hierarchy;
pub mod layout;
pub mod meaning;
pub mod origins;
pub mod outline;
pub mod refactor;
pub mod server;

pub use lsp_types;
