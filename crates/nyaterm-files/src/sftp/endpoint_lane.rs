//! One SFTP channel at a time per remote endpoint.
//!
//! Cheap network devices accept very few simultaneous SFTP sessions; some
//! accept a single one and drop whichever connection loses the race. Every file
//! feature used to keep its own idle channel alive, so an SSH tab that had
//! listed one directory and a separate SFTP connection to the same device
//! fought over that single slot. This lane allows one channel per endpoint at a
//! time and parks it between operations, so the second consumer picks up the
//! first consumer's channel instead of asking the server for another subsystem.
//!
//! Three rules keep a parked channel from becoming a hazard of its own:
//! a request that finds the endpoint busy waits briefly instead of opening a
//! parallel subsystem; a channel that is the only reason its SSH connection
//! stays up is never closed while idle; and a channel whose owning service is
//! gone is dropped rather than handed out, which is the only way to tell on a
//! companion connection that has no multiplex handle to watch.

use super::{OpenSftpSession, force_close_sftp_session};
use nyaterm_core::diagnostics::log_redacted_id;
use nyaterm_transport::{SshMultiplexHandle, SshSessionConfig};
use std::collections::HashMap;
use std::sync::{
    Arc, Mutex as StdMutex, OnceLock, Weak,
    atomic::{AtomicU64, Ordering},
};
use std::time::Duration;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// Retained channels are short-lived on purpose: an idle channel occupies the
/// device's SFTP slot, and a slow user may return long after using it. A
/// channel belonging to an SFTP-only connection is the exception and is kept.
const IDLE_LIFETIME: Duration = Duration::from_secs(10);
const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);
/// How long a second consumer waits for the endpoint's slot before opening a
/// channel of its own.
///
/// Two overlapping subsystems are what a constrained device reacts badly to, and
/// ordinary operations finish well inside this window, so waiting absorbs the
/// contention. Only a genuinely long operation pushes a request past it.
const SLOT_WAIT: Duration = Duration::from_secs(2);

/// What a request does when its endpoint already has a channel.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SlotIntent {
    /// Wait for the endpoint's channel, because two overlapping SFTP sessions
    /// are the conflict this lane exists to prevent.
    Unique,
    /// Take the endpoint's channel when it is free, but never wait: a transfer
    /// pool or a copy between two directories of one host needs its own channel
    /// while another one is in use.
    Parallel,
}

/// Identity of the remote peer a channel is bound to.
///
/// Only the values that make the server treat two connections as the same
/// session participate. Credentials are deliberately excluded: an already
/// authenticated channel is reusable by any local consumer of that peer.
/// The known-hosts alias is excluded too, because two saved connections to one
/// device routinely carry different names while still being the same peer, and
/// the alias only affects how the *first* consumer authenticated it.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct EndpointKey {
    value: String,
    /// Tests run in parallel inside one process, so a key only takes part in
    /// retention when the test armed it explicitly. Production keys always do.
    #[cfg(test)]
    armed: bool,
}

impl EndpointKey {
    pub(super) fn log_id(&self) -> String {
        log_redacted_id("sftp_endpoint", &self.value)
    }

    pub(super) fn from_config(config: &SshSessionConfig) -> Self {
        let mut value = format!("{}@{}:{}", config.username, config.host, config.port);
        let mut hop = config.proxy_jump.as_deref();
        while let Some(jump) = hop {
            value.push_str(&format!("<-{}@{}:{}", jump.username, jump.host, jump.port));
            hop = jump.proxy_jump.as_deref();
        }
        if let Some(proxy) = &config.proxy {
            value.push_str(&format!(
                "|proxy:{}:{}:{}:{}:{}",
                proxy.protocol,
                proxy.host,
                proxy.port,
                proxy.command.as_deref().unwrap_or_default(),
                proxy.username.as_deref().unwrap_or_default()
            ));
        }
        Self::build(value)
    }

    #[cfg(test)]
    pub(super) fn for_test(name: &str) -> Self {
        Self {
            value: format!("test:{name}"),
            armed: true,
        }
    }

    #[cfg(test)]
    fn build(value: String) -> Self {
        Self {
            value,
            armed: false,
        }
    }

    #[cfg(not(test))]
    fn build(value: String) -> Self {
        Self { value }
    }

