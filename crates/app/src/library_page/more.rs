//! The part of the page with the libraries of vcpkg.

use clover_libraries::recipe;
use clover_vcpkg::{FOLDER, Port, id, search};
use clover_words::t;
use gpui_kit::{prelude::*, *};

use super::{GAP, LibraryEvent, LibraryPage};
use crate::look::{c, look, u};
use crate::widgets::{
    column, heading, icon, icon_button, main_button, paragraph, quiet_button, row, text,
};

/// More would only be slow, and nobody reads them all.
const SHOWN: usize = 48;

/// What someone sees before they search: well known ones, many of them large.
const KNOWN: &[&str] = &[
    "fmt",
    "curl",
    "openssl",
    "boost-asio",
    "opencv4",
    "eigen3",
    "protobuf",
    "grpc",
    "abseil",
    "sdl3",
    "sfml",
    "glew",
    "assimp",
    "ffmpeg",
    "libuv",
    "zeromq",
    "libsodium",
    "libxml2",
    "hdf5",
    "pcl",
    "tbb",
    "gsl",
    "openblas",
    "freetype",
    "harfbuzz",
    "poco",
    "qtbase",
    "wxwidgets",
];

/// What to do with a library of vcpkg.
#[derive(Clone)]
pub enum MoreAct {
    GetList,
    Install(Port),
    /// Writes its `#include` line, by its name.
    Include(String),
    /// Shows how CMake projects use it.
    Usage(String),
    /// Shows everything that was said when it couldn't be built.
    Log(String),
    Remove(String),
}

/// Those that the catalog has are better there: they were tried.
fn is_in_catalog(port: &Port) -> bool {
    let plain = |text: &str| -> String {
        let letters = text.chars().filter(char::is_ascii_alphanumeric);
        letters.collect::<String>().to_lowercase()
    };
    let name = plain(&port.name);
    let homepage = port.homepage.as_deref().unwrap_or_default().to_lowercase();
    let homepage = homepage.trim_end_matches('/');
    recipe::all().iter().any(|recipe| {
        let repository = format!("/{}", recipe.source.repository.to_lowercase());
        plain(&recipe.id) == name || homepage.ends_with(&repository)
    })
}

impl LibraryPage {
    /// The libraries of vcpkg that belong here, or a card that offers the list. Nothing
    /// if this isn't the place for them.
    pub(super) fn render_more(&self, columns: u16, cx: &mut Context<Self>) -> Option<Div> {
        let words = self.search.read(cx).value().trim().to_lowercase();
        let is_group = self.group == super::Group::More && words.is_empty();
        let is_searching = !words.is_empty();
        let libraries = self.libraries.read(cx);
        if !libraries.can_have_more() || !(is_group || is_searching) {
            return None;
        }
        let ports = libraries.ports().clone();
        if ports.is_empty() {
            return Some(self.render_offer(cx));
        }
        let chosen = libraries.chosen_of_more();
        let mut found: Vec<&Port> = if is_searching {
            search(&ports, &words)
        } else {
            let named = |name: &str| ports.iter().find(|port| port.name == name);
            let known = KNOWN.iter().filter(|name| !chosen.contains(**name));
            let known = known.filter_map(|name| named(name));
            let here = chosen.iter().filter_map(|name| named(name));
            here.chain(known).collect()
        };
        found.retain(|port| {
            chosen.contains(&port.name) || (libraries.fits(port) && !is_in_catalog(port))
        });
        let count = found.len();
        let look = look(cx).clone();
        if count == 0 {
            let words = t("vcpkg has nothing for these words either.");
            return Some(column().child(paragraph(words, 12.5, look.muted)));
        }
        found.truncate(SHOWN);
        let cards: Vec<_> = found
            .into_iter()
            .map(|port| self.render_port(port, cx))
            .collect();
        let cards = super::from_the_start(cards, columns as usize);
        let left = count.saturating_sub(SHOWN);
        let left = (left > 0).then(|| {
            let words = t!(
                "and {left} more. Write more of the name to find them.",
                left
            );
            paragraph(words, 12.5, look.muted)
        });
        Some(
            column()
                .gap(u(14.))
                .when(is_searching, |more| {
                    more.child(heading(t("From vcpkg"), cx))
                })
                .child(div().grid().grid_cols(columns).gap(u(GAP)).children(cards))
                .children(left),
        )
    }

