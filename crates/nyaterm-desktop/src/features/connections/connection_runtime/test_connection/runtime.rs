use super::credentials::{
    connection_credentials_from_draft, ftp_login_from_draft, start_test_route,
    telnet_config_from_draft, vnc_session_config_from_draft,
};
#[cfg(windows)]
use super::errors::native_probe_error;
use super::errors::{
    ConnectionTestError, adb_test_error, classify_ssh_failure, classify_telnet_failure,
    ftp_test_error, probe_error, test_timeout_error,
};
use super::trust::{verify_rdp_certificate, verify_vnc_server_key};
use super::{CONNECTION_TEST_TIMEOUT, ConnectionTestSuccess};
use crate::features::remote_desktop::spice_error_message;
use crate::features::session::SshSessionConfigBuildContext;
use nyaterm_core::{ConnectionType, SavedConnection};
use nyaterm_files::ftp::{
    FtpConfig, FtpFileService, FtpFilenameEncodingMode, FtpPassiveMode, FtpSecurityMode,
    FtpTlsVersion,
};
use nyaterm_i18n::t;
use nyaterm_transport::connection_attempt::ConnectionAttempt;
use nyaterm_transport::{SerialSessionConfig, TelnetProbeOutcome};
use std::time::Duration;

pub(super) fn run_connection_test(
    connection: &SavedConnection,
    context: &SshSessionConfigBuildContext,
    attempt: ConnectionAttempt,
    native_launch: Option<nyaterm_core::plugins::native::NativeLaunch>,
) -> Result<ConnectionTestSuccess, ConnectionTestError> {
    let mut context = context.clone();
    context.persist_known_hosts = false;
    context.attempt = attempt.clone();
    attempt.check()?;
    match &connection.config {
        ConnectionType::Et { et, .. } => {
            let mut draft = connection.clone();
            draft.id = nyaterm_core::uuid();
            let mut ssh = context.build_config(&draft)?;
            ssh.bind_attempt(attempt.clone());
            ssh.post_login = None;
            ssh.terminal_shell_integration = false;
            ssh.runtime_mode = nyaterm_core::models::ssh_runtime::SshRuntimeMode::Standard;
            let handle = nyaterm_transport::open_ssh_multiplex_handle(ssh.clone())
                .map_err(|error| classify_ssh_failure(&format!("{error:#}")))?;
            let manager = nyaterm_transport::SessionManager::new();
            let result = manager.create_et_session(
                nyaterm_transport::et::EtSessionConfig {
                    ssh,
                    settings: et.clone(),
                },
                handle.clone(),
            );
            if let Ok(info) = &result {
                let _ = manager.close(&info.id);
            }
            let _ = handle.disconnect();
            attempt.check()?;
            result.map_err(|error| ConnectionTestError::from(error.to_string()))?;
            Ok(ConnectionTestSuccess::EtConnected)
        }
        // A browser connection has no transport to authenticate against: the
        // address is validated by the editor and opened by the desktop, so a
        // "connection test" has nothing to measure.
        ConnectionType::Browser { .. } => Err("browser connections have no connection test"
            .to_string()
            .into()),
        ConnectionType::Ssh { host, port, .. } | ConnectionType::Mosh { host, port, .. } => {
            // The builder normally refreshes a saved connection by id. A test
            // must use the draft, including unsaved edits, so give it an id
            // that cannot resolve and let the passed snapshot win.
            let mut draft = connection.clone();
            draft.id = nyaterm_core::uuid();
            let mut config = context.build_config(&draft)?;
            // Without a route the host is resolved locally, so report a bad
            // name instead of the transport's generic "Disconnected". A proxied
            // or jumped host is resolved remotely and must not be checked here.
            if config.proxy.is_none() && config.proxy_jump.is_none() {
                use std::net::ToSocketAddrs as _;
                match (host.as_str(), *port).to_socket_addrs() {
                    Ok(addresses) => {
                        if addresses.count() == 0 {
                            return Err(format!("could not resolve {host}:{port}").into());
                        }
                    }
                    Err(error) => {
                        return Err(format!("could not resolve {host}:{port}: {error}").into());
                    }
                }
            }
            config.bind_attempt(attempt.clone());
            let handle = nyaterm_transport::open_ssh_multiplex_handle(config)
                .map_err(|error| classify_ssh_failure(&format!("{error:#}")))?;
            let cancelled = attempt.is_cancelled();
            let _ = handle.disconnect();
            if cancelled {
                return Err(ConnectionTestError::Cancelled);
            }
            Ok(ConnectionTestSuccess::SshAuthenticated)
        }
        // The SFTP connection type has no shell to prove; report success only
        // after the file subsystem really answered.
        ConnectionType::Sftp { host, port, .. } => {
            let mut draft = connection.clone();
            draft.id = nyaterm_core::uuid();
            let mut config = context.build_config(&draft)?;
            if config.proxy.is_none() && config.proxy_jump.is_none() {
                use std::net::ToSocketAddrs as _;
                match (host.as_str(), *port).to_socket_addrs() {
                    Ok(addresses) => {
                        if addresses.count() == 0 {
                            return Err(format!("could not resolve {host}:{port}").into());
                        }
                    }
                    Err(error) => {
                        return Err(format!("could not resolve {host}:{port}: {error}").into());
                    }
                }
            }
            config.runtime_mode = nyaterm_core::models::ssh_runtime::SshRuntimeMode::Sftp;
            config.bind_attempt(attempt.clone());
            let handle = nyaterm_transport::open_ssh_multiplex_handle(config.clone())
                .map_err(|error| classify_ssh_failure(&format!("{error:#}")))?;
            let probe = nyaterm_files::sftp::SftpService::with_multiplex(config, handle.clone())
                .map_err(|error| ConnectionTestError::from(error.to_string()))
                .and_then(|service| {
                    service
                        .list_dir(".")
                        .map(|_| ())
                        .map_err(|error| ConnectionTestError::from(error.to_string()))
                });
            let _ = handle.disconnect();
            attempt.check()?;
            probe?;
            Ok(ConnectionTestSuccess::SftpAuthenticated)
        }
        ConnectionType::Telnet { .. } => {
            let config = telnet_config_from_draft(connection, &context)?;
            match nyaterm_transport::probe_telnet_connection(&config, &attempt)
                .map_err(|message| classify_telnet_failure(&message))?
            {
                TelnetProbeOutcome::Reachable => Ok(ConnectionTestSuccess::TcpReachable),
                TelnetProbeOutcome::Authenticated => Ok(ConnectionTestSuccess::TelnetAuthenticated),
            }
        }
        ConnectionType::Ftp {
            host,
            port,
            username,
            initial_directory,
            passive_mode,
            ftp_filename_encoding_mode,
            ftp_filename_encoding,
            ftp_ascii_mode,
            ftp_security_mode,
            ftp_tls_version,
            connect_timeout_ms,
            ..
        } => {
            let login = ftp_login_from_draft(connection, username, &context)?;
            let config = FtpConfig {
                host: host.clone(),
                port: *port,
                initial_directory: initial_directory.clone(),
                connect_timeout: Duration::from_millis((*connect_timeout_ms).clamp(1_000, 120_000)),
                passive_mode: FtpPassiveMode::parse(passive_mode),
                filename_encoding_mode: FtpFilenameEncodingMode::parse(ftp_filename_encoding_mode),
                filename_encoding: ftp_filename_encoding.clone(),
                ascii_mode: *ftp_ascii_mode,
                security_mode: FtpSecurityMode::parse(ftp_security_mode)
                    .map_err(|error| error.to_string())?,
                tls_version: FtpTlsVersion::parse(ftp_tls_version)
                    .map_err(|error| error.to_string())?,
            };
            let cancel = attempt.clone();
            let service =
                FtpFileService::connect_with_cancel(config, login, move || cancel.is_cancelled())
                    .map_err(|error| ftp_test_error(&error))?;
            service.disconnect();
            Ok(ConnectionTestSuccess::FtpAuthenticated)
        }
        ConnectionType::Rdp {
            host,
            port,
            username,
            domain,
            backend,
            security,
            display,
            clipboard,
            redirection,
            reconnect: _,
            swap_control_command: _,
        } => {
            let backend = nyaterm_remote_desktop::parse_rdp_backend(backend)
                .map_err(|error| error.to_string())?;
            let (username, password) =
                connection_credentials_from_draft(connection, username, &context)?;
            let route = start_test_route(connection, host, *port, &context)?;
            let config = nyaterm_remote_desktop::RdpSessionConfig {
                relay: route.as_ref().map(|route| route.endpoint.clone().into()),
                backend,
                windows_authentication: security.windows_authentication.clone(),
                name: connection.name.clone(),
                host: host.clone(),
                port: *port,
                username,
                domain: domain.clone(),
                password: password.map(Into::into),
                use_nla: security.use_nla,
                certificate_policy: nyaterm_remote_desktop::parse_rdp_certificate_policy(
                    &security.certificate_policy,
                ),
                administrative_session: security.administrative_session,
                display: nyaterm_remote_desktop::RdpDisplayConfig::from(display),
                clipboard: nyaterm_remote_desktop::RdpClipboardConfig {
                    mode: nyaterm_remote_desktop::parse_rdp_clipboard_mode(&clipboard.mode),
                },
                redirection: redirection.into(),
                reconnect: nyaterm_remote_desktop::RdpReconnectConfig {
                    enabled: false,
                    max_attempts: 0,
                },
            };
            if backend == nyaterm_remote_desktop::RdpBackend::Windows {
                #[cfg(windows)]
                {
                    // The system ActiveX control is thread-affine, so the probe owns
                    // a short-lived STA thread with a hidden parent window instead of
                    // running on this worker thread. It also declines any system
                    // dialog, so an unattended test can never block on one.
                    let cancel = attempt.clone();
                    let result = nyaterm_windows_rdp::probe_native_rdp(
                        &config,
                        CONNECTION_TEST_TIMEOUT,
                        move || cancel.is_cancelled(),
                    );
                    drop(route);
                    result.map_err(native_probe_error)?;
                    return Ok(ConnectionTestSuccess::RdpAuthenticated);
                }
                #[cfg(not(windows))]
                {
                    drop(route);
                    return Err(t!("dialog.rdpBackendUnsupported").to_string().into());
                }
            }
            let policy = config.certificate_policy;
            let result = nyaterm_remote_desktop::rdp_probe::probe_rdp_connection_with_launch(
                config,
                native_launch,
                CONNECTION_TEST_TIMEOUT,
                || attempt.is_cancelled(),
                |request| verify_rdp_certificate(&context.store, &attempt, policy, request),
            );
            drop(route);
            result.map_err(probe_error)?;
            Ok(ConnectionTestSuccess::RdpAuthenticated)
        }
        ConnectionType::Vnc { host, port, .. } => {
            let route = start_test_route(connection, host, *port, &context)?;
            let relay = route.as_ref().map(|route| route.endpoint.clone());
            let config = vnc_session_config_from_draft(connection, relay, &context)?;
            let result = nyaterm_remote_desktop::vnc_helper_probe::probe_vnc_connection_with_launch(
                config,
                native_launch,
                CONNECTION_TEST_TIMEOUT,
                || attempt.is_cancelled(),
                |request| verify_vnc_server_key(&context.store, &attempt, request),
            );
            drop(route);
            result.map_err(probe_error)?;
            Ok(ConnectionTestSuccess::VncConnected)
        }
        ConnectionType::Spice {
            endpoint,
            username,
            settings,
        } => {
            let (username, password) =
                connection_credentials_from_draft(connection, username, &context)?;
            let mut settings = settings.clone();
            settings.reconnect_attempts = 0;
            let mut config = nyaterm_remote_desktop::spice::protocol::SpiceSessionConfig {
                session_id: nyaterm_core::uuid(),
                endpoint: endpoint.clone().into(),
                username: username.clone().into(),
                password: password.unwrap_or_default().into(),
                settings: settings.into(),
                credential_lifetime:
                    nyaterm_remote_desktop::spice::protocol::SpiceCredentialLifetime::Temporary,
                tcp_relay: None,
                tls_relay: None,
            };
            // A configured proxy or jump must be exercised, not skipped: the
            // real session prepares one relay per enabled transport.
            let routes = context.prepare_spice_routes(connection, &mut config)?;
            config.validate().map_err(str::to_owned)?;
            let result = nyaterm_remote_desktop::probe_spice_connection(
                config,
                native_launch,
                CONNECTION_TEST_TIMEOUT,
                || attempt.is_cancelled(),
            );
            drop(routes);
            result.map_err(|kind| {
                if kind == nyaterm_remote_desktop::spice::protocol::SpiceErrorKind::Timeout {
                    test_timeout_error()
                } else {
                    ConnectionTestError::Failure(spice_error_message(kind))
                }
            })?;
            Ok(ConnectionTestSuccess::SpiceConnected)
        }
        ConnectionType::Serial {
            port_name,
            baud_rate,
            data_bits,
            parity,
            flow_control,
            stop_bits,
            backspace_mode,
            encoding,
            disable_raw_colors,
            ..
        } => {
            if port_name.trim().is_empty() {
                return Err(t!("dialog.testConnectionSerialPortRequired")
                    .to_string()
                    .into());
            }
            let config = SerialSessionConfig {
                name: connection.name.clone(),
                port_name: port_name.clone(),
                baud_rate: *baud_rate,
                data_bits: *data_bits,
                parity: parity.clone(),
                flow_control: *flow_control,
                stop_bits: stop_bits.clone(),
                backspace_mode: backspace_mode.clone(),
                encoding: encoding.clone(),
                disable_raw_colors: *disable_raw_colors,
            };
            nyaterm_transport::probe_serial_connection(&config).map_err(|error| {
                t!(
                    "dialog.testConnectionSerialOpenFailed",
                    port = port_name.as_str(),
                    error = error
                )
                .to_string()
            })?;
            attempt.check()?;
            Ok(ConnectionTestSuccess::SerialOpened)
        }
        ConnectionType::Adb {
            device: nyaterm_core::models::android::AndroidDeviceSelector::Mtp { id },
            ..
        } => {
            let launch = native_launch.ok_or_else(|| {
                ConnectionTestError::from(t!("android.mtpUnavailable").to_string())
            })?;
            let cancel = attempt.clone();
            nyaterm_android::mtp::Client::test(
                launch,
                id,
                std::sync::Arc::new(move || cancel.is_cancelled()),
            )
            .map_err(|_| ConnectionTestError::from(t!("android.mtpUnavailable").to_string()))?;
            attempt.check()?;
            Ok(ConnectionTestSuccess::MtpConnected)
        }
        ConnectionType::Adb { device, .. } => {
            use nyaterm_android::adb::client::AdbClient;
            use nyaterm_android::adb::shell;
            use nyaterm_android::error::AdbError;

            attempt.check()?;
            let client = AdbClient::local(None).map_err(|error| adb_test_error(&error))?;
            // Binding proves the server sees this exact transport and that the
            // device is online and authorized. A wireless `adb connect` can take
            // a moment to publish the transport, so retry a bounded number of
            // times before reporting the device offline.
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            let binding = loop {
                match client.bind(device, 1) {
                    Ok(binding) => break binding,
                    Err(AdbError::Offline) if std::time::Instant::now() < deadline => {
                        attempt.check()?;
                        std::thread::sleep(std::time::Duration::from_millis(250));
                    }
                    Err(error) => {
                        return Err(adb_test_error(&error));
                    }
                }
            };
            let output = shell::execute_with_cancel(&binding, b"echo nyaterm-adb-ok", 4096, || {
                if attempt.is_cancelled() {
                    Err(AdbError::Cancelled)
                } else {
                    Ok(())
                }
            })
            .map_err(|error| adb_test_error(&error))?;
            if !String::from_utf8_lossy(&output).contains("nyaterm-adb-ok") {
                return Err(t!("dialog.testConnectionAdbProbeFailed").to_string().into());
            }
            Ok(ConnectionTestSuccess::AdbDeviceConnected)
        }
        ConnectionType::LocalTerminal { .. } => {
            Err(t!("dialog.testConnectionUnavailable").to_string().into())
        }
    }
}

