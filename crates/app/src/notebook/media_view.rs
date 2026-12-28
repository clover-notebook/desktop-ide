//! Pictures and sounds in the output of a cell.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use clover_cells::media::{Picture, Sound, enlarged};
use clover_workspace::save;
use gpui_kit::{prelude::*, *};

use crate::ask::{failed, no_file_window};
use crate::look::{c, look, u};
use crate::sound::{self, Playing};
use crate::widgets::{column, hint, icon, icon_button, row, text};

/// Smaller pictures, such as pixel art, are shown this wide.
const SMALL: u32 = 128;
const ENLARGED: f32 = 192.;
/// How often the line of a sound moves on.
const STEP: Duration = Duration::from_millis(50);

/// Asks for a place and saves what `make` returns for it. The first name comes from a
/// title, which can have any letters.
pub(super) fn save_file<T: 'static>(
    title: &str,
    otherwise: &str,
    extension: &str,
    folder: &Path,
    make: impl FnOnce(&Path) -> Result<Vec<u8>, String> + Send + 'static,
    window: &mut Window,
    cx: &mut Context<T>,
) {
    let fits = |letter: char| letter.is_alphanumeric() || " _-".contains(letter);
    let name: String = title
        .chars()
        .map(|letter| if fits(letter) { letter } else { ' ' })
        .take(80)
        .collect();
    let words: Vec<_> = name.split_whitespace().collect();
    let name = if words.is_empty() {
        otherwise.to_owned()
    } else {
        words.join(" ")
    };
    let answer = cx.prompt_for_new_path(folder, Some(&format!("{name}.{extension}")));
    cx.spawn_in(window, async move |this, cx| {
        let path = match answer.await {
            Ok(Ok(Some(path))) => path,
            Ok(Err(error)) => {
                let _ = this.update_in(cx, |_, window, cx| no_file_window(&error, window, cx));
                return;
            }
            _ => return,
        };
        let work = cx.background_executor().spawn(async move {
            let bytes = make(&path)?;
            save::write(&path, &bytes).map_err(|error| format!("It wasn't saved: {error}."))
        });
        if let Err(problem) = work.await {
            let _ = this.update_in(cx, |_, window, cx| failed(problem, window, cx));
        }
    })
    .detach();
}

pub struct PictureView {
    picture: Arc<Picture>,
    shown: Arc<Image>,
    folder: Arc<Path>,
}

impl PictureView {
    pub fn new(picture: Picture, folder: Arc<Path>, cx: &mut Context<Self>) -> Self {
        let large = (picture.width.max(picture.height) < SMALL)
            // Twice as many, for screens with small pixels.
            .then(|| enlarged(&picture, ENLARGED as u32 * 2));
        let png = large.flatten().unwrap_or_else(|| picture.png.clone());
        // The window keeps pixels until it is told that nobody needs them.
        cx.on_release(|this, cx| this.shown.clone().remove_asset(cx))
            .detach();
        Self {
            picture: Arc::new(picture),
            shown: Arc::new(Image::from_bytes(ImageFormat::Png, png)),
            folder,
        }
    }
}

impl Render for PictureView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let Picture {
            title,
            width,
            height,
            ..
        } = &*self.picture;
        let words = if title.is_empty() { "Picture" } else { title };
        let save = icon_button("save-picture", "download", "Save as a file", cx).on_click(
            cx.listener(|this, _, window, cx| {
                let picture = this.picture.clone();
                let title = picture.title.clone();
                let make = move |_: &Path| Ok(picture.png.clone());
                save_file(&title, "picture", "png", &this.folder, make, window, cx);
            }),
        );
        let head = row()
            .gap(u(10.))
            .h(u(28.))
            .child(text(words.to_owned(), 12., look.soft).truncate())
            .child(text(format!("{width} × {height}"), 12., look.muted).flex_none())
            .child(div().flex_1())
            .child(save);
        let is_small = (*width).max(*height) < SMALL;
        #[allow(clippy::cast_precision_loss)] // Up to 4096.
        let (width, height) = (*width as f32, *height as f32);
        let shown = if is_small { ENLARGED } else { width };
        let picture = img(self.shown.clone())
            .w(u(shown))
            .max_w_full()
            .aspect_ratio(width / height)
            .object_fit(ObjectFit::Contain)
            .rounded(u(6.));
        column().w_full().gap(u(4.)).child(head).child(
            div()
                .id("picture")
                .role(Role::Image)
                .aria_label(words.to_owned())
                .child(picture),
        )
    }
}

pub struct SoundView {
    sound: Arc<Sound>,
    folder: Arc<Path>,
    playing: Option<Arc<Playing>>,
    /// Where it goes on, between 0 and 1.
    place: f64,
    line: Bounds<Pixels>,
    _moving: Task<()>,
}

