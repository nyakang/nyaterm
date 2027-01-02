use crate::features::session::session_runtime::start::config::SshSessionConfigBuildContext;
use crate::features::session::session_runtime::start::config::credentials::{
    ftp_login_from_auth, inline_connection_password, load_ssh_connection_password_with_context,
    saved_connection_password_id, stored_connection_password_id, telnet_account_reference_id,
};
use crate::features::session::session_runtime::start::config::ssh::build_ssh_session_config_with_context;
use crate::features::session::{
    AgentPromptBroker, CredentialPromptBroker, HostKeyPromptBroker, NativeOtpProvider,
};
use crate::test_support::{TestConfigDir, blocking_test_store};
use nyaterm_core::{
    AiExecutionProfile, ConnectionAuth, ConnectionType, SavedConnection, SecretString,
    SftpCwdFollowMode, SftpSettings, SshAlgorithmMode, SshAlgorithmPreferences, SshProfile,
    SshTerminalType,
};
use nyaterm_files::ftp::FtpLogin;
use nyaterm_store::StoreDomain;
use nyaterm_transport::SshSessionProfile;
use std::path::Path;
use std::sync::Arc;

fn unique_temp_dir(name: &str) -> TestConfigDir {
    TestConfigDir::new(&format!("nyaterm-desktop-{name}"))
}

fn test_ssh_build_context(root: &Path) -> SshSessionConfigBuildContext {
    let store = blocking_test_store(root);
    SshSessionConfigBuildContext {
        relay_policy: Default::default(),
        attempt: Default::default(),
        store: store.clone(),
        host_key_policy: "accept".to_string(),
        persist_known_hosts: true,
        x11_display: String::new(),
        default_encoding: "UTF-8".to_string(),
        terminal_shell_integration: true,
        keep_alive_interval_secs: 30,
        keep_alive_mode: Default::default(),
        host_key_prompts: Arc::new(HostKeyPromptBroker::default()),
        credential_prompts: Arc::new(CredentialPromptBroker::default()),
        agent_prompts: Arc::new(AgentPromptBroker::default()),
        security_keys: Default::default(),
        otp_provider: Arc::new(NativeOtpProvider::new(store)),
    }
}

#[test]
fn connection_test_trust_is_read_only_for_every_protocol_and_jump_level() {
    use nyaterm_transport::{SshHostKey, SshHostKeyDecision, TelnetSessionConfig};
    let dir = unique_temp_dir("test-route-trust");
    let mut context = test_ssh_build_context(dir.path());
    context.persist_known_hosts = false;
    for (id, next) in [("jump-a", Some("jump-b")), ("jump-b", None)] {
        let connection: SavedConnection = serde_json::from_value(serde_json::json!({
            "id":id, "name":id, "type":"ssh", "host":id, "username":"user",
            "auth":{"mode":"none"}, "network":{"proxy_jump_id":next}
        }))
        .unwrap();
        context
            .store
            .request_mutation_fn(StoreDomain::Connections, move |store| {
                store.save_connection(&connection)
            })
            .unwrap();
    }
    // A stored key must not be replaced, and a new host must not be inserted.
    context
        .store
        .request_mutation_fn(StoreDomain::Security, |store| {
            store.upsert_known_host("jump-a ssh-ed25519 AAAA")
        })
        .unwrap();
    let before = context
        .store
        .request_fn(StoreDomain::Security, |store| {
            store.render_known_hosts_export()
        })
        .unwrap();
    for protocol in ["ssh", "mosh", "telnet", "rdp", "vnc", "spice"] {
        let connection: SavedConnection = serde_json::from_value(serde_json::json!({
            "id":"draft", "name":"draft", "type":protocol, "host":"destination",
            "endpoint":{"host":"destination", "port":5900},
            "username":"user", "auth":{"mode":"none"}, "network":{"proxy_jump_id":"jump-a"}
        }))
        .unwrap();
        let config = if matches!(protocol, "ssh" | "mosh") {
            context.build_config(&connection).unwrap()
        } else if protocol == "telnet" {
            let mut telnet = TelnetSessionConfig::default();
            context
                .prepare_telnet_network(&connection, &mut telnet)
                .unwrap();
            *telnet.proxy_jump.unwrap()
        } else {
            // Both SPICE's enabled transports and RDP/VNC use this route builder.
            context
                .network_route_config(&connection, "destination".into(), 3389)
                .unwrap()
                .jump
                .unwrap()
        };
        let mut current = Some(&config);
        while let Some(config) = current {
            let key = SshHostKey {
                host: config.host.clone(),
                port: config.port,
                host_identifier: config.host.clone(),
                key_type: "ssh-ed25519".into(),
                key_base64: "BBBB".into(),
                fingerprint: "test-fingerprint".into(),
            };
            assert_eq!(
                config
                    .host_key_verifier
                    .as_ref()
                    .unwrap()
                    .verify(&key)
                    .unwrap(),
                SshHostKeyDecision::Accept
            );
            current = config.proxy_jump.as_deref();
        }
    }
    let after = context
        .store
        .request_fn(StoreDomain::Security, |store| {
            store.render_known_hosts_export()
        })
        .unwrap();
    assert_eq!(
        serde_json::to_value(before).unwrap(),
        serde_json::to_value(after).unwrap()
    );
    // The ordinary connection path still persists trust.
    context.persist_known_hosts = true;
    let connection: SavedConnection = serde_json::from_value(serde_json::json!({"id":"ordinary", "name":"ordinary", "type":"ssh", "host":"ordinary", "auth":{"mode":"none"}})).unwrap();
    let config = context.build_config(&connection).unwrap();
    let key = SshHostKey {
        host: "ordinary".into(),
        port: 22,
        host_identifier: "ordinary".into(),
        key_type: "ssh-ed25519".into(),
        key_base64: "BBBB".into(),
        fingerprint: "test".into(),
    };
    config.host_key_verifier.unwrap().verify(&key).unwrap();
    assert!(matches!(
        context
            .store
            .request_fn(StoreDomain::Security, |store| store.check_known_host(
                "ordinary",
                "ssh-ed25519",
                "BBBB"
            ))
            .unwrap(),
        nyaterm_store::KnownHostCheck::Match
    ));
}

