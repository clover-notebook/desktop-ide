//! The settings, in groups with a search. Every change counts at once.

use clover_settings::colors::CHOICES;
use clover_settings::settings::{ArgumentNames, AutoSave, Motion, Settings as Values, ZOOMS};
use clover_settings::shortcuts::ShortcutSet;
use clover_settings::themes;
use clover_toolchain::compiler::Compiler;
use clover_toolchain::options::{CStandard, CppStandard, Optimization, Strictness};
use clover_words::{Language, t};
use gpui_kit::component::group_box::GroupBoxVariant;
use gpui_kit::component::setting::{
    NumberFieldOptions, SettingField, SettingGroup, SettingItem, SettingPage, Settings,
    SettingsState,
};
use gpui_kit::{prelude::*, *};

use crate::color_settings::ColorSettings;
use crate::compiler_settings::CompilerSettings;
use crate::download_settings::DownloadSettings;
use crate::font_settings::FontSettings;
use crate::fonts::{self, CODE_FONTS};
use crate::libraries::Libraries;
use crate::look::{c, look, u, zoom};
use crate::preferences::{self, change, settings};
use crate::shortcut_settings::ShortcutSettings;
use crate::sides::in_lines;
use crate::snippet_settings::SnippetSettings;
use crate::widgets::{Reachable, column, paragraph, quiet_button, row, text};

/// The pages, in the order of the list.
#[derive(Clone, Copy)]
pub enum Page {
    Appearance,
    Building = 4,
    Shortcuts = 6,
}

/// One setting, for the search over everything.
#[derive(Clone)]
pub struct Setting {
    pub name: SharedString,
    /// Empty when the app is in English.
    pub english: &'static str,
    /// The title of its page.
    pub page: &'static str,
    id: ElementId,
}

pub struct SettingsView {
    state: Entity<SettingsState>,
    colors: Entity<ColorSettings>,
    fonts: Entity<FontSettings>,
    compilers: Entity<CompilerSettings>,
    downloads: Entity<DownloadSettings>,
    snippets: Entity<SnippetSettings>,
    shortcuts: Entity<ShortcutSettings>,
}

/// How many letters fit beside a field, in the smallest window.
const DETAIL: usize = 52;

fn switch(
    title: &'static str,
    detail: &'static str,
    get: fn(&Values) -> bool,
    set: fn(&mut Values, bool),
) -> SettingItem {
    let field = SettingField::switch(
        move |cx| get(settings(cx)),
        move |on, cx| change(cx, |values| set(values, on)),
    );
    let field = field.default_value(get(&Values::default()));
    item(title, detail, field)
}

fn item<F>(title: &'static str, detail: &'static str, field: F) -> SettingItem
where
    F: gpui_kit::component::setting::AnySettingField + 'static,
{
    let item = SettingItem::new(title, field);
    if detail.is_empty() {
        item
    } else {
        item.description(in_lines(detail, DETAIL))
    }
}

fn number(
    title: &'static str,
    detail: &'static str,
    (min, max, step): (f64, f64, f64),
    get: fn(&Values) -> f64,
    set: fn(&mut Values, f64),
) -> SettingItem {
    let field = SettingField::number_input(
        NumberFieldOptions { min, max, step },
        move |cx| get(settings(cx)),
        move |value, cx| change(cx, |values| set(values, value)),
    );
    let field = field.default_value(get(&Values::default()));
    item(title, detail, field)
}

