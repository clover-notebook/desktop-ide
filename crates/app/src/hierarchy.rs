//! Who calls a function, what a type comes from and which files include each other, as
//! a tree that asks for each part when someone opens it. What starts it is in
//! `workbench/hierarchy.rs`.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use clover_language::lsp_types::{CallHierarchyItem, Position, TypeHierarchyItem};
use clover_language::outline::Kind;
use clover_words::{plural, t};
use gpui_kit::{prelude::*, *};

use crate::look::{c, look, u};
use crate::notebook::cell_of;
use crate::outline::sign;
use crate::sides::Sides;
use crate::walk::Walk;
use crate::widgets::{Reachable, column, file_icon, hint, icon, row, text};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subject {
    Calls,
    Types,
    Includes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// Who calls it, what it comes from, who includes it.
    Up,
    /// What it calls, what comes from it, what it includes.
    Down,
}

/// What can be asked about.
#[derive(Clone, Debug)]
pub enum Target {
    Function(Box<CallHierarchyItem>),
    Type(Box<TypeHierarchyItem>),
    File(PathBuf),
}

impl Target {
    fn is_same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Function(one), Self::Function(other)) => {
                (&one.uri, one.selection_range) == (&other.uri, other.selection_range)
            }
            (Self::Type(one), Self::Type(other)) => {
                (&one.uri, one.selection_range) == (&other.uri, other.selection_range)
            }
            (Self::File(one), Self::File(other)) => one == other,
            _ => false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Found {
    pub name: String,
    /// `None` for a file.
    pub kind: Option<Kind>,
    /// Where a click leads. A file of the system has no place here.
    pub place: Option<(PathBuf, Position)>,
    /// How often it calls or is called there.
    pub times: usize,
    /// `None` when nothing more is known about it.
    pub target: Option<Target>,
}

type Answer = Result<Vec<Found>, String>;
pub type Asker = Rc<dyn Fn(&Target, Direction, &mut App) -> Task<Answer>>;

pub enum HierarchyEvent {
    Open(PathBuf, Position),
}

enum Inside {
    Unknown,
    Asking(#[allow(dead_code, reason = "dropping it would stop the question")] Task<()>),
    Known(Vec<usize>),
    Failed(String),
}

struct Branch {
    found: Found,
    around: Option<usize>,
    depth: usize,
    is_open: bool,
    /// It is around itself, so opening it again would never end.
    is_again: bool,
    inside: Inside,
}

struct Tree {
    subject: Subject,
    direction: Direction,
    /// Someone wanted this direction, and not only the app.
    is_chosen: bool,
    asker: Asker,
    /// The folder of the project, which paths don't need to name.
    folder: Option<PathBuf>,
    /// The first one is what the question was about.
    branches: Vec<Branch>,
}

#[derive(Default)]
pub struct Hierarchy {
    tree: Option<Tree>,
    /// The branches that can be seen, from top to bottom.
    rows: Vec<usize>,
    chosen: Option<usize>,
    walk: Walk,
}

impl EventEmitter<HierarchyEvent> for Hierarchy {}

impl Hierarchy {
    pub fn is_empty(&self) -> bool {
        self.tree.is_none()
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        *self = Self::default();
        cx.notify();
    }

    pub fn start(
        &mut self,
        subject: Subject,
        root: Found,
        folder: Option<PathBuf>,
        asker: Asker,
        cx: &mut Context<Self>,
    ) {
        self.tree = Some(Tree {
            subject,
            direction: Direction::Up,
            is_chosen: false,
            asker,
            folder,
            branches: vec![Branch::new(root, None, 0)],
        });
        self.open(0, cx);
    }

    fn turn(&mut self, direction: Direction, cx: &mut Context<Self>) {
        let Some(tree) = &mut self.tree else { return };
        tree.direction = direction;
        tree.is_chosen = true;
        tree.start_again();
        self.open(0, cx);
    }

    fn open(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(tree) = &mut self.tree else { return };
        let branch = &mut tree.branches[at];
        branch.is_open = true;
        if at == 0 {
            self.chosen = None;
        }
        let target = branch.found.target.clone();
        if let Some(target) = target.filter(|_| matches!(branch.inside, Inside::Unknown)) {
            let answer = (tree.asker)(&target, tree.direction, cx);
            tree.branches[at].inside = Inside::Asking(cx.spawn(async move |this, cx| {
                let answer = answer.await;
                let _ = this.update(cx, |this, cx| this.put(at, answer, cx));
            }));
        }
        self.arrange(cx);
    }

    fn put(&mut self, at: usize, answer: Answer, cx: &mut Context<Self>) {
        let Some(tree) = &mut self.tree else { return };
        let nothing = answer.as_ref().is_ok_and(Vec::is_empty);
        if at == 0 && nothing && !tree.is_chosen && tree.direction == Direction::Up {
            // Nobody calls `main`, but it calls others.
            tree.direction = Direction::Down;
            tree.start_again();
            return self.open(0, cx);
        }
        tree.put(at, answer);
        self.arrange(cx);
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        self.rows = self.tree.as_ref().map(Tree::rows).unwrap_or_default();
        cx.notify();
    }

