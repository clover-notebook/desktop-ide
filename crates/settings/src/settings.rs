//! The settings and their defaults. Each is described once, in the window that
//! shows them. Never rename a field: people have it in their file.

use std::collections::BTreeMap;

use clover_toolchain::options::Options;
use serde::{Deserialize, Serialize};

use crate::colors;
use crate::shortcuts::ShortcutSet;
use crate::themes::{self, Color, Palette, Theme};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub appearance: Appearance,
    pub editor: Editor,
    pub spelling: Spelling,
    pub files: Files,
    pub build: Build,
    pub terminal: Terminal,
    pub print: Print,
    pub shortcuts: Shortcuts,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    /// Such as `fr`, or nothing for the language of the system.
    pub language: String,
    pub follow_system: bool,
    pub light_theme: String,
    pub dark_theme: String,
    /// The theme if it doesn't follow the system.
    pub theme: String,
    /// The user's own colors on top of every theme, such as `"accent": "#ff8800"`.
    pub colors: BTreeMap<String, String>,
    /// The same for single themes, by their id. These win.
    pub theme_colors: BTreeMap<String, BTreeMap<String, String>>,
    /// Percent.
    pub zoom: u16,
    pub liquid_glass: bool,
    pub glass_transparency: u8,
    pub motion: Motion,
    /// Plants in the empty terminal and the scenes of the start page.
    pub ascii_art: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Motion {
    Off,
    Slow,
    #[default]
    Normal,
    Fast,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Editor {
    pub font: String,
    pub font_size: u8,
    /// Draw pairs such as `!=` as one symbol.
    pub ligatures: bool,
    pub tab_width: u8,
    pub spaces: bool,
    pub wrap: bool,
    pub line_numbers: bool,
    pub indent_guides: bool,
    pub show_spaces: bool,
    /// The first lines of what is around the visible code stay at the top.
    pub sticky_lines: bool,
    /// After which column a line is drawn, or 0 for none.
    pub ruler: u16,
    pub minimap: bool,
    pub minimap_transparency: u8,
    pub completion: bool,
    pub hover_info: bool,
    pub live_problems: bool,
    /// Every use of the name at the cursor is marked.
    pub mark_uses: bool,
    /// Which values in a call have the name of their parameter before them.
    pub argument_names: ArgumentNames,
    /// Macros, fields and parameters have colors of their own.
    pub color_by_meaning: bool,
    /// Colors that are written in code stand on their own color.
    pub show_colors: bool,
    /// Characters that nobody sees, or that only look like the usual ones, are marked.
    pub hidden_letters: bool,
    /// Code that an `#if` leaves out is paler.
    pub fade_left_out: bool,
    /// What Clang-Tidy says about code without mistakes.
    pub advice: bool,
    pub parameter_hints: bool,
    pub format_on_save: bool,
    pub compare_side_by_side: bool,
    /// What differs from the last commit, beside the lines.
    pub change_marks: bool,
    /// Who wrote the line of the cursor, after its code.
    pub line_author: bool,
    /// The keys of Vim.
    pub vim: bool,
    /// With them, keys such as Ctrl D do what they do in Vim, not in the app.
    pub vim_ctrl: bool,
    /// What Vim copies and pastes is what other programs do.
    pub vim_clipboard: bool,
}

/// The words in comments and texts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spelling {
    pub check: bool,
    /// The dictionaries: `en`, `en-GB` and `fr`. A word is right if one has it.
    pub languages: Vec<String>,
    /// The person's own words.
    pub words: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArgumentNames {
    Never,
    /// Before numbers, texts and other values that don't say what they are for.
    #[default]
    PlainValues,
    Always,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoSave {
    Off,
    #[default]
    AfterTyping,
    WhenLeaving,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Files {
    pub auto_save: AutoSave,
    pub reopen: bool,
    pub look_for_updates: bool,
    /// Whether the server of the open project has newer commits.
    pub look_for_commits: bool,
    pub trim_spaces: bool,
    pub final_line: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Build {
    /// The path of a compiler, or nothing for the best one found.
    pub compiler: String,
    /// The places of compilers that the app doesn't find by itself.
    pub own_compilers: Vec<String>,
    /// The folder for libraries, CMake and Ninja, or nothing for the usual one. The app
    /// moves them when it is changed in the settings page, not in the file.
    pub downloads: String,
    /// The setup window was shown, so it doesn't open by itself again.
    pub setup_done: bool,
    #[serde(flatten)]
    pub options: Options,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Terminal {
    /// Nothing means the shell of the system.
    pub shell: String,
    pub font_size: u8,
    pub history: u32,
    /// Empty the terminal before each run.
    pub clear: bool,
}

/// The choices of the window that prints code.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Print {
    pub design: Design,
    pub colors: Inks,
    pub paper: Paper,
    pub landscape: bool,
    /// In points, as in a word processor.
    pub text_size: f32,
    pub border: bool,
    pub line_numbers: bool,
    pub file_names: bool,
    /// The title and the date at the top of each page.
    pub header: bool,
    pub page_numbers: bool,
    pub title_page: bool,
    pub contents: bool,
    /// Each file starts on a page of its own.
    pub new_pages: bool,
    /// For the title page.
    pub author: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Design {
    #[default]
    Clover,
    Simple,
    Window,
    Listing,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Inks {
    #[default]
    Light,
    Dark,
    /// For a printer without colors.
    Mono,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Paper {
    #[default]
    A4,
    Letter,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shortcuts {
    pub set: ShortcutSet,
    /// The user's own keys, by command.
    pub custom: BTreeMap<String, Vec<String>>,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            language: String::new(),
            follow_system: true,
            light_theme: "light".into(),
            dark_theme: "gray".into(),
            theme: "gray".into(),
            colors: BTreeMap::new(),
            theme_colors: BTreeMap::new(),
            zoom: 100,
            liquid_glass: true,
            glass_transparency: 45,
            motion: Motion::default(),
            ascii_art: true,
        }
    }
}

impl Default for Editor {
    fn default() -> Self {
        Self {
            font: "JetBrains Mono".into(),
            font_size: 14,
            ligatures: false,
            tab_width: 4,
            spaces: true,
            wrap: false,
            line_numbers: true,
            indent_guides: true,
            show_spaces: false,
            sticky_lines: true,
            ruler: 0,
            minimap: true,
            minimap_transparency: 20,
            completion: true,
            hover_info: true,
            live_problems: true,
            mark_uses: true,
            show_colors: true,
            hidden_letters: true,
            argument_names: ArgumentNames::default(),
            color_by_meaning: true,
            fade_left_out: true,
            advice: true,
            parameter_hints: true,
            format_on_save: false,
            compare_side_by_side: true,
            change_marks: true,
            line_author: true,
            vim: false,
            vim_ctrl: true,
            vim_clipboard: false,
        }
    }
}

impl Default for Spelling {
    fn default() -> Self {
        Self {
            check: false,
            languages: vec!["en".into()],
            words: Vec::new(),
        }
    }
}

impl Default for Files {
    fn default() -> Self {
        Self {
            auto_save: AutoSave::default(),
            reopen: true,
            look_for_updates: true,
            look_for_commits: true,
            trim_spaces: false,
            final_line: false,
        }
    }
}

impl Default for Terminal {
    fn default() -> Self {
        Self {
            shell: String::new(),
            font_size: 13,
            history: 10_000,
            clear: true,
        }
    }
}

impl Default for Print {
    fn default() -> Self {
        Self {
            design: Design::default(),
            colors: Inks::default(),
            paper: Paper::default(),
            landscape: false,
            text_size: 9.,
            border: true,
            line_numbers: true,
            file_names: true,
            header: true,
            page_numbers: true,
            title_page: false,
            contents: true,
            new_pages: true,
            author: String::new(),
        }
    }
}

pub const ZOOMS: [u16; 9] = [70, 80, 90, 100, 110, 125, 150, 175, 200];

impl Settings {
    /// Brings numbers that someone wrote by hand into a range that works.
    pub fn sane(mut self) -> Self {
        self.appearance.zoom = self.appearance.zoom.clamp(50, 300);
        self.appearance.glass_transparency = self.appearance.glass_transparency.min(90);
        self.editor.font_size = self.editor.font_size.clamp(6, 72);
        self.editor.tab_width = self.editor.tab_width.clamp(1, 16);
        self.editor.minimap_transparency = self.editor.minimap_transparency.min(90);
        self.terminal.font_size = self.terminal.font_size.clamp(6, 72);
        self.terminal.history = self.terminal.history.min(1_000_000);
        // Also for what isn't a number.
        let size = self.print.text_size;
        self.print.text_size = if size >= 6. { size.min(14.) } else { 9. };
        self
    }

    pub fn theme(&self, system_is_dark: bool) -> &'static Theme {
        let look = &self.appearance;
        let (id, fallback) = match (look.follow_system, system_is_dark) {
            (true, true) => (&look.dark_theme, "gray"),
            (true, false) => (&look.light_theme, "light"),
            (false, _) => (&look.theme, "gray"),
        };
        themes::find(id)
            .or_else(|| themes::find(fallback))
            .expect("the fallbacks are built in")
    }

    /// The colors of the theme with the user's own, and whether they are dark.
    pub fn palette(&self, system_is_dark: bool) -> (bool, Palette) {
        let theme = self.theme(system_is_dark);
        let mut own = self.appearance.colors.clone();
        if let Some(more) = self.appearance.theme_colors.get(&theme.id) {
            own.extend(more.clone());
        }
        colors::resolve(theme, &own)
    }

    /// Changes one color of a theme, or takes it back.
    pub fn set_color(&mut self, theme: &str, key: &str, color: Option<Color>) {
        let all = &mut self.appearance.theme_colors;
        let own = all.entry(theme.to_owned()).or_default();
        match color {
            Some(color) => own.insert(key.to_owned(), color.text()),
            None => own.remove(key),
        };
        all.retain(|_, own| !own.is_empty());
    }

    pub fn zoomed(&self, steps: i8) -> u16 {
        let now = self.appearance.zoom;
        match steps {
            1.. => ZOOMS.into_iter().find(|zoom| *zoom > now).unwrap_or(now),
            0 => 100,
            _ => ZOOMS
                .into_iter()
                .rev()
                .find(|zoom| *zoom < now)
                .unwrap_or(now),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chooses_the_theme() {
        let mut settings = Settings::default();
        assert_eq!(settings.theme(true).id, "gray");
        assert_eq!(settings.theme(false).id, "light");
        settings.appearance.follow_system = false;
        settings.appearance.theme = "nord".into();
        assert_eq!(settings.theme(false).id, "nord");
        settings.appearance.theme = "gone".into();
        assert_eq!(settings.theme(false).id, "gray");
        settings.appearance.colors = BTreeMap::from([
            ("accent".into(), "#ff8800".into()),
            ("bg".into(), "red".into()),
        ]);
        assert_eq!(settings.palette(true).1.accent, Color(0xff88_00ff));
        assert_eq!(settings.palette(true).1.bg, settings.theme(true).palette.bg);
    }

    #[test]
    fn zooms_in_steps() {
        let mut settings = Settings::default();
        assert_eq!((settings.zoomed(1), settings.zoomed(-1)), (110, 90));
        settings.appearance.zoom = 200;
        assert_eq!((settings.zoomed(1), settings.zoomed(0)), (200, 100));
    }

    #[test]
    fn each_theme_has_its_own_colors() {
        let mut settings = Settings::default();
        settings.set_color("gray", "accent", Color::parse("#ff8800"));
        assert_eq!(settings.palette(true).1.solid, Color(0xff88_00ff));
        settings.appearance.theme = "nord".into();
        let nord = themes::find("nord").unwrap().palette;
        settings.appearance.follow_system = false;
        assert_eq!(settings.palette(true).1, nord);
        settings.set_color("gray", "accent", None);
        assert!(settings.appearance.theme_colors.is_empty());
    }
}
