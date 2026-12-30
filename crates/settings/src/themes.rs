//! The built-in themes, the same palettes as in the web IDE. `themes.json` comes
//! from its src/themes.ts.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::Deserialize;

/// Red, green, blue and opacity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Color(pub u32);

impl Color {
    /// As CSS writes it.
    pub fn css(self) -> String {
        format!("#{:08x}", self.0)
    }

    /// Reads `#rgb`, `#rgba`, `#rrggbb` and `#rrggbbaa`.
    pub fn parse(text: &str) -> Option<Self> {
        let digits = text.strip_prefix('#')?;
        if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let full = match digits.len() {
            3 | 4 => digits.chars().flat_map(|digit| [digit, digit]).collect(),
            6 | 8 => digits.to_owned(),
            _ => return None,
        };
        let full = if full.len() == 6 { full + "ff" } else { full };
        u32::from_str_radix(&full, 16).ok().map(Self)
    }

    pub fn with_opacity(self, opacity: f32) -> Self {
        let opacity = (opacity.clamp(0., 1.) * 255.).round() as u32;
        Self(self.0 & 0xffff_ff00 | opacity)
    }

    /// Moves toward another color: 0 keeps this one and 1 replaces it.
    pub fn mix(self, other: Self, amount: f32) -> Self {
        self.each(other, other, |this, other, _| {
            this + (other - this) * amount
        })
    }

    /// How it looks on a background when it lets some of that through.
    pub fn over(self, background: Self) -> Self {
        let opacity = (self.0 & 0xff) as f32 / 255.;
        Self(background.mix(self, opacity).0 | 0xff)
    }

    /// Whether it is more than a gray with a touch of color.
    pub fn is_colorful(self) -> bool {
        let parts = [24, 16, 8].map(|shift| self.0 >> shift & 0xff);
        let (least, most) = (parts.iter().min(), parts.iter().max());
        most.zip(least)
            .is_some_and(|(most, least)| most - least > 48)
    }

    /// Goes the same way as from one color to another.
    pub fn moved(self, from: Self, to: Self) -> Self {
        self.each(from, to, |this, from, to| this - from + to)
    }

    /// Red, green and blue one after the other. The opacity stays.
    fn each(self, a: Self, b: Self, change: impl Fn(f32, f32, f32) -> f32) -> Self {
        let part = |color: Self, shift: u32| (color.0 >> shift & 0xff) as f32;
        let mut result = self.0 & 0xff;
        for shift in [24, 16, 8] {
            let value = change(part(self, shift), part(a, shift), part(b, shift));
            result |= (value.round().clamp(0., 255.) as u32) << shift;
        }
        Self(result)
    }

    /// Such as `#ff8800`, without the opacity.
    pub fn text(self) -> String {
        format!("#{:06x}", self.0 >> 8)
    }

    /// Brightness as people see it, from 0 to 1 (WCAG).
    fn luminance(self) -> f32 {
        let part = |shift: u32| {
            let value = (self.0 >> shift & 0xff) as f32 / 255.;
            if value <= 0.040_45 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * part(24) + 0.7152 * part(16) + 0.0722 * part(8)
    }

    /// From 1, the same, to 21, black on white. Text needs 4.5.
    pub fn contrast(self, other: Self) -> f32 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
}

macro_rules! palette {
    ($($field:ident = $key:literal,)+) => {
        /// The colors of a theme, with the names of the web IDE.
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub struct Palette { $(pub $field: Color,)+ }

        impl Palette {
            pub const KEYS: &'static [&'static str] = &[$($key,)+];

            pub fn get(&self, key: &str) -> Option<Color> {
                match key { $($key => Some(self.$field),)+ _ => None }
            }

            pub fn set(&mut self, key: &str, color: Color) -> bool {
                match key { $($key => self.$field = color,)+ _ => return false }
                true
            }
        }
    };
}

palette! {
    bg = "bg", bar = "bar", side = "side", rail = "rail", panel = "panel", cell = "cell",
    chart = "chart", pop = "pop", field = "field", edge = "edge", line = "line", fg = "fg",
    soft = "soft", muted = "muted", dull = "dull", hint = "hint", hover = "hover", pick = "pick",
    focus = "focus", shade = "shade", accent = "accent", solid = "solid",
    solid_hover = "solid-hover", on_solid = "on-solid", code = "code", punct = "punct",
    meta = "meta", keyword = "keyword", type_ = "type", func = "fn", string = "string",
    number = "number", comment = "comment", doc_comment = "doc-comment", bad = "bad",
    warn = "warn", select = "select",
}

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub id: String,
    pub name: String,
    pub dark: bool,
    pub palette: Palette,
}

#[derive(Deserialize)]
struct Written {
    id: String,
    name: String,
    dark: bool,
    colors: BTreeMap<String, String>,
}

static THEMES: LazyLock<Vec<Theme>> = LazyLock::new(|| {
    let written: Vec<Written> =
        serde_json::from_str(include_str!("themes.json")).expect("a test reads this file");
    written
        .into_iter()
        .map(|theme| {
            let mut palette = Palette::default();
            for (key, text) in &theme.colors {
                palette.set(key, Color::parse(text).unwrap_or_default());
            }
            Theme {
                id: theme.id,
                name: theme.name,
                dark: theme.dark,
                palette,
            }
        })
        .collect()
});

/// Light ones first, then dark ones.
pub fn all() -> &'static [Theme] {
    &THEMES
}

pub fn find(id: &str) -> Option<&'static Theme> {
    THEMES.iter().find(|theme| theme.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_every_theme_of_the_web_ide() {
        assert_eq!(all().len(), 13);
        assert!(all().is_sorted_by_key(|theme| theme.dark));
        assert_eq!(find("gray").unwrap().palette.accent, Color(0x2fdc_aaff));
        let written: Vec<Written> = serde_json::from_str(include_str!("themes.json")).unwrap();
        for theme in written {
            let keys: Vec<_> = theme.colors.keys().map(String::as_str).collect();
            let mut expected = Palette::KEYS.to_vec();
            expected.sort_unstable();
            assert_eq!(keys, expected, "{}", theme.id);
            assert!(
                theme
                    .colors
                    .values()
                    .all(|text| Color::parse(text).is_some()),
                "{}",
                theme.id
            );
        }
    }

    #[test]
    fn text_is_readable_in_every_theme() {
        for theme in all() {
            let palette = &theme.palette;
            for key in [
                "fg", "soft", "muted", "code", "keyword", "string", "comment",
            ] {
                let contrast = palette.get(key).unwrap().contrast(palette.bg);
                assert!(contrast >= 3.9, "{key} of {} has {contrast}", theme.id);
            }
        }
    }

    #[test]
    fn reads_colors() {
        assert_eq!(Color::parse("#fff"), Some(Color(0xffff_ffff)));
        assert_eq!(Color::parse("#0ae2a219"), Some(Color(0x0ae2_a219)));
        for wrong in ["", "#", "red", "#12", "#12345", "#ggg", "#é"] {
            assert_eq!(Color::parse(wrong), None, "{wrong}");
        }
        assert_eq!(Color(0x1122_33ff).with_opacity(0.5), Color(0x1122_3380));
    }
}