#[test]
fn telnet_network_preparation_loads_shared_routes_and_reports_invalid_references() {
    use nyaterm_transport::TelnetSessionConfig;
    let dir = unique_temp_dir("telnet-route-preparation");
    let context = test_ssh_build_context(dir.path());
    context
        .store
        .request_fn(StoreDomain::Tunnels, |store| {
            store.replace_proxies(&[nyaterm_core::ProxyConfig {
                id: "proxy".into(),
                name: "Proxy".into(),
                host: "127.0.0.1".into(),
                port: 1080,
                ..Default::default()
            }])
        })
        .unwrap();
    for json in [
        serde_json::json!({"id":"jump", "name":"Jump", "type":"ssh", "host":"jump.internal", "username":"user", "auth":{"mode":"none"}, "network":{"proxy_id":"proxy", "host_key_alias":"jump-alias"}}),
        serde_json::json!({"id":"not-ssh", "name":"Telnet", "type":"telnet", "host":"device.internal"}),
        serde_json::json!({"id":"cycle-a", "name":"A", "type":"ssh", "host":"a.internal", "username":"user", "auth":{"mode":"none"}, "network":{"proxy_jump_id":"cycle-b"}}),
        serde_json::json!({"id":"cycle-b", "name":"B", "type":"ssh", "host":"b.internal", "username":"user", "auth":{"mode":"none"}, "network":{"proxy_jump_id":"cycle-a"}}),
    ] {
        let connection: SavedConnection = serde_json::from_value(json).unwrap();
        context
            .store
            .request_fn(StoreDomain::Connections, move |store| {
                store.save_connection(&connection)
            })
            .unwrap();
    }
    for (network, error) in [
        (
            serde_json::json!({"proxy_id":"missing"}),
            Some("was not found"),
        ),
        (
            serde_json::json!({"proxy_jump_id":"missing"}),
            Some("was not found"),
        ),
        (
            serde_json::json!({"proxy_jump_id":"not-ssh"}),
            Some("Only SSH"),
        ),
        (
            serde_json::json!({"proxy_jump_id":"cycle-a"}),
            Some("cycle"),
        ),
        (serde_json::json!({"proxy_id":"proxy"}), None),
        (
            serde_json::json!({"proxy_id":"missing", "proxy_jump_id":"jump"}),
            None,
        ),
    ] {
        let connection: SavedConnection = serde_json::from_value(serde_json::json!({
            "id":"telnet", "name":"Telnet", "type":"telnet", "host":"device.internal", "network":network
        })).unwrap();
        let mut config = TelnetSessionConfig::default();
        let result = context.prepare_telnet_network(&connection, &mut config);
        if let Some(error) = error {
            assert!(result.unwrap_err().contains(error));
        } else {
            result.unwrap();
            if let Some(jump) = config.proxy_jump {
                assert!(config.proxy.is_none());
                assert_eq!(jump.host_key_alias.as_deref(), Some("jump-alias"));
                assert!(jump.proxy.is_some());
                assert!(jump.host_key_verifier.is_some());
                assert!(jump.credential_provider.is_some());
            } else {
                assert!(config.proxy.is_some());
            }
        }
    }
    context.attempt.cancel();
    let connection: SavedConnection = serde_json::from_value(serde_json::json!({"id":"cancelled", "name":"Cancelled", "type":"telnet", "host":"device.internal"})).unwrap();
    assert!(
        context
            .prepare_telnet_network(&connection, &mut TelnetSessionConfig::default())
            .unwrap_err()
            .contains("cancelled")
    );
}

