use super::{
    ContainerAuthorizationRequired, ContainerEngine, ContainerRequest, ContainerSelection,
};
use crate::docker::{DockerConnectionState, DockerElevation, DockerService};
use crate::host::HostTarget;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

#[derive(Debug)]
pub(crate) struct Command {
    pub contains: String,
    pub stdout: String,
    pub stderr: String,
    pub status: u32,
    pub password: bool,
}
impl Command {
    fn ok(command: &str, stdout: &str) -> Self {
        Self {
            contains: command.into(),
            stdout: stdout.into(),
            stderr: String::new(),
            status: 0,
            password: false,
        }
    }
    fn failed(command: &str, stderr: &str) -> Self {
        Self {
            status: 1,
            stderr: stderr.into(),
            ..Self::ok(command, "")
        }
    }
    fn password(mut self) -> Self {
        self.password = true;
        self
    }
}
fn fixture(commands: Vec<Command>) -> (DockerService, Arc<Mutex<VecDeque<Command>>>) {
    let commands = Arc::new(Mutex::new(commands.into()));
    let mut service =
        DockerService::with_target(HostTarget::Local, DockerConnectionState::default());
    service.test_commands = Some(commands.clone());
    (service, commands)
}
fn host() -> Command {
    Command::ok("uname -s", "Linux\n1000\nalice\n")
}
fn podman_info() -> Command {
    Command::ok(
        "info --format json",
        r#"{"host":{"security":{"rootless":true}}}"#,
    )
}
fn request(selection: ContainerSelection) -> ContainerRequest {
    ContainerRequest {
        selection,
        resolved: None,
    }
}

#[test]
fn automatic_prefers_working_docker_without_touching_podman() {
    let (service, commands) = fixture(vec![
        host(),
        Command::ok("command -v docker", "/usr/bin/docker\n"),
        Command::ok("info", "working"),
    ]);
    let service = service
        .resolve_request(request(ContainerSelection::Automatic), None)
        .unwrap();
    assert_eq!(service.runtime.unwrap().engine, ContainerEngine::Docker);
    assert!(commands.lock().unwrap().is_empty());
}
#[test]
fn automatic_uses_current_user_podman_before_docker_elevation() {
    let (service, commands) = fixture(vec![
        host(),
        Command::ok("command -v docker", "/usr/bin/docker\n"),
        Command::failed("info", "permission denied docker.sock"),
        Command::ok("command -v podman", "/usr/bin/podman\n"),
        podman_info(),
    ]);
    let service = service
        .resolve_request(request(ContainerSelection::Automatic), None)
        .unwrap();
    let runtime = service.runtime.unwrap();
    assert_eq!(runtime.engine, ContainerEngine::Podman);
    assert!(!runtime.sudo);
    assert_eq!(runtime.rootless, Some(true));
    assert!(commands.lock().unwrap().is_empty());
}
#[test]
fn missing_docker_falls_back_but_explicit_docker_never_does() {
    let (service, _) = fixture(vec![
        host(),
        Command::failed("command -v docker", "missing"),
        Command::ok("command -v podman", "/usr/bin/podman"),
        podman_info(),
    ]);
    assert_eq!(
        service
            .resolve_request(request(ContainerSelection::Automatic), None)
            .unwrap()
            .runtime
            .unwrap()
            .engine,
        ContainerEngine::Podman
    );
    let (service, commands) = fixture(vec![
        host(),
        Command::failed("command -v docker", "missing"),
    ]);
    assert!(
        service
            .resolve_request(request(ContainerSelection::Docker), None)
            .is_err()
    );
    assert!(commands.lock().unwrap().is_empty());
}
#[test]
fn disconnected_pinned_engine_does_not_probe_or_fall_back() {
    let (service, commands) = fixture(vec![
        host(),
        Command::ok("command -v podman", "/usr/bin/podman"),
        podman_info(),
        Command::failed("version --format json", "offline"),
    ]);
    let service = service
        .resolve_request(request(ContainerSelection::Podman), None)
        .unwrap();
    let request = ContainerRequest {
        selection: ContainerSelection::Automatic,
        resolved: service.runtime.clone(),
    };
    let service = service.resolve_request(request, None).unwrap();
    assert!(service.overview().is_err());
    assert!(commands.lock().unwrap().is_empty());
}
#[test]
fn sudo_identity_requires_explicit_authorization_and_is_isolated() {
    let (service, commands) = fixture(vec![
        host(),
        Command::ok("command -v podman", "/usr/bin/podman"),
        Command::failed("sudo -n -- true", "password required"),
    ]);
    let state = service.elevation.clone();
    *state.inner.lock().unwrap() = Some(DockerElevation::Sudo);
    let error = service
        .resolve_request(request(ContainerSelection::PodmanRoot), None)
        .unwrap_err();
    assert!(error.is::<ContainerAuthorizationRequired>());
    assert!(state.podman_root.lock().unwrap().is_none());
    assert!(commands.lock().unwrap().is_empty());
}
#[test]
fn password_is_passed_only_on_stdin_and_not_shared_with_docker() {
    let (service, commands) = fixture(vec![
        host(),
        Command::ok("command -v podman", "/usr/bin/podman"),
        Command::ok("sudo -S -p '' -- true", "").password(),
        podman_info().password(),
    ]);
    let service = service
        .resolve_request(
            request(ContainerSelection::PodmanRoot),
            Some("test-secret".into()),
        )
        .unwrap();
    assert!(service.elevation.inner.lock().unwrap().is_none());
    assert!(!format!("{service:?}").contains("test-secret"));
    let terminal = service
        .runtime
        .unwrap()
        .terminal_command("logs -f 'container'");
    assert!(terminal.starts_with("sudo -- sh -c"));
    assert!(!terminal.contains("test-secret"));
    assert!(commands.lock().unwrap().is_empty());
}
#[test]
fn wrong_password_does_not_cache_authorization_or_fall_back() {
    let (service, commands) = fixture(vec![
        host(),
        Command::ok("command -v podman", "/usr/bin/podman"),
        Command::failed("sudo -S -p '' -- true", "incorrect password").password(),
    ]);
    let state = service.elevation.clone();
    assert!(
        service
            .resolve_request(
                request(ContainerSelection::PodmanRoot),
                Some("wrong".into())
            )
            .unwrap_err()
            .is::<ContainerAuthorizationRequired>()
    );
    assert!(state.podman_root.lock().unwrap().is_none());
    assert!(commands.lock().unwrap().is_empty());
}
#[test]
fn macos_pins_machine_connection_and_reads_vm_identity() {
    let (service, commands) = fixture(vec![
        Command::ok("uname -s", "Darwin\n501\nalice\n"),
        Command::ok("command -v podman", "/opt/homebrew/bin/podman"),
        Command::ok(
            "system connection list --format json",
            r#"[{"Name":"machine-root","Default":true}]"#,
        ),
        Command::ok(
            "--connection 'machine-root' info",
            r#"{"host":{"security":{"rootless":false}}}"#,
        ),
    ]);
    let service = service
        .resolve_request(request(ContainerSelection::Podman), None)
        .unwrap();
    let runtime = service.runtime.unwrap();
    assert_eq!(runtime.connection.as_deref(), Some("machine-root"));
    assert_eq!(runtime.rootless, Some(false));
    assert!(!runtime.can_sudo);
    assert!(commands.lock().unwrap().is_empty());
}
#[test]
fn podman_actions_use_the_pinned_binary_and_quote_resource_ids() {
    let (service, commands) = fixture(vec![
        host(),
        Command::ok("command -v podman", "/usr/bin/podman"),
        podman_info(),
        Command::ok("'/usr/bin/podman' stop 'web'\"'\"'$(touch bad)'", ""),
    ]);
    let service = service
        .resolve_request(request(ContainerSelection::Podman), None)
        .unwrap();
    service
        .container_action("web'$(touch bad)", "stop")
        .unwrap();
    assert!(service.compose_projects().is_err());
    assert!(commands.lock().unwrap().is_empty());
}

