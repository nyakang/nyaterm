use nyaterm_transport::connection_attempt::ConnectionAttempt;

use super::connection_kind_supports_test;
use super::credentials::{ftp_login_from_draft, telnet_config_from_draft, vnc_password_from_draft};
use super::errors::{self, ConnectionTestError};
use crate::models::{ConnectionEditorPasswordSource, ConnectionKindTab, ConnectionPasswordEdit};

mod ftp_credentials;
mod non_ftp_credentials;

#[test]
fn only_kinds_with_a_network_or_device_target_offer_a_test() {
    for kind in [
        ConnectionKindTab::Ssh,
        ConnectionKindTab::Telnet,
        ConnectionKindTab::Serial,
        ConnectionKindTab::Ftp,
        ConnectionKindTab::Rdp,
        ConnectionKindTab::Vnc,
        ConnectionKindTab::Spice,
        ConnectionKindTab::Adb,
    ] {
        assert!(connection_kind_supports_test(kind), "{kind:?}");
    }
    assert!(!connection_kind_supports_test(ConnectionKindTab::Local));
}

#[test]
fn rdp_probe_errors_use_localized_certificate_and_tls_text() {
    use nyaterm_remote_desktop::RdpErrorKind;

    let certificate = errors::rdp_probe_error_text(
        Some(RdpErrorKind::Tls),
        "[TLS upgrade] custom error, caused by: invalid peer certificate: UnknownIssuer",
    );
    assert_eq!(
        certificate,
        nyaterm_i18n::t!("dialog.testConnectionRdpCertificate")
            .to_string()
            .into()
    );
    let native = errors::rdp_probe_error_text(
        None,
        "the remote certificate needs interactive approval, which a test never grants",
    );
    assert_eq!(
        native,
        nyaterm_i18n::t!("dialog.testConnectionRdpCertificate")
            .to_string()
            .into()
    );
    let strict_native = errors::rdp_probe_error_text(
        None,
        "RDP server certificate verification needs interactive approval, which a test never grants",
    );
    assert_eq!(
        strict_native,
        nyaterm_i18n::t!("dialog.testConnectionRdpCertificate")
            .to_string()
            .into()
    );
    let tls = errors::rdp_probe_error_text(Some(RdpErrorKind::Tls), "handshake failure");
    assert_eq!(
        tls,
        nyaterm_i18n::t!("dialog.testConnectionRdpTls")
            .to_string()
            .into()
    );
    let authentication =
        errors::rdp_probe_error_text(Some(RdpErrorKind::Authentication), "STATUS_LOGON_FAILURE");
    assert_eq!(
        authentication,
        nyaterm_i18n::t!("dialog.testConnectionRdpAuthenticationFailed")
            .to_string()
            .into()
    );
    let timeout = errors::rdp_probe_error_text(Some(RdpErrorKind::Timeout), "timed out");
    assert_eq!(timeout, errors::test_timeout_error());
    let refused = errors::rdp_probe_error_text(Some(RdpErrorKind::ConnectionRefused), "refused");
    assert_eq!(
        refused,
        nyaterm_i18n::t!("dialog.testConnectionConnectionRefused")
            .to_string()
            .into()
    );
    let other = errors::rdp_probe_error_text(Some(RdpErrorKind::Protocol), "decode failure");
    assert_eq!(other, ConnectionTestError::Failure("decode failure".into()));
}