#[test]
fn ssh_password_loader_uses_decrypted_inline_password() {
    let dir = unique_temp_dir("ssh-inline-password");
    let context = test_ssh_build_context(dir.path());
    let auth = ConnectionAuth {
        mode: "password".to_string(),
        password: Some("secret".to_string().into()),
        has_password: false,
        ..ConnectionAuth::default()
    };

    let password = load_ssh_connection_password_with_context(&context, &auth).unwrap();

    assert_eq!(password.as_deref(), Some("secret"));
}

#[test]
fn ssh_password_loader_resolves_saved_password_id() {
    let dir = unique_temp_dir("ssh-password-id");
    let context = test_ssh_build_context(dir.path());
    let password_id = context
        .store
        .request_fn(StoreDomain::Security, |store| {
            store.save_password(nyaterm_core::SavedPassword {
                sort_order: 0,
                username: String::new(),
                id: "pw-1".to_string(),
                name: "Primary".to_string(),
                password: Some("stored-secret".to_string().into()),
                has_password: false,
            })
        })
        .expect("save password");
    let auth = ConnectionAuth {
        mode: "password".to_string(),
        password_id: Some(password_id),
        ..ConnectionAuth::default()
    };

    let password = load_ssh_connection_password_with_context(&context, &auth).unwrap();

    assert_eq!(password.as_deref(), Some("stored-secret"));
}

#[test]
fn non_ssh_password_selection_never_treats_locked_values_as_plaintext() {
    let inline = ConnectionAuth {
        mode: "password".to_string(),
        password: Some("plain-secret".to_string().into()),
        password_id: Some("pw-inline".to_string()),
        has_password: false,
        ..ConnectionAuth::default()
    };
    assert_eq!(
        inline_connection_password(Some(&inline)).as_deref(),
        Some("plain-secret")
    );
    assert_eq!(stored_connection_password_id(Some(&inline)), None);

    let locked = ConnectionAuth {
        mode: "password".to_string(),
        password: Some("masked-or-encrypted".to_string().into()),
        password_id: Some("pw-stored".to_string()),
        has_password: true,
        ..ConnectionAuth::default()
    };
    assert_eq!(inline_connection_password(Some(&locked)), None);
    assert_eq!(
        stored_connection_password_id(Some(&locked)).as_deref(),
        Some("pw-stored")
    );
}

#[test]
fn ssh_password_loader_rejects_locked_inline_password() {
    let dir = unique_temp_dir("ssh-locked-password");
    let context = test_ssh_build_context(dir.path());
    let auth = ConnectionAuth {
        mode: "password".to_string(),
        password: Some("encrypted".to_string().into()),
        has_password: true,
        ..ConnectionAuth::default()
    };

    let error = load_ssh_connection_password_with_context(&context, &auth).unwrap_err();

    assert!(error.contains("locked"));
}

