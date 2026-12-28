//! What a program that isn't a notebook draws with `plot.h`, `picture.h` and `sound.h`.
//! It writes everything into a file, which is read here while the program runs.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use crate::charts::{self, Chart};
use crate::file::Output;
use crate::media::{Picture, Sound};
use crate::recorder::{Drawn, Media, Recorder};
use crate::run::{Word, Words};

/// What is linked into the program, see `Options::drawings`.
pub const SOURCE: &str = concat!(include_str!("alone.c"), include_str!("drawings.c"));

/// The variable with the file.
pub const VARIABLE: &str = "CLOVER_DRAWINGS";

/// How often to look for more.
const PAUSE: Duration = Duration::from_millis(100);

#[derive(Debug, PartialEq)]
pub enum Event {
    /// All charts until now. The last one can still grow.
    Charts(Vec<Chart>),
    Picture(Picture),
    Sound(Sound),
    /// A mistake in what it draws. Nothing after it is read.
    Refused(String),
}

/// Reads until the program has ended, or until nobody wants to know anymore.
pub struct Reading {
    has_ended: Arc<AtomicBool>,
}

/// Makes an empty file for one run.
pub fn prepare() -> io::Result<PathBuf> {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    let name = format!("clover-drawings-{}-{count}", std::process::id());
    let path = std::env::temp_dir().join(name);
    // Something that has this name isn't from this run of the app.
    let _ = fs::remove_file(&path);
    File::create_new(&path)?;
    Ok(path)
}

fn all_charts(drawn: &Drawn) -> Vec<Chart> {
    let mut output = Output::default();
    if let serde_json::Value::Array(series) = charts::lines_to_value(&drawn.series) {
        output.series = series;
    }
    let mut charts = charts::read(&output);
    charts.extend(drawn.charts.iter().cloned());
    charts
}

struct Reader {
    file: File,
    words: Words,
    recorder: Recorder,
    is_refused: bool,
    on_event: Box<dyn Fn(Event) + Send>,
}

impl Reader {
    /// Reads what is new.
    fn go_on(&mut self) {
        let mut bytes = Vec::new();
        if self.is_refused
            || !self
                .file
                .read_to_end(&mut bytes)
                .is_ok_and(|count| count > 0)
        {
            return;
        }
        let mut has_charts = false;
        for word in self.words.read(&bytes) {
            let Word::Drawing(what, message) = word else {
                continue;
            };
            match self.recorder.read(what, &message) {
                Ok(None) => has_charts = true,
                Ok(Some(Media::Picture(picture))) => (self.on_event)(Event::Picture(picture)),
                Ok(Some(Media::Sound(sound))) => (self.on_event)(Event::Sound(sound)),
                Err(problem) => {
                    self.is_refused = true;
                    (self.on_event)(Event::Refused(problem));
                    break;
                }
            }
        }
        if has_charts {
            (self.on_event)(Event::Charts(all_charts(self.recorder.so_far())));
        }
    }
}

impl Reading {
    /// `on_event` is called from another thread. The file is removed at the end.
    pub fn start(path: &Path, on_event: impl Fn(Event) + Send + 'static) -> io::Result<Self> {
        let mut reader = Reader {
            file: File::open(path)?,
            words: Words::default(),
            recorder: Recorder::default(),
            is_refused: false,
            on_event: Box::new(on_event),
        };
        let has_ended = Arc::new(AtomicBool::new(false));
        let (ended, path) = (has_ended.clone(), path.to_owned());
        thread::spawn(move || {
            loop {
                // Asked before the file is read, so that nothing is missed.
                let is_last = ended.load(Ordering::Acquire);
                reader.go_on();
                if is_last {
                    break;
                }
                thread::sleep(PAUSE);
            }
            drop(reader);
            let _ = fs::remove_file(path);
        });
        Ok(Self { has_ended })
    }

    /// Nothing more is written.
    pub fn end(&self) {
        self.has_ended.store(true, Ordering::Release);
    }
}

impl Drop for Reading {
    fn drop(&mut self) {
        self.end();
    }
}
