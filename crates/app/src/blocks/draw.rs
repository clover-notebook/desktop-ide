//! Draws the lines: blocks with their fields and values, and what groups close.

use clover_blocks::{Control, Group, Kind, Part, Program, Role, Tool, What, operators};
use clover_settings::themes::Color;
use clover_words::{plural, t};
use gpui_kit::component::Sizable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu, PopupMenu};
use gpui_kit::{prelude::*, *};

use super::{BlocksEvent, BlocksPage, Carried, Moving, has_line};
use crate::look::{Look, c, look, u, zoom};
use crate::widgets::menu_item;
use crate::widgets::{code_icon, code_row, hint, icon, text};

const LINE: f32 = 38.;
const END: f32 = 13.;
/// How far a group moves what is in it to the right.
const STEP: f32 = 16.;
/// The colored edge of a group.
const EDGE: f32 = 5.;
const LEFT: f32 = 14.;
/// Values in values in values. The rest is shown as text.
const DEEPEST: usize = 7;

pub fn height(what: What) -> f32 {
    match what {
        What::End(_) => END,
        _ => LINE,
    }
}

fn color_of(kind: Kind, look: &Look) -> Color {
    use Kind::*;
    match kind {
        Function | Call | Result | Return => look.func,
        If | While | For | Each | Do | Switch | Case | Break | Continue | Choose | Scope => {
            look.keyword
        }
        Variable | Array | Assign | Change | Parameter | Name | Lookup => look.type_,
        Print | Read | Text => look.string,
        Number | Operation | Compare | Logic | Unary | List => look.number,
        Include | Define | Condition | Record | Enum | Namespace => look.meta,
        Comment => look.comment,
        Code | Expression => look.muted,
    }
}

pub fn color_of_tool(tool: Tool, look: &Look) -> Color {
    match tool.group() {
        Group::File if tool == Tool::Main || tool == Tool::Function => look.func,
        Group::File => look.meta,
        Group::Flow => look.keyword,
        Group::Other => look.muted,
        Group::Steps => match tool {
            Tool::PrintText | Tool::PrintValue | Tool::Read => look.string,
            Tool::Call | Tool::Return => look.func,
            _ => look.type_,
        },
        Group::Values => match tool {
            Tool::Text => look.string,
            Tool::Result => look.func,
            Tool::Lookup => look.type_,
            Tool::Choose => look.keyword,
            _ => look.number,
        },
    }
}

/// The word that a line starts with.
fn title(program: &Program, block: usize) -> &'static str {
    match program.blocks[block].kind {
        Kind::Include => t("Include"),
        Kind::Define => t("Constant"),
        Kind::Condition => "",
        Kind::Function => t("Function"),
        Kind::Record => t("Type"),
        Kind::Enum => t("Enumeration"),
        Kind::Namespace => t("Namespace"),
        Kind::Variable => t("Variable"),
        Kind::Array => t("Array"),
        Kind::Assign => t("Set"),
        Kind::Change => match program.field(block, "Operator") {
            Some("--") => t("Count down"),
            _ => t("Count up"),
        },
        Kind::Call => t("Call"),
        Kind::Print => t("Print"),
        Kind::Read => t("Read"),
        Kind::If => t("If"),
        Kind::While => t("While"),
        Kind::For => t("Repeat"),
        Kind::Each => t("For each"),
        Kind::Do => t("Do"),
        Kind::Switch => t("Switch"),
        Kind::Case if program.blocks[block].parts.len() < 2 => t("Otherwise"),
        Kind::Case => t("Case"),
        Kind::Return => t("Return"),
        Kind::Break => t("Break"),
        Kind::Continue => t("Continue"),
        Kind::Scope => t("Group"),
        _ => "",
    }
}

/// What stands before a part, so that a line reads like a sentence.
fn before(kind: Kind, label: &str) -> &'static str {
    match (kind, label) {
        (Kind::Variable | Kind::Array, "Value") => "=",
        (Kind::For, "From") => t("from||between the parts of a block"),
        (Kind::For, "While") => t("while||between the parts of a block"),
        (Kind::For, "Operator") => t("then||between the parts of a block"),
        (Kind::Each, "In") => t("in||between the parts of a block"),
        (Kind::Array, "Size") => t("of||between the parts of a block"),
        (Kind::Assign | Kind::Change | Kind::Lookup, "Item") => {
            t("item||between the parts of a block")
        }
        (Kind::Choose, "If") => t("if||between the parts of a block"),
        (Kind::Choose, "Yes") => t("then||between the parts of a block"),
        (Kind::Choose, "No") => t("else||between the parts of a block"),
        (Kind::Define, "Value") => "=",
        _ => "",
    }
}

