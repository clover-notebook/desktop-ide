//! Asks once which C or C++ someone writes and how strict the compiler should be,
//! and shows on an example what that means.

use std::ops::Range;
use std::rc::Rc;

use clover_toolchain::advice::{self, Sample};
use clover_toolchain::language::Language;
use clover_toolchain::options::{Options, Strictness};
use clover_words::{plural, t};
use gpui_kit::component::highlighter::SyntaxHighlighter;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Rope, WindowExt};
use gpui_kit::{prelude::*, *};

use crate::explanation::{Explanation, Part};
use crate::look::{Look, c, look, u, zoom};
use crate::preferences::{change, settings};
use crate::sides::Sides;
use crate::widgets::Titled;
use crate::widgets::code_row;
use crate::widgets::{column, icon, main_button, paragraph, quiet_button, row, text};

type Next = Rc<dyn Fn(&mut Window, &mut App)>;

struct Card {
    name: SharedString,
    content: Div,
    /// Stands out a little, also while another one is chosen.
    is_recommended: bool,
}

/// More than any language has standards on offer.
const MOST_CARDS: usize = 8;

pub fn open(language: Language, window: &mut Window, cx: &mut App) {
    open_and_then(language, |_, _| {}, window, cx);
}

/// `chosen` runs once the choices are saved, and never if someone skips them.
pub fn open_and_then(
    language: Language,
    chosen: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let then: Next = Rc::new(chosen);
    // Closing the window is an answer too, so it never opens by itself again.
    change(cx, |values| values.build.setup_done = true);
    let setup = cx.new(|cx| Setup::new(language, cx));
    let first = setup.read(cx).focus_of_standard();
    window.open_dialog(cx, move |dialog, _, cx| {
        let (chosen, also) = (setup.clone(), then.clone());
        dialog
            .w(px(800. * zoom(cx)))
            .titled(t("Make Clover Notebook yours"))
            .child(setup.clone())
            .footer(footer(&setup, &then, cx))
            .on_ok(move |_, window, cx| {
                keep(&chosen, cx);
                also(window, cx);
                true
            })
    });
    window.defer(cx, move |window, cx| window.focus(&first, cx));
}

/// Saves what this window asks for. Other options can have changed since.
fn keep(chosen: &Entity<Setup>, cx: &mut App) {
    let chosen = chosen.read(cx).options.clone();
    change(cx, |values| {
        let options = &mut values.build.options;
        options.c_standard = chosen.c_standard;
        options.cpp_standard = chosen.cpp_standard;
        options.strictness = chosen.strictness;
    });
}

fn footer(setup: &Entity<Setup>, then: &Next, cx: &App) -> Div {
    let look = look(cx);
    let (setup, then) = (setup.clone(), then.clone());
    row()
        .w_full()
        .gap(u(8.))
        .pt(u(6.))
        .child(
            paragraph(
                t("You can change all of this later in Settings, Building."),
                12.,
                look.muted,
            )
            .flex_1()
            .min_w_0(),
        )
        .child(
            quiet_button("skip", "", t("Skip"), cx)
                .on_click(|_, window, cx| window.close_dialog(cx)),
        )
        .child(
            main_button("start", "", t("Start coding"), cx).on_click(move |_, window, cx| {
                keep(&setup, cx);
                then(window, cx);
                window.close_dialog(cx);
            }),
        )
}

struct Setup {
    language: Language,
    options: Options,
    standards: Vec<FocusHandle>,
    levels: Vec<FocusHandle>,
}

impl Setup {
    fn new(language: Language, cx: &mut Context<Self>) -> Self {
        let handles = |count| (0..count).map(|_| cx.focus_handle()).collect();
        Self {
            language,
            standards: handles(MOST_CARDS),
            levels: handles(Strictness::ALL.len()),
            options: settings(cx).build.options.clone(),
        }
    }

    fn position_of_standard(&self) -> usize {
        let current = self.options.standard(self.language);
        let iso = advice::with_gnu(current, false);
        let choices = advice::choices(self.language, current);
        let found = choices.iter().position(|choice| choice.id == iso);
        found.unwrap_or(0)
    }

    fn focus_of_standard(&self) -> FocusHandle {
        self.standards[self.position_of_standard()].clone()
    }

    fn choose_standard(&mut self, iso: &str, gnu: bool, cx: &mut Context<Self>) {
        let id = advice::with_gnu(iso, gnu);
        self.options.set_standard(self.language, &id);
        cx.notify();
    }

