//! Preview invalidation and background decoding of fetched remote bytes.

pub(in crate::features) mod decode;

/// Only the preview window subscribes. Progress, terminal input and other
/// workspace changes cannot trigger Markdown or PDF work.
pub(in crate::features) struct PreviewChanged;

impl gpui::EventEmitter<PreviewChanged> for crate::features::NyaTermApp {}