#[test]
fn ssh_session_config_uses_only_selected_credentials_after_reload_and_for_jump_hosts() {
    let dir = unique_temp_dir("ssh-inactive-credentials");
    let context = test_ssh_build_context(dir.path());
    context
        .store
        .request_fn(StoreDomain::Security, |store| {
            store.save_ssh_key(
                serde_json::from_value(serde_json::json!({
                    "id":"fixture-key", "name":"Fixture key", "key":"fixture-key-data"
                }))
                .unwrap(),
            )
        })
        .unwrap();
    for mode in ["password", "key", "agent", "none"] {
        for locked in [false, true] {
            if mode == "password" && locked {
                continue;
            }
            let saved: SavedConnection = serde_json::from_value(serde_json::json!({
                "id":"jump", "name":"Jump", "type":"ssh", "host":"jump.example.test", "username":"user",
                "auth":{"mode":mode, "password_source":"connection", "password":if locked { "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=" } else { "fixture-password" }, "has_password":locked, "key_id":"fixture-key"}
            })).unwrap();
            let to_save = saved.clone();
            context
                .store
                .request_fn(StoreDomain::Connections, move |store| {
                    store.save_connection(&to_save)
                })
                .unwrap();
            // The builder must read the newly selected mode instead of stale reconnect state.
            let mut stale = saved;
            stale.auth.as_mut().unwrap().mode = "password".into();
            let config =
                build_ssh_session_config_with_context(&stale, &mut Vec::new(), &context).unwrap();
            assert_eq!(
                config.password.as_deref(),
                (mode == "password").then_some("fixture-password")
            );
            assert_eq!(config.key_auth.is_some(), mode == "key");
            assert_eq!(config.agent_auth, mode == "agent");
            assert_eq!(config.allow_none_auth, mode == "none");

            let parent: SavedConnection = serde_json::from_value(serde_json::json!({
                "id":"parent", "name":"Parent", "type":"ssh", "host":"parent.example.test", "username":"user",
                "auth":{"mode":"none"}, "network":{"proxy_jump_id":"jump"}
            })).unwrap();
            let parent =
                build_ssh_session_config_with_context(&parent, &mut Vec::new(), &context).unwrap();
            assert!(Arc::ptr_eq(
                parent.security_keys.as_ref().unwrap(),
                &context.security_keys,
            ));
            let jump = parent.proxy_jump.unwrap();
            assert!(Arc::ptr_eq(
                jump.security_keys.as_ref().unwrap(),
                &context.security_keys,
            ));
            assert_eq!(
                jump.password.as_deref(),
                (mode == "password").then_some("fixture-password")
            );
            assert_eq!(jump.key_auth.is_some(), mode == "key");
            assert_eq!(jump.agent_auth, mode == "agent");
            assert_eq!(jump.allow_none_auth, mode == "none");
        }
    }
}

#[test]
fn ftp_saved_password_ids_load_connection_and_account_credentials() {
    use nyaterm_core::models::credentials::ConnectionPasswordSource;

    let connection = |auth: ConnectionAuth| SavedConnection {
        extensions: Default::default(),
        tags: Vec::new(),
        id: "ftp-1".to_string(),
        name: "FTP".to_string(),
        config: ConnectionType::Ftp {
            host: "example.com".to_string(),
            port: 21,
            username: "user".to_string(),
            initial_directory: String::new(),
            local_initial_directory: String::new(),
            passive_mode: "auto".to_string(),
            ftp_filename_encoding_mode: "auto".to_string(),
            ftp_filename_encoding: "UTF-8".to_string(),
            ftp_ascii_mode: false,
            ftp_security_mode: "none".to_string(),
            ftp_tls_version: "auto".to_string(),
            connect_timeout_ms: 15_000,
        },
        group_id: None,
        description: None,
        tree_order: None,
        sort_order: 0,
        icon: None,
        icon_auto_detect: None,
        auth: Some(auth),
        recording: None,
        ssh_algorithms: None,
        allow_short_rsa_host_keys: false,
        ssh_compatibility_mode: false,
        ssh_profile: Default::default(),
        terminal_type: None,
        sftp: Default::default(),
        network: None,
        post_login: None,
        asset: None,
        created_at_ms: None,
        updated_at_ms: None,
        last_used_at_ms: None,
    };

    let direct = connection(ConnectionAuth {
        mode: "password".to_string(),
        password_id: Some("connection-password".to_string()),
        password_source: Some(ConnectionPasswordSource::Connection),
        has_password: true,
        ..ConnectionAuth::default()
    });
    assert_eq!(
        saved_connection_password_id(&direct).as_deref(),
        Some("connection-password")
    );

    let account = connection(ConnectionAuth {
        mode: "password".to_string(),
        account_id: Some("account-password".to_string()),
        password_id: Some("account-password".to_string()),
        password_source: Some(ConnectionPasswordSource::Account),
        ..ConnectionAuth::default()
    });
    assert_eq!(
        saved_connection_password_id(&account).as_deref(),
        Some("account-password")
    );

    let account_id_only = connection(ConnectionAuth {
        mode: "password".to_string(),
        account_id: Some("account-only".to_string()),
        password_source: Some(ConnectionPasswordSource::Account),
        ..ConnectionAuth::default()
    });
    assert_eq!(
        saved_connection_password_id(&account_id_only).as_deref(),
        Some("account-only"),
        "FTP saved accounts must be loaded by account_id even without password_id"
    );

    let connection_source_with_stale_account = connection(ConnectionAuth {
        mode: "password".to_string(),
        account_id: Some("stale-account".to_string()),
        password_source: Some(ConnectionPasswordSource::Connection),
        ..ConnectionAuth::default()
    });
    assert_eq!(
        saved_connection_password_id(&connection_source_with_stale_account),
        None,
        "a connection-scoped password must not fall back to a stale account_id"
    );

    let connection_source_with_both_ids = connection(ConnectionAuth {
        mode: "password".to_string(),
        account_id: Some("stale-account".to_string()),
        password_id: Some("direct-password".to_string()),
        password_source: Some(ConnectionPasswordSource::Connection),
        ..ConnectionAuth::default()
    });
    assert_eq!(
        saved_connection_password_id(&connection_source_with_both_ids).as_deref(),
        Some("direct-password"),
        "connection-scoped auth must prefer password_id over a stale account_id"
    );
}

