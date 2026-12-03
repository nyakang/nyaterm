use std::collections::HashMap;

use gpui::{Context, SystemNotification, SystemNotificationAction, Window};
use nyaterm_core::WorkspaceId;
use rust_i18n::t;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{McpApprovalDecision, McpApprovalRequest};
use crate::features::NyaTermApp;

pub(crate) const MCP_NOTIFICATION_ACTION_VIEW: &str = "view";
pub(crate) const MCP_NOTIFICATION_ACTION_ALLOW_ONCE: &str = "allow_once";
pub(crate) const MCP_NOTIFICATION_ACTION_DENY: &str = "deny";

const NOTIFICATION_TAG_PREFIX: &str = "nyaterm-mcp-approval:";
const FIELD_CHARS: usize = 120;

#[derive(Default)]
pub(super) struct McpApprovalNotificationState {
    entries: HashMap<String, McpApprovalNotificationEntry>,
    sync_scheduled: bool,
    attention_request: Option<isize>,
}

struct McpApprovalNotificationEntry {
    request_id: String,
    // MCP clients control request ids and may reuse them; the instance id ties
    // a notification action to one concrete approval occurrence.
    approval_instance_id: String,
    cancellation: CancellationToken,
    interacted: bool,
}

impl McpApprovalNotificationState {
    fn ensure_token(
        &mut self,
        request: &McpApprovalRequest,
        cancellation: &CancellationToken,
    ) -> (String, bool) {
        let existing = self
            .entries
            .iter()
            .find(|(_, entry)| {
                entry.request_id == request.request_id
                    && entry.approval_instance_id == request.approval_instance_id
            })
            .map(|(token, entry)| (token.clone(), entry.cancellation.is_cancelled()));
        if let Some((token, cancelled)) = existing {
            if !cancelled {
                return (token, false);
            }
            self.entries.remove(&token);
        }

        let token = Uuid::new_v4().to_string();
        self.entries.insert(
            token.clone(),
            McpApprovalNotificationEntry {
                request_id: request.request_id.clone(),
                approval_instance_id: request.approval_instance_id.clone(),
                cancellation: cancellation.clone(),
                interacted: false,
            },
        );
        (token, true)
    }

    fn entry_is_interacted(&self, token: &str) -> bool {
        self.entries
            .get(token)
            .is_some_and(|entry| entry.interacted)
    }

    fn token_request(&self, token: &str) -> Option<(String, String)> {
        let entry = self.entries.get(token)?;
        if entry.interacted || entry.cancellation.is_cancelled() {
            return None;
        }
        Some((entry.request_id.clone(), entry.approval_instance_id.clone()))
    }

    fn consume_token(&mut self, token: &str) -> Option<(String, String)> {
        let entry = self.entries.get_mut(token)?;
        if entry.interacted || entry.cancellation.is_cancelled() {
            entry.interacted = true;
            return None;
        }
        entry.interacted = true;
        Some((entry.request_id.clone(), entry.approval_instance_id.clone()))
    }

    fn retire_invalid(&mut self, valid: &HashMap<String, String>) -> Vec<String> {
        let mut retired = Vec::new();
        self.entries.retain(|token, entry| {
            let current = valid.get(&entry.request_id) == Some(&entry.approval_instance_id)
                && !entry.cancellation.is_cancelled();
            if !current {
                retired.push(token.clone());
            }
            current
        });
        retired
    }

    fn retire_all(&mut self) -> Vec<String> {
        self.entries.drain().map(|(token, _)| token).collect()
    }
}

pub(crate) fn mcp_approval_notification_tag(workspace_id: WorkspaceId, token: &str) -> String {
    format!("{NOTIFICATION_TAG_PREFIX}{}:{token}", workspace_id.0)
}