#[test]
fn transport_failures_use_localized_categories() {
    assert_eq!(
        errors::classify_ssh_failure("Permission denied (publickey)"),
        nyaterm_i18n::t!("dialog.testConnectionSshAuthenticationFailed")
            .to_string()
            .into()
    );
    assert_eq!(
        errors::classify_ssh_failure("Host key verification failed"),
        nyaterm_i18n::t!("dialog.testConnectionHostKeyRejected")
            .to_string()
            .into()
    );
    assert_eq!(
        errors::classify_telnet_failure("Telnet auto-login did not complete"),
        nyaterm_i18n::t!("dialog.testConnectionTelnetAuthenticationFailed")
            .to_string()
            .into()
    );
    assert_eq!(
        errors::classify_vnc_failure("VNC authentication failed"),
        nyaterm_i18n::t!("dialog.testConnectionVncAuthenticationFailed")
            .to_string()
            .into()
    );
    assert_eq!(
        errors::classify_vnc_failure("The VNC server requires an unsupported security type."),
        nyaterm_i18n::t!("dialog.testConnectionVncUnsupported")
            .to_string()
            .into()
    );
    assert_eq!(
        errors::transport_failure_text("Connection refused"),
        Some(
            nyaterm_i18n::t!("dialog.testConnectionConnectionRefused")
                .to_string()
                .into()
        )
    );
    assert_eq!(
        errors::transport_failure_text("operation timed out"),
        Some(errors::test_timeout_error())
    );
    assert_eq!(errors::transport_failure_text("unexpected eof"), None);
}

#[test]
fn cancelled_and_timed_out_backends_have_distinct_results() {
    use nyaterm_android::error::AdbError;
    use nyaterm_files::ftp::FtpError;

    assert_eq!(
        errors::adb_test_error(&AdbError::Cancelled),
        ConnectionTestError::Cancelled
    );
    assert_eq!(
        errors::adb_test_error(&AdbError::Timeout),
        errors::test_timeout_error()
    );
    assert_eq!(
        errors::ftp_test_error(&FtpError::Cancelled),
        ConnectionTestError::Cancelled
    );
    assert_eq!(
        errors::ftp_test_error(&FtpError::Timeout),
        errors::test_timeout_error()
    );
    assert_eq!(
        errors::adb_test_error(&AdbError::Unauthorized),
        nyaterm_i18n::t!("android.errors.unauthorized")
            .to_string()
            .into()
    );
    assert_eq!(
        errors::ftp_test_error(&FtpError::AuthenticationFailed),
        nyaterm_i18n::t!("ftpErrors.authentication")
            .to_string()
            .into()
    );
    // A server without anonymous access must say so instead of reporting a
    // wrong password, which sent users looking for credentials they never had.
    assert_eq!(
        errors::ftp_test_error(&FtpError::AnonymousLoginRejected),
        nyaterm_i18n::t!("ftpErrors.anonymousDisabled")
            .to_string()
            .into()
    );
}

#[test]
fn adb_test_reports_missing_platform_tools_locally() {
    use nyaterm_android::error::AdbError;

    assert_eq!(
        errors::adb_test_error(&AdbError::ExecutableMissing),
        nyaterm_i18n::t!("android.errors.executableMissing")
            .to_string()
            .into()
    );
}

#[test]
fn telnet_test_uses_the_draft_auto_login_credentials() {
    use crate::features::connections::connection_runtime::helpers::build_saved_connection_from_editor;
    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::{TestAppCleanup, TestConfigDir};

    let config_dir = TestConfigDir::new("nyaterm-connection-test-telnet-draft");
    let mut cx = gpui::TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, config_dir.path(), "local");
    app.update(&mut cx, |app, cx| {
        let mut editor = app.new_preferred_connection_editor_state(None, false, cx);
        editor.kind = ConnectionKindTab::Telnet;
        editor.host = "telnet.example.test".into();
        editor.port = "23".into();
        editor.username = "telnet-user".into();
        editor.auth_mode = "password".into();
        editor.password_source = ConnectionEditorPasswordSource::Direct;
        editor.password_edit = ConnectionPasswordEdit::Replace;
        editor.password = "telnet-secret".into();

        let built = build_saved_connection_from_editor(&editor).expect("draft builds");
        let mut context = app.ssh_session_config_build_context();
        context.attempt = ConnectionAttempt::default();
        let config = telnet_config_from_draft(&built, &context).expect("draft Telnet");
        assert_eq!(config.host, "telnet.example.test");
        assert_eq!(config.port, 23);
        assert_eq!(config.username, "telnet-user");
        assert_eq!(
            config.password.as_ref().map(|value| value.expose_secret()),
            Some("telnet-secret")
        );
        assert!(config.auto_login.enabled);
    });
}

