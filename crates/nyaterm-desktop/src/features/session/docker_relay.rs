use nyaterm_remote_ops::{
    docker::relay::{ApiProxy, Coordinator, Network},
    host::HostTarget,
};
use std::{
    collections::HashSet,
    sync::{Arc, Mutex, Weak},
    time::Duration,
};
use tokio::sync::watch;

#[derive(Default)]
pub(in crate::features) struct RelayPolicy(Mutex<State>);

#[derive(Default)]
struct State {
    settings: Settings,
    allowed: Option<HashSet<String>>,
    sessions: Vec<(String, bool, Weak<watch::Sender<bool>>)>,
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
                let changed = *current != enabled;
                *current = enabled;
                changed
            });
            true
        });
    }

    fn subscribe(&mut self, id: &str, opted_in: bool) -> Arc<watch::Sender<bool>> {
        let tx = Arc::new(watch::Sender::new(false));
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
            anyhow::ensure!(!*tx.borrow(), "missing SSH multiplex handle");
            return Ok(None);
        };
        let runtime = ssh.runtime_handle();
        let target = HostTarget::Ssh {
            config,
            multiplex: Some(ssh),
        };
        let mut changes = tx.subscribe();
        let enabled = *changes.borrow_and_update();
        let control = Arc::new(ShellRoute::create(target, enabled)?);
        let route = format!("{}/route", control.dir);
        let policy = self.clone();
        let weak = Arc::downgrade(&tx);
        // Preserve ready-on-first-prompt behavior for connections already opted in.
        let initial = if enabled {
            match control.start(&policy, &weak) {
                Ok(proxy) => Some(proxy),
                Err(_) => {
                    tracing::warn!("Docker Relay startup failed, blocking managed pulls");
                    None
                }
            }
        } else {
            None
        };
        runtime.spawn(async move {
            let mut current = initial;
            let mut draining = tokio::task::JoinSet::new();
            loop {
                tokio::select! {
                    _ = draining.join_next(), if !draining.is_empty() => continue,
                    changed = changes.changed() => if changed.is_err() { break; },
                }
                let enabled = *changes.borrow_and_update();
                if let Some(proxy) = current.take() {
                    draining.spawn(proxy.drain());
                }
                let route = control.clone();
                let live = policy.clone();
                let signal = weak.clone();
                let update = tokio::task::spawn_blocking(move || {
                    if enabled {
                        route.write("pending")?;
                        route.start(&live, &signal).map(Some)
                    } else {
                        route.write("off")?;
                        Ok(None)
                    }
                })
                .await;
                match update {
                    Ok(Ok(proxy)) => current = proxy,
                    _ => tracing::warn!("Docker Relay shell switch failed"),
                }
            }
            drop(current);
            tokio::task::spawn_blocking(move || drop(control));
        });
        Ok(Some(nyaterm_transport::DockerShellEndpoint {
            route,
            lease: tx,
        }))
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
    fn create(target: HostTarget, enabled: bool) -> anyhow::Result<Self> {
        let dir = format!("/tmp/nyaterm-route-{}", uuid::Uuid::new_v4().simple());
        let control = Self {
            target,
            dir,
            initialized: Default::default(),
        };
        if enabled {
            control.write("pending")?;
        }
        Ok(control)
    }

    fn write(&self, value: &str) -> anyhow::Result<()> {
        let dir = &self.dir;
        // The session worker serializes transitions. An unused shell never
        // runs SSH exec for the relay or creates anything on the host.
        if self.initialized.get().is_none() {
            let result = self.target.run_raw(
                format!("umask 077 && mkdir -m 700 -- {dir} && echo pending > {dir}/route"),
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
        signal: &Weak<watch::Sender<bool>>,
    ) -> anyhow::Result<ApiProxy> {
        let approved = policy.state().settings.approved_registries.clone();
        let live = policy.clone();
        let gate = signal.clone();
        let coordinator = Coordinator::discover(&self.target, Network::Direct)?
            .with_approved_registries(approved)
            .with_egress(move || {
                let state = live.state();
                let tx = gate.upgrade()?;
                (*tx.borrow()).then(|| network(&state.settings))
            });
        let proxy = ApiProxy::start(self.target.clone(), Arc::new(coordinator))?;
        anyhow::ensure!(
            signal.upgrade().is_some_and(|tx| *tx.borrow()),
            "relay disabled"
        );
        anyhow::ensure!(
            [proxy.path(), proxy.engine()]
                .iter()
                .all(|s| s.starts_with('/')
                    && s.bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"/._-".contains(&c))),
            "unsupported Docker socket"
        );
        self.write(&format!("{} {}", proxy.path(), proxy.engine()))?;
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
        assert!(!*a.borrow() && !*b.borrow());
        state.settings.enabled = true;
        state.reconcile();
        assert!(!*a.borrow() && *b.borrow());
        state.allowed = Some(["a".into(), "b".into()].into());
        state.reconcile();
        assert!(*a.borrow() && *second.borrow() && *b.borrow());
        state.allowed.as_mut().unwrap().remove("a");
        state.reconcile();
        assert!(!*a.borrow() && !*second.borrow() && *b.borrow());
        drop(second);
        state.settings.enabled = false;
        state.reconcile();
        assert!(!*b.borrow());
        assert_eq!(state.sessions.len(), 2);
        state.settings.enabled = true;
        state.reconcile();
        assert!(!*a.borrow() && *b.borrow());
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