/// One of a few values. The list shows their labels.
fn choice<T: Copy + PartialEq + 'static>(
    title: &'static str,
    detail: &'static str,
    values: Vec<(T, String)>,
    get: fn(&Values) -> T,
    set: fn(&mut Values, T),
) -> SettingItem {
    let options = values
        .iter()
        .enumerate()
        .map(|(index, (_, label))| (index.to_string().into(), label.clone().into()))
        .collect();
    let values: Vec<T> = values.into_iter().map(|(value, _)| value).collect();
    let index_of = move |values: &[T], wanted: T| -> SharedString {
        let index = values.iter().position(|value| *value == wanted);
        index.unwrap_or(0).to_string().into()
    };
    let default = index_of(&values, get(&Values::default()));
    let known = values.clone();
    let field = SettingField::scrollable_dropdown(
        options,
        move |cx| index_of(&known, get(settings(cx))),
        move |index: SharedString, cx| {
            let value = index
                .parse::<usize>()
                .ok()
                .and_then(|index| values.get(index));
            if let Some(&value) = value {
                change(cx, |settings| set(settings, value));
            }
        },
    );
    item(title, detail, field.default_value(default))
}

/// Whether a dictionary is used.
fn dictionary(title: &'static str, id: &'static str) -> SettingItem {
    let field = SettingField::switch(
        move |cx| settings(cx).spelling.languages.iter().any(|it| it == id),
        move |on, cx| {
            change(cx, |values| {
                let languages = &mut values.spelling.languages;
                languages.retain(|it| it != id);
                if on {
                    languages.push(id.to_owned());
                }
            });
        },
    );
    item(title, "", field.default_value(id == "en"))
}

/// A word list of the settings, such as folders, with commas between them.
fn list(
    title: &'static str,
    detail: &'static str,
    get: fn(&mut Values) -> &mut Vec<String>,
) -> SettingItem {
    let field = SettingField::input(
        move |cx| get(&mut settings(cx).clone()).join(", ").into(),
        move |text: SharedString, cx| {
            let words = text
                .split(',')
                .map(str::trim)
                .filter(|word| !word.is_empty());
            let words = words.map(str::to_owned).collect();
            change(cx, |values| *get(values) = words);
        },
    );
    item(title, detail, field.default_value(""))
}

fn labels<T: Copy>(all: &[T], label: fn(T) -> &'static str) -> Vec<(T, String)> {
    all.iter()
        .map(|&value| (value, label(value).to_owned()))
        .collect()
}

fn theme_choice(
    title: &'static str,
    dark: Option<bool>,
    get: fn(&Values) -> &String,
    set: fn(&mut Values, String),
) -> SettingItem {
    let options = themes::all()
        .iter()
        .filter(|theme| dark.is_none_or(|dark| theme.dark == dark))
        .map(|theme| (theme.id.clone().into(), theme.name.clone().into()))
        .collect();
    let field = SettingField::scrollable_dropdown(
        options,
        move |cx| get(settings(cx)).clone().into(),
        move |id: SharedString, cx| change(cx, |values| set(values, id.to_string())),
    );
    item(
        title,
        "",
        field.default_value(get(&Values::default()).clone()),
    )
}

/// Each in its own words, so that people find theirs in any language.
fn language() -> SettingGroup {
    let own = Language::ALL.map(|language| (language.id().into(), language.name().into()));
    let of_system = ("".into(), t("The one of the system").into());
    let field = SettingField::scrollable_dropdown(
        [of_system].into_iter().chain(own).collect(),
        move |cx| settings(cx).appearance.language.clone().into(),
        move |id: SharedString, cx| {
            change(cx, |values| values.appearance.language = id.to_string());
        },
    );
    let choice = item(
        t("Language of the app"),
        t("Your code and the words of compilers and Git stay as they are."),
        field.default_value(String::new()),
    );
    SettingGroup::new()
        .title(t("Language||of the interface"))
        .item(choice)
}

/// Adds a setting that only means something together with another one.
fn when(group: SettingGroup, applies: bool, item: SettingItem) -> SettingGroup {
    match applies {
        true => group.item(item),
        false => group,
    }
}

