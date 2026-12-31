use super::{NetworkPageState, ProfileDraft, invalidate_group};
use crate::models::{
    NetworkGroupEditorState, NetworkProxyEditorField, NetworkProxyEditorState, NetworkTab,
    NetworkTunnelEditorField, NetworkTunnelEditorState,
};
use std::collections::HashSet;
#[test]
fn network_tunnel_editor_field_filters_ports_and_clears_error() {
    let mut tunnel_editor = Some(NetworkTunnelEditorState {
        focused_field: NetworkTunnelEditorField::Name,
        listen_port: String::new(),
        error: Some("stale validation".to_string()),
        ..network_tunnel_editor("tunnel-a")
    });

    assert!(
        tunnel_editor
            .as_mut()
            .unwrap()
            .edit(NetworkTunnelEditorField::ListenPort, "8x0")
    );

    let editor = tunnel_editor.expect("tunnel editor remains open");
    assert_eq!(editor.listen_port, "80");
    assert_eq!(editor.error, None);
}

#[test]
fn network_tunnel_type_selection_resets_hidden_dynamic_focus() {
    let mut tunnel_editor = Some(NetworkTunnelEditorState {
        tunnel_type: "remote".to_string(),
        focused_field: NetworkTunnelEditorField::TargetPort,
        error: Some("stale validation".to_string()),
        ..network_tunnel_editor("tunnel-a")
    });

    tunnel_editor.as_mut().unwrap().set_type("dynamic");

    let editor = tunnel_editor.expect("tunnel editor remains open");
    assert_eq!(editor.tunnel_type, "dynamic");
    assert_eq!(editor.focused_field, NetworkTunnelEditorField::ListenPort);
    assert_eq!(editor.error, None);
}

#[test]
fn network_tunnel_selects_connection_group_and_flags() {
    let mut tunnel_editor = Some(NetworkTunnelEditorState {
        connection_id: Some("conn-a".to_string()),
        group_id: None,
        auto_open: false,
        bind_address: "0.0.0.0".to_string(),
        error: Some("stale validation".to_string()),
        ..network_tunnel_editor("tunnel-a")
    });

    let mut draft = ProfileDraft::Tunnel(tunnel_editor.take().unwrap());
    draft.set_group(Some("group-a".into()));
    let ProfileDraft::Tunnel(mut editor) = draft else {
        unreachable!()
    };
    editor.set_connection(Some("conn-b".into()));
    assert!(editor.edit(NetworkTunnelEditorField::BindAddress, "192.168.1.20"));
    editor.toggle_auto_open();
    assert_eq!(editor.connection_id.as_deref(), Some("conn-b"));
    assert_eq!(editor.group_id.as_deref(), Some("group-a"));
    assert_eq!(editor.bind_address, "192.168.1.20");
    assert!(editor.auto_open);
    assert_eq!(editor.error, None);
}

#[test]
fn network_proxy_editor_field_filters_port_and_preserves_password_draft() {
    let mut proxy_editor = Some(NetworkProxyEditorState {
        focused_field: NetworkProxyEditorField::Port,
        port: String::new(),
        password: "draft-password".to_string().into(),
        existing_password: Some("existing-password".to_string().into()),
        error: Some("stale validation".to_string()),
        ..network_proxy_editor("proxy-a")
    });

    assert!(
        proxy_editor
            .as_mut()
            .unwrap()
            .edit(NetworkProxyEditorField::Port, "1x2")
    );

    let editor = proxy_editor.expect("proxy editor remains open");
    assert_eq!(editor.port, "12");
    assert_eq!(editor.password.expose_secret(), "draft-password");
    assert_eq!(
        editor.existing_password.as_deref(),
        Some("existing-password")
    );
    assert_eq!(editor.error, None);
}

#[test]
fn network_proxy_protocol_selection_resets_hidden_focus() {
    let mut proxy_editor = Some(NetworkProxyEditorState {
        protocol: "http".to_string(),
        focused_field: NetworkProxyEditorField::Password,
        error: Some("stale validation".to_string()),
        ..network_proxy_editor("proxy-a")
    });

    proxy_editor.as_mut().unwrap().set_protocol("proxycommand");

    let editor = proxy_editor.expect("proxy editor remains open");
    assert_eq!(editor.protocol, "proxycommand");
    assert_eq!(editor.focused_field, NetworkProxyEditorField::Command);
    assert_eq!(editor.error, None);
}

