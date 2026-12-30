use std::net::TcpListener;
use std::time::{Duration, Instant};

use gpui::TestAppContext;
use nyaterm_core::models::credentials::{PasswordUpdate, SavedPassword};
use nyaterm_core::models::sessions::SavedConnection;
use nyaterm_store::{FlushBarrier, StoreBlockingClient, StoreDomain};
use serde_json::json;

use crate::features::test_support::app_with_visible_local_session;
use crate::models::SessionLaunchConfig;
use crate::test_support::{TestAppCleanup, TestConfigDir};

#[test]
fn non_ftp_saved_start_resolves_account_credentials_before_launch() {
    let account = "account-fixture";
    let cases = [
        (
            "telnet-account-username",
            "telnet",
            "telnet-user",
            "account-user",
            true,
        ),
        (
            "telnet-connection-username",
            "telnet",
            "telnet-user",
            "telnet-user",
            false,
        ),
        (
            "rdp-connection-username",
            "rdp",
            "rdp-user",
            "rdp-user",
            true,
        ),
        (
            "vnc-connection-username",
            "vnc",
            "vnc-user",
            "vnc-user",
            true,
        ),
        (
            "spice-connection-username",
            "spice",
            "spice-user",
            "spice-user",
            true,
        ),
    ];
    for (name, protocol, configured_username, expected_username, follow_account_username) in cases {
        let root = TestConfigDir::new("nyaterm-non-ftp-start-credentials");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "existing");
        let store = app.update(&mut cx, |app, _| app.store_blocking_client());
        save_password_fixture(&store, account, "account-user", Some("   "));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let auth = if follow_account_username {
            json!({
                "mode": "password",
                "password_source": "account",
                "account_id": account,
                "password": "stale-fixture"
            })
        } else {
            json!({
                "mode": "password",
                "password_source": "account",
                "account_id": account,
                "username_source": "connection",
                "password": "stale-fixture"
            })
        };
        let connection = saved_connection(protocol, name, configured_username, port, auth);
        app.update(&mut cx, |app, cx| {
            app.continue_saved_connection_start(connection, Default::default(), cx);
        });
        // Complete queued store work outside GPUI before applying its reply.
        store.request(0, FlushBarrier).unwrap().outcome.unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            cx.run_until_parked();
            let ready = app.update(&mut cx, |app, cx| {
                if protocol == "telnet" {
                    let pending = app
                        .session
                        .start
                        .pending_entries()
                        .find_map(|(id, pending)| {
                            let Some(SessionLaunchConfig::Telnet(config)) = &pending.launch_config
                            else {
                                return None;
                            };
                            assert_eq!(config.username, expected_username, "{name}");
                            assert_eq!(
                                config.password.as_deref(),
                                Some("   "),
                                "{name}: account password must win over stale inline"
                            );
                            Some(id.clone())
                        });
                    if let Some(id) = pending {
                        app.close_pending_session_start(id, cx);
                        return true;
                    }
                } else {
                    let session = app
                        .session
                        .ordered_sessions()
                        .into_iter()
                        .find_map(|session| {
                            if session.id == "existing" {
                                return None;
                            }
                            let metadata = app.session.metadata(&session.id)?;
                            match &metadata.launch_config {
                                SessionLaunchConfig::Rdp(config) => {
                                    assert_eq!(
                                        config.session.username, expected_username,
                                        "{name}"
                                    );
                                    assert_eq!(
                                        config.session.password.as_deref(),
                                        Some("   "),
                                        "{name}: account password must win over stale inline"
                                    );
                                }
                                SessionLaunchConfig::Vnc(config) => {
                                    assert_eq!(config.username, expected_username, "{name}");
                                    assert_eq!(
                                        config.password.as_deref(),
                                        Some("   "),
                                        "{name}: account password must win over stale inline"
                                    );
                                }
                                SessionLaunchConfig::Spice(config) => {
                                    assert_eq!(
                                        config.session.username.expose_secret(),
                                        expected_username,
                                        "{name}"
                                    );
                                    assert_eq!(
                                        config.session.password.expose_secret(),
                                        "   ",
                                        "{name}: account password must win over stale inline"
                                    );
                                }
                                _ => return None,
                            }
                            Some(session.id)
                        });
                    if let Some(id) = session {
                        let _ = app.close_remote_desktop_runtime(&id, cx);
                        return true;
                    }
                }
                assert!(
                    app.session
                        .start
                        .failed_entries()
                        .all(|(_, failed)| failed.pending.connection_name != name),
                    "preload failed: {name}; {}",
                    app.shell.status()
                );
                false
            });
            if ready {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "preload did not finish: {name}; {}",
                app.update(&mut cx, |app, _| app.shell.status().to_string())
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        drop(listener);
    }
}