impl BlocksPage {
    pub(super) fn render_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let (Some(program), Some(line)) = (self.program.clone(), self.rows.get(index)) else {
            return div().into_any_element();
        };
        let what = line.what;
        let accent = c(look.accent);
        let depth = line.around.len() as f32;
        // The edges of all groups around it, so that each looks like one piece.
        let edges = line.around.iter().enumerate().map(|(depth, &block)| {
            div()
                .absolute()
                .left(u(LEFT + depth as f32 * STEP))
                .top_0()
                .h_full()
                .w(u(EDGE))
                .bg(c(color_of(program.blocks[block].kind, &look)).opacity(0.75))
        });
        let edges: Vec<_> = edges.collect();
        let inside = match what {
            What::Start => {
                let title = self.source.as_ref().map(|source| source.title.clone());
                code_row()
                    .h_full()
                    .gap(u(8.))
                    .child(icon("play", 12., look.hint))
                    .child(text(title.unwrap_or_default(), 12.5, look.muted))
                    .into_any_element()
            }
            What::Block(block) => self.render_block(&program, block, "", &look, cx),
            What::ElseIf(block) => {
                let word = match program.blocks[block].kind {
                    Kind::If => t("Else if"),
                    _ => "",
                };
                self.render_block(&program, block, word, &look, cx)
            }
            What::Else(list) => {
                let owner = program.lists[list].owner.unwrap_or(0);
                let color = color_of(program.blocks[owner].kind, &look);
                group_line(color, false, &look)
                    .child(word(t("Else"), color))
                    .into_any_element()
            }
            What::Empty(_) => code_row()
                .h(u(LINE - 10.))
                .px(u(12.))
                .rounded(u(7.))
                .border_1()
                .border_dashed()
                .border_color(c(look.line))
                .child(text(t("Nothing here yet"), 12.5, look.hint))
                .into_any_element(),
            What::End(block) => div()
                .h(u(6.))
                .w(u(74.))
                .rounded_b(u(4.))
                .bg(c(color_of(program.blocks[block].kind, &look)).opacity(0.75))
                .into_any_element(),
            What::Until(block) => {
                let color = color_of(program.blocks[block].kind, &look);
                let test = program.blocks[block].parts.iter().enumerate();
                let test = test.filter(|(_, part)| !matches!(part, Part::List(_)));
                let test: Vec<_> = test
                    .map(|(part, _)| self.render_part(&program, block, part, 0, &look, cx))
                    .collect();
                group_line(color, true, &look)
                    .child(word(t("While"), color))
                    .children(test)
                    .into_any_element()
            }
        };
        let page = cx.entity();
        let before = LEFT + depth * STEP;
        let measure = canvas(
            move |bounds, _, cx| {
                let width = before + f32::from(bounds.size.width) / zoom(cx) + 20.;
                page.update(cx, |page, cx| page.note_width(width, cx));
            },
            |_, (), _, _| {},
        );
        let measure = measure.absolute().size_full();
        let is_place =
            index == self.row && self.selected.is_none() && !matches!(what, What::End(_));
        div()
            .id(("line", index))
            .relative()
            .w_full()
            .h(u(height(what)))
            .flex()
            .map(|line| match what {
                What::End(_) => line.items_start(),
                _ => line.items_center(),
            })
            .overflow_hidden()
            .pl(u(LEFT + depth * STEP))
            .pr(u(12.))
            .children(edges)
            .child(div().relative().flex_none().child(inside).child(measure))
            .when(is_place, |line| {
                line.child(
                    div()
                        .absolute()
                        .left(u(LEFT + depth * STEP))
                        .right(u(12.))
                        .bottom_0()
                        .h(u(2.))
                        .rounded(u(1.))
                        .bg(accent.opacity(0.55)),
                )
            })
            .drag_over::<Moving>(move |style, _, _, _| style.border_b_2().border_color(accent))
            .on_drop(cx.listener(move |this, moving: &Moving, window, cx| {
                this.drop_on_row(moving, index, window, cx);
            }))
            .on_click(cx.listener(move |this, _, window, cx| {
                window.focus(&this.focus, cx);
                this.select_row(index, cx);
            }))
            .into_any_element()
    }

    fn render_block(
        &self,
        program: &Program,
        block: usize,
        other: &'static str,
        look: &Look,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let it = &program.blocks[block];
        let color = color_of(it.kind, look);
        let is_group = program.is_group(block);
        let is_closed = self.closed.contains(&it.range.start);
        let is_selected = self.selected == Some(block);
        let first = match other {
            "" => title(program, block),
            other => other,
        };
        let parts = it.parts.iter().enumerate().filter(|(_, part)| match part {
            // The sign of a loop at its end is in its last line.
            Part::Input { .. } => it.kind != Kind::Do || is_closed,
            Part::List(list) => !program.lists[*list].role.has_lines(),
            Part::Field(_) => true,
        });
        let parts: Vec<_> = parts
            .map(|(part, _)| self.render_part(program, block, part, 0, look, cx))
            .collect();
        let lines = it.line..=it.line + program.words(&it.range).matches('\n').count();
        let problem = self
            .problems
            .iter()
            .find(|(line, ..)| match is_group && !is_closed {
                true => *line == it.line,
                false => lines.contains(line),
            });
        let problem = problem.map(|(line, is_error, words)| {
            let color = if *is_error { look.bad } else { look.warn };
            div()
                .id(("problem", *line))
                .flex_none()
                .child(icon("triangle-alert", 14., color))
                .tooltip(hint(words.clone()))
        });
        let arrow = is_group.then(|| {
            let name = match is_closed {
                true => "chevron-right",
                false => "chevron-down",
            };
            code_row()
                .id(("fold", block))
                .flex_none()
                .size(u(18.))
                .justify_center()
                .rounded(u(4.))
                .role(gpui_kit::Role::Button)
                .aria_label(if is_closed { t("Open") } else { t("Close") })
                .child(code_icon(name, 13., look.muted))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.set_open(block, is_closed, cx);
                }))
        });
        let name = match first {
            "" => short(program.words(&it.range)),
            _ => first.to_owned(),
        };
        let moving = Moving {
            what: Carried::Block(block, self.turn),
            title: name.clone().into(),
        };
        let this = cx.entity();
        let can_move = has_line(program, block) && other.is_empty();
        let line = match is_group {
            true => group_line(color, is_closed, look),
            false => code_row()
                .h(u(LINE - 6.))
                .pl(u(12.))
                .pr(u(8.))
                .gap(u(7.))
                .rounded(u(7.))
                .bg(c(color).opacity(0.1))
                .border_l(u(EDGE))
                .border_color(c(color).opacity(0.75)),
        };
        line.id(("block", block))
            .flex_none()
            .role(gpui_kit::Role::TreeItem)
            .aria_label(name)
            .aria_selected(is_selected)
            .when(is_selected, |line| {
                // A shadow lies under all of the line, so this color covers it.
                let covered = c(look.bg).blend(c(color).opacity(0.24));
                line.bg(covered).shadow(vec![BoxShadow {
                    color: c(look.accent),
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(1.),
                    inset: false,
                }])
            })
            .children(arrow)
            .when(!first.is_empty(), |line| line.child(word(first, color)))
            .children(parts)
            .children(problem)
            .when(can_move, |line| {
                line.on_drag(moving, |moving, _, _, cx| cx.new(|_| moving.clone()))
            })
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                cx.stop_propagation();
                window.focus(&this.focus, cx);
                if event.click_count() == 2 {
                    return this.open_text(block, cx);
                }
                this.select(block, cx);
            }))
            .context_menu(move |menu, _, cx| Self::menu(&this, block, menu, cx))
            .into_any_element()
    }

    fn render_part(
        &self,
        program: &Program,
        block: usize,
        part: usize,
        depth: usize,
        look: &Look,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kind = program.blocks[block].kind;
        let quiet = |words: &'static str| text(words, 12.5, look.muted).flex_none();
        match &program.blocks[block].parts[part] {
            Part::Field(field) => {
                let words = before(kind, field.label);
                let first = (!words.is_empty()).then(|| quiet(words));
                code_row()
                    .gap(u(6.))
                    .flex_none()
                    .children(first)
                    .child(self.render_field(program, block, part, look, cx))
                    .into_any_element()
            }
            Part::Input { label, value } => {
                let words = before(kind, label);
                let first = (!words.is_empty()).then(|| quiet(words));
                code_row()
                    .gap(u(6.))
                    .flex_none()
                    .children(first)
                    .child(self.render_value(program, *value, depth, look, cx))
                    .into_any_element()
            }
            Part::List(list) => self.render_values(program, block, *list, depth, look, cx),
        }
    }

    /// Values or parameters in a row, with a button for one more.
    fn render_values(
        &self,
        program: &Program,
        block: usize,
        list: usize,
        depth: usize,
        look: &Look,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        const MOST: usize = 60;
        let it = &program.lists[list];
        let items = it.items.iter().take(MOST).map(|&item| match it.role {
            Role::Parameters => {
                let fields = 0..program.blocks[item].parts.len();
                let fields = fields.map(|part| self.render_field(program, item, part, look, cx));
                let fields: Vec<_> = fields.collect();
                code_row()
                    .flex_none()
                    .h(u(26.))
                    .px(u(3.))
                    .gap(u(2.))
                    .rounded(u(6.))
                    .bg(c(look.type_).opacity(0.14))
                    .children(fields)
                    .into_any_element()
            }
            _ => self.render_value(program, item, depth, look, cx),
        });
        let items: Vec<_> = items.collect();
        let left = it.items.len().saturating_sub(MOST);
        let is_parameters = it.role == Role::Parameters;
        let at = it.items.len();
        let kind = program.blocks[block].kind;
        let more = code_row()
            .id(("more", list))
            .flex_none()
            .size(u(18.))
            .justify_center()
            .rounded(u(5.))
            .opacity(0.65)
            .hover(|style| style.opacity(1.))
            .role(gpui_kit::Role::Button)
            .aria_label(if is_parameters {
                t("Change parameters")
            } else {
                t("Add a value")
            })
            .child(icon(
                if is_parameters { "pencil" } else { "plus" },
                11.,
                look.muted,
            ))
            .tooltip(hint(if is_parameters {
                t("Change the parameters here and in all calls")
            } else {
                t("Add a value")
            }))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                let Some(program) = this.program.clone() else {
                    return;
                };
                if is_parameters {
                    let name = program.fields(block).find(|field| field.label == "Name");
                    if let Some(name) = name {
                        cx.emit(BlocksEvent::Parameters(name.range.start));
                    }
                    return;
                }
                let words = match kind {
                    Kind::Enum => program.new_name("Another"),
                    _ => "0".to_owned(),
                };
                let answer = program.add_value(list, at, &words);
                this.finish(answer, window, cx);
            }));
        code_row()
            .flex_none()
            .gap(u(5.))
            .children(items)
            .when(left > 0, |line| {
                line.child(text(t!("and {more} more", more = left), 12., look.muted))
            })
            .child(more)
            .into_any_element()
    }

    fn render_value(
        &self,
        program: &Program,
        value: usize,
        depth: usize,
        look: &Look,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let it = &program.blocks[value];
        let color = color_of(it.kind, look);
        let is_selected = self.selected == Some(value);
        let accent = c(look.accent);
        let height = 26. - (depth.min(3) as f32) * 2.;
        let parts: Vec<_> = match depth >= DEEPEST {
            true => {
                let words = short(program.words(&it.range));
                vec![
                    text(words, 12.5, look.fg)
                        .font(look.code_font.clone())
                        .into_any_element(),
                ]
            }
            false => (0..it.parts.len())
                .map(|part| self.render_part(program, value, part, depth + 1, look, cx))
                .collect(),
        };
        let this = cx.entity();
        let words = short(program.words(&it.range));
        code_row()
            .id(("value", value))
            .flex_none()
            .h(u(height))
            .px(u(if it.parts.len() > 1 { 5. } else { 2. }))
            .gap(u(5.))
            .rounded(u(6.))
            .bg(c(color).opacity(if is_selected { 0.34 } else { 0.15 }))
            .border_1()
            .border_color(match is_selected {
                true => accent,
                false => c(color).opacity(0.22),
            })
            .role(gpui_kit::Role::Group)
            .aria_label(words)
            .when(it.kind == Kind::List, |chip| {
                chip.child(text("list", 12., look.muted))
            })
            .children(parts)
            .drag_over::<Moving>(move |style, _, _, _| style.border_color(accent))
            .on_drop(cx.listener(move |this, moving: &Moving, window, cx| {
                cx.stop_propagation();
                this.drop_on_value(moving, value, window, cx);
            }))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                window.focus(&this.focus, cx);
                this.select(value, cx);
            }))
            .context_menu(move |menu, _, cx| Self::menu(&this, value, menu, cx))
            .into_any_element()
    }

    fn render_field(
        &self,
        program: &Program,
        block: usize,
        part: usize,
        look: &Look,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Part::Field(field) = &program.blocks[block].parts[part] else {
            return div().into_any_element();
        };
        let kind = program.blocks[block].kind;
        let writing = self.writing.as_ref();
        let writing = writing.filter(|writing| writing.block == block && writing.part == part);
        if let Some(writing) = writing {
            let letters = writing.input.read(cx).value().chars().count();
            let width = (letters as f32 * 8.2 + 26.).clamp(56., 520.);
            let page = cx.entity();
            let place = canvas(
                move |bounds, _, cx| page.update(cx, |page, cx| page.reveal(bounds, cx)),
                |_, (), _, _| {},
            );
            return div()
                .relative()
                .child(place.absolute().size_full())
                .flex_none()
                .w(u(width))
                .h(u(24.))
                .rounded(u(5.))
                .bg(c(look.field))
                .border_1()
                .border_color(c(look.accent))
                .flex()
                .items_center()
                .child(
                    Input::new(&writing.input)
                        .appearance(false)
                        .px(u(5.))
                        .text_size(u(12.5))
                        .font(look.code_font.clone()),
                )
                .into_any_element();
        }
        let whole = program.words(&field.range);
        if field.control == Control::Operator {
            return self.render_operator(kind, block, part, whole, look, cx);
        }
        let shown = match (field.control, whole.is_empty()) {
            (Control::Text, _) => format!("\"{}\"", short(whole)),
            (_, true) => match field.label {
                "Size" => t("as many as needed").to_owned(),
                label => t(label).to_owned(),
            },
            _ => short(whole),
        };
        let color = match field.control {
            _ if whole.is_empty() => look.hint,
            Control::Type => look.type_,
            Control::Text => look.string,
            Control::Name if kind == Kind::Function => look.func,
            Control::Value if kind == Kind::Number => look.number,
            Control::Code if kind == Kind::Comment => look.comment,
            _ => look.fg,
        };
        let hover = c(look.hover);
        div()
            .id(ElementId::NamedInteger(
                "field".into(),
                (block * 16 + part.min(15)) as u64,
            ))
            .flex_none()
            .px(u(5.))
            .py(u(1.))
            .rounded(u(5.))
            .cursor_text()
            .hover(move |style| style.bg(hover))
            .child(text(shown, 12.5, color).font(look.code_font.clone()))
            .role(gpui_kit::Role::Button)
            .aria_label(format!("{}: {whole}", t(field.label)))
            .tooltip(hint(t(field.label)))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.write(block, part, window, cx);
            }))
            .into_any_element()
    }

    fn render_operator(
        &self,
        kind: Kind,
        block: usize,
        part: usize,
        now: &str,
        look: &Look,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let this = cx.entity();
        let now = now.to_owned();
        let hover = c(look.hover);
        let shown = now.clone();
        Button::new(("operator", block * 16 + part))
            .ghost()
            .xsmall()
            .child(
                div()
                    .px(u(5.))
                    .rounded(u(5.))
                    .hover(move |style| style.bg(hover))
                    .child(
                        text(shown, 13., look.accent)
                            .font(look.code_font.clone())
                            .font_weight(FontWeight::SEMIBOLD),
                    ),
            )
            .dropdown_menu(move |menu, _, _| {
                operators(kind).iter().fold(menu, |menu, &sign| {
                    let this = this.clone();
                    let words = format!("{sign}   {}", meaning(kind, sign));
                    menu.item(menu_item(words).checked(sign == now).on_click(
                        move |_, window, cx| {
                            this.update(cx, |this, cx| {
                                let Some(program) = this.program.clone() else {
                                    return;
                                };
                                let answer = program.set_field(block, part, sign);
                                this.finish(answer, window, cx);
                            });
                        },
                    ))
                })
            })
            .into_any_element()
    }

    fn menu(this: &Entity<Self>, block: usize, menu: PopupMenu, cx: &App) -> PopupMenu {
        type Act = fn(&mut BlocksPage, &mut Window, &mut Context<BlocksPage>);
        let item = |words: &'static str, act: Act| {
            let this = this.clone();
            menu_item(words).on_click(move |_, window, cx| {
                this.update(cx, |this, cx| {
                    this.select(block, cx);
                    act(this, window, cx);
                });
            })
        };
        let page = this.read(cx);
        let Some(program) = &page.program else {
            return menu;
        };
        let Some(it) = program.blocks.get(block) else {
            return menu;
        };
        let is_line = has_line(program, block);
        let shown = item(t("Show in the text"), |this, _, cx| {
            if let Some(block) = this.selected {
                this.open_text(block, cx);
            }
        });
        let menu = menu.item(shown).separator();
        let menu = match is_line {
            true => menu
                .item(item(t("Move up"), |this, window, cx| {
                    this.shift(false, window, cx)
                }))
                .item(item(t("Move down"), |this, window, cx| {
                    this.shift(true, window, cx)
                }))
                .item(item(t("Duplicate"), |this, window, cx| {
                    this.duplicate(window, cx)
                }))
                .separator(),
            false => menu,
        };
        let is_in_list = matches!(it.home, clover_blocks::Home::List(..));
        let menu = match is_in_list {
            true => menu.item(item(t("Delete"), |this, window, cx| {
                this.remove(window, cx)
            })),
            false => menu,
        };
        if !it.kind.is_value() {
            return menu;
        }
        let inside = program.names_at(block);
        let menu = inside.into_iter().take(12).fold(
            menu.when(is_in_list, PopupMenu::separator),
            |menu, known| {
                let this = this.clone();
                let words = match known.sort {
                    clover_blocks::Sort::Function => {
                        format!("{}({})", known.name, vec!["0"; known.values].join(", "))
                    }
                    _ => known.name,
                };
                menu.item(
                    menu_item(t!("Use {words}", words)).on_click(move |_, window, cx| {
                        this.update(cx, |this, cx| {
                            this.select(block, cx);
                            this.use_name(&words, window, cx);
                        });
                    }),
                )
            },
        );
        menu.scrollable(true)
    }
}

