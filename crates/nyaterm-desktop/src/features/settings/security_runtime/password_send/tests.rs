use crate::features::NyaTermApp;
use crate::features::test_support::{app_with_visible_local_session, session_focus_test_window};
use crate::models::security::SecurityPasswordSendRequest;
use crate::models::{SecurityUnlockAction, SessionLaunchConfig};
use crate::test_support::{TestAppCleanup, TestConfigDir};
use gpui::{Entity, TestAppContext};
use nyaterm_core::SecretString;
use nyaterm_core::models::credentials::DecryptedSavedPassword;
use nyaterm_recording::recording::{
    ExistingFileBehavior, RecordingContext, RecordingMode, RecordingProfile,
    RecordingRotationPolicy,
};
use nyaterm_store::ConnectionStore;
use nyaterm_transport::{SessionManager, TelnetSessionConfig};
use std::io::Read;
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Fixture {
    cx: TestAppContext,
    app: Entity<NyaTermApp>,
    manager: Arc<SessionManager>,
    ids: Vec<String>,
    streams: Vec<TcpStream>,
    _cleanup: TestAppCleanup,
    _dir: TestConfigDir,
}

impl Fixture {
    fn new() -> Self {
        let dir = TestConfigDir::new("nyaterm-password-send");
        let store = ConnectionStore::open(dir.path().join("config")).unwrap();
        store
            .save_password(
                serde_json::from_value(serde_json::json!({
                    "id": "account", "name": "Fixture account", "username": "fixture-user",
                    "password": "测试-fixture"
                }))
                .unwrap(),
            )
            .unwrap();
        drop(store);
        let mut cx = TestAppContext::single();
        let cleanup = TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, dir.path(), "fixture");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let (manager, ids) = app.update(&mut cx, |app, cx| {
            app.security.complete_unlock();
            app.start_command_persistence_event_drain(cx);
            let manager = app.session.manager_handle();
            let metadata = app.session.metadata("fixture").unwrap().clone();
            let mut ids = Vec::new();
            app.sync_input.create_group();
            for index in 0..2 {
                let config = TelnetSessionConfig {
                    host: "127.0.0.1".into(),
                    port: listener.local_addr().unwrap().port(),
                    raw_tcp: true,
                    encoding: "GB18030".into(),
                    ..Default::default()
                };
                let info = manager.create_telnet_session(config.clone()).unwrap();
                let mut metadata = metadata.clone();
                metadata.launch_config = SessionLaunchConfig::Telnet(config);
                app.session.register_session_metadata(&info.id, metadata);
                app.terminal
                    .seed_session_view(info.id.clone(), "$ ".into(), "GB18030");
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
                            cols: 80,
                            rows: 24,
                            term_type: Some("xterm-256color".into()),
                            encoding: "UTF-8".into(),
                            started_at: time::OffsetDateTime::now_utc(),
                        },
                        RecordingProfile {
                            mode: RecordingMode::Raw,
                            base_path: dir.path().into(),
                            path_template: "unused.log".into(),
                            include_timestamps: false,
                            include_io_labels: false,
                            include_session_metadata: false,
                            rotation: RecordingRotationPolicy::Session,
                            existing_file_behavior: ExistingFileBehavior::Unique,
                            include_binary_transfer_payloads: false,
                            include_input: true,
                        },
                        Some(dir.path().join(format!("{index}.bin"))),
                        4096,
                    )
                    .unwrap();
                ids.push(info.id);
            }
            app.session.select_active_session(&ids[0]);
            (manager, ids)
        });
        let streams = (0..2)
            .map(|_| {
                let stream = listener.accept().unwrap().0;
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                stream
            })
            .collect();
        Self {
            cx,
            app,
            manager,
            ids,
            streams,
            _cleanup: cleanup,
            _dir: dir,
        }
    }

    fn begin(&mut self) -> SecurityPasswordSendRequest {
        self.app.update(&mut self.cx, |app, _| {
            app.begin_security_password_send("account".into()).unwrap()
        })
    }

    fn wait_for_send(&mut self, request: &SecurityPasswordSendRequest) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            self.cx.run_until_parked();
            if !self.app.update(&mut self.cx, |app, _| {
                app.security.password_send_is_current(request.request_id)
            }) {
                break;
            }
            assert!(Instant::now() < deadline, "password load did not complete");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn assert_wire_and_privacy(&mut self, sent: &str) {
        self.app.update(&mut self.cx, |app, _| {
            for id in &self.ids {
                let completion = app.recording.writer().stop_complete(id.clone()).unwrap();
                assert!(completion.error.is_none());
                assert!(
                    std::fs::read(completion.input_file_path.unwrap())
                        .unwrap()
                        .is_empty()
                );
                assert!(
                    app.session
                        .command_history_for(id)
                        .is_none_or(|history| history.is_empty())
                );
                app.write_session_protocol_response(id, b"END").unwrap();
            }
            assert!(app.commands.command_history().is_empty());
            assert!(app.terminal.take_pending_command_history_entry().is_none());
        });
        let mut expected = nyaterm_core::character_encoding::CharacterEncoding::Gb18030
            .encode(sent)
            .unwrap();
        expected.extend_from_slice(b"END");
        for (stream, expected) in self.streams.iter_mut().zip([expected, b"END".to_vec()]) {
            let mut bytes = vec![0; expected.len()];
            stream.read_exact(&mut bytes).unwrap();
            assert_eq!(bytes, expected);
        }
        let client = self
            .app
            .update(&mut self.cx, |app, _| app.store_blocking_client());
        assert!(
            client
                .request_fn(nyaterm_store::StoreDomain::Commands, |store| store
                    .list_command_history(64))
                .unwrap()
                .is_empty()
        );
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        for id in &self.ids {
            let _ = self.manager.close(id);
        }
    }
}

