//! Colors, fonts and sizes of everything that is drawn, from the settings.

use std::sync::Arc;
use std::time::Duration;

use clover_page::{Style, Styles};
use clover_settings::Settings;
use clover_settings::settings::Motion;
use clover_settings::themes::{Color, Palette};
use gpui_kit::base::{ReduceMotionPreference, set_reduce_motion_preference};
use gpui_kit::component::highlighter::{HighlightTheme, HighlightThemeStyle, SyntaxHighlighter};
use gpui_kit::component::{Rope, Theme, ThemeMode};
use gpui_kit::*;
use serde_json::json;

use crate::fonts::{CODE_FONT, INTERFACE_FONT};
use crate::preferences::Preferences;

/// How long movements take at the normal speed.
const FAST: Duration = Duration::from_millis(120);
const NORMAL: Duration = Duration::from_millis(180);
const SLOW: Duration = Duration::from_millis(280);

/// What drawing needs to know, worked out once for each change of the settings.
#[derive(Clone)]
pub struct Look {
    pub palette: Palette,
    pub dark: bool,
    pub code_font: Font,
    pub art: bool,
    /// How much color the glass of menus has in percent, or none for solid menus.
    tint: Option<u8>,
    /// How long movements take compared with the usual, 0 for none.
    pub motion: f32,
}

impl Global for Look {}

impl std::ops::Deref for Look {
    type Target = Palette;
    fn deref(&self) -> &Palette {
        &self.palette
    }
}

impl Look {
    /// The background of what floats above the rest, such as a menu.
    pub fn floating(&self) -> Hsla {
        match self.tint {
            Some(tint) => glass(c(self.palette.pop), tint),
            None => c(self.palette.pop),
        }
    }
}

/// A color that is drawn as glass: it bends and softens what is behind it.
///
/// The renderers in `vendor` find it by its hue, which is 2 or more, and read
/// the amount of color from there too. See `vendor/README.md`.
pub fn glass(color: Hsla, tint: u8) -> Hsla {
    Hsla {
        // A hue of 1 is the same red as 0, but it would count as one more percent.
        h: 2. + f32::from(tint.min(100)) + color.h.clamp(0., 0.999),
        // Only what isn't fully opaque shows what is behind it.
        a: 0.99,
        ..color
    }
}

pub fn look(cx: &App) -> &Look {
    cx.global::<Look>()
}

pub fn c(color: Color) -> Hsla {
    rgba(color.0).into()
}

/// A size that follows the zoom of the app.
pub fn u(pixels: f32) -> Rems {
    rems(pixels / 16.)
}

pub fn zoom(cx: &App) -> f32 {
    f32::from(cx.global::<Preferences>().settings.appearance.zoom) / 100.
}

pub fn code_font(settings: &Settings, cx: &App) -> Font {
    let on = u32::from(settings.editor.ligatures);
    let mut font = font(crate::fonts::existing(&settings.editor.font, cx));
    font.features = FontFeatures(Arc::new(vec![("calt".into(), on), ("liga".into(), on)]));
    font.fallbacks = Some(FontFallbacks::from_fonts(vec![CODE_FONT.into()]));
    font
}

