use super::{
    TRANSFER_UI_COALESCE_WINDOW, transfer_event_needs_browser_context,
    transfer_event_needs_ui_refresh, transfer_navigation_job_is_stale,
};
use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
use crate::features::NyaTermApp;
use crate::models::{
    TransferJobEvent, TransferJobKind, TransferJobOutput, TransferJobResult, TransferJobState,
    TransferJobStatus,
};
use crate::test_support::TestConfigDir;
use gpui::{
    AppContext as _, Entity, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext,
    VisualTestContext, div,
};
use nyaterm_core::{AppRuntime, RuntimeMode};
use nyaterm_files::sftp::SFTP_TRANSFER_CANCELLED;
use nyaterm_files::sftp_transfer_types::{
    SftpPathTransferOptions, SftpTransferProgress, SftpTransferSummary,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[test]
fn external_conflict_keeps_the_job_and_requires_a_new_upload_decision() {
    let test_dir = TestConfigDir::new("nyaterm-external-conflict");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, test_dir.path());
    let local = test_dir.path().join("document.bin");
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let mut job = running_job("external-conflict");
            job.session_id = Some("closed-source".into());
            job.kind = TransferJobKind::OpenExternal {
                remote_path: "/document.bin".into(),
                local_path: Some(local.clone()),
            };
            app.transfer.enqueue_transfer_job(job);
            assert!(app.transfer.begin_external_upload("external-conflict"));
            assert!(!app.transfer.begin_external_upload("external-conflict"));
            app.apply_transfer_event(
                TransferJobResult {
                    id: "external-conflict".into(),
                    event: TransferJobEvent::Finished(Ok(TransferJobOutput::ExternalConflict {
                        remote_path: "/document.bin".into(),
                        raw_path_token: Some("frozen-path".into()),
                        local_path: local.clone(),
                    })),
                },
                window,
                cx,
            );
            assert_eq!(
                app.transfer
                    .transfer_job("external-conflict")
                    .unwrap()
                    .status,
                TransferJobStatus::Failed
            );
            let prompt = app
                .transfer
                .external_sync_prompt("external-conflict")
                .unwrap();
            assert_eq!(prompt.local_path, local);
            assert_eq!(prompt.raw_path_token.as_deref(), Some("frozen-path"));
            assert!(!app.transfer.finish_external_upload("external-conflict"));
        });
    });
}

#[test]
fn external_workspace_path_is_unknown_until_prepared_and_finished_path_is_authoritative() {
    let test_dir = TestConfigDir::new("nyaterm-external-prepared-path");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, test_dir.path());
    let prepared = test_dir.path().join("local/example.txt");
    let opened = test_dir.path().join("final/example.txt");
    // A closed source session lets this test inspect completion without starting a watcher.
    vcx.update(|window, cx| {
            app.update(cx, |app, cx| {
                let mut job = running_job("external");
                job.session_id = Some("closed-source".into());
                job.kind = TransferJobKind::OpenExternal {
                    remote_path: "/remote/example.txt".into(),
                    local_path: None,
                };
                app.transfer.enqueue_transfer_job(job);
                assert!(matches!(
                    &app.transfer.transfer_job("external").unwrap().kind,
                    TransferJobKind::OpenExternal { local_path: None, .. }
                ));
                app.apply_transfer_event(TransferJobResult {
                    id: "external".into(),
                    event: TransferJobEvent::ExternalWorkspacePrepared { local_path: prepared.clone() },
                }, window, cx);
                assert!(matches!(
                    &app.transfer.transfer_job("external").unwrap().kind,
                    TransferJobKind::OpenExternal { local_path: Some(path), .. } if path == &prepared
                ));
                app.apply_transfer_event(TransferJobResult {
                    id: "external".into(),
                    event: TransferJobEvent::Progress(SftpTransferProgress {
                phase: None,
                        remote_path: "/remote/example.txt".into(),
                        local_path: prepared.clone(),
                        bytes_transferred: 3,
                        total_bytes: Some(3),
                        item_count_completed: None,
                        item_count_total: None,
                    }),
                }, window, cx);
                assert_eq!(app.transfer.transfer_job("external").unwrap().progress.as_ref().unwrap().local_path, prepared);
                app.apply_transfer_event(TransferJobResult {
                    id: "external".into(),
                    event: TransferJobEvent::Finished(Ok(TransferJobOutput::ExternalOpened {
                        target: None,
                        remote_path: "/remote/example.txt".into(),
                        raw_path_token: None,
                        local_path: opened.clone(),
                        baseline: nyaterm_files::local_revision::LocalFileVersion {
                            len: 3, modified: None, digest: [0; 32],
                        },
                    })),
                }, window, cx);
                let job = app.transfer.transfer_job("external").unwrap();
                assert_eq!(job.status, TransferJobStatus::Completed);
                assert!(job.progress.is_none());
                assert!(matches!(&job.kind, TransferJobKind::OpenExternal { local_path: Some(path), .. } if path == &opened));
                assert!(job.detail.contains(&opened.display().to_string()));
            });
        });
}

#[test]
fn prepared_workspace_for_a_removed_job_is_ignored() {
    let test_dir = TestConfigDir::new("nyaterm-external-late-prepared");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, test_dir.path());
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            assert!(!app.apply_transfer_event(
                TransferJobResult {
                    id: "removed".into(),
                    event: TransferJobEvent::ExternalWorkspacePrepared {
                        local_path: test_dir.path().join("example.txt"),
                    },
                },
                window,
                cx
            ));
            assert!(app.transfer.transfer_jobs().is_empty());
        });
    });
}

