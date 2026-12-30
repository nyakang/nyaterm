//! Resolving a browser connection's proxy into a private loopback relay.
//!
//! A webview engine cannot carry proxy credentials, run a ProxyCommand or open
//! an SSH jump channel. Instead of handing it an upstream endpoint, an embedded
//! tab gets its own `http://127.0.0.1:<port>` relay (see
//! [`nyaterm_transport::browser_relay`]) whose upstream chain is built from the
//! very same shared proxy catalog and jump resolver a terminal session uses.
//! The engine therefore never sees a credential, and the relay dies with the
//! tab that owns it.
//!
//! Resolving the chain needs synchronous store reads (decrypted proxy
//! passwords, saved account secrets, the jump host's SSH configuration), so it
//! runs on the blocking pool. The tab stays `relay_pending` until the answer
//! arrives; the frame driver refuses to start a helper in that window, which is
//! what stops a page from loading directly while its route is still unknown.

use std::hash::{Hash, Hasher};

use gpui::Context;
use nyaterm_core::SavedConnection;
use nyaterm_i18n::t;
use nyaterm_store::StoreDomain;
use nyaterm_transport::SshProxyConfig;
use nyaterm_transport::browser_relay::{BrowserRelay, BrowserRelayConfig};

use crate::features::NyaTermApp;
use crate::features::runtime_jobs::await_blocking_result;
use crate::features::session::{SshSessionConfigBuildContext, load_proxy_jump_config_with_context};

impl NyaTermApp {
    /// Brings a tab's relay in step with the connection's current proxy setup.
    ///
    /// Called when a tab is opened, when the user retries it, and whenever the
    /// connection catalog is reloaded (so editing a proxy or a jump host
    /// restarts an already open page instead of leaving it on the old route).
    /// `force` always rebuilds the relay, even if the fingerprint is unchanged —
    /// a retry is an explicit request for a fresh route.
    pub(in crate::features) fn prepare_browser_proxy(
        &mut self,
        id: &str,
        connection: &SavedConnection,
        force: bool,
        cx: &mut Context<Self>,
    ) {
        let fingerprint = self.browser_proxy_fingerprint_for(connection);
        let settled = self.browser.get(id).is_some_and(|tab| {
            tab.proxy_fingerprint == fingerprint
                && (tab.relay.is_some()
                    || tab.relay_pending
                    || tab.relay_failed
                    || fingerprint.is_none())
        });
        // A failed resolution is only retried by an explicit user retry
        // (`force`) or by a changed route. Without this, every unrelated store
        // reply would relaunch the blocking job and clear the visible error.
        if !force && settled {
            return;
        }

        let Some(tab) = self.browser.get_mut(id) else {
            return;
        };
        tab.proxy_fingerprint = fingerprint;
        tab.proxy = None;
        // Dropping the old relay cancels its listener and every live tunnel.
        tab.relay = None;
        tab.relay_failed = false;
        tab.relay_pending = fingerprint.is_some();
        tab.relay_generation = tab.relay_generation.wrapping_add(1);
        let generation = tab.relay_generation;
        let instance = tab.instance;
        let retiring = tab.helper.take();
        tab.initialized = false;
        tab.credentials_sent = false;
        tab.sync.forget();
        tab.error = None;
        tab.evicted = false;
        tab.generation = tab.generation.wrapping_add(1);
        if let Some(helper) = retiring {
            // The tab keeps its profile: a restarted page is the same tab.
            self.retire_browser_helper(id, helper, false);
        }
        if fingerprint.is_none() {
            self.ensure_presentation_clock(cx);
            cx.notify();
            return;
        }

        let context = self.ssh_session_config_build_context();
        let connection = connection.clone();
        let task = self
            .blocking_jobs
            .submit_task("browser-proxy-relay", move |_| {
                let config = load_browser_relay_config(&context, &connection)?;
                BrowserRelay::start(config).map_err(|error| error.to_string())
            });
        let target = id.to_string();
        cx.spawn(async move |this, cx| {
            let result = await_blocking_result(task).await;
            let _ =
                this.update(cx, |this, cx| {
                    let Some(tab) = this.browser.get_mut(&target).filter(|tab| {
                        tab.instance == instance && tab.relay_generation == generation
                    }) else {
                        // Closed, retried or reconfigured while the store was read.
                        return;
                    };
                    match result {
                        Ok(relay) => {
                            tab.proxy = Some(relay.proxy_uri());
                            tab.relay = Some(relay);
                            tab.relay_pending = false;
                        }
                        Err(error) => {
                            tab.relay_pending = false;
                            tab.relay_failed = true;
                            tab.error = Some(
                                t!("browser.proxyRelayFailed", error = error.as_str()).to_string(),
                            );
                        }
                    }
                    this.ensure_presentation_clock(cx);
                    cx.notify();
                });
        })
        .detach();
    }

