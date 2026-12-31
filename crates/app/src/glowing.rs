//! The code glows where the program is at this moment, and the program can go slower or stand
//! still for it. What starts the program is in `workbench/glowing.rs`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use clover_profile::glow::{Board, Lines, Pace};
use clover_words::t;
use gpui_kit::component::input::{EditorState, Rope};
use gpui_kit::{prelude::*, *};

use crate::beside;
use crate::coverage::{moved, short};
use crate::look::{c, look, u, zoom};
use crate::widgets::{hint, icon, row, text};

/// How often the counts are read.
const BEAT: Duration = Duration::from_millis(33);
/// How much of the glow of a line is left after each beat.
const FADE: f32 = 0.86;
/// What is darker than this can't be seen.
const DARK: f32 = 0.03;

const SLOW: Pace = Pace::Slow(Duration::from_millis(70));
const VERY_SLOW: Pace = Pace::Slow(Duration::from_millis(500));

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Glow {
    /// From 0 to 1.
    level: f32,
    count: u32,
    /// The program is slow, and this is where it is.
    is_here: bool,
}

struct Source {
    path: PathBuf,
    text: Rope,
    /// Each line that people see, and which one it was in the build.
    lines: BTreeMap<u32, u32>,
    /// By the lines of the build.
    glows: BTreeMap<u32, Glow>,
}

struct Running {
    /// The terminal of the program.
    place: EntityId,
    board: Board,
    lines: Lines,
    counts: Vec<u32>,
    sources: Vec<Source>,
    /// The file and the line where a slow program is.
    here: Option<(usize, u32)>,
}

pub enum GlowEvent {
    Open(PathBuf, u32),
}

pub struct Glowing {
    running: Option<Running>,
    /// The next program begins with it too.
    pace: Pace,
    _beat: Option<Task<()>>,
}

impl Default for Glowing {
    fn default() -> Self {
        Self {
            running: None,
            // Most programs are over in a moment, and nobody would see them.
            pace: SLOW,
            _beat: None,
        }
    }
}

impl EventEmitter<GlowEvent> for Glowing {}

/// The lines of a program, and the texts of its files as they were built.
pub struct Known {
    pub lines: Lines,
    pub texts: Vec<String>,
}

pub type Find = Arc<dyn Fn(&clover_profile::glow::Blocks) -> Known + Send + Sync>;

impl Glowing {
    /// How a program begins. One that stands still at once would look broken.
    pub fn first_pace(&mut self) -> Pace {
        if self.pace == Pace::Held {
            self.pace = SLOW;
        }
        self.pace
    }

    /// The program in this terminal has just started. `find` knows its lines.
    pub fn start(&mut self, place: EntityId, board: Board, find: Find, cx: &mut Context<Self>) {
        self.running = Some(Running {
            place,
            board,
            lines: Lines::default(),
            counts: Vec::new(),
            sources: Vec::new(),
            here: None,
        });
        self._beat = Some(cx.spawn(async move |this, cx| {
            let blocks = loop {
                cx.background_executor().timer(BEAT / 3).await;
                let found = this.update(cx, |this, _| {
                    let running = this.running.as_mut()?;
                    running.board.blocks().ok()
                });
                match found {
                    Ok(Some(Some(blocks))) => break blocks,
                    Ok(Some(None)) => {}
                    _ => return,
                }
            };
            let known = cx.background_executor().spawn(async move { find(&blocks) });
            let known = known.await;
            let _ = this.update(cx, |this, cx| {
                this.begin(known);
                cx.notify();
            });
            loop {
                cx.background_executor().timer(BEAT).await;
                let goes_on = this.update(cx, |this, cx| {
                    let Some(running) = &mut this.running else {
                        return false;
                    };
                    let is_slow = this.pace != Pace::Full;
                    let Ok(changed) = running.look(is_slow) else {
                        return false;
                    };
                    if changed {
                        cx.notify();
                    }
                    true
                });
                if !goes_on.unwrap_or(false) {
                    return;
                }
            }
        }));
    }

    fn begin(&mut self, known: Known) {
        let Some(running) = &mut self.running else {
            return;
        };
        let texts = known.lines.files.iter().zip(known.texts);
        let sources = texts.enumerate().map(|(file, (path, text))| {
            let blocks = known.lines.of_blocks.iter().flatten();
            let own = blocks.filter(|(at, _)| *at == file);
            let lines: BTreeMap<_, _> = own.map(|(_, line)| (*line, *line)).collect();
            Source {
                path: path.clone(),
                text: Rope::from(text),
                glows: lines.keys().map(|it| (*it, Glow::default())).collect(),
                lines,
            }
        });
        running.sources = sources.collect();
        running.counts = vec![0; known.lines.of_blocks.len()];
        // Without its file, a program runs as always.
        let _ = running.board.begin(&known.lines);
        running.lines = known.lines;
    }