#[test]
fn external_open_completion_watches_the_final_path_and_reports_changes_from_it() {
    let test_dir = TestConfigDir::new("nyaterm-external-final-watch");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, test_dir.path());
    let path = test_dir.path().join("LocalAppData 文件.txt");
    std::fs::write(&path, "original").unwrap();
    let baseline = nyaterm_files::local_revision::read_local_file_version(&path, || false).unwrap();
    // An edit before watcher startup must be compared with the downloaded baseline.
    std::fs::write(&path, "edited").unwrap();
    let mut receiver = vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let mut job = running_job("external-watch");
            job.kind = TransferJobKind::OpenExternal {
                remote_path: "/remote/example.txt".into(),
                local_path: None,
            };
            app.transfer.enqueue_transfer_job(job);
            let receiver = app.transfer.take_transfer_event_receiver().unwrap();
            app.apply_transfer_event(
                TransferJobResult {
                    id: "external-watch".into(),
                    event: TransferJobEvent::Finished(Ok(TransferJobOutput::ExternalOpened {
                        target: None,
                        remote_path: "/remote/example.txt".into(),
                        raw_path_token: Some("opaque-remote-path".into()),
                        local_path: path.clone(),
                        baseline,
                    })),
                },
                window,
                cx,
            );
            receiver
        })
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let event = loop {
        if let Ok(event) = receiver.try_recv() {
            break event;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "final-path watcher did not report the edit"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(event.id, "external-watch");
    assert!(matches!(event.event, TransferJobEvent::ExternalModified {
            local_path, raw_path_token: Some(token), ..
        } if local_path == path && token == "opaque-remote-path"));
}

#[test]
fn closing_shared_app_child_window_keeps_transfer_events_alive() {
    let test_dir = TestConfigDir::new("nyaterm-transfer-child-close");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut main) = hosted(&mut cx, test_dir.path());
    let mut main = main.clone();
    let sender = main.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.transfer.enqueue_transfer_job(running_job("upload"));
            let mut listing = running_job("listing");
            listing.kind = TransferJobKind::ListChildren {
                remote_path: "/remote".into(),
            };
            app.transfer.enqueue_transfer_job(listing);
            app.start_transfer_event_drain(cx);
            app.transfer.transfer_event_sender()
        })
    });
    main.run_until_parked();

    // Like the upload prompt, the child reads the shared app while rendering, then closes.
    let child_app = app.clone();
    let (_, ref mut child) = cx.add_window_view(move |_, _| AppHost { app: child_app });
    child.run_until_parked();
    child.update(|window, _| window.remove_window());
    sender
        .unbounded_send(TransferJobResult {
            id: "upload".into(),
            event: TransferJobEvent::Finished(Ok(TransferJobOutput::Summary(
                SftpTransferSummary {
                    retained_backups: Vec::new(),
                    remote_path: "/remote/upload".into(),
                    local_path: PathBuf::from("/local/upload"),
                    bytes: 3,
                    skipped: false,
                },
            ))),
        })
        .unwrap();
    main.run_until_parked();
    assert!(
        !sender.is_closed(),
        "closing a child window must not terminate the transfer event loop"
    );
    sender
        .unbounded_send(TransferJobResult {
            id: "listing".into(),
            event: TransferJobEvent::Finished(Ok(TransferJobOutput::ChildEntries {
                remote_path: "/remote".into(),
                entries: Vec::new(),
            })),
        })
        .unwrap();
    main.run_until_parked();
    main.update(|_, cx| {
        let transfer = &app.read(cx).transfer;
        assert_eq!(
            transfer.transfer_job("upload").unwrap().status,
            TransferJobStatus::Completed
        );
        // Directory listings are internal jobs removed by the event handler on completion.
        assert!(transfer.transfer_job("listing").is_none());
    });
}

#[test]
fn saved_transfer_with_retained_backup_stays_completed_and_shows_the_backup() {
    let test_dir = TestConfigDir::new("nyaterm-transfer-backup-warning");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, test_dir.path());
    let sender = vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.transfer.enqueue_transfer_job(running_job("saved"));
            app.start_transfer_event_drain(cx);
            app.transfer.transfer_event_sender()
        })
    });
    vcx.run_until_parked();
    sender
        .unbounded_send(TransferJobResult {
            id: "saved".into(),
            event: TransferJobEvent::Finished(Ok(TransferJobOutput::Summary(
                SftpTransferSummary {
                    retained_backups: vec!["/remote/old-backup".into()],
                    remote_path: "/remote/file".into(),
                    local_path: PathBuf::new(),
                    bytes: 3,
                    skipped: false,
                },
            ))),
        })
        .unwrap();
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let app = app.read(cx);
        let job = app.transfer.transfer_job("saved").unwrap();
        assert_eq!(job.status, TransferJobStatus::Completed);
        assert!(job.detail.contains("/remote/old-backup"));
    });
}

#[test]
fn skipped_job_does_not_cancel_other_batch_jobs() {
    let test_dir = TestConfigDir::new("nyaterm-transfer-batch-skip");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, test_dir.path());
    let sender = vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            for id in ["skipped", "completed", "running"] {
                app.transfer.enqueue_transfer_job(running_job(id));
            }
            app.start_transfer_event_drain(cx);
            app.transfer.transfer_event_sender()
        })
    });
    vcx.run_until_parked();
    for (id, skipped) in [("skipped", true), ("completed", false)] {
        sender
            .unbounded_send(TransferJobResult {
                id: id.to_string(),
                event: TransferJobEvent::Finished(Ok(TransferJobOutput::Summary(
                    SftpTransferSummary {
                        retained_backups: Vec::new(),
                        remote_path: format!("/remote/{id}"),
                        local_path: PathBuf::from(id),
                        bytes: 0,
                        skipped,
                    },
                ))),
            })
            .expect("send transfer job result");
    }
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let app = app.read(cx);
        for (id, expected) in [
            ("skipped", TransferJobStatus::Cancelled),
            ("completed", TransferJobStatus::Completed),
            ("running", TransferJobStatus::Running),
        ] {
            let job = app
                .transfer
                .transfer_jobs()
                .iter()
                .find(|job| job.id == id)
                .unwrap();
            assert_eq!(job.status, expected);
        }
    });
}

fn app(cx: &mut TestAppContext, root: &Path) -> gpui::Entity<NyaTermApp> {
    // A uuid rather than a clock reading: these tests run in parallel and
    // Windows' ~15ms clock granularity lets a nanosecond timestamp repeat,
    // which would share one config dir and so one settings database.
    let runtime = AppRuntime::from_parts_for_test(
        RuntimeMode::Portable,
        root.to_path_buf(),
        root.join("config"),
        root.join("logs"),
        root.join("cache"),
        None,
    );
    let stores = UiStoreHandles {
        startup_restore: cx.new(|_| StartupRestoreStore::default()),
        overlays: cx.new(|_| OverlayStore::default()),
    };
    cx.new(|cx| NyaTermApp::new(runtime, stores, cx))
}

/// The drain reaches the app through `update_in`, which resolves the window the
/// app is displayed in. That mapping is only populated by a draw, so these tests
/// need a real window that reads the app -- not just the entity.
struct AppHost {
    app: Entity<NyaTermApp>,
}

