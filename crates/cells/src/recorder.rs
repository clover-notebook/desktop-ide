//! Collects what the functions of `plot.h`, `picture.h` and `sound.h` send. They are
//! in `drawings.c`, and the limits are those of the web IDE.

use crate::charts::{
    Chart, Data, MOST_BINS, MOST_CHARTS, MOST_HEAT, MOST_LABELS, MOST_POINTS, MOST_SERIES, Named,
    Titles,
};
use crate::media::{self, Picture, Sound, encode_png};
use clover_words::{msg, t};

/// Longer names are cut, in bytes.
const LONGEST_NAME: usize = 128;
const LONGEST_TITLE: usize = 512;

/// What was drawn since the last time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawn {
    /// Points outside of any chart, as in the first notebooks.
    pub series: Vec<Named<(f64, f64)>>,
    pub charts: Vec<Chart>,
}

#[derive(Debug, PartialEq)]
pub enum Media {
    Picture(Picture),
    Sound(Sound),
}

#[derive(Default)]
pub struct Recorder {
    drawn: Drawn,
    /// More data goes to the last chart.
    goes_on: bool,
    /// A chart gets its kind from its first data.
    started: Option<Titles>,
    bins: Option<usize>,
    points: usize,
    heat: usize,
    pictures: usize,
    picture_bytes: usize,
    sounds: usize,
    sound_bytes: usize,
}

/// Reads the parts of a message, in the order in which `drawings.c` writes them.
struct Parts<'a>(&'a [u8]);

impl<'a> Parts<'a> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N], String> {
        let (part, rest) = self.0.split_first_chunk().ok_or(t(DAMAGED))?;
        self.0 = rest;
        Ok(*part)
    }

    fn number(&mut self) -> Result<f64, String> {
        self.take().map(f64::from_le_bytes)
    }

    fn whole(&mut self) -> Result<i32, String> {
        self.take().map(i32::from_le_bytes)
    }

    fn text(&mut self, most: usize) -> Result<String, String> {
        let end = self
            .0
            .iter()
            .position(|&byte| byte == 0)
            .ok_or(t(DAMAGED))?;
        let (text, rest) = self.0.split_at(end);
        self.0 = &rest[1..];
        let text = String::from_utf8_lossy(text);
        Ok(text[..text.floor_char_boundary(most)].to_owned())
    }

    fn name(&mut self, otherwise: &str) -> Result<String, String> {
        let name = self.text(LONGEST_NAME)?;
        Ok(if name.is_empty() {
            otherwise.to_owned()
        } else {
            name
        })
    }

    fn rest(&self) -> &'a [u8] {
        self.0
    }
}

const DAMAGED: &str = msg("The program sent a drawing that can't be read.");

impl Recorder {
    /// Everything that was drawn until now. What comes next starts anew, but counts
    /// toward the same limits.
    pub fn take(&mut self) -> Drawn {
        self.goes_on = false;
        self.started = None;
        self.bins = None;
        self.pictures = 0;
        self.sounds = 0;
        std::mem::take(&mut self.drawn)
    }

    /// The same without an end: the last chart can still grow.
    pub fn so_far(&self) -> &Drawn {
        &self.drawn
    }

    /// An error is a mistake of the program, in words for the person who wrote it.
    pub fn read(&mut self, what: char, message: &[u8]) -> Result<Option<Media>, String> {
        let mut parts = Parts(message);
        match what {
            'H' => {
                let mut title = || {
                    let text = parts.text(LONGEST_TITLE)?;
                    Ok::<_, String>(Some(text).filter(|text| !text.is_empty()))
                };
                self.started = Some(Titles {
                    title: title()?,
                    x: title()?,
                    y: title()?,
                });
                self.goes_on = false;
                self.bins = None;
            }
            'P' => {
                let point = (parts.number()?, parts.number()?);
                if point.0.is_finite() && point.1.is_finite() {
                    self.point(parts.name("Series")?, point)?;
                }
            }
            'B' => {
                let value = parts.number()?;
                let (name, label) = (parts.name("Series")?, parts.text(LONGEST_NAME)?);
                if value.is_finite() {
                    self.bar(name, label, value)?;
                }
            }
            'S' => {
                let value = parts.number()?;
                if value.is_finite() {
                    self.sample(parts.name("Series")?, value)?;
                }
            }
            'N' => {
                let count = usize::try_from(parts.whole()?).ok();
                let count = count.filter(|&count| count <= MOST_BINS);
                let count =
                    count.ok_or(t("Choose 1 to 200 histogram bins, or 0 for automatic."))?;
                self.bins = Some(count).filter(|&count| count > 0);
                if self.goes_on
                    && let Some(Chart {
                        data: Data::Histogram { bins, .. },
                        ..
                    }) = self.drawn.charts.last_mut()
                {
                    *bins = self.bins;
                }
            }
            'M' => self.heatmap(&mut parts)?,
            'I' => return self.picture(&mut parts).map(Media::Picture).map(Some),
            'A' => return self.sound(&mut parts).map(Media::Sound).map(Some),
            _ => {}
        }
        Ok(None)
    }

