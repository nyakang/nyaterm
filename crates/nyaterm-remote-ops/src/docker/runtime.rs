//! Engine discovery and immutable execution identities. Selection belongs to the caller.
use super::{
    DOCKER_TIMEOUT, DockerElevation, DockerService, docker_environment, remote_command_succeeded,
    sh_quote,
};
use crate::host::HostTarget;
use nyaterm_core::SecretString;
use serde::Serialize;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub enum ContainerEngine {
    #[default]
    Docker,
    Podman,
}
impl ContainerEngine {
    pub fn label(self) -> &'static str {
        match self {
            Self::Docker => "Docker",
            Self::Podman => "Podman",
        }
    }
    pub fn cli(self) -> &'static str {
        match self {
            Self::Docker => "docker",
            Self::Podman => "podman",
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub enum ContainerIdentity {
    #[default]
    CurrentUser,
    Root,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ContainerSelection {
    #[default]
    Automatic,
    Docker,
    Podman,
    PodmanRoot,
}

/// No credentials. Captured before a job starts and never changed by UI selection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ContainerTarget {
    pub engine: ContainerEngine,
    pub identity: ContainerIdentity,
    pub executable: String,
    pub connection: Option<String>,
    pub user: String,
    pub rootless: Option<bool>,
    pub sudo: bool,
    pub can_sudo: bool,
}
impl ContainerTarget {
    pub fn command(&self, arguments: &str) -> String {
        let mut command = sh_quote(&self.executable);
        if self.engine == ContainerEngine::Podman && self.sudo {
            // Choosing Linux root means root's local store, not an inherited remote endpoint.
            command.push_str(" --remote=false");
        }
        if let Some(connection) = &self.connection {
            command.push_str(&format!(" --connection {}", sh_quote(connection)));
        }
        format!("{command} {arguments}")
    }
    /// Interactive sudo obtains its own password; never interpolate cached credentials.
    pub fn terminal_command(&self, arguments: &str) -> String {
        let command = docker_environment(&self.command(arguments));
        if self.sudo {
            format!("sudo -- sh -c {}", sh_quote(&command))
        } else {
            format!("sh -c {}", sh_quote(&command))
        }
    }
    pub fn description(&self) -> String {
        let identity = if self.sudo { "sudo root" } else { &self.user };
        let mode = match self.rootless {
            Some(true) => " · Rootless",
            Some(false) => " · Rootful",
            None => "",
        };
        let connection = self
            .connection
            .as_ref()
            .map(|name| format!(" · {name}"))
            .unwrap_or_default();
        format!("{} · {identity}{mode}{connection}", self.engine.label())
    }
}
#[derive(Clone, Debug, Default)]
pub struct ContainerRequest {
    pub selection: ContainerSelection,
    pub resolved: Option<ContainerTarget>,
}
#[derive(Debug)]
pub struct ContainerAuthorizationRequired;
impl std::fmt::Display for ContainerAuthorizationRequired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Podman sudo authorization required")
    }
}
impl std::error::Error for ContainerAuthorizationRequired {}

impl DockerService {
    pub fn resolve(
        target: HostTarget,
        state: super::DockerConnectionState,
        request: ContainerRequest,
        password: Option<SecretString>,
    ) -> anyhow::Result<Self> {
        Self::with_target(target, state).resolve_request(request, password)
    }