impl Render for AppHost {
    fn render(
        &mut self,
        _window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl IntoElement {
        let armed = self.app.read(cx).transfer.transfer_jobs().len();
        div().size_full().child(format!("{armed}"))
    }
}

fn hosted(cx: &mut TestAppContext, root: &Path) -> (Entity<NyaTermApp>, VisualTestContext) {
    let app = app(cx, root);
    let host_app = app.clone();
    let (_, vcx) = cx.add_window_view(move |_, _| AppHost { app: host_app });
    vcx.run_until_parked();
    (app, vcx)
}

fn browser_entry(name: &str) -> nyaterm_files::sftp::SftpFileEntry {
    nyaterm_files::sftp::SftpFileEntry {
        mtp_object: None,
        name: name.to_string(),
        path: format!("/remote/{name}"),
        file_type: nyaterm_files::sftp::SftpFileType::File,
        size: Some(1),
        permissions: None,
        owner: String::new(),
        group: String::new(),
        modified_at: None,
        raw_path_token: None,
        symlink_target_is_directory: false,
    }
}

fn running_job(id: &str) -> TransferJobState {
    TransferJobState {
        source_type: None,
        id: id.to_string(),
        session_id: None,
        kind: TransferJobKind::Download {
            remote_path: format!("/remote/{id}"),
            raw_path_token: None,
            local_path: PathBuf::from(format!("/local/{id}")),
        },
        status: TransferJobStatus::Running,
        detail: String::new(),
        created_at_ms: 0,
        display_name: String::new(),
        entries: Vec::new(),
        summary: None,
        progress: None,
        control: None,
        speed: Default::default(),
    }
}

#[test]
fn adb_upload_completion_updates_the_original_sessions_cache_after_a_tab_switch() {
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let root = nyaterm_core::test_support::TestTempDir::new("nyaterm-adb-upload-refresh");
    let app = crate::features::test_support::app_with_visible_android_session(
        &mut cx,
        root.path(),
        "original",
        "/device",
    );
    let vcx = &mut crate::features::test_support::session_focus_test_window(&mut cx, &app);
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let service = app.browser_transfer_session().unwrap().service;
            app.transfer.browser.path = "/device".into();
            app.cache_transfer_browser_session("original");
            let mut job = running_job("adb-upload");
            job.session_id = Some("original".into());
            job.kind = TransferJobKind::Upload {
                local_path: root.path().join("input"),
                remote_path: "/device/new-file".into(),
            };
            app.transfer.enqueue_transfer_job(job);
            let options = app.sftp_download_path_options();
            app.transfer
                .bind_transfer_job_path_options("adb-upload", options);
            app.transfer
                .bind_transfer_job_source("adb-upload", &service);
            let metadata = app.session.metadata("original").unwrap().clone();
            app.session.register_session_metadata("other", metadata);
            app.session.select_active_session("other");
            app.transfer.browser.path = "/other".into();
            app.transfer.browser.status = "other status".into();
            let mut entry = browser_entry("new-file");
            entry.name = "new-file".into();
            entry.path = "/device/new-file".into();
            entry.raw_path_token = None;
            app.apply_transfer_event(
                TransferJobResult {
                    id: "adb-upload".into(),
                    event: TransferJobEvent::FileFinished(Ok(TransferJobOutput::Uploaded {
                        summary: nyaterm_files::sftp_transfer_types::SftpTransferSummary {
                            retained_backups: Vec::new(),
                            remote_path: "/device/new-file".into(),
                            local_path: root.path().join("input"),
                            bytes: 3,
                            skipped: false,
                        },
                        parent_path: "/device".into(),
                        entries: vec![entry],
                    })),
                },
                window,
                cx,
            );
            assert_eq!(app.transfer.browser.path, "/other");
            assert_eq!(app.transfer.browser.status, "other status");
            let cache = app.transfer.browser.session_cache.get("original").unwrap();
            assert!(
                cache
                    .entries
                    .iter()
                    .any(|entry| entry.path == "/device/new-file")
            );
            assert_eq!(
                app.transfer.transfer_job("adb-upload").unwrap().status,
                TransferJobStatus::Completed
            );
        })
    });
}

fn sync_cwd_job(id: &str) -> TransferJobState {
    TransferJobState {
        source_type: None,
        id: id.to_string(),
        session_id: None,
        kind: TransferJobKind::SyncCwd {
            reason: crate::models::TransferCwdSyncReason::Explicit,
        },
        status: TransferJobStatus::Running,
        detail: "Resolving cwd".to_string(),
        created_at_ms: 0,
        display_name: String::new(),
        entries: Vec::new(),
        summary: None,
        progress: None,
        control: None,
        speed: Default::default(),
    }
}

fn progress(id: &str, bytes: u64) -> TransferJobResult {
    TransferJobResult {
        id: id.to_string(),
        event: TransferJobEvent::Progress(SftpTransferProgress {
            phase: None,
            remote_path: format!("/remote/{id}"),
            local_path: PathBuf::from(format!("/local/{id}")),
            bytes_transferred: bytes,
            total_bytes: Some(1_000_000),
            item_count_completed: None,
            item_count_total: None,
        }),
    }
}

#[test]
fn unchanged_cwd_sync_keeps_browser_state_and_shell_status() {
    let test_dir = TestConfigDir::new("nyaterm-cwd-sync-unchanged");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, test_dir.path());
    let entries = vec![browser_entry("alpha")];
    let result_entries = entries.clone();
    let sender = vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.transfer.browser.path = "/remote".to_string();
            app.transfer.browser.status = "ready".to_string();
            app.transfer.browser.loading = false;
            app.transfer.browser.error = None;
            app.transfer.replace_browser_entries_for_test(entries);
            app.transfer
                .select_browser_entry("/remote/alpha".to_string());
            app.shell.set_status("steady".to_string());
            app.transfer
                .browser
                .navigation_jobs
                .insert(String::new(), "sync-cwd".to_string());
            app.transfer.enqueue_transfer_job(sync_cwd_job("sync-cwd"));
            app.start_transfer_event_drain(cx);
            app.transfer.transfer_event_sender()
        })
    });
    vcx.run_until_parked();

    sender
        .unbounded_send(TransferJobResult {
            id: "sync-cwd".to_string(),
            event: TransferJobEvent::Finished(Ok(TransferJobOutput::CwdSynced {
                remote_path: "/remote".to_string(),
                entries: result_entries,
            })),
        })
        .expect("send cwd sync result");
    vcx.run_until_parked();

    vcx.update(|_, cx| {
        let app = app.read(cx);
        assert_eq!(app.transfer.browser.path, "/remote");
        assert_eq!(app.transfer.browser.status, "ready");
        assert!(!app.transfer.browser.loading);
        assert_eq!(app.shell.status(), "steady");
        assert_eq!(
            app.transfer.browser.selected_remote_path.as_deref(),
            Some("/remote/alpha")
        );
        assert_eq!(
            app.transfer.browser.selected_remote_paths,
            HashSet::from(["/remote/alpha".to_string()])
        );
    });
}

