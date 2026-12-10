#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod single_instance;
#[cfg(windows)]
mod url_protocols;

use anyhow::Context as _;
use gpui::{App, AppContext};
use nyaterm_app::{assets, crash_report};
use nyaterm_core::app_identity::AppFlavor;
use nyaterm_core::diagnostics::RotatingLogWriter;
use nyaterm_core::{ActivationRequest, AppRuntime};
use nyaterm_desktop::{AppShellStartup, DesktopController, DesktopControllerGlobal};
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::{EnvFilter, layer::SubscriberExt, util::SubscriberInitExt};

use single_instance::{SingleInstanceOutcome, acquire};

fn main() -> anyhow::Result<()> {
    #[cfg(windows)]
    if let Some(result) = url_protocols::run_if_requested() {
        return result;
    }
    if let Some(status) = nyaterm_store::run_cloud_snapshot_decode_helper_if_requested() {
        std::process::exit(status);
    }
    if nyaterm_desktop::run_update_helper_if_requested() {
        return Ok(());
    }
    // A successor process is spawned before the old one exits. Wait for the old
    // instance lock here, before `AppRuntime::resolve` applies the pending data
    // directory switch: the migration copies the database, which must be closed.
    // The variable holds a marker inside the old instance directory; removing it
    // makes a stale inherited value harmless.
    if let Some(marker) = std::env::var_os(nyaterm_core::RELAUNCH_HANDOFF_ENV) {
        let marker = std::path::PathBuf::from(marker);
        if marker.exists() {
            let instance_dir = marker.parent().unwrap_or_else(|| std::path::Path::new("."));
            let waited = single_instance::wait_for_previous_instance(
                instance_dir,
                single_instance::RESTART_HANDOFF_DEADLINE,
            );
            let _ = std::fs::remove_file(&marker);
            waited.context("wait for the previous NyaTerm instance to exit")?;
        }
    }
    let mut runtime = AppRuntime::resolve().context("resolve nyaterm runtime")?;
    runtime
        .ensure_directories()
        .context("prepare runtime directories")?;
    let crash_report_status = crash_report::install(runtime.crash_dir());
    let initial_activation = ActivationRequest::from_os_args(
        *uuid::Uuid::new_v4().as_bytes(),
        std::env::args_os().skip(1),
    );
    let mut instance_owner = match acquire(&runtime.instance_dir(), initial_activation.clone())? {
        SingleInstanceOutcome::Owner(owner) => owner,
        SingleInstanceOutcome::Forwarded => return Ok(()),
    };
    // The fixed bootstrap owner was acquired before consulting location.json.
    let mut data_root_lease = None;
    let mut data_owner = None;
    let startup = if runtime.mode() == nyaterm_core::RuntimeMode::Installed {
        match nyaterm_store::data_directory::open_startup(
            runtime.local_dir(),
            runtime.local_dir(),
            AppFlavor::current(),
        ) {
            Ok(opened) => {
                runtime = runtime
                    .with_data_directory(opened.selection.data_dir, opened.selection.notice)
                    .with_pending_data_directory(opened.selection.pending);
                let sync_client =
                    nyaterm_store::data_directory::detect_sync_client(runtime.data_dir());
                runtime = runtime.with_data_directory_sync_client(sync_client);
                let instance_dir = nyaterm_store::data_directory::instance_lock_dir(
                    runtime.local_dir(),
                    runtime.data_dir(),
                );
                data_owner = match single_instance::acquire_linked(
                    &instance_dir,
                    initial_activation.clone(),
                    Some(instance_owner.activation_sender()),
                )? {
                    SingleInstanceOutcome::Owner(owner) => Some(owner),
                    SingleInstanceOutcome::Forwarded => return Ok(()),
                };
                data_root_lease = Some(opened.lease);
                AppShellStartup::prepare_opened(&runtime, opened.store)
            }
            Err(nyaterm_core::data_directory::DataDirectoryError::InUse(path)) => {
                let instance_dir =
                    nyaterm_store::data_directory::instance_lock_dir(runtime.local_dir(), &path);
                match acquire(&instance_dir, initial_activation.clone())? {
                    SingleInstanceOutcome::Forwarded => return Ok(()),
                    SingleInstanceOutcome::Owner(_) => {
                        AppShellStartup::prepare_data_directory_failed(
                            nyaterm_store::data_directory::startup_recovery(
                                runtime.local_dir(),
                                runtime.local_dir(),
                                &nyaterm_core::data_directory::DataDirectoryError::InUse(path),
                            ),
                        )
                    }
                }
            }
            Err(error) => AppShellStartup::prepare_data_directory_failed(
                nyaterm_store::data_directory::startup_recovery(
                    runtime.local_dir(),
                    runtime.local_dir(),
                    &error,
                ),
            ),
        }
    } else {
        AppShellStartup::prepare(&runtime)
    };
    if initial_activation.parse().has_conflicting_window_options() {
        return Err(
            nyaterm_core::activation::ActivationParseError::ConflictingWindowOptions.into(),
        );
    }
    let activation_tx = instance_owner.activation_sender();
    let activation_rx = instance_owner.take_activation_receiver();
    let _log_guard = init_tracing(&runtime)?;
    #[cfg(windows)]
    if let Err(error) = url_protocols::repair_user_protocols() {
        tracing::warn!(%error, "could not repair legacy URL protocol paths");
    }
    if let Err(error) = crash_report_status {
        tracing::warn!(%error, "panic reporting unavailable");
    }
    if let Err(error) = crash_report::cleanup_old_reports(&runtime.crash_dir()) {
        tracing::warn!(%error, "could not clean up old panic reports");
    }
    #[cfg(windows)]
    if let Err(error) = nyaterm_transport::local_conpty::configure_from_executable() {
        tracing::warn!(%error, "could not configure bundled ConPTY");
    }
    nyaterm_desktop::preload_i18n()
        .map_err(anyhow::Error::msg)
        .context("preload translation catalogs")?;

    // GPUI caches AppleFontSmoothing on first use, including the loading window.
    // Read the committed database before creating the application/text system.
    #[cfg(target_os = "macos")]
    if let Err(error) = startup.init_native_text_rendering() {
        tracing::warn!(%error, "could not initialize native text rendering");
    }
    nyaterm_desktop::platform::init_native_menu_theme();
    let application = gpui_platform::application().with_assets(assets::NyaTermAssets);
    let open_url_tx = activation_tx.clone();
    application.on_open_urls(move |urls| {
        let request = ActivationRequest::from_os_args(
            *uuid::Uuid::new_v4().as_bytes(),
            urls.into_iter().map(std::ffi::OsString::from),
        );
        let _ = open_url_tx.try_send(request);
    });
    application.on_reopen(move |cx| {
        let request =
            ActivationRequest::from_os_args(*uuid::Uuid::new_v4().as_bytes(), std::iter::empty());
        let _ = activation_tx.try_send(request);
        cx.activate(true);
    });

    application.run(move |cx: &mut App| {
        let flavor = AppFlavor::current();
        cx.set_app_identity(flavor.application_identifier(), flavor.display_name());
        gpui_kit::init(cx);
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        nyaterm_desktop::init(cx);
        let controller = cx.new(|cx| DesktopController::new(runtime.clone(), startup, cx));
        cx.set_global(DesktopControllerGlobal(controller.clone()));
        controller
            .update(cx, |controller, cx| {
                controller.launch(initial_activation, activation_rx, cx)
            })
            .expect("failed to open NyaTerm windows");

        cx.activate(true);
    });

    // Database workers are dropped before releasing process ownership.
    drop(data_owner);
    drop(data_root_lease);
    Ok(())
}

