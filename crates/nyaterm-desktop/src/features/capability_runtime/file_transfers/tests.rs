use super::state::{FileTransferState, Progress, TransferDirection, TransferJob};
use gpui::AppContext;
use gpui::TestBackgroundExecutorExt as _;
use gpui::TestForegroundExecutorExt as _;
use nyaterm_core::capabilities::{CapabilityScope, CapabilitySession};
use nyaterm_executor::blocking::BlockingJobScheduler;
use nyaterm_mcp_protocol::ExecutionTarget;
use nyaterm_mcp_protocol::transfers::TransferStatus;
use std::sync::mpsc;
use std::time::Duration;
use tokio::sync::watch;

fn job(target: ExecutionTarget) -> (TransferJob, watch::Sender<Option<Progress>>) {
    let (sender, receiver) = watch::channel(None);
    (
        TransferJob::new(
            "job".into(),
            "owner".into(),
            "window".into(),
            target,
            TransferDirection::Upload,
            receiver,
        ),
        sender,
    )
}

#[test]
fn file_job_owner_and_current_window_are_checked_before_exposing_progress() {
    let (job, _) = job(ExecutionTarget::Connection {
        connection_id: "saved".into(),
    });
    let mut state = FileTransferState::default();
    state.jobs.insert("job".into(), job);
    assert!(
        state
            .authorize("job", "owner", &CapabilityScope::AllSessions, &[])
            .is_ok()
    );
    assert!(
        state
            .authorize("job", "stranger", &CapabilityScope::AllSessions, &[])
            .is_err()
    );
    assert!(
        state
            .authorize(
                "job",
                "owner",
                &CapabilityScope::current_window("other"),
                &[]
            )
            .is_err()
    );
    assert!(
        state
            .authorize(
                "job",
                "owner",
                &CapabilityScope::explicit(["saved".into()], None),
                &[]
            )
            .is_err()
    );
}

#[test]
fn cancellation_waits_for_worker_and_successful_close_wins_late_cancellation() {
    for completed in [false, true] {
        let (mut job, sender) = job(ExecutionTarget::Session {
            session_id: "s".into(),
        });
        sender.send_replace(Some(Progress {
            bytes: 100,
            total: Some(100),
        }));
        job.refresh();
        assert_eq!(job.result.status, TransferStatus::Running);
        job.cancel();
        assert_eq!(job.result.status, TransferStatus::Cancelling);
        assert!(job.control.is_cancelled() && job.cancellation.is_cancelled());
        job.finish(if completed {
            Ok(100)
        } else {
            Err("transfer_failed")
        });
        assert_eq!(
            job.result.status,
            if completed {
                TransferStatus::Completed
            } else {
                TransferStatus::Cancelled
            }
        );
        job.cancel();
        assert!(job.result.status.is_finished());
    }
}

#[test]
fn scope_moves_and_owner_revocation_cancel_only_affected_uploads() {
    let (upload, _) = job(ExecutionTarget::Session {
        session_id: "s".into(),
    });
    let control = upload.control.clone();
    let mut state = FileTransferState::default();
    state.jobs.insert("job".into(), upload);
    let mut sessions = vec![CapabilitySession {
        id: "s".into(),
        owner_window_label: Some("window".into()),
        live: true,
    }];
    state.refresh(&sessions);
    state.cancel_owner("other");
    assert!(!control.is_cancelled());
    sessions[0].owner_window_label = Some("other".into());
    state.refresh(&sessions);
    assert!(control.is_cancelled());
    assert!(
        state
            .authorize(
                "job",
                "owner",
                &CapabilityScope::current_window("window"),
                &sessions
            )
            .is_err()
    );
}

