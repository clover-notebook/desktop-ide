//! Looks for mistakes that only happen on some ways through the program. The compiler
//! needs seconds for a file, so this only runs when someone asks for it. Afterwards, what
//! was found follows the code, and a file with such mistakes is looked at again when it is
//! saved, so that they go away once they are repaired.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use clover_cells::file::is_notebook;
use clover_toolchain::analysis::{Answer as Found, look};
use clover_toolchain::diagnostics::{Diagnostic, Severity, unique};
use clover_toolchain::language;
use clover_words::{plural, t};
use clover_workspace::files::new_path;
use gpui_kit::component::input::Rope;
use gpui_kit::*;

use super::testing::is_of_others;
use super::{Panel, Workbench};
use crate::anchors::{Anchored, Anchors, Moved, Place};
use crate::ask::{Answer, ask, failed, tell};
use crate::code::{Sheet, sheet};
use crate::document::Document;

#[derive(Default)]
pub(super) struct Deeper {
    /// What was found from each source file. Its mistakes can also be in a header.
    found: HashMap<PathBuf, Vec<Diagnostic>>,
    anchors: Anchors,
    waiting: VecDeque<PathBuf>,
    /// The files that a compiler reads now, and what stops it.
    active: HashMap<PathBuf, Arc<AtomicBool>>,
    /// Only while someone waits for the whole project.
    asked: Option<Asked>,
    /// Gives each question a folder of its own.
    next: usize,
}

#[derive(Default)]
struct Asked {
    done: usize,
    total: usize,
    /// Files that don't compile.
    unread: usize,
    /// Why no compiler here can look at some files.
    problem: Option<&'static str>,
}

impl Drop for Deeper {
    fn drop(&mut self) {
        self.stop();
    }
}

/// All mistakes on a line move together.
struct Line {
    file: PathBuf,
    before: u32,
    now: u32,
}

impl Anchored for Line {
    fn place(&mut self) -> Place<'_> {
        Place {
            file: &mut self.file,
            line: &mut self.now,
        }
    }
}

/// All mistakes in a cell move together.
struct Name {
    before: PathBuf,
    now: PathBuf,
    line: u32,
}

impl Anchored for Name {
    fn place(&mut self) -> Place<'_> {
        Place {
            file: &mut self.now,
            line: &mut self.line,
        }
    }
}

/// What the compiler was asked about a notebook.
struct Asking {
    sheet: Sheet,
    /// The cells, if it was open.
    cells: Option<Vec<(u64, String)>>,
}

fn can_be_read(path: &Path) -> bool {
    language::of_source(path).is_some() || is_notebook(path)
}

impl Deeper {
    pub fn problems(&self) -> impl Iterator<Item = &Diagnostic> {
        self.found.values().flatten()
    }

    pub fn status(&self) -> Option<String> {
        let Asked { done, total, .. } = self.asked.as_ref()?;
        Some(t!("Looking deeper, {done} of {total}", done, total))
    }

    fn stop(&mut self) {
        self.waiting.clear();
        for (_, stop) in self.active.drain() {
            stop.store(true, Ordering::Relaxed);
        }
        self.asked = None;
    }

    /// The files that have to be read again after this one changed.
    fn sources_about(&self, file: &Path) -> Vec<PathBuf> {
        let is_about = |problem: &Diagnostic| {
            problem.file == file || problem.notes.iter().any(|note| note.file == file)
        };
        let all = self.found.iter();
        all.filter(|(source, found)| {
            !found.is_empty() && (*source == file || found.iter().any(is_about))
        })
        .map(|(source, _)| source.clone())
        .collect()
    }