#[test]
fn vnc_test_uses_the_draft_password() {
    use crate::features::connections::connection_runtime::helpers::build_saved_connection_from_editor;
    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::{TestAppCleanup, TestConfigDir};

    let config_dir = TestConfigDir::new("nyaterm-connection-test-vnc-draft");
    let mut cx = gpui::TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, config_dir.path(), "local");
    app.update(&mut cx, |app, cx| {
        let mut editor = app.new_preferred_connection_editor_state(None, false, cx);
        editor.kind = ConnectionKindTab::Vnc;
        editor.host = "vnc.example.test".into();
        editor.port = "5900".into();
        editor.auth_mode = "password".into();
        editor.password_source = ConnectionEditorPasswordSource::Direct;
        editor.password_edit = ConnectionPasswordEdit::Replace;
        editor.password = "vnc-secret".into();
        editor.vnc_security.mode = "vnc-auth".into();

        let built = build_saved_connection_from_editor(&editor).expect("draft builds");
        let context = app.ssh_session_config_build_context();
        let password = vnc_password_from_draft(&built, &context).expect("draft VNC password");
        assert_eq!(
            password.as_ref().map(|value| value.expose_secret()),
            Some("vnc-secret")
        );
        let nyaterm_core::ConnectionType::Vnc { security, .. } = &built.config else {
            panic!("draft must stay VNC");
        };
        assert_eq!(
            nyaterm_remote_desktop::parse_vnc_security_mode(&security.mode),
            nyaterm_remote_desktop::VncSecurityMode::VncAuth
        );
    });
}

#[test]
fn ftp_test_uses_the_draft_password_instead_of_skipping_authentication() {
    use nyaterm_files::ftp::FtpLogin;

    use crate::features::connections::connection_runtime::helpers::build_saved_connection_from_editor;
    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::{TestAppCleanup, TestConfigDir};

    let config_dir = TestConfigDir::new("nyaterm-connection-test-ftp-draft");
    let mut cx = gpui::TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, config_dir.path(), "local");
    app.update(&mut cx, |app, cx| {
        let mut editor = app.new_preferred_connection_editor_state(None, false, cx);
        editor.kind = ConnectionKindTab::Ftp;
        editor.host = "ftp.example.test".into();
        editor.port = "21".into();
        editor.username = "ftp-user".into();
        editor.auth_mode = "password".into();
        editor.password_source = ConnectionEditorPasswordSource::Direct;
        editor.password_edit = ConnectionPasswordEdit::Replace;
        editor.password = "ftp-secret".into();

        let built = build_saved_connection_from_editor(&editor).expect("draft builds");
        let context = app.ssh_session_config_build_context();
        let login = ftp_login_from_draft(&built, "ftp-user", &context).expect("draft FTP login");
        assert_eq!(login.username(), "ftp-user");
        let FtpLogin::Password { password, .. } = login else {
            panic!("a password draft must not become an anonymous login");
        };
        assert_eq!(password.expose_secret(), "ftp-secret");
    });
}

#[test]
fn ftp_test_attempts_an_empty_password_instead_of_requiring_one() {
    use nyaterm_files::ftp::FtpLogin;

    use crate::features::connections::connection_runtime::helpers::build_saved_connection_from_editor;
    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::{TestAppCleanup, TestConfigDir};

    let config_dir = TestConfigDir::new("nyaterm-connection-test-ftp-empty-password");
    let mut cx = gpui::TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, config_dir.path(), "local");
    app.update(&mut cx, |app, cx| {
        let mut editor = app.new_preferred_connection_editor_state(None, false, cx);
        editor.kind = ConnectionKindTab::Ftp;
        editor.host = "ftp.example.test".into();
        editor.port = "21".into();
        editor.username = "ftp-user".into();
        editor.auth_mode = "password".into();
        editor.password_source = ConnectionEditorPasswordSource::Direct;
        editor.password_edit = ConnectionPasswordEdit::Replace;
        editor.password = Default::default();

        let built = build_saved_connection_from_editor(&editor).expect("draft builds");
        let context = app.ssh_session_config_build_context();
        let login = ftp_login_from_draft(&built, "ftp-user", &context)
            .expect("an empty password is allowed");
        let FtpLogin::Password { username, password } = login else {
            panic!("an empty password draft must stay in password mode");
        };
        assert_eq!(username, "ftp-user");
        assert!(password.expose_secret().is_empty());
    });
}

