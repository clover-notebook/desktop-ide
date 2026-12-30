//! What is known about the selected block, beside the picture, or what a search found.

use std::ops::Range;

use clover_map::drawing::{label, origin};
use clover_map::{Kind, Link, LinkKind, Map, Place, StepKind};
use clover_words::{plural, t};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::{prelude::*, *};

use super::picture::color_of;
use super::{CodeMap, Tab, View};
use crate::look::{Look, c, look, u};
use crate::sides::Sides;
use crate::widgets::{Reachable, column, icon, paragraph, quiet_button, row, text};

/// More places than this for one thing are only counted.
const MOST: usize = 60;

/// Links in one direction, with a title for each kind.
struct Group {
    title: &'static str,
    /// The symbol at the other end, and all places.
    lines: Vec<(usize, Vec<usize>)>,
}

fn groups(map: &Map, symbol: usize) -> Vec<Group> {
    let mut groups = [
        (t("Called by"), Vec::new()),
        (t("Calls"), Vec::new()),
        (t("Used by"), Vec::new()),
        (t("Uses"), Vec::new()),
    ]
    .map(|(title, lines)| Group { title, lines });
    for (index, link) in map.links.iter().enumerate() {
        let is_call = usize::from(!link.kind.is_call()) * 2;
        let mut add = |group: usize, other: usize| {
            let lines: &mut Vec<(usize, Vec<usize>)> = &mut groups[group].lines;
            match lines.iter_mut().find(|(known, _)| *known == other) {
                Some((_, places)) => places.push(index),
                None => lines.push((other, vec![index])),
            }
        };
        if link.to == symbol {
            add(is_call, link.from);
        }
        // Its own variables are in the block already.
        let is_own = map.symbols[link.to].owner == Some(symbol);
        if link.from == symbol && !(is_own && !link.kind.is_call()) {
            add(is_call + 1, link.to);
        }
    }
    groups
        .into_iter()
        .filter(|group| !group.lines.is_empty())
        .collect()
}

fn verb(kind: LinkKind) -> Option<&'static str> {
    match kind {
        LinkKind::Write => Some(t("changes it")),
        LinkKind::Address => Some(t("takes its address")),
        LinkKind::PointerCall => Some("through a pointer"),
        LinkKind::Call | LinkKind::Use => None,
    }
}

impl CodeMap {
    pub(super) fn render_side(&self, is_wide: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let look = look(cx).clone();
        let map = self.map.clone()?;
        let is_searching = !self.search.read(cx).value().trim().is_empty();
        let inside = match self.selected {
            _ if is_searching => self.render_results(&map, &look, cx),
            Some(symbol) => self.render_symbol(&map, symbol, &look, cx),
            None => return None,
        };
        let side = column()
            .flex_none()
            .bg(c(look.side))
            .border_color(c(look.line))
            .map(|side| match is_wide {
                true => side.w(u(330.)).h_full().border_start(),
                false => side.w_full().h(relative(0.42)).border_t_1(),
            });
        Some(side.child(inside).into_any_element())
    }

    fn render_results(&self, map: &Map, look: &Look, cx: &mut Context<Self>) -> AnyElement {
        let (found, count) = self.results(cx);
        let title = match count {
            0 => t("Nothing has this name").to_owned(),
            count => plural(count, "{count} name", "{count} names", &[]),
        };
        let lines = found
            .into_iter()
            .enumerate()
            .map(|(index, symbol)| self.render_name(("found", index), map, symbol, look, cx));
        let lines: Vec<_> = lines.collect();
        div()
            .id("map-results")
            .size_full()
            .overflow_y_scrollbar()
            .child(
                column()
                    .p(u(8.))
                    .child(text(title, 12., look.muted).px(u(8.)).py(u(4.)))
                    .children(lines),
            )
            .into_any_element()
    }