fn appearance(colors: Entity<ColorSettings>, cx: &App) -> SettingPage {
    let values = &settings(cx).appearance;
    let (follows, has_glass) = (values.follow_system, values.liquid_glass);
    let theme = SettingGroup::new().title(t("Theme")).item(switch(
        t("Follow the system"),
        t("Light by day and dark by night, if your system does that."),
        |values| values.appearance.follow_system,
        |values, on| values.appearance.follow_system = on,
    ));
    let themes = [
        (
            true,
            theme_choice(
                t("Light theme"),
                Some(false),
                |values| &values.appearance.light_theme,
                |values, id| values.appearance.light_theme = id,
            ),
        ),
        (
            true,
            theme_choice(
                t("Dark theme"),
                Some(true),
                |values| &values.appearance.dark_theme,
                |values, id| values.appearance.dark_theme = id,
            ),
        ),
        (
            false,
            theme_choice(
                t("Global theme"),
                None,
                |values| &values.appearance.theme,
                |values, id| values.appearance.theme = id,
            ),
        ),
    ];
    let theme = themes
        .into_iter()
        .fold(theme, |group, (with_system, item)| {
            when(group, with_system == follows, item)
        });
    let names = CHOICES.iter().map(|&(_, name)| t(name)).chain(["VS Code"]);
    let colors = SettingGroup::new()
        .title(t("Your own colors"))
        .item(SettingItem::render(move |_, _, _| colors.clone()).keywords(names));
    let zooms = ZOOMS
        .iter()
        .map(|&zoom| (zoom, format!("{zoom} %")))
        .collect();
    let window = SettingGroup::new()
        .title(t("Window"))
        .item(choice(
            t("Size of everything"),
            "",
            zooms,
            |values| values.appearance.zoom,
            |values, zoom| values.appearance.zoom = zoom,
        ))
        .item(switch(
            t("Liquid glass"),
            t("Menus and other floating windows bend and soften what is behind them."),
            |values| values.appearance.liquid_glass,
            |values, on| values.appearance.liquid_glass = on,
        ));
    let window = when(
        window,
        has_glass,
        number(
            t("Transparency of the glass"),
            t("In percent. Less is easier to read."),
            (0., 90., 5.),
            |values| values.appearance.glass_transparency.into(),
            |values, value| values.appearance.glass_transparency = value as u8,
        ),
    );
    let window = window
        .item(choice(
            t("Movement"),
            t("How fast things open, close and move."),
            vec![
                (Motion::Off, t("None").into()),
                (Motion::Slow, t("Slow").into()),
                (Motion::Normal, t("Normal").into()),
                (Motion::Fast, t("Fast").into()),
            ],
            |values| values.appearance.motion,
            |values, motion| values.appearance.motion = motion,
        ))
        .item(switch(
            t("ASCII art"),
            t("Plants in the empty terminal and hills on the start page."),
            |values| values.appearance.ascii_art,
            |values, on| values.appearance.ascii_art = on,
        ));
    SettingPage::new(t("Appearance"))
        .default_open(true)
        .groups([language(), theme, colors, window])
}

/// Every font shows itself, because a name says little about it.
fn font_cards(cx: &mut App) -> Div {
    fonts::load_all_code_fonts(cx);
    let look = look(cx).clone();
    let chosen = settings(cx).editor.font.clone();
    let cards = CODE_FONTS.iter().map(|font| {
        let on = chosen == font.name;
        let hover = c(look.hover);
        let mut sample = look.code_font.clone();
        sample.family = font.name.into();
        column()
            .id(font.name)
            .w(u(216.))
            .p(u(12.))
            .gap(u(6.))
            .rounded(u(10.))
            .border_1()
            .border_color(c(if on { look.accent } else { look.line }))
            .when(on, |card| card.bg(c(look.accent).opacity(0.1)))
            .when(!on, |card| card.hover(move |style| style.bg(hover)))
            .role(Role::RadioButton)
            .reachable(cx)
            .aria_label(font.name)
            .child(text("if (a != 0) i -> Il1O0;", 13., look.code).font(sample))
            .child(
                row()
                    .gap(u(8.))
                    .child(text(font.name, 12., if on { look.fg } else { look.muted }))
                    .when(font.ligatures, |line| {
                        line.child(text(t("ligatures"), 11., look.hint))
                    }),
            )
            .on_click(move |_, _, cx| {
                change(cx, |values| values.editor.font = font.name.into());
            })
    });
    row().flex_wrap().gap(u(10.)).children(cards)
}

