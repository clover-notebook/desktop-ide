//! The list of compilers in the settings, and adding one that wasn't found.

use std::path::{Path, PathBuf};

use clover_toolchain::compiler::{self, Compiler};
use clover_words::t;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{prelude::*, *};

use crate::ask::no_file_window;
use crate::look::{c, look, u};
use crate::preferences::{change, settings};
use crate::widgets::{Reachable, column, icon_button, paragraph, quiet_button, row, text};

pub struct CompilerSettings {
    /// The best one first.
    pub found: Vec<Compiler>,
    place: Entity<InputState>,
    is_asking: bool,
    problem: Option<String>,
}

fn choose(path: String, cx: &mut App) {
    change(cx, |values| values.build.compiler = path);
}

/// Takes a place off the list. If it was in use, the best compiler is again.
fn forget(path: &str, cx: &mut App) {
    change(cx, |values| {
        values.build.own_compilers.retain(|own| own != path);
        if values.build.compiler == path {
            values.build.compiler.clear();
        }
    });
}

impl CompilerSettings {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let example = if cfg!(windows) {
            r"C:\mingw64\bin\gcc.exe"
        } else {
            "/opt/gcc-15/bin/gcc"
        };
        let place = cx.new(|cx| InputState::new(window, cx).placeholder(example));
        cx.subscribe_in(
            &place,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    this.problem = None;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.add(window, cx),
                _ => {}
            },
        )
        .detach();
        Self {
            found: Vec::new(),
            place,
            is_asking: false,
            problem: None,
        }
    }

    /// Asks the program what it is, which can take a moment.
    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = PathBuf::from(self.place.read(cx).value().trim().trim_matches('"'));
        if self.is_asking || path.as_os_str().is_empty() {
            return;
        }
        (self.is_asking, self.problem) = (true, None);
        cx.notify();
        let work = cx
            .background_executor()
            .spawn(async move { compiler::at(&path) });
        cx.spawn_in(window, async move |this, cx| {
            let answer = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.is_asking = false;
                match answer {
                    Ok(compiler) => {
                        this.place
                            .update(cx, |place, cx| place.set_value("", window, cx));
                        this.keep(&compiler, cx);
                    }
                    Err(problem) => this.problem = Some(problem),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn keep(&mut self, new: &Compiler, cx: &mut Context<Self>) {
        let is_same = |known: &Compiler| {
            let real = |path: &Path| path.canonicalize().ok();
            known.place() == new.place() || real(known.place()) == real(new.place())
        };
        let known = self.found.iter().find(|known| is_same(known));
        let is_known = known.is_some();
        let path = known.unwrap_or(new).place().to_string_lossy().into_owned();
        change(cx, |values| {
            let own = &mut values.build.own_compilers;
            if !is_known && !own.contains(&path) {
                own.push(path.clone());
            }
            values.build.compiler = path;
        });
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| match answer {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.first() {
                        let path = path.display().to_string();
                        this.place
                            .update(cx, |place, cx| place.set_value(path, window, cx));
                        this.add(window, cx);
                    }
                }
                Ok(Err(error)) => no_file_window(&error, window, cx),
                _ => {}
            });
        })
        .detach();
    }

    fn line(
        &self,
        path: String,
        name: String,
        detail: String,
        is_on: bool,
        is_own: bool,
        cx: &App,
    ) -> Stateful<Div> {
        let look = look(cx).clone();
        let hover = c(look.hover);
        let own = path.clone();
        row()
            .id(SharedString::from(format!("compiler {path}")))
            .role(Role::RadioButton)
            .reachable(cx)
            .aria_label(name.clone())
            .aria_selected(is_on)
            .w_full()
            .min_h(u(38.))
            .px(u(12.))
            .gap(u(12.))
            .rounded(u(8.))
            .border_1()
            .border_color(c(if is_on { look.accent } else { look.line }))
            .when(is_on, |line| line.bg(c(look.accent).opacity(0.1)))
            .when(!is_on, |line| line.hover(move |style| style.bg(hover)))
            .child(text(name, 13., look.fg).flex_none())
            .child(text(detail, 12., look.muted).flex_1().min_w_0().truncate())
            .when(is_own, |line| {
                line.child(
                    icon_button(
                        SharedString::from(format!("forget {own}")),
                        "x",
                        t("Take it off the list"),
                        cx,
                    )
                    .size(u(24.))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        forget(&own, cx);
                    }),
                )
            })
            .on_click(move |_, _, cx| choose(path.clone(), cx))
    }
}

impl Render for CompilerSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let chosen = settings(cx).build.compiler.clone();
        let own = settings(cx).build.own_compilers.clone();
        let paths: Vec<String> = self
            .found
            .iter()
            .map(|compiler| compiler.place().to_string_lossy().into_owned())
            .collect();
        let best = match self.found.first() {
            Some(best) => t!("Now {name}", name = best.name()),
            None => String::new(),
        };
        let is_best = !paths.contains(&chosen);
        let mut lines = vec![self.line(
            String::new(),
            t("The best one").into(),
            best,
            is_best,
            false,
            cx,
        )];
        for (compiler, path) in self.found.iter().zip(&paths) {
            let detail = match (compiler.included, compiler.boxed) {
                (_, true) => t("For programs that Windows blocks").to_owned(),
                (true, _) => t("Comes with Clover Notebook").to_owned(),
                _ => path.clone(),
            };
            lines.push(self.line(
                path.clone(),
                compiler.name(),
                detail,
                *path == chosen,
                own.contains(path),
                cx,
            ));
        }
        for path in own.iter().filter(|path| !paths.contains(path)) {
            let detail = t("This compiler isn't there now.").to_owned();
            lines.push(self.line(path.clone(), path.clone(), detail, false, true, cx));
        }
        let add = quiet_button("add-compiler", "plus", t("Add"), cx)
            .on_click(cx.listener(|this, _, window, cx| this.add(window, cx)));
        let browse = quiet_button("browse-compiler", "folder", t("Choose…"), cx)
            .on_click(cx.listener(|this, _, window, cx| this.browse(window, cx)));
        column()
            .w_full()
            .gap(u(6.))
            .children(lines)
            .child(
                row()
                    .pt(u(8.))
                    .gap(u(8.))
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.place).disabled(self.is_asking)),
                    )
                    .child(add)
                    .child(browse),
            )
            .child(match &self.problem {
                Some(problem) => paragraph(problem.clone(), 12.5, look.bad),
                None => paragraph(
                    t("Another Clang or GCC of this computer, by the place of its program."),
                    12.5,
                    look.muted,
                ),
            })
    }
}
