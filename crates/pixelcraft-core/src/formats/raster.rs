use super::{pcx, vector};
use crate::{
    model::{Document, MAX_DIMENSION, MAX_PIXELS},
    storage::file_io,
};
use image::{DynamicImage, ImageDecoder, ImageFormat, RgbaImage};
use std::path::Path;

pub(super) fn load_static(path: &Path, extension: &str) -> Result<Document, String> {
    if extension == "pcx" {
        return pcx::load(path);
    }

    let decoder = file_io::image_reader(path)
        .map_err(|e| e.to_string())?
        .into_decoder()
        .map_err(|e| e.to_string())?;
    decode(decoder)
}

pub(super) fn decode(decoder: impl ImageDecoder) -> Result<Document, String> {
    let (w, h) = decoder.dimensions();
    let (w, h) = (w as usize, h as usize);
    if w == 0
        || h == 0
        || w > MAX_DIMENSION
        || h > MAX_DIMENSION
        || w.saturating_mul(h) > MAX_PIXELS
        || decoder.total_bytes() > MAX_PIXELS as u64 * 8
    {
        return Err("Image exceeds canvas or memory limits".into());
    }
    let image = DynamicImage::from_decoder(decoder)
        .map_err(|e| e.to_string())?
        .into_rgba8();
    let mut doc = Document::new(w, h);
    doc.layers[0].cels[0] = image.pixels().map(|pixel| pixel.0).collect();
    Ok(doc)
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[doc(hidden)]
pub enum RasterFormat {
    Standard(ImageFormat),
    Pcx,
    Svg,
    Css,
}

#[doc(hidden)]
pub fn raster_format(extension: &str) -> Option<RasterFormat> {
    if extension.eq_ignore_ascii_case("pcx") {
        return Some(RasterFormat::Pcx);
    }
    if extension.eq_ignore_ascii_case("svg") {
        return Some(RasterFormat::Svg);
    }
    if extension.eq_ignore_ascii_case("css") {
        return Some(RasterFormat::Css);
    }
    let format = ImageFormat::from_extension(extension)?;
    matches!(
        format,
        ImageFormat::Png
            | ImageFormat::Bmp
            | ImageFormat::Ico
            | ImageFormat::Qoi
            | ImageFormat::Tga
            | ImageFormat::Jpeg
    )
    .then_some(RasterFormat::Standard(format))
}

#[doc(hidden)]
pub fn validate_raster_size(
    format: RasterFormat,
    width: usize,
    height: usize,
    scale: usize,
) -> Result<(), String> {
    validate_raster_size_factor(format, width, height, scale as f32)
}

#[doc(hidden)]
pub fn validate_raster_size_factor(
    format: RasterFormat,
    width: usize,
    height: usize,
    scale: f32,
) -> Result<(), String> {
    let (w, h) = crate::workflows::scaled_image_dimensions(width, height, scale)?;
    if format == RasterFormat::Standard(ImageFormat::Ico) && (w > 256 || h > 256) {
        return Err("ICO export supports images up to 256 × 256 pixels".into());
    }
    Ok(())
}

#[doc(hidden)]
pub fn write_raster_image(
    path: &Path,
    image: &RgbaImage,
    format: RasterFormat,
    scale: usize,
) -> Result<(), String> {
    write_raster_image_resampled(
        path,
        image,
        format,
        scale as f32,
        crate::workflows::ExportInterpolation::Nearest,
    )
}

#[doc(hidden)]
pub fn write_raster_image_resampled(
    path: &Path,
    image: &RgbaImage,
    format: RasterFormat,
    scale: f32,
    interpolation: crate::workflows::ExportInterpolation,
) -> Result<(), String> {
    validate_raster_size_factor(
        format,
        image.width() as usize,
        image.height() as usize,
        scale,
    )?;
    match format {
        RasterFormat::Svg | RasterFormat::Css
            if interpolation == crate::workflows::ExportInterpolation::Nearest
                && crate::workflows::integer_scale(scale).is_some() =>
        {
            let scale = crate::workflows::integer_scale(scale).unwrap();
            if format == RasterFormat::Svg {
                return vector::write(path, image, scale, vector::VectorFormat::Svg);
            }
            return vector::write(path, image, scale, vector::VectorFormat::Css);
        }
        _ => {}
    }
    let image = crate::workflows::scale_image_with(image, scale, interpolation)?;
    match format {
        RasterFormat::Svg => return vector::write(path, &image, 1, vector::VectorFormat::Svg),
        RasterFormat::Css => return vector::write(path, &image, 1, vector::VectorFormat::Css),
        _ => {}
    }
    let RasterFormat::Standard(format) = format else {
        return pcx::write_rgb(path, &image);
    };
    return Ok(file_io::write_image_as(path, &image, format).map_err(|e| e.to_string())?);
}
pub(super) fn on_white(channel: u8, alpha: u8) -> u8 {
    let alpha = u16::from(alpha);
    ((u16::from(channel) * alpha + 255 * (255 - alpha) + 127) / 255) as u8
}
