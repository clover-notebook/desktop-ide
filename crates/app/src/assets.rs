//! Icons, logos and fonts that are part of the program.

use std::borrow::Cow;

use gpui_kit::{App, AssetSource, Result, SharedString};

/// Icons from Lucide, one file each in `assets/icons`.
macro_rules! icons {
    ($($name:literal)+) => {
        fn icon(name: &str) -> Option<&'static [u8]> {
            match name {
                $($name => Some(include_bytes!(concat!("../assets/icons/", $name, ".svg"))),)+
                _ => None,
            }
        }
    };
}

icons! {
    "arrow-left" "arrow-right" "bug" "check" "chevron-down" "chevron-right" "chevron-up" "chevrons-down-up"
    "circle-check" "circle-x" "clock" "columns-2" "command" "copy" "dot" "ellipsis" "file" "file-braces"
    "file-cog" "file-plus-corner" "file-text" "files" "folder" "folder-open" "folder-plus" "gauge"
    "graduation-cap" "hammer" "image" "info" "keyboard" "list-checks" "minus" "palette" "play"
    "plus" "refresh-cw" "rotate-ccw" "rows-2" "save" "save-all" "scroll-text" "search" "settings"
    "shield-alert" "shield-check" "square" "square-terminal" "sun-moon" "trash" "triangle-alert"
    "type" "x" "zoom-in"
}

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let ours: Option<&'static [u8]> = match path {
            "clover/c.svg" => Some(include_bytes!("../assets/clover/c.svg")),
            "clover/hearts.svg" => Some(include_bytes!("../assets/clover/hearts.svg")),
            path => path
                .strip_prefix("icons/")
                .and_then(|name| icon(name.strip_suffix(".svg")?)),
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

pub const INTERFACE_FONT: &str = "Inter";
pub const CODE_FONT: &str = "JetBrains Mono";

pub fn load_fonts(cx: &App) {
    macro_rules! fonts {
        ($($name:literal)+) => {
            vec![$(Cow::Borrowed(include_bytes!(concat!("../assets/fonts/", $name, ".ttf")).as_slice()),)+]
        };
    }
    let fonts = fonts! {
        "Inter-Regular" "Inter-Medium" "Inter-SemiBold" "Inter-Bold" "JetBrainsMono-Regular"
        "JetBrainsMono-Italic" "JetBrainsMono-Bold" "JetBrainsMono-BoldItalic"
    };
    // Without them the system's own fonts are used, which is no reason to stop.
    if let Err(error) = cx.text_system().add_fonts(fonts) {
        eprintln!("The fonts can't be loaded: {error}");
    }
}