fn loaded_password(value: &str) -> Result<Option<DecryptedSavedPassword>, String> {
    Ok(Some(DecryptedSavedPassword {
        id: "account".into(),
        name: "Fixture account".into(),
        username: "fixture-user".into(),
        password: Some(SecretString::from(value)),
    }))
}

#[test]
fn password_send_cache_and_async_load_skip_broadcast_recording_and_history() {
    let mut f = Fixture::new();
    let cached = f.begin();
    f.app.update(&mut f.cx, |app, cx| {
        app.security
            .reveal_password("account".into(), "缓存-fixture".into());
        app.resume_security_password_send(cached.clone(), cx);
        // Replaying a successful request must not type the password twice.
        app.resume_security_password_send(cached.clone(), cx);
        app.security.hide_revealed_password("account");
    });
    let loaded = f.begin();
    f.app.update(&mut f.cx, |app, cx| {
        app.resume_security_password_send(loaded.clone(), cx)
    });
    f.wait_for_send(&loaded);
    let multiline = f.begin();
    f.app.update(&mut f.cx, |app, cx| {
        app.finish_security_password_load(&multiline, loaded_password("line1\rline2"), cx);
    });
    f.assert_wire_and_privacy("缓存-fixture测试-fixtureline1\rline2");
}

#[test]
fn password_send_async_result_is_cancelled_after_switching_away_and_back() {
    for switch_back in [false, true] {
        let mut f = Fixture::new();
        let request = f.begin();
        f.app.update(&mut f.cx, |app, cx| {
            app.resume_security_password_send(request.clone(), cx);
            app.session.select_active_session(&f.ids[1]);
            if switch_back {
                app.session.select_active_session(&f.ids[0]);
            }
        });
        f.wait_for_send(&request);
        f.assert_wire_and_privacy("");
    }
}

#[test]
fn password_send_unlock_continuation_keeps_the_original_target() {
    let mut f = Fixture::new();
    let request = f.begin();
    f.app.update(&mut f.cx, |app, _| {
        app.security
            .set_pending_unlock_action(Some(SecurityUnlockAction::SendPassword(request)));
        app.session.select_active_session(&f.ids[1]);
        app.session.select_active_session(&f.ids[0]);
    });
    let window = &mut session_focus_test_window(&mut f.cx, &f.app);
    window.update(|window, cx| {
        f.app.update(cx, |app, cx| {
            let action = app.security.complete_unlock().unwrap();
            app.execute_security_unlock_action(action, window, cx);
        });
    });
    f.assert_wire_and_privacy("");
}

#[test]
fn password_send_load_rejects_disconnection_replacement_lock_and_account_changes() {
    for change in [
        "disconnect",
        "reconnect",
        "close",
        "replace",
        "lock",
        "catalog",
        "cancel",
    ] {
        let mut f = Fixture::new();
        let request = f.begin();
        f.app.update(&mut f.cx, |app, cx| {
            match change {
                "disconnect" => {
                    app.session.mark_session_disconnected(&f.ids[0]);
                }
                "reconnect" => {
                    app.session.mark_session_disconnected(&f.ids[0]);
                    app.session.clear_session_disconnected(&f.ids[0]);
                }
                "close" => {
                    app.session.remove_session_catalog(&f.ids[0]);
                }
                "replace" => {
                    let metadata = app.session.metadata(&f.ids[0]).unwrap().clone();
                    app.session.register_session_metadata(&f.ids[0], metadata);
                }
                "lock" => {
                    app.security.lock_secrets();
                    app.security.complete_unlock();
                }
                "catalog" => app.security.replace_catalog(vec![], vec![], vec![], vec![]),
                "cancel" => app.security.cancel_unlock_prompt(),
                _ => unreachable!(),
            }
            app.finish_security_password_load(&request, loaded_password("cancelled-fixture"), cx);
            assert!(!app.security.password_send_is_current(request.request_id));
        });
        // Removed/disconnected catalogs reject even protocol sentinels; restore metadata
        // only after the stale callback has been processed, for the wire assertion.
        f.app.update(&mut f.cx, |app, _| {
            if app.session.metadata(&f.ids[0]).is_none() {
                let metadata = app.session.metadata(&f.ids[1]).unwrap().clone();
                app.session.register_session_metadata(&f.ids[0], metadata);
            }
            app.session.clear_session_disconnected(&f.ids[0]);
        });
        f.assert_wire_and_privacy("");
    }
}

