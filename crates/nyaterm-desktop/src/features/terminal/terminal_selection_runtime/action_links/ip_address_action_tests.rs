use gpui::TestAppContext;
use nyaterm_core::ActionLinksMatcherSettings;
use nyaterm_core::action_links::find_action_links;
use nyaterm_core::models::connection_batch::ConnectionBatchKind;

use crate::action_links::{ActionLinkNetworkTool, ActionLinkPlatform, ActionLinkTarget};
use crate::features::test_support::app_with_visible_local_session;
use crate::test_support::{TestAppCleanup, TestConfigDir};

fn ip_item(value: &str) -> nyaterm_core::action_links::ActionLinkMatch {
    let mut items = find_action_links(value, &ActionLinksMatcherSettings::default(), true);
    items.remove(0)
}

#[gpui::test]
fn a_bare_ip_offers_network_tools_then_one_action_per_protocol(cx: &mut TestAppContext) {
    let root = TestConfigDir::new("nyaterm-action-link-ip-actions");
    let _cleanup = TestAppCleanup::new(cx);
    let app = app_with_visible_local_session(cx, root.path(), "s1");
    app.update(cx, |app, _| {
        let item = ip_item("10.0.0.5");
        let actions = app.action_link_actions_for_match(&item, ActionLinkPlatform::default());
        assert_eq!(
            actions
                .iter()
                .map(|action| action.id.as_str())
                .collect::<Vec<_>>(),
            [
                // The "Network tools" group, in menu order.
                "net-ping",
                "net-host-scan",
                "net-port-scan",
                // The "Connections" group, one row per protocol.
                "conn-ssh-new",
                "conn-telnet-new",
                "conn-ftp-new",
                "conn-rdp-new",
                "conn-vnc-new",
                "conn-spice-new",
                "conn-browser-new",
                // The plain command one-liners.
                "ping",
                "traceroute",
                "ssh",
                "curl-http",
            ]
        );
        // The sweep tools cover the whole /24 ...
        assert!(matches!(
            &actions[0].target,
            ActionLinkTarget::OpenNetworkTool {
                tool: ActionLinkNetworkTool::Ping,
                target,
            } if target == "10.0.0.0/24"
        ));
        assert!(matches!(
            &actions[1].target,
            ActionLinkTarget::OpenNetworkTool {
                tool: ActionLinkNetworkTool::HostScan,
                target,
            } if target == "10.0.0.0/24"
        ));
        // ... while the port scan keeps to the address itself.
        assert!(matches!(
            &actions[2].target,
            ActionLinkTarget::OpenNetworkTool {
                tool: ActionLinkNetworkTool::PortScan,
                target,
            } if target == "10.0.0.5"
        ));
        // The labels the group rows show are localized, not the core spellings.
        assert_eq!(actions[0].label, "Ping 10.0.0.0/24");
        assert_eq!(actions[1].label, "Host scan 10.0.0.0/24");
        assert_eq!(actions[2].label, "Port scan 10.0.0.5");
        // Each connection action uses its protocol's default port.
        assert!(matches!(
            &actions[3].target,
            ActionLinkTarget::OpenConnection {
                kind: ConnectionBatchKind::Ssh,
                port: 22,
                existing: None,
                ..
            }
        ));
        assert!(matches!(
            &actions[9].target,
            ActionLinkTarget::OpenConnection {
                kind: ConnectionBatchKind::Browser,
                port: 443,
                existing: None,
                ..
            }
        ));
        // The plain ping command stays the only modifier-click default.
        assert_eq!(
            actions
                .iter()
                .filter(|action| action.is_default)
                .map(|action| action.id.as_str())
                .collect::<Vec<_>>(),
            ["ping"]
        );
    });
}

#[gpui::test]
fn a_saved_connection_only_rewrites_its_own_protocol_action(cx: &mut TestAppContext) {
    let root = TestConfigDir::new("nyaterm-action-link-ip-saved");
    let _cleanup = TestAppCleanup::new(cx);
    let app = app_with_visible_local_session(cx, root.path(), "s1");
    app.update(cx, |app, _| {
        let saved: nyaterm_core::SavedConnection = serde_json::from_value(serde_json::json!({
            "id": "nas",
            "name": "nas",
            "type": "ssh",
            "host": "10.0.0.5",
            "port": 22,
            "username": "root",
        }))
        .expect("saved connection fixture");
        app.connection_state.replace_loaded(vec![saved], Vec::new());

        let item = ip_item("10.0.0.5");
        let actions = app.action_link_actions_for_match(&item, ActionLinkPlatform::default());
        let open = actions
            .iter()
            .find(|action| action.id == "conn-ssh-open")
            .expect("the saved ssh connection becomes an open action");
        assert!(matches!(
            &open.target,
            ActionLinkTarget::OpenConnection {
                existing: Some(name),
                port: 22,
                ..
            } if name == "nas"
        ));
        assert!(open.label.contains("nas"));
        assert!(!open.is_default);
        // The other protocols still offer a fresh connection.
        for id in [
            "conn-telnet-new",
            "conn-ftp-new",
            "conn-rdp-new",
            "conn-vnc-new",
            "conn-spice-new",
            "conn-browser-new",
        ] {
            let action = actions
                .iter()
                .find(|action| action.id == id)
                .unwrap_or_else(|| panic!("{id} should still be offered"));
            assert!(matches!(
                &action.target,
                ActionLinkTarget::OpenConnection { existing: None, .. }
            ));
        }
        assert!(
            actions.iter().all(|action| action.id != "conn-ssh-new"),
            "the ssh protocol must not be offered twice"
        );
    });
}

#[gpui::test]
fn only_one_menu_group_opens_at_a_time(cx: &mut TestAppContext) {
    let root = TestConfigDir::new("nyaterm-action-link-submenu-toggle");
    let _cleanup = TestAppCleanup::new(cx);
    let app = app_with_visible_local_session(cx, root.path(), "s1");
    app.update(cx, |app, cx| {
        assert_eq!(app.terminal.menus.action_link_submenu, None);
        app.toggle_action_link_submenu("network", cx);
        assert_eq!(
            app.terminal.menus.action_link_submenu.as_deref(),
            Some("network")
        );
        // Opening the other group switches instead of stacking two levels.
        app.toggle_action_link_submenu("connections", cx);
        assert_eq!(
            app.terminal.menus.action_link_submenu.as_deref(),
            Some("connections")
        );
        // Clicking the open row again closes its level.
        app.toggle_action_link_submenu("connections", cx);
        assert_eq!(app.terminal.menus.action_link_submenu, None);
    });
}