    pub fn end(&mut self, place: EntityId, cx: &mut Context<Self>) {
        if self.running.take_if(|it| it.place == place).is_some() {
            self._beat = None;
            cx.notify();
        }
    }

    fn set_pace(&mut self, pace: Pace, cx: &mut Context<Self>) {
        self.pace = pace;
        if let Some(running) = &mut self.running {
            let _ = running.board.set_pace(pace);
        }
        cx.notify();
    }

    fn source(&self, path: &Path) -> Option<&Source> {
        let sources = &self.running.as_ref()?.sources;
        sources.iter().find(|source| source.path == path)
    }

    /// The lines move with the text.
    pub fn follow(&mut self, path: &Path, now: &Rope, cx: &mut Context<Self>) {
        let sources = self.running.iter_mut().flat_map(|it| &mut it.sources);
        let mut sources = sources.filter(|source| source.path == path);
        if let Some(source) = sources.next().filter(|source| source.text != *now) {
            source.lines = moved(&source.lines, &source.text.to_string(), &now.to_string());
            source.text = now.clone();
            cx.notify();
        }
    }
}

impl Running {
    /// Reads what ran since the last time. Says whether something looks different now.
    fn look(&mut self, is_slow: bool) -> std::io::Result<bool> {
        let now = self.board.counts(&self.lines)?;
        let here = match is_slow {
            true => self.board.here()?,
            false => None,
        };
        let mut changed = false;
        for glow in self.sources.iter_mut().flat_map(|it| it.glows.values_mut()) {
            if glow.level > 0. {
                glow.level = match glow.level * FADE {
                    DARK.. => glow.level * FADE,
                    _ => 0.,
                };
                changed = true;
            }
            changed |= std::mem::take(&mut glow.is_here);
        }
        let new = now
            .iter()
            .zip(&self.counts)
            .map(|(now, last)| now.wrapping_sub(*last));
        let new: Vec<u32> = new.collect();
        let most = new.iter().copied().max().unwrap_or(0);
        for (block, &times) in new.iter().enumerate().filter(|(_, times)| **times > 0) {
            for (file, line) in &self.lines.of_blocks[block] {
                if let Some(glow) = self.sources[*file].glows.get_mut(line) {
                    glow.level = glow.level.max(heat(times, most));
                    glow.count = glow.count.max(now[block]);
                    changed = true;
                }
            }
        }
        self.counts = now;
        self.here = None;
        let of_here = here.and_then(|block| self.lines.of_blocks.get(block));
        for (file, line) in of_here.into_iter().flatten() {
            if let Some(glow) = self.sources[*file].glows.get_mut(line) {
                (glow.level, glow.is_here) = (1., true);
                self.here.get_or_insert((*file, *line));
            }
        }
        Ok(changed)
    }
}

/// How bright a line is that ran this often, while others ran up to `most` times. Lines in
/// the innermost loop run a million times as often, so it goes by the number of digits.
fn heat(times: u32, most: u32) -> f32 {
    let share = f64::from(times).ln_1p() / f64::from(most.max(1)).ln_1p();
    0.45 + 0.55 * share as f32
}

struct Shared(Entity<Glowing>);

impl Global for Shared {}

pub fn share(glowing: &Entity<Glowing>, cx: &mut App) {
    cx.set_global(Shared(glowing.clone()));
}