    fn count(&mut self) -> Result<(), String> {
        self.points += 1;
        if self.points > MOST_POINTS {
            return Err(t("Plot limit reached (20,000 points per run).").into());
        }
        Ok(())
    }

    /// The data of the current chart, or of a new one if that is of another kind.
    fn chart(&mut self, fits: fn(&Data) -> bool, empty: Data) -> Result<&mut Data, String> {
        let last = self.drawn.charts.last();
        let is_same = self.goes_on && last.is_some_and(|chart| fits(&chart.data));
        if self.started.is_some() || !is_same {
            self.add(empty)?;
        }
        Ok(&mut self.drawn.charts.last_mut().ok_or(t(DAMAGED))?.data)
    }

    fn add(&mut self, data: Data) -> Result<(), String> {
        if self.drawn.charts.len() >= MOST_CHARTS {
            return Err(t("A cell can show up to 16 charts.").into());
        }
        let titles = self.started.take().unwrap_or_default();
        self.drawn.charts.push(Chart { titles, data });
        self.goes_on = true;
        Ok(())
    }

    fn point(&mut self, name: String, point: (f64, f64)) -> Result<(), String> {
        self.count()?;
        let last = self.drawn.charts.last();
        let is_line = self.goes_on && last.is_some_and(|last| matches!(last.data, Data::Lines(_)));
        let series = if self.started.is_none() && !is_line {
            &mut self.drawn.series
        } else {
            let fits = |data: &Data| matches!(data, Data::Lines(_));
            match self.chart(fits, Data::Lines(Vec::new()))? {
                Data::Lines(series) => series,
                _ => return Err(t(DAMAGED).into()),
            }
        };
        named(series, name, Vec::new)?.push(point);
        Ok(())
    }

    fn bar(&mut self, name: String, label: String, value: f64) -> Result<(), String> {
        self.count()?;
        let fits = |data: &Data| matches!(data, Data::Bars { .. });
        let empty = Data::Bars {
            labels: Vec::new(),
            series: Vec::new(),
        };
        let Data::Bars { labels, series } = self.chart(fits, empty)? else {
            return Err(t(DAMAGED).into());
        };
        named(series, name.clone(), || vec![None; labels.len()])?;
        let index = labels.iter().position(|known| *known == label);
        let index = match index {
            Some(index) => index,
            None if labels.len() >= MOST_LABELS => {
                return Err(t("A bar chart can contain up to 200 labels.").into());
            }
            None => {
                labels.push(label);
                series.iter_mut().for_each(|one| one.values.push(None));
                labels.len() - 1
            }
        };
        named(series, name, Vec::new)?[index] = Some(value);
        Ok(())
    }

    fn sample(&mut self, name: String, value: f64) -> Result<(), String> {
        self.count()?;
        let fits = |data: &Data| matches!(data, Data::Histogram { .. });
        let empty = Data::Histogram {
            bins: self.bins,
            series: Vec::new(),
        };
        let Data::Histogram { series, .. } = self.chart(fits, empty)? else {
            return Err(t(DAMAGED).into());
        };
        named(series, name, Vec::new)?.push(value);
        Ok(())
    }

    fn heatmap(&mut self, parts: &mut Parts) -> Result<(), String> {
        let (rows, columns) = (parts.whole()?, parts.whole()?);
        let name = parts.name("Heatmap")?;
        let size = usize::try_from(rows)
            .ok()
            .zip(usize::try_from(columns).ok());
        let size = size.and_then(|(rows, columns)| Some((rows.checked_mul(columns)?, columns)));
        let size = size.filter(|(count, _)| (1..=MOST_HEAT).contains(count));
        let (count, columns) = size.ok_or(t(
            "plot_heatmap needs at least one row and column, and up to 65,536 values.",
        ))?;
        self.heat += count;
        if self.heat > MOST_HEAT {
            return Err(t("Heatmap limit reached (65,536 values per run).").into());
        }
        let values = parts.rest().as_chunks().0;
        if values.len() != count {
            return Err(t("plot_heatmap needs a pointer to its double values.").into());
        }
        // Six digits are more than colors can show, and keep notebooks small.
        let short = |value: f64| format!("{value:.5e}").parse().ok();
        let values = values.iter().map(|bytes| f64::from_le_bytes(*bytes));
        let values = values.map(|value| Some(value).filter(|value| value.is_finite()));
        self.add(Data::Heatmap {
            name,
            columns,
            values: values.map(|value| value.and_then(short)).collect(),
        })
    }