#[test]
fn password_send_rejects_missing_session_reading_mode_and_empty_or_failed_loads() {
    let mut f = Fixture::new();
    f.app.update(&mut f.cx, |app, cx| {
        app.session.clear_active_session();
        assert!(app.begin_security_password_send("account".into()).is_none());
        app.session.select_active_session(&f.ids[0]);
        app.toggle_terminal_local_mode(cx);
        assert!(app.begin_security_password_send("account".into()).is_none());
        app.exit_terminal_local_mode(cx);
    });
    for result in [
        loaded_password(""),
        Ok(None),
        Err("synthetic load error".into()),
    ] {
        let request = f.begin();
        f.app.update(&mut f.cx, |app, cx| {
            app.finish_security_password_load(&request, result, cx);
            assert!(!app.security.password_send_is_current(request.request_id));
        });
    }
    f.assert_wire_and_privacy("");
}

#[test]
fn password_send_new_click_supersedes_pending_result_without_consuming_new_authorization() {
    let mut f = Fixture::new();
    let first = f.begin();
    let second = f.begin();
    f.app.update(&mut f.cx, |app, cx| {
        app.finish_security_password_load(&first, loaded_password("obsolete"), cx);
        assert!(app.security.password_send_is_current(second.request_id));
        app.finish_security_password_load(&second, loaded_password("current"), cx);
    });
    f.assert_wire_and_privacy("current");
}

#[test]
fn password_send_store_write_revokes_loaded_secret_before_catalog_refresh() {
    let mut f = Fixture::new();
    let request = f.begin();
    let client = f
        .app
        .update(&mut f.cx, |app, _| app.store_blocking_client());
    client
        .request_fn(nyaterm_store::StoreDomain::Security, |store| {
            let mut account = store.load_password_by_id("account")?.unwrap();
            account.name = "Renamed fixture account".into();
            store.save_password(account)
        })
        .unwrap();
    f.app.update(&mut f.cx, |app, cx| {
        assert_ne!(app.credential_access_stamp(), request.access_stamp);
        app.finish_security_password_load(&request, loaded_password("stale-fixture"), cx);
    });
    f.assert_wire_and_privacy("");
}

#[test]
fn password_send_button_uses_the_sensitive_path_for_a_revealed_password() {
    let mut f = Fixture::new();
    f.app.update(&mut f.cx, |app, _| {
        let mut summary = app.settings.summary().clone();
        summary.has_master_password = true;
        app.settings.replace_summary(summary);
        app.security
            .reveal_password("account".into(), "button-fixture".into());
    });
    let window = &mut session_focus_test_window(&mut f.cx, &f.app);
    window.update(|window, cx| {
        f.app.update(cx, |app, cx| {
            app.send_security_password_to_session("account".into(), window, cx)
        });
    });
    f.assert_wire_and_privacy("button-fixture");
}

#[test]
fn password_send_rejects_nonterminal_workspace_even_with_an_active_session() {
    let mut f = Fixture::new();
    f.app.update(&mut f.cx, |app, _| {
        let group = app
            .shell
            .workspace
            .focused_group
            .clone()
            .unwrap_or_else(|| "fixture-group".into());
        app.shell
            .restore_terminal_window_tree(Some(crate::models::TerminalWindowNode::Leaf {
                id: group.clone(),
                tab_ids: vec![crate::models::WorkspaceTabId::settings_key()],
                active_tab_id: Some(crate::models::WorkspaceTabId::settings_key()),
            }));
        app.shell.workspace.focused_group = Some(group);
        assert!(app.begin_security_password_send("account".into()).is_none());
    });
    f.assert_wire_and_privacy("");
}

#[test]
fn password_send_rejects_a_terminal_owned_by_a_protocol_transfer() {
    let mut f = Fixture::new();
    let request = f.begin();
    f.app.update(&mut f.cx, |app, cx| {
        app.process_zmodem_output(&f.ids[0], b"**\x18B01", cx);
        assert!(app.zmodem_owns_terminal_input(&f.ids[0]));
        assert!(app.begin_security_password_send("account".into()).is_none());
        assert!(!app.send_security_password_value(
            &request,
            SecretString::from("blocked-fixture"),
            cx
        ));
        app.clear_zmodem_session(&f.ids[0], cx);
    });
}