#[test]
fn bounded_admission_and_dropping_runtime_stop_background_file_work() {
    let (upload, _) = job(ExecutionTarget::Connection {
        connection_id: "saved".into(),
    });
    let control = upload.control.clone();
    let mut state = FileTransferState::default();
    state.jobs.insert("job".into(), upload);
    assert!(
        state
            .check_capacity("owner", TransferDirection::Upload, 1)
            .is_err()
    );
    assert!(
        state
            .check_capacity("owner", TransferDirection::Upload, 2)
            .is_ok()
    );
    assert!(state.has_active());
    drop(state);
    assert!(control.is_cancelled());
}

#[test]
fn expired_upload_reports_completion_before_removal_after_suspension() {
    let (mut upload, _) = job(ExecutionTarget::Connection {
        connection_id: "host".into(),
    });
    upload.finish(Ok(42));
    let mut state = FileTransferState::default();
    state.jobs.insert("job".into(), upload);
    let resumed = std::time::Instant::now() + Duration::from_secs(601);
    assert_eq!(state.refresh_at(&[], resumed), ["job"]);
    assert!(!state.has_jobs());
    assert!(state.refresh_at(&[], resumed).is_empty());
}

#[test]
fn queued_upload_cancels_while_executor_is_busy_and_releases_admission() {
    let executor = BlockingJobScheduler::with_limits(1, 4).unwrap();
    let (started, ready) = mpsc::channel();
    let (release, held) = mpsc::channel();
    let blocker = executor
        .submit("busy", move |_| {
            started.send(()).unwrap();
            held.recv_timeout(Duration::from_secs(5)).unwrap();
        })
        .unwrap();
    ready.recv_timeout(Duration::from_secs(5)).unwrap();
    let (mut upload, _) = job(ExecutionTarget::Connection {
        connection_id: "first-host".into(),
    });
    upload
        .submit(&executor, || {
            panic!("cancelled upload must not open a file or SSH connection")
        })
        .unwrap();
    let mut state = FileTransferState::default();
    state.jobs.insert("job".into(), upload);
    state.cancel_owner("owner");
    let upload = &state.jobs["job"];
    assert_eq!(upload.result.status, TransferStatus::Cancelled);
    assert_eq!(upload.result.error_code.as_deref(), Some("cancelled"));
    assert!(
        state
            .check_capacity("owner", TransferDirection::Upload, 1)
            .is_ok()
    );
    assert_eq!(state.refresh(&[]), ["job"]);
    assert!(state.refresh(&[]).is_empty());
    release.send(()).unwrap();
    blocker.wait();

    for host in ["first-host", "second-host"] {
        let (mut next, _) = job(ExecutionTarget::Connection {
            connection_id: host.into(),
        });
        next.submit(&executor, || Ok(42)).unwrap();
        executor.submit("barrier", |_| {}).unwrap().wait();
        // Status polling consumes the actual executor result; no separate GPUI
        // completion task has to wake up before a slot becomes available.
        next.refresh();
        assert_eq!(next.result.status, TransferStatus::Completed);
        assert_eq!(next.result.bytes_transferred, 42);
    }
    executor.shutdown();
    assert_eq!(executor.metrics().panicked, 0);
}

#[test]
fn running_upload_waits_for_cleanup_and_confirmed_success_wins_cancellation() {
    for successful_close in [false, true] {
        let executor = BlockingJobScheduler::with_limits(1, 2).unwrap();
        let (mut upload, _) = job(ExecutionTarget::Connection {
            connection_id: "host".into(),
        });
        let control = upload.control.clone();
        let (started, ready) = mpsc::channel();
        let (release, cleanup) = mpsc::channel();
        upload
            .submit(&executor, move || {
                started.send(()).unwrap();
                cleanup.recv_timeout(Duration::from_secs(5)).unwrap();
                assert!(control.is_cancelled());
                if successful_close {
                    Ok(42)
                } else {
                    Err("cancelled")
                }
            })
            .unwrap();
        ready.recv_timeout(Duration::from_secs(5)).unwrap();
        // No progress has arrived yet. Displayed `queued` must not be used as
        // proof that a worker has not started touching the destination.
        assert_eq!(upload.result.status, TransferStatus::Queued);
        upload.cancel();
        assert_eq!(upload.result.status, TransferStatus::Cancelling);
        release.send(()).unwrap();
        executor.submit("barrier", |_| {}).unwrap().wait();
        upload.refresh();
        assert_eq!(
            upload.result.status,
            if successful_close {
                TransferStatus::Completed
            } else {
                TransferStatus::Cancelled
            }
        );
        upload.cancel();
        assert_eq!(
            upload.result.bytes_transferred,
            if successful_close { 42 } else { 0 }
        );
        executor.shutdown();
    }
}

