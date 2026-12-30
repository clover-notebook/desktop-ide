//! What the buttons of the libraries from vcpkg do.

use std::path::Path;

use clover_libraries::Problem;
use clover_words::t;
use gpui_kit::*;

use super::Workbench;
use crate::ask::{failed, tell};
use crate::library_page::MoreAct;

/// More don't fit into a message.
const MOST_HEADERS: usize = 8;

impl Workbench {
    pub(super) fn on_more_libraries(
        &mut self,
        act: &MoreAct,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match act {
            MoreAct::GetList => {
                let work = self.libraries.update(cx, |it, cx| it.get_list(cx));
                cx.spawn_in(window, async move |this, cx| {
                    let result = work.await;
                    let _ = this.update_in(cx, |_, window, cx| match result {
                        Ok(()) | Err(Problem::Stopped) => {}
                        Err(problem) => failed(
                            t!("The list of vcpkg didn't come. {problem}", problem),
                            window,
                            cx,
                        ),
                    });
                })
                .detach();
            }
            MoreAct::Install(port) => {
                let port = port.clone();
                // Many descriptions change something in the files, which Git does.
                self.with_git(
                    move |this, window, cx| {
                        let name = port.name.clone();
                        let work = this
                            .libraries
                            .update(cx, |it, cx| it.install_more(port, cx));
                        cx.spawn_in(window, async move |this, cx| {
                            if !work.await {
                                return;
                            }
                            let _ = this.update_in(cx, |this, window, cx| {
                                // CMake may have looked for it before.
                                if this.is_cmake_project(cx) {
                                    this.builder.update(cx, |it, cx| it.read_again(cx));
                                }
                                tell(t!("{name} can be used now.", name), window, cx);
                            });
                        })
                        .detach();
                    },
                    window,
                    cx,
                );
            }
            MoreAct::Include(name) => {
                let header = self.libraries.read(cx).header_of(name);
                let Some(header) = header.map(str::to_owned) else {
                    let all = self.libraries.read(cx).headers_of(name);
                    let mut shown = all[..all.len().min(MOST_HEADERS)].join(", ");
                    if all.len() > MOST_HEADERS {
                        shown.push('…');
                    }
                    let words = t!("{name} has several headers: {shown}", name, shown);
                    return tell(words, window, cx);
                };
                let extension = Path::new(&header).extension();
                // C can't read these, and nobody can tell for the others.
                let is_cpp = extension.is_none_or(|it| it != "h");
                let line = format!("#include <{header}>");
                self.include_library(name, &line, is_cpp, window, cx);
            }
            MoreAct::Usage(name) => {
                if let Some(text) = self.libraries.read(cx).usage_of(name) {
                    self.new_untitled("txt", &(text + "\n"), window, cx);
                }
            }
            MoreAct::Log(name) => {
                if let Some(failure) = self.libraries.read(cx).failure(name).cloned() {
                    self.new_untitled("txt", &failure.log, window, cx);
                }
            }
            MoreAct::Remove(name) => {
                let title = name.clone();
                let work = self
                    .libraries
                    .update(cx, |it, cx| it.remove_more(name.clone(), cx));
                cx.spawn_in(window, async move |this, cx| {
                    let result = work.await;
                    let _ = this.update_in(cx, |_, window, cx| {
                        if let Err(problem) = result {
                            let name = title;
                            failed(
                                t!("{name} can't be deleted: {error}", name, error = problem),
                                window,
                                cx,
                            );
                        }
                    });
                })
                .detach();
            }
        }
    }
}
