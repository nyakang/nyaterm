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
        let (width, height) = (decoded.width(), decoded.height());
        let thumbnail = decoded
            .thumbnail(width.min(1024), height.min(768))
            .into_rgba8();
        let (width, height) = thumbnail.dimensions();
        let mut pixels = thumbnail.into_raw();
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        Ok((
            attachments::prepared(id, name, mime, bytes),
            Some(RasterImage {
                pixels: std::sync::Arc::new(pixels),
                width,
                height,
            }),
        ))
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
    let decoded = reader.decode().map_err(|_| AttachmentError::InvalidImage)?;
    Ok((mime, decoded))
}

#[cfg(test)]
mod tests {
    use super::{prepare, static_image_mime};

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
    use image::{DynamicImage, ImageFormat};
    use nyaterm_core::ai::attachments::AttachmentError;
    use std::io::Cursor;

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
            assert!(prepare("id".into(), "image".into(), bytes.clone()).is_ok());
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