    /// A line for a symbol, which selects it.
    fn render_name(
        &self,
        id: impl Into<ElementId>,
        map: &Map,
        symbol: usize,
        look: &Look,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let it = &map.symbols[symbol];
        let hover = c(look.hover);
        let about = match it.owner {
            Some(owner) => t!("in {name}", name = map.symbols[owner].name),
            None => origin(map, symbol).unwrap_or_else(|| label(it.kind).to_owned()),
        };
        row()
            .id(id)
            .role(Role::Button)
            .reachable(cx)
            .aria_label(format!("{}, {about}", it.name))
            .min_h(u(27.))
            .px(u(8.))
            .gap(u(8.))
            .rounded(u(6.))
            .hover(move |style| style.bg(hover))
            .child(
                div()
                    .size(u(8.))
                    .flex_none()
                    .rounded(u(2.5))
                    .bg(c(color_of(it.kind, look))),
            )
            .child(
                text(it.name.clone(), 12.5, look.fg)
                    .font(look.code_font.clone())
                    .min_w_0()
                    .truncate(),
            )
            .child(
                text(about, 11.5, look.hint)
                    .flex_1()
                    .min_w(u(60.))
                    .text_end()
                    .truncate(),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.choose(symbol, window, cx)))
    }

    /// A line of the code, which opens it.
    fn render_code(
        &self,
        id: impl Into<ElementId>,
        place: Place,
        code: String,
        look: &Look,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let hover = c(look.hover);
        row()
            .id(id)
            .role(Role::Link)
            .reachable(cx)
            .aria_label(t!("Line {line}: {code}", line = place.line, code))
            .min_h(u(23.))
            .px(u(8.))
            .gap(u(8.))
            .rounded(u(6.))
            .hover(move |style| style.bg(hover))
            .child(
                text(place.line.to_string(), 11., look.hint)
                    .font(look.code_font.clone())
                    .min_w(u(28.))
                    .flex_none()
                    .text_end(),
            )
            .child(
                text(code, 12., look.soft)
                    .font(look.code_font.clone())
                    .min_w_0()
                    .truncate(),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.open_place(place, cx)))
    }

    fn render_symbol(
        &self,
        map: &Map,
        symbol: usize,
        look: &Look,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let it = &map.symbols[symbol];
        let mut head = column()
            .px(u(8.))
            .pb(u(8.))
            .gap(u(6.))
            .child(text(label(it.kind), 11.5, look.muted))
            .child(
                paragraph(it.name.clone(), 15., look.fg)
                    .font(look.code_font.clone())
                    .font_weight(FontWeight::SEMIBOLD),
            );
        if !it.declaration.is_empty() && it.declaration != it.name {
            let words = paragraph(it.declaration.clone(), 12., look.soft);
            head = head.child(words.font(look.code_font.clone()));
        }
        let about = match it.kind {
            Kind::External => Some(t("No file of the project has its code.")),
            Kind::Unclear => Some(t(
                "Several functions have this name, and the text doesn't tell which one is meant.",
            )),
            Kind::Pointer => Some(t(
                "A variable holds this function, so only a run shows which one it is.",
            )),
            Kind::Prototype => Some(t(
                "It is declared here, but no file of the project has its code.",
            )),
            _ => None,
        };
        let about = about
            .map(str::to_owned)
            .or_else(|| it.documentation.clone());
        head = head.children(about.map(|about| paragraph(about, 12.5, look.muted)));
        let places = it.place.iter().chain(&it.also_at).copied();
        let places: Vec<_> = places
            .take(6)
            .enumerate()
            .map(|(index, place)| {
                let source = &map.sources[place.source];
                let name = source
                    .path
                    .strip_prefix(self.root.as_deref().unwrap_or("".as_ref()));
                let name = name
                    .unwrap_or(&source.path)
                    .to_string_lossy()
                    .replace('\\', "/");
                let name = format!("{name}:{}", place.line);
                row()
                    .id(("map-place", index))
                    .role(Role::Link)
                    .reachable(cx)
                    .aria_label(name.clone())
                    .gap(u(6.))
                    .cursor_pointer()
                    .child(icon("file-text", 12., look.accent))
                    .child(text(name, 12., look.accent).min_w_0().truncate())
                    .on_click(cx.listener(move |this, _, _, cx| this.open_place(place, cx)))
            })
            .collect();
        head = head.children(places);
        let mut buttons = row().pt(u(4.)).gap(u(8.)).flex_wrap();
        if it.kind == Kind::Function && it.place.is_some() {
            let edit = quiet_button("map-blocks", "blocks", t("Edit as blocks"), cx);
            buttons = buttons.child(edit.on_click(cx.listener(move |this, _, _, cx| {
                this.edit_as_blocks(symbol, cx);
            })));
        }
        if self.view != View::Around {
            let around = quiet_button(
                "map-around",
                "workflow",
                t("Show only what is around it"),
                cx,
            );
            let around = around.on_click(cx.listener(|this, _, _, cx| {
                this.set_view(View::Around, cx);
            }));
            buttons = buttons.child(around);
        }
        head = head.child(buttons);
        let has_steps = !it.steps.is_empty();
        let tabs = [
            (Tab::Connections, t("Connections")),
            (Tab::Steps, t("Steps")),
        ];
        let tabs = tabs.map(|(tab, name)| {
            let about = match tab {
                Tab::Connections => t("Who calls it, and what it calls and uses"),
                Tab::Steps => t("Its statements in the order of the code"),
            };
            super::choice(name, name, about, self.tab == tab, true, look).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.tab = tab;
                    cx.notify();
                },
            ))
        });
        let tabs = has_steps.then(|| row().gap(u(4.)).px(u(2.)).children(tabs));
        let lines = match self.tab {
            Tab::Steps if has_steps => self.render_steps(map, symbol, look, cx),
            _ => self.render_groups(map, symbol, look, cx),
        };
        div()
            // Another symbol starts at its top.
            .id(("map-details", symbol))
            .size_full()
            .overflow_y_scrollbar()
            .child(
                column()
                    .p(u(8.))
                    .pt(u(12.))
                    .child(head)
                    .children(tabs)
                    .children(lines),
            )
            .into_any_element()
    }

    fn render_groups(
        &self,
        map: &Map,
        symbol: usize,
        look: &Look,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut lines = Vec::new();
        for (number, group) in groups(map, symbol).into_iter().enumerate() {
            let title = text(group.title, 11.5, look.muted).font_weight(FontWeight::SEMIBOLD);
            lines.push(title.px(u(8.)).pt(u(12.)).pb(u(3.)).into_any_element());
            let count = group.lines.len();
            for (other, links) in group.lines.into_iter().take(MOST) {
                let id = ElementId::from(SharedString::from(format!("map-{number}-{other}")));
                lines.push(
                    self.render_name(id, map, other, look, cx)
                        .into_any_element(),
                );
                for link in links.into_iter().take(MOST) {
                    lines.extend(self.render_link(map, link, &map.links[link], look, cx));
                }
            }
            if count > MOST {
                let words = t!("and {count} more", count = count - MOST);
                lines.push(text(words, 12., look.muted).px(u(8.)).into_any_element());
            }
        }
        if lines.is_empty() {
            let words = t("Nothing in these files calls or uses it, and it calls nothing.");
            let words = paragraph(words, 12.5, look.muted);
            lines.push(words.px(u(8.)).pt(u(10.)).into_any_element());
        }
        lines
    }

    fn render_link(
        &self,
        map: &Map,
        index: usize,
        link: &Link,
        look: &Look,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let code = self.render_code(
            ("map-link", index),
            link.place,
            map.line(link.place),
            look,
            cx,
        );
        let mut lines = vec![code.into_any_element()];
        let note = |words: String| {
            text(words, 11.5, look.muted)
                .font(look.code_font.clone())
                .ps(u(52.))
                .pe(u(8.))
                .pb(u(2.))
                .truncate()
                .into_any_element()
        };
        lines.extend(verb(link.kind).map(|words| note(words.to_owned())));
        for &(parameter, value) in &link.inputs {
            let name = &map.symbols[parameter].name;
            lines.push(note(format!("{name} = {}", map.text(value))));
        }
        lines
    }

    fn render_steps(
        &self,
        map: &Map,
        symbol: usize,
        look: &Look,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        const MOST_STEPS: usize = 400;
        let steps = &map.symbols[symbol].steps;
        let shown: Range<usize> = 0..steps.len().min(MOST_STEPS);
        let mut lines: Vec<_> = steps[shown]
            .iter()
            .enumerate()
            .map(|(index, step)| {
                let color = match step.kind {
                    StepKind::Test | StepKind::Loop | StepKind::Case | StepKind::Else => {
                        look.keyword
                    }
                    StepKind::Return | StepKind::Jump => look.string,
                    StepKind::Call => look.func,
                    StepKind::Declare | StepKind::Other => look.hint,
                };
                let depth = step.depth.min(8) as f32;
                let sign = div()
                    .w(u(3.))
                    .h(u(13.))
                    .flex_none()
                    .rounded(u(1.5))
                    .bg(c(color));
                let code = map.text(step.place);
                let code = self.render_code(("map-step", index), step.place, code, look, cx);
                row()
                    .ps(u(8. + depth * 14.))
                    .child(sign)
                    .child(code.flex_1().min_w_0())
                    .into_any_element()
            })
            .collect();
        if steps.len() > MOST_STEPS {
            let words = t!("and {count} more", count = steps.len() - MOST_STEPS);
            lines.push(text(words, 12., look.muted).px(u(8.)).into_any_element());
        }
        lines
    }
}