#[test]
fn remove_network_item_references_clears_only_matching_tab_and_id() {
    let mut tunnel_editor = Some(ProfileDraft::Tunnel(network_tunnel_editor("one")));
    let mut proxy_editor = Some(ProfileDraft::Proxy(network_proxy_editor("one")));

    assert!(ProfileDraft::invalidate(
        &mut tunnel_editor,
        NetworkTab::Tunnels,
        &["one".into()]
    ));
    assert!(!ProfileDraft::invalidate(
        &mut proxy_editor,
        NetworkTab::Tunnels,
        &["one".into()]
    ));

    assert_eq!(tunnel_editor, None);
    assert_eq!(
        proxy_editor,
        Some(ProfileDraft::Proxy(network_proxy_editor("one")))
    );
}

#[test]
fn remove_network_group_references_clears_matching_group_state() {
    let mut group_editor = Some(NetworkGroupEditorState {
        tab: NetworkTab::Tunnels,
        id: Some("group-a".to_string()),
        name: "Group A".to_string(),
        error: Some("stale".to_string()),
    });
    let mut page = NetworkPageState {
        expanded_sections: HashSet::from([
            "tunnel:group-a".to_string(),
            "proxy:group-a".to_string(),
            "tunnel:group-b".to_string(),
        ]),
        ..Default::default()
    };

    assert!(invalidate_group(
        &mut group_editor,
        NetworkTab::Tunnels,
        "group-a"
    ));
    page.remove_group(NetworkTab::Tunnels, "group-a");

    assert_eq!(group_editor, None);
    assert_eq!(
        page.expanded_sections,
        HashSet::from(["proxy:group-a".to_string(), "tunnel:group-b".to_string()])
    );
}

#[test]
fn remove_network_group_and_item_references_clears_deleted_child_state() {
    let mut group_editor = Some(NetworkGroupEditorState {
        tab: NetworkTab::Proxies,
        id: Some("group-a".to_string()),
        name: "Group A".to_string(),
        error: None,
    });
    let mut page = NetworkPageState {
        expanded_sections: HashSet::from(["proxy:group-a".to_string()]),
        ..Default::default()
    };
    let mut tunnel_editor = Some(ProfileDraft::Tunnel(network_tunnel_editor("proxy-a")));
    let mut proxy_editor = Some(ProfileDraft::Proxy(network_proxy_editor("proxy-a")));

    assert!(invalidate_group(
        &mut group_editor,
        NetworkTab::Proxies,
        "group-a"
    ));
    page.remove_group(NetworkTab::Proxies, "group-a");
    assert!(!ProfileDraft::invalidate(
        &mut tunnel_editor,
        NetworkTab::Proxies,
        &["proxy-a".into()]
    ));
    assert!(ProfileDraft::invalidate(
        &mut proxy_editor,
        NetworkTab::Proxies,
        &["proxy-a".into()]
    ));

    assert_eq!(group_editor, None);
    assert!(page.expanded_sections.is_empty());
    assert_eq!(proxy_editor, None);
    assert_eq!(
        tunnel_editor,
        Some(ProfileDraft::Tunnel(network_tunnel_editor("proxy-a")))
    );
}

#[test]
fn clear_network_tunnel_editor_closes_active_draft() {
    let mut tunnel_editor = Some(ProfileDraft::Tunnel(network_tunnel_editor("tunnel-a")));

    assert!(!ProfileDraft::invalidate(
        &mut tunnel_editor,
        NetworkTab::Tunnels,
        &["other".into()]
    ));
    assert!(ProfileDraft::invalidate(
        &mut tunnel_editor,
        NetworkTab::Tunnels,
        &["tunnel-a".into()]
    ));

    assert_eq!(tunnel_editor, None);
}

#[test]
fn set_network_tunnel_editor_error_updates_active_editor() {
    let mut tunnel_editor = Some(ProfileDraft::Tunnel(network_tunnel_editor("tunnel-a")));

    tunnel_editor
        .as_mut()
        .unwrap()
        .set_error(Some("Tunnel name is required".to_string()));
    let Some(ProfileDraft::Tunnel(editor)) = tunnel_editor else {
        panic!()
    };

    assert_eq!(editor.error, Some("Tunnel name is required".to_string()));
}

