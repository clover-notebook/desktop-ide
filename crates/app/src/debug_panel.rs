//! The panel of the debugger: values, functions and breakpoints.

use std::collections::HashSet;
use std::path::PathBuf;

use clover_debug::breakpoints::{Breakpoint, Function};
use clover_debug::followed::Followed;
use clover_debug::values::Variable;
use clover_settings::commands::Command;
use clover_settings::themes::Color;
use clover_words::t;
use gpui_kit::component::Sizable;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{prelude::*, *};

use crate::ask::ask_words;
use crate::debug_marks::sign;
use crate::debugger::has_text;
use crate::debugger::memory_view::place_of;
use crate::debugger::more_stops::name_of;
use crate::debugger::{Content, Debugger, Line, REGISTERS, State};
use crate::look::{c, look, u};
use crate::notebook::{cell_of, place_name};
use crate::preferences::Do;
use crate::sides::Sides;
use crate::widgets::{
    Reachable, column, command_button, heading, hint, icon, icon_button, main_button, paragraph,
    row, text,
};

pub enum DebugPanelEvent {
    Show(PathBuf, u32),
    Options(Breakpoint),
    /// Shows the bytes at this place.
    Memory(String),
}

impl EventEmitter<DebugPanelEvent> for DebugPanel {}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Section {
    Variables,
    Watch,
    Calls,
    Breakpoints,
}

pub struct DebugPanel {
    debugger: Entity<Debugger>,
    closed: HashSet<Section>,
    watch: Entity<InputState>,
    _events: [Subscription; 2],
}

