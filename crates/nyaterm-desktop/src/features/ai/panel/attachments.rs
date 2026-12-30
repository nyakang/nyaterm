use gpui::{AnyElement, Context, IntoElement, SharedString, div, img, prelude::*, px};
use nyaterm_core::ai::AiAttachment;
use nyaterm_i18n::t;
use nyaterm_ui::{NyaButton, NyaButtonVariant, NyaIconButton, NyaScrollable as _};

use super::{AiPanel, AiPanelSnapshot};
use crate::features::ai::state::attachments::DraftAttachment;

impl AiPanel {
    pub(super) fn attachment_card(
        &self,
        snapshot: &AiPanelSnapshot,
        item: DraftAttachment,
        removable: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let status = item.error.clone().unwrap_or_else(|| {
            item.attachment.as_ref().map_or_else(
                || t!("ai.attachmentPreparing").to_string(),
                |attachment| {
                    let bytes = attachment.size_bytes.unwrap_or_default();
                    if bytes >= 1024 * 1024 {
                        format!("{:.1} MiB", bytes as f64 / (1024. * 1024.))
                    } else if bytes >= 1024 {
                        format!("{:.1} KiB", bytes as f64 / 1024.)
                    } else {
                        format!("{bytes} B")
                    }
                },
            )
        });
        let attachment = item.attachment.clone();
        let open = NyaButton::new(
            SharedString::from(format!("ai-attachment-open-{}", item.id)),
            item.name.clone(),
        )
        .variant(NyaButtonVariant::Ghost)
        .small()
        .full_width()
        .label_left()
        .tooltip(item.name.clone())
        .disabled(attachment.as_ref().is_none_or(|a| a.content_unavailable))
        .on_click(cx.listener(move |panel, _, window, cx| {
            if let Some(attachment) = &attachment {
                panel.with_app(cx, |app, cx| {
                    app.preview_ai_attachment(attachment.clone(), window, cx)
                });
            }
        }))
        .into_any_element();
        let id = item.id;
        let remove = removable.then(|| {
            NyaIconButton::new(
                SharedString::from(format!("ai-attachment-remove-{id}")),
                "icons/window/close.svg",
            )
            .size(px(24.))
            .disabled(snapshot.running)
            .tooltip(t!("ai.attachmentRemove"))
            .on_click(cx.listener(move |panel, _, window, cx| {
                panel.with_app(cx, |app, cx| {
                    if !app.ai.chat_or_agent_is_running() {
                        app.ai.remove_attachment(&id);
                    }
                    app.defer_ai_panel_snapshot_flush(cx);
                    app.focus_text_input_if_present("ai.chat.prompt", window, cx);
                });
            }))
            .into_any_element()
        });
        nyaterm_ai_gpui::attachments::card(
            snapshot.chrome.palette,
            status,
            item.thumbnail,
            open,
            remove,
        )
    }

    pub(super) fn history_attachment(
        &self,
        snapshot: &AiPanelSnapshot,
        attachment: &AiAttachment,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.attachment_card(
            snapshot,
            DraftAttachment {
                id: attachment.id.clone(),
                name: attachment.name.clone(),
                attachment: Some(attachment.clone()),
                thumbnail: None,
                error: attachment
                    .content_unavailable
                    .then(|| t!("ai.attachmentUnavailable").to_string()),
            },
            false,
            cx,
        )
    }
}

pub(in crate::features::ai) fn preview_content(
    preview: Option<&DraftAttachment>,
    text: Option<&nyaterm_ui::text::NyaTextState>,
    palette: Option<nyaterm_ui::ThemePalette>,
) -> AnyElement {
    let Some(preview) = preview else {
        return div()
            .child(t!("ai.attachmentUnavailable"))
            .into_any_element();
    };
    if let Some(error) = &preview.error {
        return div().child(error.clone()).into_any_element();
    }
    if let Some(image) = &preview.thumbnail {
        return div()
            .w_full()
            .h(px(480.))
            .child(
                img(image.clone())
                    .size_full()
                    .object_fit(gpui::ObjectFit::Contain),
            )
            .into_any_element();
    }
    if let (Some(text), Some(palette)) = (text, palette) {
        return div()
            .w_full()
            .max_h(px(480.))
            .child(
                nyaterm_ui::NyaSelectableText::from_state(text)
                    .style(nyaterm_ui::text::NyaTextStyle::document_preview(palette)),
            )
            .overflow_y_scrollbar()
            .into_any_element();
    }
    div().child(t!("ai.attachmentPreparing")).into_any_element()
}
