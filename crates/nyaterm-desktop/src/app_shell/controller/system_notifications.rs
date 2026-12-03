use gpui::{App, SystemNotificationResponse};

use crate::app_shell::{DesktopController, DesktopControllerGlobal};
use crate::features::shell::tray::show_window;
use crate::features::{McpApprovalNotificationEffect, parse_mcp_approval_notification_tag};

pub(crate) fn init(cx: &mut App) {
    cx.on_system_notification_response(|response, cx| {
        // Resolve ownership after the current update has released all entity borrows.
        // Closing may start between delivery and this deferred callback.
        // The platform callback is outside GPUI's effect cycle; spawn an update
        // so delivery also works when no window is producing frames.
        cx.spawn(async move |cx| {
            cx.update(move |cx| {
                let Some(global) = cx.try_global::<DesktopControllerGlobal>() else {
                    return;
                };
                let controller = global.0.clone();
                let Some((handle, app, token)) =
                    controller.read(cx).notification_target(&response, cx)
                else {
                    return;
                };
                let effect = handle.update(cx, |_, window, cx| {
                    app.update(cx, |app, cx| {
                        app.handle_mcp_approval_notification_response(
                            &token,
                            response.action_id.as_deref(),
                            window,
                            cx,
                        )
                    })
                });
                if matches!(effect, Ok(McpApprovalNotificationEffect::Reveal)) {
                    let _ = handle.update(cx, |_, window, cx| show_window(window, cx));
                }
            });
        })
        .detach();
    });
}

impl DesktopController {
    fn notification_target(
        &self,
        response: &SystemNotificationResponse,
        cx: &App,
    ) -> Option<(
        gpui::AnyWindowHandle,
        gpui::Entity<crate::features::NyaTermApp>,
        String,
    )> {
        let (workspace_id, token) = parse_mcp_approval_notification_tag(&response.tag)?;
        if self.process_quitting
            || self.screen_locked
            || self.closing_workspaces.contains(&workspace_id)
        {
            return None;
        }
        let entry = self.windows.get(&workspace_id)?;
        let app = entry.shell.upgrade()?.read(cx).app.clone()?;
        Some((entry.handle, app, token))
    }
}
