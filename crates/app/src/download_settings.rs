//! The setting for the folder of libraries and tools, which moves what is there.

use std::path::Path;

use clover_words::t;
use gpui_kit::{prelude::*, *};

use crate::ask::no_file_window;
use crate::libraries::Libraries;
use crate::look::{c, look, u};
use crate::places;
use crate::preferences::settings;
use crate::widgets::{column, icon, paragraph, quiet_button, row, text};

pub struct DownloadSettings {
    libraries: Entity<Libraries>,
    /// Why the last choice didn't work, or what is left to do after it.
    problem: Option<String>,
}

impl DownloadSettings {
    pub fn new(libraries: Entity<Libraries>, cx: &mut Context<Self>) -> Self {
        cx.observe(&libraries, |_, _, cx| cx.notify()).detach();
        Self {
            libraries,
            problem: None,
        }
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |this, window, cx| match answer {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.first() {
                        this.choose(Some(path), cx);
                    }
                }
                Ok(Err(error)) => no_file_window(&error, window, cx),
                _ => {}
            });
        })
        .detach();
    }

    fn choose(&mut self, folder: Option<&Path>, cx: &mut Context<Self>) {
        self.problem = None;
        let work = self
            .libraries
            .update(cx, |libraries, cx| libraries.move_downloads(folder, cx));
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.problem = result.err();
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl Render for DownloadSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let folder = places::downloads();
        let is_usual = settings(cx).build.downloads.is_empty();
        let moving = self.libraries.read(cx).moving();
        // Such as a disk that isn't connected. The usual one is made when it is needed.
        let is_gone = !is_usual && !folder.is_dir();
        let words = match (moving, &self.problem) {
            (Some(percent), _) => paragraph(
                t!(
                    "Moving what is there, {percent} %. You can go on working.",
                    percent
                ),
                12.5,
                look.soft,
            ),
            (None, Some(problem)) => paragraph(problem.clone(), 12.5, look.bad),
            (None, None) if is_gone => paragraph(
                t("This folder isn't there now. Connect its disk, or choose another folder."),
                12.5,
                look.bad,
            ),
            (None, None) => paragraph(
                t(
                    "Libraries, CMake and Ninja for all your projects, on any disk. When you choose another folder, everything in this one moves along.",
                ),
                12.5,
                look.muted,
            ),
        };
        let place = row()
            .flex_1()
            .min_w(u(200.))
            .h(u(34.))
            .px(u(12.))
            .gap(u(9.))
            .rounded(u(8.))
            .border_1()
            .border_color(c(look.line))
            .child(icon("hard-drive", 15., look.muted))
            .child(
                text(folder.display().to_string(), 13., look.fg)
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            );
        let buttons = moving.is_none().then(|| {
            let usual = (!is_usual).then(|| {
                quiet_button("usual-downloads", "", t("Back to the usual folder"), cx)
                    .on_click(cx.listener(|this, _, _, cx| this.choose(None, cx)))
            });
            row().gap(u(8.)).children(usual).child(
                quiet_button("browse-downloads", "folder", t("Choose…"), cx)
                    .on_click(cx.listener(|this, _, window, cx| this.browse(window, cx))),
            )
        });
        column()
            .w_full()
            .gap(u(8.))
            .child(
                row()
                    .w_full()
                    .flex_wrap()
                    .gap(u(8.))
                    .child(place)
                    .children(buttons),
            )
            .child(words)
    }
}
