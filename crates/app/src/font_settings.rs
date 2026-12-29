//! The choice of a font of this computer for the code.

use clover_words::t;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::select::{SearchableVec, Select, SelectEvent, SelectItem, SelectState};
use gpui_kit::{prelude::*, *};

use crate::fonts::{CODE_FONT, CODE_FONTS};
use crate::look::{look, u};
use crate::preferences::{Preferences, change, settings};
use crate::widgets::{code_row, column, quiet_button, text};

/// Parts of the names of fonts whose letters are all equally wide, which is what
/// code needs. Asking every font would take seconds.
const FOR_CODE: [&str; 10] = [
    "mono",
    "code",
    "consol",
    "courier",
    "menlo",
    "monaco",
    "terminal",
    "typewriter",
    "fixed",
    "hack",
];

/// A font in the list, which shows a sample of itself.
#[derive(Clone)]
struct Choice(SharedString);

impl SelectItem for Choice {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.0.clone()
    }

    fn value(&self) -> &SharedString {
        &self.0
    }

    fn render(&self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let look = look(cx);
        // Its name is in the font of the window, since some only have symbols.
        code_row()
            .w_full()
            .gap(u(12.))
            .child(
                text(self.0.clone(), 13., look.fg)
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            )
            .child(
                text("int x = 10;", 12.5, look.muted)
                    .flex_none()
                    .font_family(self.0.clone()),
            )
    }
}

type Fonts = SearchableVec<Choice>;

pub struct FontSettings {
    list: Entity<SelectState<Fonts>>,
    name: Entity<InputState>,
    /// Someone didn't find their font in the list.
    is_writing: bool,
    _events: Vec<Subscription>,
}

/// The fonts that people can choose, with those made for code first.
fn arrange(mut names: Vec<String>) -> Vec<String> {
    let is_for_code = |name: &str| {
        let name = name.to_lowercase();
        FOR_CODE.iter().any(|part| name.contains(part))
    };
    // macOS begins the names of its own hidden fonts with a dot, and Windows those
    // of fonts that stand upright in vertical text with an @.
    names.retain(|name| !name.starts_with(['.', '@']) && !name.trim().is_empty());
    names.retain(|name| CODE_FONTS.iter().all(|font| font.name != name));
    names.sort_by_key(|name| (!is_for_code(name), name.to_lowercase()));
    names.dedup();
    names
}

fn choose(name: &str, cx: &mut App) {
    let name = match name.trim() {
        "" => CODE_FONT,
        name => name,
    };
    change(cx, |values| values.editor.font = name.into());
}

impl FontSettings {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let names = arrange(cx.text_system().all_font_names());
        let fonts = names.into_iter().map(|name| Choice(name.into()));
        let fonts = SearchableVec::new(fonts.collect::<Vec<_>>());
        let list = cx.new(|cx| SelectState::new(fonts, None, window, cx).searchable(true));
        let name = cx.new(|cx| InputState::new(window, cx));
        let events = vec![
            cx.subscribe(&list, |_, _, event: &SelectEvent<Fonts>, cx| {
                if let SelectEvent::Confirm(Some(name)) = event {
                    choose(name, cx);
                }
            }),
            cx.subscribe(&name, |_, name, event: &InputEvent, cx| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    let name = name.read(cx).value();
                    choose(&name, cx);
                }
            }),
            cx.observe_global_in::<Preferences>(window, |this, window, cx| {
                this.follow(window, cx);
                cx.notify();
            }),
        ];
        let mut this = Self {
            list,
            name,
            is_writing: false,
            _events: events,
        };
        this.follow(window, cx);
        // A name that isn't in the list was written, so it is shown like that.
        let font = &settings(cx).editor.font;
        let is_included = CODE_FONTS.iter().any(|it| it.name == font);
        this.is_writing = !is_included && this.list.read(cx).selected_value().is_none();
        this
    }

    /// Shows the font in use, also after another one was chosen elsewhere.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let font = SharedString::from(settings(cx).editor.font.clone());
        self.list.update(cx, |list, cx| {
            if list.selected_value() != Some(&font) {
                list.set_selected_value(&font, window, cx);
            }
        });
        self.name.update(cx, |name, cx| {
            if name.value() != font {
                name.set_value(font, window, cx);
            }
        });
    }
}

impl Render for FontSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let words = match self.is_writing {
            true => t("Choose it from the list"),
            false => t("It isn't in the list"),
        };
        let field = match self.is_writing {
            true => Input::new(&self.name)
                .aria_label(t("Name of the font"))
                .into_any_element(),
            false => Select::new(&self.list)
                .placeholder(t("Fonts of this computer"))
                .search_placeholder(t("Find a font"))
                .accessibility_label(t("Fonts of this computer"))
                .menu_width(u(380.))
                .into_any_element(),
        };
        column()
            .w(u(260.))
            .gap(u(6.))
            .child(field)
            .child(crate::widgets::row().child(
                quiet_button("other-way", "pencil", words, cx).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.is_writing = !this.is_writing;
                        cx.notify();
                    },
                )),
            ))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn fonts_for_code_come_first() {
        let names = [
            "Zapfino",
            "Menlo",
            ".SF NS",
            "Arial",
            "@Meiryo",
            "Courier New",
            "Arial",
        ];
        let names = arrange(names.map(str::to_owned).to_vec());
        assert_eq!(names, ["Courier New", "Menlo", "Arial", "Zapfino"]);
        // Those that the app includes have cards of their own.
        assert!(arrange(vec!["Fira Code".into()]).is_empty());
    }
}
