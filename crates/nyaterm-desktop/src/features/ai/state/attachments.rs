use std::sync::Arc;

use gpui::RenderImage;
use nyaterm_core::ai::{
    AiAttachment,
    attachments::{self, AttachmentError},
};

use super::AiFeatureState;

#[derive(Clone)]
pub(in crate::features) struct DraftAttachment {
    pub id: String,
    pub name: String,
    pub attachment: Option<AiAttachment>,
    pub thumbnail: Option<Arc<RenderImage>>,
    pub error: Option<String>,
}

pub(super) struct Submission {
    pub id: String,
    pub draft: String,
}

#[derive(Default)]
pub(super) struct AttachmentState {
    pub items: Vec<DraftAttachment>,
    pub preview: Option<DraftAttachment>,
    pub preview_text: Option<nyaterm_ui::text::NyaTextState>,
    pub submitted: Option<Submission>,
}

impl AttachmentState {
    pub fn ready(&self) -> Vec<AiAttachment> {
        self.items
            .iter()
            .filter_map(|item| item.attachment.clone())
            .collect()
    }
    pub fn complete(&mut self) {
        self.items.clear();
        self.submitted = None;
    }
}

impl AiFeatureState {
    pub(in crate::features) fn attachment_drafts(&self) -> &[DraftAttachment] {
        &self.chat.attachments.items
    }
    pub(in crate::features) fn attachment_preview(&self) -> Option<&DraftAttachment> {
        self.chat.attachments.preview.as_ref()
    }
    pub(in crate::features) fn set_attachment_preview(&mut self, preview: Option<DraftAttachment>) {
        self.chat.attachments.preview_text = None;
        self.chat.attachments.preview = preview;
    }
    pub(in crate::features) fn attachment_preview_text(
        &self,
    ) -> Option<&nyaterm_ui::text::NyaTextState> {
        self.chat.attachments.preview_text.as_ref()
    }
    pub(in crate::features) fn set_attachment_preview_text(
        &mut self,
        text: nyaterm_ui::text::NyaTextState,
    ) {
        self.chat.attachments.preview_text = Some(text);
    }
    pub(in crate::features) fn attachments_ready(&self) -> bool {
        self.chat
            .attachments
            .items
            .iter()
            .all(|item| item.attachment.is_some() && item.error.is_none())
    }
    pub(in crate::features) fn add_attachment_draft(
        &mut self,
        id: String,
        name: String,
    ) -> Result<(), AttachmentError> {
        if self.chat.attachments.items.len() >= attachments::MAX_ATTACHMENTS {
            return Err(AttachmentError::Count);
        }
        self.chat.attachments.items.push(DraftAttachment {
            id,
            name,
            attachment: None,
            thumbnail: None,
            error: None,
        });
        Ok(())
    }
    pub(in crate::features) fn remove_attachment(&mut self, id: &str) {
        self.chat.attachments.items.retain(|item| item.id != id);
        if self
            .chat
            .attachments
            .preview
            .as_ref()
            .is_some_and(|item| item.id == id)
        {
            self.chat.attachments.preview = None;
            self.chat.attachments.preview_text = None;
        }
    }
    pub(in crate::features) fn finish_attachment(
        &mut self,
        session: &str,
        id: &str,
        result: Result<(AiAttachment, Option<Arc<RenderImage>>), String>,
    ) -> bool {
        let chat = if self.chat.session_id == session {
            &mut self.chat
        } else if let Some(state) = self
            .inactive_scopes
            .values_mut()
            .find(|state| state.chat.session_id == session)
        {
            &mut state.chat
        } else if let Some((_, state)) = self.archived_sessions.get_mut(session) {
            &mut state.chat
        } else {
            return false;
        };
        let Some(index) = chat.attachments.items.iter().position(|item| item.id == id) else {
            return false;
        };
        match result {
            Ok((attachment, thumbnail)) => {
                let total = chat
                    .attachments
                    .ready()
                    .iter()
                    .filter_map(|a| a.size_bytes)
                    .sum::<u64>()
                    + attachment.size_bytes.unwrap_or_default();
                if total > attachments::MAX_TOTAL_BYTES as u64 {
                    chat.attachments.items[index].error =
                        Some(AttachmentError::TotalSize.to_string());
                } else {
                    chat.attachments.items[index].attachment = Some(attachment);
                    chat.attachments.items[index].thumbnail = thumbnail;
                }
            }
            Err(error) => chat.attachments.items[index].error = Some(error),
        }
        true
    }
    pub(in crate::features) fn prepare_attachment_submission(
        &mut self,
        _prompt: &str,
    ) -> Result<(Option<String>, Vec<AiAttachment>), String> {
        if !self.attachments_ready() {
            return Err(
                "Wait for attachments to finish preparing, or remove failed attachments".into(),
            );
        }
        let attachments = self.chat.attachments.ready();
        if attachments.iter().any(|attachment| {
            attachment.size_bytes.unwrap_or_default() > self.settings.config.max_ai_file_size_bytes
        }) {
            return Err(AttachmentError::ConfiguredSize(
                self.settings.config.max_ai_file_size_bytes,
            )
            .to_string());
        }
        // A failed submission remains editable, including removal of every attachment.
        // Reuse its message identity so the rejected image cannot re-enter history on retry.
        if attachments.is_empty() && self.chat.attachments.submitted.is_none() {
            return Ok((None, attachments));
        }
        let current = &mut self.chat.attachments.submitted;
        let submission = current.get_or_insert_with(|| Submission {
            id: format!("user-{}", nyaterm_core::uuid()),
            draft: String::new(),
        });
        submission.draft = self.chat.prompt_draft.clone();
        Ok((current.as_ref().map(|s| s.id.clone()), attachments))
    }
}
