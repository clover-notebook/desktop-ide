//! The user's own colors on top of a theme, by the same rules as the web IDE:
//! one chosen color changes the others that depend on it.

use clover_words::msg;
use std::collections::BTreeMap;

use crate::themes::{self, Color, Palette, Theme};

/// The colors that people can choose, with their key in the settings file.
pub const CHOICES: [(&str, &str); 11] = [
    ("bg", msg("Background")),
    ("fg", msg("Text")),
    ("accent", msg("Accent")),
    ("keyword", msg("Keywords")),
    ("type", msg("Types")),
    ("fn", msg("Functions")),
    ("string", msg("Strings")),
    ("number", msg("Numbers")),
    ("meta", msg("Preprocessor")),
    ("comment", msg("Comments")),
    ("doc-comment", msg("Documentation")),
];

const WHITE: Color = Color(0xffff_ffff);
const BLACK: Color = Color(0x0000_00ff);
/// Text on a filled button.
const INK: Color = Color(0x1015_1cff);

/// What text needs to be read well, and what is the least for code.
const GOOD_CONTRAST: f32 = 4.5;
const LEAST_CONTRAST: f32 = 3.;

/// Whether the result is dark, and its colors.
pub fn resolve(theme: &Theme, own: &BTreeMap<String, String>) -> (bool, Palette) {
    let chosen = |key: &str| own.get(key).and_then(|text| Color::parse(text));
    let mut dark = theme.dark;
    let mut palette = theme.palette;
    if let Some(bg) = chosen("bg") {
        dark = bg.contrast(WHITE) > bg.contrast(BLACK);
        if dark != theme.dark {
            // A light background in a dark theme would hide the text, so the
            // colors that nobody chose come from a theme that fits.
            let fitting = themes::find(if dark { "dark" } else { "light" });
            palette = fitting.expect("both are built in").palette;
        }
        let before = palette.bg;
        for surface in [
            &mut palette.bar,
            &mut palette.side,
            &mut palette.rail,
            &mut palette.panel,
            &mut palette.cell,
            &mut palette.chart,
            &mut palette.pop,
            &mut palette.field,
            &mut palette.edge,
            &mut palette.line,
        ] {
            // As far from the background as in the theme.
            *surface = surface.moved(before, bg);
        }
        palette.bg = bg;
    }
    if let Some(fg) = chosen("fg") {
        palette.fg = fg;
        palette.code = fg;
        palette.soft = fg.mix(palette.bg, 0.15);
        palette.punct = palette.soft;
        palette.muted = fg.mix(palette.bg, 0.35);
        palette.dull = fg.mix(palette.bg, 0.42);
        palette.hint = fg.mix(palette.bg, 0.5);
    }
    if let Some(accent) = chosen("accent") {
        set_accent(&mut palette, accent, dark);
    }
    for (key, text) in own {
        if !["bg", "fg", "accent"].contains(&key.as_str())
            && let Some(color) = Color::parse(text)
        {
            palette.set(key, color);
        }
    }
    (dark, palette)
}

fn set_accent(palette: &mut Palette, accent: Color, dark: bool) {
    palette.solid = accent;
    // Text in the accent color needs more contrast than a button does.
    let toward = if dark { WHITE } else { BLACK };
    palette.accent = (0..=20)
        .map(|step| accent.mix(toward, step as f32 * 0.05))
        .find(|color| color.contrast(palette.bg) >= GOOD_CONTRAST)
        .unwrap_or(toward);
    let white = accent.contrast(WHITE) >= accent.contrast(INK);
    palette.on_solid = if white { WHITE } else { INK };
    // Away from the color of the label, which stays readable.
    palette.solid_hover = accent.mix(if white { BLACK } else { WHITE }, 0.2);
    palette.focus = accent.mix(palette.bg, 0.4);
    palette.shade = accent.with_opacity(0.11);
}

/// The names of the colors that are hard to tell from the background.
pub fn hard_to_read(palette: &Palette) -> Vec<&'static str> {
    let is_hard = |key: &str| {
        let color = palette.get(key).unwrap_or(palette.bg);
        key != "bg" && color.contrast(palette.bg) < LEAST_CONTRAST
    };
    let hard = CHOICES.iter().filter(|(key, _)| is_hard(key));
    hard.map(|&(_, name)| name).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(theme: &str, own: &[(&str, &str)]) -> (bool, Palette) {
        let own = own
            .iter()
            .map(|(key, color)| (key.to_string(), color.to_string()));
        resolve(themes::find(theme).unwrap(), &own.collect())
    }

    #[test]
    fn a_theme_stays_as_it_is_without_own_colors() {
        for theme in themes::all() {
            assert_eq!(
                resolve(theme, &BTreeMap::new()),
                (theme.dark, theme.palette)
            );
        }
    }

    #[test]
    fn a_background_brings_the_surfaces_along() {
        let gray = themes::find("gray").unwrap().palette;
        let (dark, own) = with("gray", &[("bg", "#101020")]);
        assert!(dark);
        assert_eq!(own.bg, Color(0x1010_20ff));
        assert_ne!(own.side, gray.side);
        assert_eq!(own.keyword, gray.keyword);
        // A light one makes the whole theme light.
        let (dark, own) = with("gray", &[("bg", "#fff8e8")]);
        assert!(!dark);
        assert!(own.fg.contrast(own.bg) > GOOD_CONTRAST);
        assert_eq!(hard_to_read(&own), Vec::<&str>::new());
    }

    #[test]
    fn an_accent_stays_readable() {
        for theme in ["light", "gray"] {
            for accent in ["#ffee00", "#001166", "#ff4488", "#808080"] {
                let (_, own) = with(theme, &[("accent", accent)]);
                assert_eq!(Some(own.solid), Color::parse(accent));
                assert!(own.accent.contrast(own.bg) >= GOOD_CONTRAST);
                assert!(own.on_solid.contrast(own.solid) >= LEAST_CONTRAST);
                assert!(own.on_solid.contrast(own.solid_hover) >= LEAST_CONTRAST);
            }
        }
    }

    #[test]
    fn says_what_is_hard_to_read() {
        let (_, own) = with("light", &[("comment", "#eeeeee"), ("fn", "oops")]);
        assert_eq!(hard_to_read(&own), ["Comments"]);
    }
}
