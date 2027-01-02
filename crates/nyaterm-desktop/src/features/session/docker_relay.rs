use nyaterm_remote_ops::{
    docker::relay::{ApiProxy, Coordinator, Network},
    host::HostTarget,
};
use nyaterm_transport::session_notice::DockerRelayStatus as Status;
use std::{
    collections::HashSet,
    sync::{Arc, Mutex, Weak},
    time::Duration,
};
use tokio::sync::watch;

// A watch receiver can miss an entire off/on cycle. Comparing the revision
// also permanently retires the old coordinator in that case.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Activation {
    enabled: bool,
    generation: u64,
}

type Signal = Weak<watch::Sender<Activation>>;

impl Activation {
    fn current(self, signal: &Signal) -> bool {
        signal.upgrade().is_some_and(|tx| *tx.borrow() == self)
    }
}

#[derive(Default)]
pub(in crate::features) struct RelayPolicy(Mutex<State>);

#[derive(Default)]
struct State {
    settings: Settings,
    allowed: Option<HashSet<String>>,
    sessions: Vec<(String, bool, Signal)>,
}

impl State {
    fn reconcile(&mut self) {
        self.sessions.retain(|(id, initial, weak)| {
            let Some(tx) = weak.upgrade() else {
                return false;
            };
            let enabled = self.settings.enabled
                && self
                    .allowed
                    .as_ref()
                    .map_or(*initial, |ids| ids.contains(id));
            tx.send_if_modified(|current| {
                if current.enabled == enabled {
                    return false;
                }
                current.enabled = enabled;
                current.generation += 1;
                true
            });
            true
        });
    }

    fn subscribe(&mut self, id: &str, opted_in: bool) -> Arc<watch::Sender<Activation>> {
        let tx = Arc::new(watch::Sender::new(Activation::default()));
        self.sessions
            .push((id.to_owned(), opted_in, Arc::downgrade(&tx)));
        self.reconcile();
        tx
    }
}

impl RelayPolicy {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub(in crate::features) fn enabled_for(&self, id: &str, initial: bool) -> bool {
        let state = self.state();
        state.settings.enabled
            && state
                .allowed
                .as_ref()
                .map_or(initial, |ids| ids.contains(id))
    }

    pub(in crate::features) fn publish(&self, settings: Settings) {
        let mut state = self.state();
        state.settings = settings;
        state.reconcile();
    }

    pub(in crate::features) fn refresh_servers(
        &self,
        connections: &[nyaterm_core::SavedConnection],
    ) {
        let allowed = connections
            .iter()
            .filter(|entry| {
                matches!(entry.config, nyaterm_core::ConnectionType::Ssh { .. })
                    && entry.extensions.docker_relay_enabled()
            })
            .map(|entry| entry.id.clone())
            .collect();
        let mut state = self.state();
        state.allowed = Some(allowed);
        state.reconcile();
    }

    pub(in crate::features) fn attach(
        self: &Arc<Self>,
        id: &str,
        opted_in: bool,
        config: nyaterm_transport::SshSessionConfig,
        ssh: Option<nyaterm_transport::SshMultiplexHandle>,
    ) -> anyhow::Result<Option<nyaterm_transport::DockerShellEndpoint>> {
        // The PTY caller already checks shell integration. An exec channel has no shell hooks.
        if config.profile != nyaterm_transport::SshSessionProfile::Standard {
            return Ok(None);
        }
        let tx = self.state().subscribe(id, opted_in);
        let Some(ssh) = ssh else {
            anyhow::ensure!(!tx.borrow().enabled, "missing SSH multiplex handle");
            return Ok(None);
        };
        let runtime = ssh.runtime_handle();
        let target = HostTarget::Ssh {
            config,
            multiplex: Some(ssh),
        };
        Ok(Some(self.spawn_route(
            &runtime,
            tx,
            ShellRoute::new(target),
        )))
    }

