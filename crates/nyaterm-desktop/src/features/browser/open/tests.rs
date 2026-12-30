use gpui::{AppContext as _, Entity, TestAppContext};
use nyaterm_core::models::credentials::{PasswordUpdate, SavedPassword};
use nyaterm_core::models::sessions::SavedConnection;
use nyaterm_core::runtime::{AppRuntime, RuntimeMode};
use nyaterm_store::{StoreBlockingClient, StoreConfig, StoreDomain, StoreRuntime};
use serde_json::json;

use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
use crate::features::NyaTermApp;
use crate::features::browser::credentials::BrowserCredentials;
use crate::test_support::{TestAppCleanup, TestConfigDir};

struct Fixture {
    // Quit GPUI before releasing the entities, store client and temporary files.
    _cleanup: TestAppCleanup,
    app: Entity<NyaTermApp>,
    store: StoreBlockingClient,
    store_runtime: StoreRuntime,
    cx: TestAppContext,
    root: TestConfigDir,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // Release redb before the app's temporary-directory guard runs, including
        // on Windows where an open database prevents directory cleanup.
        let _ = self.store_runtime.close_blocking();
    }
}

impl Fixture {
    fn new() -> Self {
        let root = TestConfigDir::new("nyaterm-browser-vault-credentials");
        let mut cx = TestAppContext::single();
        let cleanup = TestAppCleanup::new(&cx);
        let key_path = root.path().join("portable.key");
        let runtime = AppRuntime::from_parts_for_test(
            RuntimeMode::Portable,
            root.path().to_path_buf(),
            root.path().join("config"),
            root.path().join("logs"),
            root.path().join("cache"),
            Some(key_path.clone()),
        );
        let store_runtime = StoreRuntime::spawn(StoreConfig {
            config_dir: root.path().join("config"),
            portable_key_path: Some(key_path),
        })
        .expect("start isolated store");
        let store = store_runtime.blocking_client();
        let stores = UiStoreHandles {
            startup_restore: cx.new(|_| StartupRestoreStore::default()),
            overlays: cx.new(|_| OverlayStore::default()),
        };
        let app = cx.new(|cx| NyaTermApp::new_with_test_store(runtime, stores, &store_runtime, cx));
        app.update(&mut cx, |app, _| {
            app.browser
                .open("console", "Console", "https://example.test/");
        });
        Self {
            _cleanup: cleanup,
            app,
            store,
            store_runtime,
            cx,
            root,
        }
    }

    fn seed_account(
        &mut self,
        vault_username: &str,
        catalog_username: &str,
        password: Option<&str>,
    ) {
        let entry: SavedPassword = serde_json::from_value(json!({
            "id": "account", "name": "Fixture account", "username": vault_username,
        }))
        .unwrap();
        let update = password.map(|password| PasswordUpdate::Replace(password.into()));
        let mut catalog = self
            .store
            .request_fn(StoreDomain::Security, move |store| {
                store.save_password(entry.clone())?;
                if let Some(update) = update {
                    store.save_password_with_update(entry, update)?;
                }
                store.list_passwords()
            })
            .expect("seed encrypted account");
        catalog[0].username = catalog_username.into();
        self.app.update(&mut self.cx, |app, _| {
            app.security
                .replace_catalog(Vec::new(), Vec::new(), catalog, Vec::new());
        });
    }

    fn resolve(&mut self, connection: &SavedConnection) {
        self.app.update(&mut self.cx, |app, cx| {
            app.resolve_browser_credentials("console", connection, cx);
        });
    }

    fn finish(&mut self) {
        // A FIFO no-op fences earlier replies without clearing or rejecting the
        // intentional decryption failures tracked by the flush barrier.
        self.store
            .request_fn(StoreDomain::Security, |_| Ok(()))
            .expect("wait for credential replies");
        self.cx.run_until_parked();
    }

    fn assert_credentials(&self, username: &str, password: &str) {
        self.app.read_with(&self.cx, |app, _| {
            let tab = app.browser.get("console").unwrap();
            assert!(!tab.credentials_pending);
            assert!(tab.credentials_pending_since.is_none());
            assert!(tab.error.is_none());
            let credentials = tab.credentials.as_ref().expect("resolved credentials");
            assert_eq!(credentials.username, username);
            assert!(
                credentials.password == password,
                "password bytes must be preserved"
            );
        });
    }

    fn assert_unavailable(&self) {
        self.app.read_with(&self.cx, |app, _| {
            let tab = app.browser.get("console").unwrap();
            assert!(!tab.credentials_pending);
            assert!(tab.credentials_pending_since.is_none());
            assert!(tab.credentials.is_none());
            assert_eq!(
                tab.error.as_deref(),
                Some(nyaterm_i18n::t!("browser.credentialsUnavailable").as_ref())
            );
        });
    }
}

fn connection(username: &str, username_source: Option<&str>, legacy: bool) -> SavedConnection {
    let mut auth = json!({"mode": "password", "username_source": username_source});
    if legacy {
        auth["password_id"] = json!("account");
    } else {
        auth["account_id"] = json!("account");
        auth["password_id"] = json!("obsolete-reference");
        auth["password_source"] = json!("account");
    }
    serde_json::from_value(json!({
        "id": "console", "name": "Console", "type": "browser",
        "url": "https://example.test/", "username": username, "auth": auth,
    }))
    .unwrap()
}