#[test]
fn clear_network_proxy_editor_clears_secret_draft() {
    let mut proxy_editor = Some(ProfileDraft::Proxy(network_proxy_editor("proxy-a")));

    assert!(!ProfileDraft::invalidate(
        &mut proxy_editor,
        NetworkTab::Proxies,
        &["other".into()]
    ));
    assert!(ProfileDraft::invalidate(
        &mut proxy_editor,
        NetworkTab::Proxies,
        &["proxy-a".into()]
    ));

    assert_eq!(proxy_editor, None);
}

#[test]
fn set_network_proxy_editor_error_updates_active_editor() {
    let mut proxy_editor = Some(ProfileDraft::Proxy(network_proxy_editor("proxy-a")));

    proxy_editor
        .as_mut()
        .unwrap()
        .set_error(Some("Proxy host is required".to_string()));
    let Some(ProfileDraft::Proxy(editor)) = proxy_editor else {
        panic!()
    };

    assert_eq!(editor.error, Some("Proxy host is required".to_string()));
}

fn network_tunnel_editor(id: &str) -> NetworkTunnelEditorState {
    NetworkTunnelEditorState {
        is_copy: false,
        id: Some(id.to_string()),
        is_open: false,
        name: "Tunnel".to_string(),
        tunnel_type: "local".to_string(),
        connection_id: Some("conn".to_string()),
        listen_port: "8080".to_string(),
        target_host: "127.0.0.1".to_string(),
        target_port: "80".to_string(),
        auto_open: false,
        bind_address: "127.0.0.1".to_string(),
        group_id: None,
        focused_field: NetworkTunnelEditorField::Name,
        error: None,
    }
}

fn network_proxy_editor(id: &str) -> NetworkProxyEditorState {
    NetworkProxyEditorState {
        id: Some(id.to_string()),
        name: "Proxy".to_string(),
        protocol: "socks5".to_string(),
        host: "127.0.0.1".to_string(),
        port: "1080".to_string(),
        command: String::new(),
        username: String::new(),
        password: "draft-password".to_string().into(),
        existing_password: Some("existing-password".to_string().into()),
        password_id: None,
        group_id: None,
        focused_field: NetworkProxyEditorField::Name,
        error: None,
    }
}

#[test]
fn tunnel_submission_rechecks_connection_group_ports_and_dynamic_target() {
    let mut editor = network_tunnel_editor("one");
    editor.group_id = Some("removed".into());
    assert_eq!(
        editor.validated(|_| false, |_| true).unwrap_err(),
        "Selected SSH connection is missing"
    );
    editor.listen_port = "65536".into();
    assert!(editor.validated(|_| true, |_| true).is_err());
    editor.listen_port = "65535".into();
    editor.target_port = "0".into();
    assert!(editor.validated(|_| true, |_| true).is_err());
    editor.set_type("dynamic");
    editor.bind_address = "::1".into();
    let config = editor.validated(|id| id == "conn", |_| false).unwrap();
    assert!(config.bind_localhost);
    assert_eq!(config.group_id, None);
    assert_eq!(config.target_port, 0);
    assert_eq!(config.target_host, "127.0.0.1");
}

#[test]
fn proxy_submission_keeps_credential_reference_until_password_replaced() {
    let mut editor = NetworkProxyEditorState::from_proxy(
        nyaterm_core::ProxyConfig {
            password_id: Some("ref".into()),
            name: "Example".into(),
            host: "example.invalid".into(),
            port: 1080,
            ..Default::default()
        },
        Some("one".into()),
    );
    let saved = editor.validated(|_| false).unwrap();
    assert_eq!(saved.password_id.as_deref(), Some("ref"));
    assert!(saved.password.is_none());
    assert!(!editor.edit(NetworkProxyEditorField::Password, "replacement"));
    let saved = editor.validated(|_| false).unwrap();
    assert!(saved.password_id.is_none());
    assert!(saved.password.as_deref() == Some("replacement"));
    let mut editor = NetworkProxyEditorState::from_proxy(saved, Some("one".into()));
    assert!(editor.password.is_empty());
    editor.set_protocol("proxycommand");
    assert!(editor.validated(|_| true).is_err());
    editor.edit(NetworkProxyEditorField::Command, " command ");
    let saved = editor.validated(|_| false).unwrap();
    assert_eq!(saved.command.as_deref(), Some("command"));
    assert!(saved.password.as_deref() == Some("replacement"));
}