#[test]
fn ftp_test_preserves_whitespace_only_passwords() {
    use nyaterm_files::ftp::FtpLogin;

    use crate::features::connections::connection_runtime::helpers::build_saved_connection_from_editor;
    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::{TestAppCleanup, TestConfigDir};

    let config_dir = TestConfigDir::new("nyaterm-connection-test-ftp-whitespace-password");
    let mut cx = gpui::TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, config_dir.path(), "local");
    app.update(&mut cx, |app, cx| {
        let mut editor = app.new_preferred_connection_editor_state(None, false, cx);
        editor.kind = ConnectionKindTab::Ftp;
        editor.host = "ftp.example.test".into();
        editor.port = "21".into();
        editor.username = "ftp-user".into();
        editor.auth_mode = "password".into();
        editor.password_source = ConnectionEditorPasswordSource::Direct;
        editor.password_edit = ConnectionPasswordEdit::Replace;
        editor.password = "   ".into();

        let built = build_saved_connection_from_editor(&editor).expect("draft builds");
        let context = app.ssh_session_config_build_context();
        let login = ftp_login_from_draft(&built, "ftp-user", &context)
            .expect("whitespace is part of the secret");
        let FtpLogin::Password { password, .. } = login else {
            panic!("a whitespace-only password must stay in password mode");
        };
        assert_eq!(password.expose_secret(), "   ");
    });
}

#[test]
fn ftp_test_keeps_locked_password_errors() {
    use crate::features::connections::connection_runtime::helpers::build_saved_connection_from_editor;
    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::{TestAppCleanup, TestConfigDir};

    let config_dir = TestConfigDir::new("nyaterm-connection-test-ftp-locked-password");
    let mut cx = gpui::TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, config_dir.path(), "local");
    app.update(&mut cx, |app, cx| {
        let mut editor = app.new_preferred_connection_editor_state(None, false, cx);
        editor.kind = ConnectionKindTab::Ftp;
        editor.host = "ftp.example.test".into();
        editor.port = "21".into();
        editor.username = "ftp-user".into();
        editor.auth_mode = "password".into();
        editor.password_source = ConnectionEditorPasswordSource::Direct;
        editor.password_edit = ConnectionPasswordEdit::Replace;
        editor.password = "ftp-secret".into();

        let mut built = build_saved_connection_from_editor(&editor).expect("draft builds");
        let auth = built.auth.as_mut().expect("FTP draft has auth");
        auth.password = None;
        auth.password_id = None;
        auth.account_id = None;
        auth.has_password = true;

        let context = app.ssh_session_config_build_context();
        let error = ftp_login_from_draft(&built, "ftp-user", &context)
            .expect_err("a locked saved password must not fall back to an empty password");
        assert_eq!(
            error,
            nyaterm_i18n::t!("passwordManager.lockedConnectionPassword").to_string()
        );
    });
}

#[test]
fn ssh_test_builds_from_the_unsaved_draft_instead_of_the_saved_connection() {
    use crate::features::connections::connection_runtime::helpers::build_saved_connection_from_editor;
    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::{TestAppCleanup, TestConfigDir};

    let config_dir = TestConfigDir::new("nyaterm-connection-test-ssh-draft");
    let mut cx = gpui::TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, config_dir.path(), "local");
    app.update(&mut cx, |app, cx| {
        let mut editor = app.new_preferred_connection_editor_state(None, false, cx);
        editor.kind = ConnectionKindTab::Ssh;
        editor.host = "draft.example.test".into();
        editor.port = "2222".into();
        editor.username = "draft-user".into();
        editor.auth_mode = "password".into();
        editor.password_source = ConnectionEditorPasswordSource::Direct;
        editor.password_edit = ConnectionPasswordEdit::Replace;
        editor.password = "draft-secret".into();

        let mut built = build_saved_connection_from_editor(&editor).expect("draft builds");
        built.id = nyaterm_core::uuid();
        let mut context = app.ssh_session_config_build_context();
        context.attempt = ConnectionAttempt::default();
        let config = context.build_config(&built).expect("draft SSH config");
        assert_eq!(config.host, "draft.example.test");
        assert_eq!(config.port, 2222);
        assert_eq!(config.username, "draft-user");
        assert_eq!(
            config.password.as_ref().map(|value| value.expose_secret()),
            Some("draft-secret"),
            "the unsaved password must reach the probe"
        );
    });
}