    #[cfg(test)]
    fn participates(&self) -> bool {
        self.armed
    }

    #[cfg(not(test))]
    fn participates(&self) -> bool {
        true
    }
}

impl std::fmt::Debug for EndpointKey {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("EndpointKey")
    }
}

/// Identity of the service that owns a parked channel.
///
/// A companion connection exposes no multiplex handle to watch, so liveness has
/// to come from the service itself: the weak token dies with the last clone, and
/// the id lets that service sweep its own entries on the way out.
#[derive(Clone)]
pub(super) struct LaneOwner {
    id: u64,
    alive: Weak<()>,
}

impl LaneOwner {
    pub(super) fn new(id: u64, alive: Weak<()>) -> Self {
        Self { id, alive }
    }

    pub(super) fn id(&self) -> u64 {
        self.id
    }

    fn is_gone(&self) -> bool {
        self.alive.strong_count() == 0
    }
}

struct Idle {
    id: u64,
    session: Option<OpenSftpSession>,
}

impl Idle {
    /// Whether this parked channel belongs to the service named by `owner_id`.
    fn owner_id(&self) -> Option<u64> {
        self.session
            .as_ref()
            .and_then(|session| session.owner.as_ref())
            .map(LaneOwner::id)
    }

    /// Whether the channel can no longer be handed out: its connection is gone,
    /// or the service that parked it is.
    fn is_unusable(&self) -> bool {
        let session = self.session.as_ref();
        let owner_gone = session
            .and_then(|session| session.owner.as_ref())
            .is_some_and(LaneOwner::is_gone);
        let connection_gone = session
            .and_then(|session| session.lane_handle.as_ref())
            .is_some_and(SshMultiplexHandle::is_closed);
        owner_gone || connection_gone
    }
}

struct Lane {
    idle: StdMutex<Vec<Idle>>,
    sequence: AtomicU64,
    /// One consumer at a time per endpoint: a constrained server counts
    /// *channels*, so two browsers that overlap must queue instead of each
    /// asking for their own subsystem.
    slot: Arc<Semaphore>,
}

/// Exclusive use of an endpoint's SFTP slot, plus the channel it may already own.
pub(super) struct Slot {
    /// Set only while the slot is held; a channel opened without it stays out
    /// of the lane so it can never become a second retained channel.
    key: Option<EndpointKey>,
    permit: Option<Arc<OwnedSemaphorePermit>>,
    idle: Option<OpenSftpSession>,
}

impl Slot {
    /// The endpoint this slot was granted for, or `None` when it was not.
    pub(super) fn key(&self) -> Option<EndpointKey> {
        self.key.clone()
    }

    /// The endpoint's retained channel, when this slot already holds one.
    pub(super) fn take_channel(&mut self) -> Option<OpenSftpSession> {
        self.idle.take()
    }

    /// Hand the slot to a freshly opened channel so it can be retained later.
    pub(super) fn permit(&self) -> Option<Arc<OwnedSemaphorePermit>> {
        self.permit.clone()
    }
}

fn lanes() -> &'static StdMutex<HashMap<EndpointKey, Arc<Lane>>> {
    static LANES: OnceLock<StdMutex<HashMap<EndpointKey, Arc<Lane>>>> = OnceLock::new();
    LANES.get_or_init(|| StdMutex::new(HashMap::new()))
}

fn lane_for(key: &EndpointKey) -> Arc<Lane> {
    let mut lanes = lanes()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    Arc::clone(lanes.entry(key.clone()).or_insert_with(|| {
        Arc::new(Lane {
            idle: StdMutex::new(Vec::new()),
            sequence: AtomicU64::new(0),
            slot: Arc::new(Semaphore::new(1)),
        })
    }))
}

