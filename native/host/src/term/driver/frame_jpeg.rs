//! Bounds and encoding shared by remote Browser and editor frames.

use std::io::Cursor;

use image::{DynamicImage, ExtendedColorType, ImageFormat, ImageReader};

pub(crate) const FRAME_BYTES_MAX: usize = 8 << 20;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct FrameOptions {
    pub quality: u8,
    pub max_width: u32,
    pub max_height: u32,
    pub max_bytes: usize,
}

impl Default for FrameOptions {
    fn default() -> Self {
        Self {
            quality: 90,
            max_width: 2560,
            max_height: 2560,
            max_bytes: FRAME_BYTES_MAX,
        }
    }
}

impl FrameOptions {
    pub(crate) fn bounded(quality: u64, width: u64, height: u64, bytes: u64) -> Self {
        Self {
            quality: quality.clamp(1, 100) as u8,
            max_width: width.clamp(1, 4096) as u32,
            max_height: height.clamp(1, 4096) as u32,
            max_bytes: bytes.clamp(1024, FRAME_BYTES_MAX as u64) as usize,
        }
    }
}

pub(crate) fn decode(bytes: &[u8]) -> Option<DynamicImage> {
    if bytes.len() > FRAME_BYTES_MAX {
        return None;
    }
    let mut reader = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Jpeg);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(96 << 20);
    reader.limits(limits);
    reader.decode().ok()
}

/// Return a bounded JPEG or skip it when even a reduced frame will not fit the budget.
pub(crate) fn encode(image: DynamicImage, options: FrameOptions) -> Option<Vec<u8>> {
    let resized = if image.width() > options.max_width || image.height() > options.max_height {
        image.resize(
            options.max_width,
            options.max_height,
            image::imageops::FilterType::Triangle,
        )
    } else {
        image
    };
    let mut rgb = resized.into_rgb8();
    let mut quality = options.quality;
    let mut output = Vec::new();
    for _ in 0..6 {
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut output, quality)
            .encode(
                rgb.as_raw(),
                rgb.width(),
                rgb.height(),
                ExtendedColorType::Rgb8,
            )
            .ok()?;
        if output.len() <= options.max_bytes {
            return Some(output);
        }
        output.clear();
        if quality > 35 {
            quality = quality.saturating_sub(20).max(35);
        } else {
            let (width, height) = ((rgb.width() * 2 / 3).max(1), (rgb.height() * 2 / 3).max(1));
            if (width, height) == rgb.dimensions() {
                break;
            }
            rgb =
                image::imageops::resize(&rgb, width, height, image::imageops::FilterType::Triangle);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budgets_preserve_aspect_and_skip_impossible_output() {
        let input = DynamicImage::ImageRgb8(image::RgbImage::from_fn(320, 180, |x, y| {
            image::Rgb([(x * 31) as u8, (y * 97) as u8, ((x ^ y) * 53) as u8])
        }));
        let options = FrameOptions::bounded(92, 160, 160, 64 << 10);
        let jpeg = encode(input.clone(), options).unwrap();
        let frame = decode(&jpeg).unwrap();
        assert_eq!((frame.width(), frame.height()), (160, 90));
        assert!(jpeg.len() <= options.max_bytes);

        let smaller = FrameOptions {
            max_bytes: 3000,
            ..options
        };
        assert!(encode(input.clone(), smaller).unwrap().len() <= 3000);
        let impossible = FrameOptions {
            max_bytes: 10,
            ..options
        };
        assert!(encode(input, impossible).is_none());
    }
}