impl SoundView {
    pub fn new(sound: Sound, folder: Arc<Path>, cx: &mut Context<Self>) -> Self {
        cx.on_release(|this, _| {
            if let Some(playing) = &this.playing {
                playing.stop();
            }
        })
        .detach();
        let mut this = Self {
            sound: Arc::new(sound),
            folder,
            playing: None,
            place: 0.,
            line: Bounds::default(),
            _moving: Task::ready(()),
        };
        // A new sound starts by itself, unless another one is on.
        if sound::is_silent(cx) {
            this.play(cx);
        }
        this
    }

    fn play(&mut self, cx: &mut Context<Self>) {
        if self.place >= 1. {
            self.place = 0.;
        }
        self.playing = Some(sound::play(self.sound.clone(), self.place, cx));
        self._moving = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(STEP).await;
                let goes_on = this.update(cx, |this, cx| {
                    cx.notify();
                    let playing = this.playing.as_ref();
                    playing.is_some_and(|playing| {
                        this.place = playing.share();
                        playing.is_on()
                    })
                });
                if !goes_on.unwrap_or(false) {
                    return;
                }
            }
        });
        cx.notify();
    }

    fn is_on(&self) -> bool {
        self.playing.as_ref().is_some_and(|playing| playing.is_on())
    }

    fn toggle(&mut self, cx: &mut Context<Self>) {
        match self.playing.as_ref().filter(|playing| playing.is_on()) {
            Some(playing) => {
                self.place = playing.share();
                playing.stop();
                cx.notify();
            }
            None => self.play(cx),
        }
    }

    fn move_to(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let share = (x - self.line.left()) / self.line.size.width.max(px(1.));
        self.place = f64::from(share).clamp(0., 1.);
        if let Some(playing) = &self.playing {
            playing.move_to(self.place);
        }
        cx.notify();
    }
}

/// Such as "1:05.2".
fn time(seconds: f64) -> String {
    let tenths = (seconds * 10.).floor();
    let minutes = (tenths / 600.).floor();
    format!("{minutes}:{:04.1}", (tenths - minutes * 600.) / 10.)
}

impl Render for SoundView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = look(cx).clone();
        let is_on = self.is_on();
        let title = if self.sound.title.is_empty() {
            "Sound"
        } else {
            &self.sound.title
        };
        let (sign, words) = if is_on {
            ("pause", "Pause")
        } else {
            ("play", "Play")
        };
        let hover = c(look.solid_hover);
        let button = row()
            .id("play")
            .role(Role::Button)
            .aria_label(format!("{words} {title}"))
            .tooltip(hint(words))
            .justify_center()
            .flex_none()
            .size(u(32.))
            .rounded_full()
            .bg(c(look.solid))
            .hover(move |style| style.bg(hover))
            .child(icon(sign, 15., look.on_solid))
            .on_click(cx.listener(|this, _, _, cx| this.toggle(cx)));
        let this = cx.entity();
        let measure = canvas(
            move |bounds, _, cx| this.update(cx, |this, _| this.line = bounds),
            |_, (), _, _| {},
        );
        #[allow(clippy::cast_possible_truncation)] // Between 0 and 1.
        let share = self.place as f32;
        let line = row()
            .id("line")
            .relative()
            .flex_1()
            .h(u(24.))
            .child(measure.absolute().size_full())
            .child(
                div()
                    .w_full()
                    .h(u(4.))
                    .rounded_full()
                    .bg(c(look.line))
                    .child(
                        div()
                            .h_full()
                            .rounded_full()
                            .w(relative(share))
                            .bg(c(look.accent)),
                    ),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.move_to(event.position.x, cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button == Some(MouseButton::Left) {
                    this.move_to(event.position.x, cx);
                }
            }));
        let seconds = self.sound.seconds();
        let times = format!("{} / {}", time(self.place * seconds), time(seconds));
        let save = icon_button("save-sound", "download", "Save as a file", cx).on_click(
            cx.listener(|this, _, window, cx| {
                let sound = this.sound.clone();
                let title = sound.title.clone();
                let make = move |_: &Path| Ok(sound.wav());
                save_file(&title, "sound", "wav", &this.folder, make, window, cx);
            }),
        );
        let problem = self.playing.as_ref().and_then(|playing| playing.problem());
        column()
            .w_full()
            .max_w(u(520.))
            .gap(u(4.))
            .child(text(title.to_owned(), 12., look.soft).truncate())
            .child(
                row()
                    .gap(u(12.))
                    .child(button)
                    .child(line)
                    .child(text(times, 11.5, look.muted).font(look.code_font.clone()))
                    .child(save),
            )
            .children(problem.map(|problem| text(problem, 12., look.bad)))
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    #[test]
    fn shows_short_times() {
        assert_eq!(super::time(0.), "0:00.0");
        assert_eq!(super::time(65.29), "1:05.2");
        assert_eq!(super::time(599.96), "9:59.9");
    }
}
