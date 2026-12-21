//! Bounded validation and thumbnails for AI attachments. Run off the UI thread.
use std::io::Cursor;

use image::{ImageFormat, ImageReader};
use nyaterm_core::ai::{
    AiAttachment,
    attachments::{self, AttachmentError},
};

use crate::content::RasterImage;

pub fn prepare(
    id: String,
    name: String,
    bytes: Vec<u8>,
) -> Result<(AiAttachment, Option<RasterImage>), AttachmentError> {
    let format = image::guess_format(&bytes).ok();
    if let Some(format) = format {
        let (mime, decoded) = decode_static_image(&bytes, format)?;
        Ok(prepared_image(id, name, mime, bytes, decoded))
    } else {
        let extension = name
            .rsplit('.')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if matches!(extension.as_str(), "png" | "jpg" | "jpeg" | "webp") {
            return Err(AttachmentError::InvalidImage);
        }
        if bytes.starts_with(b"%PDF-")
            || matches!(
                extension.as_str(),
                "pdf" | "svg" | "gif" | "bmp" | "zip" | "exe" | "doc" | "docx"
            )
        {
            return Err(AttachmentError::Unsupported);
        }
        attachments::text(&bytes)?;
        Ok((attachments::prepared(id, name, "text/plain", bytes), None))
    }
}

/// Windows clipboard DIBs arrive as BMP. Only the resulting PNG is attached.
pub fn prepare_clipboard_bmp(
    id: String,
    name: String,
    bytes: Vec<u8>,
    file_limit: u64,
) -> Result<(AiAttachment, Option<RasterImage>), AttachmentError> {
    // Allow a 32-bit bitmap at the pixel limit plus headers and palette.
    const MAX_BMP_BYTES: u64 = attachments::MAX_IMAGE_PIXELS * 4 + 64 * 1024;
    if bytes.len() as u64 > MAX_BMP_BYTES {
        return Err(AttachmentError::InvalidImage);
    }
    let decoded = decode_bounded(&bytes, ImageFormat::Bmp)?;
    drop(bytes);
    let mut png = Cursor::new(Vec::new());
    decoded
        .write_to(&mut png, ImageFormat::Png)
        .map_err(|_| AttachmentError::InvalidImage)?;
    let png = png.into_inner();
    if png.len() as u64 > file_limit {
        return Err(AttachmentError::ConfiguredSize(file_limit));
    }
    if png.len() > attachments::MAX_IMAGE_BYTES {
        return Err(AttachmentError::ImageSize);
    }
    Ok(prepared_image(id, name, "image/png", png, decoded))
}

fn prepared_image(
    id: String,
    name: String,
    mime: &str,
    bytes: Vec<u8>,
    decoded: image::DynamicImage,
) -> (AiAttachment, Option<RasterImage>) {
    let (width, height) = (decoded.width(), decoded.height());
    let thumbnail = decoded
        .thumbnail(width.min(1024), height.min(768))
        .into_rgba8();
    let (width, height) = thumbnail.dimensions();
    let mut pixels = thumbnail.into_raw();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    (
        attachments::prepared(id, name, mime, bytes),
        Some(RasterImage {
            pixels: std::sync::Arc::new(pixels),
            width,
            height,
        }),
    )
}

/// Validate the actual image data without allocating a thumbnail.
pub fn static_image_mime(bytes: &[u8]) -> Result<&'static str, AttachmentError> {
    let format = image::guess_format(bytes).map_err(|_| AttachmentError::Unsupported)?;
    decode_static_image(bytes, format).map(|(mime, _)| mime)
}

fn decode_static_image(
    bytes: &[u8],
    format: ImageFormat,
) -> Result<(&'static str, image::DynamicImage), AttachmentError> {
    if bytes.len() > attachments::MAX_IMAGE_BYTES {
        return Err(AttachmentError::ImageSize);
    }
    let mime = match format {
        ImageFormat::Png => "image/png",
        ImageFormat::Jpeg => "image/jpeg",
        ImageFormat::WebP => "image/webp",
        _ => return Err(AttachmentError::Unsupported),
    };
    Ok((mime, decode_bounded(bytes, format)?))
}

fn decode_bounded(
    bytes: &[u8],
    format: ImageFormat,
) -> Result<image::DynamicImage, AttachmentError> {
    let (width, height) = ImageReader::with_format(Cursor::new(bytes), format)
        .into_dimensions()
        .map_err(|_| AttachmentError::InvalidImage)?;
    if width == 0
        || height == 0
        || u64::from(width) * u64::from(height) > attachments::MAX_IMAGE_PIXELS
    {
        return Err(AttachmentError::InvalidImage);
    }
    let animated = match format {
        ImageFormat::WebP => image::codecs::webp::WebPDecoder::new(Cursor::new(bytes))
            .map_err(|_| AttachmentError::InvalidImage)?
            .has_animation(),
        ImageFormat::Png => image::codecs::png::PngDecoder::new(Cursor::new(bytes))
            .map_err(|_| AttachmentError::InvalidImage)?
            .is_apng()
            .map_err(|_| AttachmentError::InvalidImage)?,
        _ => false,
    };
    if animated {
        return Err(AttachmentError::InvalidImage);
    }
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().map_err(|_| AttachmentError::InvalidImage)
}

#[cfg(test)]
mod tests {
    use image::{DynamicImage, ImageFormat};
    use nyaterm_core::ai::attachments::{self, AttachmentError};
    use std::io::Cursor;

