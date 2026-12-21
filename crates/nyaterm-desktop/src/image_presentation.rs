//! GPUI conversion only; callers prepare BGRA pixels on background workers.

use std::sync::Arc;

use gpui::{ImageFormat, RenderImage};

/// Select a stable filename extension for clipboard images without relying on
/// GPUI's deprecated format-to-extension convenience method.
pub(crate) fn image_format_extension(format: &ImageFormat) -> &'static str {
    match format.mime_type() {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "image/svg+xml" => "svg",
        "image/bmp" => "bmp",
        "image/tiff" => "tiff",
        "image/ico" => "ico",
        "image/x-portable-anymap" => "pnm",
        _ => "bin",
    }
}

pub(crate) fn render_image_from_bgra(
    width: u32,
    height: u32,
    bgra: &[u8],
) -> Result<Arc<RenderImage>, String> {
    let buffer = image::RgbaImage::from_raw(width, height, bgra.to_vec())
        .ok_or_else(|| "inconsistent pixel buffer".to_string())?;
    Ok(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
}
