use crate::features::NyaTermApp;
use crate::features::session::session_runtime::start::config::SshSessionConfigBuildContext;
use crate::features::session::session_runtime::start::config::ssh::build_ssh_session_config_with_context;
use gpui::Context;
use nyaterm_core::{ConnectionType, SavedConnection};
use nyaterm_store::StoreDomain;
use nyaterm_transport::{SshProxyConfig, SshSessionConfig, TelnetSessionConfig};
use std::sync::Arc;

impl NyaTermApp {
    pub(in crate::features) fn prepare_remote_route(
        &mut self,
        connection: SavedConnection,
        attempt: nyaterm_transport::connection_attempt::ConnectionAttempt,
        callback: impl Fn(
            &mut Self,
            Result<Arc<nyaterm_transport::network_route::NetworkRoute>, String>,
            &mut Context<Self>,
        ) + 'static,
        cx: &mut Context<Self>,
    ) {
        let mut context = self.ssh_session_config_build_context();
        context.attempt = attempt;
        context.host_key_prompts = Arc::new(
            context
                .host_key_prompts
                .for_attempt(context.attempt.clone()),
        );
        context.credential_prompts = Arc::new(
            context
                .credential_prompts
                .for_attempt(context.attempt.clone()),
        );
        let task = self
            .blocking_jobs
            .submit_task("remote-desktop-route", move |_| {
                context.attempt.check()?;
                let (host, port) = match &connection.config {
                    ConnectionType::Rdp { host, port, .. }
                    | ConnectionType::Vnc { host, port, .. } => (host.clone(), *port),
                    _ => return Err("connection is not a remote desktop".into()),
                };
                let jump =
                    load_proxy_jump_config_with_context(&context, &connection, &mut Vec::new())?
                        .map(|jump| *jump);
                let proxy = if jump.is_none() {
                    load_proxy_config_with_context(&context, &connection)?
                } else {
                    None
                };
                let route = nyaterm_transport::network_route::NetworkRoute::start(
                    nyaterm_transport::network_route::NetworkRouteConfig {
                        host,
                        port,
                        jump,
                        proxy,
                    },
                )
                .map_err(|error| error.to_string())?;
                context.attempt.check()?;
                Ok(route)
            });
        cx.spawn(async move |this, cx| {
            let result = crate::features::runtime_jobs::await_blocking_job(task)
                .await
                .and_then(|result| result);
            let _ = this.update(cx, |app, cx| callback(app, result, cx));
        })
        .detach();
    }
}
impl SshSessionConfigBuildContext {
    pub(in crate::features) fn prepare_spice_routes(
        &self,
        connection: &SavedConnection,
        config: &mut nyaterm_remote_desktop::spice::protocol::SpiceSessionConfig,
    ) -> Result<Vec<Arc<nyaterm_transport::network_route::NetworkRoute>>, String> {
        use nyaterm_transport::network_route::NetworkRoute;
        self.attempt.check()?;
        if !connection
            .network
            .as_ref()
            .is_some_and(|n| n.proxy_id.is_some() || n.proxy_jump_id.is_some())
        {
            return Ok(Vec::new());
        }
        let endpoint = &config.endpoint;
        let proxy_target = endpoint
            .proxy
            .as_ref()
            .map(|value| {
                let url =
                    url::Url::parse(value.expose_secret()).map_err(|_| "invalid SPICE proxy")?;
                Ok::<_, &str>((
                    url.host_str().ok_or("missing SPICE proxy host")?.to_owned(),
                    url.port_or_known_default()
                        .ok_or("missing SPICE proxy port")?,
                ))
            })
            .transpose()?;
        let mut routes: Vec<Arc<NetworkRoute>> = Vec::new();
        let mut destinations = Vec::new();
        for (enabled_port, relay) in [
            (
                endpoint
                    .port
                    .filter(|_| !config.settings.security.require_tls),
                &mut config.tcp_relay,
            ),
            (endpoint.tls_port, &mut config.tls_relay),
        ] {
            let Some(port) = enabled_port else {
                continue;
            };
            let destination = proxy_target
                .clone()
                .unwrap_or_else(|| (endpoint.host.expose_secret().to_owned(), port));
            self.attempt.check()?;
            let index = if let Some(index) = destinations.iter().position(|d| d == &destination) {
                index
            } else {
                routes.push(
                    NetworkRoute::start(self.network_route_config(
                        connection,
                        destination.0.clone(),
                        destination.1,
                    )?)
                    .map_err(|_| "could not prepare SPICE route")?,
                );
                destinations.push(destination);
                routes.len() - 1
            };
            *relay = Some(routes[index].endpoint.clone().into());
        }
        self.attempt.check()?;
        Ok(routes)
    }
    pub(in crate::features) fn prepare_telnet_network(
        &self,
        connection: &SavedConnection,
        config: &mut TelnetSessionConfig,
    ) -> Result<(), String> {
        self.attempt.check()?;
        config.proxy_jump = load_proxy_jump_config_with_context(self, connection, &mut Vec::new())?;
        // Match RDP/VNC: only the jump's own proxy participates when a jump is selected.
        config.proxy = if config.proxy_jump.is_none() {
            load_proxy_config_with_context(self, connection)?
        } else {
            None
        };
        self.attempt.check()
    }
    pub(in crate::features) fn network_route_config(
        &self,
        connection: &SavedConnection,
        host: String,
        port: u16,
    ) -> Result<nyaterm_transport::network_route::NetworkRouteConfig, String> {
        self.attempt.check()?;
        let jump = load_proxy_jump_config_with_context(self, connection, &mut Vec::new())?
            .map(|jump| *jump);
        let proxy = if jump.is_none() {
            load_proxy_config_with_context(self, connection)?
        } else {
            None
        };
        self.attempt.check()?;
        Ok(nyaterm_transport::network_route::NetworkRouteConfig {
            host,
            port,
            proxy,
            jump,
        })
    }
}
pub(in crate::features::session::session_runtime::start) fn load_proxy_config_with_context(
    context: &SshSessionConfigBuildContext,
    connection: &SavedConnection,
) -> Result<Option<SshProxyConfig>, String> {
    let Some(proxy_id) = connection
        .network
        .as_ref()
        .and_then(|network| network.proxy_id.as_deref())
        .filter(|value| !value.trim().is_empty())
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
    if let Some(id) = proxy.password_id.clone().filter(|id| !id.is_empty()) {
        let exists = context
            .store
            .request_fn(StoreDomain::Security, move |store| {
                Ok(store.load_password_by_id(&id)?.is_some())
            })
            .map_err(|error| error.to_string())?;
        if !exists {
            return Err(nyaterm_i18n::t!("settings.syncMissingAccount").to_string());
        }
    }
    let protocol = match proxy.protocol.as_str() {
        "http" | "proxycommand" => proxy.protocol,
        _ => "socks5".to_string(),
    };
    Ok(Some(SshProxyConfig {
        protocol,
        host: proxy.host,
        port: proxy.port,
        command: proxy.command.filter(|value| !value.trim().is_empty()),
        username: proxy.username.filter(|value| !value.trim().is_empty()),
        password: proxy.password.filter(|value| !value.is_empty()),
    }))
}
pub(in crate::features) fn load_proxy_jump_config_with_context(
    context: &SshSessionConfigBuildContext,
    connection: &SavedConnection,
    visited_proxy_jumps: &mut Vec<String>,
) -> Result<Option<Box<SshSessionConfig>>, String> {
    let Some(proxy_jump_id) = connection
        .network
        .as_ref()
        .and_then(|network| network.proxy_jump_id.as_deref())
        .filter(|value| !value.trim().is_empty())
    else {
        return Ok(None);
    };
    if visited_proxy_jumps
        .iter()
        .any(|visited| visited == proxy_jump_id)
    {
        return Err(format!(
            "ProxyJump chain contains a cycle at '{proxy_jump_id}'"
        ));
    }
    visited_proxy_jumps.push(proxy_jump_id.to_string());
    let proxy_jump_id = proxy_jump_id.to_string();
    let jump_connection = context
        .store
        .request_fn(StoreDomain::Connections, move |store| {
            store.get_connection(&proxy_jump_id)
        })
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "ProxyJump connection was not found".to_string())?;
    if !matches!(jump_connection.config, ConnectionType::Ssh { .. }) {
        return Err("Only SSH connections can be used as jump hosts".to_string());
    }
    let jump_config =
        build_ssh_session_config_with_context(&jump_connection, visited_proxy_jumps, context)?;
    visited_proxy_jumps.pop();
    Ok(Some(Box::new(jump_config)))
}
