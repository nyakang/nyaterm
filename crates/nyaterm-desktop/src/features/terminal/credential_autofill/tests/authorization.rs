use super::fixtures::{
    account_password_auth, app_with_account_backed_session, ssh_connection, test_credential_target,
    test_saved_credential,
};
use crate::features::test_support::app_with_visible_local_session;
use crate::models::{
    CredentialAutofillAction, CredentialAutofillMatchEvent, CredentialAutofillMatchRequest,
    CredentialAutofillMatchRequestKey, CredentialAutofillTarget, PendingCredentialAutofill,
    SessionLaunchConfig, credential_autofill_action, credential_autofill_target_display_name,
    otp_prompt_target,
};
use crate::test_support::TestConfigDir;
use gpui::{AppContext as _, TestAppContext};
use nyaterm_core::{ConnectionAuth, ConnectionPasswordSource, CredentialPromptKind};
use nyaterm_store::StoreDomain;

#[test]
fn credential_window_ends_at_a_real_empty_prompt_but_survives_missing_frames() {
    let dir = TestConfigDir::new("nyaterm-empty-credential-prompt");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
    cx.update_entity(&app, |app, cx| {
        for prompt in ["", "   ", "$ "] {
            app.terminal
                .seed_session_view("s1".into(), "Password: ".into(), "UTF-8");
            let view = app.terminal.view.views.get_mut("s1").unwrap();
            view.frame_snapshot = Some(std::sync::Arc::new(view.screen.viewport_snapshot(0)));
            app.sync_credential_autofill_from_active_snapshot(cx);
            assert!(app.is_credential_prompt_input_mode());
            app.note_shell_editing_input(b"synthetic-no-echo", cx);
            assert!(app.terminal.editing.predicted_input().value.is_empty());
            app.terminal
                .view
                .views
                .get_mut("s1")
                .unwrap()
                .frame_snapshot = None;
            app.sync_credential_autofill_from_active_snapshot(cx);
            assert!(app.is_credential_prompt_input_mode());

            app.terminal
                .seed_session_view("s1".into(), format!("Password: \r\n{prompt}"), "UTF-8");
            let view = app.terminal.view.views.get_mut("s1").unwrap();
            view.frame_snapshot = Some(std::sync::Arc::new(view.screen.viewport_snapshot(0)));
            app.sync_credential_autofill_from_active_snapshot(cx);
            assert!(!app.is_credential_prompt_input_mode());
            assert!(app.terminal.assist.credential_autofill_buffer.is_empty());
        }
    });
}
#[test]
fn empty_prompt_preserves_only_current_unexpired_pending_credentials() {
    let dir = TestConfigDir::new("nyaterm-empty-pending-credential");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, dir.path(), "s1");
    cx.update_entity(&app, |app, cx| {
        for (session, expiry, protected) in [
            ("s1", u64::MAX, true),
            ("s1", 0, false),
            ("other", u64::MAX, false),
        ] {
            app.terminal.assist.credential_prompt_input_until_ms = u64::MAX;
            app.terminal.assist.credential_autofill_pending =
                Some(crate::models::PendingCredentialAutofill {
                    session_id: session.into(),
                    candidate: "fixture".into(),
                    expires_at_ms: expiry,
                });
            app.sync_credential_autofill_prompt_text("s1", String::new(), cx);
            assert_eq!(app.is_credential_prompt_input_mode(), protected);
            assert_eq!(
                app.terminal.assist.credential_autofill_pending.is_some(),
                protected
            );
        }
    });
}
#[test]
fn empty_vault_protects_manual_password_input_without_candidates() {
    for saved_password in [true, false] {
        let root = TestConfigDir::new("nyaterm-empty-vault-input-protection");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let auth = saved_password.then(|| ConnectionAuth {
            mode: "password".into(),
            password_source: Some(ConnectionPasswordSource::Connection),
            password: Some(nyaterm_core::SecretString::from("connection-fixture")),
            ..Default::default()
        });
        let app =
            app_with_account_backed_session(&mut cx, &root, ssh_connection("root", auth), "root");
        cx.update_entity(&app, |app, cx| {
            assert!(app.credential_autofill_enabled());
            assert!(app.security.credentials().is_empty());
            app.terminal.seed_session_view(
                SESSION_ID.into(),
                "[sudo] password for root: ".into(),
                "UTF-8",
            );
            let view = app.terminal.view.views.get_mut(SESSION_ID).unwrap();
            view.frame_snapshot = Some(std::sync::Arc::new(view.screen.viewport_snapshot(0)));
            // Exercise the production scheduler, including its idle fast path.
            app.drain_pending_credential_autofill_detection(cx);
            app.drain_pending_credential_autofill_detection(cx);
            assert!(app.is_credential_prompt_input_mode());
            assert!(app.terminal.assist.credential_suggestions.is_none());
            assert!(
                app.terminal
                    .assist
                    .credential_autofill_pending_request
                    .is_none()
            );
            app.note_shell_editing_input(b"manual-password-fixture", cx);
            app.note_command_suggestion_input(b"manual-password-fixture", cx);
            assert!(app.terminal.editing.predicted_input().value.is_empty());
            assert!(app.terminal.editing.assist_input().value.is_empty());

            app.terminal.seed_session_view(
                SESSION_ID.into(),
                "[sudo] password for root: \r\nroot@host:~# ".into(),
                "UTF-8",
            );
            let view = app.terminal.view.views.get_mut(SESSION_ID).unwrap();
            view.frame_snapshot = Some(std::sync::Arc::new(view.screen.viewport_snapshot(0)));
            app.drain_pending_credential_autofill_detection(cx);
            assert!(!app.is_credential_prompt_input_mode());
            app.note_shell_editing_input(b"ls", cx);
            app.note_command_suggestion_input(b"ls", cx);
            assert_eq!(app.terminal.editing.predicted_input().value, "ls");
            assert_eq!(app.terminal.editing.assist_input().value, "ls");
        });
    }
}
#[test]
fn localized_prompts_protect_input_and_recording_then_release_the_shell() {
    let root = TestConfigDir::new("nyaterm-localized-prompt");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "s1");
    cx.update_entity(&app, |app, cx| {
        for (prompt, sensitive) in [
            ("[sudo] Mot\u{a0}de\u{202f}passe de alice :", true),
            ("$ ", false),
            ("Parola da cercare:", false),
            ("Utilisateur connecté:", false),
            ("Benutzer online:", false),
            ("Usuario actual:", false),
            ("Utente corrente:", false),
            ("Sifre:", true),
            ("$ ", false),
        ] {
            let view = app.terminal.view.views.get_mut("s1").unwrap();
            view.screen
                .advance(format!("\x1b[2J\x1b[H{prompt}").as_bytes());
            view.frame_snapshot = Some(std::sync::Arc::new(view.screen.viewport_snapshot(0)));
            // Before output observation, recording falls back to the frame.
            if !app.recording.has_observed_prompt("s1") {
                assert_eq!(app.recording_input_is_sensitive("s1"), sensitive);
            }
            app.sync_credential_autofill_from_active_snapshot(cx);
            assert_eq!(app.is_credential_prompt_input_mode(), sensitive, "{prompt}");
            app.observe_recording_prompt_output("s1", &format!("\r\n{prompt}"));
            assert_eq!(
                app.recording_input_is_sensitive("s1"),
                sensitive,
                "{prompt}"
            );
            assert!(!app.recording_input_is_sensitive("other"));
        }
    });
}
#[test]
fn localized_prompt_pending_fill_requires_the_selected_pattern_and_session() {
    use nyaterm_core::credential_autofill::matching::{
        CredentialAutofillMatchRequest, CredentialAutofillMatchRequestKey,
        CredentialAutofillMatcher, PendingCredentialAutofill,
    };
    let root = TestConfigDir::new("nyaterm-localized-pending");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "s1");
    cx.update_entity(&app, |app, _| {
        let mut credential = test_saved_credential("selected");
        credential.password_prompt_regex = Some("Mot".into());
        app.security
            .replace_catalog(vec![], vec![], vec![], vec![credential]);
        let mut matcher = CredentialAutofillMatcher::default();
        for (prompt, session, sends) in [
            ("[sudo] Mot de passe de alice\u{202f}:", "s1", true),
            ("[sudo] Mot de passe de alice\u{202f}:", "other", false),
            ("Password:", "s1", false),
        ] {
            let kind = app.detect_configured_credential_prompt(prompt).unwrap();
            let outcome = matcher.evaluate(CredentialAutofillMatchRequest {
                key: CredentialAutofillMatchRequestKey {
                    request_id: 1,
                    session_id: "s1".into(),
                    prompt_text: prompt.into(),
                },
                current_line: prompt.into(),
                prompt_kind: kind,
                credentials: app.credential_prompt_targets(),
                pending: Some(PendingCredentialAutofill {
                    session_id: session.into(),
                    candidate: "selected".into(),
                    expires_at_ms: u64::MAX,
                }),
            });
            assert_eq!(
                matches!(
                    crate::models::credential_autofill_action(&outcome),
                    crate::models::CredentialAutofillAction::Send { .. }
                ),
                sends
            );
        }
        // An explicit username pattern still takes priority over the built-in password rule.
        let mut credential = test_saved_credential("custom");
        credential.username_prompt_regex = Some("^Mot de passe:$".into());
        app.security
            .replace_catalog(vec![], vec![], vec![], vec![credential]);
        assert_eq!(
            app.detect_configured_credential_prompt("Mot de passe:"),
            Some(CredentialPromptKind::Username)
        );
    });
}
#[test]
fn gateshell_label_above_input_is_detected_and_stale_fills_are_revoked() {
    let root = TestConfigDir::new("nyaterm-gateshell-prompt");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "s1");
    cx.update_entity(&app, |app, cx| {
        let mut credential = test_saved_credential("gate");
        credential.username_prompt_regex = Some(r"<<\s*USERNAME\s*>>".into());
        credential.password_prompt_regex = Some(r"<<\s*PASSWORD\s*>>".into());
        app.security
            .replace_catalog(vec![], vec![], vec![], vec![credential]);
        for (label, kind) in [
            ("USERNAME", CredentialPromptKind::Username),
            ("PASSWORD", CredentialPromptKind::Password),
        ] {
            let view = app.terminal.view.views.get_mut("s1").unwrap();
            view.screen.resize(80, 24);
            view.screen.advance(
                format!("\x1b[2J\x1b[H----<< {label} >>----\r\n\r\npress CTRL-C close\x1b[2;1H")
                    .as_bytes(),
            );
            view.frame_snapshot = Some(std::sync::Arc::new(view.screen.viewport_snapshot(0)));
            app.sync_credential_autofill_from_active_snapshot(cx);
            assert_eq!(
                app.terminal.assist.credential_autofill_buffer,
                format!("----<< {label} >>----")
            );
            assert!(app.is_credential_prompt_input_mode());
            assert!(app.detect_credential_prompt(cx));
            let key = app
                .terminal
                .assist
                .credential_autofill_pending_request
                .clone()
                .unwrap();
            assert_eq!(
                app.detect_configured_credential_prompt(&key.prompt_text),
                Some(kind)
            );
            let generation = app.terminal.assist.credential_autofill_generation;
            // The label remains visible, but a shell now owns the input row.
            let view = app.terminal.view.views.get_mut("s1").unwrap();
            view.screen.advance(b"$ ");
            view.frame_snapshot = Some(std::sync::Arc::new(view.screen.viewport_snapshot(0)));
            app.sync_credential_autofill_from_active_snapshot(cx);
            assert!(
                !app.terminal
                    .assist
                    .credential_fill_is_current(true, generation)
            );
            assert!(
                app.terminal
                    .assist
                    .credential_autofill_pending_request
                    .is_none()
            );
            assert!(!app.is_credential_prompt_input_mode());
        }
    });
}
#[test]
fn disabling_autofill_revokes_username_reads_and_pending_password_authorization() {
    let root = TestConfigDir::new("nyaterm-credential-toggle-pending");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), SESSION_ID);
    cx.update_entity(&app, |app, cx| {
        let target = test_credential_target("c1");
        app.show_credential_panel(
            CredentialPromptKind::Username,
            vec![target.clone()],
            "Username:".into(),
            cx,
        );
        app.select_credential_suggestion(target, cx);
        // A pending password is authorized only after username delivery succeeds.
        assert!(app.terminal.assist.credential_autofill_pending.is_none());
        app.terminal.assist.credential_autofill_pending = Some(
            nyaterm_core::credential_autofill::matching::PendingCredentialAutofill {
                session_id: SESSION_ID.into(),
                candidate: "c1".into(),
                expires_at_ms: u64::MAX,
            },
        );
        let generation = app.terminal.assist.credential_autofill_generation;
        app.toggle_credential_autofill(cx);
        assert!(
            !app.settings
                .summary()
                .interaction_credential_autofill_enabled
        );
        assert!(app.terminal.assist.credential_autofill_pending.is_none());
        assert!(app.terminal.assist.credential_suggestions.is_none());
        app.terminal.assist.credential_autofill_buffer = "Password:".into();
        assert!(!app.detect_credential_prompt(cx));
        app.toggle_credential_autofill(cx);
        assert!(
            !app.terminal
                .assist
                .credential_fill_is_current(true, generation)
        );
    });
}
#[test]
fn disabled_autofill_rejects_pending_detection_and_late_match_events() {
    use crate::models::{
        CredentialAutofillMatchEvent, CredentialAutofillMatchRequestKey, PendingCredentialAutofill,
    };
    use nyaterm_core::credential_autofill::matching::CredentialAutofillMatchOutcome;
    let root = TestConfigDir::new("nyaterm-credential-disabled");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_account_backed_session(
        &mut cx,
        &root,
        ssh_connection("root", Some(account_password_auth())),
        "root",
    );
    cx.update_entity(&app, |app, cx| {
        let key = CredentialAutofillMatchRequestKey {
            request_id: 1,
            session_id: SESSION_ID.into(),
            prompt_text: "Password:".into(),
        };
        app.terminal.assist.credential_autofill_pending = Some(PendingCredentialAutofill {
            session_id: SESSION_ID.into(),
            candidate: "c1".into(),
            expires_at_ms: u64::MAX,
        });
        app.terminal.assist.credential_autofill_pending_request = Some(key.clone());
        app.terminal.assist.credential_autofill_buffer = key.prompt_text.clone();
        app.terminal.assist.credential_autofill_detection_pending = true;
        let mut settings = app.settings.summary().clone();
        settings.interaction_credential_autofill_enabled = false;
        app.settings.replace_summary(settings);
        assert!(!app.detect_credential_prompt(cx));
        assert!(!app.apply_credential_autofill_match_event(
            CredentialAutofillMatchEvent {
                key: key.clone(),
                outcome: CredentialAutofillMatchOutcome::AutoFill {
                    credential: test_credential_target("c1"),
                    kind: CredentialPromptKind::Password
                },
            },
            cx
        ));
        assert!(!app.drain_pending_credential_autofill_detection(cx));
        assert!(app.terminal.assist.credential_autofill_pending.is_none());
        assert!(
            app.terminal
                .assist
                .credential_autofill_pending_request
                .is_none()
        );
        app.toggle_credential_autofill(cx);
        assert!(!app.apply_credential_autofill_match_event(
            CredentialAutofillMatchEvent {
                key,
                outcome: CredentialAutofillMatchOutcome::Suggest {
                    kind: CredentialPromptKind::Password,
                    matches: vec![test_credential_target("c1")],
                    clear_pending: true,
                },
            },
            cx
        ));
        assert!(app.terminal.assist.credential_suggestions.is_none());
    });
}
#[test]
fn credential_fills_skip_sync_peers_history_and_recording_without_prompt_detection() {
    use nyaterm_core::{OtpEntry, SecretString};
    use nyaterm_recording::recording::{
        ExistingFileBehavior, RecordingContext, RecordingMode, RecordingProfile,
        RecordingRotationPolicy,
    };
    use nyaterm_store::ConnectionStore;
    use nyaterm_transport::TelnetSessionConfig;
    use std::io::Read;
    use std::net::TcpListener;
    use std::time::{Duration, Instant};

    let root = TestConfigDir::new("nyaterm-credential-sensitive-wire");
    let store = ConnectionStore::open(root.path().join("config")).unwrap();
    let mut vault = test_saved_credential("vault");
    vault.username = "fixture-user".into();
    vault.password = Some(SecretString::from("vault-fixture"));
    store.save_credential(vault.clone()).unwrap();
    let otp = OtpEntry {
        id: "otp-fixture".into(),
        otp_type: "hotp".into(),
        issuer: "fixture".into(),
        username: "fixture-user".into(),
        prompt_regex: Some("Verification code:".into()),
        secret: Some(SecretString::from("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ")),
        algorithm: "SHA1".into(),
        digits: 6,
        period: 30,
        counter: 0,
        has_secret: true,
    };
    store.save_otp_entry(otp.clone()).unwrap();
    let otp_target = crate::models::otp_prompt_target(&otp).unwrap();
    let connection = ssh_connection(
        "fixture-user",
        Some(ConnectionAuth {
            mode: "password".into(),
            password: Some(SecretString::from("connection-fixture")),
            ..Default::default()
        }),
    );
    store.save_connection(&connection).unwrap();
    let account: nyaterm_core::SavedPassword = serde_json::from_value(serde_json::json!({
        "id":"linked-account", "name":"Linked account", "username":"linked-user", "password":"linked-secret"
    })).unwrap();
    store.save_password(account).unwrap();
    let mut linked = test_saved_credential("linked");
    linked.auth_source = nyaterm_core::models::credentials::CredentialAuthSource::Account;
    linked.account_id = Some("linked-account".into());
    store.save_credential(linked.clone()).unwrap();
    let linked_target =
        CredentialAutofillTarget::Vault(linked.prompt_metadata(&store.list_passwords().unwrap()));
    store.save_password(serde_json::from_value(serde_json::json!({
        "id":"group-second", "name":"Second account", "username":"second-user", "password":"second-secret"
    })).unwrap()).unwrap();
    let mut group = test_saved_credential("group");
    group.auth_source = nyaterm_core::models::credentials::CredentialAuthSource::AccountGroup;
    group.account_ids = vec!["linked-account".into(), "group-second".into()];
    store.save_credential(group.clone()).unwrap();
    let group_targets = group
        .prompt_candidates(&store.list_passwords().unwrap())
        .into_iter()
        .map(CredentialAutofillTarget::Vault)
        .collect::<Vec<_>>();
    drop(store);

    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "fixture");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (manager, ids) = cx.update_entity(&app, |app, cx| {
        app.start_command_persistence_event_drain(cx);
        let manager = app.session.manager_handle();
        let metadata = app.session.metadata("fixture").unwrap().clone();
        let mut ids = Vec::new();
        app.sync_input.create_group();
        for index in 0..2 {
            let config = TelnetSessionConfig {
                host: "127.0.0.1".into(),
                port,
                raw_tcp: true,
                encoding: "UTF-8".into(),
                ..Default::default()
            };
            let info = manager.create_telnet_session(config.clone()).unwrap();
            let mut metadata = metadata.clone();
            metadata.launch_config = SessionLaunchConfig::Telnet(config);
            app.session.register_session_metadata(&info.id, metadata);
            app.terminal
                .seed_session_view(info.id.clone(), "$ ".into(), "UTF-8");
            app.sync_input.toggle_selected_session(info.id.clone());
            app.recording
                .writer()
                .start(
                    info.id.clone(),
                    RecordingContext {
                        session_id: info.id.clone(),
                        session_name: "synthetic".into(),
                        connection_id: None,
                        connection_name: None,
                        group_path: None,
                        protocol: "telnet".into(),
                        host: None,
                        port: None,
                        username: None,
                        started_at: time::OffsetDateTime::now_utc(),
                    },
                    RecordingProfile {
                        mode: RecordingMode::Raw,
                        base_path: root.path().into(),
                        path_template: "unused.log".into(),
                        include_timestamps: false,
                        include_io_labels: false,
                        include_session_metadata: false,
                        rotation: RecordingRotationPolicy::Session,
                        existing_file_behavior: ExistingFileBehavior::Unique,
                        include_binary_transfer_payloads: false,
                        include_input: true,
                    },
                    Some(root.path().join(format!("{index}.bin"))),
                    4096,
                )
                .unwrap();
            ids.push(info.id);
        }
        app.session.select_active_session(&ids[0]);
        (manager, ids)
    });
    let mut streams = (0..2)
        .map(|_| listener.accept().unwrap().0)
        .collect::<Vec<_>>();
    for stream in &streams {
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
    }
    let vault_target = CredentialAutofillTarget::Vault(vault.prompt_metadata(&[]));
    for (kind, target) in [
        (CredentialPromptKind::Username, &vault_target),
        (CredentialPromptKind::Password, &vault_target),
        (CredentialPromptKind::Password, &otp_target),
        (CredentialPromptKind::Username, &linked_target),
        (CredentialPromptKind::Password, &linked_target),
        (CredentialPromptKind::Username, &group_targets[1]),
        (CredentialPromptKind::Password, &group_targets[1]),
        (CredentialPromptKind::Password, &group_targets[0]),
    ] {
        let expected_status = format!(
            "filled {} from '{}'",
            if kind == CredentialPromptKind::Username {
                "username"
            } else if target.is_otp() {
                "code"
            } else {
                "password"
            },
            credential_autofill_target_display_name(target)
        );
        cx.update_entity(&app, |app, cx| {
            assert_eq!(app.sync_peer_session_ids(&ids[0]), vec![ids[1].clone()]);
            assert!(!app.recording_input_is_sensitive(&ids[0]));
            app.terminal.assist.credential_prompt_awaiting_output = false;
            app.shell.set_status(String::new());
            app.send_credential_value(target, kind, &ids[0], cx);
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            if cx.update_entity(&app, |app, _| app.shell.status() == expected_status) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "credential fill callback did not complete: expected {expected_status}, got {}",
                cx.update_entity(&app, |app, _| app.shell.status().to_string())
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        cx.update_entity(&app, |app, _| {
            assert!(app.terminal.assist.credential_prompt_awaiting_output);
            if kind == CredentialPromptKind::Username
                && let CredentialAutofillTarget::Vault(candidate) = target
            {
                assert_eq!(
                    app.terminal
                        .assist
                        .credential_autofill_pending
                        .as_ref()
                        .unwrap()
                        .candidate,
                    candidate.candidate_key()
                );
            }
            app.terminal.assist.observe_credential_prompt_output();
            assert!(!app.terminal.assist.credential_prompt_awaiting_output);
        });
    }
    // The store mutation finishes before GPUI receives the pending secret.
    // Even without a catalog refresh, that result must not reach the wire.
    cx.update_entity(&app, |app, cx| {
        app.send_credential_value(&linked_target, CredentialPromptKind::Password, &ids[0], cx);
    });
    let client = cx.update_entity(&app, |app, _| app.store_blocking_client());
    client
        .request_mutation_fn(nyaterm_store::StoreDomain::Security, |store| {
            let account = store.load_password_by_id("linked-account")?.unwrap();
            store.save_password_with_update(
                account,
                nyaterm_core::models::credentials::PasswordUpdate::Replace(
                    "changed-linked-secret".into(),
                ),
            )
        })
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        cx.run_until_parked();
        if cx.update_entity(&app, |app, _| {
            app.shell
                .status()
                .starts_with("credential fill cancelled because")
        }) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "changed account fill was not cancelled"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    cx.update_entity(&app, |app, cx| {
        app.sync_credential_authorization(cx);
    });
    // A stale click must not send a username or authorize a later password.
    for (kind, target, prompt) in [
        (CredentialPromptKind::Username, &vault_target, "Username:"),
        (
            CredentialPromptKind::Password,
            &otp_target,
            "Verification code:",
        ),
    ] {
        cx.update_entity(&app, |app, cx| {
            let view = app.terminal.view.views.get_mut(&ids[0]).unwrap();
            view.screen.advance(format!("\r\n{prompt} ").as_bytes());
            view.frame_snapshot = Some(std::sync::Arc::new(view.screen.viewport_snapshot(0)));
            app.sync_credential_autofill_from_active_snapshot(cx);
            app.show_credential_panel(kind, vec![target.clone()], prompt.into(), cx);
            let view = app.terminal.view.views.get_mut(&ids[0]).unwrap();
            view.screen.advance(b"\r\n$ ");
            view.frame_snapshot = Some(std::sync::Arc::new(view.screen.viewport_snapshot(0)));
            app.select_credential_suggestion(target.clone(), cx);
            assert!(app.terminal.assist.credential_suggestions.is_none());
            assert!(app.terminal.assist.credential_autofill_pending.is_none());
        });
    }
    // Finish the prompt before the asynchronous result can apply. Do not
    // run a detection tick: the fill callback must check the latest frame.
    for target in [&vault_target, &otp_target] {
        cx.update_entity(&app, |app, cx| {
            let view = app.terminal.view.views.get_mut(&ids[0]).unwrap();
            view.screen.advance(b"\r\nVerification code: ");
            view.frame_snapshot = Some(std::sync::Arc::new(view.screen.viewport_snapshot(0)));
            app.sync_credential_autofill_from_active_snapshot(cx);
            app.send_credential_value(target, CredentialPromptKind::Password, &ids[0], cx);
            let view = app.terminal.view.views.get_mut(&ids[0]).unwrap();
            view.screen.advance(b"\r\n$ ");
            view.frame_snapshot = Some(std::sync::Arc::new(view.screen.viewport_snapshot(0)));
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            if cx.update_entity(&app, |app, _| {
                app.shell
                    .status()
                    .starts_with("credential fill cancelled because")
            }) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "stale fill callback did not complete"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    cx.update_entity(&app, |app, _| {
        for id in &ids {
            assert!(
                app.session
                    .command_history_for(id)
                    .is_none_or(|history| history.is_empty())
            );
            let completion = app.recording.writer().stop_complete(id.clone()).unwrap();
            assert!(completion.error.is_none());
            assert!(
                std::fs::read(completion.input_file_path.unwrap())
                    .unwrap()
                    .is_empty()
            );
            app.write_session_protocol_response(id, b"END").unwrap();
        }
        assert!(app.commands.command_history().is_empty());
        assert!(app.terminal.assist.commands.pending_history_entry.is_none());
    });
    let store_client = cx.update_entity(&app, |app, _| app.store_blocking_client());
    assert!(
        store_client
            .request_fn(nyaterm_store::StoreDomain::Commands, |store| store
                .list_command_history(64))
            .unwrap()
            .is_empty()
    );
    for (stream, expected) in streams.iter_mut().zip([
        b"fixture-user\rvault-fixture\r755224\rlinked-user\rlinked-secret\rsecond-user\rsecond-secret\rlinked-secret\rEND".as_slice(),
        b"END".as_slice(),
    ]) {
        let mut received = vec![0; expected.len()];
        stream.read_exact(&mut received).unwrap();
        assert_eq!(received, expected);
    }
    for id in ids {
        manager.close(&id).unwrap();
    }
}
#[test]
fn credential_reference_catalog_changes_and_lock_revoke_offers_and_pending_secrets() {
    use nyaterm_core::credential_autofill::matching::{
        CredentialAutofillMatchEvent, CredentialAutofillMatchOutcome,
        CredentialAutofillMatchRequestKey, PendingCredentialAutofill,
    };
    let root = TestConfigDir::new("nyaterm-linked-credential-revoke");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), SESSION_ID);
    cx.update_entity(&app, |app, cx| {
        for lock in [false, true] {
            app.security
                .replace_catalog(vec![], vec![], vec![], vec![test_saved_credential("c1")]);
            let target = test_credential_target("c1");
            app.show_credential_panel(
                CredentialPromptKind::Password,
                vec![target.clone()],
                "Password:".into(),
                cx,
            );
            let stamp = app.credential_access_stamp();
            let generation = app.terminal.assist.credential_autofill_generation;
            app.terminal.assist.credential_autofill_pending = Some(PendingCredentialAutofill {
                session_id: SESSION_ID.into(),
                candidate: "c1".into(),
                expires_at_ms: u64::MAX,
            });
            let key = CredentialAutofillMatchRequestKey {
                request_id: 99,
                session_id: SESSION_ID.into(),
                prompt_text: "Password:".into(),
            };
            app.terminal.assist.credential_autofill_pending_request = Some(key.clone());
            if lock {
                app.security.lock_secrets();
            } else {
                app.security.replace_catalog(vec![], vec![], vec![], vec![]);
            }
            assert_ne!(stamp, app.credential_access_stamp());
            assert!(!app.apply_credential_autofill_match_event(
                CredentialAutofillMatchEvent {
                    key,
                    outcome: CredentialAutofillMatchOutcome::AutoFill {
                        credential: target,
                        kind: CredentialPromptKind::Password
                    },
                },
                cx
            ));
            assert!(app.terminal.assist.credential_suggestions.is_none());
            assert!(app.terminal.assist.credential_autofill_pending.is_none());
            assert!(
                !app.terminal
                    .assist
                    .credential_fill_is_current(true, generation)
            );
        }
    });
}