    fn render_offer(&self, cx: &mut Context<Self>) -> Div {
        let look = look(cx).clone();
        let progress = self.libraries.read(cx).list_progress();
        let state = match progress {
            Some(progress) => self.render_progress(FOLDER, progress, cx).w(u(240.)),
            None => row().child(
                main_button("get-list", "download", t("Get the list"), cx).on_click(
                    cx.listener(|_, _, _, cx| cx.emit(LibraryEvent::More(MoreAct::GetList))),
                ),
            ),
        };
        row()
            .flex_wrap()
            .gap(u(16.))
            .p(u(18.))
            .rounded(u(12.))
            .bg(c(look.accent).opacity(0.07))
            .border_1()
            .border_color(c(look.accent).opacity(0.3))
            .child(Self::tile(icon("cloud-download", 18., look.accent), cx))
            .child(
                column()
                    .flex_1()
                    .min_w(u(260.))
                    .gap(u(4.))
                    .child(
                        text(t("Thousands of libraries more, from vcpkg"), 14., look.fg)
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(paragraph(
                        t("vcpkg is a free and open collection by Microsoft and many others. You search and install its libraries here like all others. Getting the list downloads about 14 MB, once."),
                        12.5,
                        look.soft,
                    )),
            )
            .child(state)
    }

    fn render_port(&self, port: &Port, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx).clone();
        let libraries = self.libraries.read(cx);
        let name = port.name.clone();
        let job = id(&name);
        let progress = libraries.progress(&job);
        let is_here = libraries.chosen_of_more().contains(&name);
        let has_header = !libraries.headers_of(&name).is_empty();
        let has_usage = libraries.usage_of(&name).is_some();
        let failure = libraries.failure(&name).cloned();
        let detail = match &port.license {
            Some(license) => format!("{}  ·  {license}", port.version),
            None => port.version.clone(),
        };
        let color = if failure.is_some() {
            look.warn
        } else {
            look.accent
        };
        let sign = if failure.is_some() {
            "triangle-alert"
        } else {
            "package"
        };
        let picture = Self::tile(icon(sign, 18., color), cx);
        let words = match &failure {
            Some(failure) => failure.problem.to_string(),
            None => port.summary().to_owned(),
        };
        let card = self.card(&job, picture, &name, detail, cx).child(
            div()
                .flex_1()
                .min_h(u(38.))
                .child(paragraph(words, 12.5, look.soft)),
        );
        if let Some(progress) = progress {
            let progress = self.render_progress(&job, progress, cx);
            return card
                .border_color(c(look.accent))
                .child(progress)
                .into_any_element();
        }
        let button_id = |what: &str| SharedString::from(format!("{what}-{job}"));
        let emit = |act: MoreAct| {
            cx.listener(move |_, _: &ClickEvent, _, cx| {
                cx.emit(LibraryEvent::More(act.clone()));
            })
        };
        let main = if is_here && has_header {
            main_button(button_id("include"), "plus", t("Include it"), cx)
                .on_click(emit(MoreAct::Include(name.clone())))
        } else if is_here {
            row()
                .id(button_id("here"))
                .gap(u(7.))
                .h(u(30.))
                .child(icon("circle-check", 15., look.accent))
                .child(text(t("Installed"), 12.5, look.accent))
        } else {
            let words = if failure.is_some() {
                t("Try again")
            } else {
                t("Install")
            };
            main_button(button_id("install"), "download", words, cx)
                .on_click(emit(MoreAct::Install(port.clone())))
        };
        let log = failure.filter(|failure| !failure.log.is_empty()).map(|_| {
            quiet_button(button_id("log"), "", t("Show what it said"), cx)
                .on_click(emit(MoreAct::Log(name.clone())))
        });
        let usage = (is_here && has_usage).then(|| {
            icon_button(
                button_id("usage"),
                "scroll-text",
                t("Show how CMake projects use it"),
                cx,
            )
            .on_click(emit(MoreAct::Usage(name.clone())))
        });
        let page = port.homepage.clone().map(|page| {
            icon_button(
                button_id("docs"),
                "book-open",
                t("Read about it in the browser"),
                cx,
            )
            .on_click(move |_, _, cx| cx.open_url(&page))
        });
        let remove = is_here.then(|| {
            icon_button(
                button_id("remove"),
                "trash",
                t("Delete it from this computer"),
                cx,
            )
            .on_click(emit(MoreAct::Remove(name.clone())))
        });
        card.child(
            row()
                .gap(u(6.))
                .child(main)
                .children(log)
                .child(div().flex_1())
                .children(usage)
                .children(page)
                .children(remove),
        )
        .into_any_element()
    }
}