    /// Cards of which one is chosen. The arrow keys go through them and Tab
    /// leaves them, as with every group of this kind.
    fn cards(
        &self,
        group: &'static str,
        focus: &[FocusHandle],
        chosen: usize,
        contents: Vec<Card>,
        choose: fn(&mut Self, usize, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) -> Div {
        let look = look(cx).clone();
        let count = contents.len();
        let cards = contents.into_iter().enumerate().map(|(index, card)| {
            let (name, content) = (card.name, card.content);
            let on = index == chosen;
            let hover = c(look.hover);
            let all: Vec<_> = focus[..count].to_vec();
            let badge = card.is_recommended.then(|| {
                row().absolute().top(u(-9.)).end(u(10.)).child(
                    text(t("Recommended"), 11., look.accent)
                        .px(u(7.))
                        .rounded(u(8.))
                        .border_1()
                        .border_color(c(look.accent).opacity(0.45))
                        .bg(cx.theme().background),
                )
            });
            let choice = content
                .id((group, index))
                .track_focus(&focus[index].clone().tab_stop(on))
                .flex_1()
                .p(u(12.))
                .gap(u(5.))
                .rounded(u(10.))
                .border_1()
                .border_color(match (on, card.is_recommended) {
                    (true, _) => c(look.accent),
                    (false, true) => c(look.accent).opacity(0.45),
                    (false, false) => c(look.line),
                })
                .when(on, |card| card.bg(c(look.accent).opacity(0.1)))
                .when(!on, |card| card.hover(move |style| style.bg(hover)))
                .focus_visible(|style| style.border_color(c(look.fg)))
                .role(Role::RadioButton)
                .aria_label(name)
                .aria_toggled(on.into())
                .on_click(cx.listener(move |this, _, _, cx| choose(this, index, cx)))
                .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                    let next = match event.keystroke.key.as_str() {
                        "left" | "up" => (index + count - 1) % count,
                        "right" | "down" => (index + 1) % count,
                        _ => return,
                    };
                    cx.stop_propagation();
                    window.focus(&all[next], cx);
                    choose(this, next, cx);
                }));
            // A border is drawn over what is inside of it, so the badge is beside.
            let place = column().relative().flex_1().min_w(u(128.));
            place.child(choice).children(badge)
        });
        div().flex().flex_wrap().gap(u(8.)).children(cards)
    }

    fn standards(&self, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let choices = advice::choices(self.language, self.options.standard(self.language));
        let contents = choices.iter().map(|choice| {
            let year = choice
                .year
                .map(|year| text(year.to_string(), 12., look.muted));
            let card = column()
                .child(
                    row()
                        .justify_between()
                        .child(text(choice.label, 14., look.fg).font_weight(FontWeight::SEMIBOLD))
                        .children(year),
                )
                .child(paragraph(choice.detail, 12., look.muted));
            Card {
                name: match choice.is_recommended {
                    true => format!("{}, {}", choice.label, t("Recommended")).into(),
                    false => choice.label.into(),
                },
                content: card,
                is_recommended: choice.is_recommended,
            }
        });
        self.cards(
            "standard",
            &self.standards,
            self.position_of_standard(),
            contents.collect(),
            |this, index, cx| {
                let current = this.options.standard(this.language);
                let iso = advice::choices(this.language, current)[index].id;
                this.choose_standard(iso, advice::is_gnu(current), cx);
            },
            cx,
        )
    }

    fn levels(&self, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let contents = Strictness::ALL.iter().enumerate().map(|(index, level)| {
            let card = column()
                .child(
                    row()
                        .justify_between()
                        .child(text(level.label(), 14., look.fg).font_weight(FontWeight::SEMIBOLD))
                        .child(lucky_clover(index + 1, &look)),
                )
                .child(paragraph(level.detail(), 12., look.muted));
            Card {
                name: level.label().into(),
                content: card,
                is_recommended: false,
            }
        });
        self.cards(
            "level",
            &self.levels,
            self.options.strictness as usize,
            contents.collect(),
            |this, index, cx| {
                this.options.strictness = Strictness::ALL[index];
                cx.notify();
            },
            cx,
        )
    }

    fn languages(&self, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let button = |language, name: &'static str| {
            let on = self.language == language;
            row()
                .id(name)
                .justify_center()
                .h(u(26.))
                .w(u(48.))
                .rounded(u(7.))
                .when(on, |button| button.bg(c(look.accent).opacity(0.16)))
                .role(Role::RadioButton)
                .aria_label(name)
                .aria_toggled(on.into())
                .tab_index(0)
                .focus_visible(|style| style.border_1().border_color(c(look.fg)))
                .child(text(name, 13., if on { look.fg } else { look.muted }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.language = language;
                    cx.notify();
                }))
        };
        row()
            .gap(u(2.))
            .p(u(2.))
            .rounded(u(9.))
            .border_1()
            .border_color(c(look.line))
            .child(button(Language::C, "C"))
            .child(button(Language::Cpp, "C++"))
    }

    fn extensions(&self, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let gnu = advice::is_gnu(self.options.standard(self.language));
        let example = match self.language {
            Language::C => Part::Code(
                "double area = M_PI * r * r;",
                t(
                    "M_PI, the number π, isn't part of official C. Without the extensions, your compiler may not know it.",
                ),
            ),
            Language::Cpp => Part::Code(
                "typeof(a) b = a;",
                t(
                    "typeof isn't part of official C++. Without the extensions, write decltype instead.",
                ),
            ),
        };
        row()
            .gap(u(10.))
            .child(
                Switch::new("gnu")
                    .accessibility_label(t("GNU extensions"))
                    .checked(gnu)
                    .on_click(cx.listener(|this, on, _, cx| {
                        let current = this.options.standard(this.language);
                        this.choose_standard(current, *on, cx);
                    })),
            )
            .child(text(t("GNU extensions"), 13., look.fg))
            .child(Explanation::new(
                "about-gnu",
                t("GNU extensions"),
                vec![
                    Part::Words(t("Small additions that the compilers GCC and Clang made to the official language.")),
                    Part::Choice(t("On"), t("More shortcuts, and code copied from the internet works more often.")),
                    Part::Choice(t("Off"), t("Closer to the official language, so your code is easier to use with other compilers, such as Visual Studio's.")),
                    Part::Code(
                        "case 1 ... 5:",
                        t("Covers several values at once. GCC and Clang accept it either way, but other compilers may not."),
                    ),
                    example,
                ],
            ))
    }

    /// The same small program at every level, with what Clang says about it.
    fn example(&self, cx: &App) -> Div {
        let look = look(cx).clone();
        let sample = Sample::of(self.language);
        let found: Vec<_> = sample.findings(self.options.strictness).collect();
        let count = plural(
            found.len(),
            "{count} warning in this program",
            "{count} warnings in this program",
            &[],
        );
        let lines = colored_lines(sample.code, self.language, cx);
        let lines = lines.into_iter().enumerate().map(|(index, line)| {
            let finding = found.iter().find(|finding| finding.line == index + 1);
            code_row()
                .h(u(21.))
                .px(u(14.))
                .gap(u(18.))
                .when(finding.is_some(), |row| row.bg(c(look.warn).opacity(0.1)))
                .child(
                    div()
                        .flex_none()
                        .whitespace_nowrap()
                        .text_size(u(12.5))
                        .text_color(c(look.palette.code))
                        .font(look.code_font.clone())
                        .child(line),
                )
                .children(finding.map(|finding| {
                    text(finding.message, 12., look.warn)
                        .flex_1()
                        .min_w_0()
                        .truncate()
                }))
        });
        column()
            .rounded(u(10.))
            .border_1()
            .border_color(c(look.line))
            .bg(c(look.bg))
            .overflow_hidden()
            .child(
                row()
                    .gap(u(8.))
                    .h(u(32.))
                    .px(u(14.))
                    .border_b_1()
                    .border_color(c(look.line))
                    .child(icon("triangle-alert", 14., look.warn))
                    .child(text(count, 12.5, look.warn)),
            )
            .child(column().py(u(8.)).children(lines))
    }
}