#[test]
fn changed_cwd_listing_drops_only_selections_that_disappeared() {
    let test_dir = TestConfigDir::new("nyaterm-cwd-sync-selection");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, test_dir.path());
    let sender = vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.transfer.browser.path = "/remote".to_string();
            app.transfer.replace_browser_entries_for_test(vec![
                browser_entry("alpha"),
                browser_entry("beta"),
            ]);
            app.transfer.replace_browser_selection(
                HashSet::from(["/remote/alpha".to_string(), "/remote/beta".to_string()]),
                Some("/remote/beta".to_string()),
            );
            app.transfer
                .browser
                .navigation_jobs
                .insert(String::new(), "sync-cwd".to_string());
            app.transfer.enqueue_transfer_job(sync_cwd_job("sync-cwd"));
            app.start_transfer_event_drain(cx);
            app.transfer.transfer_event_sender()
        })
    });
    vcx.run_until_parked();

    sender
        .unbounded_send(TransferJobResult {
            id: "sync-cwd".to_string(),
            event: TransferJobEvent::Finished(Ok(TransferJobOutput::CwdSynced {
                remote_path: "/remote".to_string(),
                entries: vec![browser_entry("beta"), browser_entry("gamma")],
            })),
        })
        .expect("send cwd sync result");
    vcx.run_until_parked();

    vcx.update(|_, cx| {
        let app = app.read(cx);
        assert_eq!(
            app.transfer.browser.selected_remote_path.as_deref(),
            Some("/remote/beta")
        );
        assert_eq!(
            app.transfer.browser.selected_remote_paths,
            HashSet::from(["/remote/beta".to_string()])
        );
        assert_eq!(
            app.transfer
                .browser
                .entries
                .iter()
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>(),
            vec!["beta", "gamma"]
        );
    });
}

#[test]
fn changed_cwd_path_clears_selection() {
    let test_dir = TestConfigDir::new("nyaterm-cwd-sync-path-change");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, test_dir.path());
    let sender = vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.transfer.browser.path = "/remote".to_string();
            app.transfer
                .replace_browser_entries_for_test(vec![browser_entry("alpha")]);
            app.transfer
                .select_browser_entry("/remote/alpha".to_string());
            app.transfer
                .browser
                .navigation_jobs
                .insert(String::new(), "sync-cwd".to_string());
            app.transfer.enqueue_transfer_job(sync_cwd_job("sync-cwd"));
            app.start_transfer_event_drain(cx);
            app.transfer.transfer_event_sender()
        })
    });
    vcx.run_until_parked();

    sender
        .unbounded_send(TransferJobResult {
            id: "sync-cwd".to_string(),
            event: TransferJobEvent::Finished(Ok(TransferJobOutput::CwdSynced {
                remote_path: "/other".to_string(),
                entries: Vec::new(),
            })),
        })
        .expect("send cwd sync result");
    vcx.run_until_parked();

    vcx.update(|_, cx| {
        let app = app.read(cx);
        assert_eq!(app.transfer.browser.path, "/other");
        assert!(app.transfer.browser.selected_remote_path.is_none());
        assert!(app.transfer.browser.selected_remote_paths.is_empty());
    });
}

/// The span every case is simulated over. Ten coalescing windows.
const STRESS_SPAN: Duration = Duration::from_millis(160);
/// What one job's source-side throttle emits at.
const SOURCE_PERIOD: Duration = Duration::from_millis(50);
const STRESS_STEP: Duration = Duration::from_millis(1);

/// Run `producers` jobs over a *fixed* simulated span, each emitting at the
/// source throttle period but phase-shifted so their events never coincide.
///
/// Returns (GPUI batches, events sent). The span is deliberately held constant
/// while the producer count varies: that is the only way the batch count can be
/// shown to track the window rather than the number of transfers.
fn stress(cx: &mut TestAppContext, root: &Path, producers: usize) -> (usize, usize) {
    let (app, ref mut vcx) = hosted(cx, root);
    let sender = vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            for index in 0..producers {
                app.transfer
                    .enqueue_transfer_job(running_job(&format!("job-{index}")));
            }
            app.start_transfer_event_drain(cx);
            app.transfer.transfer_event_sender()
        })
    });
    vcx.run_until_parked();

    // Phase offsets spread the producers evenly inside one source period, so no
    // two ever fire on the same millisecond. Sending them all at one instant
    // would only prove that same-instant bursts collapse.
    let offsets: Vec<u128> = (0..producers)
        .map(|index| (SOURCE_PERIOD.as_millis() * index as u128) / producers.max(1) as u128)
        .collect();
    let period = SOURCE_PERIOD.as_millis();
    let mut sent = 0;
    let mut elapsed = 0u128;
    while elapsed < STRESS_SPAN.as_millis() {
        for (index, offset) in offsets.iter().enumerate() {
            if elapsed >= *offset && (elapsed - offset).is_multiple_of(period) {
                let _ =
                    sender.unbounded_send(progress(&format!("job-{index}"), elapsed as u64 * 100));
                sent += 1;
            }
        }
        vcx.advance_clock(STRESS_STEP);
        vcx.run_until_parked();
        elapsed += STRESS_STEP.as_millis();
    }
    vcx.advance_clock(TRANSFER_UI_COALESCE_WINDOW * 2);
    vcx.run_until_parked();

    let batches = vcx.update(|_, cx| app.read(cx).transfer.ui_batch_count());
    (batches, sent)
}

