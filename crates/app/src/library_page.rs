//! The page of libraries: one button adds one to the project.

mod more;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use clover_libraries::own::{Own as Added, cmake::id as id_for_cmake};
use clover_libraries::recipe::{self, Category, Recipe};
use clover_words::{msg, plural, t};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{prelude::*, *};

use crate::libraries::{Libraries, Progress};
use crate::look::{c, look, u, zoom};
use crate::sides::{Sides, is_right_to_left};
use crate::widgets::{
    ProgressLine, Reachable, column, heading, hint, icon, icon_button, logo, main_button,
    paragraph, quiet_button, row, text,
};

pub use more::MoreAct;

/// Below this width, in units, the groups are between the title and the cards.
const ROOM_FOR_GROUPS: f32 = 760.;
const CARD: f32 = 300.;
const GAP: f32 = 14.;

#[derive(Clone)]
pub enum LibraryEvent {
    /// Shows a tab about it.
    Open(&'static Recipe),
    /// Downloads and builds them, so that every program can use them.
    Install(Vec<&'static Recipe>),
    /// Notes it in the project and includes it in the open file.
    Add(&'static Recipe),
    Remove(&'static Recipe),
    Delete(&'static Recipe),
    Example {
        source: &'static str,
        is_cpp: bool,
        /// The name of the library, if it isn't on this computer.
        lacks: Option<String>,
    },
    Own(OwnAct),
    More(MoreAct),
}

/// What to do with a library that the person added, by its name.
#[derive(Clone)]
pub enum OwnAct {
    Add,
    Include(String),
    /// Takes it out of a project that CMake builds.
    Leave(String),
    /// Gets the newest version from GitHub.
    Update(String),
    Example(String),
    Folder(String),
    Problem(String),
    Remove(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    All,
    InProject,
    Here,
    Added,
    About(Category),
    Own,
    /// Those of vcpkg.
    More,
}

impl Group {
    fn label(self) -> &'static str {
        match self {
            Self::All => t("All libraries"),
            Self::InProject => t("In this project"),
            Self::Here => t("On this computer"),
            Self::Added => t("Your libraries"),
            Self::About(category) => category.label(),
            Self::Own => "Clover Notebook",
            Self::More => t("More from vcpkg"),
        }
    }

    fn sign(self) -> &'static str {
        match self {
            Self::All => "sparkles",
            Self::InProject => "circle-check",
            Self::Here => "download",
            Self::Added => "folder-open",
            Self::About(category) => sign(category),
            Self::Own => "chart-line",
            Self::More => "cloud-download",
        }
    }
}

/// The logo of a library, or a sign for what it is about, on a tile.
pub fn emblem(recipe: &Recipe, size: f32, cx: &App) -> Div {
    let look = look(cx);
    let tile = row()
        .justify_center()
        .flex_none()
        .size(u(size))
        .rounded(u(size / 4.));
    let Some(logo) = recipe.logo() else {
        let picture = icon(sign(recipe.category), size / 2., look.accent);
        return tile.bg(c(look.accent).opacity(0.13)).child(picture);
    };
    let format = if logo.is_svg {
        ImageFormat::Svg
    } else {
        ImageFormat::Png
    };
    let picture = Image::from_bytes(format, logo.image.to_vec());
    // Logos are made for paper.
    tile.bg(white())
        .border_1()
        .border_color(c(look.edge))
        .child(
            img(Arc::new(picture))
                .size(u(size * 0.78))
                .object_fit(ObjectFit::Contain),
        )
}

/// A grid always fills its lines from the left. In Arabic the first card
/// belongs on the right.
fn from_the_start(mut cards: Vec<AnyElement>, columns: usize) -> Vec<AnyElement> {
    if is_right_to_left() {
        let missing = cards.len().next_multiple_of(columns) - cards.len();
        cards.extend((0..missing).map(|_| div().into_any_element()));
        for line in cards.chunks_mut(columns) {
            line.reverse();
        }
    }
    cards
}

fn sign(category: Category) -> &'static str {
    match category {
        Category::Games => "gamepad-2",
        Category::Windows => "app-window",
        Category::Math => "sigma",
        Category::Data => "database",
        Category::Internet => "globe",
        Category::Everyday => "package",
        Category::Learning => "brain",
        Category::Sound => "music",
        Category::Testing => "flask-conical",
    }
}

/// Our own libraries are part of the app, so nobody has to add them.
struct Own {
    name: &'static str,
    summary: &'static str,
    page: &'static str,
    example: &'static str,
}

const OWN: &[Own] = &[
    Own {
        name: "plot.h",
        summary: msg("Line plots, bar charts, histograms and heatmaps."),
        page: "plot",
        example: include_str!("examples/plot.c"),
    },
    Own {
        name: "picture.h",
        summary: msg("Shows pixels that a program computes as a picture."),
        page: "picture",
        example: include_str!("examples/picture.c"),
    },
    Own {
        name: "sound.h",
        summary: msg("Plays the samples that a program computes."),
        page: "sound",
        example: include_str!("examples/sound.c"),
    },
    Own {
        name: "stats.h",
        summary: msg("Mean, range, variance and standard deviation of many numbers."),
        page: "stats",
        example: include_str!("examples/stats.c"),
    },
];

fn fits_added(own: &Added, words: &str) -> bool {
    let mut text = own.entry.name.clone();
    if let Ok(library) = &own.state {
        for more in library.headers.iter().chain(&library.description) {
            text.push(' ');
            text.push_str(more);
        }
    }
    let text = text.to_lowercase();
    words.split_whitespace().all(|word| text.contains(word))
}

pub struct LibraryPage {
    pub libraries: Entity<Libraries>,
    search: Entity<InputState>,
    group: Group,
    /// Those that a click installs together, in the order of the catalog.
    picked: BTreeSet<&'static str>,
    scroll: ScrollHandle,
    /// The name of the open folder.
    pub project: Option<String>,
    /// CMake builds the project, so it also has to get the libraries.
    pub has_cmake: bool,
    /// The libraries of the project, with the versions that it was made with.
    pub chosen: BTreeMap<String, String>,
    /// How wide the page was when it was drawn last.
    width: Pixels,
    _events: Vec<Subscription>,
}

impl EventEmitter<LibraryEvent> for LibraryPage {}

impl LibraryPage {
    pub fn new(libraries: Entity<Libraries>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t("Search libraries")));
        let events = vec![
            cx.observe(&libraries, |_, _, cx| cx.notify()),
            cx.subscribe(&search, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.scroll.scroll_to_item(0);
                    cx.notify();
                }
            }),
        ];
        Self {
            libraries,
            search,
            group: Group::All,
            picked: BTreeSet::new(),
            scroll: ScrollHandle::new(),
            project: None,
            has_cmake: false,
            chosen: BTreeMap::new(),
            width: px(0.),
            _events: events,
        }
    }

    /// Shows the libraries that fit a word, or all.
    pub fn find(&mut self, words: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.group = Group::All;
        self.search.update(cx, |search, cx| {
            search.set_value(words.to_owned(), window, cx);
            search.focus(window, cx);
        });
        cx.notify();
    }

    pub fn focus_search(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.search
            .update(cx, |search, cx| search.focus(window, cx));
    }

    fn pick(&mut self, recipe: &'static Recipe, is_on: bool, cx: &mut Context<Self>) {
        match is_on {
            true => self.picked.insert(&recipe.id),
            false => self.picked.remove(recipe.id.as_str()),
        };
        cx.notify();
    }

    /// What someone can choose now: all that are shown and not here yet.
    fn choosable(&self, cx: &App) -> Vec<&'static Recipe> {
        let words = self.search.read(cx).value().trim().to_lowercase();
        let libraries = self.libraries.read(cx);
        let all = recipe::all().iter().filter(|recipe| {
            let is_shown = match words.is_empty() {
                true => self.fits(recipe, self.group, cx),
                false => recipe.matches(&words),
            };
            is_shown && !libraries.has(&recipe.id) && libraries.progress(&recipe.id).is_none()
        });
        all.collect()
    }

    /// Installs everything that was chosen.
    fn render_picked(&self, cx: &mut Context<Self>) -> Option<Div> {
        let libraries = self.libraries.read(cx);
        let picked = recipe::all().iter().filter(|recipe| {
            self.picked.contains(recipe.id.as_str()) && !libraries.has(&recipe.id)
        });
        let picked: Vec<_> = picked.collect();
        if picked.is_empty() {
            return None;
        }
        let look = look(cx).clone();
        let names: Vec<_> = picked.iter().map(|recipe| recipe.name.as_str()).collect();
        let act = plural(
            picked.len(),
            "Install {count} library",
            "Install {count} libraries",
            &[],
        );
        let others = self.choosable(cx);
        let has_more = others
            .iter()
            .any(|it| !self.picked.contains(it.id.as_str()));
        let all = has_more.then(|| {
            quiet_button("pick-all", "", t("Choose all shown"), cx).on_click(cx.listener(
                |this, _, _, cx| {
                    let all = this.choosable(cx);
                    this.picked
                        .extend(all.iter().map(|recipe| recipe.id.as_str()));
                    cx.notify();
                },
            ))
        });
        let bar = row()
            .flex_none()
            .flex_wrap()
            .gap(u(10.))
            .px(u(24.))
            .py(u(12.))
            .border_t_1()
            .border_color(c(look.edge))
            .bg(c(look.panel))
            .child(
                column()
                    .flex_1()
                    .min_w(u(200.))
                    .gap(u(2.))
                    .child(text(names.join(", "), 13., look.fg).truncate())
                    .child(
                        text(t("For every project on this computer"), 12., look.muted).truncate(),
                    ),
            )
            .children(all)
            .child(
                quiet_button("pick-none", "", t("Clear"), cx).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.picked.clear();
                        cx.notify();
                    },
                )),
            )
            .child(
                main_button("install-picked", "download", &act, cx).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.picked.clear();
                        cx.emit(LibraryEvent::Install(picked.clone()));
                        cx.notify();
                    },
                )),
            );
        Some(bar)
    }

    pub fn set_project(
        &mut self,
        project: Option<String>,
        chosen: BTreeMap<String, String>,
        has_cmake: bool,
        cx: &mut Context<Self>,
    ) {
        if has_cmake {
            // Nothing can be chosen there, so nobody could undo it.
            self.picked.clear();
        }
        self.project = project;
        self.chosen = chosen;
        self.has_cmake = has_cmake;
        cx.notify();
    }

    /// Shows the libraries that the person added.
    pub fn show_added(&mut self, cx: &mut Context<Self>) {
        self.group = Group::Added;
        self.scroll.scroll_to_item(0);
        cx.notify();
    }

    fn fits(&self, recipe: &Recipe, group: Group, cx: &App) -> bool {
        match group {
            Group::All => true,
            Group::InProject => self.chosen.contains_key(&recipe.id),
            Group::Here => self.libraries.read(cx).has(&recipe.id),
            Group::About(category) => recipe.category == category,
            Group::Own | Group::Added | Group::More => false,
        }
    }

    /// Whether the project names a library of the person, which only CMake files do.
    fn has_own(&self, own: &Added) -> bool {
        self.has_cmake && self.chosen.contains_key(&id_for_cmake(&own.entry.name))
    }

    fn groups(&self, cx: &App) -> Vec<(Group, usize)> {
        let mut groups = vec![Group::All];
        if self.project.is_some() {
            groups.push(Group::InProject);
        }
        groups.extend([Group::Here, Group::Added]);
        groups.extend(Category::ALL.map(Group::About));
        groups.push(Group::Own);
        if self.libraries.read(cx).can_have_more() {
            groups.push(Group::More);
        }
        let count = |group| match group {
            Group::Own => OWN.len(),
            Group::More => self.libraries.read(cx).ports().len(),
            Group::Added => self.libraries.read(cx).own().len(),
            group => {
                let fitting = recipe::all().iter().filter(|it| self.fits(it, group, cx));
                let own = self.libraries.read(cx).own().iter();
                let own = own.filter(|own| group == Group::InProject && self.has_own(own));
                fitting.count() + own.count()
            }
        };
        groups.into_iter().map(|it| (it, count(it))).collect()
    }

    fn render_group(&self, group: Group, count: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let look = look(cx).clone();
        let is_on = self.group == group && self.search.read(cx).value().is_empty();
        let hover = c(look.hover);
        row()
            .id(group.label())
            .role(Role::Button)
            .reachable(cx)
            .aria_label(group.label())
            .h(u(34.))
            .px(u(11.))
            .gap(u(10.))
            .rounded(u(8.))
            .map(|line| match is_on {
                true => line.bg(c(look.accent).opacity(0.14)),
                false => line.hover(move |style| style.bg(hover)),
            })
            .child(icon(
                group.sign(),
                15.,
                if is_on { look.accent } else { look.muted },
            ))
            .child(
                text(group.label(), 13., look.fg)
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            )
            // Nobody knows how many there are before the list is here.
            .when(group != Group::More || count > 0, |line| {
                line.child(text(count.to_string(), 11.5, look.hint))
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.group = group;
                this.scroll.scroll_to_item(0);
                this.search
                    .update(cx, |search, cx| search.set_value("", window, cx));
                cx.notify();
            }))
    }

    fn render_list(&self, is_wide: bool, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let groups = self.groups(cx);
        let lines: Vec<_> = groups
            .into_iter()
            .map(|(group, count)| self.render_group(group, count, cx))
            .collect();
        if is_wide {
            column()
                .w(u(252.))
                .flex_none()
                .h_full()
                .gap(u(1.))
                .p(u(12.))
                .bg(c(look.panel))
                .border_end()
                .border_color(c(look.edge))
                .child(heading(t("Libraries"), cx).px(u(11.)).py(u(8.)))
                .children(lines)
        } else {
            row().flex_wrap().gap(u(4.)).children(lines)
        }
    }

    fn tile(sign: impl IntoElement, cx: &App) -> Div {
        row()
            .justify_center()
            .size(u(36.))
            .flex_none()
            .rounded(u(9.))
            .bg(c(look(cx).accent).opacity(0.13))
            .child(sign)
    }

    fn card(&self, id: &str, picture: Div, name: &str, detail: String, cx: &App) -> Stateful<Div> {
        let look = look(cx);
        column()
            .id(SharedString::from(format!("library-{id}")))
            .p(u(16.))
            .gap(u(12.))
            .rounded(u(12.))
            .bg(c(look.panel))
            .border_1()
            .border_color(c(look.edge))
            .child(
                row().gap(u(12.)).child(picture).child(
                    column()
                        .flex_1()
                        .min_w_0()
                        .gap(u(2.))
                        .child(
                            text(name.to_owned(), 14., look.fg)
                                .font_weight(FontWeight::SEMIBOLD)
                                .truncate(),
                        )
                        .child(text(detail, 11.5, look.muted).truncate()),
                ),
            )
    }

    fn render_library(&self, recipe: &'static Recipe, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let id = recipe.id.as_str();
        let libraries = self.libraries.read(cx);
        let (progress, is_here) = (libraries.progress(id), libraries.has(id));
        let detail = format!("{}  ·  {}", recipe.version, recipe.license);
        let is_picked = self.picked.contains(id);
        let hover = c(look.hover);
        let mut card = self
            .card(id, emblem(recipe, 36., cx), &recipe.name, detail, cx)
            .role(Role::Button)
            .reachable(cx)
            .aria_label(recipe.name.clone())
            .relative()
            .hover(move |style| style.bg(hover))
            .when(is_picked, |card| card.border_color(c(look.accent)))
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(LibraryEvent::Open(recipe))))
            .child(div().flex_1().min_h(u(38.)).child(paragraph(
                t(&recipe.summary),
                12.5,
                look.soft,
            )));
        if let Some(terms) = &recipe.terms {
            card = card.tooltip(hint(t(terms)));
        }
        // What is on the card has clicks of its own.
        let own = |id: &'static str| div().id(id).on_click(|_, _, cx| cx.stop_propagation());
        if progress.is_some() {
            let state = self.render_state(recipe, cx);
            return card
                .border_color(c(look.accent))
                .child(own("state").child(state))
                .into_any_element();
        }
        if !is_here && !self.has_cmake {
            let name = recipe.name.clone();
            let pick = Checkbox::new(SharedString::from(format!("pick-{id}")))
                .checked(is_picked)
                .accessibility_label(t!("Choose {name}", name))
                .on_click(cx.listener(move |this, is_on: &bool, _, cx| {
                    this.pick(recipe, *is_on, cx);
                }));
            let pick = own("pick").absolute().top(u(14.)).end(u(14.)).child(pick);
            card = card.child(pick);
        }
        let example = self.example(recipe, recipe.example, recipe.is_cpp(), cx);
        let links = self.links(&recipe.id, example, &recipe.documentation, cx);
        card.child(own("links").child(links))
            .child(own("state").child(self.render_state(recipe, cx)))
            .into_any_element()
    }

    /// Asks for one of its examples.
    pub fn example(
        &self,
        recipe: &Recipe,
        source: &'static str,
        is_cpp: bool,
        cx: &App,
    ) -> LibraryEvent {
        let has_it =
            self.libraries.read(cx).has(&recipe.id) || self.chosen.contains_key(&recipe.id);
        LibraryEvent::Example {
            source,
            is_cpp,
            // It would only show mistakes, so people are asked first.
            lacks: (!has_it).then(|| recipe.name.clone()),
        }
    }

    /// Whether it is here, how far it is, or the button that gets it.
    pub fn render_state(&self, recipe: &'static Recipe, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let libraries = self.libraries.read(cx);
        if let Some(progress) = libraries.progress(&recipe.id) {
            return self.render_progress(&recipe.id, progress, cx);
        }
        let is_here = libraries.has(&recipe.id);
        let made_with = self.chosen.get(&recipe.id);
        let id = |what: &str| SharedString::from(format!("{what}-{}", recipe.id));
        let emit = |event: fn(&'static Recipe) -> LibraryEvent| {
            cx.listener(move |_, _: &ClickEvent, _, cx| cx.emit(event(recipe)))
        };
        let state = if made_with.is_some() {
            let other = made_with.filter(|version| **version != recipe.version);
            let words = match other {
                Some(version) => t!("Made with {version}", version),
                None => t("In this project").to_owned(),
            };
            row()
                .gap(u(7.))
                .h(u(30.))
                .child(icon("circle-check", 15., look.accent))
                .child(text(words, 12.5, look.accent))
                .child(
                    icon_button(id("remove"), "x", t("Take it out of this project"), cx)
                        .on_click(emit(LibraryEvent::Remove)),
                )
        } else if self.has_cmake {
            row().child(
                main_button(id("add"), "plus", t("Add to the project"), cx)
                    .on_click(emit(LibraryEvent::Add)),
            )
        } else if is_here {
            let words = t(
                "Name it in this project, so that others get it too, and include it in the open file",
            );
            let add = self.project.is_some().then(|| {
                icon_button(id("add"), "plus", words, cx).on_click(emit(LibraryEvent::Add))
            });
            row()
                .gap(u(7.))
                .h(u(30.))
                .child(icon("circle-check", 15., look.accent))
                .child(text(t("Ready to use"), 12.5, look.accent))
                .children(add)
        } else {
            row().child(
                main_button(id("install"), "download", t("Install"), cx)
                    .on_click(emit(|recipe| LibraryEvent::Install(vec![recipe]))),
            )
        };
        let delete = (is_here && made_with.is_none()).then(|| {
            icon_button(id("delete"), "trash", t("Delete it from this computer"), cx)
                .on_click(emit(LibraryEvent::Delete))
        });
        row()
            .gap(u(6.))
            .child(state.flex_1().min_w_0())
            .children(delete)
    }

    /// Small and gray, on a line of their own, so that they fit in every language.
    fn links(&self, id: &str, example: LibraryEvent, page: &str, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let page = page.to_owned();
        let lacks = matches!(&example, LibraryEvent::Example { lacks: Some(_), .. });
        let link = |what: &str, sign: &str, words: &'static str, more: &'static str, color| {
            let hover = c(look.hover);
            row()
                .id(SharedString::from(format!("{what}-{id}")))
                .role(Role::Link)
                .reachable(cx)
                .aria_label(more)
                .min_w_0()
                .gap(u(6.))
                .px(u(6.))
                .py(u(3.))
                .rounded(u(6.))
                .hover(move |style| style.bg(hover))
                .tooltip(hint(more))
                .child(icon(sign, 13., color))
                .child(text(words, 12., color).min_w_0().truncate())
        };
        let (more, color) = match lacks {
            true => (t("It needs the library, which isn't installed"), look.hint),
            false => (t("Open an example in a new tab"), look.muted),
        };
        let example = link("example", "file-text", t("Example"), more, color)
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(example.clone())));
        let more = t("Read the documentation in the browser");
        let docs = link("docs", "book-open", t("Docs"), more, look.muted)
            .on_click(move |_, _, cx| cx.open_url(&page));
        // The first icon stands exactly below the text.
        row().mx(u(-6.)).gap(u(6.)).child(example).child(docs)
    }

    fn render_progress(&self, id: &str, progress: Progress, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let stop = icon_button(SharedString::from(format!("stop-{id}")), "x", t("Stop"), cx)
            .on_click({
                let id = id.to_owned();
                cx.listener(move |this, _, _, cx| this.libraries.read(cx).stop(&id))
            });
        row()
            .h(u(30.))
            .gap(u(8.))
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .gap(u(6.))
                    .child(
                        row()
                            .child(text(format!("{}…", progress.words), 12.5, look.fg))
                            .child(div().flex_1())
                            // Nobody knows how large some are.
                            .when(progress.percent > 0, |line| {
                                let words = format!("{} %", progress.percent);
                                line.child(text(words, 12.5, look.accent))
                            }),
                    )
                    .child(ProgressLine {
                        id: format!("progress-{id}").into(),
                        percent: progress.percent,
                    }),
            )
            .child(stop)
    }

    fn render_own(&self, own: &'static Own, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let page = format!(
            "https://github.com/clover-notebook/clover-libraries/blob/main/{}/README.md",
            own.page
        );
        let picture = Self::tile(logo(22., cx), cx);
        let detail = t("Made for Clover Notebook  ·  MIT").to_owned();
        let example = LibraryEvent::Example {
            source: own.example,
            is_cpp: false,
            lacks: None,
        };
        let state = row()
            .gap(u(7.))
            .h(u(30.))
            .child(icon("circle-check", 15., look.accent))
            .child(text(t("Always there"), 12.5, look.accent));
        self.card(own.name, picture, own.name, detail, cx)
            .child(
                div()
                    .flex_1()
                    .min_h(u(38.))
                    .child(paragraph(t(own.summary), 12.5, look.soft)),
            )
            .child(self.links(own.name, example, &page, cx))
            .child(state)
            .into_any_element()
    }

    /// A library that the person added.
    fn render_added(&self, own: &Added, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let libraries = self.libraries.read(cx);
        let name = own.entry.name.as_str();
        let library = own.state.as_ref().ok();
        let problem = match &own.state {
            Err(problem) => Some(problem.clone()),
            Ok(_) => libraries.problems(name).first().map(|problem| {
                let file = problem.file.file_name().unwrap_or_default();
                match file.to_string_lossy() {
                    file if file.is_empty() => problem.message.clone(),
                    file => t!(
                        "{file}, line {line}: {message}",
                        file,
                        line = problem.line,
                        message = problem.message
                    ),
                }
            }),
        };
        let is_copy = libraries.is_copy(own);
        let place = match &own.entry.origin {
            Some(origin) => t!("From GitHub: {repository}", repository = origin.repository),
            None if is_copy => t("From a ZIP file").to_owned(),
            None => own.entry.folder.display().to_string(),
        };
        let facts = library.map(|library| {
            let language = library.is_cpp.then(|| t("For C++ only").to_owned());
            let facts = [library.version.clone(), library.license.clone(), language];
            facts.into_iter().flatten().collect::<Vec<_>>()
        });
        let detail = match facts.filter(|facts| !facts.is_empty()) {
            Some(facts) => facts.join("  ·  "),
            None => place.clone(),
        };
        let more = (detail != place).then(|| hint(place));
        let about = library.map(|library| {
            let headers = library.headers.iter().take(3).cloned();
            let headers = headers.collect::<Vec<_>>().join(", ");
            let description = library.description.clone();
            description.unwrap_or_else(|| t!("Headers: {headers}", headers))
        });
        let sign = if problem.is_some() {
            "triangle-alert"
        } else {
            "boxes"
        };
        let color = if problem.is_some() {
            look.warn
        } else {
            look.accent
        };
        let picture = Self::tile(icon(sign, 18., color), cx);
        let body = match &problem {
            Some(problem) => column()
                .gap(u(4.))
                .child(text(t("It can't be built"), 12.5, look.warn))
                .child(paragraph(problem.clone(), 12.5, look.soft)),
            None => column().child(paragraph(about.unwrap_or_default(), 12.5, look.soft)),
        };
        let card = self
            .card(&format!("own-{name}"), picture, name, detail, cx)
            .when_some(more, |card, more| card.tooltip(more))
            .child(div().flex_1().min_h(u(38.)).child(body));
        if let Some(origin) = &own.entry.origin
            && let Some(progress) = libraries.progress(&origin.repository)
        {
            let progress = self.render_progress(&origin.repository, progress, cx);
            return card
                .border_color(c(look.accent))
                .child(progress)
                .into_any_element();
        }
        let id = |what: &str| SharedString::from(format!("{what}-own-{name}"));
        let emit = |act: fn(String) -> OwnAct| {
            let name = name.to_owned();
            cx.listener(move |_, _: &ClickEvent, _, cx| {
                cx.emit(LibraryEvent::Own(act(name.clone())));
            })
        };
        let has_places = !libraries.problems(name).is_empty();
        let is_in_project = self.has_own(own);
        let main = match problem {
            _ if is_in_project => Some(
                row()
                    .gap(u(7.))
                    .h(u(30.))
                    .child(icon("circle-check", 15., look.accent))
                    .child(text(t("In this project"), 12.5, look.accent))
                    .child(
                        icon_button(id("leave"), "x", t("Take it out of this project"), cx)
                            .on_click(emit(OwnAct::Leave)),
                    )
                    .into_any_element(),
            ),
            None if self.has_cmake => Some(
                main_button(id("include"), "plus", t("Add to the project"), cx)
                    .on_click(emit(OwnAct::Include))
                    .into_any_element(),
            ),
            None => Some(
                main_button(id("include"), "plus", t("Include it"), cx)
                    .on_click(emit(OwnAct::Include))
                    .into_any_element(),
            ),
            Some(_) if has_places => Some(
                quiet_button(id("problem"), "", t("Show the mistakes"), cx)
                    .on_click(emit(OwnAct::Problem))
                    .into_any_element(),
            ),
            Some(_) => None,
        };
        let has_example = library.is_some_and(|library| !library.examples.is_empty());
        let example = has_example.then(|| {
            icon_button(
                id("example"),
                "file-text",
                t("Open its example in a new tab"),
                cx,
            )
            .on_click(emit(OwnAct::Example))
        });
        let update = own.entry.origin.is_some().then(|| {
            icon_button(id("update"), "refresh-cw", t("Get the newest version"), cx)
                .on_click(emit(OwnAct::Update))
        });
        let page = library.and_then(|library| library.documentation.clone());
        let page = page.or_else(|| Some(own.entry.origin.as_ref()?.page()));
        let page = page.map(|page| {
            icon_button(
                id("docs"),
                "book-open",
                t("Read about it in the browser"),
                cx,
            )
            .on_click(move |_, _, cx| cx.open_url(&page))
        });
        card.child(
            row()
                .gap(u(2.))
                .children(main)
                .child(div().flex_1())
                .children(example)
                .children(page)
                .children(update)
                .child(
                    icon_button(id("folder"), "folder-open", t("Show its folder"), cx)
                        .on_click(emit(OwnAct::Folder)),
                )
                .child(
                    icon_button(id("remove"), "trash", t("Remove it"), cx)
                        .on_click(emit(OwnAct::Remove)),
                ),
        )
        .into_any_element()
    }

    /// One that comes for the first time, so nothing is known about it.
    fn render_coming(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let libraries = self.libraries.read(cx);
        let (id, progress) = libraries.coming()?;
        let is_update = libraries.own().iter().any(|own| {
            let origin = own.entry.origin.as_ref();
            origin.is_some_and(|origin| origin.repository == id)
        });
        if is_update {
            return None;
        }
        let look = look(cx).clone();
        let name = id.rsplit(['/', '\\']).next().unwrap_or(&id).to_owned();
        let picture = Self::tile(icon("boxes", 18., look.accent), cx);
        let card = self
            .card("coming", picture, &name, id.clone(), cx)
            .border_color(c(look.accent))
            .child(div().flex_1().min_h(u(38.)))
            .child(self.render_progress(&id, progress, cx));
        Some(card.into_any_element())
    }

    fn cards(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let words = self.search.read(cx).value().trim().to_lowercase();
        let is_searching = !words.is_empty();
        let mut cards = Vec::new();
        let is_added = self.group == Group::Added && !is_searching;
        if is_added {
            cards.extend(self.render_coming(cx));
        }
        let added = self.libraries.read(cx).own().to_vec();
        for own in &added {
            let is_shown = match is_searching {
                true => fits_added(own, &words),
                false => is_added || (self.group == Group::InProject && self.has_own(own)),
            };
            if is_shown {
                cards.push(self.render_added(own, cx));
            }
        }
        for recipe in recipe::all() {
            let is_shown = match is_searching {
                true => recipe.matches(&words),
                false => self.fits(recipe, self.group, cx),
            };
            if is_shown {
                cards.push(self.render_library(recipe, cx));
            }
        }
        for own in OWN {
            let text = format!("{} {}", own.name, t(own.summary)).to_lowercase();
            let is_shown = match is_searching {
                true => words.split_whitespace().all(|word| text.contains(word)),
                false => self.group == Group::Own,
            };
            if is_shown {
                cards.push(self.render_own(own, cx));
            }
        }
        cards
    }

    /// What to say when no card is there.
    fn render_nothing(&self, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let is_searching = !self.search.read(cx).value().is_empty();
        let words = match self.group {
            _ if is_searching => t(
                "No library here fits these words. You can add others yourself, from a folder, a ZIP \
                 file or GitHub, or name one in Settings if it is installed on this computer.",
            ),
            Group::Added => t(
                "Add libraries that you wrote, or small and medium ones that you find on GitHub. \
                 Clover Notebook finds out how to build them.",
            ),
            Group::InProject => t("This project uses no library yet."),
            _ => t("No library was downloaded yet."),
        };
        let act = if self.group == Group::Added && !is_searching {
            self.add_button("add-first", cx)
        } else {
            quiet_button("all-libraries", "", t("Show all libraries"), cx)
                .on_click(cx.listener(|this, _, window, cx| this.find("", window, cx)))
        };
        column()
            .items_center()
            .gap(u(16.))
            .py(u(60.))
            .child(icon("boxes", 34., look.hint))
            .child(
                paragraph(words, 13.5, look.muted)
                    .max_w(u(440.))
                    .text_center(),
            )
            .child(act)
    }

    fn add_button(&self, id: &'static str, cx: &mut Context<Self>) -> Stateful<Div> {
        quiet_button(id, "plus", t("Add your own…"), cx)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(LibraryEvent::Own(OwnAct::Add))))
    }
}