/// A clover with four leaves that fills up, one for each level.
fn lucky_clover(leaves: usize, look: &Look) -> Div {
    let leaf = |index: usize| {
        let color = if index < leaves {
            c(look.accent)
        } else {
            c(look.muted).opacity(0.45)
        };
        let turn = percentage(0.125 + 0.25 * index as f32);
        svg()
            .path("clover/leaf.svg")
            .absolute()
            .size(u(20.))
            .text_color(color)
            .with_transformation(Transformation::rotate(turn))
    };
    div()
        .relative()
        .flex_none()
        .size(u(20.))
        .children((0..4).map(leaf))
}

fn colored_lines(code: &'static str, language: Language, cx: &App) -> Vec<StyledText> {
    let mut highlighter = SyntaxHighlighter::new(match language {
        Language::C => "c",
        Language::Cpp => "cpp",
    });
    highlighter.update(None, &Rope::from_str(code), None);
    let styles = highlighter.styles(&(0..code.len()), &*cx.theme().highlight_theme);
    let mut start = 0;
    let lines = code.split('\n').map(|line| {
        let whole = start..start + line.len();
        start = whole.end + 1;
        let inside = |range: &Range<usize>| {
            let from = range.start.max(whole.start);
            let to = range.end.min(whole.end);
            (from < to).then(|| from - whole.start..to - whole.start)
        };
        let marked: Vec<_> = styles
            .iter()
            .filter_map(|(range, style)| Some((inside(range)?, *style)))
            .collect();
        StyledText::new(line).with_highlights(marked)
    });
    lines.collect()
}

impl Render for Setup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let question = |words| text(words, 14., look.fg).font_weight(FontWeight::SEMIBOLD);
        let which = match self.language {
            Language::C => t("Which C do you write?"),
            Language::Cpp => t("Which C++ do you write?"),
        };
        column()
            .pt(u(8.))
            .gap(u(20.))
            .child(
                column()
                    .gap(u(10.))
                    .child(
                        row()
                            .justify_between()
                            .child(question(which))
                            .child(self.languages(cx)),
                    )
                    .child(self.standards(cx))
                    .child(self.extensions(cx)),
            )
            .child(
                column()
                    .gap(u(10.))
                    .child(question(t("How strict should it be?")))
                    .child(self.levels(cx)),
            )
            .child(self.example(cx))
    }
}