/// The first line of a block that has others in it.
fn group_line(color: Color, is_closed: bool, _: &Look) -> Div {
    code_row()
        .h(u(LINE - 4.))
        .pl(u(9.))
        .pr(u(12.))
        .gap(u(7.))
        .map(|line| match is_closed {
            true => line.rounded(u(7.)),
            false => line.rounded_t(u(7.)).rounded_br(u(7.)),
        })
        .bg(c(color).opacity(0.17))
        .border_l(u(EDGE))
        .border_color(c(color).opacity(0.75))
}

fn word(words: &'static str, color: Color) -> Div {
    text(words, 13., color)
        .flex_none()
        .font_weight(FontWeight::SEMIBOLD)
}

fn meaning(kind: Kind, sign: &str) -> &'static str {
    match (kind, sign) {
        (Kind::Assign, "=") => "is",
        (Kind::Assign, "+=") => t("grows by"),
        (Kind::Assign, "-=") => t("shrinks by"),
        (Kind::Assign, "*=") => "times",
        (Kind::Assign, "/=") => t("divided by"),
        (Kind::Assign, "%=") => t("what is left of a division"),
        (Kind::Unary, "-") => "minus",
        (Kind::Unary, "+") => "plus",
        (Kind::Unary, "!") => "not",
        (Kind::Unary, "~") => t("all bits the other way"),
        (Kind::Unary, "*") => t("what a pointer points to"),
        (Kind::Unary, "&") => t("address of"),
        (_, "++") => t("one more"),
        (_, "--") => t("one less"),
        (_, "+") => "plus",
        (_, "-") => "minus",
        (_, "*") => "times",
        (_, "/") => t("divided by"),
        (_, "%") => t("what is left of a division"),
        (_, "<<" | "<<=") => t("bits to the left"),
        (_, ">>" | ">>=") => t("bits to the right"),
        (_, "&" | "&=") => t("bits that both have"),
        (_, "|" | "|=") => t("bits that one has"),
        (_, "^" | "^=") => t("bits that only one has"),
        (_, "<") => t("smaller than"),
        (_, "<=") => t("smaller or the same"),
        (_, ">") => t("larger than"),
        (_, ">=") => t("larger or the same"),
        (_, "==") => t("the same as"),
        (_, "!=") => t("not the same as"),
        (_, "&&") => "and",
        (_, "||") => "or",
        _ => "",
    }
}

/// The first line, and not all of a long one.
fn short(words: &str) -> String {
    const MOST: usize = 80;
    let first = words.lines().next().unwrap_or_default();
    let mut shown: String = first.chars().take(MOST).collect();
    let lines = words.lines().count();
    if first.chars().count() > MOST || lines > 1 {
        shown.push('…');
    }
    if lines > 1 {
        shown += &format!("  {}", plural(lines, "{count} line", "{count} lines", &[]));
    }
    shown
}
