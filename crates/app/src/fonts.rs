//! The fonts inside the app. All are free (SIL Open Font License), and
//! `scripts/fonts.py` made most of the files.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use clover_print::Source;
use clover_words::Language;
use gpui_kit::*;

pub const INTERFACE_FONT: &str = "Inter";
pub const CODE_FONT: &str = "JetBrains Mono";

/// The renderer of SVG pictures only knows the fonts of the system and these two.
pub const CODE_IN_PICTURES: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf");
pub const TITLE_IN_PICTURES: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.ttf");

/// Which fonts have the letters of a language that Inter lacks, on Windows, macOS
/// and Linux. Without a name, the system may take any font, and Japanese and
/// Chinese share many signs that each writes in its own way.
pub fn for_language(language: Language) -> Option<FontFallbacks> {
    static FOUND: LazyLock<HashMap<&str, FontFallbacks>> = LazyLock::new(|| {
        let fonts = |names: [&str; 3]| {
            FontFallbacks::from_fonts(names.iter().map(|&name| name.to_owned()).collect())
        };
        HashMap::from([
            ("ar", fonts(["Segoe UI", "Geeza Pro", "Noto Sans Arabic"])),
            (
                "ja",
                fonts(["Yu Gothic UI", "Hiragino Sans", "Noto Sans CJK JP"]),
            ),
            (
                "ko",
                fonts(["Malgun Gothic", "Apple SD Gothic Neo", "Noto Sans CJK KR"]),
            ),
            (
                "zh",
                fonts(["Microsoft YaHei UI", "PingFang SC", "Noto Sans CJK SC"]),
            ),
        ])
    });
    FOUND.get(language.id()).cloned()
}

pub struct CodeFont {
    pub name: &'static str,
    /// It can draw pairs such as `!=` as one symbol.
    pub ligatures: bool,
    files: &'static [&'static [u8]],
}

macro_rules! files {
    ($($name:literal)+) => {
        &[$(include_bytes!(concat!("../assets/fonts/", $name, ".ttf")).as_slice()),+]
    };
}

const INTERFACE: &[&[u8]] = files! { "Inter-Regular" "Inter-Medium" "Inter-SemiBold" "Inter-Bold" };

pub const CODE_FONTS: [CodeFont; 9] = [
    CodeFont {
        name: CODE_FONT,
        ligatures: true,
        files: files! {
            "JetBrainsMono-Regular" "JetBrainsMono-Italic" "JetBrainsMono-Bold"
            "JetBrainsMono-BoldItalic"
        },
    },
    CodeFont {
        name: "Fira Code",
        ligatures: true,
        // It has no italics, so the system slants the others.
        files: files! { "FiraCode-Regular" "FiraCode-Bold" },
    },
    CodeFont {
        name: "Cascadia Code",
        ligatures: true,
        files: files! {
            "CascadiaCode-Regular" "CascadiaCode-Italic" "CascadiaCode-Bold"
            "CascadiaCode-BoldItalic"
        },
    },
    CodeFont {
        name: "Maple Mono",
        ligatures: true,
        files: files! {
            "MapleMono-Regular" "MapleMono-Italic" "MapleMono-Bold" "MapleMono-BoldItalic"
        },
    },
    CodeFont {
        name: "Victor Mono",
        ligatures: true,
        files: files! {
            "VictorMono-Regular" "VictorMono-Italic" "VictorMono-Bold" "VictorMono-BoldItalic"
        },
    },
    CodeFont {
        name: "Geist Mono",
        ligatures: false,
        files: files! {
            "GeistMono-Regular" "GeistMono-Italic" "GeistMono-Bold" "GeistMono-BoldItalic"
        },
    },
    CodeFont {
        name: "IBM Plex Mono",
        ligatures: false,
        files: files! {
            "IBMPlexMono-Regular" "IBMPlexMono-Italic" "IBMPlexMono-Bold" "IBMPlexMono-BoldItalic"
        },
    },
    CodeFont {
        name: "Source Code Pro",
        ligatures: false,
        files: files! {
            "SourceCodePro-Regular" "SourceCodePro-Italic" "SourceCodePro-Bold"
            "SourceCodePro-BoldItalic"
        },
    },
    CodeFont {
        name: "Atkinson Hyperlegible Mono",
        ligatures: false,
        files: files! {
            "AtkinsonHyperlegibleMono-Regular" "AtkinsonHyperlegibleMono-Italic"
            "AtkinsonHyperlegibleMono-Bold" "AtkinsonHyperlegibleMono-BoldItalic"
        },
    },
];

