use std::io::ErrorKind;
use std::net::TcpListener;
use std::time::{Duration, Instant};

use gpui::TestAppContext;
use nyaterm_core::models::credentials::{PasswordUpdate, SavedPassword};
use nyaterm_core::models::sessions::SavedConnection;
use nyaterm_files::ftp::FtpLogin;
use nyaterm_store::{FlushBarrier, StoreBlockingClient, StoreDomain};
use serde_json::json;

use crate::features::test_support::app_with_visible_local_session;
use crate::models::SessionLaunchConfig;
use crate::test_support::{TestAppCleanup, TestConfigDir};

#[test]
fn ftp_saved_start_resolves_credentials_before_building_the_launch_config() {
    let account = "account-fixture";
    let vault = "vault-fixture";
    for (name, auth, expected_username, expected_password) in [
        ("empty", json!({"mode":"password"}), "ftp-user", Some("")),
        (
            "inline whitespace",
            json!({"mode":"password", "password_source":"connection", "password":"   "}),
            "ftp-user",
            Some("   "),
        ),
        (
            "account id only",
            json!({"mode":"password", "password_source":"account", "account_id":account}),
            "account-user",
            Some("   "),
        ),
        (
            "account overrides retained inline password",
            json!({"mode":"password", "password_source":"account", "account_id":account, "password":"stale-fixture"}),
            "account-user",
            Some("   "),
        ),
        (
            "account with connection username",
            json!({"mode":"password", "password_source":"account", "account_id":account, "username_source":"connection"}),
            "ftp-user",
            Some("   "),
        ),
        (
            "legacy account reference",
            json!({"mode":"password", "password_id":account}),
            "account-user",
            Some("   "),
        ),
        (
            "vault ignores stale account",
            json!({"mode":"password", "password_source":"connection", "account_id":"missing", "password_id":format!(" {vault} "), "has_password":true}),
            "ftp-user",
            Some(" \t "),
        ),
        (
            "inline overrides vault",
            json!({"mode":"password", "password_source":"connection", "password_id":vault, "password":"inline-fixture"}),
            "ftp-user",
            Some("inline-fixture"),
        ),
        (
            "empty ignores stale account",
            json!({"mode":"password", "password_source":"connection", "account_id":"missing"}),
            "ftp-user",
            Some(""),
        ),
        (
            "anonymous ignores saved credentials",
            json!({"mode":"none", "password_source":"account", "account_id":"missing", "has_password":true}),
            "anonymous",
            None,
        ),
    ] {
        let root = TestConfigDir::new("nyaterm-ftp-start-credentials");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "existing");
        let store = app.update(&mut cx, |app, _| app.store_blocking_client());
        save_password_fixture(&store, account, "account-user", Some("   "));
        save_password_fixture(&store, vault, "unused-vault-user", Some(" \t "));
        // Holding the greeting keeps the connection pending while we inspect
        // the real launch configuration after the asynchronous store callback.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let connection: SavedConnection = serde_json::from_value(json!({
            "id":"ftp-fixture", "name":name, "type":"ftp", "host":"127.0.0.1",
            "port":listener.local_addr().unwrap().port(),
            "username":if expected_password.is_some() { "ftp-user" } else { "" },
            "auth":auth
        }))
        .unwrap();
        app.update(&mut cx, |app, cx| {
            app.continue_saved_connection_start(connection, Default::default(), cx);
        });
        // Complete queued store work outside GPUI before applying its reply.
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
                        let Some(SessionLaunchConfig::Ftp(config)) = &pending.launch_config else {
                            return None;
                        };
                        assert_eq!(config.login.username(), expected_username, "{name}");
                        match (&config.login, expected_password) {
                            (FtpLogin::Password { password, .. }, Some(expected)) => {
                                assert_eq!(password.expose_secret(), expected, "{name}");
                            }
                            (FtpLogin::Anonymous { .. }, None) => {}
                            _ => panic!("unexpected FTP login mode: {name}"),
                        }
                        Some(id.clone())
                    });
                if let Some(id) = pending {
                    app.close_pending_session_start(id, cx);
                    return true;
                }
                assert!(
                    app.session
                        .start
                        .failed_entries()
                        .all(|(_, failed)| failed.pending.connection_name != name),
                    "preload failed: {name}"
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
    }
}

#[test]
fn ftp_saved_start_rejects_unavailable_credentials_before_connecting() {
    let empty = "empty-fixture";
    for (name, auth) in [
        (
            "locked without inline",
            json!({"mode":"password", "has_password":true}),
        ),
        (
            "locked inline",
            json!({"mode":"password", "password":"locked-fixture", "has_password":true}),
        ),
        (
            "account not selected",
            json!({"mode":"password", "password_source":"account", "password":"stale-fixture"}),
        ),
        (
            "missing account",
            json!({"mode":"password", "password_source":"account", "account_id":"missing", "password":"stale-fixture"}),
        ),
        (
            "missing vault",
            json!({"mode":"password", "password_source":"connection", "password_id":"missing"}),
        ),
        (
            "empty account",
            json!({"mode":"password", "password_source":"account", "account_id":empty}),
        ),
        (
            "empty vault",
            json!({"mode":"password", "password_source":"connection", "password_id":empty}),
        ),
    ] {
        let root = TestConfigDir::new("nyaterm-ftp-start-unavailable-credentials");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "existing");
        let store = app.update(&mut cx, |app, _| app.store_blocking_client());
        save_password_fixture(&store, empty, "account-user", None);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let connection: SavedConnection = serde_json::from_value(json!({
            "id":"ftp-fixture", "name":name, "type":"ftp", "host":"127.0.0.1",
            "port":listener.local_addr().unwrap().port(), "username":"ftp-user", "auth":auth
        }))
        .unwrap();
        app.update(&mut cx, |app, cx| {
            app.continue_saved_connection_start(connection, Default::default(), cx);
        });
        // Complete queued store work outside GPUI before applying its reply.
        store.request(0, FlushBarrier).unwrap().outcome.unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            cx.run_until_parked();
            let done = app.update(&mut cx, |app, _| {
                assert!(
                    app.session
                        .start
                        .pending_entries()
                        .all(|(_, pending)| pending.preparing),
                    "invalid credentials reached session launch: {name}"
                );
                !app.session.start.has_pending()
            });
            if done {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "preload did not finish: {name}; {}",
                app.update(&mut cx, |app, _| app.shell.status().to_string())
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        app.update(&mut cx, |app, _| {
            let (_, failed) = app
                .session
                .start
                .failed_entries()
                .find(|(_, failed)| failed.pending.connection_name == name)
                .expect(name);
            assert!(
                failed.pending.preparing,
                "credentials reached the network worker: {name}"
            );
            assert!(!failed.error.is_empty(), "{name}");
            assert_eq!(app.session.session_order(), &["existing"], "{name}");
        });
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            ErrorKind::WouldBlock,
            "{name}"
        );
    }
}

fn save_password_fixture(
    store: &StoreBlockingClient,
    id: &str,
    username: &str,
    password: Option<&str>,
) {
    let entry = SavedPassword {
        id: id.to_string(),
        name: "FTP credential fixture".into(),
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