#[test]
fn non_ftp_saved_start_rejects_account_source_without_an_account_id() {
    for protocol in ["telnet", "rdp", "vnc", "spice"] {
        let root = TestConfigDir::new("nyaterm-non-ftp-start-missing-account");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "existing");
        let connection = saved_connection(
            protocol,
            protocol,
            "configured-user",
            9,
            json!({
                "mode": "password",
                "password_source": "account",
                "password": "stale-fixture"
            }),
        );
        app.update(&mut cx, |app, cx| {
            app.continue_saved_connection_start(connection, Default::default(), cx);
            assert!(!app.session.start.has_pending(), "{protocol}");
            assert_eq!(app.session.session_order(), &["existing"], "{protocol}");
            assert!(!app.remote_desktop.has_sessions(), "{protocol}");
            assert_eq!(
                app.shell.status(),
                nyaterm_i18n::t!("passwordManager.missingAccount").to_string(),
                "{protocol}"
            );
        });
    }
}

#[test]
fn non_ftp_saved_start_reports_missing_account_for_a_deleted_reference() {
    let expected = nyaterm_i18n::t!("passwordManager.missingAccount").to_string();
    for protocol in ["telnet", "rdp", "vnc", "spice"] {
        let name = format!("{protocol}-missing-account");
        let root = TestConfigDir::new("nyaterm-non-ftp-deleted-account");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "existing");
        let store = app.update(&mut cx, |app, _| app.store_blocking_client());
        let connection = saved_connection(
            protocol,
            &name,
            "configured-user",
            9,
            json!({
                "mode": "password",
                "password_source": "account",
                "account_id": "deleted-account"
            }),
        );
        app.update(&mut cx, |app, cx| {
            app.continue_saved_connection_start(connection, Default::default(), cx);
        });
        store.request(0, FlushBarrier).unwrap().outcome.unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            cx.run_until_parked();
            if app.update(&mut cx, |app, _| !app.session.start.has_pending()) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "{protocol}: failed start did not arrive"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        app.update(&mut cx, |app, _| {
            let (_, failed) = app
                .session
                .start
                .failed_entries()
                .find(|(_, failed)| failed.pending.connection_name == name)
                .expect("failed start entry");
            assert_eq!(failed.error, expected, "{protocol}");
            assert_eq!(app.session.session_order(), &["existing"], "{protocol}");
            assert!(!app.remote_desktop.has_sessions(), "{protocol}");
            assert!(
                app.shell.status().contains(&expected),
                "{protocol}: {}",
                app.shell.status()
            );
        });
    }
}