    fn spawn_route(
        self: &Arc<Self>,
        runtime: &tokio::runtime::Handle,
        tx: Arc<watch::Sender<Activation>>,
        control: ShellRoute,
    ) -> nyaterm_transport::DockerShellEndpoint {
        let mut changes = tx.subscribe();
        let initially_enabled = changes.borrow().enabled;
        if initially_enabled {
            changes.mark_changed();
        }
        let (status_tx, status) = watch::channel(if initially_enabled {
            Status::Starting
        } else {
            Status::Off
        });
        let control = Arc::new(control);
        let route = format!("{}/route", control.dir);
        let policy = self.clone();
        let weak = Arc::downgrade(&tx);
        runtime.spawn(async move {
            let mut current: Option<ApiProxy> = None;
            let mut draining = tokio::task::JoinSet::new();
            loop {
                tokio::select! {
                    _ = draining.join_next(), if !draining.is_empty() => continue,
                    changed = changes.changed() => if changed.is_err() { break; },
                }
                let activation = *changes.borrow_and_update();
                if let Some(proxy) = current.take() {
                    draining.spawn(proxy.drain());
                }
                let route = control.clone();
                let live = policy.clone();
                let signal = weak.clone();
                let updates = status_tx.clone();
                status_tx.send_replace(if activation.enabled {
                    Status::Starting
                } else {
                    Status::Stopping
                });
                // Serialize remote writes, even when a new toggle arrives during setup.
                let update = tokio::task::spawn_blocking(move || {
                    if activation.enabled {
                        route.write("pending").map_err(|_| Status::RouteFailed)?;
                        if !activation.current(&signal) {
                            return Ok(None);
                        }
                        updates.send_replace(Status::Pending);
                        route.start(&live, &signal, activation).map(Some)
                    } else {
                        route.write("off").map_err(|_| Status::StopFailed)?;
                        Ok(None)
                    }
                })
                .await;
                if !activation.current(&weak) {
                    if let Ok(Ok(Some(proxy))) = update {
                        draining.spawn(proxy.drain());
                    }
                    continue;
                }
                let status = match update {
                    Ok(Ok(proxy)) => {
                        current = proxy;
                        if current.is_some() {
                            Status::Ready
                        } else {
                            Status::Off
                        }
                    }
                    Ok(Err(reason)) => reason,
                    Err(_) if activation.enabled => Status::RouteFailed,
                    Err(_) => Status::StopFailed,
                };
                status_tx.send_replace(status);
            }
            drop(current);
            tokio::task::spawn_blocking(move || drop(control));
        });
        nyaterm_transport::DockerShellEndpoint {
            route,
            initially_enabled,
            status,
            lease: tx,
        }
    }
}

// The shell reads data only. Rename within a private directory keeps a pull
// from observing a partially written socket/context pair.
struct ShellRoute {
    target: HostTarget,
    dir: String,
    initialized: std::sync::OnceLock<()>,
}

impl ShellRoute {
    fn new(target: HostTarget) -> Self {
        Self {
            target,
            dir: format!("/tmp/nyaterm-route-{}", uuid::Uuid::new_v4().simple()),
            initialized: Default::default(),
        }
    }

    fn write(&self, value: &str) -> anyhow::Result<()> {
        let dir = &self.dir;
        // The session worker serializes transitions. An unused shell never
        // runs SSH exec for the relay or creates anything on the host.
        if self.initialized.get().is_none() {
            let result = self.target.run_raw(
                format!("umask 077 && mkdir -m 700 -- {dir} && echo pending > {dir}/next && mv -f -- {dir}/next {dir}/route"),
                None,
                Duration::from_secs(10),
            )?;
            anyhow::ensure!(
                result.exit_status == Some(0),
                "cannot initialize Docker Relay route"
            );
            let _ = self.initialized.set(());
            if value == "pending" {
                return Ok(());
            }
        }
        let result = self.target.run_raw(format!(
            r#"test ! -L {dir} && test "$(stat -c %u {dir})" = "$(id -u)" && umask 077 && echo '{value}' > {dir}/next && mv -f -- {dir}/next {dir}/route"#
        ), None, Duration::from_secs(10))?;
        anyhow::ensure!(
            result.exit_status == Some(0),
            "cannot update Docker Relay route"
        );
        Ok(())
    }

    fn start(
        &self,
        policy: &Policy,
        signal: &Signal,
        activation: Activation,
    ) -> Result<ApiProxy, Status> {
        let approved = policy.state().settings.approved_registries.clone();
        let live = policy.clone();
        let gate = signal.clone();
        let coordinator = Coordinator::discover(&self.target, Network::Direct)
            .map_err(|_| Status::ContextFailed)?
            .with_approved_registries(approved)
            .with_egress(move || {
                let state = live.state();
                activation.current(&gate).then(|| network(&state.settings))
            });
        if !activation.current(signal) {
            return Err(Status::RouteFailed);
        }
        let proxy = ApiProxy::start(self.target.clone(), Arc::new(coordinator)).map_err(|err| {
            if err.is::<nyaterm_remote_ops::docker::relay::ForwardFailed>() {
                Status::ForwardFailed
            } else {
                Status::SocketFailed
            }
        })?;
        if !activation.current(signal) {
            return Err(Status::RouteFailed);
        }
        if ![proxy.path(), proxy.engine()].iter().all(|s| {
            s.starts_with('/')
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"/._-".contains(&c))
        }) {
            return Err(Status::SocketFailed);
        }
        self.write(&format!("{} {}", proxy.path(), proxy.engine()))
            .map_err(|_| Status::RouteFailed)?;
        Ok(proxy)
    }
}

impl Drop for ShellRoute {
    fn drop(&mut self) {
        if self.initialized.get().is_none() {
            return;
        }
        let dir = &self.dir;
        let _ = self.target.run_raw(format!(
            r#"test ! -L {dir} && test "$(stat -c %u {dir})" = "$(id -u)" && rm -f -- {dir}/route {dir}/next && rmdir -- {dir}"#
        ), None, Duration::from_secs(10));
    }
}