/// The property that matters: the UI update rate is bounded by the coalescing
/// window, not by how many transfers are running.
///
/// Eight phase-shifted producers push eight times the events of one over the
/// *same* simulated span. Per-event entry into GPUI would put that factor of
/// eight straight into the batch count; the window is what stops it.
#[test]
fn the_ui_update_rate_does_not_scale_with_the_number_of_transfers() {
    let one_dir = TestConfigDir::new("nyaterm-transfer-drain");
    let many_dir = TestConfigDir::new("nyaterm-transfer-drain");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (one_batch, one_sent) = stress(&mut cx, one_dir.path(), 1);
    let (many_batch, many_sent) = stress(&mut cx, many_dir.path(), 8);

    // The bound: a span of N windows cannot produce more than about N batches,
    // whatever the producer count. One batch of slack for the trailing flush.
    let bound = (STRESS_SPAN.as_millis() / TRANSFER_UI_COALESCE_WINDOW.as_millis()) as usize + 1;

    assert!(one_batch > 0, "the drain must have run at all");
    // Not exactly 8x: the producers with the largest phase offsets fit one fewer
    // emission inside a fixed span. A real multiple is the point, not a precise one.
    assert!(
        many_sent >= one_sent * 5,
        "the stress case must actually push several times the events ({many_sent} vs {one_sent})"
    );
    assert!(
        one_batch <= bound,
        "one producer: {one_batch} batches exceeds the {bound}-window bound"
    );
    assert!(
        many_batch <= bound,
        "eight staggered producers sent {many_sent} events in {many_batch} GPUI batches, \
             over a span that bounds them at {bound}. The batch count is tracking the \
             producer count, not the window"
    );
    assert!(
        many_batch < many_sent,
        "coalescing did nothing: {many_batch} batches for {many_sent} events"
    );
}

/// The deadline belongs to the batch, not to the last event in it.
///
/// Re-arming per event would let any steady stream hold a batch open for as long
/// as it kept arriving -- unbounded latency and an unbounded batch, which is the
/// failure the fixed deadline exists to prevent. A stream spread over several
/// windows therefore has to produce several batches.
///
/// This covers the deadline being fixed. It does not cover the branch ordering in
/// `select_biased!`: starving the deadline needs the queue to be non-empty at the
/// instant it fires, and virtual time only advances once every task has parked, so
/// a finite queue always drains first. The ordering is argued structurally at the
/// call site instead.
#[test]
fn the_batch_deadline_is_not_extended_by_later_events() {
    let test_dir = TestConfigDir::new("nyaterm-transfer-drain");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, test_dir.path());
    let sender = vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.transfer.enqueue_transfer_job(running_job("job-0"));
            app.start_transfer_event_drain(cx);
            app.transfer.transfer_event_sender()
        })
    });
    vcx.run_until_parked();

    // A steady stream at a quarter of the window, run for six windows.
    let step = TRANSFER_UI_COALESCE_WINDOW / 4;
    let windows = 6;
    let sends = windows * 4;
    for index in 0..sends {
        let _ = sender.unbounded_send(progress("job-0", index as u64 + 1));
        vcx.advance_clock(step);
        vcx.run_until_parked();
    }
    vcx.advance_clock(TRANSFER_UI_COALESCE_WINDOW * 2);
    vcx.run_until_parked();

    let (batches, largest) = vcx.update(|_, cx| {
        let transfer = &app.read(cx).transfer;
        (transfer.ui_batch_count(), transfer.ui_batch_max())
    });
    assert!(
        batches >= windows / 2,
        "{sends} events over {windows} windows produced only {batches} batch(es), \
             largest {largest}: the deadline is being extended by later events"
    );
    assert!(
        largest < sends,
        "one batch took {largest} of {sends} events, so the stream held it open"
    );
}

/// A progress batch must not touch the derived browser listing.
///
/// This is the whole reason the memo exists. Progress moves job byte counts;
/// the listing is keyed on the entry `Arc`, the filter text, the hidden-files
/// setting and the sort, none of which a transfer touches. Without the memo each
/// coalesced batch would clone and re-sort the entire directory.
#[test]
fn a_progress_batch_does_not_recompute_the_browser_listing() {
    let test_dir = TestConfigDir::new("nyaterm-transfer-drain");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, test_dir.path());
    let sender = vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.transfer
                .replace_browser_entries_for_test(vec![browser_entry("alpha")]);
            app.transfer.enqueue_transfer_job(running_job("job-0"));
            app.start_transfer_event_drain(cx);
            app.transfer.transfer_event_sender()
        })
    });
    vcx.run_until_parked();

    // Take the baseline from a real flush, not a hand-rolled derive: the flush is
    // what the batches below will run, so its key is the one that must stay put.
    let baseline = vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.flush_transfer_panel_snapshot(cx);
            app.transfer.browser_filter_recomputes()
        })
    });
    assert!(
        baseline > 0,
        "the listing must have been derived at least once"
    );

    for round in 0..24 {
        let _ = sender.unbounded_send(progress("job-0", (round + 1) * 1_000));
        vcx.advance_clock(TRANSFER_UI_COALESCE_WINDOW * 2);
        vcx.run_until_parked();
    }

    let (batches, recomputes) = vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            // Flush again: a hit must still be a hit after all that progress.
            app.flush_transfer_panel_snapshot(cx);
            (
                app.transfer.ui_batch_count(),
                app.transfer.browser_filter_recomputes(),
            )
        })
    });
    assert!(batches > 0, "the drain must have applied the progress");
    assert_eq!(
        recomputes,
        baseline,
        "{batches} progress batches recomputed the browser listing {} time(s)",
        recomputes - baseline
    );
}

/// Coalescing must not delay a lifecycle transition.
/// directory listing, the resolved home dir and editor payloads, and opens the
/// follow-up jobs and dialogs that depend on them.
#[test]
fn a_terminal_event_ends_the_batch_without_waiting_for_the_window() {
    let test_dir = TestConfigDir::new("nyaterm-transfer-drain");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, test_dir.path());
    let sender = vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.transfer.enqueue_transfer_job(running_job("job-0"));
            app.start_transfer_event_drain(cx);
            app.transfer.transfer_event_sender()
        })
    });
    vcx.run_until_parked();

    let _ = sender.unbounded_send(progress("job-0", 1_000));
    let _ = sender.unbounded_send(TransferJobResult {
        id: "job-0".to_string(),
        event: TransferJobEvent::Finished(Err("boom".to_string())),
    });
    // Deliberately less than the window: the batch must have closed on the
    // terminal event rather than sitting out the remaining time.
    vcx.advance_clock(TRANSFER_UI_COALESCE_WINDOW / 4);
    vcx.run_until_parked();

    vcx.update(|_, cx| {
        let app = app.read(cx);
        assert!(
            app.transfer.ui_batch_count() > 0,
            "the terminal event must have been applied before the window elapsed"
        );
        let status = app
            .transfer
            .transfer_jobs()
            .iter()
            .find(|job| job.id == "job-0")
            .map(|job| job.status);
        assert_eq!(
            status,
            Some(TransferJobStatus::Failed),
            "the failure must have landed, not still be queued"
        );
    });
}

