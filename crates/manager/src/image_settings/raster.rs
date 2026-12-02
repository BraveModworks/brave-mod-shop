//! Decode only bounded raster images and re-encode a static RGBA PNG. No
//! original metadata, filenames, SVG, animation or arbitrary bytes survive.
mod webp;

use super::super::{fail, Result};
use image::{
    codecs::png::PngEncoder, DynamicImage, ExtendedColorType, ImageDecoder, ImageEncoder,
    ImageFormat, ImageReader, Limits,
};
use std::io::Cursor;

pub(super) const MAX_IMAGE_BYTES: usize = 20 * 1024 * 1024;
const MAX_DIMENSION: u32 = 4096;
const MAX_PIXELS: u64 = 4 * 1024 * 1024;

fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(64 * 1024 * 1024);
    limits
}

fn bounded_dimensions(width: u32, height: u32) -> bool {
    width > 0
        && height > 0
        && width <= MAX_DIMENSION
        && height <= MAX_DIMENSION
        && u64::from(width) * u64::from(height) <= MAX_PIXELS
}

pub(super) fn normalize(source: &[u8], limit: usize) -> Result<Vec<u8>> {
    if source.is_empty() || source.len() > limit.min(MAX_IMAGE_BYTES) {
        return Err(fail("image exceeds the source byte limit"));
    }
    let format = image::guess_format(source).map_err(|_| fail("invalid image format"))?;
    if !matches!(
        format,
        ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP
    ) {
        return Err(fail("only PNG, JPEG and WebP images are supported"));
    }
    if format == ImageFormat::WebP {
        webp::check_still_container(source)?;
    }
    let mut reader = ImageReader::with_format(Cursor::new(source), format);
    reader.limits(limits());
    let mut decoder = reader
        .into_decoder()
        .map_err(|_| fail("invalid or oversized image"))?;
    let (width, height) = decoder.dimensions();
    if !bounded_dimensions(width, height) {
        return Err(fail("image exceeds pixel limit"));
    }
    let mut decode_limits = limits();
    decode_limits
        .reserve(decoder.total_bytes())
        .map_err(|_| fail("image exceeds decode limit"))?;
    decoder
        .set_limits(decode_limits)
        .map_err(|_| fail("image exceeds decode limit"))?;
    let pixels = DynamicImage::from_decoder(decoder)
        .map_err(|_| fail("image decoding failed"))?
        .into_rgba8();
    let mut output = Vec::new();
    PngEncoder::new(&mut output)
        .write_image(&pixels, width, height, ExtendedColorType::Rgba8)
        .map_err(|_| fail("image encoding failed"))?;
    if output.len() > MAX_IMAGE_BYTES {
        return Err(fail("normalized image exceeds storage limit"));
    }
    Ok(output)
}
