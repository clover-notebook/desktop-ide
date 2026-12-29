//! Below the code: the memory of the stopped program and its instructions.

use clover_debug::machine;
use clover_debug::memory::{self, Memory};
use clover_words::t;
use gpui_kit::{Context, Task};

use super::{Debugger, DebuggerEvent, State};

impl Debugger {
    /// Counts what there was to see, so that a view knows when it is out of date.
    pub fn pictures(&self) -> u64 {
        self.pictures
    }

    /// Counts how often the program stopped.
    pub fn stops(&self) -> u64 {
        self.stops
    }

    /// Bytes from the place that an expression points to, or from the variable that it
    /// names if it is no pointer.
    pub fn memory(
        &self,
        place: &str,
        count: usize,
        cx: &Context<Self>,
    ) -> Option<Task<Result<Memory, String>>> {
        let session = self.run.as_ref()?.session.clone();
        let frame = self.picture()?.frame_id();
        let place = place.to_owned();
        Some(cx.spawn(async move |_, _| {
            let read = async |place: &str| {
                let answer = session.memory(place, count, frame).get().await;
                let answer = answer.map_err(|problem| problem.to_string())?;
                memory::read(&answer.shown())
            };
            let problem = match read(&place).await {
                Ok(memory) => return Ok(memory),
                Err(problem) => problem,
            };
            // A number or a register is no variable that has a place.
            if !place.starts_with(|first: char| first.is_alphabetic() || first == '_') {
                return Err(problem);
            }
            read(&format!("&({place})")).await.map_err(|_| problem)
        }))
    }

    /// The instructions of the function that is shown.
    pub fn machine(&self, cx: &Context<Self>) -> Option<Task<Result<Vec<machine::Line>, String>>> {
        let session = self.run.as_ref()?.session.clone();
        let frame = self.picture()?.frame_id()?;
        Some(cx.spawn(async move |_, _| {
            let answer = session.machine(frame).get().await;
            let answer = answer.map_err(|problem| problem.to_string())?;
            machine::read(&answer.shown())
        }))
    }

    /// Runs one instruction, or the whole function that it calls.
    pub fn go_one(&mut self, over: bool, cx: &mut Context<Self>) {
        if !self.is_stopped() {
            return;
        }
        let Some(run) = &mut self.run else { return };
        let Some(frame) = run.picture.as_ref().and_then(|it| it.frames.first()) else {
            return;
        };
        let answer = run.session.go_one(over, frame.id);
        run.is_exact = true;
        self.goes_on(cx);
        cx.spawn(async move |this, cx| {
            if let Err(problem) = answer.get().await {
                let _ = this.update(cx, |this, cx| {
                    if let Some(run) = &mut this.run {
                        run.state = State::Stopped;
                        run.clearing = None;
                    }
                    cx.emit(DebuggerEvent::Failed(t!(
                        "The program can't go on: {problem}",
                        problem
                    )));
                    cx.notify();
                });
            }
        })
        .detach();
    }
}