fn editor(fonts: Entity<FontSettings>, cx: &App) -> SettingPage {
    let values = settings(cx);
    let (has_minimap, has_vim) = (values.editor.minimap, values.editor.vim);
    let checks_spelling = values.spelling.check;
    let font = SettingGroup::new()
        .title(t("Font"))
        .item(
            SettingItem::render(|_, _, cx| font_cards(cx))
                .keywords(CODE_FONTS.iter().map(|font| font.name)),
        )
        .item(
            SettingItem::render(move |_, _, cx| {
                let look = look(cx);
                let about = in_lines(
                    t("Any font of this computer. Those made for code come first."),
                    DETAIL,
                );
                row()
                    .items_start()
                    .flex_wrap()
                    .gap(u(12.))
                    .child(
                        column()
                            .flex_1()
                            .min_w(u(220.))
                            .gap(u(4.))
                            .child(text(t("Another font"), 14., look.fg))
                            .child(paragraph(about, 13., look.muted)),
                    )
                    .child(fonts.clone())
            })
            .keywords([t("Another font")]),
        );
    let text = SettingGroup::new()
        .title(t("Text"))
        .item(number(
            t("Font size"),
            "",
            (6., 72., 1.),
            |values| values.editor.font_size.into(),
            |values, value| values.editor.font_size = value as u8,
        ))
        .item(switch(
            t("Ligatures"),
            t("Draw pairs such as != as one symbol."),
            |values| values.editor.ligatures,
            |values, on| values.editor.ligatures = on,
        ))
        .item(switch(
            t("Wrap long lines"),
            "",
            |values| values.editor.wrap,
            |values, on| values.editor.wrap = on,
        ));
    let indentation = SettingGroup::new()
        .title(t("Indentation"))
        .description(in_lines(
            t("For new files. Others keep the one they have."),
            DETAIL,
        ))
        .item(number(
            t("Width"),
            "",
            (1., 16., 1.),
            |values| values.editor.tab_width.into(),
            |values, value| values.editor.tab_width = value as u8,
        ))
        .item(switch(
            t("Spaces instead of tabs"),
            "",
            |values| values.editor.spaces,
            |values, on| values.editor.spaces = on,
        ));
    let around = SettingGroup::new()
        .title(t("Around the code"))
        .item(switch(
            t("Line numbers"),
            "",
            |values| values.editor.line_numbers,
            |values, on| values.editor.line_numbers = on,
        ))
        .item(switch(
            t("Indentation lines"),
            "",
            |values| values.editor.indent_guides,
            |values, on| values.editor.indent_guides = on,
        ))
        .item(choice(
            t("Line after a column"),
            t("Shows how long a line should be at most. If the project has an .editorconfig file with max_line_length, that counts."),
            [0, 80, 100, 120, 140]
                .map(|column: u16| match column {
                    0 => (0, t("None||line").to_owned()),
                    _ => (column, column.to_string()),
                })
                .to_vec(),
            |values| values.editor.ruler,
            |values, column| values.editor.ruler = column,
        ))
        .item(switch(
            t("Show spaces and tabs"),
            "",
            |values| values.editor.show_spaces,
            |values, on| values.editor.show_spaces = on,
        ))
        .item(switch(
            t("Changes since the last commit"),
            t("Green for new lines, yellow for changed ones and red where lines are gone. A click on a mark shows what was there."),
            |values| values.editor.change_marks,
            |values, on| values.editor.change_marks = on,
        ))
        .item(switch(
            t("Who wrote the current line"),
            t("In grey after the code, with the date and the commit. A click opens the commit. Git > This file > Who wrote each line shows it for the whole file."),
            |values| values.editor.line_author,
            |values, on| values.editor.line_author = on,
        ))
        .item(switch(
            t("Compare side by side"),
            t("An earlier version on the left and the text now on the right. When this is off, they share one column."),
            |values| values.editor.compare_side_by_side,
            |values, on| values.editor.compare_side_by_side = on,
        ))
        .item(switch(
            t("First lines stay at the top"),
            t("While you scroll, you see which function, class and loop the code belongs to."),
            |values| values.editor.sticky_lines,
            |values, on| values.editor.sticky_lines = on,
        ))
        .item(switch(
            t("Minimap"),
            t("A small picture of the file beside the scrollbar."),
            |values| values.editor.minimap,
            |values, on| values.editor.minimap = on,
        ));
    let around = when(
        around,
        has_minimap,
        number(
            t("Transparency of the minimap"),
            t("In percent."),
            (0., 90., 5.),
            |values| values.editor.minimap_transparency.into(),
            |values, value| values.editor.minimap_transparency = value as u8,
        ),
    );
    let help = SettingGroup::new()
        .title(t("Help while you type"))
        .item(switch(
            t("Offer names"),
            t("The rest of what you type. Ctrl and Space ask for it at any time."),
            |values| values.editor.completion,
            |values, on| values.editor.completion = on,
        ))
        .item(switch(
            t("Explain names"),
            t("When the pointer stays on one."),
            |values| values.editor.hover_info,
            |values, on| values.editor.hover_info = on,
        ))
        .item(switch(
            t("Show parameters"),
            t("What a function wants while you call it. Ctrl, Shift and Space ask for it at any time."),
            |values| values.editor.parameter_hints,
            |values, on| values.editor.parameter_hints = on,
        ))
        .item(switch(
            t("Show mistakes"),
            t("Before you build. When this is off, they appear after a build."),
            |values| values.editor.live_problems,
            |values, on| values.editor.live_problems = on,
        ))
        .item(choice(
            t("Names of parameters in calls"),
            t("Shown before a value, such as width: before a 3. They aren't part of the file."),
            vec![
                (
                    ArgumentNames::PlainValues,
                    t("Before numbers, texts and the like").into(),
                ),
                (ArgumentNames::Always, t("Before every value").into()),
                (ArgumentNames::Never, t("Never").into()),
            ],
            |values| values.editor.argument_names,
            |values, when| values.editor.argument_names = when,
        ))
        .item(switch(
            t("Mark every use of the name at the cursor"),
            t("Places that change it are marked more strongly."),
            |values| values.editor.mark_uses,
            |values, on| values.editor.mark_uses = on,
        ))
        .item(switch(
            t("Show colors that are written in code"),
            t("The numbers of a color stand on that color. A right click changes it."),
            |values| values.editor.show_colors,
            |values, on| values.editor.show_colors = on,
        ))
        .item(switch(
            t("Mark hidden and misleading characters"),
            t("Those that can't be seen, that turn the text around, or that only look like a usual one."),
            |values| values.editor.hidden_letters,
            |values, on| values.editor.hidden_letters = on,
        ))
        .item(switch(
            t("Color names by what they are"),
            t("Macros, fields and parameters get colors of their own."),
            |values| values.editor.color_by_meaning,
            |values, on| values.editor.color_by_meaning = on,
        ))
        .item(switch(
            t("Fade code that isn't compiled"),
            t("What an #if or #ifdef leaves out with the options of now."),
            |values| values.editor.fade_left_out,
            |values, on| values.editor.fade_left_out = on,
        ))
        .item(switch(
            t("Give advice"),
            t("What could be better in code without mistakes, by Clang-Tidy. A project chooses more or less of it in its settings."),
            |values| values.editor.advice,
            |values, on| values.editor.advice = on,
        ));
    let vim = SettingGroup::new()
        .title("Vim")
        .item(switch(
            t("Vim keys"),
            t("Modes, motions, registers, macros and the line after a colon, in files and in the cells of notebooks."),
            |values| values.editor.vim,
            |values, on| values.editor.vim = on,
        ));
    let vim = when(
        vim,
        has_vim,
        switch(
            t("Ctrl keys of Vim"),
            t(
                "Ctrl D, U, F, B, O, R, V, W and a few more do what they do in Vim. When this is off, they belong to the app.",
            ),
            |values| values.editor.vim_ctrl,
            |values, on| values.editor.vim_ctrl = on,
        ),
    );
    let vim = when(
        vim,
        has_vim,
        switch(
            t("Share the clipboard"),
            t(
                "What y and d take is also for other programs, and p takes what they copied. Without this, use the register +.",
            ),
            |values| values.editor.vim_clipboard,
            |values, on| values.editor.vim_clipboard = on,
        ),
    );
    let spelling = SettingGroup::new()
        .title(t("Spelling"))
        .item(switch(
            t("Check spelling"),
            t("In comments, Markdown and notes. “Show corrections” in the Edit menu offers other words."),
            |values| values.spelling.check,
            |values, on| values.spelling.check = on,
        ));
    let words = [
        dictionary(t("American English"), "en"),
        dictionary(t("British English"), "en-GB"),
        dictionary(t("French"), "fr"),
        list(
            t("Your words"),
            t("Names and others that are right, with commas between them."),
            |values| &mut values.spelling.words,
        ),
    ];
    let spelling = words
        .into_iter()
        .fold(spelling, |group, item| when(group, checks_spelling, item));
    SettingPage::new(t("Editor")).groups([font, text, indentation, help, spelling, around, vim])
}

