//! Checks files that nobody has open. clangd says what is wrong in a file once it is
//! told that someone looks at it, so each is shown to it for a moment.

use std::collections::{HashMap, VecDeque};

use super::*;

/// Tells how a check went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Survey {
    pub done: usize,
    pub total: usize,
}

/// A check that isn't over.
#[derive(Default)]
pub(super) struct Running {
    waiting: VecDeque<PathBuf>,
    /// Those that clangd reads now.
    shown: HashMap<PathBuf, Shown>,
    done: usize,
    total: usize,
}

struct Shown {
    /// `None` while the text comes from the disk.
    kept: Option<Kept>,
    /// clangd had it before, and has to keep it.
    stays: bool,
}

impl Code {
    /// Looks for mistakes in all these files. Open ones are known already.
    pub fn check(&mut self, files: Vec<PathBuf>, cx: &mut Context<Self>) -> bool {
        if self.server.is_none() {
            // It only starts once there is something to do.
            if matches!(self.status, Status::Missing | Status::Stopped) || self.setup.is_none() {
                return false;
            }
            self.to_check = files;
            if self.starting.is_none() {
                self.start(cx);
            }
            return true;
        }
        self.checked.clear();
        let is_closed = |path: &PathBuf| !self.open.contains_key(path);
        let total = files.len();
        let waiting: VecDeque<_> = files.into_iter().filter(is_closed).collect();
        self.survey = Some(Running {
            done: total - waiting.len(),
            waiting,
            total,
            shown: HashMap::new(),
        });
        self.go_on_checking(cx);
        true
    }

    pub fn survey(&self) -> Option<Survey> {
        let Running { done, total, .. } = *self.survey.as_ref()?;
        Some(Survey { done, total })
    }

    pub fn stop_checking(&mut self, cx: &mut Context<Self>) {
        let Some(running) = self.survey.take() else {
            return;
        };
        for (path, shown) in running.shown {
            self.put_away(path, shown);
        }
        cx.notify();
    }

    fn go_on_checking(&mut self, cx: &mut Context<Self>) {
        let threads = std::thread::available_parallelism().map_or(2, usize::from);
        let most = (threads / 2).clamp(1, 4);
        while let Some(running) = &mut self.survey
            && running.shown.len() < most
            && let Some(path) = running.waiting.pop_front()
        {
            let stays = self.kept.contains_key(&path);
            let shown = Shown { kept: None, stays };
            running.shown.insert(path.clone(), shown);
            let place = path.clone();
            let read = cx.background_executor().spawn(async move {
                let bytes = std::fs::read(&place).ok()?;
                let text = text::decode(&bytes)?.source;
                (text.len() <= LARGEST).then_some(text)
            });
            cx.spawn(async move |this, cx| {
                let text = read.await;
                let _ = this.update(cx, |this, cx| this.show_for_check(path, text, cx));
            })
            .detach();
        }
        let is_over = |running: &Running| running.waiting.is_empty() && running.shown.is_empty();
        if self.survey.as_ref().is_some_and(is_over)
            && let Some(running) = self.survey.take()
        {
            cx.emit(CodeEvent::Checked(running.total));
        }
        cx.notify();
    }

    fn show_for_check(&mut self, path: PathBuf, text: Option<String>, cx: &mut Context<Self>) {
        let is_wanted = |running: &Running| {
            let shown = running.shown.get(&path);
            shown.is_some_and(|shown| shown.kept.is_none())
        };
        if !self.survey.as_ref().is_some_and(is_wanted) {
            return;
        }
        // It only speaks about texts that are new to it.
        self.let_go(&path);
        let shown = self
            .server
            .clone()
            .zip(text)
            .and_then(|(server, text)| show(&server, &path, text));
        let running = self.survey.as_mut().expect("it was wanted");
        match shown {
            Some(kept) => {
                running.shown.get_mut(&path).expect("it was wanted").kept = Some(kept);
            }
            None => {
                running.shown.remove(&path);
                running.done += 1;
                self.go_on_checking(cx);
            }
        }
    }

    /// Takes what clangd says about a file that isn't open.
    pub(super) fn on_checked(
        &mut self,
        place: &Path,
        found: &PublishDiagnosticsParams,
        cx: &mut Context<Self>,
    ) {
        let version = |kept: &Kept| found.version.is_none_or(|version| version == kept.version);
        // Someone changed it since the check.
        if self.checked.contains_key(place)
            && let Some(kept) = self.kept.get(place).filter(|kept| version(kept))
        {
            let problems = problems_of(&found.diagnostics, place, &kept.text);
            self.checked.insert(place.to_owned(), problems);
            cx.emit(CodeEvent::Mistakes(place.to_owned()));
        }
        let Some(running) = &mut self.survey else {
            return;
        };
        let shown = running
            .shown
            .get(place)
            .and_then(|shown| shown.kept.as_ref());
        let Some(kept) = shown.filter(|kept| version(kept)) else {
            return;
        };
        let problems = problems_of(&found.diagnostics, place, &kept.text);
        self.checked.insert(place.to_owned(), problems);
        running.done += 1;
        if let Some(shown) = running.shown.remove(place) {
            self.put_away(place.to_owned(), shown);
        }
        cx.emit(CodeEvent::Mistakes(place.to_owned()));
        self.go_on_checking(cx);
    }

    /// Someone opens or changes a file that is perhaps just being checked.
    pub(super) fn interrupt(&mut self, path: &Path, cx: &mut Context<Self>) {
        if let Some(running) = &mut self.survey
            && let Some(shown) = running.shown.remove(path)
        {
            running.done += 1;
            // What clangd says about its new text belongs here.
            self.checked.insert(path.to_owned(), Vec::new());
            self.put_away(path.to_owned(), shown);
            self.go_on_checking(cx);
        }
    }

    fn put_away(&mut self, path: PathBuf, shown: Shown) {
        let Some(kept) = shown.kept else {
            return;
        };
        self.kept.insert(path.clone(), kept);
        if !shown.stays {
            self.let_go(&path);
        }
    }
}

fn problems_of(found: &[lsp_types::Diagnostic], file: &Path, text: &str) -> Vec<Problem> {
    let mut problems = convert::mistakes(found, file, text);
    if language::is_header(file) {
        // Many headers only work after another one. Files that include them tell.
        problems.retain(|problem| problem.severity != Severity::Error);
    }
    problems
}
