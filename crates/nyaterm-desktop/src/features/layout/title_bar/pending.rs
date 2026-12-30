use gpui::{AnyElement, Context, IntoElement, Window, div, px};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaDropdownMenu, NyaMenuItem};

use crate::features::NyaTermApp;
use crate::features::ai::AiPendingScope;
use crate::models::NavItem;

impl NyaTermApp {
    pub(in crate::features) fn workspace_pending_ai_scopes(&self) -> Vec<AiPendingScope> {
        self.ai
            .pending_scope_candidates()
            .into_iter()
            .filter_map(|mut scope| {
                if let Some(run_id) = &scope.native_run_id {
                    scope.approvals += self
                        .mcp
                        .capabilities
                        .native_approval_count(run_id, &scope.ai_session_id);
                }
                (scope.approvals + scope.questions != 0).then_some(scope)
            })
            .collect()
    }

    pub(in crate::features) fn workspace_pending_count(&self) -> usize {
        self.workspace_pending_ai_scopes()
            .iter()
            .map(|scope| scope.approvals + scope.questions)
            .sum::<usize>()
            + self.mcp_pending_approval_requests().len()
    }

    pub(in crate::features) fn workspace_pending_control(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let count = self.workspace_pending_count();
        if count == 0 {
            return div().into_any_element();
        }
        let owner = cx.weak_entity();
        NyaDropdownMenu::new("workspace-pending-requests")
            .label(t!("workspaceLayout.pendingRequests", count = count))
            .icon("icons/ai.svg")
            .min_width(px(240.))
            .items_dynamic(move |_, cx| {
                owner
                    .update(cx, |app, cx| {
                        let mut items = Vec::new();
                        for scope in app.workspace_pending_ai_scopes() {
                            let owner_label = scope
                                .scope
                                .strip_prefix("terminal:")
                                .and_then(|id| app.session.display_name(id))
                                .unwrap_or_else(|| {
                                    t!("workspaceLayout.pendingUnbound").to_string()
                                });
                            let mut details = Vec::new();
                            if scope.approvals > 0 {
                                details.push(
                                    t!("workspaceLayout.pendingApprovals", count = scope.approvals)
                                        .to_string(),
                                );
                            }
                            if scope.questions > 0 {
                                details.push(
                                    t!("workspaceLayout.pendingQuestions", count = scope.questions)
                                        .to_string(),
                                );
                            }
                            items.push(
                                NyaMenuItem::action(format!(
                                    "{owner_label} · {}",
                                    details.join(" · ")
                                ))
                                .on_click(cx.listener(
                                    move |app, _, window, cx| {
                                        app.reveal_workspace_pending_scope(&scope, window, cx);
                                    },
                                )),
                            );
                        }
                        let external = app.mcp_pending_approval_requests().len();
                        if external > 0 {
                            items.push(
                                NyaMenuItem::action(t!(
                                    "workspaceLayout.pendingExternal",
                                    count = external
                                ))
                                .on_click(cx.listener(
                                    |app, _, window, cx| {
                                        app.schedule_mcp_approval_dialog(window, cx);
                                    },
                                )),
                            );
                        }
                        items
                    })
                    .unwrap_or_default()
            })
            .into_any_element()
    }

    pub(in crate::features) fn reveal_workspace_pending_scope(
        &mut self,
        requested: &AiPendingScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Menu entries are immutable projections. Revalidate before changing focus.
        if !self.workspace_pending_ai_scopes().iter().any(|scope| {
            scope.scope == requested.scope && scope.ai_session_id == requested.ai_session_id
        }) {
            return;
        }
        if let Some(session_id) = requested.scope.strip_prefix("terminal:")
            && self.session.has_session(session_id)
        {
            self.select_session(session_id.to_string(), cx);
        }
        self.ai.switch_visible_scope(&requested.scope);
        let draft = self.ai.chat_prompt_draft().to_string();
        self.reset_text_input("ai.chat.prompt", &draft, cx);
        self.ai.close_history();
        self.ensure_panel_open(NavItem::AiAssistant, cx);
        self.flush_ai_panel_snapshot(cx);
        self.ai_panel
            .update(cx, |panel, cx| panel.reveal_pending_request(window, cx));
        cx.notify();
    }
}
