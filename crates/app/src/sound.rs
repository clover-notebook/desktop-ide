//! Plays the sounds that programs make, one at a time.
//!
//! Each start opens the speaker that the system uses at that moment, on a thread of
//! its own: opening can take a while, and headphones come and go. The window only
//! reads and writes a few numbers, so a speaker that hangs can't hold it up.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use clover_cells::media::Sound;
use clover_words::{msg, t};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, FromSample, I24, SampleFormat, SizedSample, StreamConfig};
use gpui_kit::{App, Global};

/// How often a thread looks whether its sound is over.
const LOOK: Duration = Duration::from_millis(40);
/// The last part is still on its way to the speaker when all was read.
const REST: Duration = Duration::from_millis(250);
const NO_SPEAKER: &str = msg("no speaker or headphones are on. Connect some and press Play.");

/// A sound that is on, or was until its end.
pub struct Playing {
    sound: Arc<Sound>,
    /// The frame that comes next, as the bits of an `f64`.
    place: AtomicU64,
    stopped: AtomicBool,
    problem: Mutex<Option<String>>,
}

impl Playing {
    fn new(sound: Arc<Sound>, from: f64) -> Self {
        let place = from.clamp(0., 1.) * sound.frames() as f64;
        Self {
            sound,
            place: AtomicU64::new(place.to_bits()),
            stopped: AtomicBool::new(false),
            problem: Mutex::default(),
        }
    }

    /// Between 0 and 1.
    pub fn share(&self) -> f64 {
        let place = f64::from_bits(self.place.load(Ordering::Relaxed));
        (place / self.sound.frames() as f64).min(1.)
    }

    pub fn is_on(&self) -> bool {
        !self.stopped.load(Ordering::Acquire) && self.share() < 1.
    }

    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
    }

    /// Why nothing can be heard.
    pub fn problem(&self) -> Option<String> {
        let problem = self.problem.lock();
        problem.unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn move_to(&self, share: f64) {
        let place = share.clamp(0., 1.) * self.sound.frames() as f64;
        self.place.store(place.to_bits(), Ordering::Relaxed);
    }

    fn fail(&self, problem: &str) {
        let words = t!("The sound can't be played: {problem}", problem);
        *self.problem.lock().unwrap_or_else(PoisonError::into_inner) = Some(words);
        self.stop();
    }

    /// Writes what comes next for a speaker with this rate and number of channels.
    fn fill<T: SizedSample + FromSample<f32>>(&self, data: &mut [T], rate: u32, channels: usize) {
        let before = self.place.load(Ordering::Relaxed);
        let mut place = f64::from_bits(before);
        let step = f64::from(self.sound.rate) / f64::from(rate);
        let is_stopped = self.stopped.load(Ordering::Acquire);
        for frame in data.chunks_mut(channels) {
            for (channel, sample) in frame.iter_mut().enumerate() {
                let level = if is_stopped {
                    0.
                } else {
                    self.level(place, channel, channels)
                };
                *sample = T::from_sample(level);
            }
            place += step;
        }
        if !is_stopped {
            // Someone may have moved to another place meanwhile.
            let place = place.to_bits();
            let _ =
                self.place
                    .compare_exchange(before, place, Ordering::Relaxed, Ordering::Relaxed);
        }
    }

    /// Between two samples, a sound goes straight from one to the other.
    fn level(&self, place: f64, channel: usize, channels: usize) -> f32 {
        let own = usize::from(self.sound.channels);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Never negative.
        let (frame, share) = (place as usize, place.fract() as f32);
        let at = |frame: usize, channel: usize| {
            let sample = self.sound.samples.get(frame * own + channel);
            sample.map_or(0., |&sample| f32::from(sample) / 32768.)
        };
        let between = |channel| {
            let (now, next) = (at(frame, channel), at(frame + 1, channel));
            now + (next - now) * share
        };
        match (own, channels) {
            (1, _) if channel < 2 => between(0),
            (2, 1) => f32::midpoint(between(0), between(1)),
            // More speakers than two stay silent.
            _ if channel < own => between(channel),
            _ => 0.,
        }
    }
}

/// The sound that was started last, in the whole app.
#[derive(Default)]
struct Speaker(Option<Arc<Playing>>);

impl Global for Speaker {}

pub fn is_silent(cx: &App) -> bool {
    let last = cx.try_global::<Speaker>();
    !last.is_some_and(|last| last.0.as_ref().is_some_and(|last| last.is_on()))
}