// SDK/HTTP/FTP traces may include bodies, passwords, paths and terminal input.
// This filter applies to every sink and cannot be relaxed by RUST_LOG.
fn ai_log_target_allowed(metadata: &tracing::Metadata<'_>) -> bool {
    ![
        "authenticator",
        "genai",
        "reqwest",
        "hyper",
        "hyper_util",
        "h2",
        "tower_http",
        "suppaftp",
    ]
    .iter()
    .any(|target| {
        metadata.target() == *target
            || metadata
                .target()
                .strip_prefix(target)
                .is_some_and(|suffix| suffix.starts_with("::"))
    })
}

/// Renders event timestamps in the current local timezone (RFC 3339 with
/// offset, e.g. `2026-10-30T16:05:54.538723+08:00`). The offset is resolved per
/// event so a system timezone change applies to running logs; platforms that
/// refuse to report a local offset fall back to UTC.
#[derive(Clone, Copy, Debug, Default)]
struct LocalLogTimer;

impl tracing_subscriber::fmt::time::FormatTime for LocalLogTimer {
    fn format_time(
        &self,
        writer: &mut tracing_subscriber::fmt::format::Writer<'_>,
    ) -> std::fmt::Result {
        let stamp = format_local_stamp(nyaterm_core::diagnostics::local_now())
            .map_err(|_| std::fmt::Error)?;
        write!(writer, "{stamp}")
    }
}