fn files() -> SettingPage {
    let saving = SettingGroup::new()
        .title(t("Saving"))
        .item(choice(
            t("Save by itself"),
            t("Unsaved text survives a crash in any case."),
            vec![
                (AutoSave::AfterTyping, t("One second after typing").into()),
                (AutoSave::WhenLeaving, t("When you leave the file").into()),
                (AutoSave::Off, t("Never").into()),
            ],
            |values| values.files.auto_save,
            |values, when| values.files.auto_save = when,
        ))
        .item(switch(
            t("Format C and C++"),
            t("Only when you save yourself. The style comes from the project's .clang-format file, if it has one."),
            |values| values.editor.format_on_save,
            |values, on| values.editor.format_on_save = on,
        ))
        .item(switch(
            t("Remove spaces at the ends of lines"),
            t("Only when you save yourself, so the cursor never jumps while you write."),
            |values| values.files.trim_spaces,
            |values, on| values.files.trim_spaces = on,
        ))
        .item(switch(
            t("End files with an empty line"),
            t("Only when you save yourself."),
            |values| values.files.final_line,
            |values, on| values.files.final_line = on,
        ));
    let start = SettingGroup::new()
        .title(t("Start"))
        .item(switch(
            t("Open what was open last time"),
            "",
            |values| values.files.reopen,
            |values, on| values.files.reopen = on,
        ))
        .item(switch(
            t("Look for a new version"),
            t("Asks GitHub once a day and sends nothing about you or your files. Nothing is installed by itself."),
            |values| values.files.look_for_updates,
            |values, on| values.files.look_for_updates = on,
        ))
        .item(switch(
            t("Look for new commits"),
            t("Asks the server of the open project every few minutes while you use the app. Nothing is pulled by itself."),
            |values| values.files.look_for_commits,
            |values, on| values.files.look_for_commits = on,
        ));
    SettingPage::new(t("Files")).groups([saving, start])
}

