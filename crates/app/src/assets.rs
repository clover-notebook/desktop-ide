//! Icons, logos and fonts that are part of the program.

use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};

macro_rules! pictures {
    ($find:ident $folder:literal: $($name:literal)+) => {
        fn $find(name: &str) -> Option<&'static [u8]> {
            match name {
                $($name => Some(include_bytes!(concat!("../assets/", $folder, "/", $name, ".svg"))),)+
                _ => None,
            }
        }
    };
}

// Beside the lines of the code. They are our own.
pictures! {
    mark "marks":
    "bookmark" "breakpoint" "breakpoint-if" "breakpoint-message" "breakpoint-off" "here" "here-breakpoint"
}

// From Lucide.
pictures! {
    icon "icons":
    "app-window" "archive" "archive-restore" "arrow-down" "arrow-down-to-dot" "arrow-left" "arrow-left-right" "arrow-right" "arrow-up" "arrow-up-from-dot" "binary" "blocks" "book-open" "bookmark" "boxes" "brain" "bug" "chart-line" "check" "chevron-down" "chevron-right" "chevron-up" "chevrons-down-up" "chevrons-up-down"
    "circle-check" "circle-dot" "circle-dot-dashed" "circle-slash" "circle-x" "clipboard" "clock" "cloud-download" "cloud-upload" "columns-2" "command" "copy" "cpu" "database" "dot" "download" "ellipsis" "external-link" "eye" "file" "file-braces"
    "file-cog" "file-plus-corner" "file-text" "files" "flask-conical" "folder" "folder-git-2" "folder-open" "folder-plus" "gamepad-2" "gauge" "git-branch" "git-branch-plus" "git-commit-horizontal" "git-graph" "git-merge" "git-pull-request" "git-pull-request-closed" "git-pull-request-draft" "globe"
    "graduation-cap" "hammer" "image" "info" "keyboard" "lightbulb" "list-checks" "list-todo" "list-tree" "lock" "log-out" "map" "maximize-2" "message-square" "minus" "music" "navigation" "notebook-text" "package" "palette" "panel-bottom"
    "pause" "pencil" "picture-in-picture-2" "pin" "play" "plus" "redo-2" "redo-dot" "refresh-cw" "reply" "rotate-ccw" "rows-2" "save" "save-all" "scroll-text" "search" "settings"
    "shield-alert" "shield-check" "sigma" "skip-back" "skip-forward" "sparkles" "square" "square-terminal" "step-back" "step-forward" "sun-moon" "tag" "trash" "triangle-alert"
    "type" "undo-2" "user-x" "users" "waypoints" "workflow" "x" "zoom-in"
}

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let ours: Option<&'static [u8]> = match path {
            "clover/c.svg" => Some(include_bytes!("../assets/clover/c.svg")),
            "clover/hearts.svg" => Some(include_bytes!("../assets/clover/hearts.svg")),
            // Text in pictures, such as charts, looks for its fonts under these names.
            "fonts/lilex/Lilex-Regular.ttf" => Some(crate::fonts::CODE_IN_PICTURES),
            "fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf" => Some(crate::fonts::TITLE_IN_PICTURES),
            "clover/leaf.svg" => Some(include_bytes!("../assets/clover/leaf.svg")),
            path => path.strip_suffix(".svg").and_then(|path| {
                let (folder, name) = path.split_once('/')?;
                match folder {
                    "icons" => icon(name),
                    "marks" => mark(name),
                    _ => None,
                }
            }),
        };
        match ours {
            Some(bytes) => Ok(Some(Cow::Borrowed(bytes))),
            // The icons inside the components of the toolkit.
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        gpui_kit::assets::Assets.list(path)
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn every_picture_is_in_the_program() {
        for (folder, find) in [("icons", icon as fn(&str) -> _), ("marks", mark)] {
            let path = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/").to_owned() + folder;
            for file in std::fs::read_dir(path).unwrap() {
                let path = file.unwrap().path();
                let name = path.file_stem().unwrap().to_str().unwrap();
                let is_picture = path.extension().is_some_and(|extension| extension == "svg");
                assert!(!is_picture || find(name).is_some(), "{name} is on no list");
            }
        }
    }
}