impl DebugPanel {
    pub fn new(debugger: Entity<Debugger>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let watch = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("Add an expression, such as list[i].x"))
        });
        let events = [
            cx.observe(&debugger, |_, _, cx| cx.notify()),
            cx.subscribe_in(&watch, window, |this, input, event, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    let expression = input.read(cx).value().to_string();
                    input.update(cx, |input, cx| input.set_value("", window, cx));
                    this.debugger
                        .update(cx, |debugger, cx| debugger.watch(&expression, cx));
                }
            }),
        ];
        Self {
            debugger,
            closed: HashSet::new(),
            watch,
            _events: events,
        }
    }

    fn section(
        &self,
        section: Section,
        name: &'static str,
        buttons: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> Div {
        let look = look(cx).clone();
        let is_open = !self.closed.contains(&section);
        let hover = c(look.hover);
        let sign = if is_open {
            "chevron-down"
        } else {
            "chevron-right"
        };
        let head = row()
            .id(name)
            .role(Role::Button)
            .reachable(cx)
            .aria_label(name)
            .h(u(30.))
            .px(u(10.))
            .gap(u(6.))
            .hover(move |style| style.bg(hover))
            .child(icon(sign, 13., look.muted))
            .child(heading(name, cx))
            .child(div().flex_1())
            .children(buttons)
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.closed.remove(&section) {
                    this.closed.insert(section);
                }
                cx.notify();
            }));
        column()
            .flex_none()
            .border_t_1()
            .border_color(c(look.edge))
            .child(head)
    }

    fn note(&self, words: &'static str, cx: &App) -> Div {
        div()
            .px(u(14.))
            .pb(u(8.))
            .child(paragraph(words, 12.5, look(cx).muted))
    }

    fn render_line(&self, line: Line, watched: bool, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let hover = c(look.hover);
        let code = look.code_font.clone();
        let path = line.path.clone();
        let is_register = path.starts_with(REGISTERS);
        let id = ElementId::Name(format!("value {path}").into());
        let frame = row()
            .id(id)
            .group("value")
            .relative()
            .h(u(24.))
            .w_full()
            .flex_none()
            .ps(u(12. + line.depth as f32 * 14.))
            .pe(u(8.))
            .gap(u(6.))
            .overflow_hidden()
            .font(code.clone())
            .hover(move |style| style.bg(hover));
        let toggle = |frame: Stateful<Div>, path: String, cx: &mut Context<Self>| {
            frame
                .role(Role::Button)
                .reachable(cx)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.debugger
                        .update(cx, |debugger, cx| debugger.toggle(&path, cx));
                }))
        };
        let arrow = |open: Option<bool>| {
            div().w(u(13.)).flex_none().children(open.map(|open| {
                let sign = if open {
                    "chevron-down"
                } else {
                    "chevron-right"
                };
                icon(sign, 13., look.muted)
            }))
        };
        match line.content {
            Content::Group(name, open) => toggle(frame, path, cx)
                .child(arrow(Some(open)))
                .child(text(name, 12.5, look.muted))
                .into_any_element(),
            Content::More(path, most) => frame
                .role(Role::Button)
                .reachable(cx)
                .child(arrow(None))
                .child(text(
                    t!("The first {most}. Show more", most),
                    12.,
                    look.accent,
                ))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.debugger
                        .update(cx, |debugger, cx| debugger.show_more(&path, cx));
                }))
                .into_any_element(),
            Content::Problem(expression, problem) => frame
                .tooltip(hint(problem.clone()))
                .child(arrow(None))
                .child(text(expression.clone(), 12.5, look.fg))
                .child(text(problem, 12., look.hint).truncate())
                .child(div().flex_1())
                .child(self.hover_buttons([self.forget_button(expression, cx)].into_iter(), cx))
                .into_any_element(),
            Content::Variable {
                label,
                is_later: true,
                open: false,
                ..
            } => frame
                .tooltip(hint(t("The program hasn't reached this variable yet.")))
                .child(arrow(None))
                .child(text(label, 12.5, look.hint).flex_none())
                .into_any_element(),
            Content::Variable {
                label,
                variable,
                parent,
                open,
                changed,
                ..
            } => {
                let value = variable.shown();
                let kind = variable.kind.clone().unwrap_or_default();
                let is_long = value.chars().count() > 24;
                let about = match (kind.is_empty(), is_long) {
                    (false, true) => format!("{kind}\n{value}"),
                    (true, _) => value.clone(),
                    (false, false) => kind,
                };
                let color = if changed { look.warn } else { look.string };
                let has_parts = variable.has_parts();
                let parts = has_parts.then_some(open);
                let shown = frame
                    .tooltip(hint(about))
                    .child(arrow(parts))
                    .child(
                        text(label, 12.5, look.fg)
                            .flex_none()
                            .max_w(relative(0.6))
                            .truncate(),
                    )
                    .child(text("=", 12.5, look.hint).flex_none())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(text(value.replace('\n', " "), 12.5, color).truncate()),
                    );
                let shown = if has_parts {
                    toggle(shown, path, cx)
                } else {
                    shown
                };
                // A whole structure can't be written in one field.
                let is_single = !variable.is_reference() && value != "{…}";
                match parent {
                    _ if watched && line.depth == 0 => {
                        let forget = self.forget_button(variable.name.clone(), cx);
                        shown.child(self.hover_buttons([forget].into_iter(), cx))
                    }
                    parent => {
                        let name = name_of(&variable).map(str::to_owned);
                        let name = name.filter(|_| !is_register);
                        let place = match is_register {
                            // Most of them hold an address.
                            true => (!has_parts).then(|| format!("${}", variable.name)),
                            false => name
                                .as_ref()
                                .map(|name| place_of(name, variable.kind.as_deref())),
                        };
                        let place = place.map(|place| self.memory_button(place, cx));
                        // A pointer leads somewhere, but can't be written like a number.
                        let written = parent.filter(|_| is_single).map(|parent| {
                            let follow = name.map(|name| self.follow_button(name, cx));
                            let change = self.change_button(variable, parent, cx);
                            follow.into_iter().chain([change])
                        });
                        let buttons = place.into_iter().chain(written.into_iter().flatten());
                        shown.child(self.hover_buttons(buttons, cx))
                    }
                }
                .into_any_element()
            }
        }
    }

    /// They cover the end of a line while the pointer is on it.
    fn hover_buttons(&self, buttons: impl Iterator<Item = Stateful<Div>>, cx: &App) -> Div {
        row()
            .absolute()
            .end(px(0.))
            .h_full()
            .ps(u(6.))
            .pe(u(6.))
            .gap(u(2.))
            .bg(c(look(cx).side))
            .invisible()
            .group_hover("value", |style| style.visible())
            .children(buttons)
    }

    fn small_button(&self, id: String, sign: &str, words: &str, cx: &App) -> Stateful<Div> {
        icon_button(ElementId::Name(id.into()), sign, words, cx).size(u(20.))
    }

    fn forget_button(&self, expression: String, cx: &mut Context<Self>) -> Stateful<Div> {
        self.small_button(format!("forget {expression}"), "x", t("Remove"), cx)
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.debugger
                    .update(cx, |debugger, cx| debugger.forget_watch(&expression, cx));
            }))
    }

    fn follow_button(&self, name: String, cx: &mut Context<Self>) -> Stateful<Div> {
        let id = format!("follow {name}");
        self.small_button(id, "eye", t("Stop when it changes"), cx)
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.debugger
                    .update(cx, |debugger, cx| debugger.stop_at_change(&name, cx));
            }))
    }

    fn memory_button(&self, place: String, cx: &mut Context<Self>) -> Stateful<Div> {
        let id = format!("memory {place}");
        self.small_button(id, "binary", t("Show its memory"), cx)
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.stop_propagation();
                cx.emit(DebugPanelEvent::Memory(place.clone()));
            }))
    }

    fn change_button(
        &self,
        variable: Variable,
        parent: i64,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = format!("change {parent} {}", variable.name);
        self.small_button(id, "pencil", t("Change the value"), cx)
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                let debugger = this.debugger.clone();
                let name = variable.name.clone();
                let detail = match &variable.kind {
                    Some(kind) => t!("It has the type {kind}. The program goes on with it.", kind),
                    None => t("The program goes on with it.").to_owned(),
                };
                ask_words(
                    t!("New value of {name}", name),
                    detail,
                    variable.value.clone(),
                    t("Change"),
                    move |value, _, cx| {
                        debugger.update(cx, |debugger, cx| {
                            debugger.change(parent, &name, value.trim(), cx);
                        });
                    },
                    window,
                    cx,
                );
            }))
    }

    fn render_calls(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = look(cx).clone();
        let debugger = self.debugger.read(cx);
        let Some(picture) = debugger.picture() else {
            return Vec::new();
        };
        let line = |id: ElementId, chosen: bool| {
            let hover = c(look.hover);
            row()
                .id(id)
                .role(Role::Button)
                .reachable(cx)
                .h(u(24.))
                .w_full()
                .flex_none()
                .px(u(14.))
                .gap(u(8.))
                .overflow_hidden()
                .when(chosen, |line| line.bg(c(look.accent).opacity(0.14)))
                .hover(move |style| style.bg(hover))
        };
        let mut lines = Vec::new();
        if picture.threads.len() > 1 {
            for (index, thread) in picture.threads.iter().enumerate() {
                let number = thread.id;
                let name = match thread.name.as_str() {
                    "" => t!("Thread {index}", index = index + 1),
                    name => t!("Thread {index}, {name}", index = index + 1, name),
                };
                lines.push(
                    line(("thread", index).into(), number == picture.thread)
                        .child(icon("command", 12., look.muted))
                        .child(text(name, 12.5, look.fg).truncate())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.debugger
                                .update(cx, |debugger, cx| debugger.choose_thread(number, cx));
                        }))
                        .into_any_element(),
                );
            }
            lines.push(div().h(u(6.)).into_any_element());
        }
        for (index, frame) in picture.frames.iter().enumerate() {
            let place = frame.place().map(|(path, line)| {
                let name = match cell_of(path) {
                    // The notebook is the same for all of them.
                    Some((_, cell)) => t!("cell {number}", number = cell + 1),
                    None => place_name(path),
                };
                format!("{name}:{line}")
            });
            let has_code = frame.place().is_some_and(|(path, _)| has_text(path));
            let color = if has_code { look.fg } else { look.hint };
            lines.push(
                line(("frame", index).into(), index == picture.frame)
                    .tooltip(hint(frame.name.clone()))
                    .child(
                        div().flex_1().min_w_0().child(
                            text(frame.short_name().to_owned(), 12.5, color)
                                .font(look.code_font.clone())
                                .truncate(),
                        ),
                    )
                    .child(text(place.unwrap_or_default(), 12., look.muted).flex_none())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.debugger
                            .update(cx, |debugger, cx| debugger.choose_frame(index, cx));
                    }))
                    .into_any_element(),
            );
        }
        lines
    }

    fn render_breakpoint(
        &self,
        index: usize,
        breakpoint: Breakpoint,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = look(cx).clone();
        let hover = c(look.hover);
        let trouble = self.debugger.read(cx).trouble(&breakpoint);
        let color = match breakpoint.off || trouble.is_some() {
            true => look.muted,
            false => look.bad,
        };
        let name = format!("{}:{}", place_name(&breakpoint.file), breakpoint.line);
        let detail = breakpoint.detail();
        let mut about = breakpoint.file.to_string_lossy().into_owned();
        for more in [trouble.unwrap_or_default(), &detail] {
            if !more.is_empty() {
                about += &format!("\n{more}");
            }
        }
        let (shown, switched, removed) =
            (breakpoint.clone(), breakpoint.clone(), breakpoint.clone());
        let switch = Checkbox::new(("breakpoint-on", index))
            .small()
            .checked(!breakpoint.off)
            .on_click(cx.listener(move |this, on: &bool, _, cx| {
                let breakpoint = Breakpoint {
                    off: !on,
                    ..switched.clone()
                };
                this.debugger
                    .update(cx, |debugger, cx| debugger.put_breakpoint(breakpoint, cx));
            }));
        let buttons = row()
            .absolute()
            .end(u(8.))
            .gap(u(2.))
            .bg(c(look.side))
            .rounded(u(7.))
            .invisible()
            .group_hover("breakpoint", |style| style.visible())
            .child(
                icon_button(("edit", index), "pencil", t("When to stop"), cx)
                    .size(u(22.))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        cx.emit(DebugPanelEvent::Options(breakpoint.clone()));
                    })),
            )
            .child(
                icon_button(("remove", index), "x", t("Remove"), cx)
                    .size(u(22.))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.debugger.update(cx, |debugger, cx| {
                            debugger.remove_breakpoint(&removed.file, removed.line, cx);
                        });
                    })),
            );
        row()
            .id(("breakpoint", index))
            .group("breakpoint")
            .role(Role::Button)
            .reachable(cx)
            .aria_label(name.clone())
            .tooltip(hint(about))
            .relative()
            .h(u(26.))
            .w_full()
            .flex_none()
            .px(u(14.))
            .gap(u(8.))
            .overflow_hidden()
            .hover(move |style| style.bg(hover))
            .child(switch)
            .child(
                svg()
                    .path(sign(&shown))
                    .size(u(13.))
                    .flex_none()
                    .text_color(c(color)),
            )
            .child(text(name, 12.5, look.fg).flex_none())
            .child(text(detail, 12., look.muted).truncate())
            .child(buttons)
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(DebugPanelEvent::Show(shown.file.clone(), shown.line));
            }))
            .into_any_element()
    }

    /// A line of the list of breakpoints that belongs to no place in the code.
    fn render_other(
        &self,
        id: String,
        name: String,
        detail: String,
        color: Color,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let look = look(cx).clone();
        let hover = c(look.hover);
        row()
            .id(ElementId::Name(id.into()))
            .group("value")
            .relative()
            .h(u(26.))
            .w_full()
            .flex_none()
            .px(u(14.))
            .gap(u(8.))
            .overflow_hidden()
            .hover(move |style| style.bg(hover))
            .child(
                text(name, 12.5, color)
                    .font(look.code_font.clone())
                    .flex_none()
                    .max_w(relative(0.6))
                    .truncate(),
            )
            .child(text(detail, 12., look.muted).truncate())
    }

    fn render_function(&self, function: Function, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let trouble = self.debugger.read(cx).trouble_with(&function);
        let color = match function.off || trouble.is_some() {
            true => look.muted,
            false => look.fg,
        };
        let name = function.name.clone();
        let id = format!("function {name}");
        let switched = name.clone();
        let switch = Checkbox::new(ElementId::Name(format!("on {name}").into()))
            .small()
            .checked(!function.off)
            .on_click(cx.listener(move |this, on: &bool, _, cx| {
                let (name, off) = (switched.clone(), !on);
                this.debugger.update(cx, |debugger, cx| {
                    debugger.put_function(Function { name, off }, cx);
                });
            }));
        let removed = name.clone();
        let remove = self
            .small_button(format!("remove {name}"), "x", t("Remove"), cx)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.debugger
                    .update(cx, |debugger, cx| debugger.remove_function(&removed, cx));
            }));
        let detail = t("when it is called").to_owned();
        let line = self.render_other(id, format!("{name}()"), detail, color, cx);
        let line = line
            .child(self.hover_buttons([remove].into_iter(), cx))
            .when_some(trouble, |line, trouble| line.tooltip(hint(trouble)));
        self.after_sign(switch, line)
    }

    fn after_sign(&self, sign: impl IntoElement, line: Stateful<Div>) -> AnyElement {
        let sign = row().w(u(16.)).flex_none().justify_center().child(sign);
        row()
            .w_full()
            .ps(u(14.))
            .child(sign)
            .child(line.flex_1().min_w_0().ps(u(8.)))
            .into_any_element()
    }

    fn render_followed(&self, followed: Followed, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let number = followed.number;
        let remove = self
            .small_button(format!("unfollow {number}"), "x", t("Remove"), cx)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.debugger
                    .update(cx, |debugger, cx| debugger.forget_change(number, cx));
            }));
        let detail = t("when it changes").to_owned();
        let id = format!("followed {number}");
        let line = self.render_other(id, followed.name, detail, look.fg, cx);
        self.after_sign(
            icon("eye", 14., look.muted),
            line.child(self.hover_buttons([remove].into_iter(), cx)),
        )
    }

    fn render_breakpoints(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let debugger = self.debugger.read(cx);
        let [here, elsewhere] = debugger.listed_breakpoints();
        let functions = debugger.functions.clone();
        let picture = debugger.picture();
        let followed = picture.map(|picture| picture.followed.clone());
        let followed = followed.unwrap_or_default();
        let at_exceptions = debugger.at_exceptions;
        let mut lines = Vec::new();
        if debugger.breakpoints.is_empty() && functions.is_empty() && followed.is_empty() {
            let words = t(
                "Click beside a line number, and the program stops there. A right click also asks for a condition.",
            );
            lines.push(self.note(words, cx).into_any_element());
        }
        for (index, breakpoint) in here {
            lines.push(self.render_breakpoint(index, breakpoint, cx));
        }
        for function in functions {
            lines.push(self.render_function(function, cx));
        }
        for one in followed {
            lines.push(self.render_followed(one, cx));
        }
        if !elsewhere.is_empty() {
            let words = t("In other folders");
            lines.push(self.note(words, cx).into_any_element());
        }
        for (index, breakpoint) in elsewhere {
            lines.push(self.render_breakpoint(index, breakpoint, cx));
        }
        let exceptions = Checkbox::new("exceptions")
            .small()
            .label(t("When C++ throws an exception"))
            .checked(at_exceptions)
            .on_click(cx.listener(|this, on: &bool, _, cx| {
                this.debugger
                    .update(cx, |debugger, cx| debugger.set_exceptions(*on, cx));
            }));
        lines.push(
            row()
                .px(u(14.))
                .h(u(28.))
                .child(exceptions)
                .into_any_element(),
        );
        lines
    }

    fn render_state(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let debugger = self.debugger.read(cx);
        let Some((words, good)) = debugger.status() else {
            let start = main_button("debug-start", "bug", t("Debug"), cx)
                .on_click(|_, window, cx| window.dispatch_action(Box::new(Do(Command::Debug)), cx));
            return column()
                .flex_none()
                .px(u(14.))
                .pb(u(12.))
                .gap(u(10.))
                .child(paragraph(
                    t("Run the program step by step and look at its values."),
                    12.5,
                    look.muted,
                ))
                .child(row().child(start))
                .into_any_element();
        };
        let (sign, color, words) = match (debugger.state(), good) {
            (Some(State::Stopped), true) => ("pause", look.warn, words),
            (Some(State::Stopped), false) => ("circle-x", look.bad, words),
            (Some(State::Starting), _) => ("bug", look.muted, words),
            _ => ("play", look.accent, t("The program is running").to_owned()),
        };
        row()
            .flex_none()
            .items_start()
            .px(u(14.))
            .pb(u(12.))
            .gap(u(8.))
            .child(div().pt(u(2.)).child(icon(sign, 14., color)))
            .child(paragraph(words, 13., look.fg).flex_1().min_w_0())
            .into_any_element()
    }
}

