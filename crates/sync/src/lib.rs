//! Keeps folders, settings and snippets the same on several computers, through a private
//! repository of the person. The web IDE uses the same repository in the same form, so a
//! project can go on there. Nothing here knows about windows.

pub mod content;
pub mod folder;
pub mod merge;
pub mod run;
pub mod settings;
pub mod state;
pub mod workspaces;

/// The name that the web IDE suggests too.
pub const REPOSITORY: &str = "clover-workspaces";