#[test]
fn non_ftp_saved_password_ids_use_account_ids_and_preserve_whitespace() {
    use nyaterm_core::models::credentials::ConnectionPasswordSource;

    let saved = |protocol: &str, auth: ConnectionAuth| -> SavedConnection {
        serde_json::from_value(serde_json::json!({
            "id": format!("{protocol}-1"),
            "name": protocol,
            "type": protocol,
            "host": "example.com",
            "port": 1,
            "auth": auth,
        }))
        .expect("saved connection fixture")
    };

    for protocol in ["telnet", "rdp", "vnc"] {
        let account_only = saved(
            protocol,
            ConnectionAuth {
                mode: "password".to_string(),
                account_id: Some("account-only".to_string()),
                password_source: Some(ConnectionPasswordSource::Account),
                ..ConnectionAuth::default()
            },
        );
        assert_eq!(
            saved_connection_password_id(&account_only).as_deref(),
            Some("account-only"),
            "{protocol}: account_id-only auth must load its saved account"
        );
    }
    let spice_account_only: SavedConnection = serde_json::from_value(serde_json::json!({
        "id": "spice-1",
        "name": "spice",
        "type": "spice",
        "endpoint": {"host": "example.com", "port": 5930},
        "settings": {"security": {"require_tls": false}},
        "auth": {
            "mode": "password",
            "account_id": "account-only",
            "password_source": "account"
        }
    }))
    .expect("SPICE saved connection fixture");
    assert_eq!(
        saved_connection_password_id(&spice_account_only).as_deref(),
        Some("account-only")
    );

    let whitespace = saved(
        "rdp",
        ConnectionAuth {
            mode: "password".to_string(),
            account_id: Some("stale-account".to_string()),
            password: Some("   ".to_string().into()),
            password_source: Some(ConnectionPasswordSource::Connection),
            ..ConnectionAuth::default()
        },
    );
    assert_eq!(
        saved_connection_password_id(&whitespace),
        None,
        "a whitespace inline password must win over a stale account reference"
    );
    assert_eq!(
        inline_connection_password(whitespace.auth.as_ref()).as_deref(),
        Some("   "),
        "whitespace is part of a secret"
    );
}

#[test]
fn telnet_mode_none_still_loads_its_account_username_reference() {
    let saved = |auth: serde_json::Value| -> SavedConnection {
        serde_json::from_value(serde_json::json!({
            "id": "telnet-mode-none",
            "name": "telnet",
            "type": "telnet",
            "host": "example.com",
            "port": 23,
            "username": "connection-user",
            "auth": auth,
        }))
        .expect("saved connection fixture")
    };

    let explicit = saved(serde_json::json!({
        "mode": "none",
        "account_id": " account "
    }));
    assert_eq!(
        saved_connection_password_id(&explicit).as_deref(),
        Some("account")
    );
    assert_eq!(
        telnet_account_reference_id(explicit.auth.as_ref().unwrap()),
        Some("account")
    );

    let legacy = saved(serde_json::json!({
        "mode": "none",
        "password_id": "legacy-account"
    }));
    assert_eq!(
        saved_connection_password_id(&legacy).as_deref(),
        Some("legacy-account")
    );
}