/// Starts it at a place between 0 and 1. What played before ends.
pub fn play(sound: Arc<Sound>, from: f64, cx: &mut App) -> Arc<Playing> {
    let playing = Arc::new(Playing::new(sound, from));
    let speaker = cx.default_global::<Speaker>();
    if let Some(last) = speaker.0.replace(playing.clone()) {
        last.stop();
    }
    let ours = playing.clone();
    thread::spawn(move || {
        if let Err(problem) = play_until_end(&ours) {
            ours.fail(&problem);
        }
    });
    playing
}

fn words(error: cpal::Error) -> String {
    match error.kind() {
        cpal::ErrorKind::DeviceNotAvailable => t(NO_SPEAKER).to_owned(),
        _ => format!("{}.", error.to_string().trim_end_matches('.')),
    }
}

fn play_until_end(playing: &Arc<Playing>) -> Result<(), String> {
    let device = cpal::default_host().default_output_device();
    let device = device.ok_or(t(NO_SPEAKER))?;
    let config = device.default_output_config().map_err(words)?;
    let format = config.sample_format();
    let start = match format {
        SampleFormat::I8 => open::<i8>,
        SampleFormat::I16 => open::<i16>,
        SampleFormat::I24 => open::<I24>,
        SampleFormat::I32 => open::<i32>,
        SampleFormat::I64 => open::<i64>,
        SampleFormat::U8 => open::<u8>,
        SampleFormat::U16 => open::<u16>,
        SampleFormat::U32 => open::<u32>,
        SampleFormat::U64 => open::<u64>,
        SampleFormat::F32 => open::<f32>,
        SampleFormat::F64 => open::<f64>,
        _ => return Err(t!("the speaker wants {format} samples.", format)),
    };
    let stream = start(&device, config.into(), playing).map_err(words)?;
    stream.play().map_err(words)?;
    while playing.is_on() {
        thread::sleep(LOOK);
    }
    thread::sleep(REST);
    Ok(())
}

fn open<T: SizedSample + FromSample<f32>>(
    device: &Device,
    config: StreamConfig,
    playing: &Arc<Playing>,
) -> Result<cpal::Stream, cpal::Error> {
    let (ours, theirs) = (playing.clone(), playing.clone());
    let (rate, channels) = (config.sample_rate, usize::from(config.channels));
    device.build_output_stream(
        config,
        move |data: &mut [T], _| ours.fill(data, rate, channels),
        move |error| {
            use cpal::ErrorKind::{DeviceChanged, RealtimeDenied, Xrun};
            // After these it goes on.
            if !matches!(error.kind(), DeviceChanged | RealtimeDenied | Xrun) {
                theirs.fail(&words(error));
            }
        },
        None,
    )
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn playing(channels: u16, rate: u32, samples: &[i16]) -> Playing {
        let sound = Sound {
            title: String::new(),
            channels,
            rate,
            samples: samples.to_vec(),
        };
        Playing::new(Arc::new(sound), 0.)
    }

    #[test]
    fn fits_the_sound_to_the_speaker() {
        let one = playing(1, 100, &[0, 16384]);
        let mut data = [9f32; 6];
        one.fill(&mut data, 200, 2);
        assert_eq!(data, [0., 0., 0.25, 0.25, 0.5, 0.5]);
        assert!(one.is_on() && (one.share() - 0.75).abs() < 1e-9);
        one.fill(&mut data, 200, 2);
        assert_eq!(data, [0.25, 0.25, 0., 0., 0., 0.]);
        assert!(!one.is_on());

        let two = playing(2, 100, &[16384, 0]);
        let mut data = [9f32; 1];
        two.fill(&mut data, 100, 1);
        assert_eq!(data, [0.25]);
        let two = playing(2, 100, &[16384, -16384]);
        let mut data = [9f32; 4];
        two.fill(&mut data, 100, 4);
        assert_eq!(data, [0.5, -0.5, 0., 0.]);
    }

    #[test]
    fn a_stopped_sound_is_silent_and_stays_where_it_is() {
        let one = playing(1, 100, &[16384; 10]);
        one.move_to(0.5);
        one.stop();
        let mut data = [9f32; 3];
        one.fill(&mut data, 100, 1);
        assert_eq!(data, [0.; 3]);
        assert!((one.share() - 0.5).abs() < 1e-9);
    }
}
