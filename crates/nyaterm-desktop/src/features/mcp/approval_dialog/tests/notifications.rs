use gpui::{AppContext as _, Entity, TestAppContext, VisualTestContext, px, size};
use nyaterm_mcp_protocol::tool;
use serde_json::json;
use tokio::sync::oneshot;

use super::{host, queue};
use crate::features::NyaTermApp;
use crate::features::capability_runtime::terminal_execution::TerminalExecutionPolicy;
use crate::features::mcp::McpApprovalDecision;
use crate::features::mcp::approval_notifications::{
    MCP_NOTIFICATION_ACTION_DENY, McpApprovalNotificationEffect,
    parse_mcp_approval_notification_tag,
};
use crate::test_support::{TestAppCleanup, TestConfigDir};

fn post_notification(app: &Entity<NyaTermApp>, cx: &mut VisualTestContext) -> String {
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.schedule_mcp_approval_notification_sync(cx)
        })
    });
    cx.run_until_parked();
    let shown = cx.platform().shown_system_notifications();
    parse_mcp_approval_notification_tag(&shown.last().unwrap().tag)
        .unwrap()
        .1
}

#[test]
fn mcp_notification_activation_invalidates_old_actions_without_reposting() {
    let directory = TestConfigDir::new("nyaterm-mcp-notification-focus");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, ref mut vcx, _) = host(&mut cx, directory.path());
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.observe_mcp_approval_notification_activation(window, cx);
        })
    });
    let mut reply = queue(&app, vcx, "one", "echo fixture", true);
    vcx.deactivate_window();
    let token = post_notification(&app, vcx);
    for _ in 0..3 {
        vcx.update(|window, _| window.activate_window());
        vcx.run_until_parked();
        vcx.deactivate_window();
        vcx.run_until_parked();
    }
    assert_eq!(vcx.platform().shown_system_notifications().len(), 1);
    let effect = vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.handle_mcp_approval_notification_response(
                &token,
                Some(MCP_NOTIFICATION_ACTION_DENY),
                window,
                cx,
            )
        })
    });
    assert_eq!(effect, McpApprovalNotificationEffect::Ignored);
    assert!(matches!(
        reply.try_recv(),
        Err(oneshot::error::TryRecvError::Empty)
    ));
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.respond_to_mcp_approval("one", McpApprovalDecision::Deny, cx);
        })
    });
    let _second = queue(&app, vcx, "two", "echo second", true);
    post_notification(&app, vcx);
    assert_eq!(vcx.platform().shown_system_notifications().len(), 2);
}

#[test]
fn mcp_notification_lock_dismisses_without_redrawing_and_unknown_actions_preserve_token() {
    let directory = TestConfigDir::new("nyaterm-mcp-notification-lock");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, ref mut vcx, _) = host(&mut cx, directory.path());
    let _reply = queue(&app, vcx, "one", "echo fixture", true);
    vcx.deactivate_window();
    let token = post_notification(&app, vcx);
    let unknown = vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.handle_mcp_approval_notification_response(&token, Some("unknown"), window, cx)
        })
    });
    assert_eq!(unknown, McpApprovalNotificationEffect::Ignored);
    assert_eq!(vcx.platform().delivered_system_notifications().len(), 1);
    let valid = vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.handle_mcp_approval_notification_response(
                &token,
                Some(MCP_NOTIFICATION_ACTION_DENY),
                window,
                cx,
            )
        })
    });
    assert_eq!(valid, McpApprovalNotificationEffect::Resolved);
    let _second = queue(&app, vcx, "two", "echo fixture", true);
    let token = post_notification(&app, vcx);
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.apply_shared_screen_lock(true, window, cx);
        })
    });
    vcx.run_until_parked();
    assert!(vcx.platform().delivered_system_notifications().is_empty());
    let stale = vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.handle_mcp_approval_notification_response(
                &token,
                Some(MCP_NOTIFICATION_ACTION_DENY),
                window,
                cx,
            )
        })
    });
    assert_eq!(stale, McpApprovalNotificationEffect::Ignored);
}