#[test]
fn telnet_connection_scoped_password_record_without_account_loads_direct_vault_id() {
    let connection: SavedConnection = serde_json::from_value(serde_json::json!({
        "id": "telnet-vault-only",
        "name": "telnet",
        "type": "telnet",
        "host": "example.com",
        "port": 23,
        "username": "connection-user",
        "auth": {
            "mode": "password",
            "password_source": "connection",
            "password_id": " direct-vault "
        },
    }))
    .expect("saved connection fixture");
    assert_eq!(
        telnet_account_reference_id(connection.auth.as_ref().unwrap()),
        None,
        "a password-only connection source is a vault record, not a username link"
    );
    assert_eq!(
        saved_connection_password_id(&connection).as_deref(),
        Some("direct-vault")
    );
}

#[test]
fn account_sourced_auth_ignores_retained_inline_password() {
    let auth = ConnectionAuth {
        mode: "password".into(),
        password_source: Some(nyaterm_core::models::credentials::ConnectionPasswordSource::Account),
        account_id: Some("account".into()),
        password: Some("stale-inline".into()),
        ..ConnectionAuth::default()
    };
    assert_eq!(inline_connection_password(Some(&auth)), None);
}

#[test]
fn telnet_connection_scoped_password_never_falls_back_to_account_password() {
    use nyaterm_core::models::credentials::DecryptedSavedPassword;

    let connection: SavedConnection = serde_json::from_value(serde_json::json!({
        "id": "telnet-1",
        "name": "telnet",
        "type": "telnet",
        "host": "example.com",
        "port": 23,
        "username": "connection-user",
        "auth": {
            "mode": "password",
            "account_id": "account",
            "password_id": "stale-vault",
            "password_source": "connection",
        },
    }))
    .expect("saved connection fixture");
    assert_eq!(
        saved_connection_password_id(&connection).as_deref(),
        Some("account"),
        "Telnet still loads its account for the username"
    );
    assert_eq!(
        inline_connection_password(connection.auth.as_ref()),
        None,
        "a connection-scoped Telnet session has no inline password"
    );

    let account = DecryptedSavedPassword {
        id: "account".into(),
        name: "Fixture account".into(),
        username: "account-user".into(),
        password: Some("account-secret".into()),
    };
    let (username, password) = connection
        .auth
        .unwrap()
        .resolve_account_auth("connection-user", Some(&account))
        .unwrap();
    assert_eq!(username, "account-user");
    assert_eq!(
        password, None,
        "connection-scoped auth must not use the account password"
    );
}

#[test]
fn ftp_login_from_auth_preserves_empty_and_whitespace_passwords() {
    let auth = ConnectionAuth {
        mode: "password".to_string(),
        ..ConnectionAuth::default()
    };

    let login =
        ftp_login_from_auth(Some(&auth), "ftp-user", None).expect("empty password is valid");
    let FtpLogin::Password { password, .. } = login else {
        panic!("password mode must stay a password login");
    };
    assert!(password.expose_secret().is_empty());

    let login = ftp_login_from_auth(Some(&auth), "ftp-user", Some(SecretString::from("   ")))
        .expect("whitespace is part of the secret");
    let FtpLogin::Password { password, .. } = login else {
        panic!("password mode must stay a password login");
    };
    assert_eq!(password.expose_secret(), "   ");

    let locked = ConnectionAuth {
        mode: "password".to_string(),
        has_password: true,
        ..ConnectionAuth::default()
    };
    assert_eq!(
        ftp_login_from_auth(Some(&locked), "ftp-user", None).unwrap_err(),
        nyaterm_i18n::t!("passwordManager.lockedConnectionPassword").to_string()
    );

    let anonymous = ConnectionAuth {
        mode: "none".to_string(),
        ..ConnectionAuth::default()
    };
    assert!(matches!(
        ftp_login_from_auth(Some(&anonymous), "", None).expect("anonymous login"),
        FtpLogin::Anonymous { .. }
    ));
}