impl Render for LibraryPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let width = f32::from(self.width) / zoom(cx);
        let is_wide = width >= ROOM_FOR_GROUPS;
        let room = width - 48. - if is_wide { 218. } else { 0. };
        let columns = ((room + GAP) / (CARD + GAP)).floor().max(1.) as u16;
        let detail = match &self.project {
            _ if self.group == Group::Added && self.has_cmake => {
                t("CMake builds this project. One button adds a library to its CMake files, for the program that you are working on.").to_owned()
            }
            _ if self.group == Group::Added => {
                t("Programs use them as soon as they include one of their headers.").to_owned()
            }
            _ if self.group == Group::More => {
                t("A program can include each one that is installed, and CMake finds it with find_package.").to_owned()
            }
            _ if self.has_cmake => {
                t("CMake builds this project. One button adds a library to its CMake files, for the program that you are working on.").to_owned()
            }
            _ => t("Install one, or choose several and install them together. After that, every program on this computer can include them.").to_owned(),
        };
        let title = column()
            .flex_1()
            .min_w(u(280.))
            .gap(u(6.))
            .child(text(t("Libraries"), 22., look.fg).font_weight(FontWeight::SEMIBOLD))
            .child(paragraph(detail, 13., look.muted));
        let head = row().flex_wrap().gap(u(16.)).child(title).child(
            row()
                .gap(u(10.))
                .child(div().w(u(230.)).child(Input::new(&self.search)))
                .child(self.add_button("add-own", cx)),
        );
        let cards = self.cards(cx);
        let more = self.render_more(columns, cx);
        let content = if !cards.is_empty() {
            let cards = from_the_start(cards, columns as usize);
            Some(div().grid().grid_cols(columns).gap(u(GAP)).children(cards))
        } else {
            more.is_none().then(|| self.render_nothing(cx))
        };
        let has_more = more.is_some();
        let note = row()
            .gap(u(10.))
            .child(icon("shield-check", 15., look.accent))
            .child(
                paragraph(
                    if self.group == Group::Added {
                        t("Only add code that you wrote or trust. It runs as a part of your programs.")
                    } else if has_more {
                        t("Those of vcpkg come from their official places and were tried by its makers, but not for Clover Notebook. Some can't be built with every compiler. Look at their licenses before you publish a program.")
                    } else {
                        t("All files come from the official places, in versions that were tried for Clover Notebook. They are kept on this computer, so they also work offline.")
                    },
                    12.,
                    look.muted,
                )
                .flex_1()
                .min_w_0(),
            );
        let page = column()
            .id("library-page")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .p(u(24.))
            .gap(u(20.))
            .child(head)
            .children((!is_wide).then(|| self.render_list(false, cx)))
            .children(content)
            .children(more)
            .child(note);
        let this = cx.entity().downgrade();
        let measure = canvas(
            move |bounds, _, cx| {
                // It can't be drawn again while it is being drawn.
                let width = bounds.size.width;
                let this = this.clone();
                cx.defer(move |cx| {
                    let _ = this.update(cx, |this, cx| {
                        if this.width != width {
                            this.width = width;
                            cx.notify();
                        }
                    });
                });
            },
            |_, _, _, _| {},
        );
        div()
            .relative()
            .flex()
            .size_full()
            .bg(c(look.bg))
            .child(measure.absolute().size_full())
            .children(is_wide.then(|| self.render_list(true, cx)))
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(page)
                    .children(self.render_picked(cx)),
            )
    }
}