#[test]
fn mcp_notification_controller_routes_allow_once_to_owning_workspace_and_rejects_replay() {
    use crate::app_shell::{AppShellStartup, DesktopController, DesktopControllerGlobal};
    use crate::features::mcp::approval_notifications::MCP_NOTIFICATION_ACTION_ALLOW_ONCE;
    use gpui::{EmptyView, SystemNotificationResponse};
    use nyaterm_core::{AppRuntime, RuntimeMode, WorkspaceId};

    let directory = TestConfigDir::new("nyaterm-mcp-notification-controller");
    let workspace_directory = TestConfigDir::new("nyaterm-mcp-notification-workspace");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let runtime = AppRuntime::from_parts_for_test(
        RuntimeMode::Portable,
        directory.path().into(),
        directory.join("controller"),
        directory.join("logs"),
        directory.join("cache"),
        None,
    );
    let startup = AppShellStartup::prepare(&runtime);
    let controller = cx.new(|cx| DesktopController::new(runtime, startup, cx));
    let (app, ref mut vcx, _) = host(&mut cx, workspace_directory.path());
    // Match production startup: components install a default callback before
    // the application takes ownership of system-notification routing.
    vcx.update(|_, cx| {
        cx.set_global(DesktopControllerGlobal(controller.clone()));
        crate::app_shell::init(cx);
    });
    let workspace = WorkspaceId::new();
    let handle = vcx.update(|window, _| window.window_handle());
    let shell = controller.update(vcx, |controller, cx| {
        controller.register_tab_drag_test_workspace(workspace, app.clone(), handle, cx)
    });
    vcx.update(|_, cx| app.update(cx, |app, _| app.set_workspace_identity(workspace, 0)));
    let mut reply = queue(&app, vcx, "one", "unused", true);
    vcx.update(|_, cx| {
        app.update(cx, |app, _| {
            app.mcp.ephemeral_generations.lock().unwrap().insert(
                "fixture-generation".into(),
                TerminalExecutionPolicy {
                    background: false,
                    max_lines: 100,
                }
                .into(),
            );
            let pending = app
                .mcp
                .capabilities
                .pending_approvals
                .get_mut("one")
                .unwrap();
            pending.request.tool = tool::SESSION_GET.into();
            pending.request.arguments = json!({"sessionId":"s"});
            pending.approval.capability = tool::SESSION_GET.into();
        })
    });
    vcx.deactivate_window();
    post_notification(&app, vcx);
    // A different active window must not receive the approval or steal its routing.
    let other = vcx
        .cx
        .open_window(size(px(300.), px(200.)), |_, _| EmptyView);
    other
        .update(vcx, |_, window, _| window.activate_window())
        .unwrap();
    let notification = vcx
        .platform()
        .shown_system_notifications()
        .last()
        .unwrap()
        .clone();
    let response = SystemNotificationResponse {
        tag: notification.tag,
        action_id: Some(MCP_NOTIFICATION_ACTION_ALLOW_ONCE.into()),
    };
    vcx.platform()
        .simulate_system_notification_response(response.clone());
    vcx.run_until_parked();
    assert!(reply.try_recv().unwrap().is_ok());
    assert!(vcx.update(|_, cx| app.read(cx).mcp.capabilities.session_grants.is_empty()));
    let mut replacement = queue(&app, vcx, "one", "replacement", true);
    vcx.platform()
        .simulate_system_notification_response(response);
    vcx.run_until_parked();
    assert!(matches!(
        replacement.try_recv(),
        Err(oneshot::error::TryRecvError::Empty)
    ));
    post_notification(&app, vcx);
    let view = vcx
        .platform()
        .shown_system_notifications()
        .last()
        .unwrap()
        .clone();
    vcx.platform()
        .simulate_system_notification_response(SystemNotificationResponse {
            tag: view.tag,
            action_id: None,
        });
    vcx.run_until_parked();
    assert_eq!(vcx.update(|_, cx| cx.active_window()), Some(handle));
    assert!(matches!(
        replacement.try_recv(),
        Err(oneshot::error::TryRecvError::Empty)
    ));
    drop(shell);
}

#[test]
fn mcp_notification_disabled_setting_and_cancelled_request_reject_queued_actions() {
    for cancel in [false, true] {
        let directory = TestConfigDir::new("nyaterm-mcp-notification-invalidated");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let (app, ref mut vcx, _) = host(&mut cx, directory.path());
        let mut reply = queue(&app, vcx, "one", "echo fixture", true);
        vcx.deactivate_window();
        let token = post_notification(&app, vcx);
        let result = vcx.update(|window, cx| {
            app.update(cx, |app, cx| {
                // Deliver in the same update, before any scheduled notification cleanup.
                if cancel {
                    app.mcp
                        .capabilities
                        .external_approval_view("one")
                        .unwrap()
                        .cancellation
                        .cancel();
                } else {
                    app.ai.toggle_settings_mcp_system_notification();
                }
                app.handle_mcp_approval_notification_response(
                    &token,
                    Some(MCP_NOTIFICATION_ACTION_DENY),
                    window,
                    cx,
                )
            })
        });
        assert_eq!(result, McpApprovalNotificationEffect::Ignored);
        assert!(matches!(
            reply.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        ));
    }
}
