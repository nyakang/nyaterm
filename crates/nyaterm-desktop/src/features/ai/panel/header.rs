use super::{AiPanel, AiTranscriptRow};
use crate::features::NyaTermApp;
use crate::features::ai::skills::Extraction;
use crate::models::SettingsTab;
use gpui::{ClipboardItem, ClipboardKind, Context, Div, Window, div, prelude::*, px};
use nyaterm_core::AiMessageRole;
use nyaterm_i18n::t;
use nyaterm_ui::notification::{NyaNotificationKind, NyaNotificationWindowExt as _};
use nyaterm_ui::{NyaDropdownMenu, NyaMenuItem};

impl NyaTermApp {
    pub(in crate::features) fn ai_header_menus(&self, cx: &mut Context<Self>) -> [Div; 2] {
        let dropdown = |id: &'static str, icon: &'static str, label: &'static str| {
            NyaDropdownMenu::new(id)
                .compact()
                .width(px(22.))
                .height(px(self.effective_ui_metrics().panel_action_size()))
                .icon(icon)
                .icon_size(px(16.))
                .tooltip(t!(label))
                .on_trigger(cx.listener(|app, _, window, cx| {
                    if app.ai.history_is_open() {
                        app.close_ai_history(window, cx);
                    }
                    app.ai.close_transient_menus();
                    app.defer_ai_panel_snapshot_flush(cx);
                }))
        };
        let owner = cx.weak_entity();
        let more = dropdown("ai-header-more", "icons/session/more.svg", "common.more")
            .items_dynamic(move |_, cx| {
                owner
                    .update(cx, |app, cx| app.ai_more_items(cx))
                    .unwrap_or_default()
            });
        let owner = cx.weak_entity();
        let outline = dropdown("ai-header-outline", "icons/view-list.svg", "ai.outline")
            .min_width(px(240.))
            .max_width(px(340.))
            .max_height(px(360.))
            .scrollable(true)
            .items_dynamic(move |_, cx| {
                owner
                    .update(cx, |app, cx| app.ai_outline_items(cx))
                    .unwrap_or_default()
            });
        [("ai-header-more", more), ("ai-header-outline", outline)].map(|(id, menu)| {
            div()
                .debug_selector(move || id.into())
                .flex_none()
                .w(px(22.))
                .child(menu)
        })
    }

    pub(super) fn ai_outline_items(&self, cx: &mut Context<Self>) -> Vec<NyaMenuItem> {
        let mut items = Vec::new();
        for message in self
            .ai
            .chat_messages()
            .iter()
            .filter(|m| m.role == AiMessageRole::User)
        {
            let mut text = message.content.trim();
            if text.is_empty() {
                let Some(attachment) = message.attachments.first() else {
                    continue;
                };
                text = &attachment.name;
            }
            let preview = nyaterm_core::truncate_preview(text, 512)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let label = format!(
                "{}. {}",
                items.len() + 1,
                nyaterm_core::truncate_preview(&preview, 144)
            );
            let session = self.ai.chat_session_id().to_owned();
            let target = message.id.clone();
            let item = NyaMenuItem::action(label).tooltip(preview);
            items.push(item.on_click(cx.listener(move |app, _, _, cx| {
                if app.ai.chat_session_id() == session && !app.ai.history_is_pending() {
                    app.ai_panel.update(cx, |panel, cx| {
                        panel.reveal_prompt(&session, &target, cx);
                    });
                }
            })));
        }
        if items.is_empty() {
            items.push(NyaMenuItem::action(t!("ai.outlineEmpty")).disabled(true));
        }
        items
    }

    pub(super) fn ai_more_items(&self, cx: &mut Context<Self>) -> Vec<NyaMenuItem> {
        let session = self.ai.chat_session_id().to_owned();
        let entries = self
            .ai_panel
            .read(cx)
            .conversation(self.ai.chat_messages())
            .unwrap_or_default();
        let can_copy = !self.ai.history_is_pending() && !entries.is_empty();
        let latest = entries
            .iter()
            .rev()
            .find(|(m, _)| m.role == AiMessageRole::Assistant)
            .map(|(m, _)| m.id.clone())
            .filter(|_| self.can_generate_skill());
        let notes = if let Some(answer) = latest {
            let actions = [
                ("skills.summarize", Extraction::Note),
                ("skills.generate", Extraction::Skill),
            ]
            .into_iter()
            .map(|(key, kind)| {
                let session = session.clone();
                let answer = answer.clone();
                NyaMenuItem::action(t!(key)).on_click(cx.listener(move |app, _, window, cx| {
                    if app.ai.chat_session_id() == session {
                        app.open_skills(Some((&answer, kind)), window, cx);
                    }
                }))
            })
            .collect();
            NyaMenuItem::submenu(t!("skills.library"), actions)
        } else {
            NyaMenuItem::action(t!("skills.library")).disabled(true)
        };
        vec![
            notes.icon("icons/menu/book.svg"),
            NyaMenuItem::action(t!("ai.copyContent"))
                .icon("icons/copy.svg")
                .disabled(!can_copy)
                .on_click(cx.listener(move |app, _, window, cx| {
                    if app.ai.chat_session_id() == session {
                        app.copy_ai_conversation(window, cx);
                    }
                })),
            NyaMenuItem::action(t!("settings.title"))
                .icon("icons/ai/settings.svg")
                .on_click(cx.listener(|app, _, _, cx| {
                    app.ai.close_transient_menus();
                    app.open_settings_page(Some(SettingsTab::AiGeneral), cx);
                })),
        ]
    }

    fn copy_ai_conversation(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ai.history_is_pending() {
            return;
        }
        let Some(entries) = self.ai_panel.read(cx).conversation(self.ai.chat_messages()) else {
            return;
        };
        let mut text = String::new();
        let you = t!("ai.you");
        for (message, display) in entries {
            if !text.is_empty() {
                text.push_str("\n\n");
            }
            text.push_str("**");
            text.push_str(if message.role == AiMessageRole::User {
                &you
            } else {
                "AI"
            });
            text.push_str("**\n\n");
            text.push_str(display);
        }
        if !text.is_empty() {
            cx.write_clipboard(ClipboardKind::Standard, ClipboardItem::new_string(text));
            window.notify_operation(
                "copy-ai-conversation",
                NyaNotificationKind::Success,
                t!("common.copied").to_string(),
                cx,
            );
        }
    }
}

impl AiPanel {
    fn reveal_prompt(&self, session: &str, target: &str, cx: &mut Context<Self>) {
        if self
            .snapshot
            .as_ref()
            .is_none_or(|s| s.current_ai_session_id != session)
        {
            return;
        }
        // Expanding execution details can shift rows while the outline is open.
        if let Some(index) = self
            .transcript_rows
            .iter()
            .position(|row| matches!(row, AiTranscriptRow::Message { id, .. } if id == target))
        {
            self.transcript_scroll
                .update(cx, |scroll, cx| scroll.scroll_to_item(index, cx));
        }
    }
}