/// Take the endpoint's only SFTP slot, returning its retained channel when a
/// previous consumer left one behind.
pub(super) async fn acquire(candidate: Option<&EndpointKey>, intent: SlotIntent) -> Slot {
    let unowned = || Slot {
        key: None,
        permit: None,
        idle: None,
    };
    let Some(key) = candidate.filter(|key| key.participates()) else {
        return unowned();
    };
    let lane = lane_for(key);
    let permit = match lane.slot.clone().try_acquire_owned() {
        Ok(permit) => permit,
        Err(_) => match intent {
            SlotIntent::Parallel => {
                tracing::warn!(
                    stage = "sftp_lane_parallel",
                    endpoint_id = %key.log_id(),
                    "opening a second SFTP channel on an endpoint that already has one"
                );
                return unowned();
            }
            SlotIntent::Unique => {
                match tokio::time::timeout(SLOT_WAIT, lane.slot.clone().acquire_owned()).await {
                    Ok(Ok(permit)) => permit,
                    _ => {
                        tracing::warn!(
                            stage = "sftp_lane_contended",
                            endpoint_id = %key.log_id(),
                            "the endpoint's channel stayed busy; opening a private SFTP channel"
                        );
                        return unowned();
                    }
                }
            }
        },
    };
    Slot {
        key: Some(key.clone()),
        permit: Some(Arc::new(permit)),
        idle: take_idle(&lane),
    }
}

/// Take the endpoint's idle channel when it is still tied to a live connection.
fn take_idle(lane: &Lane) -> Option<OpenSftpSession> {
    let idle = lane
        .idle
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .pop()?;
    let stale = idle.is_unusable();
    let session = idle.session?;
    if stale {
        // The channel or the service behind it is gone, so it is unusable:
        // release the slot and let the caller open a fresh channel.
        close_detached(session);
        return None;
    }
    Some(session)
}

/// Hand a finished channel back to its endpoint lane, closing whatever it
/// replaces so the device never sees two idle channels from one peer.
///
/// Returns the session unchanged when it is not eligible for retention, so the
/// caller can close it exactly as it would have before.
pub(super) fn retain(mut session: OpenSftpSession) -> Option<OpenSftpSession> {
    let Some(key) = session.lane.clone() else {
        return Some(session);
    };
    if !key.participates() {
        return Some(session);
    }
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        // No runtime to drive the close: drop the channel instead of leaking a
        // session that nothing can expire.
        close_detached(session);
        return None;
    };
    let lane = lane_for(&key);
    for entry in take_stale(&lane) {
        close_on_runtime(runtime.clone(), entry, "stale");
    }
    let id = lane.sequence.fetch_add(1, Ordering::Relaxed);
    let keeps_connection = session.keeps_connection;
    let released = session.lane_permit.take();
    let replaced = {
        let mut idle = lane
            .idle
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let replaced = std::mem::take(&mut *idle);
        // One idle channel per endpoint: this is the slot a constrained device
        // allows, and a second idle channel would recreate the conflict.
        idle.push(Idle {
            id,
            session: Some(session),
        });
        replaced
    };
    for entry in replaced {
        close_on_runtime(runtime.clone(), entry, "replaced");
    }
    // Released only after the channel is parked, so whoever wakes up finds the
    // retained channel instead of opening a second one.
    drop(released);
    if keeps_connection {
        // The channel is the whole reason its connection stays up: closing it
        // once idle would look like a dropped session on the device. It is
        // dropped when its connection or its service ends instead.
        tracing::debug!(
            stage = "sftp_lane_keep",
            endpoint_id = %key.log_id(),
            "keeping the channel that holds its connection open"
        );
        return None;
    }
    let lane = Arc::downgrade(&lane);
    runtime.spawn(async move {
        tokio::time::sleep(IDLE_LIFETIME).await;
        let Some(lane) = lane.upgrade() else {
            return;
        };
        let expired = {
            let mut idle = lane
                .idle
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            idle.iter()
                .position(|entry| entry.id == id)
                .map(|index| idle.swap_remove(index))
        };
        if let Some(entry) = expired
            && let Some(session) = entry.session
        {
            let _ = tokio::time::timeout(CLOSE_TIMEOUT, force_close_sftp_session(session)).await;
        }
    });
    None
}

/// Take every parked channel whose connection or owning service is gone.
fn take_stale(lane: &Lane) -> Vec<Idle> {
    let mut idle = lane
        .idle
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut stale = Vec::new();
    let mut index = 0;
    while index < idle.len() {
        if idle[index].is_unusable() {
            stale.push(idle.swap_remove(index));
        } else {
            index += 1;
        }
    }
    stale
}

