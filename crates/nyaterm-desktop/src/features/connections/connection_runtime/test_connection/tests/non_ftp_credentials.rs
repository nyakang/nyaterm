use gpui::TestAppContext;
use nyaterm_core::models::credentials::{PasswordUpdate, SavedPassword};
use nyaterm_core::models::sessions::SavedConnection;
use nyaterm_store::StoreDomain;
use serde_json::json;

use crate::features::connections::connection_runtime::test_connection::credentials::connection_credentials_from_draft;
use crate::features::test_support::app_with_visible_local_session;
use crate::test_support::{TestAppCleanup, TestConfigDir};

#[test]
fn non_ftp_test_connection_rejects_missing_credentials_and_loads_locked_records() {
    let root = TestConfigDir::new("nyaterm-non-ftp-test-credential-errors");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "existing");
    let context = app.update(&mut cx, |app, _| app.ssh_session_config_build_context());
    let (account, empty) = context
        .store
        .request_fn(StoreDomain::Security, |store| {
            let account = store.save_password_with_update(
                SavedPassword {
                    id: String::new(),
                    name: "RDP account fixture".into(),
                    username: "account-user".into(),
                    password: None,
                    sort_order: 0,
                    has_password: false,
                },
                PasswordUpdate::Replace("   ".into()),
            )?;
            let empty = store.save_password(SavedPassword {
                id: String::new(),
                name: "Empty vault fixture".into(),
                username: "unused".into(),
                password: None,
                sort_order: 0,
                has_password: false,
            })?;
            Ok((account, empty))
        })
        .unwrap();

    let call = |auth: serde_json::Value| {
        let connection: SavedConnection = serde_json::from_value(json!({
            "id": "rdp-fixture",
            "name": "rdp",
            "type": "rdp",
            "host": "127.0.0.1",
            "port": 3389,
            "username": "connection-user",
            "auth": auth,
        }))
        .unwrap();
        connection_credentials_from_draft(&connection, "connection-user", &context)
    };

    let missing = nyaterm_i18n::t!("passwordManager.missingAccount").to_string();
    for auth in [
        json!({"mode": "password", "password_source": "account"}),
        json!({"mode": "password", "password_source": "account", "password": "stale"}),
        json!({"mode": "password", "password_source": "account", "account_id": "missing-account"}),
    ] {
        assert_eq!(call(auth).unwrap_err(), missing);
    }

    let locked = nyaterm_i18n::t!("passwordManager.lockedConnectionPassword").to_string();
    for password_id in ["missing-vault".to_string(), empty.clone()] {
        assert_eq!(
            call(json!({
                "mode": "password",
                "password_source": "connection",
                "password_id": password_id,
            }))
            .unwrap_err(),
            locked
        );
    }
    assert_eq!(
        call(json!({
            "mode": "password",
            "password_source": "connection",
            "password": "masked-ciphertext",
            "has_password": true,
        }))
        .unwrap_err(),
        locked
    );
    assert_eq!(
        call(json!({
            "mode": "password",
            "password_source": "account",
            "account_id": empty,
        }))
        .unwrap_err(),
        nyaterm_i18n::t!("passwordManager.emptyOrLockedPassword").to_string()
    );

    // A locked inline value is never sent as plaintext; its record is loaded.
    let (_, password) = call(json!({
        "mode": "password",
        "password_source": "connection",
        "password_id": format!(" {account} "),
        "password": "masked-ciphertext",
        "has_password": true,
    }))
    .unwrap();
    assert_eq!(password.as_deref(), Some("   "));

    // An explicit account source must ignore a stale inline value.
    let (username, password) = call(json!({
        "mode": "password",
        "password_source": "account",
        "account_id": account,
        "password": "stale",
    }))
    .unwrap();
    assert_eq!(username, "connection-user");
    assert_eq!(password.as_deref(), Some("   "));
}