type Settings = nyaterm_core::models::settings::DockerRelaySettings;
pub(in crate::features) type Policy = Arc<RelayPolicy>;

fn network(settings: &Settings) -> Network {
    if settings.proxy.trim().is_empty() {
        Network::Direct
    } else {
        Network::Proxy(settings.proxy.trim().to_owned().into())
    }
}

#[cfg(test)]
mod tests {
    use super::{Network, Settings, network};

    #[test]
    fn existing_shells_follow_both_switches_and_release_closed_sessions() {
        let mut state = super::State::default();
        let a = state.subscribe("a", false);
        let second = state.subscribe("a", false);
        let b = state.subscribe("b", true);
        assert!(!a.borrow().enabled && !b.borrow().enabled);
        state.settings.enabled = true;
        state.reconcile();
        assert!(!a.borrow().enabled && b.borrow().enabled);
        state.allowed = Some(["a".into(), "b".into()].into());
        state.reconcile();
        assert!(a.borrow().enabled && second.borrow().enabled && b.borrow().enabled);
        state.allowed.as_mut().unwrap().remove("a");
        state.reconcile();
        assert!(!a.borrow().enabled && !second.borrow().enabled && b.borrow().enabled);
        drop(second);
        state.settings.enabled = false;
        state.reconcile();
        assert!(!b.borrow().enabled);
        assert_eq!(state.sessions.len(), 2);
        state.settings.enabled = true;
        state.reconcile();
        assert!(!a.borrow().enabled && b.borrow().enabled);
    }

    #[test]
    fn docker_relay_old_activation_stays_retired_even_if_watch_coalesces_toggles() {
        let mut state = super::State::default();
        state.settings.enabled = true;
        let tx = state.subscribe("a", true);
        let weak = std::sync::Arc::downgrade(&tx);
        let first = *tx.borrow();
        assert!(first.current(&weak));
        for enabled in [false, true] {
            state.settings.enabled = enabled;
            state.reconcile();
            assert!(!first.current(&weak));
        }
        let latest = *tx.borrow();
        assert!(latest.current(&weak));
        drop(tx);
        assert!(!latest.current(&weak));
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "current_thread")]
    async fn docker_relay_shell_returns_before_route_io_and_reports_failures() {
        use super::{HostTarget, Policy, Settings, ShellRoute, Status};
        use std::time::Duration;

        let policy = Policy::default();
        let runtime = tokio::runtime::Handle::current();
        for missing_parent in [false, true] {
            policy.publish(Settings {
                enabled: true,
                ..Default::default()
            });
            let tx = policy.state().subscribe("a", true);
            let mut control = ShellRoute::new(HostTarget::Local);
            if missing_parent {
                control.dir.push_str("/missing");
            }
            let mut endpoint = policy.spawn_route(&runtime, tx, control);
            // The single-thread runtime cannot poll the worker until we yield.
            assert_eq!(*endpoint.status.borrow(), Status::Starting);
            assert!(!std::path::Path::new(&endpoint.route).exists());
            tokio::time::timeout(Duration::from_secs(10), async {
                // Local is deliberately unsupported by the SSH coordinator.
                let failed = if missing_parent {
                    Status::RouteFailed
                } else {
                    Status::ContextFailed
                };
                endpoint.status.wait_for(|s| *s == failed).await.unwrap();
                if !missing_parent {
                    assert_eq!(
                        std::fs::read_to_string(&endpoint.route).unwrap(),
                        "pending\n"
                    );
                }
                policy.publish(Settings::default());
                let stopped = if missing_parent {
                    Status::StopFailed
                } else {
                    Status::Off
                };
                endpoint.status.wait_for(|s| *s == stopped).await.unwrap();
                if !missing_parent {
                    assert_eq!(std::fs::read_to_string(&endpoint.route).unwrap(), "off\n");
                }
                drop(endpoint.lease);
                while endpoint.status.changed().await.is_ok() {}
                while std::path::Path::new(&endpoint.route).exists() {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .unwrap();
        }
    }

    #[test]
    fn unavailable_transport_blocks_only_opted_in_shells() {
        let policy = super::Policy::default();
        policy.publish(Settings {
            enabled: true,
            ..Settings::default()
        });
        let config = nyaterm_transport::SshSessionConfig::default();
        assert!(
            policy
                .attach("a", false, config.clone(), None)
                .unwrap()
                .is_none()
        );
        assert!(policy.attach("b", true, config, None).is_err());
    }

    #[test]
    fn proxy_settings_select_local_egress() {
        let mut settings = Settings::default();
        assert!(matches!(network(&settings), Network::Direct));
        settings.proxy = "socks5://127.0.0.1:1080".into();
        let original = network(&settings);
        settings.proxy = Default::default();
        assert!(matches!(original, Network::Proxy(_)));
        assert!(matches!(network(&settings), Network::Direct));
    }
}