#[test]
fn ssh_test_uses_the_selected_private_key() {
    use nyaterm_store::StoreDomain;

    use crate::features::connections::connection_runtime::helpers::build_saved_connection_from_editor;
    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::{TestAppCleanup, TestConfigDir};

    let config_dir = TestConfigDir::new("nyaterm-connection-test-ssh-key");
    let mut cx = gpui::TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, config_dir.path(), "local");
    app.update(&mut cx, |app, cx| {
        let key_id = app
            .store_blocking_client()
            .request_mutation_fn(StoreDomain::Security, |store| {
                store.save_ssh_key(nyaterm_core::models::credentials::SshKey {
                    id: String::new(),
                    sort_order: 0,
                    name: "draft key".into(),
                    key: Some("fixture-key-data".into()),
                    cert: None,
                    passphrase: None,
                    key_file_path: None,
                    cert_file_path: None,
                    has_key_data: true,
                    has_cert_data: false,
                })
            })
            .expect("save key");
        let mut editor = app.new_preferred_connection_editor_state(None, false, cx);
        editor.kind = ConnectionKindTab::Ssh;
        editor.host = "key.example.test".into();
        editor.port = "22".into();
        editor.username = "demo".into();
        editor.auth_mode = "key".into();
        editor.key_id = Some(key_id);

        let mut built = build_saved_connection_from_editor(&editor).expect("draft builds");
        built.id = nyaterm_core::uuid();
        let context = app.ssh_session_config_build_context();
        let config = context.build_config(&built).expect("key auth config");
        assert!(
            config.key_auth.is_some(),
            "the selected private key must reach the probe"
        );
        assert!(!config.agent_auth);
    });
}

#[test]
fn ssh_test_uses_the_selected_agent() {
    use crate::features::connections::connection_runtime::helpers::build_saved_connection_from_editor;
    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::{TestAppCleanup, TestConfigDir};

    let config_dir = TestConfigDir::new("nyaterm-connection-test-ssh-agent");
    let mut cx = gpui::TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, config_dir.path(), "local");
    app.update(&mut cx, |app, cx| {
        let mut editor = app.new_preferred_connection_editor_state(None, false, cx);
        editor.kind = ConnectionKindTab::Ssh;
        editor.host = "agent.example.test".into();
        editor.port = "22".into();
        editor.username = "demo".into();
        editor.auth_mode = "agent".into();
        // Agent endpoints are platform-scoped; use a non-default endpoint
        // that this target can actually resolve.
        let (selected, expected) = if cfg!(windows) {
            (
                nyaterm_core::SshAgentEndpoint::WindowsOpenSsh,
                nyaterm_transport::SshAgentEndpoint::WindowsOpenSsh,
            )
        } else {
            (
                nyaterm_core::SshAgentEndpoint::Environment {
                    variable: "NYATERM_TEST_AGENT".into(),
                },
                nyaterm_transport::SshAgentEndpoint::Environment {
                    variable: "NYATERM_TEST_AGENT".into(),
                },
            )
        };
        editor.agent_endpoint = selected;

        let mut built = build_saved_connection_from_editor(&editor).expect("draft builds");
        built.id = nyaterm_core::uuid();
        let context = app.ssh_session_config_build_context();
        let config = context.build_config(&built).expect("agent auth config");
        assert!(config.agent_auth, "agent auth must reach the probe");
        assert!(config.key_auth.is_none());
        assert_eq!(config.agent_endpoint, expected);
    });
}
