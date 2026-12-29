//! Making a class, or a header and its source file, and telling what builds the project about it.

use std::fs;
use std::path::{Path, PathBuf};

use clover_cmake::sources::Added;
use clover_project::includes;
use clover_templates::code::Folders;
use clover_toolchain::language;
use clover_words::{all_of, t};
use clover_workspace::{files, text};
use gpui_kit::{prelude::*, *};

use super::Workbench;
use crate::ask::{failed, tell};
use crate::build_tool::BuildTool;
use crate::code_form::{self, Around, Made, Target};
use crate::preferences::settings;

/// How many headers show the style of a project.
pub(super) const HEADERS: usize = 40;

pub(super) fn read(path: &Path) -> Option<String> {
    Some(text::decode(&fs::read(path).ok()?)?.source)
}

pub(super) fn targets(root: &Path, files: &[PathBuf]) -> Vec<Target> {
    let tool = BuildTool::of(root);
    let mut found = Vec::new();
    for file in files.iter().filter(|path| tool.reads(path)) {
        let (Some(source), Some(folder)) = (read(file), file.parent()) else {
            continue;
        };
        for name in tool.targets(&source) {
            let written = tool.files(&source, &name);
            let files = written
                .iter()
                .map(|path| clover_project::inside(folder, path));
            found.push(Target {
                name,
                tool,
                file: file.clone(),
                files: files.collect(),
            });
        }
    }
    found
}

impl Workbench {
    /// `folder` is where someone asked for it, or nothing.
    pub(super) fn new_code(
        &mut self,
        folder: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.folder.clone() else {
            return tell(t("Open a folder first."), window, cx);
        };
        let settings = settings(cx);
        let (editor, options) = (settings.editor.clone(), settings.build.options.clone());
        let active = self
            .active_document()
            .map(|document| document.read(cx).path.clone());
        let folder = folder
            .or_else(|| self.explorer.read(cx).target())
            .unwrap_or_else(|| root.clone());
        let files = self.files.clone();
        let work = cx.background_executor().spawn(async move {
            let headers = files.iter().filter(|path| language::is_header(path));
            let project = clover_project::load(&root).unwrap_or_default();
            let options = project.options(&root, &options);
            Around {
                folders: Folders::of(&root, &folder, &files),
                headers: headers
                    .take(HEADERS)
                    .filter_map(|path| read(path))
                    .collect(),
                targets: targets(&root, &files),
                language: active
                    .and_then(|path| language::of_source(&path))
                    .unwrap_or_else(|| code_form::usual_language(&files)),
                indent: match editor.spaces {
                    true => " ".repeat(editor.tab_width.into()),
                    false => "\t".into(),
                },
                cpp_standard: options.cpp_standard,
                include_folders: options
                    .include_folders
                    .into_iter()
                    .map(Into::into)
                    .collect(),
                files: files.to_vec(),
                root,
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let around = work.await;
            let _ = this.update_in(cx, |_, window, cx| {
                let this = cx.entity();
                let done = move |made: Made, window: &mut Window, cx: &mut App| {
                    this.update(cx, |this, cx| this.make_code(made, window, cx));
                };
                code_form::open(around, done, window, cx);
            });
        })
        .detach();
    }

    fn make_code(&mut self, made: Made, window: &mut Window, cx: &mut Context<Self>) {
        let mut paths = Vec::new();
        for (path, text) in &made.files {
            if let Err(error) = files::create_file(path, text) {
                let name = self.short_path(path);
                failed(t!("{name} can't be made: {error}", name, error), window, cx);
                break;
            }
            paths.push(path.clone());
        }
        if paths.is_empty() {
            return;
        }
        self.files_changed(window, cx);
        // The header is where the work starts, so it is on top.
        for path in paths.iter().rev() {
            self.open_file(path, window, cx);
        }
        let names: Vec<_> = paths.iter().map(|path| self.short_path(path)).collect();
        let words = t!("Made {names}.", names = all_of(&names));
        match made.target {
            Some(target) => self.add_to_target(&target, &paths, words, window, cx),
            None => tell(words, window, cx),
        }
    }

    pub(super) fn add_to_target(
        &mut self,
        target: &Target,
        paths: &[PathBuf],
        words: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let folder = target.file.parent().unwrap_or(Path::new(""));
        let files: Vec<_> = paths
            .iter()
            .filter_map(|path| includes::relative(folder, path))
            .collect();
        let is_unclear = std::cell::Cell::new(false);
        let new = |_: &Path, source: &str| match target.tool.add(source, &target.name, &files) {
            Added::Text(text) => Some(text),
            Added::Automatic => None,
            Added::Unclear => {
                is_unclear.set(true);
                None
            }
        };
        let failures = self.change_files(std::slice::from_ref(&target.file), new, window, cx);
        let (name, file) = (&target.name, self.short_path(&target.file));
        if !failures.is_empty() || is_unclear.get() {
            let words = t!(
                "{words} Add it to {name} in {file} yourself: its list of files isn't clear.",
                words,
                name,
                file
            );
            return failed(words, window, cx);
        }
        tell(
            t!(
                "{words} {tool} builds it into {name}.",
                words,
                tool = target.tool.name(),
                name
            ),
            window,
            cx,
        );
        // New files in a folder only count when the project is read again.
        self.builder.update(cx, |builder, cx| {
            builder.changed(std::slice::from_ref(&target.file), cx)
        });
    }
}
