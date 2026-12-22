//! Shared state for one SSH listener generation.
//!
//! The context is immutable after start up except for the shutdown signal, so
//! every connection, shell session and SFTP subsystem borrows the same copies of
//! the settings, the jail root and the host key configuration. Events are
//! published through [`SshEventSink`], which never blocks an async worker on the
//! UI channel.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex};

use nyaterm_core::models::networktools::SshSettings;
use russh::keys::{Algorithm, HashAlg, PrivateKey, PublicKey, ssh_key};
use tokio::sync::watch;

use crate::networktools::event::NetworkToolEvent;
use crate::networktools::registry::NetworkToolKind;
use crate::networktools::status::TransferSnapshot;

/// File name used when the settings do not name a host key.
pub(super) const DEFAULT_HOST_KEY_FILE: &str = "ssh_host_ed25519";

pub(super) struct SshContext {
    /// Protocol configuration handed to every accepted connection.
    pub(super) config: Arc<russh::server::Config>,
    pub(super) settings: SshSettings,
    /// Canonical SFTP jail. `None` when SFTP is disabled.
    pub(super) root: Option<Arc<cap_std::fs::Dir>>,
    /// Working directory for shell sessions when the jail is not configured.
    pub(super) shell_dir: PathBuf,
    /// Parsed `authorized_keys` entries. Empty when public key login is off.
    pub(super) authorized_keys: Arc<Vec<PublicKey>>,
    pub(super) events: SshEventSink,
    pub(super) transfers: Arc<Mutex<Vec<TransferSnapshot>>>,
    pub(super) generation: u64,
    /// Broadcasts listener shutdown to the accept loop and every session.
    pub(super) shutdown: watch::Sender<bool>,
}

impl SshContext {
    pub(super) fn send(&self, event: NetworkToolEvent) {
        self.events.send(event);
    }

    /// Report a listener-level failure for this generation.
    pub(super) fn send_failed(&self, message: String) {
        self.events.send(NetworkToolEvent::Failed {
            kind: NetworkToolKind::Ssh,
            generation: self.generation,
            message,
        });
    }
}

/// A non-blocking publisher for lifecycle events.
///
/// The desktop side is a bounded `SyncSender`; a blocking send from an async
/// worker would stall a runtime thread when the UI is momentarily busy. The sink
/// therefore queues without bound and a single forwarding thread performs the
/// blocking write.
#[derive(Clone)]
pub(super) struct SshEventSink {
    sender: std::sync::mpsc::Sender<NetworkToolEvent>,
}

impl SshEventSink {
    pub(super) fn new(target: SyncSender<NetworkToolEvent>) -> io::Result<Self> {
        let (sender, receiver) = std::sync::mpsc::channel::<NetworkToolEvent>();
        std::thread::Builder::new()
            .name("nyaterm-networktools-ssh-events".to_string())
            .spawn(move || {
                for event in receiver {
                    // A closed desktop channel ends forwarding; the queue keeps
                    // draining below so producers never block.
                    if target.send(event).is_err() {
                        continue;
                    }
                }
            })?;
        Ok(Self { sender })
    }

    pub(super) fn send(&self, event: NetworkToolEvent) {
        let _ = self.sender.send(event);
    }
}

/// Resolve the device-local host key path when the settings leave it blank.
pub(super) fn default_host_key_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("nyaterm")
        .join("networktools")
        .join(DEFAULT_HOST_KEY_FILE)
}

/// Load the listener's host key, generating an Ed25519 key on first use.
///
/// The private key never leaves this function except as an in-memory value for
/// the protocol configuration; only the OpenSSH text form is written to disk.
pub(super) fn load_or_create_host_key(path: &Path) -> io::Result<PrivateKey> {
    match fs::read_to_string(path) {
        Ok(contents) => return parse_host_key(&contents),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
    let openssh = key
        .to_openssh(ssh_key::LineEnding::LF)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
    if write_private_key(path, openssh.as_bytes())? {
        return Ok(key);
    }
    // Another process won the race: use the key it just wrote.
    let contents = fs::read_to_string(path)?;
    parse_host_key(&contents)
}

fn parse_host_key(contents: &str) -> io::Result<PrivateKey> {
    PrivateKey::from_openssh(contents)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))
}

fn write_private_key(path: &Path, bytes: &[u8]) -> io::Result<bool> {
    use std::io::Write as _;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    match options.open(path) {
        Ok(mut file) => {
            file.write_all(bytes)?;
            file.sync_all()?;
            Ok(true)
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(error),
    }
}

/// Render the host key fingerprint for the status UI.
pub(super) fn fingerprint(key: &PrivateKey) -> String {
    key.fingerprint(HashAlg::Sha256).to_string()
}

/// Read the configured `authorized_keys` file.
///
/// Blank lines, comments and lines with options are skipped; an unreadable file
/// is treated as "no keys" so a typo cannot silently widen access.
pub(super) fn load_authorized_keys(path: &str) -> Vec<PublicKey> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let Ok(contents) = fs::read_to_string(trimmed) else {
        return Vec::new();
    };
    let mut keys = Vec::new();
    for line in contents.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Ok(key) = PublicKey::from_openssh(line) {
            keys.push(key);
        }
    }
    keys
}