fn build(compilers: Entity<CompilerSettings>, downloads: Entity<DownloadSettings>) -> SettingPage {
    let compiler = SettingGroup::new().title(t("Compiler")).item(
        SettingItem::render(move |_, _, _| compilers.clone())
            .keywords(["compiler", "gcc", "clang"]),
    );
    let language = SettingGroup::new()
        .title(t("Language"))
        .item(choice(
            t("Standard of C"),
            "",
            labels(CStandard::ALL, CStandard::label),
            |values| values.build.options.c_standard,
            |values, standard| values.build.options.c_standard = standard,
        ))
        .item(choice(
            t("Standard of C++"),
            "",
            labels(CppStandard::ALL, CppStandard::label),
            |values| values.build.options.cpp_standard,
            |values, standard| values.build.options.cpp_standard = standard,
        ));
    let warnings = Strictness::ALL
        .iter()
        .map(|&level| (level, format!("{}: {}", level.label(), level.detail())))
        .collect();
    let programs = SettingGroup::new()
        .title(t("Programs"))
        .item(choice(
            t("Warnings"),
            "",
            warnings,
            |values| values.build.options.strictness,
            |values, level| values.build.options.strictness = level,
        ))
        .item(choice(
            t("Speed of programs"),
            t("Faster programs take longer to build."),
            labels(Optimization::ALL, Optimization::label),
            |values| values.build.options.optimization,
            |values, level| values.build.options.optimization = level,
        ))
        .item(switch(
            t("Always run with checks"),
            t("Stops at the first mistake with memory or arithmetic. Programs are slower."),
            |values| values.build.options.checks,
            |values, on| values.build.options.checks = on,
        ));
    let kept = SettingGroup::new().title(t("Downloads")).item(
        SettingItem::render(move |_, _, _| downloads.clone()).keywords([
            "downloads",
            "libraries",
            "folder",
            "disk",
            "cmake",
            "ninja",
        ]),
    );
    let more = SettingGroup::new()
        .title(t("For special projects"))
        .description(in_lines(t("Several are divided by commas."), DETAIL))
        .item(list(t("Folders for #include"), "", |values| {
            &mut values.build.options.include_folders
        }))
        .item(list(
            t("Values for #define"),
            t("Such as DEBUG=1."),
            |values| &mut values.build.options.defines,
        ))
        .item(list(
            t("Libraries to link"),
            t("Such as sqlite3."),
            |values| &mut values.build.options.libraries,
        ))
        .item(list(t("Other compiler options"), "", |values| {
            &mut values.build.options.extra
        }));
    SettingPage::new(t("Building||settings")).groups([compiler, language, programs, kept, more])
}