fn format_local_stamp(local: time::OffsetDateTime) -> Result<String, time::error::Format> {
    local.format(&time::format_description::well_known::Rfc3339)
}

fn init_tracing(runtime: &AppRuntime) -> anyhow::Result<Option<WorkerGuard>> {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        EnvFilter::new(
            "nyaterm=info,nyaterm_core=info,nyaterm_transport=info,nyaterm_remote_desktop=info,nyaterm_windows_rdp=info,warn",
        )
    });
    // Daily files keep the historical `nyaterm-diagnostics.<local-date>.jsonl`
    // name; the writer adds `<local-date>.<NNN>.jsonl` shards once the configured
    // byte budget is reached. File IO stays on the non-blocking appender thread.
    let file_appender = RotatingLogWriter::new(runtime.log_dir());

    if let Ok(file_appender) = file_appender {
        let (file_writer, guard) = tracing_appender::non_blocking(file_appender);
        tracing_subscriber::registry()
            .with(filter)
            .with(tracing_subscriber::filter::filter_fn(ai_log_target_allowed))
            .with(
                tracing_subscriber::fmt::layer()
                    .compact()
                    .with_timer(LocalLogTimer),
            )
            .with(
                tracing_subscriber::fmt::layer()
                    .json()
                    .with_timer(LocalLogTimer)
                    .with_writer(file_writer),
            )
            .try_init()
            .context("initialize tracing subscriber and log bridge")?;
        Ok(Some(guard))
    } else {
        tracing_subscriber::registry()
            .with(filter)
            .with(tracing_subscriber::filter::filter_fn(ai_log_target_allowed))
            .with(tracing_subscriber::fmt::layer())
            .try_init()
            .context("initialize tracing subscriber and log bridge")?;
        if let Err(error) = file_appender {
            tracing::warn!(%error, "file logging unavailable; using console logging");
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::{format_local_stamp, init_tracing};
    use nyaterm_core::AppRuntime;
    use nyaterm_core::runtime::RuntimeMode;
    use std::path::PathBuf;
    use std::process::Command;

    #[test]
    fn log_timestamps_render_in_the_local_timezone_and_roll_the_local_date() {
        use time::{Date, Month, OffsetDateTime, UtcOffset};
        let utc = Date::from_calendar_date(2026, Month::October, 30)
            .expect("date")
            .with_hms_milli(20, 30, 0, 123)
            .expect("time")
            .assume_utc();
        let local = utc.to_offset(UtcOffset::from_hms(8, 0, 0).expect("offset"));
        assert_eq!(
            format_local_stamp(local).expect("format"),
            "2026-10-31T04:30:00.123+08:00",
            "a UTC evening instant must render as the next local date"
        );
        assert_eq!(
            format_local_stamp(OffsetDateTime::UNIX_EPOCH).expect("format"),
            "1970-01-01T00:00:00Z"
        );
    }

    #[test]
    fn logging_child() {
        let Some(root) = std::env::var_os("NYATERM_LOGGING_TEST_DIR") else {
            return;
        };
        let root = PathBuf::from(root);
        let log_dir = root.join("logs");
        let fallback = std::env::var_os("NYATERM_LOGGING_TEST_FALLBACK").is_some();
        if fallback {
            std::fs::write(&log_dir, b"blocked").unwrap();
        }
        let runtime = AppRuntime::from_parts_for_test(
            RuntimeMode::Portable,
            root.clone(),
            root.clone(),
            log_dir,
            root.join("cache"),
            None,
        );
        let guard = init_tracing(&runtime).expect("initialize logging once");
        assert_eq!(guard.is_none(), fallback);
        assert!(
            init_tracing(&runtime).is_err(),
            "duplicate initialization must be visible"
        );
        tracing::trace!(target: "nyaterm", "trace-event-marker");
        log::trace!(target: "nyaterm", "trace-log-marker");
        tracing::debug!(target: "nyaterm", "debug-event-marker");
        log::debug!(target: "nyaterm", "debug-log-marker");
        tracing::error!(target: "nyaterm", "error-event-marker");
        log::error!(target: "nyaterm", "error-log-marker");
        tracing::error!(target: "genai::adapter", "secret-body-marker");
        log::error!(target: "reqwest::connect", "secret-body-marker");
        log::error!(target: "suppaftp::sync_ftp::control", "secret-body-marker");
        tracing::info!(
            target: "nyaterm::networktools::tftp",
            service = "tftp",
            "service-start-marker"
        );
        tracing::error!(
            target: "nyaterm::networktools::tftp",
            service = "tftp",
            "service-failure-marker"
        );
        drop(guard);
    }

    #[test]
    fn logging_bridges_once_and_filters_console_and_jsonl_in_subprocesses() {
        for (filter, fallback) in [
            ("nyaterm=trace", false),
            ("nyaterm=debug", false),
            ("nyaterm=info", false),
            ("nyaterm=error", false),
            ("nyaterm=trace", true),
        ] {
            let root =
                std::env::temp_dir().join(format!("nyaterm-logging-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir(&root).unwrap();
            let mut command = Command::new(std::env::current_exe().unwrap());
            command
                .args(["--exact", "tests::logging_child", "--nocapture"])
                .env("NYATERM_LOGGING_TEST_DIR", &root)
                .env(
                    "RUST_LOG",
                    format!("{filter},genai=trace,reqwest=trace,suppaftp=trace"),
                );
            if fallback {
                command.env("NYATERM_LOGGING_TEST_FALLBACK", "1");
            }
            let output = command.output().unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let console = String::from_utf8_lossy(&output.stdout);
            let jsonl = if fallback {
                String::new()
            } else {
                std::fs::read_dir(root.join("logs"))
                    .unwrap()
                    .map(|entry| {
                        let entry = entry.unwrap();
                        assert!(
                            entry
                                .file_name()
                                .to_string_lossy()
                                .starts_with("nyaterm-diagnostics."),
                            "all services share the diagnostics log"
                        );
                        std::fs::read_to_string(entry.path()).unwrap()
                    })
                    .collect::<String>()
            };
            assert!(!console.contains("secret-body-marker"));
            assert!(!jsonl.contains("secret-body-marker"));
            for (marker, expected) in [
                ("service-start-marker", !filter.ends_with("error")),
                ("service-failure-marker", true),
            ] {
                assert_eq!(console.matches(marker).count(), usize::from(expected));
                if !fallback {
                    let event = jsonl
                        .lines()
                        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
                        .find(|event| event["fields"]["message"] == marker);
                    assert_eq!(event.is_some(), expected, "{filter}: {marker}");
                    if let Some(event) = event {
                        assert_eq!(event["target"], "nyaterm::networktools::tftp");
                        assert_eq!(event["fields"]["service"], "tftp");
                    }
                }
            }
            for (level, expected) in [
                ("trace", filter.ends_with("trace")),
                (
                    "debug",
                    filter.ends_with("trace") || filter.ends_with("debug"),
                ),
                ("error", true),
            ] {
                for source in ["event", "log"] {
                    let marker = format!("{level}-{source}-marker");
                    assert_eq!(
                        console.matches(&marker).count(),
                        usize::from(expected),
                        "console: {filter}, {marker}"
                    );
                    if !fallback {
                        let events: Vec<serde_json::Value> = jsonl
                            .lines()
                            .map(|line| serde_json::from_str(line).unwrap())
                            .collect();
                        assert_eq!(
                            events
                                .iter()
                                .filter(|event| event["fields"]["message"] == marker)
                                .count(),
                            usize::from(expected),
                            "jsonl: {filter}, {marker}"
                        );
                    }
                }
            }
            if fallback {
                assert!(console.contains("file logging unavailable"));
            }
            std::fs::remove_dir_all(root).unwrap();
        }
    }
}