#[test]
fn login_identity_policy_is_reloaded_for_ssh_mosh_and_each_jump_host() {
    use nyaterm_core::models::connection::agent_auth::SshAgentAuthPolicy;
    let dir = unique_temp_dir("ssh-login-policy");
    let context = test_ssh_build_context(dir.path());
    let jump_policy = SshAgentAuthPolicy::Allowlist {
        fingerprints: vec![format!("SHA256:{}", "A".repeat(43))],
    };
    let target_policy = SshAgentAuthPolicy::Allowlist {
        fingerprints: vec![format!("SHA256:{}A", "B".repeat(42))],
    };
    let jump: SavedConnection = serde_json::from_value(serde_json::json!({
        "id":"jump-policy", "name":"Jump", "type":"ssh", "host":"jump.example.test", "username":"test",
        "auth":{"mode":"agent"}, "auth_agent_policy":jump_policy
    })).unwrap();
    context
        .store
        .request_fn(StoreDomain::Connections, move |store| {
            store.save_connection(&jump)
        })
        .unwrap();
    for kind in ["ssh", "mosh", "et"] {
        let saved: SavedConnection = serde_json::from_value(serde_json::json!({
            "id":"target-policy", "name":"Target", "type":kind, "host":"target.example.test", "username":"test",
            "auth":{"mode":"agent"}, "auth_agent_policy":target_policy,
            "network":{"proxy_jump_id":"jump-policy"}
        })).unwrap();
        let copy = saved.clone();
        context
            .store
            .request_fn(StoreDomain::Connections, move |store| {
                store.save_connection(&copy)
            })
            .unwrap();
        let mut stale = saved;
        match &mut stale.config {
            ConnectionType::Ssh {
                auth_agent_policy, ..
            }
            | ConnectionType::Et {
                auth_agent_policy, ..
            }
            | ConnectionType::Mosh {
                auth_agent_policy, ..
            } => *auth_agent_policy = SshAgentAuthPolicy::All,
            _ => unreachable!(),
        }
        let config =
            build_ssh_session_config_with_context(&stale, &mut Vec::new(), &context).unwrap();
        assert_eq!(config.agent_auth_policy, target_policy);
        assert!(config.agent_auth);
        let jump = config.proxy_jump.as_ref().unwrap();
        assert_eq!(jump.agent_auth_policy, jump_policy);
        assert!(jump.agent_auth);
    }
}

#[test]
fn ssh_shells_can_receive_later_docker_relay_changes() {
    let dir = unique_temp_dir("relay-opt-in");
    let context = test_ssh_build_context(dir.path());
    context
        .relay_policy
        .publish(nyaterm_core::models::settings::DockerRelaySettings {
            enabled: true,
            ..Default::default()
        });
    for mode in ["auto", "disabled", "direct", "relay"] {
        let connection: SavedConnection = serde_json::from_value(serde_json::json!({
            "id":"test","name":"SSH","type":"ssh","host":"example.test","username":"user","auth":{"mode":"none"},
            "docker_relay_strategy":mode
        })).unwrap();
        let config =
            build_ssh_session_config_with_context(&connection, &mut Vec::new(), &context).unwrap();
        assert!(config.docker_relay.is_some());
    }
}

#[test]
fn ssh_session_config_uses_context_keep_alive_interval() {
    let dir = unique_temp_dir("ssh-keepalive");
    let mut context = test_ssh_build_context(dir.path());
    context.keep_alive_interval_secs = 45;
    let connection = SavedConnection {
        extensions: Default::default(),
        tags: Vec::new(),
        id: "conn-1".to_string(),
        name: "SSH".to_string(),
        config: ConnectionType::Ssh {
            host: "example.com".to_string(),
            port: 22,
            username: "user".to_string(),
            backspace_mode: "del".to_string(),
            ai_execution_profile: AiExecutionProfile::Posix,
            x11_forwarding: false,
            auth_agent_endpoint: None,
            auth_agent_policy: Default::default(),
            agent_forwarding_config: None,
            legacy_agent_forwarding: None,
            encoding: String::new(),
            dynamic_tab_title: false,
        },
        group_id: None,
        description: None,
        tree_order: None,
        sort_order: 0,
        icon: None,
        icon_auto_detect: None,
        auth: Some(ConnectionAuth {
            mode: "none".to_string(),
            ..ConnectionAuth::default()
        }),
        recording: None,
        ssh_algorithms: None,
        allow_short_rsa_host_keys: false,
        ssh_compatibility_mode: false,
        ssh_profile: Default::default(),
        terminal_type: None,
        sftp: Default::default(),
        network: None,
        post_login: None,
        asset: None,
        created_at_ms: None,
        updated_at_ms: None,
        last_used_at_ms: None,
    };

    let config =
        build_ssh_session_config_with_context(&connection, &mut Vec::new(), &context).unwrap();

    assert_eq!(config.keep_alive_interval_secs, 45);
}