fn snippets(own: Entity<SnippetSettings>) -> SettingPage {
    let list = SettingGroup::new().title(t("Your snippets")).item(
        SettingItem::render(move |_, _, _| own.clone()).keywords([
            "snippet",
            "template",
            "abbreviation",
        ]),
    );
    SettingPage::new(t("Snippets")).group(list)
}

fn terminal() -> SettingPage {
    let shell = SettingField::input(
        |cx| settings(cx).terminal.shell.clone().into(),
        |path: SharedString, cx| change(cx, |values| values.terminal.shell = path.to_string()),
    );
    let group = SettingGroup::new()
        .item(item(
            t("Shell"),
            t("The program behind a new terminal. Empty means the usual one of your system."),
            shell.default_value(""),
        ))
        .item(number(
            t("Font size"),
            "",
            (6., 72., 1.),
            |values| values.terminal.font_size.into(),
            |values, value| values.terminal.font_size = value as u8,
        ))
        .item(number(
            t("Lines to keep"),
            t("How far back you can scroll."),
            (0., 1_000_000., 1000.),
            |values| values.terminal.history.into(),
            |values, value| values.terminal.history = value as u32,
        ))
        .item(switch(
            t("Start each run with an empty terminal"),
            "",
            |values| values.terminal.clear,
            |values, on| values.terminal.clear = on,
        ));
    SettingPage::new(t("Terminal")).group(group)
}