pub fn system_is_dark(cx: &App) -> bool {
    matches!(
        cx.window_appearance(),
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

pub fn apply(settings: &Settings, cx: &mut App) {
    crate::fonts::load_code_font(&settings.editor.font, cx);
    let system_is_dark = system_is_dark(cx);
    let (dark, palette) = settings.palette(system_is_dark);
    let look = Look {
        palette,
        dark,
        code_font: code_font(settings, cx),
        art: settings.appearance.ascii_art,
        tint: settings
            .appearance
            .liquid_glass
            .then(|| 100 - settings.appearance.glass_transparency.min(100)),
        motion: match settings.appearance.motion {
            Motion::Off => 0.,
            Motion::Slow => 2.,
            Motion::Normal => 1.,
            Motion::Fast => 0.5,
        },
    };
    set_reduce_motion_preference(
        if look.motion == 0. {
            ReduceMotionPreference::Reduce
        } else {
            ReduceMotionPreference::System
        },
        cx,
    );
    let mode = if dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::change(mode, None, cx);
    let highlight = highlight(&palette, dark);
    let zoom = f32::from(settings.appearance.zoom) / 100.;
    let floating = look.floating();
    Theme::update(cx, |theme| {
        theme.font_family = INTERFACE_FONT.into();
        theme.font_size = px(16. * zoom);
        theme.mono_font_family = look.code_font.family.clone();
        theme.mono_font_size = px(f32::from(settings.editor.font_size) * zoom);
        theme.radius = px(7.);
        theme.motion.duration_fast = FAST.mul_f32(look.motion);
        theme.motion.duration_normal = NORMAL.mul_f32(look.motion);
        theme.motion.duration_slow = SLOW.mul_f32(look.motion);
        theme.radius_lg = px(14.);
        if let Some(highlight) = highlight {
            theme.highlight_theme = Arc::new(highlight);
        }
        let p = &palette;
        let clear = |color: Color, opacity: f32| c(color).opacity(opacity);
        let colors = &mut theme.colors;
        macro_rules! set {
            ($($($field:ident)+ = $value:expr;)+) => { $($(colors.$field = $value;)+)+ };
        }
        set! {
            background tab_active table = c(p.bg);
            foreground popover_foreground sidebar_foreground tab_active_foreground
                accent_foreground sidebar_accent_foreground secondary_foreground
                group_box_foreground button_foreground button_secondary_foreground = c(p.fg);
            muted_foreground tab_foreground table_head_foreground
                description_list_label_foreground = c(p.muted);
            border sidebar_border title_bar_border status_bar_border table_row_border
                window_border = c(p.edge);
            input = c(p.line);
            title_bar tab tab_bar status_bar table_head tab_bar_segmented = c(p.bar);
            sidebar list = c(p.side);
            popover = floating;
            muted skeleton secondary button_secondary button group_box accordion
                description_list_label = c(p.panel);
            secondary_hover secondary_active button_secondary_hover button_secondary_active
                button_hover button_active accent sidebar_accent list_hover table_hover = c(p.hover);
            list_active table_active = c(p.pick);
            list_active_border table_active_border ring drag_border caret link progress_bar
                slider_bar sidebar_primary = c(p.accent);
            link_hover link_active list_highlight_foreground = c(p.accent);
            primary button_primary switch success = c(p.solid);
            primary_hover primary_active button_primary_hover button_primary_active
                success_hover success_active = c(p.solid_hover);
            primary_foreground button_primary_foreground sidebar_primary_foreground
                success_foreground = c(p.on_solid);
            danger button_danger danger_hover danger_active button_danger_hover
                button_danger_active = c(p.bad);
            warning warning_hover warning_active = c(p.warn);
            danger_foreground warning_foreground button_danger_foreground = c(p.bg);
            selection = c(p.select);
            drop_target = clear(p.accent, 0.15);
            scrollbar = transparent_black();
            scrollbar_thumb = clear(p.hint, 0.45);
            scrollbar_thumb_hover = clear(p.hint, 0.7);
            overlay = rgba(0x0000_0073).into();
        }
        colors.switch = c(p.line);
        colors.switch_thumb = c(if look.dark { p.fg } else { p.bg });
        colors.slider_thumb = c(p.fg);
    });
    cx.set_global(look);
}

/// The colors of code in a theme, also in one that the window doesn't use.
pub fn highlight(p: &Palette, dark: bool) -> Option<HighlightTheme> {
    let hex = |color: Color| format!("#{:08x}", color.0);
    let plain = |color: Color| json!({ "color": hex(color) });
    let italic = |color: Color| json!({ "color": hex(color), "font_style": "italic" });
    let bold = |color: Color| json!({ "color": hex(color), "font_weight": 700 });
    let style: HighlightThemeStyle = serde_json::from_value(json!({
        "editor.background": hex(p.bg),
        "editor.foreground": hex(p.code),
        "editor.active_line.background": hex(p.shade),
        "editor.line_number": hex(p.hint),
        "editor.active_line_number": hex(p.fg),
        "editor.invisible": hex(p.line),
        "error": hex(p.bad),
        "warning": hex(p.warn),
        "info": hex(p.accent),
        "success": hex(p.accent),
        "hint": hex(p.hint),
        "syntax": {
            "attribute": plain(p.meta),
            "boolean": plain(p.number),
            "comment": italic(p.comment),
            "comment_doc": italic(p.doc_comment),
            "constant": plain(p.number),
            "constructor": plain(p.type_),
            "emphasis": italic(p.code),
            "emphasis.strong": bold(p.code),
            "enum": plain(p.type_),
            "function": plain(p.func),
            "keyword": plain(p.keyword),
            "label": plain(p.meta),
            "link_text": plain(p.func),
            "link_uri": plain(p.string),
            "number": plain(p.number),
            "operator": plain(p.punct),
            "preproc": plain(p.meta),
            "property": plain(p.code),
            "punctuation": plain(p.punct),
            "punctuation.bracket": plain(p.punct),
            "punctuation.delimiter": plain(p.punct),
            "punctuation.list_marker": plain(p.keyword),
            "punctuation.special": plain(p.meta),
            "string": plain(p.string),
            "string.escape": plain(p.number),
            "string.regex": plain(p.string),
            "string.special": plain(p.string),
            "tag": plain(p.keyword),
            "text.literal": plain(p.string),
            "title": bold(p.keyword),
            "type": plain(p.type_),
            "variable": plain(p.code),
            "variable.special": plain(p.keyword),
            "variant": plain(p.number),
        },
    }))
    .ok()?;
    let mut theme = HighlightTheme::clone(&*if dark {
        HighlightTheme::default_dark()
    } else {
        HighlightTheme::default_light()
    });
    theme.style = style;
    Some(theme)
}

/// The colors of a text of code, which doesn't have to be in an editor.
pub fn colored(language: &str, text: &str, theme: &HighlightTheme) -> Styles {
    let mut highlighter = SyntaxHighlighter::new(language);
    highlighter.update(None, &Rope::from_str(text), None);
    let styles = highlighter.styles(&(0..text.len()), theme).into_iter();
    let found = styles.filter_map(|(range, style)| {
        let style = Style {
            color: u32::from(Rgba::from(style.color?)) >> 8,
            is_italic: style.font_style == Some(FontStyle::Italic),
            is_bold: style
                .font_weight
                .is_some_and(|weight| weight >= FontWeight::BOLD),
        };
        Some((range, style))
    });
    found.collect()
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use gpui_kit::gpui::Hsla;

    use super::{glass, highlight};

    /// While a dialog opens over an element, the mouse leaves it in the middle of a
    /// picture. If that decides whether the element has a place, GPUI ends the app.
    #[test]
    fn the_mouse_only_decides_what_can_be_seen() {
        let mut folders = vec![std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src"
        ))];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap();
                for (place, _) in text.match_indices("hover(") {
                    let rest = &text[place..];
                    let style = &rest[..rest.find('\n').unwrap_or(rest.len())];
                    let moves = ["hidden", "flex", "block", "grid"]
                        .map(|name| [format!(".{name}()"), format!("::{name})")])
                        .concat();
                    let is_fine = !moves.iter().any(|name| style.contains(name));
                    assert!(is_fine, "{}: {style}", path.display());
                }
            }
        }
    }

    #[test]
    fn glass_keeps_its_color_and_the_amount_of_it() {
        for (hue, tint) in [(0., 0), (0.42, 65), (1., 100)] {
            let color = Hsla {
                h: hue,
                s: 0.5,
                l: 0.2,
                a: 1.,
            };
            let glass = glass(color, tint);
            assert_eq!(glass.h.floor() - 2., f32::from(tint));
            assert!((glass.h.fract() - hue).abs() < 0.002);
            assert!(glass.a < 1.);
        }
    }

    #[test]
    fn every_theme_has_colors_for_code() {
        for theme in clover_settings::themes::all() {
            let highlight = highlight(&theme.palette, theme.dark).expect(&theme.id);
            assert!(highlight.style.syntax.keyword.is_some(), "{}", theme.id);
            assert!(highlight.style.editor_background.is_some(), "{}", theme.id);
        }
    }
}