    /// Re-resolves the proxy of every open browser tab against the freshly
    /// loaded connection catalog. Only tabs whose routing fingerprint changed
    /// are restarted, so editing an unrelated connection is a no-op.
    pub(in crate::features) fn refresh_browser_proxy_tabs(&mut self, cx: &mut Context<Self>) {
        if self.browser.shutting_down || self.browser.is_empty() {
            return;
        }
        let ids: Vec<String> = self.browser.tabs().map(|(id, _)| id.clone()).collect();
        for id in ids {
            let Some(connection) = self.connection_state.connection_by_id(&id).cloned() else {
                continue;
            };
            self.prepare_browser_proxy(&id, &connection, false, cx);
        }
    }

    /// Identity of the connection's proxy configuration, including the shared
    /// proxy entry it references (so editing the entry itself is noticed) and
    /// the jump host's own SSH settings (so changing its address, credentials
    /// or nested proxy/jump is noticed too).
    fn browser_proxy_fingerprint_for(&self, connection: &SavedConnection) -> Option<u64> {
        let network = connection.network.as_ref();
        let proxy = network
            .and_then(|network| network.proxy_id.as_deref())
            .and_then(|id| {
                self.tunnel_state
                    .proxies()
                    .iter()
                    .find(|proxy| proxy.id == id)
            });
        let base = nyaterm_core::browser::browser_proxy_fingerprint(network, proxy)?;
        // A `password_id` reference is resolved to a vault secret on the
        // blocking pool. The in-memory proxy catalog holds the ID, not the
        // secret, so fold the security catalog's generation in: deleting,
        // replacing, locking or unlocking vault entries then changes the
        // identity and the tab re-resolves instead of keeping a stale secret.
        let base = fold_u64(
            base,
            proxy
                .and_then(|proxy| proxy.password_id.as_ref())
                .map(|_| self.security.credential_access_generation()),
        );
        let jump_id = network
            .and_then(|network| network.proxy_jump_id.as_deref())
            .map(str::trim)
            .filter(|id| !id.is_empty());
        let jump = jump_id.and_then(|id| self.connection_state.connection_by_id(id));
        Some(fingerprint_with_jump(base, jump_id.is_some(), jump))
    }
}

/// Mixes an optional routing input into a fingerprint without changing the
/// value when the input is absent. Used for vault-backed proxy credentials and
/// kept separate so the pure cases stay easy to test.
fn fold_u64(base: u64, extra: Option<u64>) -> u64 {
    let Some(extra) = extra else {
        return base;
    };
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    base.hash(&mut hasher);
    extra.hash(&mut hasher);
    hasher.finish()
}