fn shortcuts(own: Entity<ShortcutSettings>) -> SettingPage {
    let set = SettingGroup::new().item(choice(
        t("Shortcuts like in"),
        "",
        labels(&ShortcutSet::ALL, ShortcutSet::label),
        |values| values.shortcuts.set,
        |values, set| values.shortcuts.set = set,
    ));
    let all = SettingGroup::new()
        .title(t("All shortcuts"))
        .description(in_lines(
            t("Click a command and press the keys that you want for it."),
            DETAIL,
        ))
        .item(SettingItem::render(move |_, _, _| own.clone()).keywords(["keys", "keyboard"]));
    SettingPage::new(t("Shortcuts")).groups([set, all])
}

impl SettingsView {
    pub fn new(libraries: Entity<Libraries>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            state: cx.new(|cx| SettingsState::new(window, cx)),
            colors: cx.new(|cx| ColorSettings::new(window, cx)),
            fonts: cx.new(|cx| FontSettings::new(window, cx)),
            compilers: cx.new(|cx| CompilerSettings::new(window, cx)),
            downloads: cx.new(|cx| DownloadSettings::new(libraries, cx)),
            snippets: cx.new(SnippetSettings::new),
            shortcuts: cx.new(|cx| ShortcutSettings::new(window, cx)),
        }
    }

    pub fn set_compilers(&mut self, found: Vec<Compiler>, cx: &mut Context<Self>) {
        self.compilers.update(cx, |list, cx| {
            list.found = found;
            cx.notify();
        });
    }

    fn pages(&self, cx: &App) -> [(&'static str, SettingPage); 7] {
        [
            (t("Appearance"), appearance(self.colors.clone(), cx)),
            (t("Editor"), editor(self.fonts.clone(), cx)),
            (t("Snippets"), snippets(self.snippets.clone())),
            (t("Files"), files()),
            (
                t("Building||settings"),
                build(self.compilers.clone(), self.downloads.clone()),
            ),
            (t("Terminal"), terminal()),
            (t("Shortcuts"), shortcuts(self.shortcuts.clone())),
        ]
    }

    /// Every setting that can be changed now.
    pub fn all(&self, cx: &App) -> Vec<Setting> {
        let pages = self.pages(cx).into_iter();
        let all = pages.flat_map(|(title, mut page)| {
            let items = page.name_items().into_iter();
            items.map(move |(name, id)| Setting {
                english: clover_words::english(&name).unwrap_or_default(),
                name,
                page: title,
                id,
            })
        });
        all.collect()
    }

    pub fn reveal(&mut self, setting: &Setting, cx: &mut Context<Self>) {
        self.state
            .update(cx, |state, cx| state.reveal_item(setting.id.clone(), cx));
    }

    pub fn show(&mut self, page: Page, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            state.set_selected_index(
                gpui_kit::component::setting::SelectIndex {
                    page_ix: page as usize,
                    group_ix: None,
                },
                cx,
            );
        });
    }
}

impl Render for SettingsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let open = quiet_button(
            "settings-file",
            "file-braces",
            t("Open the settings file"),
            cx,
        )
        .on_click(|_, window, cx| {
            window.dispatch_action(
                Box::new(crate::workbench::OpenPath(preferences::path())),
                cx,
            );
        });
        let mut pages = self.pages(cx);
        for (_, page) in &mut pages {
            page.name_items();
        }
        let pages = pages.map(|(_, page)| page);
        column()
            .size_full()
            .bg(c(look.bg))
            .child(
                Settings::new("settings")
                    .state(&self.state)
                    .accessibility_label(t("Settings"))
                    .sidebar_width(px(210. * zoom(cx)))
                    .with_group_variant(GroupBoxVariant::Outline)
                    .pages(pages),
            )
            .child(
                row()
                    .h(u(46.))
                    .flex_none()
                    .px(u(16.))
                    .border_t_1()
                    .border_color(c(look.edge))
                    .child(div().flex_1())
                    .child(open),
            )
    }
}