    fn click(&mut self, at: usize, cx: &mut Context<Self>) {
        self.chosen = Some(at);
        let tree = self.tree.as_ref();
        if let Some((path, place)) = tree.and_then(|tree| tree.branches[at].found.place.clone()) {
            cx.emit(HierarchyEvent::Open(path, place));
        }
        cx.notify();
    }

    fn fold(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(tree) = &mut self.tree else { return };
        if tree.branches[at].is_open {
            tree.branches[at].is_open = false;
            self.arrange(cx);
        } else {
            self.open(at, cx);
        }
    }

    fn render_row(&self, tree: &Tree, row_at: usize, cx: &Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let at = self.rows[row_at];
        let branch = &tree.branches[at];
        let found = &branch.found;
        let can_open = found.target.is_some()
            && !branch.is_again
            && !matches!(&branch.inside, Inside::Known(inside) if inside.is_empty());
        let is_open = branch.is_open;
        let arrow = can_open.then(|| {
            let name = match branch.is_open {
                true => "chevron-down",
                false => "chevron-right",
            };
            icon(name, 13., look.hint)
        });
        let arrow = div()
            .id(("open", row_at))
            .flex_none()
            .size(u(13.))
            .when_some(arrow, |slot, arrow| {
                slot.role(Role::Button)
                    .aria_label(t("Show or hide what is inside"))
                    .child(arrow)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.fold(at, cx);
                    }))
            });
        let sign = match found.kind {
            Some(kind) => sign(kind, cx).into_any_element(),
            None => file_icon(&found.name, 15., cx),
        };
        let place = found.place.as_ref();
        let place = place.map(|(path, place)| {
            let words = short(path, tree.folder.as_deref());
            match found.kind {
                None if at == 0 => words,
                _ => format!("{words}:{}", place.line + 1),
            }
        });
        let note = match &branch.inside {
            _ if branch.is_again => Some("again".to_owned()),
            Inside::Asking(_) => Some(t("Looking").to_owned()),
            Inside::Failed(why) => Some(why.clone()),
            Inside::Known(inside) if inside.is_empty() && at == 0 => {
                Some(nothing(tree.subject, tree.direction).to_owned())
            }
            _ => None,
        };
        let hover = c(look.hover);
        let is_chosen = self.chosen == Some(at);
        let words = match &place {
            Some(place) => format!("{}, {place}", found.name),
            None => found.name.clone(),
        };
        let line = row()
            .id(("branch", row_at))
            .role(Role::Button)
            .aria_label(words.clone())
            .tooltip(hint(words))
            .h(u(25.))
            .w_full()
            .ps(u(12. + 16. * branch.depth as f32))
            .pe(u(12.))
            .gap(u(7.))
            .overflow_hidden()
            .when(is_chosen, |line| line.bg(c(look.pick)))
            .when(!is_chosen, |line| line.hover(move |style| style.bg(hover)))
            .child(arrow)
            .child(sign)
            .child(text(found.name.clone(), 13., look.fg).flex_none())
            .when(found.times > 1, |line| {
                line.child(
                    text(
                        plural(found.times, "{count} time", "{count} times", &[]),
                        12.,
                        look.soft,
                    )
                    .flex_none(),
                )
            })
            .children(place.map(|place| text(place, 12., look.hint).min_w_0().truncate()))
            .children(note.map(|note| text(note, 12., look.muted).flex_none()))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                let turns = match event.keystroke.key.as_str() {
                    "right" => !is_open,
                    "left" => is_open,
                    _ => false,
                };
                if turns && can_open {
                    this.fold(at, cx);
                }
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.click(at, cx)));
        self.walk.line(row_at, line, cx).into_any_element()
    }
}

impl Branch {
    fn new(found: Found, around: Option<usize>, depth: usize) -> Self {
        Self {
            found,
            around,
            depth,
            is_open: false,
            is_again: false,
            inside: Inside::Unknown,
        }
    }
}

impl Tree {
    fn start_again(&mut self) {
        self.branches.truncate(1);
        self.branches[0].inside = Inside::Unknown;
    }

    fn put(&mut self, at: usize, answer: Answer) {
        self.branches[at].inside = match answer {
            Err(why) => Inside::Failed(why),
            Ok(all) => {
                let first = self.branches.len();
                let depth = self.branches[at].depth + 1;
                for found in all {
                    let mut branch = Branch::new(found, Some(at), depth);
                    branch.is_again = self.is_around(at, &branch.found);
                    self.branches.push(branch);
                }
                Inside::Known((first..self.branches.len()).collect())
            }
        };
    }

    fn is_around(&self, at: usize, found: &Found) -> bool {
        let Some(target) = &found.target else {
            return false;
        };
        let mut around = std::iter::successors(Some(at), |&at| self.branches[at].around);
        around.any(|at| {
            let other = self.branches[at].found.target.as_ref();
            other.is_some_and(|other| other.is_same(target))
        })
    }