    fn picture(&mut self, parts: &mut Parts) -> Result<Picture, String> {
        let side = |side: i32| {
            let side = u32::try_from(side).ok();
            side.filter(|side| (1..=media::LONGEST_SIDE).contains(side))
        };
        let (width, height, channels) = (parts.whole()?, parts.whole()?, parts.whole()?);
        let title = parts.text(LONGEST_TITLE)?;
        let (Some(width), Some(height)) = (side(width), side(height)) else {
            return Err(t("show_picture needs a size from 1 to 4,096 pixels.").into());
        };
        let channels = u8::try_from(channels).ok();
        let channels = channels.filter(|channels| (1..=4).contains(channels));
        let channels = channels.ok_or(t("show_picture needs 1, 2, 3 or 4 channels."))?;
        let pixels = parts.rest();
        if pixels.len() != (width * height * u32::from(channels)) as usize {
            return Err(no_data("show_picture"));
        }
        self.pictures += 1;
        if self.pictures > media::MOST_PICTURES {
            return Err(
                t("A cell can show up to 24 pictures. Use raylib or SDL for animations.").into(),
            );
        }
        let png = encode_png(pixels, width, height, channels)?;
        self.picture_bytes += png.len();
        if self.picture_bytes > media::MOST_PICTURE_BYTES {
            return Err(t("The pictures of one run can take up to 32 MiB.").into());
        }
        Ok(Picture {
            title,
            width,
            height,
            png,
        })
    }

    fn sound(&mut self, parts: &mut Parts) -> Result<Sound, String> {
        let (frames, channels, rate) = (parts.whole()?, parts.whole()?, parts.whole()?);
        let title = parts.text(LONGEST_TITLE)?;
        let channels = u16::try_from(channels).ok();
        let channels = channels.filter(|channels| (1..=2).contains(channels));
        let channels = channels.ok_or(t("play_sound needs 1 or 2 channels."))?;
        let rate = u32::try_from(rate).ok();
        let rate = rate.filter(|rate| (3000..=192_000).contains(rate));
        let rate = rate.ok_or(t("play_sound needs a rate from 3,000 to 192,000."))?;
        let count = usize::try_from(frames).unwrap_or(0) * usize::from(channels);
        if count == 0 {
            return Err(t("play_sound needs at least one frame.").into());
        }
        self.sounds += 1;
        if self.sounds > media::MOST_SOUNDS {
            return Err(t("A cell can add up to 24 sounds.").into());
        }
        self.sound_bytes = self.sound_bytes.saturating_add(count.saturating_mul(2));
        if self.sound_bytes > media::MOST_SOUND_BYTES {
            return Err(t("The sounds of one run can take up to 64 MiB.").into());
        }
        let samples = parts.rest().as_chunks().0;
        if samples.len() != count {
            return Err(no_data("play_sound"));
        }
        #[allow(clippy::cast_possible_truncation)] // NaN becomes silence.
        let short =
            |bytes: &[u8; 4]| (f32::from_le_bytes(*bytes).clamp(-1., 1.) * 32767.).round() as i16;
        Ok(Sound {
            title,
            channels,
            rate,
            samples: samples.iter().map(short).collect(),
        })
    }
}

fn no_data(function: &str) -> String {
    t!(
        "{function} does not point to enough data. Check the pointer and the sizes.",
        function
    )
}

