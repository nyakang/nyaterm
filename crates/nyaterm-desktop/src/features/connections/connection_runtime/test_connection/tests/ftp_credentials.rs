use gpui::TestAppContext;
use nyaterm_core::models::credentials::{PasswordUpdate, SavedPassword};
use nyaterm_core::models::sessions::SavedConnection;
use nyaterm_files::ftp::FtpLogin;
use nyaterm_store::StoreDomain;
use serde_json::json;

use crate::features::connections::connection_runtime::test_connection::credentials::ftp_login_from_draft;
use crate::features::test_support::app_with_visible_local_session;
use crate::test_support::{TestAppCleanup, TestConfigDir};

#[test]
fn ftp_draft_credential_sources_preserve_priority_and_reject_missing_secrets() {
    let root = TestConfigDir::new("nyaterm-ftp-draft-credential-sources");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "existing");
    let context = app.update(&mut cx, |app, _| app.ssh_session_config_build_context());
    let (account, empty) = context
        .store
        .request_fn(StoreDomain::Security, |store| {
            let entry = SavedPassword {
                id: String::new(),
                name: "FTP draft fixture".into(),
                username: "account-user".into(),
                password: None,
                sort_order: 0,
                has_password: false,
            };
            let account = store
                .save_password_with_update(entry.clone(), PasswordUpdate::Replace("   ".into()))?;
            let empty = store.save_password(entry)?;
            Ok((account, empty))
        })
        .unwrap();
    for (name, auth, expected) in [
        (
            "account overrides inline",
            json!({"mode":"password", "password_source":"account", "account_id":account, "password":"stale-fixture"}),
            Ok(("account-user", "   ")),
        ),
        (
            "legacy account",
            json!({"mode":"password", "password_id":account}),
            Ok(("account-user", "   ")),
        ),
        (
            "vault ignores stale account and trims reference",
            json!({"mode":"password", "password_source":"connection", "account_id":"missing", "password_id":format!(" {account} ")}),
            Ok(("ftp-user", "   ")),
        ),
        (
            "inline overrides vault",
            json!({"mode":"password", "password_source":"connection", "password_id":account, "password":"inline-fixture"}),
            Ok(("ftp-user", "inline-fixture")),
        ),
        (
            "unselected account cannot become empty login",
            json!({"mode":"password", "password_source":"account"}),
            Err("passwordManager.missingAccount"),
        ),
        (
            "unselected account cannot use stale inline",
            json!({"mode":"password", "password_source":"account", "password":"stale-fixture"}),
            Err("passwordManager.missingAccount"),
        ),
        (
            "missing account cannot use stale inline",
            json!({"mode":"password", "password_source":"account", "account_id":"missing", "password":"stale-fixture"}),
            Err("passwordManager.missingAccount"),
        ),
        (
            "empty account",
            json!({"mode":"password", "password_source":"account", "account_id":empty}),
            Err("passwordManager.emptyOrLockedPassword"),
        ),
        (
            "missing vault",
            json!({"mode":"password", "password_source":"connection", "password_id":"missing"}),
            Err("passwordManager.lockedConnectionPassword"),
        ),
        (
            "empty vault",
            json!({"mode":"password", "password_source":"connection", "password_id":empty}),
            Err("passwordManager.lockedConnectionPassword"),
        ),
    ] {
        let connection: SavedConnection = serde_json::from_value(json!({
            "id":"ftp-fixture", "name":name, "type":"ftp", "host":"127.0.0.1",
            "username":"ftp-user", "auth":auth
        }))
        .unwrap();
        let result = ftp_login_from_draft(&connection, "ftp-user", &context);
        match expected {
            Ok((username, expected_password)) => {
                let FtpLogin::Password {
                    username: actual,
                    password,
                } = result.expect(name)
                else {
                    panic!("password mode became anonymous: {name}");
                };
                assert_eq!(actual, username, "{name}");
                assert_eq!(password.expose_secret(), expected_password, "{name}");
            }
            Err(key) => assert_eq!(
                result.expect_err(name),
                nyaterm_i18n::t!(key).to_string(),
                "{name}"
            ),
        }
    }
}