    fn rows(&self) -> Vec<usize> {
        let mut rows = Vec::new();
        let mut next = vec![0];
        while let Some(at) = next.pop() {
            rows.push(at);
            let branch = &self.branches[at];
            if let Inside::Known(inside) = &branch.inside
                && branch.is_open
            {
                next.extend(inside.iter().rev());
            }
        }
        rows
    }
}

fn directions(subject: Subject) -> [(Direction, &'static str); 2] {
    let (up, down) = match subject {
        Subject::Calls => (t("Who calls it"), t("What it calls")),
        Subject::Types => (t("What it comes from"), t("What comes from it")),
        Subject::Includes => (t("Who includes it"), t("What it includes")),
    };
    [(Direction::Up, up), (Direction::Down, down)]
}

fn nothing(subject: Subject, direction: Direction) -> &'static str {
    match (subject, direction) {
        (Subject::Calls, Direction::Up) => t("Nothing in this project calls it."),
        (Subject::Calls, Direction::Down) => t("It calls no function of this project."),
        (Subject::Types, Direction::Up) => t("It comes from no other type."),
        (Subject::Types, Direction::Down) => t("No type in this project comes from it."),
        (Subject::Includes, Direction::Up) => t("No file in this project includes it."),
        (Subject::Includes, Direction::Down) => t("It includes nothing."),
    }
}

/// A path as people know it.
fn short(path: &Path, folder: Option<&Path>) -> String {
    let short = |path: &Path| {
        let inside = folder.and_then(|folder| path.strip_prefix(folder).ok());
        inside.unwrap_or(path).to_string_lossy().replace('\\', "/")
    };
    match cell_of(path) {
        Some((notebook, cell)) => t!(
            "{short}, cell {cell}",
            short = short(notebook),
            cell = cell + 1
        ),
        None => short(path),
    }
}

impl Render for Hierarchy {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let page = column().size_full();
        let Some(tree) = &self.tree else {
            return page;
        };
        let hover = c(look.hover);
        let choices = directions(tree.subject).map(|(direction, words)| {
            let is_on = tree.direction == direction;
            row()
                .id(words)
                .role(Role::RadioButton)
                .reachable(cx)
                .aria_label(words)
                .aria_selected(is_on)
                .h(u(25.))
                .px(u(10.))
                .rounded(u(6.))
                .when(is_on, |choice| choice.bg(c(look.pick)))
                .when(!is_on, |choice| choice.hover(move |style| style.bg(hover)))
                .child(text(words, 12.5, if is_on { look.fg } else { look.muted }))
                .on_click(cx.listener(move |this, _, _, cx| this.turn(direction, cx)))
        });
        let list = uniform_list(
            "hierarchy",
            self.rows.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                let Some(tree) = &this.tree else {
                    return Vec::new();
                };
                range.map(|row| this.render_row(tree, row, cx)).collect()
            }),
        )
        .track_scroll(&self.walk.scroll)
        .size_full();
        let count = self.rows.len();
        let list = self.walk.around(list, count, |_| true, window, cx);
        page.child(
            row()
                .flex_none()
                .gap(u(4.))
                .px(u(10.))
                .py(u(6.))
                .children(choices),
        )
        .child(list)
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn file(name: &str) -> Found {
        Found {
            name: name.to_owned(),
            kind: None,
            place: None,
            times: 1,
            target: Some(Target::File(name.into())),
        }
    }

    #[test]
    fn stops_where_a_branch_would_come_again() {
        let mut tree = Tree {
            subject: Subject::Includes,
            direction: Direction::Down,
            is_chosen: true,
            asker: Rc::new(|_, _, _| Task::ready(Ok(Vec::new()))),
            folder: None,
            branches: vec![Branch::new(file("a.h"), None, 0)],
        };
        tree.put(0, Ok(vec![file("b.h"), file("c.h")]));
        tree.put(1, Ok(vec![file("c.h"), file("a.h")]));
        assert_eq!(tree.rows(), [0]);
        tree.branches[0].is_open = true;
        assert_eq!(tree.rows(), [0, 1, 2]);
        tree.branches[1].is_open = true;
        assert_eq!(tree.rows(), [0, 1, 3, 4, 2]);
        let again: Vec<_> = tree.branches.iter().map(|branch| branch.is_again).collect();
        assert_eq!(again, [false, false, false, false, true]);
        assert_eq!(tree.branches[4].depth, 2);
    }

    #[test]
    fn names_places_shortly() {
        let folder = Path::new("/p");
        assert_eq!(short(Path::new("/p/src/a.c"), Some(folder)), "src/a.c");
        assert_eq!(short(Path::new("/q/a.c"), Some(folder)), "/q/a.c");
        let cell = Path::new("/p/notes.ccnb/cell-3.c");
        assert_eq!(short(cell, Some(folder)), "notes.ccnb, cell 3");
    }
}