/// Close every parked channel left behind by the service named `owner_id`.
///
/// A companion connection exposes nothing that would report the channel as dead
/// once its service is gone, so the service closes its own entries on the way
/// out instead of holding the connection open until a later visit.
pub(super) fn sweep_owner(owner_id: u64) {
    let lanes: Vec<Arc<Lane>> = lanes()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .values()
        .map(Arc::clone)
        .collect();
    let mut swept = Vec::new();
    for lane in lanes {
        let mut idle = lane
            .idle
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut kept = Vec::with_capacity(idle.len());
        for entry in std::mem::take(&mut *idle) {
            if entry.owner_id() == Some(owner_id) {
                swept.push(entry);
            } else {
                kept.push(entry);
            }
        }
        *idle = kept;
    }
    for entry in swept {
        if let Some(session) = entry.session {
            close_detached(session);
        }
    }
}

fn close_on_runtime(runtime: tokio::runtime::Handle, entry: Idle, reason: &'static str) {
    let Some(session) = entry.session else {
        return;
    };
    runtime.spawn(async move {
        tracing::debug!(
            stage = "sftp_lane_evict",
            category = reason,
            "dropping a retained SFTP channel"
        );
        let _ = tokio::time::timeout(CLOSE_TIMEOUT, force_close_sftp_session(session)).await;
    });
}

pub(super) fn close_detached(session: OpenSftpSession) {
    match tokio::runtime::Handle::try_current() {
        Ok(runtime) => {
            runtime.spawn(async move {
                let _ =
                    tokio::time::timeout(CLOSE_TIMEOUT, force_close_sftp_session(session)).await;
            });
        }
        Err(_) => {
            // Last resort: the channel is dropped without a CLOSE packet, which
            // the server resolves when the connection goes away.
            drop(session);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::EndpointKey;
    use nyaterm_transport::SshSessionConfig;

    fn config() -> SshSessionConfig {
        SshSessionConfig {
            name: "10.226-H3C-10506X-G".into(),
            host: "10.226.0.9".into(),
            port: 22,
            host_key_alias: Some("10.226-H3C-10506X-G".into()),
            username: "admin".into(),
            ..SshSessionConfig::default()
        }
    }

    /// A duplicated connection reaches the same device under a different local
    /// label, and that must not split the endpoint's single SFTP slot.
    #[test]
    fn the_local_alias_does_not_split_an_endpoint() {
        let mut duplicate = config();
        duplicate.name = "10.226-H3C-10506X-G (copy)".into();
        duplicate.host_key_alias = Some("10.226-H3C-10506X-G (copy)".into());
        assert_eq!(
            EndpointKey::from_config(&config()),
            EndpointKey::from_config(&duplicate)
        );
    }

    /// Anything that changes which server session the channel belongs to does
    /// split the endpoint, so a channel never crosses to a different peer.
    #[test]
    fn the_peer_and_its_route_identify_an_endpoint() {
        let base = EndpointKey::from_config(&config());

        let mut other_user = config();
        other_user.username = "operator".into();
        let mut other_port = config();
        other_port.port = 2222;
        let mut other_host = config();
        other_host.host = "10.226.0.10".into();
        let mut routed = config();
        routed.proxy_jump = Some(Box::new(SshSessionConfig {
            host: "192.0.2.10".into(),
            username: "jump".into(),
            ..SshSessionConfig::default()
        }));

        assert_eq!(base, EndpointKey::from_config(&config()));
        assert_ne!(base, EndpointKey::from_config(&other_user));
        assert_ne!(base, EndpointKey::from_config(&other_port));
        assert_ne!(base, EndpointKey::from_config(&other_host));
        assert_ne!(base, EndpointKey::from_config(&routed));
    }

    #[test]
    fn log_id_hashes_endpoint_without_exposing_host_user_or_route() {
        let mut routed = config();
        routed.proxy_jump = Some(Box::new(SshSessionConfig {
            host: "bastion.internal.example".into(),
            username: "jumpuser".into(),
            ..SshSessionConfig::default()
        }));

        let first = EndpointKey::from_config(&routed).log_id();
        let second = EndpointKey::from_config(&routed).log_id();
        let other = EndpointKey::from_config(&config()).log_id();

        assert_eq!(first, second);
        assert_ne!(first, other);
        assert_eq!(first.len(), 12);
        assert!(!first.contains("10.226.0.9"));
        assert!(!first.contains("admin"));
        assert!(!first.contains("bastion"));
        assert!(!first.contains("jumpuser"));
    }
}