pub(crate) fn parse_mcp_approval_notification_tag(tag: &str) -> Option<(WorkspaceId, String)> {
    let tag = tag.strip_prefix(NOTIFICATION_TAG_PREFIX)?;
    let (workspace, token) = tag.split_once(':')?;
    if token.is_empty() {
        return None;
    }
    Some((
        WorkspaceId(Uuid::parse_str(workspace).ok()?),
        token.to_owned(),
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum McpApprovalNotificationEffect {
    Ignored,
    Reveal,
    Resolved,
}

fn notification_field(value: &str) -> String {
    truncate_chars(
        &value
            .chars()
            .map(|character| {
                if character.is_control() {
                    ' '
                } else {
                    character
                }
            })
            .collect::<String>(),
        FIELD_CHARS,
    )
}

fn truncate_chars(value: &str, limit: usize) -> String {
    let mut truncated = value.chars().take(limit).collect::<String>();
    if value.chars().count() > limit {
        truncated.push('…');
    }
    truncated
}

// Keep operable parameters and connection identifiers out of the OS notification:
// it can be visible on lock screens and in notification history. View reveals the
// full approval details inside the application window.
fn notification_body(request: &McpApprovalRequest) -> String {
    let client = notification_field(&request.client);
    let capability = notification_field(&request.capability);
    let mut body = format!(
        "{}: {}\n{}: {}",
        t!("ai.mcp.client"),
        client,
        t!("ai.mcp.capability"),
        capability
    );
    body.push_str(&format!(
        "\n{}: {}",
        t!("ai.mcp.risk"),
        risk_label(&request.risk_level)
    ));
    body
}

fn risk_label(risk: &str) -> String {
    match risk {
        "low" => t!("ai.riskLow").into(),
        "medium" => t!("ai.riskMedium").into(),
        "high" => t!("ai.riskHigh").into(),
        "critical" => t!("ai.riskCritical").into(),
        _ => risk.to_owned(),
    }
}

impl NyaTermApp {
    pub(in crate::features) fn schedule_mcp_approval_notification_sync(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if self.mcp.approval_notifications.sync_scheduled {
            return;
        }
        self.mcp.approval_notifications.sync_scheduled = true;
        let this = cx.weak_entity();
        cx.defer(move |cx| {
            let synced = NyaTermApp::update_in_main_window(&this, cx, |app, window, cx| {
                app.mcp.approval_notifications.sync_scheduled = false;
                app.sync_mcp_approval_notifications(window, cx);
            })
            .is_ok();
            if !synced {
                let _ = this.update(cx, |app, _| {
                    app.mcp.approval_notifications.sync_scheduled = false;
                });
            }
        });
    }

    pub(in crate::features) fn observe_mcp_approval_notification_activation(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.observe_window_activation(window, |this, window, cx| {
            this.sync_mcp_approval_notifications(window, cx);
        })
        .detach();
    }

    fn sync_mcp_approval_notifications(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let requests = self.mcp.capabilities.external_approval_requests();
        let valid = requests
            .iter()
            .map(|request| {
                (
                    request.request_id.clone(),
                    request.approval_instance_id.clone(),
                )
            })
            .collect::<HashMap<_, _>>();
        let workspace_id = self.workspace_id;
        let enabled = self.ai.settings_config().external_mcp.system_notification;
        let has_pending = !requests.is_empty();

        let suppress_notifications =
            !enabled || window.is_window_active() || self.mcp_approval_is_blocked();
        let retired = if suppress_notifications {
            self.mcp.approval_notifications.retire_all()
        } else {
            self.mcp.approval_notifications.retire_invalid(&valid)
        };
        for token in retired {
            cx.dismiss_system_notification(&mcp_approval_notification_tag(workspace_id, &token))
                .detach();
        }
        if suppress_notifications || !has_pending {
            self.cancel_mcp_approval_attention();
        }
        if suppress_notifications {
            return;
        }

        #[cfg(all(target_os = "macos", not(test)))]
        if has_pending && self.mcp.approval_notifications.attention_request.is_none() {
            self.mcp.approval_notifications.attention_request =
                crate::platform::macos::request_critical_user_attention();
        }
        #[cfg(all(windows, not(test)))]
        if has_pending && self.mcp.approval_notifications.attention_request.is_none() {
            self.mcp.approval_notifications.attention_request =
                crate::platform::windows::request_continuous_window_attention(window);
        }

        // Approval is FIFO. Notifying only for the head prevents out-of-order
        // approval and keeps a burst of client requests from flooding the OS.
        for request in requests.into_iter().take(1) {
            let Some(view) = self
                .mcp
                .capabilities
                .external_approval_view(&request.request_id)
            else {
                continue;
            };
            let (token, created) = self
                .mcp
                .approval_notifications
                .ensure_token(&request, &view.cancellation);
            if !created || self.mcp.approval_notifications.entry_is_interacted(&token) {
                continue;
            }
            #[cfg(any(not(any(target_os = "macos", windows)), test))]
            window.request_attention();
            cx.show_system_notification(SystemNotification {
                tag: mcp_approval_notification_tag(workspace_id, &token).into(),
                title: t!("ai.mcp.systemNotificationTitle").into(),
                body: notification_body(&request).into(),
                actions: vec![
                    SystemNotificationAction {
                        id: MCP_NOTIFICATION_ACTION_VIEW.into(),
                        label: t!("ai.mcp.systemNotificationView").into(),
                    },
                    SystemNotificationAction {
                        id: MCP_NOTIFICATION_ACTION_ALLOW_ONCE.into(),
                        label: t!("ai.mcp.allowOnce").into(),
                    },
                    SystemNotificationAction {
                        id: MCP_NOTIFICATION_ACTION_DENY.into(),
                        label: t!("ai.mcp.deny").into(),
                    },
                ],
            });
        }
    }

    #[cfg(all(target_os = "macos", not(test)))]
    fn cancel_mcp_approval_attention(&mut self) {
        if let Some(request) = self.mcp.approval_notifications.attention_request.take() {
            crate::platform::macos::cancel_user_attention_request(request);
        }
    }

    #[cfg(all(windows, not(test)))]
    fn cancel_mcp_approval_attention(&mut self) {
        if let Some(hwnd) = self.mcp.approval_notifications.attention_request.take() {
            crate::platform::windows::cancel_window_attention(hwnd);
        }
    }

    #[cfg(any(not(any(target_os = "macos", windows)), test))]
    fn cancel_mcp_approval_attention(&mut self) {
        let _ = self.mcp.approval_notifications.attention_request.take();
    }

    pub(crate) fn dismiss_mcp_approval_notifications(&mut self, cx: &mut Context<Self>) {
        self.cancel_mcp_approval_attention();
        let workspace_id = self.workspace_id;
        for token in self.mcp.approval_notifications.retire_all() {
            cx.dismiss_system_notification(&mcp_approval_notification_tag(workspace_id, &token))
                .detach();
        }
    }

    pub(crate) fn handle_mcp_approval_notification_response(
        &mut self,
        token: &str,
        action_id: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> McpApprovalNotificationEffect {
        let Some((request_id, approval_instance_id)) =
            self.mcp.approval_notifications.token_request(token)
        else {
            return McpApprovalNotificationEffect::Ignored;
        };
        if self
            .mcp
            .capabilities
            .external_approval_request(&request_id)
            .is_none_or(|approval| approval.approval_instance_id != approval_instance_id)
        {
            self.sync_mcp_approval_notifications(window, cx);
            return McpApprovalNotificationEffect::Ignored;
        }
        if self.mcp_approval_is_blocked() {
            return McpApprovalNotificationEffect::Ignored;
        }
        let Some((request_id, _)) = self.mcp.approval_notifications.consume_token(token) else {
            return McpApprovalNotificationEffect::Ignored;
        };
        cx.dismiss_system_notification(&mcp_approval_notification_tag(self.workspace_id, token))
            .detach();

        let effect = match action_id {
            None | Some(MCP_NOTIFICATION_ACTION_VIEW) => McpApprovalNotificationEffect::Reveal,
            Some(MCP_NOTIFICATION_ACTION_ALLOW_ONCE) => {
                self.respond_to_mcp_approval(&request_id, McpApprovalDecision::AllowOnce, cx);
                McpApprovalNotificationEffect::Resolved
            }
            Some(MCP_NOTIFICATION_ACTION_DENY) => {
                self.respond_to_mcp_approval(&request_id, McpApprovalDecision::Deny, cx);
                McpApprovalNotificationEffect::Resolved
            }
            Some(_) => McpApprovalNotificationEffect::Ignored,
        };
        if effect == McpApprovalNotificationEffect::Reveal {
            self.schedule_mcp_approval_dialog(window, cx);
        }
        self.sync_mcp_approval_notifications(window, cx);
        effect
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use nyaterm_core::WorkspaceId;
    use tokio_util::sync::CancellationToken;
    use uuid::Uuid;

    use super::{
        McpApprovalNotificationState, McpApprovalRequest, NOTIFICATION_TAG_PREFIX,
        mcp_approval_notification_tag, notification_body, parse_mcp_approval_notification_tag,
    };

    fn request(request_id: &str) -> McpApprovalRequest {
        McpApprovalRequest {
            request_id: request_id.into(),
            approval_instance_id: format!("instance-{request_id}"),
            client: "Cursor".into(),
            capability: "terminal.execute".into(),
            target: Some("prod".into()),
            parameter_summary: "echo hello".into(),
            risk_level: "medium".into(),
            destructive: false,
            allow_session: true,
        }
    }

    #[test]
    fn notification_tags_round_trip_workspace_and_token() {
        let workspace = WorkspaceId(Uuid::new_v4());
        let tag = mcp_approval_notification_tag(workspace, "token-1");
        assert_eq!(
            parse_mcp_approval_notification_tag(&tag),
            Some((workspace, "token-1".to_owned()))
        );
        assert!(parse_mcp_approval_notification_tag("other:tag").is_none());
        assert!(
            parse_mcp_approval_notification_tag(&format!(
                "{NOTIFICATION_TAG_PREFIX}not-a-uuid:token"
            ))
            .is_none()
        );
    }

    #[test]
    fn notification_tokens_are_single_use_and_cancelled_tokens_do_not_resolve() {
        let cancellation = CancellationToken::new();
        let mut state = McpApprovalNotificationState::default();
        let (token, created) = state.ensure_token(&request("req-1"), &cancellation);
        assert!(created);
        assert_eq!(
            state.consume_token(&token),
            Some(("req-1".to_owned(), "instance-req-1".to_owned()))
        );
        assert!(state.consume_token(&token).is_none());

        let (replacement_token, replacement_created) =
            state.ensure_token(&request("req-1"), &cancellation);
        assert!(!replacement_created);
        assert_eq!(replacement_token, token);

        cancellation.cancel();
        let current = CancellationToken::new();
        let (new_token, new_created) = state.ensure_token(&request("req-1"), &current);
        assert!(new_created);
        assert_ne!(new_token, token);
    }

    #[test]
    fn invalid_notification_entries_are_retired_for_dismissal() {
        let cancellation = CancellationToken::new();
        let mut state = McpApprovalNotificationState::default();
        let (first, _) = state.ensure_token(&request("req-1"), &cancellation);
        let (second, _) = state.ensure_token(&request("req-2"), &cancellation);
        let valid = HashMap::from([("req-2".to_owned(), "instance-req-2".to_owned())]);
        assert_eq!(state.retire_invalid(&valid), vec![first]);
        assert_eq!(
            state.entries.keys().cloned().collect::<Vec<_>>(),
            vec![second]
        );
    }

    #[test]
    fn a_reused_request_id_does_not_validate_the_previous_approval_instance() {
        let cancellation = CancellationToken::new();
        let mut state = McpApprovalNotificationState::default();
        let (old_token, _) = state.ensure_token(&request("req-1"), &cancellation);
        let mut replacement = request("req-1");
        replacement.approval_instance_id = "replacement-instance".into();
        let valid = HashMap::from([("req-1".to_owned(), "replacement-instance".to_owned())]);

        assert_eq!(state.retire_invalid(&valid), vec![old_token.clone()]);
        let (new_token, created) = state.ensure_token(&replacement, &cancellation);
        assert!(created);
        assert_ne!(new_token, old_token);
        assert!(state.consume_token(&old_token).is_none());
    }

    #[test]
    fn notification_body_contains_context_without_parameters_and_strips_control_characters() {
        crate::preload_i18n().expect("catalog");
        let mut request = request("req-1");
        request.client = "bad\u{7}\nclient".into();
        request.parameter_summary = "echo hello\u{1b}[0m".into();
        let body = notification_body(&request);
        assert!(body.contains("bad  client"));
        assert!(body.contains("terminal.execute"));
        assert!(!body.contains("prod"));
        assert!(!body.contains("echo hello"));
    }
}
