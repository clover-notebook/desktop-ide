//! Picture files on the screen. GPUI would unpack any of them, and a small file can need
//! many gigabytes then. It also shows none that is wider or higher than the graphics card
//! takes, and keeps the first version of a file that a program writes again and again.

mod safe_svg;

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, Cursor, ErrorKind, Seek};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use gpui_kit::*;
use image::{DynamicImage, ImageDecoder, ImageReader, RgbaImage};

const MOST_BYTES: u64 = 128 * 1024 * 1024;
/// More than the largest photos of phones have.
const MOST_PIXELS: u64 = 150_000_000;
/// The longest side that every graphics card takes.
const LONGEST: u32 = 8192;
/// All pictures of one that moves are in memory at once, so of a larger one only the first
/// is shown.
const MOST_MOVING: u64 = 4_000_000;

pub use safe_svg::safe_svg;

type Loaded = Result<Arc<RenderImage>, ImageCacheError>;

/// A picture as it was at one time.
#[derive(Clone, Hash, PartialEq, Eq)]
pub enum Version {
    File(PathBuf, Option<SystemTime>, u64),
    /// Written into a text, after `data:image/`.
    Inside(SharedString),
}

impl Version {
    fn of(path: &Path) -> Self {
        let about = fs::metadata(path).ok();
        let changed = about.as_ref().and_then(|about| about.modified().ok());
        let length = about.map_or(0, |about| about.len());
        Self::File(path.to_owned(), changed, length)
    }
}

/// The version of each file that shows now.
#[derive(Default)]
struct Shown(HashMap<PathBuf, (Version, Arc<RenderImage>)>);

impl Global for Shown {}

/// Follows the file: once something wrote it again, the next drawing shows that.
pub fn file(path: PathBuf) -> ImageSource {
    ImageSource::from(move |window: &mut Window, cx: &mut App| {
        let version = Version::of(&path);
        let loaded = window.use_asset::<Loader>(&version, cx);
        let shown = &cx.default_global::<Shown>().0;
        let before = shown.get(&path).cloned();
        match (loaded, before) {
            (Some(Ok(picture)), before) => {
                if before.as_ref().is_none_or(|(before, _)| *before != version) {
                    let now = (version, picture.clone());
                    cx.default_global::<Shown>().0.insert(path.clone(), now);
                    if let Some((version, old)) = before {
                        cx.remove_asset::<Loader>(&version);
                        cx.drop_image(old, Some(window));
                    }
                }
                Some(Ok(picture))
            }
            // Until the new one is there.
            (None, Some((_, old))) => Some(Ok(old)),
            (loaded, _) => loaded,
        }
    })
}

/// A picture whose bytes are in its address.
pub fn inside(address: &str) -> ImageSource {
    let version = Version::Inside(address.to_owned().into());
    ImageSource::from(move |window: &mut Window, cx: &mut App| {
        window.use_asset::<Loader>(&version, cx)
    })
}

pub enum Loader {}

impl Asset for Loader {
    type Source = Version;
    type Output = Loaded;

    fn load(version: Version, cx: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        let renderer = cx.svg_renderer();
        async move {
            let bytes = match version {
                Version::File(path, ..) => read(&path)?,
                Version::Inside(address) => decoded(&address).ok_or_else(no_picture)?.1,
            };
            let format = match image::guess_format(&bytes) {
                Ok(format) => format_of(format).ok_or_else(no_picture)?,
                Err(_) => {
                    let svg = safe_svg(&bytes).ok_or_else(no_picture)?;
                    let picture = Image::from_bytes(ImageFormat::Svg, svg.into_bytes());
                    return Ok(picture.to_image_data(renderer)?);
                }
            };
            match checked(ImageReader::new(Cursor::new(&bytes)))? {
                Some(ready) => Ok(Arc::new(RenderImage::new(vec![image::Frame::new(ready)]))),
                None => Ok(Image::from_bytes(format, bytes).to_image_data(renderer)?),
            }
        }
    }
}

fn no_picture() -> ImageCacheError {
    ImageCacheError::Asset("not a picture that can be shown".into())
}

