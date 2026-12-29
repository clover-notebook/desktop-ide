//! Pictures and sounds that a program shows, as ordinary PNG and WAV files.

use std::fmt;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use clover_words::t;
use serde_json::{Value, json};

use crate::file::Output;

/// In one cell.
pub const MOST_PICTURES: usize = 24;
pub const MOST_SOUNDS: usize = 24;
/// Pixels on one side of a picture.
pub const LONGEST_SIDE: u32 = 4096;
/// Bytes of all files in one run.
pub const MOST_PICTURE_BYTES: usize = 32 * 1024 * 1024;
pub const MOST_SOUND_BYTES: usize = 64 * 1024 * 1024;
/// So much of a notebook file can be pictures, which it has as text.
pub const MOST_SAVED: usize = 2 * 1024 * 1024;

#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub png: Vec<u8>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Sound {
    pub title: String,
    pub channels: u16,
    pub rate: u32,
    /// Those of all channels in turn.
    pub samples: Vec<i16>,
}

impl fmt::Debug for Picture {
    fn fmt(&self, out: &mut fmt::Formatter) -> fmt::Result {
        write!(out, "{} {}×{}", self.title, self.width, self.height)
    }
}

impl fmt::Debug for Sound {
    fn fmt(&self, out: &mut fmt::Formatter) -> fmt::Result {
        write!(out, "{} {} s", self.title, self.seconds())
    }
}

impl Picture {
    pub fn to_value(&self) -> Value {
        json!({
            "title": self.title,
            "width": self.width,
            "height": self.height,
            "png": BASE64_STANDARD.encode(&self.png),
        })
    }

    fn from_value(value: &Value) -> Option<Self> {
        let side = |key: &str| {
            let side = u32::try_from(value[key].as_u64()?).ok()?;
            (1..=LONGEST_SIDE).contains(&side).then_some(side)
        };
        let png = BASE64_STANDARD.decode(value["png"].as_str()?).ok()?;
        let (width, height) = (side("width")?, side("height")?);
        // A small file can claim to be a huge picture.
        let reader = png::Decoder::new(std::io::Cursor::new(&png));
        let reader = reader.read_info().ok()?;
        (reader.info().size() == (width, height)).then_some(())?;
        Some(Self {
            title: value["title"].as_str()?.to_owned(),
            width,
            height,
            png,
        })
    }
}

/// The pictures of an output. What can't be read is left out.
pub fn read(output: &Output) -> Vec<Picture> {
    let pictures = output.pictures.as_ref().and_then(Value::as_array);
    let pictures = pictures.into_iter().flatten().take(MOST_PICTURES);
    pictures.filter_map(Picture::from_value).collect()
}

/// A tiny picture, such as pixel art, with every pixel as a square that can be seen.
/// Scaling it on the screen would blur it.
pub fn enlarged(picture: &Picture, width: u32) -> Option<Vec<u8>> {
    let times = (width / picture.width).max(1);
    let mut decoder = png::Decoder::new(std::io::Cursor::new(&picture.png));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut pixels).ok()?;
    let channels = info.color_type.samples();
    let mut large = Vec::new();
    for row in pixels[..info.buffer_size()].chunks(info.line_size) {
        let pixels = row.chunks(channels);
        let row: Vec<u8> = pixels.flat_map(|one| one.repeat(times as usize)).collect();
        large.extend(row.repeat(times as usize));
    }
    let (width, height) = (picture.width * times, picture.height * times);
    encode_png(&large, width, height, u8::try_from(channels).ok()?).ok()
}

/// Pixels with 1 (gray), 2 (gray and alpha), 3 (RGB) or 4 (RGBA) values each.
pub fn encode_png(pixels: &[u8], width: u32, height: u32, channels: u8) -> Result<Vec<u8>, String> {
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, width, height);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_color(match channels {
        1 => png::ColorType::Grayscale,
        2 => png::ColorType::GrayscaleAlpha,
        3 => png::ColorType::Rgb,
        _ => png::ColorType::Rgba,
    });
    let written = encoder.write_header().and_then(|mut writer| {
        writer.write_image_data(pixels)?;
        writer.finish()
    });
    written.map_err(|error| t!("The picture can't be made: {error}.", error))?;
    Ok(file)
}

impl Sound {
    /// Samples that belong to the same moment.
    pub fn frames(&self) -> usize {
        self.samples.len() / usize::from(self.channels)
    }

    pub fn seconds(&self) -> f64 {
        self.frames() as f64 / f64::from(self.rate)
    }

    pub fn wav(&self) -> Vec<u8> {
        let length = u32::try_from(self.samples.len() * 2).unwrap_or(u32::MAX);
        let frame = self.channels * 2;
        let mut file = Vec::with_capacity(44 + self.samples.len() * 2);
        file.extend(b"RIFF");
        file.extend((length + 36).to_le_bytes());
        file.extend(b"WAVEfmt ");
        file.extend(16u32.to_le_bytes());
        file.extend(1u16.to_le_bytes());
        file.extend(self.channels.to_le_bytes());
        file.extend(self.rate.to_le_bytes());
        file.extend((self.rate * u32::from(frame)).to_le_bytes());
        file.extend(frame.to_le_bytes());
        file.extend(16u16.to_le_bytes());
        file.extend(b"data");
        file.extend(length.to_le_bytes());
        file.extend(self.samples.iter().flat_map(|sample| sample.to_le_bytes()));
        file
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_survive_a_file() {
        let pixels = [255, 0, 0, 0, 255, 0];
        let picture = Picture {
            title: "Two".into(),
            width: 2,
            height: 1,
            png: encode_png(&pixels, 2, 1, 3).unwrap(),
        };
        let mut lying = picture.to_value();
        lying["width"] = json!(4000);
        let output = Output {
            pictures: Some(json!([picture.to_value(), lying, { "png": "AAAA" }, 5])),
            ..Output::default()
        };
        assert_eq!(read(&output), [picture]);
    }

    #[test]
    fn enlarges_pixel_art() {
        let picture = Picture {
            title: String::new(),
            width: 2,
            height: 1,
            png: encode_png(&[1, 2], 2, 1, 1).unwrap(),
        };
        let wanted = encode_png(&[1, 1, 2, 2, 1, 1, 2, 2], 4, 2, 1).unwrap();
        assert_eq!(enlarged(&picture, 5), Some(wanted));
    }

    #[test]
    fn a_sound_is_a_wav_file() {
        let sound = Sound {
            title: String::new(),
            channels: 2,
            rate: 8000,
            samples: vec![0, 1, -1, 32767],
        };
        let wav = sound.wav();
        assert_eq!(wav.len(), 52);
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(wav[4..8], 44u32.to_le_bytes());
        assert_eq!(wav[28..32], 32000u32.to_le_bytes());
        assert_eq!(wav[44..], [0, 0, 1, 0, 255, 255, 255, 127]);
        assert!((sound.seconds() - 0.00025).abs() < 1e-9);
    }
}