/// Puts an editor into this, so that its lines glow while they run.
pub fn around(
    view: AnyElement,
    editor: &Entity<EditorState>,
    path: Option<PathBuf>,
    cx: &App,
) -> AnyElement {
    let glowing = cx.try_global::<Shared>().map(|shared| shared.0.clone());
    let Some((glowing, path)) = glowing.zip(path) else {
        return view;
    };
    if glowing.read(cx).source(&path).is_none() {
        return view;
    }
    let layer = {
        let (editor, glowing, path) = (editor.clone(), glowing.clone(), path.clone());
        canvas(
            |_, _, _| {},
            move |frame, (), window, cx| {
                let glowing = glowing.read(cx);
                if let Some(source) = glowing.source(&path) {
                    window.with_content_mask(Some(ContentMask { bounds: frame }), |window| {
                        paint(source, editor.read(cx), frame, window, cx);
                    });
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    };
    let counted = glowing.clone();
    let view = beside::around(view, editor, move |rows, cx| {
        let look = look(cx);
        let Some(source) = counted.read(cx).source(&path) else {
            return Vec::new();
        };
        let shown = source
            .lines
            .range(rows.start as u32 + 1..rows.end as u32 + 1);
        let shown = shown.filter_map(|(line, built)| {
            let glow = source.glows.get(built).filter(|glow| glow.count > 0)?;
            let color = match glow.level > 0. {
                true => c(look.accent).opacity(0.55 + 0.45 * glow.level),
                false => c(look.hint),
            };
            let words = format!("{}×", short(glow.count.into()));
            Some((*line as usize - 1, words, color))
        });
        shown.collect()
    });
    div()
        .relative()
        .size_full()
        .child(view)
        .child(layer)
        .child(render_speeds(&glowing, cx))
        .into_any_element()
}

fn paint(
    source: &Source,
    editor: &EditorState,
    frame: Bounds<Pixels>,
    window: &mut Window,
    cx: &App,
) {
    let Some(rows) = editor.visible_row_range() else {
        return;
    };
    let (look, zoom) = (look(cx), zoom(cx));
    let shown = source
        .lines
        .range(rows.start as u32 + 1..rows.end as u32 + 1);
    for (line, built) in shown {
        let Some(glow) = source.glows.get(built).filter(|glow| glow.level > 0.) else {
            continue;
        };
        let Some(place) = editor.row_bounds(*line as usize - 1) else {
            continue;
        };
        let color = c(if glow.is_here { look.warn } else { look.accent });
        let left = place.left().max(frame.left());
        let light = Bounds::new(
            point(left, place.top()),
            size((frame.right() - left) * 0.75, place.size.height),
        );
        let from = linear_color_stop(color.opacity(0.36 * glow.level), 0.);
        let to = linear_color_stop(color.opacity(0.), 1.);
        window.paint_quad(fill(light, linear_gradient(90., from, to)));
        let bar = Bounds::new(light.origin, size(px(3. * zoom), place.size.height));
        window.paint_quad(fill(bar, color.opacity(glow.level)));
    }
}

/// How fast the program goes, and where it is.
fn render_speeds(glowing: &Entity<Glowing>, cx: &App) -> Div {
    let look = look(cx);
    let read = glowing.read(cx);
    let button = |id: &'static str, sign: &str, words: &'static str, pace: Pace| {
        let is_chosen = read.pace == pace;
        let (color, hover) = match is_chosen {
            true => (look.accent, c(look.accent).opacity(0.2)),
            false => (look.muted, c(look.hover)),
        };
        let glowing = glowing.clone();
        row()
            .id(id)
            .justify_center()
            .size(u(26.))
            .rounded(u(8.))
            .when(is_chosen, |it| it.bg(c(look.accent).opacity(0.16)))
            .hover(move |style| style.bg(hover))
            .role(Role::Button)
            .aria_label(words)
            .tooltip(hint(words))
            .child(icon(sign, 14., color))
            .on_click(move |_, _, cx| glowing.update(cx, |it, cx| it.set_pace(pace, cx)))
    };
    let here = read.running.as_ref().and_then(|running| {
        let (file, built) = running.here?;
        let source = &running.sources[file];
        let line = source.lines.iter().find(|(_, was)| **was == built)?.0;
        Some((source.path.clone(), *line))
    });
    let here = here.map(|(path, line)| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let words = format!("{name}:{line}");
        let hover = c(look.hover);
        let glowing = glowing.clone();
        row()
            .id("glow-here")
            .h(u(26.))
            .px(u(8.))
            .rounded(u(8.))
            .hover(move |style| style.bg(hover))
            .role(Role::Button)
            .aria_label(words.clone())
            .tooltip(hint(t("Go to where the program is")))
            .child(text(words, 12., look.warn))
            .on_click(move |_, _, cx| {
                let path = path.clone();
                glowing.update(cx, |_, cx| cx.emit(GlowEvent::Open(path, line)));
            })
    });
    row()
        .absolute()
        .top(u(10.))
        .right(u(96.))
        .occlude()
        .gap(u(2.))
        .p(u(3.))
        .rounded(u(11.))
        .border_1()
        .border_color(c(look.line))
        .bg(look.floating())
        .shadow_md()
        .children(here)
        .child(button("glow-hold", "pause", t("Hold"), Pace::Held))
        .child(button("glow-very-slow", "snail", t("Very slow"), VERY_SLOW))
        .child(button("glow-slow", "footprints", t("Slow"), SLOW))
        .child(button("glow-full", "zap", t("Full speed"), Pace::Full))
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    #[test]
    fn what_runs_more_often_is_brighter() {
        assert!((heat(1_000_000, 1_000_000) - 1.).abs() < 1e-6);
        assert!((heat(1, 1) - 1.).abs() < 1e-6);
        let (once, often) = (heat(1, 1_000_000), heat(1000, 1_000_000));
        assert!(0.45 < once && once < often && often < 0.9);
    }
}
