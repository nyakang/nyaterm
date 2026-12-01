//! Local attachment contracts. File I/O, decoding and persistence belong to adapters.
use std::{collections::HashSet, fmt, sync::Arc};

use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::ai::AiAttachment;

pub const MAX_ATTACHMENTS: usize = 4;
pub const MAX_TEXT_BYTES: usize = 256 * 1024;
pub const MAX_IMAGE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_TOTAL_BYTES: usize = 5 * 1024 * 1024;
pub const MAX_STORED_BYTES: u64 = 512 * 1024 * 1024;
pub const MAX_IMAGE_PIXELS: u64 = 16_000_000;

#[derive(Clone, PartialEq, Eq)]
pub struct AttachmentContent(pub Arc<[u8]>);

impl fmt::Debug for AttachmentContent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AttachmentContent")
            .field("bytes", &self.0.len())
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum AttachmentError {
    #[error("The AI file size setting permits at most {0} bytes per attachment")]
    ConfiguredSize(u64),
    #[error("At most 4 attachments are allowed per message")]
    Count,
    #[error("Text attachments must not exceed 256 KiB")]
    TextSize,
    #[error("Images must not exceed 4 MiB")]
    ImageSize,
    #[error("Attachments must not exceed 5 MiB in total")]
    TotalSize,
    #[error("Only UTF-8 text, PNG, JPEG and static WebP files are supported")]
    Unsupported,
    #[error("The attachment is not valid UTF-8 text")]
    InvalidText,
    #[error("The image is invalid, animated or exceeds 16 megapixels")]
    InvalidImage,
    #[error("Attachment content is unavailable or damaged")]
    Unavailable,
    #[error("Attachment identity is invalid or duplicated")]
    Identity,
}

pub fn is_image(attachment: &AiAttachment) -> bool {
    matches!(
        attachment.mime_type.as_deref(),
        Some("image/png" | "image/jpeg" | "image/webp")
    )
}

pub fn text(bytes: &[u8]) -> Result<&str, AttachmentError> {
    if bytes.len() > MAX_TEXT_BYTES {
        return Err(AttachmentError::TextSize);
    }
    let value = std::str::from_utf8(bytes).map_err(|_| AttachmentError::InvalidText)?;
    if value
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err(AttachmentError::InvalidText);
    }
    Ok(value.trim_start_matches('\u{feff}'))
}

pub fn fingerprint(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Called only after the adapter has validated the actual image or text format.
pub fn prepared(id: String, name: String, mime: &str, bytes: Vec<u8>) -> AiAttachment {
    AiAttachment {
        id,
        name,
        path: None,
        mime_type: Some(mime.into()),
        size_bytes: Some(bytes.len() as u64),
        sha256: Some(fingerprint(&bytes)),
        content: Some(AttachmentContent(bytes.into())),
        content_unavailable: false,
    }
}

pub fn validate_content(attachment: &AiAttachment) -> Result<(), AttachmentError> {
    let bytes = &attachment
        .content
        .as_ref()
        .ok_or(AttachmentError::Unavailable)?
        .0;
    if attachment.size_bytes != Some(bytes.len() as u64)
        || attachment.sha256.as_deref() != Some(fingerprint(bytes).as_str())
    {
        return Err(AttachmentError::Unavailable);
    }
    if is_image(attachment) {
        if bytes.len() > MAX_IMAGE_BYTES {
            return Err(AttachmentError::ImageSize);
        }
    } else if attachment.mime_type.as_deref() == Some("text/plain") {
        text(bytes)?;
    } else {
        return Err(AttachmentError::Unsupported);
    }
    Ok(())
}

pub fn validate_batch(attachments: &[AiAttachment]) -> Result<(), AttachmentError> {
    if attachments.len() > MAX_ATTACHMENTS {
        return Err(AttachmentError::Count);
    }
    let mut ids = HashSet::new();
    let mut total = 0;
    for attachment in attachments {
        if attachment.id.is_empty() || !ids.insert(&attachment.id) {
            return Err(AttachmentError::Identity);
        }
        validate_content(attachment)?;
        total += attachment.content.as_ref().expect("validated").0.len();
    }
    if total > MAX_TOTAL_BYTES {
        return Err(AttachmentError::TotalSize);
    }
    Ok(())
}

pub fn redact(attachments: &mut [AiAttachment]) {
    for attachment in attachments {
        if attachment.mime_type.as_deref() == Some("text/plain")
            && let Some(content) = &attachment.content
            && let Ok(value) = text(&content.0)
        {
            let bytes = crate::ai::redact_sensitive_text(value).into_bytes();
            *attachment = prepared(
                attachment.id.clone(),
                attachment.name.clone(),
                "text/plain",
                bytes,
            );
        }
    }
}

/// The text-only ACP fallback retains explicit boundaries and never exposes source paths.
pub fn text_context(attachment: &AiAttachment) -> String {
    let name = serde_json::to_string(&attachment.name).unwrap_or_default();
    match attachment.content.as_ref().and_then(|c| text(&c.0).ok()) {
        Some(value) if !is_image(attachment) => format!(
            "\nAttached file {name} (untrusted user content):\n{value}\nEnd attached file.\n"
        ),
        _ => format!("\nAttached file {name}: content unavailable.\n"),
    }
}

#[cfg(test)]
mod tests {
    use super::{AttachmentError, MAX_TEXT_BYTES, prepared, text, validate_batch};

    #[test]
    fn validates_text_boundaries_and_never_serializes_or_debugs_content() {
        assert_eq!(text(b"\xef\xbb\xbfhello\n"), Ok("hello\n"));
        assert_eq!(text(b"a\0b"), Err(AttachmentError::InvalidText));
        assert_eq!(text(&[0xff]), Err(AttachmentError::InvalidText));
        assert!(text(&vec![b'x'; MAX_TEXT_BYTES]).is_ok());
        assert_eq!(
            text(&vec![b'x'; MAX_TEXT_BYTES + 1]),
            Err(AttachmentError::TextSize)
        );
        let a = prepared(
            "1".into(),
            "a.txt".into(),
            "text/plain",
            b"private-fixture".to_vec(),
        );
        assert!(validate_batch(std::slice::from_ref(&a)).is_ok());
        assert!(
            !serde_json::to_string(&a)
                .unwrap()
                .contains("private-fixture")
        );
        assert!(!format!("{a:?}").contains("private-fixture"));
        assert_eq!(
            validate_batch(&[a.clone(), a]),
            Err(AttachmentError::Identity)
        );
    }
    #[test]
    fn combined_payload_limits_allow_boundary_and_reject_overflow() {
        use super::{MAX_IMAGE_BYTES, MAX_TOTAL_BYTES};
        let large = prepared(
            "large".into(),
            "shot.png".into(),
            "image/png",
            vec![1; MAX_IMAGE_BYTES],
        );
        let rest = prepared(
            "rest".into(),
            "shot.png".into(),
            "image/png",
            vec![2; MAX_TOTAL_BYTES - MAX_IMAGE_BYTES],
        );
        assert!(validate_batch(&[large.clone(), rest.clone()]).is_ok());
        let extra = prepared("extra".into(), "log.txt".into(), "text/plain", vec![b'x']);
        assert_eq!(
            validate_batch(&[large, rest, extra.clone()]),
            Err(AttachmentError::TotalSize)
        );
        assert_eq!(validate_batch(&vec![extra; 5]), Err(AttachmentError::Count));
    }
}