#[test]
fn non_ftp_saved_start_reports_empty_saved_account_passwords() {
    let account = "empty-account-fixture";
    let expected = nyaterm_i18n::t!("passwordManager.emptyOrLockedPassword").to_string();
    for protocol in ["telnet", "rdp", "vnc", "spice"] {
        let name = format!("{protocol}-empty-account");
        let root = TestConfigDir::new("nyaterm-non-ftp-empty-account");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "existing");
        let store = app.update(&mut cx, |app, _| app.store_blocking_client());
        save_password_fixture(&store, account, "account-user", None);
        let connection = saved_connection(
            protocol,
            &name,
            "configured-user",
            9,
            json!({
                "mode": "password",
                "password_source": "account",
                "account_id": account
            }),
        );
        app.update(&mut cx, |app, cx| {
            app.continue_saved_connection_start(connection, Default::default(), cx);
        });
        store.request(0, FlushBarrier).unwrap().outcome.unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            cx.run_until_parked();
            if app.update(&mut cx, |app, _| !app.session.start.has_pending()) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "{protocol}: failed start did not arrive"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        app.update(&mut cx, |app, _| {
            let (_, failed) = app
                .session
                .start
                .failed_entries()
                .find(|(_, failed)| failed.pending.connection_name == name)
                .expect("failed start entry");
            assert_eq!(failed.error, expected, "{protocol}");
            assert_eq!(app.session.session_order(), &["existing"], "{protocol}");
            assert!(!app.remote_desktop.has_sessions(), "{protocol}");
            assert!(
                app.shell.status().contains(&expected),
                "{protocol}: {}",
                app.shell.status()
            );
        });
    }
}

#[test]
fn non_ftp_saved_start_loads_connection_scoped_vault_passwords() {
    let vault = "direct-vault-fixture";
    for protocol in ["telnet", "rdp", "vnc", "spice"] {
        let name = format!("{protocol}-direct-vault");
        let root = TestConfigDir::new("nyaterm-non-ftp-direct-vault");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "existing");
        let store = app.update(&mut cx, |app, _| app.store_blocking_client());
        save_password_fixture(&store, vault, "unused-vault-user", Some(" \t "));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let connection = saved_connection(
            protocol,
            &name,
            "configured-user",
            port,
            json!({
                "mode": "password",
                "password_source": "connection",
                "password_id": format!(" {vault} ")
            }),
        );
        app.update(&mut cx, |app, cx| {
            app.continue_saved_connection_start(connection, Default::default(), cx);
        });
        store.request(0, FlushBarrier).unwrap().outcome.unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            cx.run_until_parked();
            let ready = app.update(&mut cx, |app, cx| {
                if protocol == "telnet" {
                    let pending = app
                        .session
                        .start
                        .pending_entries()
                        .find_map(|(id, pending)| {
                            let Some(SessionLaunchConfig::Telnet(config)) = &pending.launch_config
                            else {
                                return None;
                            };
                            assert_eq!(config.username, "configured-user", "{name}");
                            assert_eq!(
                                config.password.as_deref(),
                                Some(" \t "),
                                "{name}: direct vault secret"
                            );
                            Some(id.clone())
                        });
                    if let Some(id) = pending {
                        app.close_pending_session_start(id, cx);
                        return true;
                    }
                } else {
                    let session = app
                        .session
                        .ordered_sessions()
                        .into_iter()
                        .find_map(|session| {
                            if session.id == "existing" {
                                return None;
                            }
                            let metadata = app.session.metadata(&session.id)?;
                            match &metadata.launch_config {
                                SessionLaunchConfig::Rdp(config) => {
                                    assert_eq!(
                                        config.session.username, "configured-user",
                                        "{name}"
                                    );
                                    assert_eq!(
                                        config.session.password.as_deref(),
                                        Some(" \t "),
                                        "{name}: direct vault secret"
                                    );
                                }
                                SessionLaunchConfig::Vnc(config) => {
                                    assert_eq!(config.username, "configured-user", "{name}");
                                    assert_eq!(
                                        config.password.as_deref(),
                                        Some(" \t "),
                                        "{name}: direct vault secret"
                                    );
                                }
                                SessionLaunchConfig::Spice(config) => {
                                    assert_eq!(
                                        config.session.username.expose_secret(),
                                        "configured-user",
                                        "{name}"
                                    );
                                    assert_eq!(
                                        config.session.password.expose_secret(),
                                        " \t ",
                                        "{name}: direct vault secret"
                                    );
                                }
                                _ => return None,
                            }
                            Some(session.id)
                        });
                    if let Some(id) = session {
                        let _ = app.close_remote_desktop_runtime(&id, cx);
                        return true;
                    }
                }
                assert!(
                    app.session
                        .start
                        .failed_entries()
                        .all(|(_, failed)| failed.pending.connection_name != name),
                    "preload failed: {name}; {}",
                    app.shell.status()
                );
                false
            });
            if ready {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "preload did not finish: {name}; {}",
                app.update(&mut cx, |app, _| app.shell.status().to_string())
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        drop(listener);
    }
}