#[test]
fn worker_panic_is_collected_by_status_polling_and_next_upload_runs() {
    let executor = BlockingJobScheduler::with_limits(1, 2).unwrap();
    let (mut upload, _) = job(ExecutionTarget::Connection {
        connection_id: "host".into(),
    });
    upload
        .submit(&executor, || panic!("test worker failure"))
        .unwrap();
    executor.submit("barrier", |_| {}).unwrap().wait();
    upload.refresh();
    assert_eq!(upload.result.status, TransferStatus::Failed);
    assert_eq!(upload.result.error_code.as_deref(), Some("worker_failed"));
    let (mut next, _) = job(ExecutionTarget::Connection {
        connection_id: "other-host".into(),
    });
    next.submit(&executor, || Ok(1)).unwrap();
    executor.submit("barrier", |_| {}).unwrap().wait();
    next.cancel();
    assert_eq!(next.result.status, TransferStatus::Completed);
    assert!(!next.control.is_cancelled());
    executor.shutdown();
}

#[gpui::test]
fn upload_approval_shows_both_paths_cannot_grant_a_session_and_rechecks_scope(
    cx: &mut gpui::TestAppContext,
) {
    assert_transfer_approval(cx, nyaterm_mcp_protocol::tool::SFTP_UPLOAD);
}

#[gpui::test]
fn download_approval_shows_both_paths_cannot_grant_a_session_and_rechecks_scope(
    cx: &mut gpui::TestAppContext,
) {
    assert_transfer_approval(cx, nyaterm_mcp_protocol::tool::SFTP_DOWNLOAD);
}

