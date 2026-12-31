//! Works with Git repositories through the Git of the computer, as VS Code and
//! CLion do. So hooks, keys, large files and every kind of repository work as
//! they do in a terminal.
//!
//! Git can run programs that a repository names in its own settings. Only use
//! this for folders that the user trusts.

pub mod authors;
pub mod branches;
pub mod changes;
pub mod graph;
pub mod ignored;
pub mod joining;
pub mod log;
pub mod news;
pub mod own;
pub mod program;
pub mod pulls;
pub mod status;
pub mod submodules;
pub mod tidy;
pub mod worktrees;