    pub fn renamed(&mut self, from: &Path, to: &Path) {
        let rename = |path: &mut PathBuf| {
            if let Some(new) = new_path(path, from, to) {
                *path = new;
            }
        };
        self.waiting.iter_mut().for_each(rename);
        let found = std::mem::take(&mut self.found).into_iter();
        self.found = found
            .map(|(mut source, mut problems)| {
                rename(&mut source);
                for problem in &mut problems {
                    rename(&mut problem.file);
                    let notes = problem.notes.iter_mut();
                    notes.for_each(|note| rename(&mut note.file));
                }
                (source, problems)
            })
            .collect();
    }

    /// Call it after every change of an open notebook, before `follow` for its cells. They
    /// have other names once one of them moved.
    fn follow_cells(&mut self, notebook: &Path, view: EntityId, cells: Vec<(u64, String)>) -> bool {
        let all = self.found.values_mut().flatten();
        let places = all.flat_map(|problem| std::iter::once(&*problem).chain(&problem.notes));
        let names: HashSet<_> = places
            .filter(|place| place.file.starts_with(notebook))
            .map(|place| place.file.clone())
            .collect();
        let named = |file: PathBuf| Name {
            before: file.clone(),
            now: file,
            line: 1,
        };
        let mut names: Vec<_> = names.into_iter().map(named).collect();
        if !(self.anchors).follow_cells(&mut names, notebook, view, cells) {
            return false;
        }
        let known: HashMap<PathBuf, PathBuf> = names
            .into_iter()
            .map(|name| (name.before, name.now))
            .collect();
        // A cell that is gone takes along what was said about it.
        let follow = |place: &mut Diagnostic| {
            if place.file.starts_with(notebook) {
                let Some(now) = known.get(&place.file) else {
                    return false;
                };
                place.file.clone_from(now);
            }
            true
        };
        for problems in self.found.values_mut() {
            problems.retain_mut(|problem| {
                problem.notes.retain_mut(follow);
                follow(problem)
            });
        }
        true
    }

    fn is_about(&self, notebook: &Path) -> bool {
        self.problems()
            .any(|problem| problem.file.starts_with(notebook))
    }

    pub fn deleted(&mut self, path: &Path) {
        self.found.retain(|source, _| !source.starts_with(path));
        for problems in self.found.values_mut() {
            problems.retain(|problem| !problem.file.starts_with(path));
        }
        self.waiting.retain(|file| !file.starts_with(path));
    }

    /// Call it after every change of an open file. The answer is whether something moved.
    fn follow(&mut self, file: &Path, text: &Rope) -> bool {
        let mut all: Vec<_> = self.found.values_mut().collect();
        follow(&mut all, &mut self.anchors, file, text)
    }

    /// `texts` are the open files: how the compiler read them, and how they are now.
    fn add(&mut self, source: PathBuf, mut found: Vec<Diagnostic>, texts: &[(PathBuf, [Rope; 2])]) {
        for (file, both) in texts {
            let mut anchors = Anchors::default();
            for text in both {
                follow(&mut [&mut found], &mut anchors, file, text);
            }
        }
        self.found.insert(source, found);
        for (file, [_, now]) in texts {
            self.follow(file, now);
        }
    }
}

fn follow(
    all: &mut [&mut Vec<Diagnostic>],
    anchors: &mut Anchors,
    file: &Path,
    text: &Rope,
) -> bool {
    let problems = all.iter().flat_map(|problems| problems.iter());
    let places = problems.flat_map(|problem| std::iter::once(problem).chain(&problem.notes));
    let lines: HashSet<u32> = places
        .filter(|place| place.file == file)
        .map(|place| place.line)
        .collect();
    let line = |line| Line {
        file: file.to_owned(),
        before: line,
        now: line,
    };
    let mut lines: Vec<_> = lines.into_iter().map(line).collect();
    // The first of two that become one stays.
    lines.sort_by_key(|line| line.before);
    if anchors.follow(&mut lines, file, text) != Moved::Marks {
        return false;
    }
    let known: HashMap<u32, u32> = lines.iter().map(|line| (line.before, line.now)).collect();
    // A line that is gone takes along what was said about it.
    let follow = |place: &mut Diagnostic| {
        if place.file != file {
            return true;
        }
        let Some(&now) = known.get(&place.line) else {
            return false;
        };
        place.end = place
            .end
            .map(|(line, column)| (line + now - place.line, column));
        place.line = now;
        true
    };
    for problems in all {
        problems.retain_mut(|problem| {
            problem.notes.retain_mut(follow);
            follow(problem)
        });
    }
    true
}