pub(super) fn needed_native_component(
    connection: &SavedConnection,
) -> Option<nyaterm_core::plugins::native::NativeComponentId> {
    use nyaterm_core::plugins::native::NativeComponentId;

    match &connection.config {
        ConnectionType::Rdp { backend, .. }
            if matches!(
                nyaterm_remote_desktop::parse_rdp_backend(backend),
                Ok(nyaterm_remote_desktop::RdpBackend::Builtin)
            ) =>
        {
            Some(NativeComponentId::Rdp)
        }
        ConnectionType::Adb { device, .. } if device.is_mtp() => Some(NativeComponentId::Mtp),
        ConnectionType::Spice { .. } => Some(NativeComponentId::Spice),
        ConnectionType::Vnc { .. } => Some(NativeComponentId::Vnc),
        _ => None,
    }
}

pub(super) fn helper_available_beside_exe(
    component: nyaterm_core::plugins::native::NativeComponentId,
) -> bool {
    use nyaterm_core::plugins::native::NativeComponentId;

    match component {
        NativeComponentId::Rdp => nyaterm_remote_desktop::resolve_helper_path().is_ok(),
        NativeComponentId::Spice => {
            nyaterm_remote_desktop::spice::session::SpiceSessionManager::resolve_spice_helper_path()
                .is_ok()
        }
        NativeComponentId::Vnc => nyaterm_remote_desktop::resolve_vnc_helper_path().is_ok(),
        NativeComponentId::Android => false,
        NativeComponentId::X11 | NativeComponentId::Mtp | NativeComponentId::Browser => false,
    }
}