impl Render for DebugPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_open = |section: Section| !self.closed.contains(&section);
        let is_active = self.debugger.read(cx).is_active();
        let has_picture = self.debugger.read(cx).picture().is_some();

        let mut sections = column()
            .id("debug-sections")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .pb(u(12.));
        if is_active {
            let mut variables = self.section(Section::Variables, t("Variables"), Vec::new(), cx);
            if is_open(Section::Variables) {
                let lines = self.debugger.read(cx).picture();
                let lines = lines.map(|picture| picture.variables()).unwrap_or_default();
                if has_picture && lines.is_empty() {
                    variables = variables.child(self.note(t("This function has none."), cx));
                }
                for line in lines {
                    variables = variables.child(self.render_line(line, false, cx));
                }
            }
            sections = sections.child(variables);
        }
        let mut watch = self.section(Section::Watch, t("Watch"), Vec::new(), cx);
        if is_open(Section::Watch) {
            let debugger = self.debugger.read(cx);
            let lines = match debugger.picture() {
                Some(picture) => picture.watched(),
                None => debugger
                    .watches
                    .iter()
                    .map(|expression| Line {
                        path: expression.clone(),
                        depth: 0,
                        content: Content::Problem(expression.clone(), String::new()),
                    })
                    .collect(),
            };
            for line in lines {
                watch = watch.child(self.render_line(line, true, cx));
            }
            watch = watch.child(
                div()
                    .px(u(12.))
                    .pt(u(4.))
                    .pb(u(10.))
                    .child(Input::new(&self.watch).small()),
            );
        }
        sections = sections.child(watch);
        if is_active {
            let mut calls = self.section(Section::Calls, t("Call stack"), Vec::new(), cx);
            if is_open(Section::Calls) {
                calls = calls.children(self.render_calls(cx));
            }
            sections = sections.child(calls);
        }
        let add = icon_button("add-function", "plus", t("Stop in a function…"), cx)
            .size(u(22.))
            .on_click(cx.listener(|_, _, window, cx| {
                cx.stop_propagation();
                window.dispatch_action(Box::new(Do(Command::StopInFunction)), cx);
            }))
            .into_any_element();
        let debugger = self.debugger.read(cx);
        let has_any = !debugger.breakpoints.is_empty() || !debugger.functions.is_empty();
        let remove_all = has_any.then(|| {
            icon_button("remove-all", "trash", t("Remove all breakpoints"), cx)
                .size(u(22.))
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.debugger
                        .update(cx, |debugger, cx| debugger.remove_all_breakpoints(cx));
                }))
                .into_any_element()
        });
        let buttons = [add].into_iter().chain(remove_all).collect();
        let mut breakpoints = self.section(Section::Breakpoints, t("Breakpoints"), buttons, cx);
        if is_open(Section::Breakpoints) {
            breakpoints = breakpoints.children(self.render_breakpoints(cx));
        }
        sections = sections.child(breakpoints);

        column()
            .size_full()
            .child(
                row()
                    .h(u(38.))
                    .flex_none()
                    .ps(u(14.))
                    .pe(u(8.))
                    .child(heading(t("Debug||menu"), cx))
                    .child(div().flex_1())
                    .child(command_button("scroll-text", Command::DebugConsole, cx)),
            )
            .child(self.render_state(cx))
            .child(sections)
    }
}
