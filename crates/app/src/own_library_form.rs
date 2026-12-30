//! The window that asks where a library of the person is.

use std::rc::Rc;

use clover_libraries::own::{From, Origin};
use clover_words::t;
use gpui_kit::component::WindowExt;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{prelude::*, *};

use crate::ask::no_file_window;
use crate::look::{c, look, u, zoom};
use crate::repository_form::{buttons, part};
use crate::widgets::Titled;
use crate::widgets::medium;
use crate::widgets::{Reachable, column, icon, paragraph, row, text};

type Done = Rc<dyn Fn(From, &mut Window, &mut App)>;

struct Form {
    address: Entity<InputState>,
    has_problem: bool,
    done: Done,
}

impl Form {
    fn origin(&mut self, cx: &mut Context<Self>) -> Option<From> {
        let origin = Origin::read(&self.address.read(cx).value());
        self.has_problem = origin.is_none();
        cx.notify();
        origin.map(From::GitHub)
    }
}

pub fn open(
    done: impl Fn(From, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let done: Done = Rc::new(done);
    let form = cx.new(|cx| Form {
        address: cx.new(|cx| {
            InputState::new(window, cx).placeholder(t("DaveGamble/cJSON, or the link of a page"))
        }),
        has_problem: false,
        done: done.clone(),
    });
    let address = form.read(cx).address.clone();
    window.open_dialog(cx, move |dialog, _, cx| {
        let act = {
            let (form, done) = (form.clone(), done.clone());
            move |window: &mut Window, cx: &mut App| {
                let from = form.update(cx, |form, cx| form.origin(cx));
                let is_done = from.is_some();
                if let Some(from) = from {
                    let done = done.clone();
                    window.defer(cx, move |window, cx| done(from, window, cx));
                }
                is_done
            }
        };
        let enter = act.clone();
        dialog
            .w(px(540. * zoom(cx)))
            .titled(t("Add your own library"))
            .child(form.clone())
            .footer(buttons(t("Add from GitHub"), act, cx))
            .close_button(false)
            .on_ok(move |_, window, cx| enter(window, cx))
    });
    window.defer(cx, move |window, cx| {
        address.update(cx, |field, cx| field.focus(window, cx));
    });
}

/// Lets someone choose a folder or a ZIP file, which closes the window.
fn choose(is_folder: bool, done: Done, window: &mut Window, cx: &mut App) {
    let answer = cx.prompt_for_paths(PathPromptOptions {
        files: !is_folder,
        directories: is_folder,
        multiple: false,
        prompt: None,
    });
    let work = async move |cx: &mut AsyncWindowContext| {
        let answer = answer.await;
        let _ = cx.update(|window, cx| match answer {
            Ok(Ok(Some(mut paths))) => {
                let Some(path) = paths.pop() else {
                    return;
                };
                window.close_dialog(cx);
                let from = if is_folder { From::Folder } else { From::Zip };
                done(from(path), window, cx);
            }
            Ok(Err(error)) => no_file_window(&error, window, cx),
            _ => {}
        });
    };
    window.spawn(cx, work).detach();
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let place = |is_folder: bool, sign: &str, title: &'static str, about: &'static str| {
            let done = self.done.clone();
            let hover = c(look.hover);
            column()
                .id(title)
                .role(Role::Button)
                .aria_label(title)
                .reachable(cx)
                .flex_1()
                .min_w_0()
                .gap(u(8.))
                .p(u(14.))
                .rounded(u(10.))
                .border_1()
                .border_color(c(look.line))
                .hover(move |style| style.bg(hover))
                .child(
                    row()
                        .gap(u(9.))
                        .child(icon(sign, 16., look.accent))
                        .child(text(title, 13., look.fg).font_weight(medium())),
                )
                .child(paragraph(about, 12., look.muted))
                .on_click(move |_, window, cx| choose(is_folder, done.clone(), window, cx))
        };
        let problem = t(
            "Write it as owner/name, such as DaveGamble/cJSON, or paste the link of its page on GitHub. A link can also lead to a folder of a repository.",
        );
        column()
            .gap(u(16.))
            .child(paragraph(
                t("A library is a folder with headers and code in C or C++. Clover Notebook finds out how to build it, and every program that includes one of its headers can use it."),
                13.,
                look.soft,
            ))
            .child(
                row()
                    .items_stretch()
                    .gap(u(10.))
                    .child(place(
                        true,
                        "folder-open",
                        t("Choose a folder…"),
                        t("It stays where it is. What you change there counts at the next run."),
                    ))
                    .child(place(
                        false,
                        "archive",
                        t("Choose a ZIP file…"),
                        t("Its code is copied, so you don't need the file anymore."),
                    )),
            )
            .child(part(t("Or from GitHub"), Input::new(&self.address).aria_label(t("Or from GitHub")), cx))
            .children(self.has_problem.then(|| paragraph(problem, 12.5, look.bad)))
    }
}