#[test]
fn wrapped_transfer_cancellation_marks_the_job_cancelled() {
    let test_dir = TestConfigDir::new("nyaterm-transfer-cancelled");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, test_dir.path());
    let sender = vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.transfer.enqueue_transfer_job(running_job("job-0"));
            app.start_transfer_event_drain(cx);
            app.transfer.transfer_event_sender()
        })
    });
    vcx.run_until_parked();

    sender
        .unbounded_send(TransferJobResult {
            id: "job-0".to_string(),
            event: TransferJobEvent::Finished(Err(format!(
                "operation stopped: {SFTP_TRANSFER_CANCELLED}"
            ))),
        })
        .expect("send cancellation event");
    vcx.run_until_parked();

    vcx.update(|_, cx| {
        let app = app.read(cx);
        let job = app
            .transfer
            .transfer_jobs()
            .iter()
            .find(|job| job.id == "job-0")
            .expect("cancelled job should remain visible");
        assert_eq!(job.status, TransferJobStatus::Cancelled);
        assert_eq!(job.detail, "Cancelled");
    });
}

#[test]
fn successful_transfer_releases_retry_state_while_failure_keeps_it() {
    let test_dir = TestConfigDir::new("nyaterm-transfer-retry-state");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, test_dir.path());
    let sender = vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            for id in ["completed", "failed"] {
                app.transfer.enqueue_transfer_job(running_job(id));
                app.transfer
                    .bind_transfer_job_path_options(id, SftpPathTransferOptions::default());
            }
            app.start_transfer_event_drain(cx);
            app.transfer.transfer_event_sender()
        })
    });
    vcx.run_until_parked();

    sender
        .unbounded_send(TransferJobResult {
            id: "completed".to_string(),
            event: TransferJobEvent::Finished(Ok(TransferJobOutput::Summary(
                SftpTransferSummary {
                    retained_backups: Vec::new(),
                    remote_path: "/remote/completed".to_string(),
                    local_path: PathBuf::from("/local/completed"),
                    bytes: 1,
                    skipped: false,
                },
            ))),
        })
        .expect("send completed event");
    sender
        .unbounded_send(TransferJobResult {
            id: "failed".to_string(),
            event: TransferJobEvent::Finished(Err("connection reset".to_string())),
        })
        .expect("send failed event");
    vcx.run_until_parked();

    vcx.update(|_, cx| {
        let transfer = &app.read(cx).transfer;
        assert!(!transfer.has_transfer_job_path_options("completed"));
        assert!(transfer.has_transfer_job_path_options("failed"));
    });
}

#[test]
fn initial_directory_result_is_rejected_after_new_navigation_or_session_removal() {
    let mut latest_jobs = HashMap::from([
        ("session-a".to_string(), "list-after-initial".to_string()),
        ("session-b".to_string(), "initial-b".to_string()),
    ]);

    assert!(transfer_navigation_job_is_stale(
        &latest_jobs,
        Some("session-a"),
        "initial-a"
    ));
    assert!(!transfer_navigation_job_is_stale(
        &latest_jobs,
        Some("session-a"),
        "list-after-initial"
    ));
    assert!(!transfer_navigation_job_is_stale(
        &latest_jobs,
        Some("session-b"),
        "initial-b"
    ));
    latest_jobs.remove("session-a");
    assert!(transfer_navigation_job_is_stale(
        &latest_jobs,
        Some("session-a"),
        "initial-a"
    ));
    assert!(!transfer_navigation_job_is_stale(
        &latest_jobs,
        None,
        "unrelated-job"
    ));
}

#[test]
fn transfer_progress_does_not_swap_inactive_browser_context() {
    assert!(!transfer_event_needs_browser_context(
        &TransferJobKind::Download {
            remote_path: "/tmp/file".to_string(),
            raw_path_token: None,
            local_path: PathBuf::from("/tmp/file"),
        },
        &TransferJobEvent::Progress(SftpTransferProgress {
            phase: None,
            remote_path: "/tmp/file".to_string(),
            local_path: PathBuf::from("/tmp/file"),
            bytes_transferred: 1,
            total_bytes: Some(2),
            item_count_completed: None,
            item_count_total: None,
        },)
    ));
    assert!(transfer_event_needs_browser_context(
        &TransferJobKind::Upload {
            local_path: PathBuf::from("/tmp/file"),
            remote_path: "/tmp/file".to_string(),
        },
        &TransferJobEvent::Finished(Ok(TransferJobOutput::Uploaded {
            summary: nyaterm_files::sftp_transfer_types::SftpTransferSummary {
                retained_backups: Vec::new(),
                remote_path: "/tmp/file".to_string(),
                local_path: PathBuf::from("/tmp/file"),
                bytes: 2,
                skipped: false,
            },
            parent_path: "/tmp".to_string(),
            entries: Vec::new(),
        }))
    ));
}

#[test]
fn child_directory_results_do_not_swap_browser_session_context() {
    assert!(!transfer_event_needs_browser_context(
        &TransferJobKind::ListChildren {
            remote_path: "/tmp".to_string(),
        },
        &TransferJobEvent::Finished(Ok(TransferJobOutput::ChildEntries {
            remote_path: "/tmp".to_string(),
            entries: Vec::new(),
        })),
    ));
}

#[test]
fn inactive_transfer_progress_does_not_request_ui_refresh() {
    let progress = TransferJobEvent::Progress(SftpTransferProgress {
        phase: None,
        remote_path: "/tmp/file".to_string(),
        local_path: PathBuf::from("/tmp/file"),
        bytes_transferred: 1,
        total_bytes: Some(2),
        item_count_completed: None,
        item_count_total: None,
    });

    assert!(transfer_event_needs_ui_refresh(
        Some("session-a"),
        Some("session-a"),
        &progress,
    ));
    assert!(!transfer_event_needs_ui_refresh(
        Some("session-a"),
        Some("session-b"),
        &progress,
    ));
    assert!(transfer_event_needs_ui_refresh(
        Some("session-a"),
        Some("session-b"),
        &TransferJobEvent::Finished(Err("failed".to_string())),
    ));
}