/// The values under this name.
fn named<T>(
    series: &mut Vec<Named<T>>,
    name: String,
    values: impl FnOnce() -> Vec<T>,
) -> Result<&mut Vec<T>, String> {
    let index = series.iter().position(|one| one.name == name);
    let index = match index {
        Some(index) => index,
        None if series.len() >= MOST_SERIES => {
            return Err(t("A plot can contain up to 16 series.").into());
        }
        None => {
            let values = values();
            series.push(Named { name, values });
            series.len() - 1
        }
    };
    Ok(&mut series[index].values)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(numbers: &[f64], texts: &[&str]) -> Vec<u8> {
        let numbers = numbers.iter().flat_map(|number| number.to_le_bytes());
        let texts = texts
            .iter()
            .flat_map(|text| [text.as_bytes(), b"\0"].concat());
        numbers.chain(texts).collect()
    }

    fn whole(numbers: &[i32], text: &str, rest: &[u8]) -> Vec<u8> {
        let numbers = numbers.iter().flat_map(|number| number.to_le_bytes());
        let text = text.bytes().chain([0]);
        numbers.chain(text).chain(rest.iter().copied()).collect()
    }

    #[test]
    fn puts_data_where_it_belongs() {
        let mut recorder = Recorder::default();
        let mut tell = |what, message: Vec<u8>| recorder.read(what, &message).unwrap();
        tell('P', message(&[0., 1.], &["loose"]));
        tell('P', message(&[f64::NAN, 1.], &["loose"]));
        tell('H', message(&[], &["Title", "", "y"]));
        tell('P', message(&[1., 2.], &[""]));
        tell('B', message(&[3.], &["bars", "a"]));
        tell('B', message(&[4.], &["others", "b"]));
        tell('N', 7i32.to_le_bytes().into());
        tell('S', message(&[5.], &["s"]));
        tell(
            'M',
            whole(&[1, 2], "h", &message(&[1.234_567_89, f64::INFINITY], &[])),
        );
        let drawn = recorder.take();
        assert_eq!(drawn.series[0].values, [(0., 1.)]);
        assert_eq!(drawn.charts.len(), 4);
        assert_eq!(drawn.charts[0].titles.title.as_deref(), Some("Title"));
        assert_eq!(drawn.charts[0].titles.x, None);
        assert_eq!(drawn.charts[0].names(), ["Series"]);
        let Data::Bars { labels, series } = &drawn.charts[1].data else {
            panic!("{drawn:?}");
        };
        assert_eq!(labels, &["a", "b"]);
        assert_eq!(series[0].values, [Some(3.), None]);
        assert_eq!(series[1].values, [None, Some(4.)]);
        assert!(matches!(
            drawn.charts[2].data,
            Data::Histogram { bins: Some(7), .. }
        ));
        let Data::Heatmap { values, .. } = &drawn.charts[3].data else {
            panic!("{drawn:?}");
        };
        assert_eq!(values, &[Some(1.23457), None]);
        assert_eq!(recorder.take(), Drawn::default());
    }

    #[test]
    fn makes_pictures_and_sounds() {
        let mut recorder = Recorder::default();
        let picture = recorder.read('I', &whole(&[1, 1, 3], "One", &[1, 2, 3]));
        let Ok(Some(Media::Picture(picture))) = picture else {
            panic!("{picture:?}");
        };
        assert_eq!((picture.title.as_str(), picture.width), ("One", 1));
        let samples: Vec<_> = [1f32, -2., f32::NAN]
            .iter()
            .flat_map(|sample| sample.to_le_bytes())
            .collect();
        let sound = recorder.read('A', &whole(&[3, 1, 8000], "", &samples));
        let Ok(Some(Media::Sound(sound))) = sound else {
            panic!("{sound:?}");
        };
        assert_eq!(sound.samples, [32767, -32767, 0]);
    }

    #[test]
    fn says_what_is_wrong() {
        let wrong = |what, message: Vec<u8>, words: &str| {
            let said = Recorder::default().read(what, &message).unwrap_err();
            assert!(said.contains(words), "{said}");
        };
        wrong('I', whole(&[0, 1, 3], "", &[]), "size from 1");
        wrong('I', whole(&[5000, 1, 3], "", &[]), "size from 1");
        wrong('I', whole(&[1, 1, 5], "", &[]), "channels");
        wrong('I', whole(&[1, 1, 3], "", &[]), "enough data");
        wrong('A', whole(&[1, 3, 8000], "", &[]), "channels");
        wrong('A', whole(&[1, 1, 800], "", &[]), "rate");
        wrong('A', whole(&[-1, 1, 8000], "", &[]), "at least one");
        wrong('A', whole(&[i32::MAX, 2, 8000], "", &[]), "64 MiB");
        wrong('N', 201i32.to_le_bytes().into(), "200");
        wrong('N', (-1i32).to_le_bytes().into(), "200");
        wrong('M', whole(&[0, 1], "", &[]), "at least one row");
        wrong('M', whole(&[i32::MAX, i32::MAX], "", &[]), "65,536");
        wrong('M', whole(&[1, 1], "", &[]), "pointer");
        let mut recorder = Recorder::default();
        let point = message(&[1., 1.], &["s"]);
        for _ in 0..MOST_POINTS {
            recorder.read('P', &point).unwrap();
        }
        assert!(recorder.read('P', &point).unwrap_err().contains("20,000"));
        let mut recorder = Recorder::default();
        for index in 0..MOST_SERIES {
            let point = message(&[1., 1.], &[&index.to_string()]);
            recorder.read('P', &point).unwrap();
        }
        assert!(
            recorder
                .read('P', &point)
                .unwrap_err()
                .contains("16 series")
        );
    }

    #[test]
    fn cuts_long_names_between_letters() {
        let mut recorder = Recorder::default();
        let name = "é".repeat(100);
        let point = message(&[1., 1.], &[&format!("a{name}")]);
        recorder.read('P', &point).unwrap();
        assert_eq!(recorder.take().series[0].name.len(), 127);
    }
}