    use super::{prepare, prepare_clipboard_bmp, static_image_mime};

    #[test]
    fn inline_images_require_decodable_static_bytes() {
        for (format, mime) in [
            (image::ImageFormat::Png, "image/png"),
            (image::ImageFormat::Jpeg, "image/jpeg"),
            (image::ImageFormat::WebP, "image/webp"),
        ] {
            let mut buffer = std::io::Cursor::new(Vec::new());
            image::DynamicImage::new_rgb8(2, 2)
                .write_to(&mut buffer, format)
                .unwrap();
            assert_eq!(static_image_mime(buffer.get_ref()).unwrap(), mime);
            assert!(static_image_mime(&buffer.get_ref()[..12]).is_err());
        }
        assert!(static_image_mime(b"plain text").is_err());
    }

    fn bitmap(width: u32, height: u32) -> Vec<u8> {
        let mut image = image::RgbImage::new(width, height);
        image.put_pixel(0, 0, image::Rgb([12, 34, 56]));
        let mut bytes = Cursor::new(Vec::new());
        image.write_to(&mut bytes, ImageFormat::Bmp).unwrap();
        bytes.into_inner()
    }

    #[test]
    fn clipboard_bitmap_limits_and_fingerprint_use_the_lossless_png() {
        let bytes = bitmap(1920, 1080);
        assert!(bytes.len() > attachments::MAX_IMAGE_BYTES);
        let (attachment, thumbnail) =
            prepare_clipboard_bmp("id".into(), "clipboard.png".into(), bytes, 1024 * 1024).unwrap();
        attachments::validate_content(&attachment).unwrap();
        assert_eq!(attachment.mime_type.as_deref(), Some("image/png"));
        let png = &attachment.content.unwrap().0;
        assert!(png.len() <= 1024 * 1024);
        assert_eq!(image::guess_format(png).unwrap(), ImageFormat::Png);
        let decoded = image::load_from_memory(png).unwrap().into_rgb8();
        assert_eq!(decoded.dimensions(), (1920, 1080));
        assert_eq!(decoded.get_pixel(0, 0).0, [12, 34, 56]);
        assert_eq!(thumbnail.unwrap().width, 1024);
    }

    #[test]
    fn clipboard_bitmap_rejects_oversized_output_and_invalid_input() {
        let paste =
            |bytes, limit| prepare_clipboard_bmp("id".into(), "clipboard.png".into(), bytes, limit);
        let bytes = bitmap(2, 2);
        assert!(matches!(
            paste(bytes.clone(), 1),
            Err(AttachmentError::ConfiguredSize(1))
        ));
        assert!(matches!(
            paste(bytes[..20].to_vec(), 1024),
            Err(AttachmentError::InvalidImage)
        ));
        assert!(matches!(
            prepare("id".into(), "file.bmp".into(), bytes.clone()),
            Err(AttachmentError::Unsupported)
        ));
        let mut huge = bytes;
        huge[18..22].copy_from_slice(&5000u32.to_le_bytes());
        huge[22..26].copy_from_slice(&4000u32.to_le_bytes());
        assert!(matches!(
            paste(huge, 1024),
            Err(AttachmentError::InvalidImage)
        ));
    }

    #[test]
    fn sniffs_images_and_rejects_corruption_and_non_text() {
        let mut bytes = Cursor::new(Vec::new());
        DynamicImage::new_rgb8(20, 10)
            .write_to(&mut bytes, ImageFormat::Png)
            .unwrap();
        let (attachment, thumbnail) =
            prepare("1".into(), "misleading.txt".into(), bytes.into_inner()).unwrap();
        assert_eq!(attachment.mime_type.as_deref(), Some("image/png"));
        assert_eq!(thumbnail.unwrap().width, 20);
        assert!(matches!(
            prepare("2".into(), "bad.png".into(), b"text".to_vec()),
            Err(AttachmentError::InvalidImage)
        ));
        assert!(prepare("3".into(), "blob".into(), vec![0, 1, 2]).is_err());
        assert!(prepare("4".into(), "file.pdf".into(), b"%PDF-1.7".to_vec()).is_err());
    }
    #[test]
    fn rejects_oversized_canvas_before_decoding_and_accepts_supported_static_formats() {
        for format in [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::WebP] {
            let mut bytes = Cursor::new(Vec::new());
            DynamicImage::new_rgb8(2, 2)
                .write_to(&mut bytes, format)
                .unwrap();
            let bytes = bytes.into_inner();
            let (attachment, _) = prepare("id".into(), "image".into(), bytes.clone()).unwrap();
            assert_eq!(attachment.content.unwrap().0.as_ref(), bytes);
            if format == ImageFormat::Png {
                let mut huge = bytes;
                huge[16..20].copy_from_slice(&5000u32.to_be_bytes());
                huge[20..24].copy_from_slice(&4000u32.to_be_bytes());
                let mut crc = !0u32;
                for byte in &huge[12..29] {
                    crc ^= u32::from(*byte);
                    for _ in 0..8 {
                        crc = (crc >> 1) ^ (0xedb88320 & (0u32.wrapping_sub(crc & 1)));
                    }
                }
                huge[29..33].copy_from_slice(&(!crc).to_be_bytes());
                assert!(matches!(
                    prepare("id".into(), "huge.png".into(), huge),
                    Err(AttachmentError::InvalidImage)
                ));
            }
        }
    }
}