/// The code fonts that text can already use.
#[derive(Default)]
struct Loaded(HashSet<&'static str>);

impl Global for Loaded {}

/// What every start needs.
pub fn load(cx: &mut App) {
    add(INTERFACE, cx);
    load_code_font(CODE_FONT, cx);
}

/// The files of a code font for pages that are printed.
pub fn source(name: &str) -> Source<'_> {
    let font = CODE_FONTS.iter().find(|font| font.name == name);
    match font.map(|font| font.files) {
        Some(&[regular, italic, bold, _]) => Source::Files(regular, Some(bold), Some(italic)),
        Some(&[regular, bold]) => Source::Files(regular, Some(bold), None),
        Some(files) => Source::Files(files[0], None, None),
        None => Source::System(name),
    }
}

/// Has to come before the first text in this font: the toolkit remembers which
/// fonts it didn't find. A name that isn't ours is a font of the system.
pub fn load_code_font(name: &str, cx: &mut App) {
    let font = CODE_FONTS.iter().find(|font| font.name == name);
    if let Some(font) = font
        && cx.default_global::<Loaded>().0.insert(font.name)
    {
        add(font.files, cx);
    }
}

/// The font to use for a name in the settings. The toolkit would replace one that
/// this computer lacks with a font whose letters have different widths.
pub fn existing(name: &str, cx: &App) -> SharedString {
    if CODE_FONTS.iter().any(|font| font.name == name) {
        return name.to_owned().into();
    }
    let all = cx.text_system().all_font_names();
    same_name(name, all).unwrap_or(CODE_FONT.into())
}

fn same_name(name: &str, mut all: Vec<String>) -> Option<SharedString> {
    let name = name.to_lowercase();
    let at = all.iter().position(|known| known.to_lowercase() == name)?;
    Some(all.swap_remove(at).into())
}

pub fn load_all_code_fonts(cx: &mut App) {
    for font in &CODE_FONTS {
        load_code_font(font.name, cx);
    }
}

fn add(files: &'static [&'static [u8]], cx: &App) {
    let files = files.iter().map(|&file| Cow::Borrowed(file)).collect();
    // Without them the system's own fonts are used, which is no reason to stop.
    if let Err(error) = cx.text_system().add_fonts(files) {
        eprintln!("The fonts can't be loaded: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn the_first_font_is_the_default() {
        assert_eq!(CODE_FONTS[0].name, CODE_FONT);
        let settings = clover_settings::settings::Settings::default();
        assert_eq!(settings.editor.font, CODE_FONT);
    }

    #[test]
    fn finds_fonts_of_the_system() {
        let all = || vec!["Arial".to_owned(), "DejaVu Sans Mono".to_owned()];
        assert_eq!(
            same_name("dejavu sans mono", all()),
            Some("DejaVu Sans Mono".into())
        );
        assert_eq!(same_name("DejaVu", all()), None);
    }

    /// The name inside a file is the one that text asks for.
    #[test]
    fn every_file_has_the_name_of_its_font() {
        for font in &CODE_FONTS {
            let name: Vec<u8> = font
                .name
                .encode_utf16()
                .flat_map(u16::to_be_bytes)
                .collect();
            for file in font.files {
                let found = file.windows(name.len()).any(|part| part == name);
                assert!(found, "{}", font.name);
            }
        }
    }
}