#[test]
fn system_open_completes_without_watching_or_uploading_the_copy() {
    use super::effects::{TransferEventContext, TransferEventEffects};
    let test_dir = TestConfigDir::new("nyaterm-system-open");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, test_dir.path());
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let mut job = running_job("system-open");
            job.kind = TransferJobKind::OpenExternal {
                remote_path: "/file".into(),
                local_path: None,
            };
            let id = job.id.clone();
            let session = job.session_id.clone();
            let mut effects = TransferEventEffects::default();
            app.apply_transfer_external_edit_event(
                TransferJobEvent::Finished(Ok(TransferJobOutput::SystemOpened {
                    local_path: test_dir.path().join("file"),
                })),
                &mut job,
                TransferEventContext {
                    event_id: &id,
                    job_session_id: &session,
                    inactive_browser: false,
                },
                &mut effects,
                window,
                cx,
            );
            assert_eq!(job.status, TransferJobStatus::Completed);
            assert!(effects.external_watch_to_start.is_none());
            assert!(effects.external_target_to_store.is_none());
            assert!(effects.external_sync_to_start.is_none());
            assert!(effects.external_sync_prompt_to_open.is_none());
        });
    });
}

struct AppNotifyObserver {
    count: usize,
    _subscription: gpui::Subscription,
}

impl AppNotifyObserver {
    fn new(app: Entity<NyaTermApp>, cx: &mut gpui::Context<Self>) -> Self {
        let subscription = cx.observe(&app, |observer, _, _| {
            observer.count += 1;
        });
        Self {
            count: 0,
            _subscription: subscription,
        }
    }
}

fn loading_preview_tab(
    id: &str,
    category: nyaterm_core::PreviewCategory,
    content: crate::models::PreviewContent,
) -> crate::models::TransferPreviewState {
    crate::models::TransferPreviewState {
        text_encoding: Default::default(),
        id: id.into(),
        session_id: None,
        remote_path: format!("/remote/{id}"),
        raw_path_token: None,
        name: id.into(),
        size: Some(128),
        modified_at: None,
        category,
        generation: nyaterm_files::remote_file::RemoteTextGeneration::next(),
        content,
        viewport: crate::models::PreviewViewport::default(),
    }
}

fn preview_job(
    id: &str,
    tab_id: &str,
    generation: nyaterm_files::remote_file::RemoteTextGeneration,
) -> TransferJobState {
    let mut job = running_job(id);
    job.kind = TransferJobKind::LoadPreview {
        remote_path: format!("/remote/{tab_id}"),
        tab_id: tab_id.into(),
        generation,
    };
    job
}

fn pdf_page_job(
    id: &str,
    tab_id: &str,
    generation: nyaterm_files::remote_file::RemoteTextGeneration,
    page_index: usize,
) -> TransferJobState {
    let mut job = running_job(id);
    job.kind = TransferJobKind::RasterizePdfPage {
        remote_path: format!("/remote/{tab_id}"),
        tab_id: tab_id.into(),
        generation,
        page_index,
    };
    job
}

fn dummy_pdf_page() -> crate::models::PreviewPdfPage {
    use gpui::RenderImage;
    use std::sync::Arc;
    let bytes = vec![0u8, 0, 0, 255];
    let buffer = image::RgbaImage::from_raw(1, 1, bytes.clone()).unwrap();
    crate::models::PreviewPdfPage {
        image: Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])),
        pixels: Arc::new(bytes),
        src_width: 1,
        src_height: 1,
        width: 1,
        height: 1,
    }
}

#[test]
fn preview_load_completion_notifies_app_only_for_matching_generation() {
    let test_dir = TestConfigDir::new("nyaterm-preview-load-notify");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, test_dir.path());
    let tab = loading_preview_tab(
        "sample.js",
        nyaterm_core::PreviewCategory::Text,
        crate::models::PreviewContent::Loading,
    );
    let stale_generation = tab.generation;
    let (sender, current_generation) = vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.transfer.open_preview_tab(tab);
            let current = app.transfer.begin_preview_tab_reload("sample.js").unwrap();
            app.transfer.enqueue_transfer_job(preview_job(
                "preview-stale",
                "sample.js",
                stale_generation,
            ));
            app.transfer
                .enqueue_transfer_job(preview_job("preview-current", "sample.js", current));
            app.start_transfer_event_drain(cx);
            (app.transfer.transfer_event_sender(), current)
        })
    });
    vcx.run_until_parked();
    let observer = vcx.update(|_, cx| cx.new(|cx| AppNotifyObserver::new(app.clone(), cx)));

    sender
        .unbounded_send(TransferJobResult {
            id: "preview-stale".into(),
            event: TransferJobEvent::Finished(Ok(TransferJobOutput::PreviewLoaded {
                tab_id: "sample.js".into(),
                remote_path: "/remote/sample.js".into(),
                generation: stale_generation,
                content: crate::models::PreviewContent::Text("stale".into()),
                format: None,
            })),
        })
        .unwrap();
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        assert!(matches!(
            app.read(cx)
                .transfer
                .active_preview_tab()
                .map(|t| &t.content),
            Some(crate::models::PreviewContent::Loading)
        ));
        assert_eq!(observer.read(cx).count, 0);
    });

    sender
        .unbounded_send(TransferJobResult {
            id: "preview-current".into(),
            event: TransferJobEvent::Finished(Ok(TransferJobOutput::PreviewLoaded {
                tab_id: "sample.js".into(),
                remote_path: "/remote/sample.js".into(),
                generation: current_generation,
                content: crate::models::PreviewContent::Text("console.log('ok')".into()),
                format: None,
            })),
        })
        .unwrap();
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        assert!(matches!(
            app.read(cx).transfer.active_preview_tab().map(|t| &t.content),
            Some(crate::models::PreviewContent::Text(text)) if text == "console.log('ok')"
        ));
        assert_eq!(observer.read(cx).count, 1);
    });
}