#[test]
fn changing_shared_authorization_does_not_change_a_running_jobs_identity() {
    let (service, commands) = fixture(vec![
        host(),
        Command::ok("command -v podman", "/usr/bin/podman"),
        Command::ok("sudo -n -- true", ""),
        podman_info(),
        Command::ok("--remote=false stop", ""),
    ]);
    let service = service
        .resolve_request(request(ContainerSelection::PodmanRoot), None)
        .unwrap();
    *service.elevation.podman_root.lock().unwrap() =
        Some(DockerElevation::Password("other-job-secret".into()));
    service.container_action("abc", "stop").unwrap();
    assert!(commands.lock().unwrap().is_empty());
}

#[test]
fn root_login_uses_its_store_without_a_second_sudo_identity() {
    let (service, commands) = fixture(vec![
        Command::ok("uname -s", "Linux\n0\nroot\n"),
        Command::ok("command -v podman", "/usr/bin/podman"),
        podman_info(),
    ]);
    let service = service
        .resolve_request(request(ContainerSelection::Podman), None)
        .unwrap();
    let runtime = service.runtime.unwrap();
    assert!(!runtime.sudo);
    assert!(!runtime.can_sudo);
    assert!(commands.lock().unwrap().is_empty());
}

#[test]
fn explicit_offline_podman_retains_host_metadata_for_identity_selection() {
    let (service, commands) = fixture(vec![
        host(),
        Command::ok("command -v podman", "/usr/bin/podman"),
        Command::failed("info --format json", "store inaccessible"),
    ]);
    let service = service
        .resolve_request(request(ContainerSelection::Podman), None)
        .unwrap();
    assert!(service.runtime.unwrap().can_sudo);
    assert!(commands.lock().unwrap().is_empty());
}

#[test]
fn unsupported_stats_preserve_container_inspect_details() {
    let (service, commands) = fixture(vec![
        host(),
        Command::ok("command -v podman", "/usr/bin/podman"),
        podman_info(),
        Command::ok(
            "inspect 'abc'",
            r#"[{"Id":"abc","State":{"StartedAt":"2026-01-01T00:00:00Z"},"RestartCount":2}]"#,
        ),
        Command::failed(
            "stats --no-stream --no-reset --format json",
            "rootless cgroup v1 does not support stats",
        ),
    ]);
    let service = service
        .resolve_request(request(ContainerSelection::Podman), None)
        .unwrap();
    let details = service.container_details("abc").unwrap();
    assert_eq!(details.restart_count, 2);
    assert_eq!(details.started_at, "2026-01-01T00:00:00Z");
    assert!(details.stats.is_none());
    assert!(commands.lock().unwrap().is_empty());
}
