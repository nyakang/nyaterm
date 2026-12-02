//! Credentials a browser tab answers HTTP authentication challenges with.
//!
//! A web console in front of an appliance usually asks for a password before
//! it shows anything, and that prompt is HTTP authentication rather than a page
//! form: the server answers `401` with a `WWW-Authenticate` header and the
//! browser is expected to retry with credentials. WebView2 reports that as a
//! failed navigation (`authentication_credentials_required`) unless its host
//! answers the challenge — which is why the connection's own identity and
//! secret are handed to the helper.
//!
//! Everything here is a pure decision about *what* to send. The two rules worth
//! stating: a credential needs a password (a bare username is not one, and
//! answering with an empty secret would only produce a second challenge), and a
//! secret that lives in the vault has to be resolved asynchronously, because the
//! in-memory catalog deliberately keeps passwords encrypted.

use nyaterm_core::{ConnectionAuth, ConnectionType, SavedConnection};

/// Identity and secret for one page.
///
/// Deliberately not `Debug`: a password must not reach a log line through a
/// derived formatter.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct BrowserCredentials {
    pub(crate) username: String,
    pub(crate) password: String,
}

impl Drop for BrowserCredentials {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.password);
    }
}

impl BrowserCredentials {
    fn new(username: String, password: String) -> Self {
        Self { username, password }
    }
}

/// What the connection can answer with without reading the vault.
///
/// `account_username` is the username of the saved account the connection links
/// to, when the caller already has that entry in memory. Returns `None` when the
/// answer requires a vault read (a linked account's secret) or when the
/// connection does not have credentials at all.
pub(crate) fn credentials_without_vault(
    connection: &SavedConnection,
    account_username: Option<&str>,
) -> Option<BrowserCredentials> {
    if !is_browser_connection(connection) {
        return None;
    }
    let auth = connection.auth.as_ref()?;
    if auth.mode != "password" || uses_account_password(auth) {
        return None;
    }
    let username = browser_login_username(connection, account_username);
    // A password with nobody to sign in as is not a credential: answering the
    // challenge with it would only send the secret to a server that will reject
    // it, so the page keeps its own prompt.
    if username.is_empty() {
        return None;
    }
    let password = direct_password(auth)?;
    Some(BrowserCredentials::new(username, password.to_string()))
}

/// Username the page should be signed in as.
///
/// A connection configured to follow the linked account's username inherits it
/// when nonempty, falling back to the connection's own username otherwise.
pub(crate) fn browser_login_username(
    connection: &SavedConnection,
    account_username: Option<&str>,
) -> String {
    if !is_browser_connection(connection) {
        return String::new();
    }
    let username = connection
        .config
        .browser_username()
        .unwrap_or_default()
        .trim();
    if connection
        .auth
        .as_ref()
        .is_some_and(|auth| auth.follows_account_username())
    {
        account_username
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or(username)
            .to_string()
    } else {
        username.to_string()
    }
}

/// Whether this record is a page rather than a transport.
///
/// The guard matters for more than tidiness: an SSH record's stored password is
/// a transport secret, and offering it to a web server would leak it.
fn is_browser_connection(connection: &SavedConnection) -> bool {
    matches!(connection.config, ConnectionType::Browser { .. })
}

pub(crate) fn uses_account_password(auth: &ConnectionAuth) -> bool {
    use nyaterm_core::models::credentials::ConnectionPasswordSource;
    match auth.password_source {
        Some(ConnectionPasswordSource::Account) => true,
        Some(ConnectionPasswordSource::Connection) => false,
        None => auth
            .password
            .as_ref()
            .is_none_or(|password| password.is_empty()),
    }
}

/// The password stored on the connection itself, if it is usable.
///
/// A locked secret (`has_password` without a readable value) is not usable: the
/// vault holds it and only an explicit load can retrieve it.
fn direct_password(auth: &ConnectionAuth) -> Option<&str> {
    if auth.has_password {
        return None;
    }
    auth.password
        .as_deref()
        .filter(|password| !password.is_empty())
}

#[cfg(test)]
mod tests {
    use super::{browser_login_username, credentials_without_vault};
    use nyaterm_core::SavedConnection;

