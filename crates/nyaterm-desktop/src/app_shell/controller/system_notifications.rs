use gpui::{App, SystemNotificationResponse};

use crate::app_shell::{DesktopController, DesktopControllerGlobal};
use crate::features::shell::tray::show_window;
use crate::features::{McpApprovalNotificationEffect, parse_mcp_approval_notification_tag};

pub(crate) fn init(cx: &mut App) {
    cx.on_system_notification_response(|response, cx| {
        let Some(global) = cx.try_global::<DesktopControllerGlobal>() else {
            return;
        };
        let controller = global.0.clone();
        controller.update(cx, |controller, cx| {
            controller.handle_system_notification_response(response, cx)
        });
    });
}

impl DesktopController {
    fn handle_system_notification_response(
        &mut self,
        response: SystemNotificationResponse,
        cx: &mut gpui::Context<Self>,
    ) {
        let Some((workspace_id, token)) = parse_mcp_approval_notification_tag(&response.tag) else {
            return;
        };
        if self.closing_workspaces.contains(&workspace_id) {
            return;
        }
        let Some((handle, app)) = self.windows.get(&workspace_id).and_then(|entry| {
            entry
                .shell
                .upgrade()
                .and_then(|shell| shell.read(cx).app.clone())
                .map(|app| (entry.handle, app))
        }) else {
            return;
        };
        let action_id = response.action_id.clone();
        // Notification delivery can occur inside another window/entity update. Defer
        // the decision so the controller borrow is released before entering the app.
        cx.defer(move |cx| {
            let effect = handle.update(cx, |_, window, cx| {
                app.update(cx, |app, cx| {
                    app.handle_mcp_approval_notification_response(
                        &token,
                        action_id.as_deref(),
                        window,
                        cx,
                    )
                })
            });
            if matches!(effect, Ok(McpApprovalNotificationEffect::Reveal)) {
                let _ = handle.update(cx, |_, window, cx| show_window(window, cx));
            }
        });
    }
}
