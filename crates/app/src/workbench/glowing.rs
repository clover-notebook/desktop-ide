//! Runs programs whose code glows where they are.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use clover_profile::glow::{self, Blocks, Board, Lines};
use clover_toolchain::compiler::{Compiler, Family};
use clover_toolchain::options::Options;
use clover_toolchain::part;
use clover_words::{msg, t};
use gpui_kit::*;

use super::testing::is_of_others;
use super::{Document, Workbench};
use crate::glowing::{Find, GlowEvent, Glowing, Known};
use crate::places;

const NEEDS_CLANG: &str = msg(
    "Glowing code needs Clang on this computer itself. Choose another compiler beside Run, or run the program as always.",
);

/// Adds what every program with glowing code has.
pub(super) fn prepare(options: &mut Options, compiler: &Compiler) -> Result<(), String> {
    if compiler.family != Family::Clang || compiler.boxed || compiler.wsl.is_some() {
        return Err(t(NEEDS_CLANG).to_owned());
    }
    let folder = super::run::parts_for(compiler, "glow");
    options.glow = Some(part::object(compiler, &folder, "glow", glow::SOURCE, &[])?);
    Ok(())
}

/// Finds the lines of the program's own files, by the names that people know.
fn find(program: PathBuf, root: PathBuf) -> Find {
    Arc::new(move |blocks: &Blocks| {
        // A compiler can know the project by another name, such as /private/tmp on a Mac.
        let real = root.canonicalize().unwrap_or(root.clone());
        let place = |path: &Path| {
            let place = match path.strip_prefix(&real) {
                Ok(inside) => root.join(inside),
                Err(_) => path.to_owned(),
            };
            let is_own = place.starts_with(&root)
                && !is_of_others(&place, &root)
                && !places::is_ours(&place);
            is_own.then_some(place)
        };
        let lines = blocks.lines(&program, &|path| place(path).is_some());
        let mut lines = lines.unwrap_or_else(|_| Lines::default());
        lines.files = lines.files.iter().filter_map(|path| place(path)).collect();
        let read = |path: &PathBuf| std::fs::read(path).unwrap_or_default();
        let texts = lines.files.iter().map(read);
        // Lines are counted, so `\r` changes nothing.
        let texts = texts.map(|it| String::from_utf8_lossy(&it).replace("\r\n", "\n"));
        Known {
            texts: texts.collect(),
            lines,
        }
    })
}

impl Workbench {
    pub(super) fn glowing(window: &Window, cx: &mut Context<Self>) -> Entity<Glowing> {
        let glowing = cx.new(|_| Glowing::default());
        crate::glowing::share(&glowing, cx);
        cx.observe(&glowing, |_, _, cx| cx.notify()).detach();
        cx.subscribe_in(&glowing, window, |this, _, event, window, cx| {
            let GlowEvent::Open(path, line) = event;
            this.go_to_place(path, *line, 1, window, cx);
        })
        .detach();
        glowing
    }

    /// The file that a program which starts now shares with the app.
    pub(super) fn glow_board(&self, cx: &mut Context<Self>) -> std::io::Result<Board> {
        let pace = self.glowing.update(cx, |glowing, _| glowing.first_pace());
        Board::new(&places::cache().join("glow"), pace)
    }

    /// The program in this terminal glows from now on.
    pub(super) fn go_glowing(
        &mut self,
        place: EntityId,
        board: Board,
        program: PathBuf,
        root: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let find = find(program, root);
        self.glowing
            .update(cx, |glowing, cx| glowing.start(place, board, find, cx));
    }

    pub(super) fn move_glow(&mut self, document: &Entity<Document>, cx: &mut Context<Self>) {
        let read = document.read(cx);
        let Some(editor) = read.editor() else { return };
        let (path, text) = (read.path.clone(), editor.read(cx).text().clone());
        self.glowing
            .update(cx, |glowing, cx| glowing.follow(&path, &text, cx));
    }
}
