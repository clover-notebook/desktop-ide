//! Runs programs whose numbers can change while they run.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use clover_live::{Board, Build};
use clover_toolchain::build::Outcome;
use clover_toolchain::compiler::{Compiler, Family};
use clover_toolchain::options::Options;
use clover_toolchain::part;
use clover_words::{msg, t};
use gpui_kit::*;

use super::testing::is_of_others;
use super::{Document, Workbench};
use crate::live_numbers::LiveNumbers;

/// More tries than any real program needs. Each one leaves out the numbers that the compiler
/// had to know in the last one.
const MOST_TRIES: usize = 30;

const NEEDS_CLANG: &str = msg(
    "Live numbers need Clang on this computer itself. Choose another compiler beside Run, or run the program as always.",
);

/// What a build with live numbers leaves for the start.
pub(super) type Numbers = Arc<Mutex<Option<Build>>>;

/// Adds what every program with live numbers has.
pub(super) fn prepare(options: &mut Options, compiler: &Compiler) -> Result<(), String> {
    if compiler.family != Family::Clang || compiler.boxed || compiler.wsl.is_some() {
        return Err(t(NEEDS_CLANG).to_owned());
    }
    let folder = super::run::parts_for(compiler, "live");
    options.live = Some(part::object(
        compiler,
        &folder,
        "live",
        clover_live::SOURCE,
        &[],
    )?);
    Ok(())
}

/// Builds the program until only numbers are left that can change. `build` makes one try.
pub(super) fn build_live(
    numbers: &Numbers,
    options: &mut Options,
    files: &[PathBuf],
    folder: &Path,
    output: &Path,
    mut build: impl FnMut(&Options) -> std::io::Result<Outcome>,
) -> std::io::Result<Outcome> {
    let own = files.iter().filter(|path| !is_of_others(path, folder));
    let mut live = Build::new(own.map(PathBuf::as_path), &output.join("live"));
    let usual = options.extra.clone();
    for _ in 0..MOST_TRIES {
        options.extra = usual.clone();
        options.extra.extend(live.write()?);
        match build(options)? {
            Outcome::Failed { problems, .. } if live.give_up(&problems) => {}
            outcome @ Outcome::Built { .. } => {
                *numbers.lock().expect("no thread fails") = Some(live);
                return Ok(outcome);
            }
            outcome => return Ok(outcome),
        }
    }
    options.extra = usual;
    build(options)
}

impl Workbench {
    pub(super) fn live_numbers(cx: &mut Context<Self>) -> Entity<LiveNumbers> {
        let live = cx.new(|_| LiveNumbers::default());
        crate::live_numbers::share(&live, cx);
        cx.observe(&live, |_, _, cx| cx.notify()).detach();
        live
    }

    /// The numbers belong to the program that just started in this terminal.
    pub(super) fn go_live(
        &mut self,
        place: EntityId,
        build: Build,
        board: Board,
        cx: &mut Context<Self>,
    ) {
        self.live
            .update(cx, |live, cx| live.start(place, build, board, cx));
        // Someone may have typed while it was built.
        for document in self.documents() {
            self.move_numbers(&document, cx);
        }
    }

    pub(super) fn move_numbers(&mut self, document: &Entity<Document>, cx: &mut Context<Self>) {
        let read = document.read(cx);
        let Some(editor) = read.editor() else { return };
        let (path, text) = (read.path.clone(), editor.read(cx).text().clone());
        self.live
            .update(cx, |live, cx| live.follow(&path, &text, cx));
    }
}