#[test]
fn preview_load_worker_error_resolves_loading_tab_and_notifies_app() {
    let test_dir = TestConfigDir::new("nyaterm-preview-worker-error");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, test_dir.path());
    let tab = loading_preview_tab(
        "sample.yaml",
        nyaterm_core::PreviewCategory::Text,
        crate::models::PreviewContent::Loading,
    );
    let stale_generation = tab.generation;
    let sender = vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.transfer.open_preview_tab(tab);
            let current = app
                .transfer
                .begin_preview_tab_reload("sample.yaml")
                .unwrap();
            app.transfer.enqueue_transfer_job(preview_job(
                "preview-stale-err",
                "sample.yaml",
                stale_generation,
            ));
            app.transfer.enqueue_transfer_job(preview_job(
                "preview-current-err",
                "sample.yaml",
                current,
            ));
            app.start_transfer_event_drain(cx);
            app.transfer.transfer_event_sender()
        })
    });
    vcx.run_until_parked();
    let observer = vcx.update(|_, cx| cx.new(|cx| AppNotifyObserver::new(app.clone(), cx)));

    sender
        .unbounded_send(TransferJobResult {
            id: "preview-stale-err".into(),
            event: TransferJobEvent::Finished(Err("stale worker error".into())),
        })
        .unwrap();
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        assert!(matches!(
            app.read(cx)
                .transfer
                .active_preview_tab()
                .map(|t| &t.content),
            Some(crate::models::PreviewContent::Loading)
        ));
        assert_eq!(observer.read(cx).count, 0);
    });

    sender
        .unbounded_send(TransferJobResult {
            id: "preview-current-err".into(),
            event: TransferJobEvent::Finished(Err("transfer worker panicked".into())),
        })
        .unwrap();
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        assert!(matches!(
            app.read(cx).transfer.active_preview_tab().map(|t| &t.content),
            Some(crate::models::PreviewContent::Error(message)) if message == "transfer worker panicked"
        ));
        assert_eq!(observer.read(cx).count, 1);
    });
}

#[test]
fn pdf_page_render_notifies_on_success_and_clears_pending_silently_on_failure() {
    use std::sync::Arc;

    let test_dir = TestConfigDir::new("nyaterm-pdf-page-notify");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, test_dir.path());
    let tab = loading_preview_tab(
        "doc.pdf",
        nyaterm_core::PreviewCategory::Pdf,
        crate::models::PreviewContent::Pdf(crate::models::PreviewPdfDocument::new(
            Arc::new(Vec::new()),
            3,
        )),
    );
    let generation = tab.generation;
    let stale_generation = nyaterm_files::remote_file::RemoteTextGeneration::next();
    let sender = vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.transfer.open_preview_tab(tab);
            assert!(app.transfer.pdf_page_request_for_active_tab().is_some());
            app.transfer.enqueue_transfer_job(pdf_page_job(
                "pdf-stale",
                "doc.pdf",
                stale_generation,
                0,
            ));
            app.transfer.enqueue_transfer_job(pdf_page_job(
                "pdf-decode-err",
                "doc.pdf",
                generation,
                0,
            ));
            app.start_transfer_event_drain(cx);
            app.transfer.transfer_event_sender()
        })
    });
    vcx.run_until_parked();
    let observer = vcx.update(|_, cx| cx.new(|cx| AppNotifyObserver::new(app.clone(), cx)));

    sender
        .unbounded_send(TransferJobResult {
            id: "pdf-stale".into(),
            event: TransferJobEvent::Finished(Ok(TransferJobOutput::PdfPageRendered {
                tab_id: "doc.pdf".into(),
                generation: stale_generation,
                page_index: 0,
                page: Ok(dummy_pdf_page()),
            })),
        })
        .unwrap();
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let Some(crate::models::PreviewContent::Pdf(document)) = app
            .read(cx)
            .transfer
            .active_preview_tab()
            .map(|t| &t.content)
        else {
            panic!("expected PDF preview tab");
        };
        assert!(document.current_page().is_none());
        assert_eq!(document.pending, vec![0]);
        assert_eq!(observer.read(cx).count, 0);
    });

    sender
        .unbounded_send(TransferJobResult {
            id: "pdf-decode-err".into(),
            event: TransferJobEvent::Finished(Ok(TransferJobOutput::PdfPageRendered {
                tab_id: "doc.pdf".into(),
                generation,
                page_index: 0,
                page: Err("decode failed".into()),
            })),
        })
        .unwrap();
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let Some(crate::models::PreviewContent::Pdf(document)) = app
            .read(cx)
            .transfer
            .active_preview_tab()
            .map(|t| &t.content)
        else {
            panic!("expected PDF preview tab");
        };
        assert!(document.current_page().is_none());
        assert!(document.pending.is_empty());
        assert_eq!(observer.read(cx).count, 0);
    });

    vcx.update(|_, cx| {
        app.update(cx, |app, _| {
            assert!(app.transfer.pdf_page_request_for_active_tab().is_some());
            app.transfer.enqueue_transfer_job(pdf_page_job(
                "pdf-worker-err",
                "doc.pdf",
                generation,
                0,
            ));
        });
    });
    sender
        .unbounded_send(TransferJobResult {
            id: "pdf-worker-err".into(),
            event: TransferJobEvent::Finished(Err("transfer worker panicked".into())),
        })
        .unwrap();
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let Some(crate::models::PreviewContent::Pdf(document)) = app
            .read(cx)
            .transfer
            .active_preview_tab()
            .map(|t| &t.content)
        else {
            panic!("expected PDF preview tab");
        };
        assert!(document.current_page().is_none());
        assert!(document.pending.is_empty());
        assert_eq!(observer.read(cx).count, 0);
    });

    vcx.update(|_, cx| {
        app.update(cx, |app, _| {
            assert!(app.transfer.pdf_page_request_for_active_tab().is_some());
            app.transfer
                .enqueue_transfer_job(pdf_page_job("pdf-ok", "doc.pdf", generation, 0));
        });
    });
    sender
        .unbounded_send(TransferJobResult {
            id: "pdf-ok".into(),
            event: TransferJobEvent::Finished(Ok(TransferJobOutput::PdfPageRendered {
                tab_id: "doc.pdf".into(),
                generation,
                page_index: 0,
                page: Ok(dummy_pdf_page()),
            })),
        })
        .unwrap();
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let Some(crate::models::PreviewContent::Pdf(document)) = app
            .read(cx)
            .transfer
            .active_preview_tab()
            .map(|t| &t.content)
        else {
            panic!("expected PDF preview tab");
        };
        assert!(document.current_page().is_some());
        assert!(document.pending.is_empty());
        assert_eq!(observer.read(cx).count, 1);
    });
}