fn assert_transfer_approval(cx: &mut gpui::TestAppContext, tool_name: &str) {
    use crate::features::capability_runtime::{
        CapabilityApprovalOutcome, CapabilityCaller, CapabilityRequest,
    };
    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::TestConfigDir;
    use nyaterm_core::AiPermissionMode;
    use nyaterm_core::capabilities::AgentApprovalDecision;
    use serde_json::json;
    use tokio_util::sync::CancellationToken;

    cx.executor().allow_parking();
    let directory = TestConfigDir::new(&format!("nyaterm-mcp-{tool_name}-approval"));
    let app = app_with_visible_local_session(cx, directory.path(), "s");
    let mut receiver = cx.update_entity(&app, |app, cx| {
        let generation = app.mcp.enable_public_for_test();
        let (reply, receiver) = tokio::sync::oneshot::channel();
        let request = CapabilityRequest {
            terminal_plan: None,
            extended_results: true,
            resolved_session_id: None,
            connection_id: "owner".into(),
            request_id: "transfer".into(),
            generation,
            client: "fixture".into(),
            permission_mode: AiPermissionMode::Auto,
            scope: CapabilityScope::AllSessions,
            tool: tool_name.into(),
            arguments: json!({"sessionId":"s","localPath":"C:\\build\\app.jar","remotePath":"/srv/app.jar","overwrite":true}),
            cancellation: CancellationToken::new(),
            approved: false,
            approval_decision: None,
            caller: CapabilityCaller::Mcp,
            reply,
        };
        app.dispatch_capability_request(request, cx);
        let approvals = app.mcp.capabilities.pending_approval_requests();
        assert_eq!(approvals.len(), 1);
        assert!(!approvals[0].allow_session);
        assert!(approvals[0].destructive);
        assert!(approvals[0].parameter_summary.contains("C:\\build\\app.jar"));
        assert!(approvals[0].parameter_summary.contains("/srv/app.jar"));
        let CapabilityApprovalOutcome::Dispatch(mut approved) = app
            .mcp
            .capabilities
            .decide_approval("transfer", AgentApprovalDecision::AllowOnce)
            .unwrap()
        else {
            panic!("approved transfer");
        };
        // Even a fully permitted embedded Agent remains limited to its remote scope.
        let credential = app
            .create_ephemeral_mcp_credential(
                vec!["s".into()],
                Some("s".into()),
                AiPermissionMode::FullAccess,
                crate::features::capability_runtime::terminal_execution::TerminalExecutionPolicy {
                    background: false,
                    max_lines: 10,
                },
            )
            .unwrap();
        let generation = credential
            .environment()
            .remove("NYATERM_MCP_GENERATION")
            .unwrap();
        let (embedded_reply, mut embedded_result) = tokio::sync::oneshot::channel();
        let original_reply = std::mem::replace(&mut approved.reply, embedded_reply);
        let public_generation = std::mem::replace(&mut approved.generation, generation);
        let arguments = approved.arguments.clone();
        approved.permission_mode = AiPermissionMode::FullAccess;
        app.dispatch_capability_request(approved, cx);
        assert_eq!(
            embedded_result.try_recv().unwrap().unwrap_err().code,
            "scope_denied"
        );
        drop(credential);
        let approved = CapabilityRequest {
            terminal_plan: None,
            extended_results: true,
            resolved_session_id: None,
            connection_id: "owner".into(),
            request_id: "transfer".into(),
            generation: public_generation,
            client: "fixture".into(),
            permission_mode: AiPermissionMode::Auto,
            scope: CapabilityScope::explicit(["outside".into()], None),
            tool: tool_name.into(),
            arguments,
            cancellation: CancellationToken::new(),
            approved: true,
            approval_decision: Some("allow_once".into()),
            caller: CapabilityCaller::Mcp,
            reply: original_reply,
        };
        app.dispatch_capability_request(approved, cx);
        assert!(!app.mcp.capabilities.file_transfers.has_jobs());
        receiver
    });
    assert_eq!(
        receiver.try_recv().unwrap().unwrap_err().code,
        "scope_denied"
    );
    let cleanup = cx.update_entity(&app, |app, cx| app.shutdown_blocking_jobs(cx));
    cx.foreground_executor().block_test(cleanup);
    cx.run_until_parked();
}

#[test]
fn upload_and_download_have_independent_concurrency_but_shared_retention_limits() {
    let target = ExecutionTarget::Connection {
        connection_id: "host".into(),
    };
    let (upload, _) = job(target.clone());
    let (mut download, _) = job(target.clone());
    download.direction = TransferDirection::Download;
    let mut state = FileTransferState::default();
    state.jobs.insert("upload".into(), upload);
    assert!(
        state
            .check_capacity("owner", TransferDirection::Upload, 1)
            .is_err()
    );
    assert!(
        state
            .check_capacity("owner", TransferDirection::Download, 1)
            .is_ok()
    );
    state.jobs.insert("download".into(), download);
    assert!(
        state
            .check_capacity("owner", TransferDirection::Download, 1)
            .is_err()
    );
    state.jobs.get_mut("download").unwrap().finish(Ok(10));
    assert!(
        state
            .check_capacity("owner", TransferDirection::Download, 1)
            .is_ok()
    );
    for i in 2..32 {
        let (mut completed, _) = job(target.clone());
        completed.finish(Ok(1));
        state.jobs.insert(i.to_string(), completed);
    }
    assert!(
        state
            .check_capacity("owner", TransferDirection::Download, 1)
            .is_err()
    );
    assert!(
        state
            .check_capacity("other", TransferDirection::Download, 1)
            .is_ok()
    );
}