    fn connection(value: serde_json::Value) -> SavedConnection {
        serde_json::from_value(value).expect("decode connection")
    }

    fn console(extra: serde_json::Value) -> SavedConnection {
        let mut value = serde_json::json!({
            "id": "console",
            "name": "console",
            "type": "browser",
            "url": "https://10.11.8.60/",
        });
        if let (Some(base), Some(extra)) = (value.as_object_mut(), extra.as_object()) {
            for (key, field) in extra {
                base.insert(key.clone(), field.clone());
            }
        }
        connection(value)
    }

    #[test]
    fn a_connection_password_is_what_the_page_is_answered_with() {
        let connection = console(serde_json::json!({
            "username": "admin",
            "auth": { "mode": "password", "password": "s3cret" }
        }));
        let credentials = credentials_without_vault(&connection, None).expect("credentials");
        assert_eq!(credentials.username, "admin");
        assert_eq!(credentials.password, "s3cret");
    }

    #[test]
    fn password_whitespace_is_preserved_and_explicit_account_selection_wins() {
        for password in [" secret ", " "] {
            let record = console(
                serde_json::json!({"username":"admin", "auth":{"mode":"password","password":password}}),
            );
            assert_eq!(
                credentials_without_vault(&record, None).unwrap().password,
                password
            );
        }
        let record = console(
            serde_json::json!({"username":"admin", "auth":{"mode":"password","password":"stale","password_source":"account","password_id":"saved"}}),
        );
        assert!(credentials_without_vault(&record, Some("account-user")).is_none());
    }

    #[test]
    fn a_secret_without_a_username_is_not_a_credential() {
        let connection = console(serde_json::json!({
            "auth": { "mode": "password", "password": "s3cret" }
        }));
        assert!(credentials_without_vault(&connection, None).is_none());
        // The linked account can supply the missing identity.
        let credentials =
            credentials_without_vault(&connection, Some("deploy")).expect("credentials");
        assert_eq!(credentials.username, "deploy");
    }

    #[test]
    fn a_username_without_a_secret_is_not_a_credential() {
        // Answering the challenge with an empty password only produces a second
        // challenge, so the tab is better off leaving the prompt to the webview.
        let connection = console(serde_json::json!({
            "username": "admin",
            "auth": { "mode": "password" }
        }));
        assert!(credentials_without_vault(&connection, None).is_none());
        assert!(credentials_without_vault(&console(serde_json::json!({})), None).is_none());
    }

    #[test]
    fn no_authentication_mode_sends_nothing_even_with_a_stored_secret() {
        let connection = console(serde_json::json!({
            "username": "admin",
            "auth": { "mode": "none", "password": "s3cret" }
        }));
        assert!(credentials_without_vault(&connection, None).is_none());
    }

    #[test]
    fn a_locked_secret_is_left_to_the_vault() {
        let connection = console(serde_json::json!({
            "username": "admin",
            "auth": { "mode": "password", "has_password": true }
        }));
        assert!(credentials_without_vault(&connection, None).is_none());
    }

    #[test]
    fn a_linked_account_username_wins_when_the_connection_follows_it() {
        let connection = console(serde_json::json!({
            "auth": { "mode": "password", "password_id": "ops" }
        }));
        assert_eq!(
            browser_login_username(&connection, Some("deploy")),
            "deploy"
        );
        // Following the account also overrides a connection's own username.
        let named = console(serde_json::json!({
            "username": "admin",
            "auth": { "mode": "password", "password_id": "ops" }
        }));
        assert_eq!(browser_login_username(&named, Some("deploy")), "deploy");
        let spaced = console(serde_json::json!({
            "username": "  admin  ",
            "auth": { "mode": "password", "password": "s3cret" }
        }));
        assert_eq!(browser_login_username(&spaced, None), "admin");
    }

    #[test]
    fn a_connection_that_is_not_a_browser_connection_has_no_browser_identity() {
        let ssh = connection(serde_json::json!({
            "id": "ssh",
            "name": "ssh",
            "type": "ssh",
            "host": "example.test",
            "username": "root",
            "auth": { "mode": "password", "password": "s3cret" }
        }));
        assert!(credentials_without_vault(&ssh, None).is_none());
        assert!(browser_login_username(&ssh, Some("deploy")).is_empty());
    }
}