#[test]
fn vault_username_selection_preserves_explicit_sources_and_legacy_references() {
    let mut fixture = Fixture::new();
    for legacy in [false, true] {
        for (vault, catalog, source, expected) in [
            (" vault-user ", "catalog-user", None, "vault-user"),
            (" \t", " catalog-user ", Some("account"), "catalog-user"),
            ("", " \t", None, "connection-user"),
            (
                "vault-user",
                "catalog-user",
                Some("connection"),
                "connection-user",
            ),
        ] {
            fixture.seed_account(vault, catalog, Some(" \tfixture-password \t"));
            fixture.resolve(&connection(" connection-user ", source, legacy));
            fixture.app.read_with(&fixture.cx, |app, _| {
                assert!(app.browser.get("console").unwrap().waits_for_credentials());
            });
            fixture.finish();
            fixture.assert_credentials(expected, " \tfixture-password \t");
        }
    }
}

#[test]
fn blank_usernames_do_not_send_an_account_password() {
    let mut fixture = Fixture::new();
    for source in [None, Some("connection")] {
        let account_username = if source.is_some() {
            "account-user"
        } else {
            " \t"
        };
        fixture.seed_account(account_username, account_username, Some("fixture-password"));
        fixture.resolve(&connection(" \t", source, false));
        fixture.finish();
        fixture.assert_unavailable();
    }
}

#[test]
fn missing_accounts_and_missing_passwords_clear_pending_credentials() {
    let mut fixture = Fixture::new();
    fixture.resolve(&connection("connection-user", None, false));
    fixture.finish();
    fixture.assert_unavailable();

    fixture.seed_account("account-user", "catalog-user", None);
    fixture.resolve(&connection("connection-user", None, false));
    fixture.finish();
    fixture.assert_unavailable();
}

#[test]
fn a_vault_decryption_failure_clears_existing_credentials_and_pending_state() {
    let mut fixture = Fixture::new();
    fixture.seed_account("account-user", "catalog-user", Some("fixture-password"));
    let connection = connection("connection-user", None, false);
    fixture.resolve(&connection);
    fixture.finish();
    fixture.assert_credentials("account-user", "fixture-password");

    // Replace this fixture's wrapping key with another valid 32-byte key.
    std::fs::write(
        fixture.root.path().join("portable.key"),
        "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
    )
    .unwrap();
    assert!(
        fixture
            .store
            .request_fn(StoreDomain::Security, |store| {
                store.load_decrypted_password_by_id("account")
            })
            .is_err()
    );
    fixture.resolve(&connection);
    fixture.finish();
    fixture.assert_unavailable();
}

#[test]
fn a_superseded_vault_reply_cannot_replace_newer_connection_credentials() {
    let mut fixture = Fixture::new();
    fixture.seed_account(
        "old-account-user",
        "catalog-user",
        Some("old-fixture-password"),
    );
    fixture.resolve(&connection("connection-user", None, false));
    let mut newer = connection("new-user", Some("connection"), false);
    let auth = newer.auth.as_mut().unwrap();
    auth.password_source =
        Some(nyaterm_core::models::credentials::ConnectionPasswordSource::Connection);
    auth.password = Some("new-fixture-password".into());
    fixture.resolve(&newer);
    fixture.finish();
    fixture.assert_credentials("new-user", "new-fixture-password");
}

#[test]
fn old_vault_replies_cannot_modify_restarted_or_recreated_tabs() {
    let mut fixture = Fixture::new();
    fixture.seed_account(
        "old-account-user",
        "catalog-user",
        Some("old-fixture-password"),
    );
    for recreate in [false, true] {
        fixture.resolve(&connection("connection-user", None, false));
        fixture.app.update(&mut fixture.cx, |app, _| {
            if recreate {
                let previous = app.browser.remove("console").unwrap();
                let replacement = app
                    .browser
                    .open("console", "Replacement", "https://example.test/")
                    .unwrap();
                // Reuse both counters so only the instance identity rejects
                // the reply, even when a replacement starts identical work.
                replacement.generation = previous.generation;
                replacement.credential_generation = previous.credential_generation;
                assert_ne!(replacement.instance, previous.instance);
            } else {
                app.browser.get_mut("console").unwrap().generation += 1;
            }
            app.browser
                .get_mut("console")
                .unwrap()
                .settle_credentials(Some(BrowserCredentials {
                    username: "replacement-user".into(),
                    password: "replacement-fixture-password".into(),
                }));
        });
        fixture.finish();
        fixture.assert_credentials("replacement-user", "replacement-fixture-password");
    }
}

#[test]
fn rejected_store_submission_does_not_leave_the_tab_waiting_for_credentials() {
    let mut fixture = Fixture::new();
    fixture.seed_account("account-user", "catalog-user", Some("fixture-password"));
    fixture.store_runtime.begin_shutdown();
    fixture.resolve(&connection("connection-user", None, false));
    fixture.assert_unavailable();
}

#[test]
fn unavailable_runtime_never_bypasses_a_new_route_or_credential_failure() {
    let mut fixture = Fixture::new();
    fixture.app.update(&mut fixture.cx, |app, cx| {
        let tab = app.browser.get_mut("console").unwrap();
        tab.external_fallback_allowed = true;
        tab.proxy_fingerprint = Some(42);
        app.browser_runtime_unavailable("console", cx);
        let tab = app.browser.get_mut("console").unwrap();
        assert!(tab.error.is_some());
        assert!(!tab.native_pending);
        tab.proxy_fingerprint = None;
        tab.error = Some("credential resolution failed".into());
        app.browser_runtime_unavailable("console", cx);
        let tab = app.browser.get("console").unwrap();
        assert_eq!(tab.error.as_deref(), Some("credential resolution failed"));
        assert!(!tab.native_pending);
    });
}
