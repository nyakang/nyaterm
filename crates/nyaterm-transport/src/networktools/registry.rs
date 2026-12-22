//! Registry of built-in network tools.
//!
//! The desktop owns user interaction and persistence; this registry owns each
//! running listener and exposes only non-blocking status snapshots. Services are
//! independent: one failing to bind, stopping, or being reconfigured never
//! touches another service's runtime, status or transfer list.
//!
//! Adding a tool means adding a `NetworkToolKind`, its runtime, and one branch
//! in `start`/`stop`; the per-service bookkeeping below is shared.

use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex};

use nyaterm_core::models::networktools::NetworkToolsSettings;

use super::event::NetworkToolEvent;
use super::ftp::FtpServer;
use super::http::HttpServer;
use super::ntp::NtpServer;
use super::ssh::SshServer;
use super::status::{NetworkToolStatus, TransferSnapshot};
use super::telnet::TelnetServer;
use super::tftp::TftpServer;

static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NetworkToolKind {
    Tftp,
    Ftp,
    Http,
    Ssh,
    Telnet,
    Ntp,
}

/// Transport a service listens on. Panel and form copy comes from the i18n
/// catalog; this only tells the UI that a service is UDP or TCP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkToolTransport {
    Udp,
    Tcp,
}

/// What a service needs from the shared panel and configuration window.
///
/// These flags let both surfaces render every service from one code path
/// instead of matching on the service kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NetworkToolCapabilities {
    pub transport: NetworkToolTransport,
    pub uses_bind_address: bool,
    pub uses_port: bool,
    pub needs_root_dir: bool,
    pub supports_upload: bool,
}

impl NetworkToolKind {
    pub const ALL: [Self; 6] = [
        Self::Tftp,
        Self::Ftp,
        Self::Http,
        Self::Ssh,
        Self::Telnet,
        Self::Ntp,
    ];

