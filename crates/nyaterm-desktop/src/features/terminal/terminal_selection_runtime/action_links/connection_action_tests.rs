use gpui::TestAppContext;
use nyaterm_core::ActionLinksMatcherSettings;
use nyaterm_core::action_links::find_action_links;

use crate::action_links::{ActionLinkPlatform, ActionLinkTarget};
use crate::features::test_support::app_with_visible_local_session;
use crate::test_support::{TestAppCleanup, TestConfigDir};

fn host_port_item(value: &str) -> nyaterm_core::action_links::ActionLinkMatch {
    let mut items = find_action_links(value, &ActionLinksMatcherSettings::default(), true);
    items.remove(0)
}

#[gpui::test]
fn a_host_port_link_offers_a_new_connection_and_keeps_the_command_default(cx: &mut TestAppContext) {
    let root = TestConfigDir::new("nyaterm-action-link-connection-new");
    let _cleanup = TestAppCleanup::new(cx);
    let app = app_with_visible_local_session(cx, root.path(), "s1");
    app.update(cx, |app, _| {
        let item = host_port_item("10.0.0.5:23");
        let actions = app.action_link_actions_for_match(&item, ActionLinkPlatform::default());
        assert_eq!(actions[0].id, "conn-new");
        assert!(matches!(
            &actions[0].target,
            ActionLinkTarget::OpenConnection {
                kind: nyaterm_core::models::connection_batch::ConnectionBatchKind::Telnet,
                existing: None,
                port: 23,
                ..
            }
        ));
        // The command stays the modifier-click default.
        let default = actions.iter().find(|action| action.is_default);
        assert_eq!(default.map(|action| action.id.as_str()), Some("curl-http"));
        assert_eq!(actions.iter().filter(|action| action.is_default).count(), 1);
    });
}

#[gpui::test]
fn a_host_port_link_opens_the_saved_connection_on_that_endpoint(cx: &mut TestAppContext) {
    let root = TestConfigDir::new("nyaterm-action-link-connection-saved");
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

        let item = host_port_item("10.0.0.5:22");
        let actions = app.action_link_actions_for_match(&item, ActionLinkPlatform::default());
        assert_eq!(actions[0].id, "conn-open");
        assert!(matches!(
            &actions[0].target,
            ActionLinkTarget::OpenConnection {
                existing: Some(name),
                port: 22,
                ..
            } if name == "nas"
        ));
        assert!(!actions[0].is_default);
    });
}

#[gpui::test]
fn a_port_without_a_connection_kind_adds_no_connection_action(cx: &mut TestAppContext) {
    let root = TestConfigDir::new("nyaterm-action-link-connection-unknown");
    let _cleanup = TestAppCleanup::new(cx);
    let app = app_with_visible_local_session(cx, root.path(), "s1");
    app.update(cx, |app, _| {
        let item = host_port_item("10.0.0.5:8000");
        let actions = app.action_link_actions_for_match(&item, ActionLinkPlatform::default());
        assert!(actions.iter().all(|action| action.id != "conn-new"));
        assert!(actions.iter().all(|action| action.id != "conn-open"));
    });
}