/// `advice` counts what harms nobody, such as a value that is never read.
fn summary(asked: &Asked, mistakes: usize, advice: usize) -> String {
    let found: Vec<String> = [
        (mistakes > 0).then(|| {
            plural(
                mistakes,
                "{count} deeper mistake",
                "{count} deeper mistakes",
                &[],
            )
        }),
        (advice > 0).then(|| super::advice::pieces_of_advice(advice)),
    ]
    .into_iter()
    .flatten()
    .collect();
    let looked = match asked.total - asked.unread {
        0 => t("no file").to_owned(),
        count => super::code::files(count),
    };
    let mut words = match found.is_empty() {
        true => t!("Looked through {looked}, and nothing found.", looked),
        false => t!(
            "Looked through {looked}: {names}.",
            looked,
            names = found.join(", ")
        ),
    };
    if asked.unread > 0 {
        words.push(' ');
        words += &plural(
            asked.unread,
            "{count} file doesn't compile yet.",
            "{count} files don't compile yet.",
            &[],
        );
    }
    if let Some(problem) = asked.problem {
        words += &format!(" {problem}");
    }
    words
}

impl Workbench {
    /// Looks through the project, or stops that.
    pub(super) fn look_deeper(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.deeper.asked.is_some() {
            self.deeper.stop();
            cx.notify();
            return tell(t("The search was stopped."), window, cx);
        }
        let root = self.folder.clone();
        let files: Vec<_> = match &root {
            Some(root) => {
                let all = self.files.iter();
                all.filter(|path| can_be_read(path) && !is_of_others(path, root))
                    .cloned()
                    .collect()
            }
            // Without a folder, the open file is the program.
            None => {
                let document = self.active_document();
                let path = document.map(|document| document.read(cx).path.clone());
                path.filter(|path| can_be_read(path)).into_iter().collect()
            }
        };
        if files.is_empty() {
            return tell(t("There is no source file in C or C++ here."), window, cx);
        }
        let saved = self.save_all(cx);
        cx.spawn_in(window, async move |this, cx| {
            // The message about a file that can't be saved comes by itself.
            if !saved.await {
                return;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                this.deeper.stop();
                this.deeper.found.clear();
                this.deeper.asked = Some(Asked {
                    total: files.len(),
                    ..Asked::default()
                });
                this.deeper.waiting = files.into();
                this.go_deeper(window, cx);
                this.mark_open_files(cx);
            });
        })
        .detach();
    }

    /// A file was saved. Perhaps something in it was repaired.
    pub(super) fn look_deeper_again(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut sources = self.deeper.sources_about(path);
        if self.deeper.active.contains_key(path) && !sources.iter().any(|it| it == path) {
            sources.push(path.to_owned());
        }
        for source in sources {
            if let Some(stop) = self.deeper.active.remove(&source) {
                stop.store(true, Ordering::Relaxed);
            }
            if !self.deeper.waiting.contains(&source) {
                self.deeper.waiting.push_back(source);
            }
        }
        if !self.deeper.waiting.is_empty() {
            self.go_deeper(window, cx);
        }
    }

    fn go_deeper(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let threads = std::thread::available_parallelism().map_or(2, usize::from);
        // The rest is for the person, who works meanwhile.
        let most = (threads / 2).clamp(1, 8);
        while self.deeper.active.len() < most
            && let Some(path) = self.deeper.waiting.pop_front()
        {
            self.deeper.next += 1;
            let place = self.deeper.next % 100;
            let asking = is_notebook(&path).then(|| self.ask_about_cells(&path, cx));
            let asking = match asking {
                Some(None) => {
                    if let Some(asked) = &mut self.deeper.asked {
                        asked.done += 1;
                        asked.unread += 1;
                    }
                    continue;
                }
                Some(asking) => asking,
                None => None,
            };
            let cells = asking.as_ref().map(|asking| &asking.sheet);
            let others = self.runner.compilers.as_deref().unwrap_or_default();
            let question = match self
                .code
                .read(cx)
                .deeper_question(&path, cells, others, place)
            {
                Ok(question) => question,
                Err(problem) => {
                    if let Some(asked) = &mut self.deeper.asked {
                        asked.problem = Some(problem);
                        asked.total -= 1;
                    }
                    continue;
                }
            };
            let stop = Arc::new(AtomicBool::new(false));
            self.deeper.active.insert(path.clone(), stop.clone());
            let handle = stop.clone();
            let work = cx.background_executor().spawn(async move {
                let answer = look(&question, &stop);
                let _ = std::fs::remove_dir_all(&question.place);
                answer
            });
            cx.spawn_in(window, async move |this, cx| {
                let answer = work.await;
                let _ = this.update_in(cx, |this, window, cx| {
                    this.found_deeper(path, asking, &handle, answer, window, cx);
                });
            })
            .detach();
        }
        if self.deeper.active.is_empty()
            && let Some(asked) = self.deeper.asked.take()
        {
            let found = unique(self.deeper.problems().cloned().collect());
            let is_mistake = |problem: &&Diagnostic| problem.severity == Severity::Warning;
            let mistakes = found.iter().filter(is_mistake).count();
            if !found.is_empty() {
                self.show_panel(Panel::Problems, cx);
            }
            match asked.problem.filter(|_| asked.total == 0) {
                Some(problem) => failed(problem, window, cx),
                None => tell(
                    summary(&asked, mistakes, found.len() - mistakes),
                    window,
                    cx,
                ),
            }
        }
        cx.notify();
    }

    /// `None` if the notebook can't be read.
    fn ask_about_cells(&self, path: &Path, cx: &App) -> Option<Asking> {
        let document = self.document_at(path, cx);
        let view = document.and_then(|document| document.read(cx).notebook().cloned());
        Some(match view {
            Some(view) => {
                let view = view.read(cx);
                Asking {
                    sheet: sheet(path, view, None, cx),
                    cells: Some(view.names()),
                }
            }
            None => Asking {
                sheet: Sheet::from_disk(path)?,
                cells: None,
            },
        })
    }

    fn found_deeper(
        &mut self,
        path: PathBuf,
        asking: Option<Asking>,
        handle: &Arc<AtomicBool>,
        answer: Result<Found, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Another question about the same file may have replaced this one.
        let is_current = |stop: &Arc<AtomicBool>| Arc::ptr_eq(stop, handle);
        if !self.deeper.active.get(&path).is_some_and(is_current) {
            return;
        }
        self.deeper.active.remove(&path);
        let view = self.document_at(&path, cx);
        let view = view.and_then(|document| document.read(cx).notebook().cloned());
        let cells = view.as_ref().map(|view| view.read(cx).names());
        if let Some(Asking {
            cells: Some(before),
            ..
        }) = &asking
            && cells.as_ref().is_some_and(|now| now != before)
        {
            // Cells came, went or moved meanwhile, so nobody knows which one is meant.
            self.deeper.waiting.push_back(path);
            return self.go_deeper(window, cx);
        }
        let found = match answer {
            Ok(Found::Found(found)) => Some(found),
            // While someone types, what was found before is still the best answer.
            Ok(Found::Unreadable | Found::Stopped) => None,
            Err(error) => {
                self.deeper.stop();
                cx.notify();
                return failed(error, window, cx);
            }
        };
        if let Some(asked) = &mut self.deeper.asked {
            asked.done += 1;
            asked.unread += usize::from(found.is_none());
        }
        if let Some(mut found) = found {
            if let Some(Asking { sheet, .. }) = &asking {
                found = found
                    .into_iter()
                    .filter_map(|it| sheet.problem(it))
                    .collect();
            }
            let root = self.folder.clone();
            // Nobody repairs the headers of the system or of a library.
            found.retain(|problem| match &root {
                Some(root) => problem.file.starts_with(root) && !is_of_others(&problem.file, root),
                None => problem.file.parent() == path.parent() || problem.file.starts_with(&path),
            });
            let texts = self.documents().into_iter().filter_map(|document| {
                let read = document.read(cx);
                let now = read.editor()?.read(cx).text().clone();
                Some((read.path.clone(), [read.saved().clone(), now]))
            });
            let mut texts: Vec<_> = texts.collect();
            if let (Some(asking), Some(view), Some(cells)) = (asking, view, cells) {
                let now: HashMap<_, _> = view.read(cx).texts(cx).into_iter().collect();
                let read = asking.sheet.texts(cells.len());
                texts.extend(read.filter_map(|(file, before)| {
                    let now = now.get(file.file_name()?.to_str()?)?;
                    Some((file, [Rope::from(before), Rope::from(now.as_str())]))
                }));
                // From this order on.
                self.deeper.follow_cells(&path, view.entity_id(), cells);
            }
            self.deeper.add(path, found, &texts);
            self.mark_open_files(cx);
        }
        self.go_deeper(window, cx);
    }

    fn mark_open_files(&mut self, cx: &mut Context<Self>) {
        for document in self.documents() {
            let path = document.read(cx).path.clone();
            self.mark_problems(&path, cx);
        }
    }

    pub(super) fn move_deeper_mistakes(
        &mut self,
        document: &Entity<Document>,
        cx: &mut Context<Self>,
    ) {
        let read = document.read(cx);
        if let Some(view) = read.notebook() {
            let path = read.path.clone();
            if !self.deeper.is_about(&path) {
                return;
            }
            let id = view.entity_id();
            let view = view.read(cx);
            let mut any = self.deeper.follow_cells(&path, id, view.names());
            for (name, text) in view.texts(cx) {
                any |= self.deeper.follow(&path.join(name), &Rope::from(text));
            }
            if any {
                self.mark_problems(&path, cx);
                cx.notify();
            }
            return;
        }
        let Some(editor) = read.editor() else {
            return;
        };
        let (path, text) = (read.path.clone(), editor.read(cx).text().clone());
        if self.deeper.follow(&path, &text) {
            self.mark_problems(&path, cx);
            cx.notify();
        }
    }

    pub(super) fn explain_deeper(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let stop = Answer::new(t("Stop the search"), move |window, cx| {
            let _ = this.update(cx, |this, cx| {
                // It can be over by now.
                if this.deeper.asked.is_some() {
                    this.look_deeper(window, cx);
                }
            });
        });
        ask(
            t("Every way through your program is being followed"),
            t(
                "This takes seconds for each file. You can work meanwhile. What is found goes to the list of problems.",
            ),
            vec![Answer::close(t("Go on")).main(), stop],
            window,
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn problem(file: &str, line: u32, notes: Vec<Diagnostic>) -> Diagnostic {
        Diagnostic {
            severity: Severity::Warning,
            file: file.into(),
            line,
            column: 1,
            end: Some((line, 4)),
            message: format!("At {line}"),
            option: None,
            notes,
        }
    }

    fn lines(deeper: &Deeper) -> Vec<(u32, Vec<u32>)> {
        let lines = |problem: &Diagnostic| {
            let notes = problem.notes.iter().map(|note| note.line).collect();
            (problem.line, notes)
        };
        let mut all: Vec<_> = deeper.problems().map(lines).collect();
        all.sort();
        all
    }

    #[test]
    fn mistakes_follow_the_code() {
        let text = |text: &str| Rope::from(text);
        let mut deeper = Deeper::default();
        let ways = |line| vec![problem("a.c", line, vec![]), problem("b.h", 9, vec![])];
        let found = vec![problem("a.c", 3, ways(2)), problem("a.c", 3, ways(1))];
        // Someone wrote a line at the start while the compiler was still reading.
        let texts = [("a.c".into(), [text("a\nb\nc\n"), text("x\na\nb\nc\n")])];
        deeper.add("a.c".into(), found, &texts);
        assert_eq!(lines(&deeper), [(4, vec![2, 9]), (4, vec![3, 9])]);
        // What is known already is not moved again by an answer about another file.
        deeper.add("c.c".into(), vec![problem("c.c", 1, vec![])], &texts);
        assert_eq!(lines(&deeper)[1..], [(4, vec![2, 9]), (4, vec![3, 9])]);

        assert!(deeper.follow(Path::new("a.c"), &text("x\na\nc\n")));
        assert_eq!(lines(&deeper)[1..], [(3, vec![2, 9]), (3, vec![9])]);
        assert!(!deeper.follow(Path::new("a.c"), &text("x\na\ncc\n")));
        assert_eq!(
            deeper
                .problems()
                .filter(|it| it.end == Some((3, 4)))
                .count(),
            2
        );

        assert_eq!(deeper.sources_about(Path::new("b.h")), [Path::new("a.c")]);
        deeper.renamed(Path::new("b.h"), Path::new("in/b.h"));
        assert!(deeper.sources_about(Path::new("b.h")).is_empty());
        deeper.deleted(Path::new("a.c"));
        assert_eq!(lines(&deeper), [(1, vec![])]);
    }

    #[test]
    fn mistakes_follow_the_cells() {
        let mut deeper = Deeper::default();
        let notebook = Path::new("n.ccnb");
        let ways = vec![
            problem("n.ccnb/cell-1.c", 1, vec![]),
            problem("b.h", 9, vec![]),
        ];
        let found = vec![problem("n.ccnb/cell-3.c", 4, ways)];
        let view = EntityId::from(7);
        let cells = |ids: &[u64]| {
            let named = ids.iter().zip(1..);
            named
                .map(|(id, number)| (*id, format!("cell-{number}.c")))
                .collect()
        };
        deeper.follow_cells(notebook, view, cells(&[10, 11, 12]));
        deeper.add(notebook.into(), found, &[]);
        assert!(deeper.is_about(notebook));
        let files = |deeper: &Deeper| -> Vec<PathBuf> {
            let places = |it: &Diagnostic| {
                let notes = it.notes.iter().map(|note| note.file.clone());
                std::iter::once(it.file.clone())
                    .chain(notes)
                    .collect::<Vec<_>>()
            };
            deeper.problems().flat_map(places).collect()
        };
        assert!(deeper.follow_cells(notebook, view, cells(&[12, 10])));
        let now = ["n.ccnb/cell-1.c", "n.ccnb/cell-2.c", "b.h"];
        assert_eq!(files(&deeper), now.map(PathBuf::from));
        assert!(deeper.follow_cells(notebook, view, cells(&[12])));
        assert_eq!(
            files(&deeper),
            ["n.ccnb/cell-1.c", "b.h"].map(PathBuf::from)
        );
        assert!(deeper.follow_cells(notebook, view, cells(&[])));
        assert!(!deeper.is_about(notebook));
    }

    #[test]
    fn says_what_was_found() {
        let asked = |total, unread| Asked {
            total,
            unread,
            ..Asked::default()
        };
        assert_eq!(
            summary(&asked(1, 0), 0, 0),
            "Looked through 1 file, and nothing found."
        );
        assert_eq!(
            summary(&asked(12, 1), 3, 1),
            "Looked through 11 files: 3 deeper mistakes, 1 piece of advice. 1 file doesn't compile yet."
        );
    }
}