    /// i18n keys only; the transport crate never loads a catalog.
    pub const fn name_key(self) -> &'static str {
        match self {
            Self::Tftp => "networktools.tftp.title",
            Self::Ftp => "networktools.ftp.title",
            Self::Http => "networktools.http.title",
            Self::Ssh => "networktools.ssh.title",
            Self::Telnet => "networktools.telnet.title",
            Self::Ntp => "networktools.ntp.title",
        }
    }

    /// Short label that attributes transfer notifications ("TFTP · …").
    pub const fn short_name_key(self) -> &'static str {
        match self {
            Self::Tftp => "networktools.tftp.shortName",
            Self::Ftp => "networktools.ftp.shortName",
            Self::Http => "networktools.http.shortName",
            Self::Ssh => "networktools.ssh.shortName",
            Self::Telnet => "networktools.telnet.shortName",
            Self::Ntp => "networktools.ntp.shortName",
        }
    }

    pub const fn description_key(self) -> &'static str {
        match self {
            Self::Tftp => "networktools.tftp.description",
            Self::Ftp => "networktools.ftp.description",
            Self::Http => "networktools.http.description",
            Self::Ssh => "networktools.ssh.description",
            Self::Telnet => "networktools.telnet.description",
            Self::Ntp => "networktools.ntp.description",
        }
    }

    pub const fn icon(self) -> &'static str {
        "icons/networktools.svg"
    }

    /// Stable identifier for structured log fields and per-service input ids.
    pub const fn log_name(self) -> &'static str {
        match self {
            Self::Tftp => "tftp",
            Self::Ftp => "ftp",
            Self::Http => "http",
            Self::Ssh => "ssh",
            Self::Telnet => "telnet",
            Self::Ntp => "ntp",
        }
    }

    pub const fn capabilities(self) -> NetworkToolCapabilities {
        match self {
            Self::Tftp => NetworkToolCapabilities {
                transport: NetworkToolTransport::Udp,
                uses_bind_address: true,
                uses_port: true,
                needs_root_dir: true,
                supports_upload: true,
            },
            Self::Ftp => NetworkToolCapabilities {
                transport: NetworkToolTransport::Tcp,
                uses_bind_address: true,
                uses_port: true,
                needs_root_dir: true,
                supports_upload: true,
            },
            Self::Http => NetworkToolCapabilities {
                transport: NetworkToolTransport::Tcp,
                uses_bind_address: true,
                uses_port: true,
                needs_root_dir: true,
                supports_upload: false,
            },
            Self::Ssh => NetworkToolCapabilities {
                transport: NetworkToolTransport::Tcp,
                uses_bind_address: true,
                uses_port: true,
                needs_root_dir: true,
                supports_upload: true,
            },
            Self::Telnet => NetworkToolCapabilities {
                transport: NetworkToolTransport::Tcp,
                uses_bind_address: true,
                uses_port: true,
                needs_root_dir: false,
                supports_upload: false,
            },
            Self::Ntp => NetworkToolCapabilities {
                transport: NetworkToolTransport::Udp,
                uses_bind_address: true,
                uses_port: true,
                needs_root_dir: false,
                supports_upload: false,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkToolDescriptor {
    pub kind: NetworkToolKind,
    pub name_key: &'static str,
    pub short_name_key: &'static str,
    pub description_key: &'static str,
    pub icon: &'static str,
    pub capabilities: NetworkToolCapabilities,
}

impl From<NetworkToolKind> for NetworkToolDescriptor {
    fn from(kind: NetworkToolKind) -> Self {
        Self {
            kind,
            name_key: kind.name_key(),
            short_name_key: kind.short_name_key(),
            description_key: kind.description_key(),
            icon: kind.icon(),
            capabilities: kind.capabilities(),
        }
    }
}

#[derive(Debug)]
pub enum NetworkToolError {
    AlreadyRunning,
    InvalidSettings(String),
    RootUnavailable(String),
    Bind(String),
    Io(std::io::Error),
}

impl fmt::Display for NetworkToolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AlreadyRunning => f.write_str("service is already running"),
            Self::InvalidSettings(message) => write!(f, "invalid settings: {message}"),
            Self::RootUnavailable(message) => write!(f, "shared directory unavailable: {message}"),
            Self::Bind(message) => write!(f, "cannot listen: {message}"),
            Self::Io(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for NetworkToolError {}

impl From<std::io::Error> for NetworkToolError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

/// One running service and the transfers it reported. Each service owns its
/// own transfer list so a restart or stop cannot drop another service's rows.
struct RunningService {
    runtime: ToolRuntime,
    transfers: Arc<Mutex<Vec<TransferSnapshot>>>,
}

enum ToolRuntime {
    Tftp(TftpServer),
    Ftp(FtpServer),
    Http(HttpServer),
    Ssh(SshServer),
    Telnet(TelnetServer),
    Ntp(NtpServer),
}

impl ToolRuntime {
    fn is_running(&self) -> bool {
        match self {
            Self::Tftp(server) => server.is_running(),
            Self::Ftp(server) => server.is_running(),
            Self::Http(server) => server.is_running(),
            Self::Ssh(server) => server.is_running(),
            Self::Telnet(server) => server.is_running(),
            Self::Ntp(server) => server.is_running(),
        }
    }

    fn stop(&mut self) {
        match self {
            Self::Tftp(server) => server.stop(),
            Self::Ftp(server) => server.stop(),
            Self::Http(server) => server.stop(),
            Self::Ssh(server) => server.stop(),
            Self::Telnet(server) => server.stop(),
            Self::Ntp(server) => server.stop(),
        }
    }
}

pub struct NetworkToolRegistry {
    events: SyncSender<NetworkToolEvent>,
    services: HashMap<NetworkToolKind, RunningService>,
    generations: HashMap<NetworkToolKind, u64>,
    /// Last status including a failed start. Running entries mirror the live
    /// socket; stopped entries are removed.
    statuses: HashMap<NetworkToolKind, NetworkToolStatus>,
}

impl NetworkToolRegistry {
    /// Lifecycle sends can wait for channel capacity. Keep the receiver draining
    /// during operations, or disconnect it before shutdown. Run registry
    /// operations and destruction off the UI thread.
    pub fn new(events: SyncSender<NetworkToolEvent>) -> Self {
        Self {
            events,
            services: HashMap::new(),
            generations: HashMap::new(),
            statuses: HashMap::new(),
        }
    }

    /// Start a tool. Binding happens on the calling thread, so port conflicts
    /// and unreadable roots surface as an error immediately; the listener then
    /// runs on its own thread. A failure records that service's error and
    /// leaves every other service untouched.
    pub fn start(
        &mut self,
        kind: NetworkToolKind,
        settings: &NetworkToolsSettings,
    ) -> Result<(), NetworkToolError> {
        if self.is_running(kind) {
            return Err(NetworkToolError::AlreadyRunning);
        }
        self.stop(kind);
        let generation = NEXT_GENERATION.fetch_add(1, Ordering::Relaxed);
        self.generations.insert(kind, generation);
        settings
            .validate()
            .map_err(|error| NetworkToolError::InvalidSettings(error.to_string()))?;
        // A fresh list per start keeps stale transfers from a previous run out
        // of the new one, independently for each service.
        let transfers = Arc::new(Mutex::new(Vec::new()));
        let started = match kind {
            NetworkToolKind::Tftp => TftpServer::start(
                settings.tftp.clone(),
                self.events.clone(),
                Arc::clone(&transfers),
                generation,
            )
            .map(|server| {
                let addr = server.local_addr();
                (ToolRuntime::Tftp(server), addr)
            }),
            NetworkToolKind::Ftp => FtpServer::start(
                settings.ftp.clone(),
                self.events.clone(),
                Arc::clone(&transfers),
                generation,
            )
            .map(|server| {
                let addr = server.local_addr();
                (ToolRuntime::Ftp(server), addr)
            }),
            NetworkToolKind::Http => {
                HttpServer::start(settings.http.clone(), self.events.clone(), generation).map(
                    |server| {
                        let addr = server.local_addr();
                        (ToolRuntime::Http(server), addr)
                    },
                )
            }
            NetworkToolKind::Ssh => SshServer::start(
                settings.ssh.clone(),
                self.events.clone(),
                Arc::clone(&transfers),
                generation,
            )
            .map(|server| {
                let addr = server.local_addr();
                (ToolRuntime::Ssh(server), addr)
            }),
            NetworkToolKind::Telnet => {
                TelnetServer::start(settings.telnet.clone(), self.events.clone(), generation).map(
                    |server| {
                        let addr = server.local_addr();
                        (ToolRuntime::Telnet(server), addr)
                    },
                )
            }
            NetworkToolKind::Ntp => {
                NtpServer::start(settings.ntp.clone(), self.events.clone(), generation).map(
                    |server| {
                        let addr = server.local_addr();
                        (ToolRuntime::Ntp(server), addr)
                    },
                )
            }
        };
        match started {
            Ok((runtime, addr)) => {
                self.statuses.insert(kind, NetworkToolStatus::running(addr));
                self.services
                    .insert(kind, RunningService { runtime, transfers });
                Ok(())
            }
            Err(error) => {
                self.statuses
                    .insert(kind, NetworkToolStatus::failed(error.to_string()));
                let _ = self.events.try_send(NetworkToolEvent::Failed {
                    kind,
                    generation,
                    message: error.to_string(),
                });
                Err(error)
            }
        }
    }

    pub fn stop(&mut self, kind: NetworkToolKind) {
        if let Some(mut service) = self.services.remove(&kind) {
            service.runtime.stop();
        }
        self.statuses.remove(&kind);
    }

    pub fn stop_all(&mut self) {
        for kind in NetworkToolKind::ALL {
            self.stop(kind);
        }
    }

    pub fn is_running(&self, kind: NetworkToolKind) -> bool {
        self.services
            .get(&kind)
            .is_some_and(|service| service.runtime.is_running())
    }

    pub fn generation(&self, kind: NetworkToolKind) -> Option<u64> {
        self.generations.get(&kind).copied()
    }

    pub fn status(&self, kind: NetworkToolKind) -> NetworkToolStatus {
        if self.services.contains_key(&kind) && !self.is_running(kind) {
            return NetworkToolStatus::failed("listener stopped unexpectedly");
        }
        self.statuses.get(&kind).cloned().unwrap_or_default()
    }

    /// Live transfers, ordered by id. The desktop renders this snapshot and
    /// never touches session sockets.
    pub fn transfers(&self, kind: NetworkToolKind) -> Vec<TransferSnapshot> {
        let Some(service) = self.services.get(&kind) else {
            return Vec::new();
        };
        let mut transfers = service
            .transfers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        transfers.sort_by_key(|snapshot| snapshot.id);
        transfers
    }
}

impl Drop for NetworkToolRegistry {
    fn drop(&mut self) {
        self.stop_all();
    }
}

#[cfg(test)]
mod tests {
    use super::{NetworkToolKind, NetworkToolRegistry, NetworkToolTransport};

    #[test]
    fn tftp_capabilities_describe_a_udp_file_service() {
        let capabilities = NetworkToolKind::Tftp.capabilities();
        assert_eq!(capabilities.transport, NetworkToolTransport::Udp);
        assert!(capabilities.uses_bind_address);
        assert!(capabilities.uses_port);
        assert!(capabilities.needs_root_dir);
        assert!(capabilities.supports_upload);
    }

    #[test]
    fn every_kind_carries_distinct_label_and_log_identifiers() {
        for kind in NetworkToolKind::ALL {
            assert!(!kind.name_key().is_empty());
            assert!(!kind.short_name_key().is_empty());
            assert!(!kind.log_name().is_empty());
            assert_ne!(kind.name_key(), kind.short_name_key());
            assert_ne!(kind.name_key(), kind.log_name());
        }
    }

    #[test]
    fn unknown_service_status_is_stopped_without_touching_others() {
        let (sender, _receiver) = std::sync::mpsc::sync_channel(8);
        let registry = NetworkToolRegistry::new(sender);
        assert!(!registry.is_running(NetworkToolKind::Tftp));
        assert!(!registry.status(NetworkToolKind::Tftp).is_running());
        assert!(registry.transfers(NetworkToolKind::Tftp).is_empty());
    }

    #[test]
    fn shell_listeners_stop_before_start_notification_and_during_login() {
        use nyaterm_core::models::networktools::NetworkToolsSettings;
        use std::net::{TcpListener, TcpStream};
        use std::time::Duration;

        let (done, result) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let dir = tempfile::tempdir().unwrap();
            let mut settings = NetworkToolsSettings::default();
            settings.ssh.root_dir = dir.path().display().to_string();
            settings.ssh.host_key_path = dir.path().join("host_key").display().to_string();
            settings.ssh.username = "fixture".into();
            settings.ssh.set_password("fixture");
            settings.telnet.username = "fixture".into();
            settings.telnet.set_password("fixture");
            // Deliberately keep the receiver alive without consuming events.
            let (events, _rx) = std::sync::mpsc::sync_channel(1);
            let mut registry = NetworkToolRegistry::new(events);
            for kind in [NetworkToolKind::Ssh, NetworkToolKind::Telnet] {
                let addr = TcpListener::bind("127.0.0.1:0")
                    .unwrap()
                    .local_addr()
                    .unwrap();
                settings.ssh.port = addr.port();
                settings.telnet.port = addr.port();
                for _ in 0..5 {
                    registry.start(kind, &settings).unwrap();
                    registry.stop(kind);
                    registry.stop(kind);
                    assert!(!registry.is_running(kind));
                }
                registry.start(kind, &settings).unwrap();
                let mut peer = TcpStream::connect(addr).unwrap();
                peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                std::io::Read::read_exact(&mut peer, &mut [0u8; 1]).unwrap();
                registry.stop(kind);
                drop(peer);
                registry.start(kind, &settings).unwrap();
                registry.stop_all();
            }
            done.send(()).unwrap();
        });
        result
            .recv_timeout(Duration::from_secs(12))
            .expect("stopping listeners must be bounded");
    }
}