    fn resolve_request(
        mut self,
        request: ContainerRequest,
        password: Option<SecretString>,
    ) -> anyhow::Result<Self> {
        let service = &mut self;
        if let Some(resolved) = request.resolved {
            if resolved.engine == ContainerEngine::Docker {
                service.runtime_elevation = Some(if resolved.sudo {
                    service
                        .elevation
                        .inner
                        .lock()
                        .map_err(|_| anyhow::anyhow!("Container authorization unavailable"))?
                        .clone()
                        .filter(|value| !matches!(value, DockerElevation::Plain))
                        .ok_or_else(|| {
                            anyhow::anyhow!("Docker authorization expired; reselect the engine")
                        })?
                } else {
                    DockerElevation::Plain
                });
            }
            service.runtime = Some(resolved);
            service.authorize_podman(password)?;
            return Ok(self);
        }
        let host = service.raw_exec("uname -s; id -u; id -un".into(), None, DOCKER_TIMEOUT)?;
        anyhow::ensure!(
            remote_command_succeeded(&host),
            "Cannot identify container host"
        );
        let mut lines = host.stdout.lines();
        let os = lines.next().unwrap_or("").trim();
        let root = lines.next().unwrap_or("").trim() == "0";
        let user = lines.next().unwrap_or("current user").trim().to_string();
        let mut failures = Vec::new();
        let engines: &[ContainerEngine] = match request.selection {
            ContainerSelection::Automatic => &[ContainerEngine::Docker, ContainerEngine::Podman],
            ContainerSelection::Docker => &[ContainerEngine::Docker],
            _ => &[ContainerEngine::Podman],
        };
        let mut denied_docker = None;
        for &engine in engines {
            let found = service.raw_exec(
                docker_environment(&format!("command -v {}", engine.cli())),
                None,
                DOCKER_TIMEOUT,
            )?;
            if !remote_command_succeeded(&found) || found.stdout.trim().is_empty() {
                failures.push(format!("{} executable is unavailable", engine.label()));
                continue;
            }
            let sudo = request.selection == ContainerSelection::PodmanRoot && !root;
            anyhow::ensure!(
                !sudo || os == "Linux",
                "sudo Podman is supported only on Linux"
            );
            let mut runtime = ContainerTarget {
                engine,
                identity: if sudo || root {
                    ContainerIdentity::Root
                } else {
                    ContainerIdentity::CurrentUser
                },
                executable: found.stdout.trim().to_string(),
                connection: None,
                user: user.clone(),
                rootless: None,
                sudo,
                can_sudo: os == "Linux" && !root,
            };
            // macOS operates the configured VM connection, never macOS's root store.
            if engine == ContainerEngine::Podman && os == "Darwin" {
                let connections = service.raw_exec(
                    docker_environment(&runtime.command("system connection list --format json")),
                    None,
                    DOCKER_TIMEOUT,
                )?;
                anyhow::ensure!(
                    remote_command_succeeded(&connections),
                    "Cannot read Podman machine connection"
                );
                let connections: Vec<serde_json::Value> =
                    serde_json::from_str(&connections.stdout)?;
                runtime.connection = connections
                    .iter()
                    .find(|c| c.get("Default").and_then(serde_json::Value::as_bool) == Some(true))
                    .and_then(|c| c.get("Name"))
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string);
                anyhow::ensure!(
                    runtime.connection.is_some(),
                    "Configure a Podman machine connection first"
                );
            }
            service.runtime = Some(runtime.clone());
            if sudo {
                service.authorize_podman(password.clone())?;
            }
            let args = if engine == ContainerEngine::Podman {
                "info --format json"
            } else {
                "info"
            };
            let probe = if sudo {
                service.podman_exec(args, DOCKER_TIMEOUT)?
            } else {
                service.raw_exec(
                    docker_environment(&runtime.command(args)),
                    None,
                    DOCKER_TIMEOUT,
                )?
            };
            if remote_command_succeeded(&probe) {
                if engine == ContainerEngine::Podman {
                    let info: serde_json::Value = serde_json::from_str(&probe.stdout)?;
                    runtime.rootless = info
                        .pointer("/host/security/rootless")
                        .or_else(|| info.pointer("/Host/Security/Rootless"))
                        .and_then(serde_json::Value::as_bool);
                } else {
                    *service
                        .elevation
                        .inner
                        .lock()
                        .map_err(|_| anyhow::anyhow!("Container authorization unavailable"))? =
                        Some(DockerElevation::Plain);
                    service.runtime_elevation = Some(DockerElevation::Plain);
                }
                service.runtime = Some(runtime);
                return Ok(self);
            }
            // Keep explicit Podman host metadata even when its store/VM is offline.
            // The overview reports the failure, and Linux can still select root's store.
            if engine == ContainerEngine::Podman
                && request.selection != ContainerSelection::Automatic
            {
                return Ok(self);
            }
            if engine == ContainerEngine::Docker
                && super::classify_docker_probe(&probe)
                    == super::DockerProbeClassification::SocketPermissionDenied
            {
                denied_docker = Some(runtime);
            }
            // Do not surface raw info output: it can include environment or credentials.
            failures.push(format!(
                "{} engine is unavailable or access was denied",
                engine.label()
            ));
        }
        if let Some(mut runtime) = denied_docker {
            service.runtime = None;
            let elevation = service.detect_elevation()?;
            runtime.sudo = !matches!(elevation, DockerElevation::Plain);
            if runtime.sudo {
                runtime.identity = ContainerIdentity::Root;
            }
            service.runtime_elevation = Some(elevation.clone());
            *service
                .elevation
                .inner
                .lock()
                .map_err(|_| anyhow::anyhow!("Container authorization unavailable"))? =
                Some(elevation);
            service.runtime = Some(runtime);
            return Ok(self);
        }
        anyhow::bail!("{}", failures.join("; "))
    }

    fn authorize_podman(&mut self, password: Option<SecretString>) -> anyhow::Result<()> {
        let Some(runtime) = &self.runtime else {
            return Ok(());
        };
        if runtime.engine != ContainerEngine::Podman || !runtime.sudo {
            return Ok(());
        }
        if password.is_none() {
            if let Some(cached) = self
                .elevation
                .podman_root
                .lock()
                .map_err(|_| anyhow::anyhow!("Container authorization unavailable"))?
                .clone()
            {
                self.runtime_elevation = Some(cached);
                return Ok(());
            }
        }
        let (command, elevation) = if let Some(password) = password {
            ("sudo -S -p '' -- true", DockerElevation::Password(password))
        } else {
            ("sudo -n -- true", DockerElevation::Sudo)
        };
        let input = match &elevation {
            DockerElevation::Password(password) => Some(password.clone()),
            _ => None,
        };
        let probe = self.raw_exec(command.into(), input, DOCKER_TIMEOUT)?;
        if !remote_command_succeeded(&probe) {
            *self
                .elevation
                .podman_root
                .lock()
                .map_err(|_| anyhow::anyhow!("Container authorization unavailable"))? = None;
            return Err(ContainerAuthorizationRequired.into());
        }
        self.runtime_elevation = Some(elevation.clone());
        *self
            .elevation
            .podman_root
            .lock()
            .map_err(|_| anyhow::anyhow!("Container authorization unavailable"))? = Some(elevation);
        Ok(())
    }

    pub(super) fn podman_exec(
        &self,
        arguments: &str,
        timeout: std::time::Duration,
    ) -> anyhow::Result<nyaterm_transport::ssh_execution::RemoteCommandOutput> {
        let runtime = self
            .runtime
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Container target is unresolved"))?;
        let command = docker_environment(&runtime.command(arguments));
        if !runtime.sudo {
            return self.raw_exec(command, None, timeout);
        }
        let elevation = self
            .runtime_elevation
            .clone()
            .ok_or(ContainerAuthorizationRequired)?;
        let (command, input) = match elevation {
            DockerElevation::Password(password) => (
                format!("sudo -S -p '' -- sh -c {}", sh_quote(&command)),
                Some(password),
            ),
            _ => (format!("sudo -n -- sh -c {}", sh_quote(&command)), None),
        };
        let check_input = input.clone();
        let output = self.raw_exec(command, input, timeout)?;
        if !remote_command_succeeded(&output) {
            // A revoked sudo lease must return to the explicit authorization UI.
            // Check authorization separately so a missing container is not mistaken for bad credentials.
            let check_command = if check_input.is_some() {
                "sudo -S -p '' -- true"
            } else {
                "sudo -n -- true"
            };
            let check = self.raw_exec(check_command.into(), check_input, DOCKER_TIMEOUT)?;
            if !remote_command_succeeded(&check) {
                *self
                    .elevation
                    .podman_root
                    .lock()
                    .map_err(|_| anyhow::anyhow!("Container authorization unavailable"))? = None;
                return Err(ContainerAuthorizationRequired.into());
            }
        }
        Ok(output)
    }
    pub fn resolved_target(&self) -> Option<&ContainerTarget> {
        self.runtime.as_ref()
    }
    pub(super) fn is_podman(&self) -> bool {
        self.runtime
            .as_ref()
            .is_some_and(|r| r.engine == ContainerEngine::Podman)
    }
    pub(super) fn require_compose(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            !self.is_podman(),
            "Podman Compose is not supported in this version"
        );
        Ok(())
    }
}

#[cfg(test)]
pub(super) mod tests;