#[test]
fn telnet_mode_none_saved_start_follows_account_username_without_a_password() {
    let account = "account-fixture";
    let root = TestConfigDir::new("nyaterm-telnet-mode-none-username");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "existing");
    let store = app.update(&mut cx, |app, _| app.store_blocking_client());
    save_password_fixture(&store, account, "account-user", Some("account-secret"));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let connection = saved_connection(
        "telnet",
        "telnet-mode-none",
        "configured-user",
        port,
        json!({"mode": "none", "account_id": account}),
    );
    app.update(&mut cx, |app, cx| {
        app.continue_saved_connection_start(connection, Default::default(), cx);
    });
    store.request(0, FlushBarrier).unwrap().outcome.unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        let ready = app.update(&mut cx, |app, cx| {
            let pending = app
                .session
                .start
                .pending_entries()
                .find_map(|(id, pending)| {
                    let Some(SessionLaunchConfig::Telnet(config)) = &pending.launch_config else {
                        return None;
                    };
                    assert_eq!(config.username, "account-user");
                    assert!(config.password.is_none());
                    Some(id.clone())
                });
            if let Some(id) = pending {
                app.close_pending_session_start(id, cx);
                return true;
            }
            false
        });
        if ready {
            break;
        }
        assert!(Instant::now() < deadline, "telnet start did not arrive");
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(listener);
}

fn saved_connection(
    protocol: &str,
    name: &str,
    username: &str,
    port: u16,
    auth: serde_json::Value,
) -> SavedConnection {
    serde_json::from_value(match protocol {
        "telnet" => json!({
            "id": "saved-fixture",
            "name": name,
            "type": "telnet",
            "host": "127.0.0.1",
            "port": port,
            "username": username,
            "auth": auth
        }),
        "rdp" => json!({
            "id": "saved-fixture",
            "name": name,
            "type": "rdp",
            "host": "127.0.0.1",
            "port": port,
            "username": username,
            "auth": auth
        }),
        "vnc" => json!({
            "id": "saved-fixture",
            "name": name,
            "type": "vnc",
            "host": "127.0.0.1",
            "port": port,
            "username": username,
            "auth": auth
        }),
        "spice" => json!({
            "id": "saved-fixture",
            "name": name,
            "type": "spice",
            "endpoint": {"host": "127.0.0.1", "port": port},
            "settings": {"security": {"require_tls": false}},
            "username": username,
            "auth": auth
        }),
        _ => unreachable!(),
    })
    .unwrap()
}

fn save_password_fixture(
    store: &StoreBlockingClient,
    id: &str,
    username: &str,
    password: Option<&str>,
) {
    let entry = SavedPassword {
        id: id.to_string(),
        name: "Non-FTP credential fixture".into(),
        username: username.to_string(),
        password: None,
        sort_order: 0,
        has_password: false,
    };
    let update = password.map(|value| PasswordUpdate::Replace(value.into()));
    store
        .request_fn(StoreDomain::Security, move |store| {
            store.save_password(entry.clone())?;
            if let Some(update) = update {
                store.save_password_with_update(entry, update)?;
            }
            Ok(())
        })
        .unwrap();
}
