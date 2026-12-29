//! What people can add, beside the blocks.

use clover_blocks::{Group, Role, Sort, Tool, What, tools};
use clover_words::t;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::{prelude::*, *};

use super::draw::color_of_tool;
use super::{BlocksPage, Carried, Moving};
use crate::look::{Look, c, look, u};
use crate::sides::Sides;
use crate::widgets::{column, hint, row, text};

/// More names than this are a list to read, not one to choose from.
const NAMES: usize = 40;

fn title(words: &'static str, look: &Look) -> Div {
    text(words, 11.5, look.muted)
        .font_weight(FontWeight::SEMIBOLD)
        .px(u(6.))
        .pt(u(12.))
        .pb(u(5.))
}

impl BlocksPage {
    pub(super) fn render_tools(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let mut inside = column().px(u(10.)).pb(u(14.));
        if let Some(program) = &self.program {
            let value = self.selected_value();
            let role = self
                .rows
                .get(self.row)
                .and_then(|row| program.after(row.what, &self.closed))
                .map_or(Role::File, |(list, _)| program.lists[list].role);
            let fitting: Vec<Tool> = match value {
                Some(_) => Tool::ALL
                    .iter()
                    .copied()
                    .filter(|tool| tool.group() == Group::Values)
                    .collect(),
                None => tools(role, program.is_cpp).collect(),
            };
            let is_start = matches!(
                self.rows.get(self.row).map(|row| row.what),
                Some(What::Start)
            );
            let fitting: Vec<_> = fitting
                .into_iter()
                .filter(|&tool| {
                    // Nobody needs a second one.
                    tool != Tool::Main || is_start || !program.text.contains(" main(")
                })
                .collect();
            if let Some(value) = value {
                let names = program.names_at(value);
                if !names.is_empty() {
                    inside = inside.child(title(t("Names here"), &look));
                }
                for (index, known) in names.into_iter().take(NAMES).enumerate() {
                    let words = match known.sort {
                        Sort::Function => {
                            format!("{}({})", known.name, vec!["0"; known.values].join(", "))
                        }
                        _ => known.name.clone(),
                    };
                    let color = match known.sort {
                        Sort::Function => look.func,
                        Sort::Constant => look.number,
                        _ => look.type_,
                    };
                    let detail = known.kind.clone();
                    let moving = Moving {
                        what: Carried::Name(words.clone()),
                        title: words.clone().into(),
                    };
                    inside = inside.child(
                        self.render_tool(("name", index), known.name.clone(), color, moving, &look)
                            .child(
                                text(detail, 11.5, look.hint)
                                    .font(look.code_font.clone())
                                    .min_w_0()
                                    .truncate(),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.use_name(&words, window, cx)
                            })),
                    );
                }
            }
            for group in Group::ALL {
                let mut tools = fitting
                    .iter()
                    .filter(|tool| tool.group() == group)
                    .peekable();
                if tools.peek().is_none() {
                    continue;
                }
                inside = inside.child(title(group.title(), &look));
                for &tool in tools {
                    let moving = Moving {
                        what: Carried::New(tool),
                        title: tool.title().into(),
                    };
                    let color = color_of_tool(tool, &look);
                    inside = inside.child(
                        self.render_tool(
                            ("tool", tool as usize),
                            tool.title().to_owned(),
                            color,
                            moving,
                            &look,
                        )
                        .when(!tool.about().is_empty(), |button| {
                            button.tooltip(hint(tool.about()))
                        })
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                window.focus(&this.focus, cx);
                                this.add(tool, window, cx);
                            },
                        )),
                    );
                }
            }
        }
        div()
            .id("block-tools")
            .flex_none()
            .w(u(188.))
            .h_full()
            .bg(c(look.side))
            .border_end()
            .border_color(c(look.edge))
            .overflow_y_scrollbar()
            .child(inside)
            .into_any_element()
    }

    fn render_tool(
        &self,
        id: impl Into<ElementId>,
        name: String,
        color: clover_settings::themes::Color,
        moving: Moving,
        look: &Look,
    ) -> Stateful<Div> {
        let hover = c(look.hover);
        row()
            .id(id)
            .h(u(27.))
            .px(u(6.))
            .gap(u(9.))
            .rounded(u(6.))
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .role(gpui_kit::Role::Button)
            .aria_label(t!("Add {name}", name))
            .child(
                div()
                    .flex_none()
                    .w(u(4.))
                    .h(u(14.))
                    .rounded(u(2.))
                    .bg(c(color)),
            )
            .child(text(name, 13., look.fg).flex_none())
            .on_drag(moving, |moving, _, _, cx| cx.new(|_| moving.clone()))
    }
}