/// Folds a jump host's dialing configuration into the base proxy fingerprint.
///
/// A jump host is an SSH connection in the same catalog. Its host, credentials
/// and nested proxy/jump are resolved into the relay at startup, so
/// `proxy_jump_id` alone cannot tell us the route changed. Secrets stay in
/// memory: only the resulting hash is stored, and a deleted jump host is hashed
/// distinctly from a missing reference.
fn fingerprint_with_jump(base: u64, jump_referenced: bool, jump: Option<&SavedConnection>) -> u64 {
    if !jump_referenced {
        return base;
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    base.hash(&mut hasher);
    match jump {
        Some(jump) => {
            serde_json::to_string(&jump.config)
                .unwrap_or_default()
                .hash(&mut hasher);
            serde_json::to_string(&jump.network)
                .unwrap_or_default()
                .hash(&mut hasher);
            serde_json::to_string(&jump.auth)
                .unwrap_or_default()
                .hash(&mut hasher);
        }
        None => "missing-jump-host".hash(&mut hasher),
    }
    hasher.finish()
}

/// Builds the relay's upstream chain on the blocking pool.
///
/// A jump host takes precedence over the connection's own proxy, exactly as it
/// does for terminal sessions: the jump's SSH configuration already carries
/// whatever proxy is needed to reach the jump host.
fn load_browser_relay_config(
    context: &SshSessionConfigBuildContext,
    connection: &SavedConnection,
) -> Result<BrowserRelayConfig, String> {
    context.attempt.check()?;
    let jump = load_proxy_jump_config_with_context(context, connection, &mut Vec::new())?
        .map(|jump| *jump);
    let proxy = if jump.is_none() {
        load_browser_proxy_config(context, connection)?
    } else {
        None
    };
    if proxy.is_none() && jump.is_none() {
        return Err("Browser proxy or jump host was not found".into());
    }
    context.attempt.check()?;
    Ok(BrowserRelayConfig { proxy, jump })
}

/// Resolves one shared proxy entry into the transport's proxy shape, keeping
/// the real protocol (including `proxycommand` and the legacy `socks5h`/
/// `socks4`/`https` spellings) so the relay can dial it.
fn load_browser_proxy_config(
    context: &SshSessionConfigBuildContext,
    connection: &SavedConnection,
) -> Result<Option<SshProxyConfig>, String> {
    let Some(proxy_id) = connection
        .network
        .as_ref()
        .and_then(|network| network.proxy_id.as_deref())
        .map(str::trim)
        .filter(|id| !id.is_empty())
    else {
        return Ok(None);
    };
    let proxy = context
        .store
        .request_fn(StoreDomain::Tunnels, |store| store.list_proxies())
        .map_err(|error| error.to_string())?
        .into_iter()
        .find(|proxy| proxy.id == proxy_id)
        .ok_or_else(|| format!("Proxy '{proxy_id}' was not found"))?;

    let protocol = match proxy.protocol.trim().to_ascii_lowercase().as_str() {
        "http" => "http",
        "https" => "https",
        "socks5" => "socks5",
        "socks5h" => "socks5h",
        "socks4" | "socks4a" => "socks4",
        "proxycommand" => "proxycommand",
        other => return Err(format!("Unsupported browser proxy protocol '{other}'")),
    };
    // A socket proxy still needs a usable host and port; a command proxy needs
    // a command. `browser_proxy_routable` is shared with the open-time check.
    nyaterm_core::browser::browser_proxy_routable(&proxy).map_err(|error| error.to_string())?;

    // Most entries carry their secret inline (decrypted by `list_proxies`).
    // Older imported/synced entries reference the vault instead; hydrate that
    // reference here, still off the UI thread, so it never reaches a URL.
    let password = proxy
        .password
        .filter(|secret| !secret.expose_secret().is_empty())
        .or_else(|| {
            let password_id = proxy
                .password_id
                .as_deref()
                .map(str::trim)
                .filter(|id| !id.is_empty())?
                .to_string();
            context
                .store
                .request_fn(StoreDomain::Security, move |store| {
                    store.load_decrypted_password_by_id(&password_id)
                })
                .ok()
                .flatten()
                .and_then(|entry| entry.password)
                .filter(|secret| !secret.expose_secret().is_empty())
        });

    Ok(Some(SshProxyConfig {
        protocol: protocol.to_string(),
        host: proxy.host,
        port: proxy.port,
        command: proxy.command.filter(|command| !command.trim().is_empty()),
        username: proxy
            .username
            .filter(|username| !username.trim().is_empty()),
        password,
    }))
}

#[cfg(test)]
mod tests {
    use super::{fingerprint_with_jump, fold_u64};
    use nyaterm_core::SavedConnection;

    fn ssh(host: &str, secret: Option<&str>) -> SavedConnection {
        let mut value = serde_json::json!({
            "id": "jump",
            "name": "jump",
            "type": "ssh",
            "host": host,
            "port": 22,
        });
        if let Some(secret) = secret {
            value["auth"] = serde_json::json!({
                "mode": "password",
                "password": secret,
            });
        }
        serde_json::from_value(value).expect("decode an SSH jump connection")
    }

    #[test]
    fn a_jump_host_edit_changes_the_route_identity() {
        let base = 42;
        let original = fingerprint_with_jump(base, true, Some(&ssh("bastion.internal", None)));
        assert_eq!(
            original,
            fingerprint_with_jump(base, true, Some(&ssh("bastion.internal", None))),
            "an unchanged jump host must not restart the tab"
        );
        assert_ne!(
            original,
            fingerprint_with_jump(base, true, Some(&ssh("other.internal", None))),
            "changing the jump host address changes the route"
        );
        assert_ne!(
            original,
            fingerprint_with_jump(base, true, Some(&ssh("bastion.internal", Some("pw")))),
            "rotating the jump host's password changes the route"
        );
        assert_ne!(
            original,
            fingerprint_with_jump(base, true, None),
            "deleting the jump host changes the route"
        );
        // No jump reference: the base fingerprint is used untouched, so a
        // connection without a jump host never restarts on unrelated edits.
        assert_eq!(base, fingerprint_with_jump(base, false, None));
        assert_eq!(
            base,
            fingerprint_with_jump(base, false, Some(&ssh("x", None)))
        );
        assert_ne!(
            fingerprint_with_jump(base, true, None),
            fingerprint_with_jump(base + 1, true, None),
            "the base proxy identity still participates"
        );
    }

    #[test]
    fn a_vault_backed_proxy_tracks_the_security_catalog_generation() {
        let base = 42;
        assert_eq!(
            base,
            fold_u64(base, None),
            "no vault reference changes nothing"
        );
        let first = fold_u64(base, Some(3));
        assert_eq!(first, fold_u64(base, Some(3)));
        assert_ne!(
            first,
            fold_u64(base, Some(4)),
            "a vault edit changes the route identity"
        );
        assert_ne!(first, fold_u64(base + 1, Some(3)));
    }
}