fn format_of(format: image::ImageFormat) -> Option<ImageFormat> {
    Some(match format {
        image::ImageFormat::Png => ImageFormat::Png,
        image::ImageFormat::Jpeg => ImageFormat::Jpeg,
        image::ImageFormat::Gif => ImageFormat::Gif,
        image::ImageFormat::WebP => ImageFormat::Webp,
        image::ImageFormat::Bmp => ImageFormat::Bmp,
        image::ImageFormat::Ico => ImageFormat::Ico,
        image::ImageFormat::Tiff => ImageFormat::Tiff,
        _ => return None,
    })
}

fn read(path: &Path) -> std::io::Result<Vec<u8>> {
    let about = fs::metadata(path)?;
    // Something that isn't a file, such as a pipe, could keep us waiting forever.
    if !about.is_file() || about.len() > MOST_BYTES {
        return Err(ErrorKind::InvalidInput.into());
    }
    fs::read(path)
}

/// `data:image/png;base64,…` as bytes.
fn decoded(address: &str) -> Option<(ImageFormat, Vec<u8>)> {
    let (kind, data) = address.strip_prefix("data:")?.split_once(',')?;
    let kind = kind.strip_suffix(";base64")?;
    let format = ImageFormat::from_mime_type(kind.split(';').next()?)?;
    Some((format, STANDARD.decode(data.trim()).ok()?))
}

/// A copy of its own if the picture is too large for a graphics card or to be moving, and
/// nothing if the usual way is fine. One with far too many pixels is an error, before any
/// of them is read.
fn checked<R: BufRead + Seek>(
    reader: ImageReader<R>,
) -> Result<Option<RgbaImage>, ImageCacheError> {
    let reader = reader.with_guessed_format()?;
    let Some(format) = reader.format() else {
        return Ok(None);
    };
    let mut decoder = reader.into_decoder()?;
    let (width, height) = decoder.dimensions();
    let pixels = u64::from(width) * u64::from(height);
    if pixels > MOST_PIXELS {
        return Err(ImageCacheError::Asset("too many pixels".into()));
    }
    let moves = matches!(format, image::ImageFormat::Gif | image::ImageFormat::WebP);
    if width.max(height) <= LONGEST && !(moves && pixels > MOST_MOVING) {
        return Ok(None);
    }
    decoder.set_limits(image::Limits::no_limits())?;
    let picture = DynamicImage::from_decoder(decoder)?;
    let picture = if width.max(height) > LONGEST {
        picture.thumbnail(LONGEST, LONGEST)
    } else {
        picture
    };
    let mut picture = picture.into_rgba8();
    // The order that the graphics card wants.
    for pixel in picture.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(Some(picture))
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        let picture = image::GrayImage::new(width, height);
        picture
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        bytes.into_inner()
    }

    fn check(bytes: Vec<u8>) -> Result<Option<RgbaImage>, ImageCacheError> {
        checked(ImageReader::new(Cursor::new(bytes)))
    }

    #[test]
    fn leaves_usual_pictures_alone() {
        assert!(check(png(300, 200)).unwrap().is_none());
        assert!(check(b"<svg></svg>".to_vec()).unwrap().is_none());
    }

    #[test]
    fn makes_long_pictures_fit_the_graphics_card() {
        let picture = check(png(20_000, 100)).unwrap().unwrap();
        assert_eq!(picture.dimensions(), (LONGEST, 41));
    }

    #[test]
    fn refuses_too_many_pixels_before_reading_them() {
        // The size stands at the start of the file, so the rest can stay small.
        let mut bytes = png(1, 1);
        bytes[16..20].copy_from_slice(&50_000_u32.to_be_bytes());
        bytes[20..24].copy_from_slice(&50_000_u32.to_be_bytes());
        let sum = crc(&bytes[12..29]);
        bytes[29..33].copy_from_slice(&sum.to_be_bytes());
        let answer = check(bytes);
        assert!(matches!(answer, Err(ImageCacheError::Asset(_))));
    }

    fn crc(bytes: &[u8]) -> u32 {
        !bytes.iter().fold(!0, |sum, byte| {
            (0..8).fold(sum ^ u32::from(*byte), |sum, _| {
                (sum >> 1) ^ (0xedb8_8320 * (sum & 1))
            })
        })
    }

    #[test]
    fn reads_pictures_inside_of_addresses() {
        let address = format!("data:image/png;base64,{}", STANDARD.encode(png(2, 2)));
        assert!(matches!(decoded(&address), Some((ImageFormat::Png, _))));
        assert!(decoded("data:image/png,abc").is_none());
        assert!(decoded("data:image/png;base64,%%").is_none());
    }
}