#[test]
fn non_ftp_test_connection_loads_account_password_and_keeps_connection_username() {
    let root = TestConfigDir::new("nyaterm-non-ftp-test-credentials");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "existing");
    let context = app.update(&mut cx, |app, _| app.ssh_session_config_build_context());
    let (account, direct_vault) = context
        .store
        .request_fn(StoreDomain::Security, |store| {
            let account = store.save_password_with_update(
                SavedPassword {
                    id: String::new(),
                    name: "RDP account fixture".into(),
                    username: "account-user".into(),
                    password: None,
                    sort_order: 0,
                    has_password: false,
                },
                PasswordUpdate::Replace("   ".into()),
            )?;
            let direct_vault = store.save_password_with_update(
                SavedPassword {
                    id: String::new(),
                    name: "Vault connection fixture".into(),
                    username: String::new(),
                    password: None,
                    sort_order: 0,
                    has_password: false,
                },
                PasswordUpdate::Replace(" \t ".into()),
            )?;
            Ok((account, direct_vault))
        })
        .unwrap();

    for (protocol, port) in [("rdp", 3389), ("vnc", 5900)] {
        let connection: SavedConnection = serde_json::from_value(json!({
            "id": format!("{protocol}-fixture"),
            "name": protocol,
            "type": protocol,
            "host": "127.0.0.1",
            "port": port,
            "username": "connection-user",
            "auth": {"mode": "password", "account_id": account},
        }))
        .unwrap();
        let (username, password) =
            connection_credentials_from_draft(&connection, "connection-user", &context).unwrap();
        assert_eq!(username, "connection-user");
        assert_eq!(password.as_deref(), Some("   "), "{protocol}");
    }

    let telnet: SavedConnection = serde_json::from_value(json!({
        "id": "telnet-fixture",
        "name": "telnet",
        "type": "telnet",
        "host": "127.0.0.1",
        "port": 23,
        "username": "connection-user",
        "auth": {"mode": "password", "account_id": account},
    }))
    .unwrap();
    let (username, password) =
        connection_credentials_from_draft(&telnet, "connection-user", &context).unwrap();
    assert_eq!(username, "account-user");
    assert_eq!(password.as_deref(), Some("   "));

    let telnet_direct: SavedConnection = serde_json::from_value(json!({
        "id": "telnet-direct",
        "name": "telnet direct",
        "type": "telnet",
        "host": "127.0.0.1",
        "port": 23,
        "username": "connection-user",
        "auth": {
            "mode": "password",
            "password_source": "connection",
            "account_id": account,
            "password": "direct",
        },
    }))
    .unwrap();
    let (username, password) =
        connection_credentials_from_draft(&telnet_direct, "connection-user", &context).unwrap();
    assert_eq!(username, "account-user");
    assert_eq!(password.as_deref(), Some("direct"));

    let telnet_username_only: SavedConnection = serde_json::from_value(json!({
        "id": "telnet-username-only",
        "name": "telnet username only",
        "type": "telnet",
        "host": "127.0.0.1",
        "port": 23,
        "username": "connection-user",
        "auth": {
            "mode": "password",
            "password_source": "connection",
            "account_id": account,
        },
    }))
    .unwrap();
    let (username, password) =
        connection_credentials_from_draft(&telnet_username_only, "connection-user", &context)
            .unwrap();
    assert_eq!(username, "account-user");
    assert_eq!(
        password, None,
        "a connection-scoped Telnet session must not use the account password"
    );

    let telnet_mode_none: SavedConnection = serde_json::from_value(json!({
        "id": "telnet-mode-none",
        "name": "telnet mode none",
        "type": "telnet",
        "host": "127.0.0.1",
        "port": 23,
        "username": "connection-user",
        "auth": {"mode": "none", "account_id": account},
    }))
    .unwrap();
    let (username, password) =
        connection_credentials_from_draft(&telnet_mode_none, "connection-user", &context).unwrap();
    assert_eq!(
        username, "account-user",
        "mode none still follows the linked account username"
    );
    assert!(password.is_none());

    for protocol in ["rdp", "vnc", "telnet"] {
        let connection: SavedConnection = serde_json::from_value(json!({
            "id": format!("{protocol}-vault-only"),
            "name": format!("{protocol} vault"),
            "type": protocol,
            "host": "127.0.0.1",
            "port": 23,
            "username": "connection-user",
            "auth": {
                "mode": "password",
                "password_source": "connection",
                "password_id": format!(" {direct_vault} "),
            },
        }))
        .unwrap();
        let (username, password) =
            connection_credentials_from_draft(&connection, "connection-user", &context).unwrap();
        assert_eq!(username, "connection-user", "{protocol}");
        assert_eq!(password.as_deref(), Some(" \t "), "{protocol}");
    }

    let inline: SavedConnection = serde_json::from_value(json!({
        "id": "rdp-inline",
        "name": "rdp inline",
        "type": "rdp",
        "host": "127.0.0.1",
        "port": 3389,
        "username": "connection-user",
        "auth": {
            "mode": "password",
            "password_source": "connection",
            "account_id": "stale-account",
            "password": "   ",
        },
    }))
    .unwrap();
    let (username, password) =
        connection_credentials_from_draft(&inline, "connection-user", &context).unwrap();
    assert_eq!(username, "connection-user");
    assert_eq!(password.as_deref(), Some("   "));
}