#[test]
fn ssh_session_config_maps_encoding_algorithms_and_sftp_settings() {
    let dir = unique_temp_dir("ssh-mapping");
    let mut context = test_ssh_build_context(dir.path());
    context.default_encoding = "GB18030".to_string();
    let mut connection = SavedConnection {
        extensions: Default::default(),
        tags: Vec::new(),
        id: "conn-1".to_string(),
        name: "SSH".to_string(),
        config: ConnectionType::Ssh {
            host: "example.com".to_string(),
            port: 22,
            username: "user".to_string(),
            backspace_mode: "del".to_string(),
            ai_execution_profile: AiExecutionProfile::Posix,
            x11_forwarding: false,
            auth_agent_endpoint: None,
            auth_agent_policy: Default::default(),
            agent_forwarding_config: None,
            legacy_agent_forwarding: None,
            encoding: String::new(),
            dynamic_tab_title: false,
        },
        group_id: None,
        description: None,
        tree_order: None,
        sort_order: 0,
        icon: None,
        icon_auto_detect: None,
        auth: Some(ConnectionAuth {
            mode: "none".to_string(),
            ..ConnectionAuth::default()
        }),
        recording: None,
        ssh_algorithms: Some(SshAlgorithmPreferences {
            mode: SshAlgorithmMode::Secure,
            ..Default::default()
        }),
        allow_short_rsa_host_keys: false,
        ssh_compatibility_mode: false,
        ssh_profile: SshProfile::NetworkDevice,
        terminal_type: None,
        sftp: SftpSettings {
            compatibility_mode: false,
            pipeline_depth: None,
            extra: Default::default(),
            enabled: true,
            cwd_follow_mode: SftpCwdFollowMode::RcFile,
            shell_detection_timeout_ms: 5000,
            filename_encoding: "GBK".to_string(),
        },
        network: None,
        post_login: None,
        asset: None,
        created_at_ms: None,
        updated_at_ms: None,
        last_used_at_ms: None,
    };

    let config =
        build_ssh_session_config_with_context(&connection, &mut Vec::new(), &context).unwrap();

    assert_eq!(config.encoding, "GB18030");
    assert_eq!(
        config
            .ssh_algorithms
            .as_ref()
            .map(|preferences| preferences.mode),
        Some(nyaterm_transport::SshAlgorithmMode::Secure)
    );
    assert!(config.sftp.enabled);
    assert_eq!(
        config.sftp.cwd_follow_mode,
        nyaterm_transport::SftpCwdFollowMode::RcFile
    );
    assert_eq!(config.sftp.shell_detection_timeout_ms, 5000);
    assert_eq!(config.sftp.filename_encoding, "GBK");
    assert_eq!(config.profile, SshSessionProfile::NetworkDevice);
    assert_eq!(config.term, "vt100");
    assert!(!config.remote_file_browser_enabled());
    assert!(!config.remote_stats_enabled());

    connection.terminal_type = Some(SshTerminalType::Ansi);
    let explicit =
        build_ssh_session_config_with_context(&connection, &mut Vec::new(), &context).unwrap();
    assert_eq!(explicit.term, "ansi");
    for profile in [SshProfile::Standard, SshProfile::NetworkDevice] {
        connection.ssh_profile = profile;
        for enabled in [false, true] {
            connection.ssh_compatibility_mode = enabled;
            let config =
                build_ssh_session_config_with_context(&connection, &mut Vec::new(), &context)
                    .unwrap();
            assert_eq!(config.ssh_compatibility_mode, enabled);
            assert_eq!(
                config.remote_stats_enabled(),
                !enabled && profile == SshProfile::Standard
            );
            assert_eq!(
                config.remote_file_browser_enabled(),
                profile == SshProfile::Standard
            );
        }
    }
}
