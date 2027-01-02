use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use nyaterm_terminal::cwd::parse_windows_directory;
use russh::{ChannelMsg, client};

#[cfg(test)]
mod cwd_tests;

use super::{SshClientHandler, SshShellHandle};

const READY_MARKER_PREFIX: &str = "7777;NyaTermReady:";
const SHELL_MARKER_PREFIX: &str = "7777;NyaTermShell:";
const COMMAND_MARKER_PREFIX: &str = "7777;NyaTermCommand:";
const LEGACY_READY_MARKER_PREFIX: &str = "7777;DflyReady:";
const LEGACY_COMMAND_MARKER_PREFIX: &str = "7777;DflyCommand:";
const MAX_OSC_BUF: usize = 64 * 1024;
const SUPPRESSED_OUTPUT_LIMIT: usize = 64 * 1024;
pub(super) const SSH_INTEGRATION_TIMEOUT: Duration = Duration::from_secs(8);
const SSH_INJECTION_UPLOAD_TIMEOUT: Duration = Duration::from_secs(5);
const SSH_INJECTION_CHANNEL_CLOSE_TIMEOUT: Duration = Duration::from_secs(1);
const SUPPRESSION_DIAGNOSTIC_INITIAL: Duration = Duration::from_secs(1);
const SUPPRESSION_DIAGNOSTIC_INTERVAL: Duration = Duration::from_secs(2);
const LINE_RESTORE_PREFIX: &[u8] = b"\r\x1b[K";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ShellKind {
    Bash,
    Zsh,
    Fish,
    PosixSh,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ShellIntegrationMode {
    Full,
    CwdOnly,
}

#[derive(Clone, Debug)]
pub(super) struct PreparedSshShellIntegration {
    shell: ShellKind,
    mode: ShellIntegrationMode,
    ready_marker: String,
    payload: String,
    docker_relay: bool,
}

impl PreparedSshShellIntegration {
    fn new(
        shell: ShellKind,
        mode: ShellIntegrationMode,
        ready_marker: &str,
        payload: String,
    ) -> Self {
        Self {
            shell,
            mode,
            ready_marker: ready_marker.to_string(),
            payload,
            docker_relay: false,
        }
    }

    pub(super) fn upload_payload(&self) -> Vec<u8> {
        self.payload.as_bytes().to_vec()
    }

    pub(super) fn bind_docker_relay(&mut self, route: &str, initially_enabled: bool) {
        if !route.starts_with('/')
            || !route
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"/._-".contains(&c))
        {
            return self.block_docker_pulls();
        }
        self.append_docker_wrapper(route, initially_enabled);
    }

    pub(super) fn block_docker_pulls(&mut self) {
        // An empty path denotes failed startup.
        self.append_docker_wrapper("", true);
    }

    fn append_docker_wrapper(&mut self, route: &str, initially_enabled: bool) {
        let wrapper = match self.shell {
            ShellKind::Bash | ShellKind::Zsh => include_str!("ssh_shell_integration/relay.sh"),
            ShellKind::Fish => include_str!("ssh_shell_integration/relay.fish"),
            _ => return,
        };
        self.docker_relay = true;
        self.payload.push('\n');
        let helper = include_str!("ssh_shell_integration/relay_sudo.sh").replace("\r\n", "\n");
        let helper = if matches!(self.shell, ShellKind::Fish) {
            helper.replace('\\', "\\\\")
        } else {
            helper
        };
        self.payload.push_str(
            &wrapper
                .replace("\r\n", "\n")
                .replace("@INITIAL@", if initially_enabled { "1" } else { "0" })
                .replace("@ROUTE@", route)
                .replace("@SUDO_HELPER@", &sh_single_quote(&helper)),
        );
    }

    pub(super) fn inline_script(&self) -> Vec<u8> {
        wrap_shell_integration_payload(
            self.shell,
            self.mode,
            &self.ready_marker,
            &self.payload,
            self.docker_relay,
        )
        .expect("prepared shell integration uses a supported shell")
        .into_bytes()
    }

    pub(super) fn uploaded_script(&self, remote_path: &str, remote_dir: &str) -> Vec<u8> {
        let remote_path = sh_single_quote(remote_path);
        let remote_dir = sh_single_quote(remote_dir);
        let source = match self.shell {
            ShellKind::Bash | ShellKind::Zsh => {
                format!(". {remote_path}; command rm -rf {remote_dir}")
            }
            ShellKind::Fish => format!("source {remote_path}; command rm -rf {remote_dir}"),
            ShellKind::PosixSh | ShellKind::Unknown => {
                unreachable!("prepared shell integration uses a supported shell")
            }
        };
        wrap_shell_integration_payload(
            self.shell,
            self.mode,
            &self.ready_marker,
            &source,
            self.docker_relay,
        )
        .expect("prepared shell integration uses a supported shell")
        .into_bytes()
    }
}

impl ShellIntegrationMode {
    fn install_arg(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::CwdOnly => "cwd",
        }
    }
}

impl ShellKind {
    pub(super) fn from_name(name: &str) -> Self {
        let value = name.to_ascii_lowercase();
        if value.contains("fish") {
            Self::Fish
        } else if value.contains("zsh") {
            Self::Zsh
        } else if value.contains("bash") {
            Self::Bash
        } else if value.contains("sh") {
            Self::PosixSh
        } else {
            Self::Unknown
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct ShellIdentity {
    pub program: String,
    pub user: String,
}
impl std::fmt::Debug for ShellIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ShellIdentity([REDACTED])")
    }
}
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct SshIntegrationOutput {
    pub(super) visible: Vec<u8>,
    pub(super) cwd_paths: Vec<String>,
    pub(super) accepted_commands: Vec<String>,
    pub(super) shell_identities: Vec<ShellIdentity>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct OscResult {
    pub(super) visible: Vec<u8>,
    pub(super) visible_after_ready: Vec<u8>,
    pub(super) cwd_paths: Vec<String>,
    pub(super) ready: bool,
    pub(super) accepted_commands: Vec<String>,
    pub(super) shell_identities: Vec<ShellIdentity>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SshShellIntegrationPhase {
    Normal,
    WaitInitial,
    Suppressing,
}

pub(super) struct SshShellIntegrationState {
    phase: SshShellIntegrationPhase,
    pending_integration: Option<PreparedSshShellIntegration>,
    stripper: OscStripper,
    suppress_started_at: Option<Instant>,
    suppressed_visible_bytes: usize,
    suppressed_rx_bytes: usize,
    suppressed_rx_chunks: usize,
    last_diagnostic_at: Option<Instant>,
    last_visible_byte: Option<u8>,
    pending_line_restore: bool,
    pub(super) relay_unavailable: bool,
}

impl SshShellIntegrationState {
    pub(super) fn flush_output(&mut self) -> Vec<u8> {
        self.stripper.flush()
    }

    pub(super) fn new(
        pending_integration: Option<PreparedSshShellIntegration>,
        ready_marker: String,
        legacy_ready_marker: Option<String>,
    ) -> Self {
        let phase = if pending_integration.is_some() {
            SshShellIntegrationPhase::WaitInitial
        } else {
            SshShellIntegrationPhase::Normal
        };
        Self {
            phase,
            pending_integration,
            stripper: OscStripper::new(&ready_marker, legacy_ready_marker.as_deref()),
            suppress_started_at: None,
            suppressed_visible_bytes: 0,
            suppressed_rx_bytes: 0,
            suppressed_rx_chunks: 0,
            last_diagnostic_at: None,
            last_visible_byte: None,
            pending_line_restore: false,
            relay_unavailable: false,
        }
    }

    pub(super) fn is_normal(&self) -> bool {
        self.phase == SshShellIntegrationPhase::Normal
    }

    pub(super) fn is_suppressing(&self) -> bool {
        self.phase == SshShellIntegrationPhase::Suppressing
    }

    pub(super) fn is_waiting_initial(&self) -> bool {
        self.phase == SshShellIntegrationPhase::WaitInitial
    }

    pub(super) fn should_inject_on_initial_delay(&self) -> bool {
        self.phase == SshShellIntegrationPhase::WaitInitial && self.pending_integration.is_some()
    }

    pub(super) fn take_pending_integration(&mut self) -> Option<PreparedSshShellIntegration> {
        self.pending_integration.take()
    }

    pub(super) fn begin_suppression(&mut self) {
        self.phase = SshShellIntegrationPhase::Suppressing;
        self.suppress_started_at = Some(Instant::now());
        self.suppressed_visible_bytes = 0;
        self.suppressed_rx_bytes = 0;
        self.suppressed_rx_chunks = 0;
        self.last_diagnostic_at = None;
        self.pending_line_restore = false;
    }

    pub(super) fn apply_upload_outcome(
        &mut self,
        outcome: ScriptUploadOutcome,
        integration: PreparedSshShellIntegration,
    ) -> Vec<u8> {
        let script = if outcome.success {
            integration.uploaded_script(&outcome.remote_path, &outcome.remote_dir)
        } else {
            integration.inline_script()
        };
        self.begin_suppression();
        script
    }

    pub(super) fn force_normal_after_timeout(&mut self) -> SshIntegrationOutput {
        let flushed = self.stripper.flush();
        let elapsed_ms = self
            .suppress_started_at
            .map(|started| started.elapsed().as_millis())
            .unwrap_or_default();
        tracing::warn!(
            elapsed_ms,
            suppressed_rx_bytes = self.suppressed_rx_bytes,
            suppressed_rx_chunks = self.suppressed_rx_chunks,
            suppressed_visible_bytes = self.suppressed_visible_bytes,
            buffered_osc_bytes = flushed.len(),
            "shell integration timed out; releasing queued terminal input"
        );
        self.relay_unavailable = true;
        self.force_normal();
        SshIntegrationOutput::default()
    }

    fn timeout_expired(&self) -> bool {
        self.phase == SshShellIntegrationPhase::Suppressing
            && self
                .suppress_started_at
                .is_some_and(|started_at| started_at.elapsed() >= SSH_INTEGRATION_TIMEOUT)
    }

    fn force_normal(&mut self) {
        self.phase = SshShellIntegrationPhase::Normal;
        self.suppress_started_at = None;
        self.pending_integration = None;
        self.suppressed_visible_bytes = 0;
        self.suppressed_rx_bytes = 0;
        self.suppressed_rx_chunks = 0;
        self.last_diagnostic_at = None;
    }

    pub(super) fn filter_output(&mut self, bytes: &[u8]) -> SshIntegrationOutput {
        let mut output = self.filter_output_inner(bytes);
        // The injection echo was suppressed, including the line break that
        // normally moves the first post-injection prompt to column zero. If
        // the initial prompt was already visible, clear that stale line
        // before forwarding the first post-ready bytes. A bare LF is not
        // enough here because terminal LF advances the row while retaining
        // the current column. Keep an identical shell-provided prefix from
        // being duplicated, since several shells already emit it while
        // repainting their prompt.
        if self.pending_line_restore && !output.visible.is_empty() {
            if !output.visible.starts_with(LINE_RESTORE_PREFIX) {
                let mut restored =
                    Vec::with_capacity(LINE_RESTORE_PREFIX.len() + output.visible.len());
                restored.extend_from_slice(LINE_RESTORE_PREFIX);
                restored.extend_from_slice(&output.visible);
                output.visible = restored;
            }
            self.pending_line_restore = false;
        }
        if let Some(&last) = output.visible.last() {
            self.last_visible_byte = Some(last);
        }
        output
    }

    fn filter_output_inner(&mut self, bytes: &[u8]) -> SshIntegrationOutput {
        match self.phase {
            SshShellIntegrationPhase::Normal => self.stripper.push(bytes).into_output(),
            SshShellIntegrationPhase::WaitInitial => self.stripper.push(bytes).into_output(),
            SshShellIntegrationPhase::Suppressing => {
                if self.timeout_expired() {
                    self.force_normal_after_timeout();
                    return self.stripper.push(bytes).into_output();
                }
                self.suppressed_rx_bytes = self.suppressed_rx_bytes.saturating_add(bytes.len());
                self.suppressed_rx_chunks = self.suppressed_rx_chunks.saturating_add(1);
                let result = self.stripper.push(bytes);
                let cwd_paths = result.cwd_paths;
                let accepted_commands = result.accepted_commands;
                let shell_identities = result.shell_identities;
                if result.ready {
                    self.relay_unavailable = self.stripper.relay_unavailable;
                    let visible = result.visible_after_ready;
                    // Ready releases the suppression; if the last visible
                    // byte left the cursor mid-line (e.g. a pre-injection
                    // prompt), the post-injection prompt tail must first
                    // clear that stale line so the new prompt replaces the
                    // old one (see filter_output).
                    self.pending_line_restore =
                        matches!(self.last_visible_byte, Some(b) if b != b'\r' && b != b'\n');
                    self.force_normal();
                    SshIntegrationOutput {
                        visible,
                        cwd_paths,
                        accepted_commands,
                        shell_identities,
                    }
                } else {
                    self.suppressed_visible_bytes = self
                        .suppressed_visible_bytes
                        .saturating_add(result.visible.len())
                        .min(SUPPRESSED_OUTPUT_LIMIT);
                    let now = Instant::now();
                    if self.suppress_started_at.is_some_and(|started| {
                        now.saturating_duration_since(started) >= SUPPRESSION_DIAGNOSTIC_INITIAL
                    }) && self.last_diagnostic_at.is_none_or(|last| {
                        now.saturating_duration_since(last) >= SUPPRESSION_DIAGNOSTIC_INTERVAL
                    }) {
                        self.last_diagnostic_at = Some(now);
                        tracing::info!(
                            suppressed_rx_bytes = self.suppressed_rx_bytes,
                            suppressed_rx_chunks = self.suppressed_rx_chunks,
                            suppressed_visible_bytes = self.suppressed_visible_bytes,
                            "SSH shell integration still suppressing startup output"
                        );
                    }
                    SshIntegrationOutput {
                        visible: Vec::new(),
                        cwd_paths,
                        accepted_commands,
                        shell_identities,
                    }
                }
            }
        }
    }
}

pub(super) struct ScriptUploadOutcome {
    remote_dir: String,
    remote_path: String,
    success: bool,
}

impl ScriptUploadOutcome {
    pub(super) fn failed() -> Self {
        Self {
            remote_dir: String::new(),
            remote_path: String::new(),
            success: false,
        }
    }
}

pub(super) async fn upload_integration_script(
    handle: std::sync::Arc<SshShellHandle>,
    script: Vec<u8>,
    mut cancel: tokio::sync::oneshot::Receiver<()>,
) -> ScriptUploadOutcome {
    let remote_dir = format!("/tmp/.nyaterm_inj_{}", uuid::Uuid::new_v4().simple());
    let remote_path = format!("{remote_dir}/script.sh");
    let deadline = tokio::time::Instant::now() + SSH_INJECTION_UPLOAD_TIMEOUT;

    let open_channel = async {
        match handle.as_ref() {
            SshShellHandle::Dedicated(h) => h.channel_open_session().await,
            SshShellHandle::Multiplexed(h) => {
                let h = h.lock().await;
                h.channel_open_session().await
            }
        }
    };

    let mut exec_ch = match tokio::select! {
        _ = &mut cancel => None,
        result = tokio::time::timeout_at(deadline, open_channel) => {
            result.ok().and_then(Result::ok)
        }
    } {
        Some(channel) => channel,
        None => return ScriptUploadOutcome::failed(),
    };

    // The UUID makes collisions impractical, while mkdir without -p is the
    // exclusive creation step: an existing file, directory, or symlink makes
    // the upload fail instead of being followed. The restrictive umask and
    // 0700 directory keep the script private even before chmod runs.
    let cmd = format!(
        "umask 077; mkdir -m 700 '{dir}' || exit 1; \
         trap 'rm -rf \"{dir}\"; exit 1' HUP INT TERM; \
         cat > '{path}' && chmod 700 '{path}' || {{ rm -rf '{dir}'; exit 1; }}",
        dir = remote_dir,
        path = remote_path,
    );

    let upload = async {
        exec_ch.exec(true, cmd.into_bytes()).await?;
        exec_ch.data_bytes(script).await?;
        exec_ch.eof().await?;

        let mut exit_status = None;
        while let Some(msg) = exec_ch.wait().await {
            match msg {
                ChannelMsg::ExitStatus {
                    exit_status: status,
                } => exit_status = Some(status),
                ChannelMsg::Close => break,
                _ => {}
            }
        }
        Ok::<bool, anyhow::Error>(exit_status.unwrap_or(0) == 0)
    };

    let success = tokio::select! {
        _ = &mut cancel => false,
        result = tokio::time::timeout_at(deadline, upload) => {
            match result {
                Ok(Ok(success)) => success,
                Ok(Err(_)) | Err(_) => false,
            }
        }
    };

    // Keep the channel owned by this task outside the timeout/cancellation
    // future so both paths can explicitly close it. This is important for
    // multiplexed connections, where dropping a plain russh::Channel does not
    // close the remote channel or terminate a blocked `cat` process.
    let _ = tokio::time::timeout(SSH_INJECTION_CHANNEL_CLOSE_TIMEOUT, exec_ch.close()).await;

    ScriptUploadOutcome {
        remote_dir,
        remote_path,
        success,
    }
}

impl OscResult {
    fn into_output(self) -> SshIntegrationOutput {
        SshIntegrationOutput {
            visible: self.visible,
            cwd_paths: self.cwd_paths,
            accepted_commands: self.accepted_commands,
            shell_identities: self.shell_identities,
        }
    }
}

pub(super) async fn detect_ssh_shell_type(
    handle: &SshShellHandle,
    timeout_ms: u64,
) -> Option<ShellKind> {
    let timeout_ms = timeout_ms.clamp(100, 60_000);
    let command = r#"printf '%s\n' "$SHELL"; ps -p $$ -o comm= 2>/dev/null || true"#;
    tokio::time::timeout(Duration::from_millis(timeout_ms), async {
        let channel = open_ssh_exec_channel(handle, command).await.ok()?;
        let output = collect_ssh_exec_stdout(channel).await;
        let kind = ShellKind::from_name(output.trim());
        (kind != ShellKind::Unknown).then_some(kind)
    })
    .await
    .ok()
    .flatten()
}

pub(super) async fn build_ssh_shell_integration_script(
    handle: &SshShellHandle,
    shell: ShellKind,
    ready_marker: &str,
    terminal_shell_integration: bool,
    cwd_follow_mode: super::SftpCwdFollowMode,
    timeout_ms: u64,
) -> Option<PreparedSshShellIntegration> {
    let mode = if terminal_shell_integration {
        ShellIntegrationMode::Full
    } else {
        ShellIntegrationMode::CwdOnly
    };
    match cwd_follow_mode {
        super::SftpCwdFollowMode::Off => terminal_shell_integration
            .then(|| prepare_shell_integration(shell, ready_marker, mode))
            .flatten(),
        super::SftpCwdFollowMode::ShellIntegration => {
            prepare_shell_integration(shell, ready_marker, mode)
        }
        super::SftpCwdFollowMode::RcFile => {
            match install_remote_shell_integration(handle, shell, timeout_ms).await {
                Ok(()) => prepare_activation(shell, ready_marker, mode),
                Err(_error) => prepare_shell_integration(shell, ready_marker, mode),
            }
        }
    }
}

async fn open_ssh_exec_channel(
    handle: &SshShellHandle,
    command: &str,
) -> anyhow::Result<russh::Channel<client::Msg>> {
    match handle {
        SshShellHandle::Dedicated(handle) => open_ssh_exec_channel_on_handle(handle, command).await,
        SshShellHandle::Multiplexed(handle) => {
            let handle = handle.lock().await;
            open_ssh_exec_channel_on_handle(&handle, command).await
        }
    }
}

async fn open_ssh_exec_channel_on_handle(
    handle: &client::Handle<SshClientHandler>,
    command: &str,
) -> anyhow::Result<russh::Channel<client::Msg>> {
    let channel = handle.channel_open_session().await?;
    channel.exec(true, command.as_bytes().to_vec()).await?;
    Ok(channel)
}

async fn collect_ssh_exec_stdout(mut channel: russh::Channel<client::Msg>) -> String {
    let mut output = String::new();
    while let Some(message) = channel.wait().await {
        match message {
            ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. } => {
                output.push_str(&String::from_utf8_lossy(&data));
            }
            ChannelMsg::Close | ChannelMsg::Eof => break,
            _ => {}
        }
    }
    let _ = channel.close().await;
    output
}

async fn exec_remote_command(
    handle: &SshShellHandle,
    command: &str,
    timeout_ms: u64,
) -> anyhow::Result<String> {
    let timeout_ms = timeout_ms.clamp(100, 60_000);
    tokio::time::timeout(Duration::from_millis(timeout_ms), async {
        let mut channel = open_ssh_exec_channel(handle, command).await?;
        let mut output = String::new();
        let mut exit_status = None;
        while let Some(message) = channel.wait().await {
            match message {
                ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. } => {
                    output.push_str(&String::from_utf8_lossy(&data));
                }
                ChannelMsg::ExitStatus {
                    exit_status: status,
                } => exit_status = Some(status),
                ChannelMsg::Close | ChannelMsg::Eof => break,
                _ => {}
            }
        }
        let _ = channel.close().await;
        match exit_status.unwrap_or(0) {
            0 => Ok(output),
            status => anyhow::bail!("remote command exited with status {status}: {output}"),
        }
    })
    .await
    .map_err(|_| anyhow::anyhow!("remote command timed out"))?
}

pub(super) fn build_ssh_ready_marker(session_id: &str) -> String {
    format!("\x1b]7777;NyaTermReady:{session_id}\x07")
}

pub(super) fn build_legacy_ssh_ready_marker(ready_marker: &str) -> Option<String> {
    let inner = marker_inner(ready_marker);
    let session_id = inner.strip_prefix(READY_MARKER_PREFIX)?;
    Some(format!("\x1b]{LEGACY_READY_MARKER_PREFIX}{session_id}\x07"))
}

fn ready_printf(marker: &str) -> String {
    marker
        .replace('\\', "\\\\")
        .replace('\x1b', "\\033")
        .replace('\x07', "\\007")
        .replace('\'', "'\\''")
}

#[cfg(test)]
pub(super) fn ssh_shell_injection_script(
    shell: ShellKind,
    ready_marker: &str,
    mode: ShellIntegrationMode,
) -> Option<String> {
    prepare_shell_integration(shell, ready_marker, mode).map(|integration| {
        String::from_utf8(integration.inline_script()).expect("shell script utf8")
    })
}

pub(super) fn prepare_shell_integration(
    shell: ShellKind,
    ready_marker: &str,
    mode: ShellIntegrationMode,
) -> Option<PreparedSshShellIntegration> {
    let payload = match mode {
        ShellIntegrationMode::Full => persistent_script(shell)?,
        ShellIntegrationMode::CwdOnly => cwd_only_script(shell)?,
    };
    Some(PreparedSshShellIntegration::new(
        shell,
        mode,
        ready_marker,
        bind_file_context(shell, payload),
    ))
}

/// Each installation gets a distinct binding, including reconnects using the
/// same desktop session id. This shell-local variable is never exported or
/// written into the persistent RC script. It is evidence, not authentication.
pub(super) fn bind_file_context(shell: ShellKind, script: &str) -> String {
    let binding = uuid::Uuid::new_v4().simple().to_string();
    let assignment = match shell {
        ShellKind::Fish => format!("set -g __nyaterm_file_binding {binding}"),
        _ => format!("__nyaterm_file_binding={binding}"),
    };
    format!("{assignment}\n{script}")
}

fn wrap_shell_integration_payload(
    shell: ShellKind,
    mode: ShellIntegrationMode,
    ready_marker: &str,
    payload: &str,
    docker_relay: bool,
) -> Option<String> {
    let ready = ready_printf(ready_marker);
    let install_arg = mode.install_arg();
    let fish_payload;
    let payload = if shell == ShellKind::Fish {
        fish_payload = prefix_physical_lines(payload, ' ');
        fish_payload.as_str()
    } else {
        payload
    };
    // Bash records each top-level definition from a multiline PTY write separately. Keep the
    // guard start and finish on single physical lines so history is disabled between them.
    let prefix = match shell {
        ShellKind::Bash => {
            " if [[ -o history ]]; then NYATERM_INJ_HISTORY_WAS_ENABLED=1; NYATERM_PRUNE_HISTORY=1; else unset NYATERM_INJ_HISTORY_WAS_ENABLED NYATERM_PRUNE_HISTORY; fi; NYATERM_LAST_HISTCMD=\"${HISTCMD-}\"; export NYATERM_INJ=1; set +o history\n"
        }
        // The first physical line pushes an anonymous in-memory history list.
        // Record its status only on the next line, after history has switched, so
        // injection variables never enter the user's original history.
        ShellKind::Zsh => " fc -p\n NYATERM_INJ_HISTORY_PUSHED=$?; export NYATERM_INJ=1;\n",
        ShellKind::Fish => " set -gx NYATERM_INJ 1\n",
        ShellKind::PosixSh | ShellKind::Unknown => return None,
    };
    let suffix = match shell {
        ShellKind::Bash => {
            // Sourced files do not inherit DEBUG. Chain standard bash-preexec
            // only here, at the interactive top level, preserving custom traps.
            let chain = if docker_relay {
                r#"if [ -n "${bash_preexec_imported:-}" ] && [ -z "${NYATERM_BASH_HOOKS_READY:-}" ]; then
  case "$(trap -p DEBUG)" in
    "trap -- '__bp_preexec_invoke_exec \"\$_\"' DEBUG") trap '__nyaterm_relay_debug "$_"' DEBUG ;;
    *) __nyaterm_relay_unsupported=1 ;;
  esac
fi
"#
            } else {
                ""
            };
            let install = if docker_relay {
                let failed = ready.replace("\\007", ";relay-unavailable\\007");
                format!(
                    "if ! __nyaterm_install_prompt {install_arg} 2>/dev/null || [ -n \"${{__nyaterm_relay_unsupported:-}}\" ]; then printf '{failed}'; fi"
                )
            } else {
                format!("__nyaterm_install_prompt {install_arg} 2>/dev/null || true")
            };
            format!(
                "\n{chain}if [ -n \"${{NYATERM_INJ_HISTORY_WAS_ENABLED:-}}\" ]; then set -o history; __nyaterm_prune_history; else unset NYATERM_PRUNE_HISTORY; fi; unset NYATERM_INJ_HISTORY_WAS_ENABLED; {install}; printf '{ready}'\n"
            )
        }
        // The ready marker must be emitted before `fc -P`: a failed pop aborts the
        // remainder of its physical line, which previously swallowed the marker and
        // stalled startup for the full integration timeout. The guarded pop must
        // also stay on the marker's physical line: the shell echoes each injected
        // line before executing it, so a trailing cleanup line would be echoed
        // after the marker is already visible and leak into the terminal (#1235).
        ShellKind::Zsh => format!(
            "\n__nyaterm_install_prompt {install_arg} 2>/dev/null || true\nprintf '{ready}'; if [ \"${{NYATERM_INJ_HISTORY_PUSHED:-1}}\" = 0 ]; then unset NYATERM_INJ_HISTORY_PUSHED NYATERM_INJ; fc -P 2>/dev/null; else unset NYATERM_INJ_HISTORY_PUSHED NYATERM_INJ; fi\n"
        ),
        ShellKind::Fish => format!(
            "\n __nyaterm_install_prompt {install_arg} 2>/dev/null; or true\n printf '{ready}'\n"
        ),
        ShellKind::PosixSh | ShellKind::Unknown => return None,
    };
    Some(format!("{prefix}{payload}{suffix}"))
}

fn prefix_physical_lines(value: &str, prefix: char) -> String {
    let mut prefixed = String::with_capacity(value.len() + value.lines().count());
    for line in value.split_inclusive('\n') {
        prefixed.push(prefix);
        prefixed.push_str(line);
    }
    prefixed
}

#[cfg(test)]
pub(super) fn activation_script(
    shell: ShellKind,
    ready_marker: &str,
    mode: ShellIntegrationMode,
) -> Option<String> {
    prepare_activation(shell, ready_marker, mode).map(|integration| {
        String::from_utf8(integration.inline_script()).expect("shell script utf8")
    })
}

fn prepare_activation(
    shell: ShellKind,
    ready_marker: &str,
    mode: ShellIntegrationMode,
) -> Option<PreparedSshShellIntegration> {
    let script_path = persistent_script_path(shell)?;
    let payload = match shell {
        ShellKind::Bash | ShellKind::Zsh => {
            format!("[ -r \"{script_path}\" ] && . \"{script_path}\"")
        }
        ShellKind::Fish => format!("if test -r \"{script_path}\"\n source \"{script_path}\"\nend"),
        ShellKind::PosixSh | ShellKind::Unknown => return None,
    };
    Some(PreparedSshShellIntegration::new(
        shell,
        mode,
        ready_marker,
        bind_file_context(shell, &payload),
    ))
}

pub(super) fn persistent_script(shell: ShellKind) -> Option<&'static str> {
    match shell {
        ShellKind::Bash => Some(BASH_PERSISTENT_SCRIPT),
        ShellKind::Zsh => Some(ZSH_PERSISTENT_SCRIPT),
        ShellKind::Fish => Some(FISH_PERSISTENT_SCRIPT),
        ShellKind::PosixSh | ShellKind::Unknown => None,
    }
}

fn cwd_only_script(shell: ShellKind) -> Option<&'static str> {
    match shell {
        ShellKind::Bash => Some(BASH_CWD_ONLY_SCRIPT),
        ShellKind::Zsh => Some(ZSH_CWD_ONLY_SCRIPT),
        ShellKind::Fish => Some(FISH_CWD_ONLY_SCRIPT),
        ShellKind::PosixSh | ShellKind::Unknown => None,
    }
}

fn persistent_script_path(shell: ShellKind) -> Option<&'static str> {
    match shell {
        ShellKind::Bash => Some("$HOME/.config/nyaterm/shell-integration.bash"),
        ShellKind::Zsh => Some("$HOME/.config/nyaterm/shell-integration.zsh"),
        ShellKind::Fish => Some("$HOME/.config/nyaterm/shell-integration.fish"),
        ShellKind::PosixSh | ShellKind::Unknown => None,
    }
}

fn rc_file_path(shell: ShellKind) -> Option<&'static str> {
    match shell {
        ShellKind::Bash => Some("$HOME/.bashrc"),
        ShellKind::Zsh => Some("$HOME/.zshrc"),
        ShellKind::Fish => Some("$HOME/.config/fish/conf.d/nyaterm-shell-integration.fish"),
        ShellKind::PosixSh | ShellKind::Unknown => None,
    }
}

pub(super) const MANAGED_BLOCK_START: &str = "# >>> nyaterm shell integration >>>";
pub(super) const MANAGED_BLOCK_END: &str = "# <<< nyaterm shell integration <<<";

pub(super) fn rc_managed_block(shell: ShellKind) -> Option<String> {
    let source_path = persistent_script_path(shell)?;
    let body = match shell {
        ShellKind::Bash | ShellKind::Zsh => format!(
            "if [ -r \"{}\" ]; then\n  . \"{}\"\nfi",
            source_path, source_path
        ),
        ShellKind::Fish => format!(
            "if test -r \"{}\"\n  source \"{}\"\nend",
            source_path, source_path
        ),
        ShellKind::PosixSh | ShellKind::Unknown => return None,
    };
    Some(format!(
        "{MANAGED_BLOCK_START}\n{body}\n{MANAGED_BLOCK_END}"
    ))
}

impl crate::DockerShellEndpoint {
    /// Background exec has no interactive shell hooks. Only accept a literal
    /// argument list here, never interpolate caller-provided shell programs.
    pub fn automation_command(&self, command: &str) -> anyhow::Result<String> {
        use nyaterm_core::docker_command::{PullCommand, classify};
        anyhow::ensure!(
            matches!(
                classify(command),
                Some(PullCommand::Plain | PullCommand::Sudo)
            ),
            "unsupported relay command"
        );
        anyhow::ensure!(
            self.route.starts_with("/tmp/nyaterm-route-")
                && self.route.ends_with("/route")
                && self
                    .route
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"/-".contains(&b)),
            "invalid relay route"
        );
        let helper = include_str!("ssh_shell_integration/relay_sudo.sh").replace("\r\n", "\n");
        let args = command
            .split_ascii_whitespace()
            .map(sh_single_quote)
            .collect::<Vec<_>>()
            .join(" ");
        Ok(format!(
            "sh -c {} nyaterm {} --agent {args}",
            sh_single_quote(&helper),
            sh_single_quote(&self.route)
        ))
    }
}

fn sh_single_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn remote_install_command(shell: ShellKind) -> Option<String> {
    let script = persistent_script(shell)?;
    let block = rc_managed_block(shell)?;
    let script_path = persistent_script_path(shell)?;
    let rc_path = rc_file_path(shell)?;
    Some(format!(
        r#"set -eu
script_path={script_path}
rc_path={rc_path}
mkdir -p "$HOME/.config/nyaterm"
case "$rc_path" in */*) mkdir -p "${{rc_path%/*}}" ;; esac
script_tmp="${{script_path}}.tmp.$$"
cat > "$script_tmp" <<'NYATERM_SCRIPT_EOF'
{script}
NYATERM_SCRIPT_EOF
if [ ! -f "$script_path" ] || ! cmp -s "$script_tmp" "$script_path"; then
  mv "$script_tmp" "$script_path"
else
  rm -f "$script_tmp"
fi
block_tmp="${{script_path}}.block.$$"
cat > "$block_tmp" <<'NYATERM_BLOCK_EOF'
{block}
NYATERM_BLOCK_EOF
rc_tmp="${{rc_path}}.tmp.$$"
start={start}
end={end}
if [ -f "$rc_path" ] && grep -F "$start" "$rc_path" >/dev/null 2>&1 && grep -F "$end" "$rc_path" >/dev/null 2>&1; then
  NYATERM_BLOCK_FILE="$block_tmp" awk -v start="$start" -v end="$end" '
    $0 == start {{
      if (!done) {{
        while ((getline line < ENVIRON["NYATERM_BLOCK_FILE"]) > 0) print line
        close(ENVIRON["NYATERM_BLOCK_FILE"])
        done=1
      }}
      skip=1
      next
    }}
    $0 == end {{ skip=0; next }}
    !skip {{ print }}
    END {{
      if (!done) {{
        if (NR > 0) print ""
        while ((getline line < ENVIRON["NYATERM_BLOCK_FILE"]) > 0) print line
      }}
    }}
  ' "$rc_path" > "$rc_tmp"
else
  if [ -f "$rc_path" ]; then
    cat "$rc_path" > "$rc_tmp"
    if [ -s "$rc_tmp" ]; then printf '\n' >> "$rc_tmp"; fi
  else
    : > "$rc_tmp"
  fi
  cat "$block_tmp" >> "$rc_tmp"
fi
if [ ! -f "$rc_path" ] || ! cmp -s "$rc_tmp" "$rc_path"; then
  if [ -f "$rc_path" ] && [ ! -f "$rc_path.nyaterm.bak" ]; then
    cp "$rc_path" "$rc_path.nyaterm.bak" 2>/dev/null || true
  fi
  mv "$rc_tmp" "$rc_path"
else
  rm -f "$rc_tmp"
fi
rm -f "$block_tmp"
"#,
        script_path = script_path,
        rc_path = rc_path,
        script = script,
        block = block,
        start = sh_single_quote(MANAGED_BLOCK_START),
        end = sh_single_quote(MANAGED_BLOCK_END),
    ))
}

async fn install_remote_shell_integration(
    handle: &SshShellHandle,
    shell: ShellKind,
    timeout_ms: u64,
) -> anyhow::Result<()> {
    let Some(command) = remote_install_command(shell) else {
        anyhow::bail!("no persistent shell integration available for {shell:?}");
    };
    exec_remote_command(handle, &command, timeout_ms)
        .await
        .map(|_| ())
}

// Precmd/preexec plumbing is adapted from bash-preexec
// (https://github.com/rcaloras/bash-preexec, MIT), using the vendored subset
// validated by temp/tty7. NyaTerm-prefixed symbols avoid replacing an existing
// bash-preexec installation.
const BASH_PERSISTENT_SCRIPT: &str = r#"# nyaterm shell integration v2
__nyaterm_file_seq=0
__nyaterm_file_context(){
  local ret=$? pid=${BASHPID:-$$} home cwd
  [ -n "${__nyaterm_file_binding-}" ] || return "$ret"
  [ "${#HOME}" -le 1024 ] && [ "${#PWD}" -le 1024 ] || return "$ret"
  home=$(printf '%s' "$HOME" | command base64 | command tr -d '\r\n') || return "$ret"
  cwd=$(printf '%s' "$PWD" | command base64 | command tr -d '\r\n') || return "$ret"
  __nyaterm_file_seq=$((__nyaterm_file_seq + 1))
  printf '\033]7777;NyaTermFileContext;1;%s;%s;%s;%s;%s;%s\007' "$__nyaterm_file_binding" "$pid" "$EUID" "$__nyaterm_file_seq" "$home" "$cwd"
  return "$ret"
}
__nyaterm_host(){ command hostname 2>/dev/null || printf localhost; }
__nyaterm_prune_history(){
  [ -n "${NYATERM_PRUNE_HISTORY:-}" ] || return 0
  unset NYATERM_PRUNE_HISTORY
  local hline
  hline="$(HISTTIMEFORMAT= history 1 2>/dev/null || true)"
  case "$hline" in
    (*NYATERM_PRUNE_HISTORY*|*NYATERM_INJ*|*__nyaterm_install_prompt*|*NyaTermReady*)
      if [[ "$hline" =~ ^[[:space:]]*([0-9]+) ]]; then
        history -d "${BASH_REMATCH[1]}" 2>/dev/null || true
      fi
      ;;
  esac
  NYATERM_LAST_HISTCMD="${HISTCMD-}"
}
__nyaterm_emit_command(){
  local cmd="$1"
  [ -n "$cmd" ] || return 0
  if command -v base64 >/dev/null 2>&1; then
    local b64; b64="$(printf '%s' "$cmd" | command base64 | command tr -d '\r\n')"
    [ -n "$b64" ] && printf '\033]7777;NyaTermCommand:%s\007' "$b64"
  fi
}
__nyaterm_emit_history_command(){
  local histcmd="${HISTCMD-}"
  if [ -n "$histcmd" ] && [ "${NYATERM_LAST_HISTCMD-}" != "$histcmd" ]; then
    NYATERM_LAST_HISTCMD="$histcmd"
    local cmd; cmd="$(fc -ln -1 2>/dev/null)"
    __nyaterm_emit_command "$cmd"
  fi
}
__nyaterm_cwd_prompt(){
  local ret=$?
  [ -n "${NYATERM_BASH_CWD_READY:-}" ] || return "$ret"
  __nyaterm_prune_history
  __nyaterm_emit_history_command
  printf '\033]7;file://%s%s\007' "$(__nyaterm_host)" "${PWD//%/%25}"
  return "$ret"
}
__nyaterm_precmd_d(){
  local ret=$?
  if [ -n "${NYATERM_BASH_HOOKS_READY:-}" ] && [ -n "${__nyaterm_cmd_active:-}" ]; then
    printf '\033]133;D;%s\007' "$ret"
    unset __nyaterm_cmd_active
  fi
  return "$ret"
}
__nyaterm_prompt(){
  local ret=$?
  [ -n "${NYATERM_BASH_HOOKS_READY:-}" ] || return "$ret"
  __nyaterm_prune_history
  printf '\033]7;file://%s%s\007' "$(__nyaterm_host)" "${PWD//%/%25}"
  printf '\033]133;A\007'
  __nyaterm_file_context
  case "$PS1" in (*133\;B*) ;; (*) PS1="$PS1"'\[\033]133;B\007\]' ;; esac
  return "$ret"
}
__nyaterm_preexec(){
  [ -n "${NYATERM_BASH_HOOKS_READY:-}" ] || return 0
  [ -z "${__nyaterm_cmd_active:-}" ] || return 0
  local cmd="$1"
  [ -n "$cmd" ] || return 0
  __nyaterm_cmd_active=1
  __nyaterm_emit_command "$cmd"
  printf '\033]133;C\007'
}
__nyaterm_array_contains(){
  local needle="$1" candidate
  shift
  for candidate; do [ "$candidate" = "$needle" ] && return 0; done
  return 1
}
__nyaterm_hook_arrays_writable(){
  local var decl
  for var; do
    decl="$(declare -p "$var" 2>/dev/null)" || return 1
    [[ "$decl" =~ ^declare\ -[^[:space:]]*a[^[:space:]]*\  ]] || return 1
    [[ ! "$decl" =~ ^declare\ -[^[:space:]]*r[^[:space:]]*\  ]] || return 1
  done
}
__nyaterm_register_full_hooks(){
  __nyaterm_array_contains __nyaterm_precmd_d "${precmd_functions[@]}" \
    || precmd_functions=(__nyaterm_precmd_d "${precmd_functions[@]}")
  __nyaterm_array_contains __nyaterm_prompt "${precmd_functions[@]}" \
    || precmd_functions+=(__nyaterm_prompt)
  __nyaterm_array_contains __nyaterm_preexec "${preexec_functions[@]}" \
    || preexec_functions+=(__nyaterm_preexec)
}
__nya_bp_require_not_readonly(){
  local var
  for var; do
    if ! ( unset "$var" 2>/dev/null ); then return 1; fi
  done
}
__nya_bp_trim_whitespace(){
  local var=${1:?} text=${2:-}
  text="${text#"${text%%[![:space:]]*}"}"
  text="${text%"${text##*[![:space:]]}"}"
  printf -v "$var" '%s' "$text"
}
__nya_bp_sanitize_string(){
  local var=${1:?} text=${2:-} sanitized
  __nya_bp_trim_whitespace sanitized "$text"
  sanitized=${sanitized%;}; sanitized=${sanitized#;}
  __nya_bp_trim_whitespace sanitized "$sanitized"
  printf -v "$var" '%s' "$sanitized"
}
__nya_bp_set_ret_value(){ return ${1:+"$1"}; }
__nya_bp_interactive_mode(){ __nya_bp_preexec_interactive_mode=on; }
__nya_bp_precmd_invoke_cmd(){
  __nya_bp_last_ret_value="$?" NYATERM_BP_PIPESTATUS=("${PIPESTATUS[@]}")
  if (( __nya_bp_inside_precmd > 0 )); then return; fi
  local __nya_bp_inside_precmd=1 precmd_function
  for precmd_function in "${precmd_functions[@]}"; do
    if type -t "$precmd_function" >/dev/null; then
      __nya_bp_set_ret_value "$__nya_bp_last_ret_value" "$__nya_bp_last_argument"
      "$precmd_function"
    fi
  done
  __nya_bp_set_ret_value "$__nya_bp_last_ret_value"
}
__nya_bp_in_prompt_command(){
  local prompt_command_array IFS=$'\n;'
  read -rd '' -a prompt_command_array <<< "${PROMPT_COMMAND[*]:-}"
  local trimmed_arg command trimmed_command
  __nya_bp_trim_whitespace trimmed_arg "${1:-}"
  for command in "${prompt_command_array[@]:-}"; do
    __nya_bp_trim_whitespace trimmed_command "$command"
    [ "$trimmed_command" = "$trimmed_arg" ] && return 0
  done
  return 1
}
__nya_bp_preexec_invoke_exec(){
  __nya_bp_last_argument="${1:-}"
  if (( __nya_bp_inside_preexec > 0 )); then return; fi
  local __nya_bp_inside_preexec=1
  # Route admission must precede history capture, even with HISTSIZE=0.
  if [ -n "${__nya_bp_preexec_interactive_mode:-}" ] && declare -F __nyaterm_relay_refresh >/dev/null; then
    __nyaterm_relay_refresh
  fi
  [ -t 1 ] || return
  [ -z "${COMP_LINE:-}" ] || return
  [ -z "${READLINE_LINE+x}" ] || return
  if [ -z "${__nya_bp_preexec_interactive_mode:-}" ]; then
    return
  elif [ "${BASH_SUBSHELL:-0}" -eq 0 ]; then
    __nya_bp_preexec_interactive_mode=
  fi
  if __nya_bp_in_prompt_command "${BASH_COMMAND:-}"; then
    __nya_bp_preexec_interactive_mode=
    return
  fi
  local this_command
  this_command=$(LC_ALL=C HISTTIMEFORMAT='' builtin history 1 | sed '1 s/^ *[0-9][0-9]*[* ] //')
  [ -n "$this_command" ] || return
  local preexec_function preexec_ret=0 function_ret
  for preexec_function in "${preexec_functions[@]:-}"; do
    if type -t "$preexec_function" >/dev/null; then
      __nya_bp_set_ret_value "${__nya_bp_last_ret_value:-}"
      "$preexec_function" "$this_command"
      function_ret=$?
      [ "$function_ret" -eq 0 ] || preexec_ret=$function_ret
    fi
  done
  __nya_bp_set_ret_value "$preexec_ret" "$__nya_bp_last_argument"
}
__nya_bp_install(){
  case "${PROMPT_COMMAND[*]:-}" in (*__nya_bp_precmd_invoke_cmd*|*__nya_bp_precmd_hook*) return 1 ;; esac
  trap '__nya_bp_preexec_invoke_exec "$_"' DEBUG || return 1
  local prior_trap
  prior_trap=$(sed "s/[^']*'\(.*\)'[^']*/\1/" <<<"${__nya_bp_trap_string:-}")
  unset __nya_bp_trap_string
  if [ -n "$prior_trap" ]; then
    eval '__nya_bp_original_debug_trap(){ '"$prior_trap"'; }'
    preexec_functions+=(__nya_bp_original_debug_trap)
  fi
  local decl precmd_hook=__nya_bp_precmd_invoke_cmd interactive_hook=__nya_bp_interactive_mode
  decl="$(declare -p PROMPT_COMMAND 2>/dev/null || true)"
  if [[ "$decl" =~ ^declare\ -[^[:space:]]*x ]]; then
    __nya_bp_precmd_hook=$precmd_hook || return 1
    __nya_bp_interactive_hook=$interactive_hook || return 1
    export -n __nya_bp_precmd_hook __nya_bp_interactive_hook || return 1
    precmd_hook='${__nya_bp_precmd_hook-$(exit $?)}'
    interactive_hook='${__nya_bp_interactive_hook-$(exit $?)}'
  fi
  if [[ "$decl" =~ ^declare\ -[^[:space:]]*a[^[:space:]]*\ PROMPT_COMMAND= ]]; then
    local -a existing_prompt_commands=()
    local existing
    for existing in "${PROMPT_COMMAND[@]}"; do
      [ "$existing" = "$__nya_bp_install_string" ] || existing_prompt_commands+=("$existing")
    done
    PROMPT_COMMAND=("$precmd_hook" "${existing_prompt_commands[@]}" "$interactive_hook")
  else
    local existing_prompt_command="${PROMPT_COMMAND:-}"
    existing_prompt_command="${existing_prompt_command//$__nya_bp_install_string/:}"
    existing_prompt_command="${existing_prompt_command//$'\n':$'\n'/$'\n'}"
    existing_prompt_command="${existing_prompt_command//$'\n':;/$'\n'}"
    __nya_bp_sanitize_string existing_prompt_command "$existing_prompt_command"
    [ "${existing_prompt_command:-:}" = : ] && existing_prompt_command=
    PROMPT_COMMAND="$precmd_hook${existing_prompt_command:+$'\n'$existing_prompt_command}"$'\n'"$interactive_hook"
  fi
  NYATERM_BASH_HOOKS_READY=1
  unset NYATERM_BASH_INSTALL_PENDING
  __nya_bp_precmd_invoke_cmd
  __nya_bp_interactive_mode
}
__nya_bp_install_after_session_init(){
  __nya_bp_require_not_readonly PROMPT_COMMAND HISTCONTROL HISTTIMEFORMAT || return 1
  local decl sanitized_prompt_command
  decl="$(declare -p PROMPT_COMMAND 2>/dev/null || true)"
  if [[ "$decl" =~ ^declare\ -[^[:space:]]*a[^[:space:]]*\ PROMPT_COMMAND= ]]; then
    PROMPT_COMMAND+=("$__nya_bp_install_string")
  else
    __nya_bp_sanitize_string sanitized_prompt_command "${PROMPT_COMMAND:-}"
    PROMPT_COMMAND="${sanitized_prompt_command:+$sanitized_prompt_command$'\n'}${__nya_bp_install_string}"
  fi
}
__nyaterm_install_cwd(){
  [ -n "${NYATERM_BASH_CWD_READY:-}" ] && return 0
  local decl hook
  decl="$(declare -p PROMPT_COMMAND 2>/dev/null || true)"
  [[ ! "$decl" =~ ^declare\ -[^[:space:]]*r ]] || return 1
  if [[ "$decl" =~ ^declare\ -[^[:space:]]*a[^[:space:]]*\ PROMPT_COMMAND= ]]; then
    for hook in "${PROMPT_COMMAND[@]}"; do
      [ "$hook" = __nyaterm_cwd_prompt ] && { NYATERM_BASH_CWD_READY=1; return 0; }
    done
    PROMPT_COMMAND=(__nyaterm_cwd_prompt "${PROMPT_COMMAND[@]}")
  else
    hook=__nyaterm_cwd_prompt
    if [[ "$decl" =~ ^declare\ -[^[:space:]]*x ]]; then
      __nyaterm_cwd_prompt_hook=$hook || return 1
      export -n __nyaterm_cwd_prompt_hook || return 1
      hook='${__nyaterm_cwd_prompt_hook-$(exit $?)}'
    fi
    case "${PROMPT_COMMAND-}" in
      (*__nyaterm_cwd_prompt*) ;;
      (*) PROMPT_COMMAND="$hook${PROMPT_COMMAND:+; $PROMPT_COMMAND}" ;;
    esac
  fi
  NYATERM_BASH_CWD_READY=1
}
__nyaterm_install_full(){
  [ -n "${NYATERM_BASH_HOOKS_READY:-}" ] && return 0
  [ -n "${NYATERM_BASH_INSTALL_PENDING:-}" ] && return 0
  if [ -n "${bash_preexec_imported:-}" ]; then
    __nyaterm_hook_arrays_writable precmd_functions preexec_functions || return 1
    __nyaterm_register_full_hooks
    NYATERM_BASH_HOOKS_READY=1
    return 0
  fi
  command -v sed >/dev/null 2>&1 || return 1
  __nya_bp_require_not_readonly \
    PROMPT_COMMAND HISTCONTROL HISTTIMEFORMAT precmd_functions preexec_functions || return 1
  bash_preexec_imported=defined
  declare -ga precmd_functions preexec_functions
  __nya_bp_last_ret_value="$?"
  __nya_bp_last_argument="$_"
  __nya_bp_inside_precmd=0
  __nya_bp_inside_preexec=0
  __nya_bp_preexec_interactive_mode=
  # Child shells must not execute our deferred installer.
  __nya_bp_install_payload=$'__nya_bp_trap_string="$(trap -p DEBUG)"\ntrap - DEBUG\n__nya_bp_install'
  export -n __nya_bp_install_payload || return 1
  __nya_bp_install_string='eval "${__nya_bp_install_payload-:}"'
  __nyaterm_register_full_hooks
  NYATERM_BASH_INSTALL_PENDING=1
  __nya_bp_install_after_session_init || { unset NYATERM_BASH_INSTALL_PENDING; return 1; }
}
__nyaterm_install_prompt(){
  NYATERM_LAST_HISTCMD="${HISTCMD-}"
  case "${1:-full}" in
    (full) __nyaterm_install_full ;;
    (cwd) __nyaterm_install_cwd ;;
    (*) return 1 ;;
  esac
}
"#;

// `__nyaterm_line_init` exists for prompt frameworks (powerlevel10k, ...) that
// rebuild PS1 after our precmd hook and drop the B mark appended there.
// line-init runs once the prompt is drawn, where the input starts, so it emits
// the mark when PS1 no longer carries it. No comments inside the script: it is
// delivered as injected shell input.
const ZSH_PERSISTENT_SCRIPT: &str = r#"# nyaterm shell integration v2
__nyaterm_file_seq=0
__nyaterm_file_context(){
  local ret=$? pid=${BASHPID:-$$} home cwd
  [ -n "${__nyaterm_file_binding-}" ] || return "$ret"
  [ "${#HOME}" -le 1024 ] && [ "${#PWD}" -le 1024 ] || return "$ret"
  home=$(printf '%s' "$HOME" | command base64 | command tr -d '\r\n') || return "$ret"
  cwd=$(printf '%s' "$PWD" | command base64 | command tr -d '\r\n') || return "$ret"
  __nyaterm_file_seq=$((__nyaterm_file_seq + 1))
  printf '\033]7777;NyaTermFileContext;1;%s;%s;%s;%s;%s;%s\007' "$__nyaterm_file_binding" "$pid" "$EUID" "$__nyaterm_file_seq" "$home" "$cwd"
  return "$ret"
}
__nyaterm_host(){ command hostname 2>/dev/null || printf localhost; }
__nyaterm_emit_command(){
  if [ -n "$1" ] && command -v base64 >/dev/null 2>&1; then
    local b64; b64="$(printf '%s' "$1" | command base64 | command tr -d '\r\n')"
    [ -n "$b64" ] && printf '\033]7777;NyaTermCommand:%s\007' "$b64"
  fi
}
__nyaterm_cwd_prompt(){
  [ -n "${NYATERM_ZSH_CWD_READY:-}" ] || return 0
  printf '\033]7;file://%s%s\007' "$(__nyaterm_host)" "${PWD//\%/%25}"
}
__nyaterm_cwd_preexec(){
  [ -n "${NYATERM_ZSH_CWD_READY:-}" ] || return 0
  __nyaterm_emit_command "$1"
}
__nyaterm_precmd_d(){
  local ret=$?
  [ -n "${NYATERM_ZSH_HOOKS_READY:-}" ] || return "$ret"
  if [ -n "${__nyaterm_cmd_active:-}" ]; then
    printf '\033]133;D;%s\007' "$ret"
    unset __nyaterm_cmd_active
  fi
  return "$ret"
}
__nyaterm_prompt(){
  [ -n "${NYATERM_ZSH_HOOKS_READY:-}" ] || return 0
  printf '\033]7;file://%s%s\007' "$(__nyaterm_host)" "${PWD//\%/%25}"
  printf '\033]133;A\007'
  __nyaterm_file_context
  [[ "$PS1" == *$'\033]133;B\007'* ]] || PS1="$PS1"$'%{\033]133;B\007%}'
}
__nyaterm_line_init(){
  [ -n "${NYATERM_ZSH_HOOKS_READY:-}" ] || return 0
  [[ "$PS1" == *$'\033]133;B\007'* ]] || printf '\033]133;B\007'
}
__nyaterm_preexec(){
  [ -n "${NYATERM_ZSH_HOOKS_READY:-}" ] || return 0
  __nyaterm_cmd_active=1
  __nyaterm_emit_command "$1"
  printf '\033]133;C\007'
}
__nyaterm_install_cwd(){
  [ -n "${NYATERM_ZSH_CWD_READY:-}" ] && return 0
  autoload -Uz add-zsh-hook 2>/dev/null || return 1
  add-zsh-hook -d precmd __nyaterm_cwd_prompt 2>/dev/null || true
  add-zsh-hook -d preexec __nyaterm_cwd_preexec 2>/dev/null || true
  add-zsh-hook precmd __nyaterm_cwd_prompt || return 1
  add-zsh-hook preexec __nyaterm_cwd_preexec || return 1
  typeset -g NYATERM_ZSH_CWD_READY=1
}
__nyaterm_install_full(){
  [ -n "${NYATERM_ZSH_HOOKS_READY:-}" ] && return 0
  autoload -Uz add-zsh-hook 2>/dev/null || return 1
  typeset -ga precmd_functions preexec_functions
  precmd_functions=(__nyaterm_precmd_d ${precmd_functions:#__nyaterm_precmd_d})
  add-zsh-hook -d precmd __nyaterm_prompt 2>/dev/null || true
  add-zsh-hook -d preexec __nyaterm_preexec 2>/dev/null || true
  add-zsh-hook precmd __nyaterm_prompt || return 1
  autoload -Uz add-zle-hook-widget 2>/dev/null \
    && add-zle-hook-widget line-init __nyaterm_line_init 2>/dev/null || true
  add-zsh-hook preexec __nyaterm_preexec || return 1
  typeset -g NYATERM_ZSH_HOOKS_READY=1
}
__nyaterm_install_prompt(){
  case "${1:-full}" in
    (full) __nyaterm_install_full ;;
    (cwd) __nyaterm_install_cwd ;;
    (*) return 1 ;;
  esac
}
"#;

const FISH_PERSISTENT_SCRIPT: &str = r#"# nyaterm shell integration v2
set -g __nyaterm_file_seq 0
function __nyaterm_file_context
  set -l ret $status
  set -q __nyaterm_file_binding; or return $ret
  test (string length -- "$HOME") -le 1024; and test (string length -- "$PWD") -le 1024; or return $ret
  set -l home (printf '%s' "$HOME" | command base64 | command tr -d '\r\n')
  set -l cwd (printf '%s' "$PWD" | command base64 | command tr -d '\r\n')
  set -g __nyaterm_file_seq (math $__nyaterm_file_seq + 1)
  printf '\033]7777;NyaTermFileContext;1;%s;%s;%s;%s;%s;%s\007' "$__nyaterm_file_binding" $fish_pid (command id -u) $__nyaterm_file_seq "$home" "$cwd"
  return $ret
end
function __nyaterm_emit_command
  if test -n "$argv[1]"; and command -sq base64
    set -l b64 (printf '%s' "$argv[1]" | command base64 | command tr -d '\r\n')
    test -n "$b64"; and printf '\033]7777;NyaTermCommand:%s\007' "$b64"
  end
end
function __nyaterm_cwd_prompt
  set -q NYATERM_FISH_CWD_READY; or return 0
  printf '\033]7;file://%s%s\007' (command hostname) (string replace -a -- '%' '%25' $PWD)
end
function __nyaterm_cwd_preexec
  set -q NYATERM_FISH_CWD_READY; or return 0
  __nyaterm_emit_command "$argv[1]"
end
function __nyaterm_prompt_end
  printf '\033]133;B\007'
end
function __nyaterm_ensure_prompt_wrapper
  if not functions fish_prompt | string match -q '*__nyaterm_prompt_end*'
    functions -e __nyaterm_original_fish_prompt 2>/dev/null
    functions -c fish_prompt __nyaterm_original_fish_prompt; or return 1
    function fish_prompt
      __nyaterm_original_fish_prompt
      __nyaterm_prompt_end
    end
  end
end
function __nyaterm_precmd
  set -q NYATERM_FISH_HOOKS_READY; or return 0
  set -l ret $status
  if set -q __nyaterm_cmd_active
    printf '\033]133;D;%s\007' "$ret"
    set -e __nyaterm_cmd_active
  end
  printf '\033]7;file://%s%s\007' (command hostname) (string replace -a -- '%' '%25' $PWD)
  printf '\033]133;A\007'
  __nyaterm_file_context
  __nyaterm_ensure_prompt_wrapper
end
function __nyaterm_preexec
  set -q NYATERM_FISH_HOOKS_READY; or return 0
  set -g __nyaterm_cmd_active 1
  __nyaterm_emit_command "$argv[1]"
  printf '\033]133;C\007'
end
function __nyaterm_install_cwd
  set -q NYATERM_FISH_CWD_READY; and return 0
  functions -e __nyaterm_cwd_prompt_event __nyaterm_cwd_preexec_event 2>/dev/null
  function __nyaterm_cwd_prompt_event --on-event fish_prompt
    __nyaterm_cwd_prompt
  end
  function __nyaterm_cwd_preexec_event --on-event fish_preexec
    __nyaterm_cwd_preexec $argv
  end
  set -g NYATERM_FISH_CWD_READY 1
end
function __nyaterm_install_full
  set -q NYATERM_FISH_HOOKS_READY; and return 0
  functions -e __nyaterm_precmd_event __nyaterm_preexec_event 2>/dev/null
  function __nyaterm_precmd_event --on-event fish_prompt
    __nyaterm_precmd
  end
  function __nyaterm_preexec_event --on-event fish_preexec
    __nyaterm_preexec $argv
  end
  set -g NYATERM_FISH_HOOKS_READY 1
end
function __nyaterm_install_prompt
  switch "$argv[1]"
    case full ''
      __nyaterm_install_full
    case cwd
      __nyaterm_install_cwd
    case '*'
      return 1
  end
end
"#;

const BASH_CWD_ONLY_SCRIPT: &str = r#"# nyaterm cwd integration v2
__nyaterm_host(){ command hostname 2>/dev/null || printf localhost; }
__nyaterm_prune_history(){
  [ -n "${NYATERM_PRUNE_HISTORY:-}" ] || return 0
  unset NYATERM_PRUNE_HISTORY
  local hline
  hline="$(HISTTIMEFORMAT= history 1 2>/dev/null || true)"
  case "$hline" in
    (*NYATERM_PRUNE_HISTORY*|*NYATERM_INJ*|*NyaTermReady*)
      if [[ "$hline" =~ ^[[:space:]]*([0-9]+) ]]; then
        history -d "${BASH_REMATCH[1]}" 2>/dev/null || true
      fi
      ;;
  esac
}
__nyaterm_emit_command(){
  local cmd="$1"
  [ -n "$cmd" ] && command -v base64 >/dev/null 2>&1 || return 0
  local b64; b64="$(printf '%s' "$cmd" | command base64 | command tr -d '\r\n')"
  [ -n "$b64" ] && printf '\033]7777;NyaTermCommand:%s\007' "$b64"
}
__nyaterm_cwd_prompt(){
  local ret=$? histcmd="${HISTCMD-}"
  [ -n "${NYATERM_BASH_CWD_READY:-}" ] || return "$ret"
  __nyaterm_prune_history
  histcmd="${HISTCMD-}"
  if [ -n "$histcmd" ] && [ "${NYATERM_LAST_HISTCMD-}" != "$histcmd" ]; then
    NYATERM_LAST_HISTCMD="$histcmd"
    __nyaterm_emit_command "$(fc -ln -1 2>/dev/null)"
  fi
  printf '\033]7;file://%s%s\007' "$(__nyaterm_host)" "${PWD//%/%25}"
  return "$ret"
}
__nyaterm_install_prompt(){
  [ "${1:-cwd}" = cwd ] || return 1
  [ -n "${NYATERM_BASH_CWD_READY:-}" ] && return 0
  local decl hook
  decl="$(declare -p PROMPT_COMMAND 2>/dev/null || true)"
  [[ ! "$decl" =~ ^declare\ -[^[:space:]]*r ]] || return 1
  if [[ "$decl" =~ ^declare\ -[^[:space:]]*a[^[:space:]]*\ PROMPT_COMMAND= ]]; then
    for hook in "${PROMPT_COMMAND[@]}"; do
      [ "$hook" = __nyaterm_cwd_prompt ] && { NYATERM_BASH_CWD_READY=1; return 0; }
    done
    PROMPT_COMMAND=(__nyaterm_cwd_prompt "${PROMPT_COMMAND[@]}")
  else
    hook=__nyaterm_cwd_prompt
    if [[ "$decl" =~ ^declare\ -[^[:space:]]*x ]]; then
      __nyaterm_cwd_prompt_hook=$hook || return 1
      export -n __nyaterm_cwd_prompt_hook || return 1
      hook='${__nyaterm_cwd_prompt_hook-$(exit $?)}'
    fi
    case "${PROMPT_COMMAND-}" in
      (*__nyaterm_cwd_prompt*) ;;
      (*) PROMPT_COMMAND="$hook${PROMPT_COMMAND:+; $PROMPT_COMMAND}" ;;
    esac
  fi
  NYATERM_BASH_CWD_READY=1
}
"#;

const ZSH_CWD_ONLY_SCRIPT: &str = r#"# nyaterm cwd integration v2
__nyaterm_host(){ command hostname 2>/dev/null || printf localhost; }
__nyaterm_emit_command(){
  [ -n "$1" ] && command -v base64 >/dev/null 2>&1 || return 0
  local b64; b64="$(printf '%s' "$1" | command base64 | command tr -d '\r\n')"
  [ -n "$b64" ] && printf '\033]7777;NyaTermCommand:%s\007' "$b64"
}
__nyaterm_cwd_prompt(){
  [ -n "${NYATERM_ZSH_CWD_READY:-}" ] || return 0
  printf '\033]7;file://%s%s\007' "$(__nyaterm_host)" "${PWD//\%/%25}"
}
__nyaterm_cwd_preexec(){
  [ -n "${NYATERM_ZSH_CWD_READY:-}" ] || return 0
  __nyaterm_emit_command "$1"
}
__nyaterm_install_prompt(){
  [ "${1:-cwd}" = cwd ] || return 1
  [ -n "${NYATERM_ZSH_CWD_READY:-}" ] && return 0
  autoload -Uz add-zsh-hook 2>/dev/null || return 1
  add-zsh-hook -d precmd __nyaterm_cwd_prompt 2>/dev/null || true
  add-zsh-hook -d preexec __nyaterm_cwd_preexec 2>/dev/null || true
  add-zsh-hook precmd __nyaterm_cwd_prompt || return 1
  add-zsh-hook preexec __nyaterm_cwd_preexec || return 1
  typeset -g NYATERM_ZSH_CWD_READY=1
}
"#;

const FISH_CWD_ONLY_SCRIPT: &str = r#"# nyaterm cwd integration v2
function __nyaterm_emit_command
  if test -n "$argv[1]"; and command -sq base64
    set -l b64 (printf '%s' "$argv[1]" | command base64 | command tr -d '\r\n')
    test -n "$b64"; and printf '\033]7777;NyaTermCommand:%s\007' "$b64"
  end
end
function __nyaterm_cwd_prompt
  set -q NYATERM_FISH_CWD_READY; or return 0
  printf '\033]7;file://%s%s\007' (command hostname) (string replace -a -- '%' '%25' $PWD)
end
function __nyaterm_cwd_preexec
  set -q NYATERM_FISH_CWD_READY; or return 0
  __nyaterm_emit_command "$argv[1]"
end
function __nyaterm_install_prompt
  test "$argv[1]" = cwd; or return 1
  set -q NYATERM_FISH_CWD_READY; and return 0
  functions -e __nyaterm_cwd_prompt_event __nyaterm_cwd_preexec_event 2>/dev/null
  function __nyaterm_cwd_prompt_event --on-event fish_prompt
    __nyaterm_cwd_prompt
  end
  function __nyaterm_cwd_preexec_event --on-event fish_preexec
    __nyaterm_cwd_preexec $argv
  end
  set -g NYATERM_FISH_CWD_READY 1
end
"#;

pub(super) struct OscStripper {
    buf: Vec<u8>,
    ready_inner: Vec<u8>,
    legacy_ready_inner: Option<Vec<u8>>,
    relay_unavailable: bool,
}

impl OscStripper {
    pub(super) fn new(ready_marker: &str, legacy_ready_marker: Option<&str>) -> Self {
        Self {
            buf: Vec::new(),
            ready_inner: marker_inner(ready_marker).into_bytes(),
            relay_unavailable: false,
            legacy_ready_inner: legacy_ready_marker.map(|marker| marker_inner(marker).into_bytes()),
        }
    }

    pub(super) fn push(&mut self, chunk: &[u8]) -> OscResult {
        // Plain output carries no OSC introducer at all: pass the chunk
        // straight through instead of buffering it and rebuilding a second
        // copy below. Without an ESC and without residue an OSC can neither
        // start nor continue, so every other field stays empty.
        if self.buf.is_empty() && memchr::memchr(b'\x1b', chunk).is_none() {
            return OscResult {
                visible: chunk.to_vec(),
                visible_after_ready: Vec::new(),
                cwd_paths: Vec::new(),
                ready: false,
                accepted_commands: Vec::new(),
                shell_identities: Vec::new(),
            };
        }
        self.buf.extend_from_slice(chunk);
        if self.buf.len() > MAX_OSC_BUF && find_subsequence(&self.buf, b"\x1b]").is_none() {
            let mut visible = std::mem::take(&mut self.buf);
            if visible.last() == Some(&b'\x1b') {
                visible.pop();
                self.buf.push(b'\x1b');
            }
            return OscResult {
                visible,
                visible_after_ready: Vec::new(),
                cwd_paths: Vec::new(),
                ready: false,
                accepted_commands: Vec::new(),
                shell_identities: Vec::new(),
            };
        }

        let mut visible = Vec::new();
        let mut visible_after_ready = Vec::new();
        let mut cwd_paths = Vec::new();
        let mut ready = false;
        let mut after_ready = false;
        let mut accepted_commands = Vec::new();
        let mut shell_identities = Vec::new();

        loop {
            let Some(esc_pos) = find_subsequence(&self.buf, b"\x1b]") else {
                // ESC may be the first byte of an OSC split across reads.
                let keep = usize::from(self.buf.last() == Some(&b'\x1b'));
                let end = self.buf.len() - keep;
                if after_ready {
                    visible_after_ready.extend_from_slice(&self.buf[..end]);
                }
                visible.extend_from_slice(&self.buf[..end]);
                self.buf.drain(..end);
                break;
            };

            if after_ready {
                visible_after_ready.extend_from_slice(&self.buf[..esc_pos]);
            }
            visible.extend_from_slice(&self.buf[..esc_pos]);
            let rest = self.buf[esc_pos..].to_vec();
            let Some((end_idx, term_len)) = find_osc_terminator(&rest) else {
                self.buf = rest;
                if self.buf.len() > MAX_OSC_BUF {
                    visible.extend_from_slice(&self.buf);
                    self.buf.clear();
                }
                break;
            };

            let seq_end = end_idx + term_len;
            let seq = &rest[..seq_end];
            let inner = &rest[2..end_idx];
            if let Some(payload) = inner.strip_prefix(b"7;") {
                if let Some(path) = parse_osc7_payload(payload) {
                    cwd_paths.push(path);
                }
            } else if let Some(payload) = inner.strip_prefix(b"9;9;") {
                if let Some(path) = parse_windows_directory(payload) {
                    cwd_paths.push(path);
                }
            } else if self.is_current_ready_marker(inner) {
                ready = true;
                after_ready = true;
            } else if inner.strip_suffix(b";relay-unavailable") == Some(self.ready_inner.as_slice())
            {
                self.relay_unavailable = true;
            } else if inner.starts_with(READY_MARKER_PREFIX.as_bytes())
                || inner.starts_with(LEGACY_READY_MARKER_PREFIX.as_bytes())
            {
                // Private marker for another session. Strip it but do not mark ready.
            } else if let Some(payload) = inner.strip_prefix(SHELL_MARKER_PREFIX.as_bytes()) {
                if let Some(identity) = parse_shell_identity(payload) {
                    shell_identities.push(identity);
                }
            } else if let Some(command) = parse_command_marker(inner) {
                accepted_commands.push(command);
            } else {
                if after_ready {
                    visible_after_ready.extend_from_slice(seq);
                }
                visible.extend_from_slice(seq);
            }
            self.buf = rest[seq_end..].to_vec();
        }

        OscResult {
            visible,
            visible_after_ready,
            cwd_paths,
            ready,
            accepted_commands,
            shell_identities,
        }
    }

    pub(super) fn flush(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.buf)
    }

    fn is_current_ready_marker(&self, inner: &[u8]) -> bool {
        inner == self.ready_inner || self.legacy_ready_inner.as_deref() == Some(inner)
    }
}

fn marker_inner(marker: &str) -> String {
    let Some(rest) = marker.strip_prefix("\x1b]") else {
        return marker.to_string();
    };
    if let Some(inner) = rest.strip_suffix('\x07') {
        inner.to_string()
    } else if let Some(inner) = rest.strip_suffix("\x1b\\") {
        inner.to_string()
    } else {
        rest.to_string()
    }
}

fn find_osc_terminator(bytes: &[u8]) -> Option<(usize, usize)> {
    let bel = bytes
        .iter()
        .position(|byte| *byte == b'\x07')
        .map(|index| (index, 1));
    let st = find_subsequence(&bytes[2..], b"\x1b\\").map(|index| (index + 2, 2));
    bel.into_iter().chain(st).min_by_key(|(index, _)| *index)
}

fn parse_shell_identity(payload: &[u8]) -> Option<ShellIdentity> {
    if payload.len() > 4096 {
        return None;
    }
    let encoded = std::str::from_utf8(payload).ok()?;
    let (program, user) = encoded.split_once(':')?;
    let program = String::from_utf8(BASE64_STANDARD.decode(program).ok()?).ok()?;
    let user = String::from_utf8(BASE64_STANDARD.decode(user).ok()?).ok()?;
    if program.is_empty()
        || user.is_empty()
        || program.chars().chain(user.chars()).any(char::is_control)
    {
        return None;
    }
    Some(ShellIdentity { program, user })
}

fn parse_osc7_payload(payload: &[u8]) -> Option<String> {
    let payload = std::str::from_utf8(payload).ok()?;
    let after_scheme = payload.strip_prefix("file://")?;
    let path = if after_scheme.starts_with('/') {
        after_scheme.to_string()
    } else {
        let slash = after_scheme.find('/')?;
        after_scheme[slash..].to_string()
    };
    if path.is_empty() {
        None
    } else {
        Some(percent_decode_path(&path))
    }
}

/// OSC 7 paths are URIs, so `%XX` hex escapes (spaces, non-ASCII) must be
/// decoded. A `%` not followed by two hex digits is a literal percent sign and
/// passes through unchanged; NyaTerm's own emitters escape literal `%` as
/// `%25`, so those round-trip. If decoding produces invalid UTF-8, the original
/// text is kept as-is.
fn percent_decode_path(path: &str) -> String {
    if !path.as_bytes().contains(&b'%') {
        return path.to_string();
    }
    let bytes = path.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && bytes[index + 1].is_ascii_hexdigit()
            && bytes[index + 2].is_ascii_hexdigit()
        {
            let hex = &path[index + 1..index + 3];
            decoded.push(u8::from_str_radix(hex, 16).expect("hex digits validated above"));
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).unwrap_or_else(|_| path.to_string())
}

fn parse_command_marker(inner: &[u8]) -> Option<String> {
    let payload = inner
        .strip_prefix(COMMAND_MARKER_PREFIX.as_bytes())
        .or_else(|| inner.strip_prefix(LEGACY_COMMAND_MARKER_PREFIX.as_bytes()))?;
    let decoded = BASE64_STANDARD.decode(payload).ok()?;
    let command = String::from_utf8(decoded).ok()?;
    if command.is_empty() {
        None
    } else {
        Some(command)
    }
}

#[cfg(test)]
pub(super) fn bytes_after_ssh_ready_marker<'a>(
    bytes: &'a [u8],
    ready_marker: &[u8],
    legacy_ready_marker: Option<&[u8]>,
) -> Option<&'a [u8]> {
    find_subsequence(bytes, ready_marker)
        .map(|index| &bytes[index + ready_marker.len()..])
        .or_else(|| {
            legacy_ready_marker.and_then(|marker| {
                find_subsequence(bytes, marker).map(|index| &bytes[index + marker.len()..])
            })
        })
}

#[cfg(test)]
pub(super) fn strip_ssh_ready_markers(
    bytes: &[u8],
    ready_marker: &[u8],
    legacy_ready_marker: Option<&[u8]>,
) -> Vec<u8> {
    let mut output = strip_one_marker(bytes, ready_marker);
    if let Some(marker) = legacy_ready_marker {
        output = strip_one_marker(&output, marker);
    }
    output
}

#[cfg(test)]
fn strip_one_marker(bytes: &[u8], marker: &[u8]) -> Vec<u8> {
    if marker.is_empty() {
        return bytes.to_vec();
    }
    let mut output = Vec::with_capacity(bytes.len());
    let mut rest = bytes;
    while let Some(index) = find_subsequence(rest, marker) {
        output.extend_from_slice(&rest[..index]);
        rest = &rest[index + marker.len()..];
    }
    output.extend_from_slice(rest);
    output
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    memchr::memmem::find(haystack, needle)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use base64::Engine;
    use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;

    use super::{
        LINE_RESTORE_PREFIX, PreparedSshShellIntegration, SSH_INTEGRATION_TIMEOUT,
        ShellIntegrationMode, ShellKind, SshShellIntegrationPhase, SshShellIntegrationState,
        build_legacy_ssh_ready_marker, build_ssh_ready_marker,
    };

    fn shell_integration_state(session_id: &str) -> SshShellIntegrationState {
        let ready_marker = build_ssh_ready_marker(session_id);
        let legacy_ready_marker = build_legacy_ssh_ready_marker(&ready_marker);
        SshShellIntegrationState::new(
            Some(PreparedSshShellIntegration::new(
                ShellKind::Bash,
                ShellIntegrationMode::Full,
                &ready_marker,
                "inject-script\n".to_string(),
            )),
            ready_marker,
            legacy_ready_marker,
        )
    }

    fn mark_injection_sent(state: &mut SshShellIntegrationState) {
        state.phase = SshShellIntegrationPhase::Suppressing;
        state.pending_integration = None;
        state.suppress_started_at = Some(Instant::now());
    }

    #[test]
    fn uploaded_scripts_source_payload_inside_shell_history_guards() {
        let ready_marker = build_ssh_ready_marker("history-guard");
        for shell in [ShellKind::Bash, ShellKind::Zsh, ShellKind::Fish] {
            let integration =
                super::prepare_shell_integration(shell, &ready_marker, ShellIntegrationMode::Full)
                    .expect("prepared shell integration");
            let uploaded = String::from_utf8(
                integration
                    .uploaded_script("/tmp/.nyaterm_inj_test/script.sh", "/tmp/.nyaterm_inj_test"),
            )
            .expect("utf8 uploaded script");

            assert!(uploaded.contains(".nyaterm_inj_test/script.sh"));
            assert!(uploaded.contains("rm -rf '/tmp/.nyaterm_inj_test'"));
            assert!(uploaded.contains("NyaTermReady:history-guard"));
            match shell {
                ShellKind::Bash => {
                    assert!(uploaded.starts_with(" if [[ -o history ]]"));
                    assert!(uploaded.contains("set +o history\n. '/tmp/.nyaterm_inj_test"));
                    assert!(uploaded.contains("set -o history; __nyaterm_prune_history"));
                }
                ShellKind::Zsh => {
                    assert!(uploaded.starts_with(" fc -p\n"));
                    assert!(!uploaded.contains("mktemp"));
                    assert!(uploaded.contains("fc -P 2>/dev/null"));
                }
                ShellKind::Fish => {
                    assert!(uploaded.starts_with(" set -gx NYATERM_INJ 1"));
                    assert!(uploaded.contains(" source '/tmp/.nyaterm_inj_test/script.sh'"));
                    assert!(!uploaded.contains("fish_private_mode"));
                    assert!(uploaded.lines().all(|line| line.starts_with(' ')));
                }
                ShellKind::PosixSh | ShellKind::Unknown => unreachable!(),
            }
        }
    }

    #[test]
    #[cfg(unix)]
    fn failed_relay_blocks_only_managed_pulls_in_bash() {
        let dir = tempfile::tempdir().unwrap();
        let _socket = std::os::unix::net::UnixListener::bind(dir.path().join("api")).unwrap();
        let wrapper = include_str!("ssh_shell_integration/relay.sh");
        let missing = wrapper.replace("@ROUTE@", "");
        let live = wrapper.replace("@ROUTE@", "./route");
        // Stub the wrapper's command invocation without requiring Docker or coreutils.
        let script = format!(
            r#"set -eu
PATH=/nonexistent
command() {{
    if [[ $2 == context ]]; then
        echo unix:///run/docker.sock
        return "$probe"
    fi
    echo "${{DOCKER_HOST-native}}"
}}
{missing}
for args in 'pull alpine' 'image pull alpine' 'compose -f project.yml pull' '--debug pull alpine' '-l info compose pull' '--context other pull alpine'; do
    if docker $args; then exit 1; fi
done
[[ $(docker ps) == native ]]
[[ $(docker compose ps pull) == native ]]
unset -f docker sudo
unset __nyaterm_relay_bound
{live}
echo off > route
__nyaterm_relay_refresh
! typeset -f docker >/dev/null
! typeset -f sudo >/dev/null
echo './api /run/docker.sock' > route
__nyaterm_relay_refresh
probe=0
[[ $(docker --debug pull alpine) == unix://./api ]]
probe=1
if docker pull alpine; then exit 1; fi
echo off > route
__nyaterm_relay_refresh
! typeset -f docker >/dev/null
! typeset -f sudo >/dev/null
probe=0
echo './api /run/docker.sock' > route
__nyaterm_relay_refresh
[[ $(docker compose pull) == unix://./api ]]
"#
        );
        let output = match std::process::Command::new("bash")
            .args(["--noprofile", "--norc", "-c", &script])
            .current_dir(dir.path())
            .env_clear()
            .output()
        {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                eprintln!("bash unavailable: Docker Relay shell test skipped");
                return;
            }
            result => result.expect("launch bash for Docker Relay test"),
        };
        assert!(output.status.success());
        assert_eq!(
            String::from_utf8_lossy(&output.stderr)
                .matches("NyaTerm: Docker Relay unavailable")
                .count(),
            7
        );
    }

    #[cfg(unix)]
    #[test]
    fn sudo_relay_limits_privileged_commands_and_stops_on_denial() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let _socket = std::os::unix::net::UnixListener::bind(dir.path().join("api")).unwrap();
        std::fs::write(dir.path().join("route"), "./api /run/docker.sock\n").unwrap();
        for (name, contents) in [
            ("grep", r#"PATH=/bin:/usr/bin exec grep "$@""#),
            ("curl", r#"echo "$MAPPING""#),
            ("sudo", r#"echo "$*" >>calls; exit "$DENIED""#),
        ] {
            let path = dir.path().join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{contents}\n")).unwrap();
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let run_mode = |mapping: &str, denied: &str, automated: bool| {
            std::process::Command::new("/bin/sh")
                .args([
                    "-c",
                    include_str!("ssh_shell_integration/relay_sudo.sh"),
                    "test",
                    "route",
                ])
                .args(if automated {
                    &["--agent", "sudo"][..]
                } else {
                    &[]
                })
                .args(["docker", "pull", "alpine"])
                .current_dir(dir.path())
                .env_clear()
                .env("PATH", "./")
                .env("MAPPING", mapping)
                .env("DENIED", denied)
                .output()
                .unwrap()
                .status
        };
        let run = |mapping: &str, denied: &str| run_mode(mapping, denied, false);
        let calls = dir.path().join("calls");
        assert!(!run("--host=untrusted", "0").success());
        assert!(!calls.exists());
        let mapped = format!(
            "127.0.0.1:5000/nyaterm/{}/{}:latest",
            "a".repeat(32),
            "b".repeat(32)
        );
        assert_eq!(run(&mapped, "7").code(), Some(7));
        assert_eq!(
            std::fs::read_to_string(&calls).unwrap(),
            format!("docker pull {mapped}\n")
        );
        std::fs::write(&calls, "").unwrap();
        assert!(run(&mapped, "0").success());
        assert_eq!(
            std::fs::read_to_string(&calls).unwrap(),
            format!("docker pull {mapped}\ndocker tag {mapped} alpine\ndocker image rm {mapped}\n")
        );
        std::fs::write(&calls, "").unwrap();
        assert_eq!(run_mode(&mapped, "7", true).code(), Some(7));
        assert_eq!(
            std::fs::read_to_string(&calls).unwrap(),
            format!("-n docker pull {mapped}\n")
        );
        std::fs::write(&calls, "").unwrap();
        assert!(run_mode(&mapped, "0", true).success());
        assert_eq!(
            std::fs::read_to_string(&calls).unwrap(),
            format!(
                "-n docker pull {mapped}\n-n docker tag {mapped} alpine\n-n docker image rm {mapped}\n"
            )
        );
    }

    #[cfg(unix)]
    #[test]
    fn docker_relay_uploaded_bash_chains_standard_preexec_and_reports_custom_traps() {
        let dir = tempfile::tempdir().unwrap();
        let marker = build_ssh_ready_marker("external-preexec");
        let mut integration =
            super::prepare_shell_integration(ShellKind::Bash, &marker, ShellIntegrationMode::Full)
                .unwrap();
        integration.bind_docker_relay("/tmp/nyaterm-route-test/route", false);
        let script =
            String::from_utf8(integration.uploaded_script("./payload", "./upload")).unwrap();
        for (trap, unavailable) in [(r#"__bp_preexec_invoke_exec "$_""#, false), (":", true)] {
            let payload = String::from_utf8(integration.upload_payload())
                .unwrap()
                .replace("/tmp/nyaterm-route-test/route", "./route");
            std::fs::write(dir.path().join("payload"), payload).unwrap();
            std::fs::write(dir.path().join("route"), "off\n").unwrap();
            let commands = format!(
                r#"bash_preexec_imported=defined
declare -a precmd_functions preexec_functions
__bp_preexec_invoke_exec() {{ :; }}
trap '{trap}' DEBUG
{script}
echo pending > route
PATH=/nonexistent docker pull alpine
"#
            );
            let output = match std::process::Command::new("bash")
                .args(["--noprofile", "--norc", "-c", &commands])
                .current_dir(dir.path())
                .env_clear()
                .output()
            {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
                result => result.unwrap(),
            };
            let mut stripper = super::OscStripper::new(&marker, None);
            assert!(stripper.push(&output.stdout).ready);
            assert_eq!(stripper.relay_unavailable, unavailable);
            if !unavailable {
                assert!(
                    String::from_utf8_lossy(&output.stderr)
                        .contains("NyaTerm: Docker Relay unavailable"),
                    "{output:?}"
                );
            }
        }
    }

    #[test]
    fn docker_relay_exec_rechecks_arguments_and_route() {
        let mut endpoint = crate::DockerShellEndpoint {
            initially_enabled: true,
            status: tokio::sync::watch::channel(crate::session_notice::DockerRelayStatus::Ready).1,
            route: "/tmp/nyaterm-route-abc123/route".into(),
            lease: std::sync::Arc::new(()),
        };
        let exec = endpoint
            .automation_command("sudo docker pull nginx")
            .unwrap();
        assert!(exec.ends_with(" --agent 'sudo' 'docker' 'pull' 'nginx'"));
        assert!(
            endpoint
                .automation_command("docker pull nginx; id")
                .is_err()
        );
        assert!(
            endpoint
                .automation_command("sudo docker run nginx")
                .is_err()
        );
        endpoint.route = "/tmp/nyaterm-route-abc'123/route".into();
        assert!(endpoint.automation_command("docker pull nginx").is_err());
    }

    #[test]
    fn docker_relay_binds_only_safe_session_paths_to_shell_payloads() {
        let marker = build_ssh_ready_marker("docker-relay");
        for shell in [ShellKind::Bash, ShellKind::Zsh, ShellKind::Fish] {
            let mut integration =
                super::prepare_shell_integration(shell, &marker, ShellIntegrationMode::Full)
                    .unwrap();
            let original = integration.upload_payload();
            integration.bind_docker_relay("/tmp/unsafe'path", false);
            let blocked = String::from_utf8(integration.upload_payload()).unwrap();
            assert!(blocked.contains("NyaTerm: Docker Relay unavailable"));
            assert!(!blocked.contains("unsafe'path"));
            assert!(!blocked.contains("@ROUTE@"));
            integration.payload = String::from_utf8(original).unwrap();
            integration.bind_docker_relay("/tmp/nyaterm-route-test/route", false);
            let payload = String::from_utf8(integration.upload_payload()).unwrap();
            assert!(!payload.contains("mkdir -m 700 -- /tmp/nyaterm-route-test"));
            assert!(payload.contains("/tmp/nyaterm-route-test/route"));
            assert!(payload.contains("/nyaterm/cli-map"));
            assert!(!payload.contains("@SUDO_HELPER@"));
            assert!(!payload.contains("@ROUTE@"));
            assert!(!payload.contains("@ENGINE@"));
        }
    }

    #[test]
    fn startup_keeps_interactive_questions_and_passive_prompts_visible() {
        let mut state = shell_integration_state("session-1");
        assert_eq!(state.filter_output(b"Password: ").visible, b"Password: ");
        let mut passive =
            SshShellIntegrationState::new(None, build_ssh_ready_marker("session-2"), None);
        assert_eq!(
            passive.filter_output(b"user@host:~$ ").visible,
            b"user@host:~$ "
        );
    }

    #[test]
    fn upload_payload_excludes_interactive_history_wrappers() {
        let ready_marker = build_ssh_ready_marker("payload-only");
        let integration = super::prepare_shell_integration(
            ShellKind::Bash,
            &ready_marker,
            ShellIntegrationMode::Full,
        )
        .expect("prepared shell integration");
        let payload = String::from_utf8(integration.upload_payload()).expect("utf8 payload");

        assert!(payload.contains("__nyaterm_install_prompt"));
        assert!(!payload.contains("set +o history"));
        assert!(!payload.contains("NyaTermReady:payload-only"));
    }

    #[test]
    fn rc_activation_scripts_use_shell_history_guards() {
        let ready_marker = build_ssh_ready_marker("rc-history-guard");
        for shell in [ShellKind::Bash, ShellKind::Zsh, ShellKind::Fish] {
            let activation =
                super::prepare_activation(shell, &ready_marker, ShellIntegrationMode::CwdOnly)
                    .expect("prepared RC activation");
            let script = String::from_utf8(activation.inline_script()).expect("utf8 activation");

            assert!(script.contains("__nyaterm_install_prompt cwd"));
            assert!(script.contains("NyaTermReady:rc-history-guard"));
            match shell {
                ShellKind::Bash => assert!(script.contains("if [[ -o history ]]")),
                ShellKind::Zsh => {
                    assert!(script.starts_with(" fc -p\n"));
                    assert!(!script.contains("mktemp"));
                }
                ShellKind::Fish => assert!(script.starts_with(" set -gx NYATERM_INJ 1")),
                ShellKind::PosixSh | ShellKind::Unknown => unreachable!(),
            }
        }
    }

    #[test]
    fn zsh_history_guard_is_anonymous_and_emits_ready_before_guarded_pop() {
        let ready_marker = build_ssh_ready_marker("zsh-history-lock");
        for mode in [ShellIntegrationMode::Full, ShellIntegrationMode::CwdOnly] {
            let integration =
                super::prepare_shell_integration(ShellKind::Zsh, &ready_marker, mode).unwrap();
            let script = String::from_utf8(integration.inline_script()).unwrap();
            assert_eq!(script.lines().next(), Some(" fc -p"));
            assert!(
                script
                    .lines()
                    .nth(1)
                    .unwrap()
                    .starts_with(" NYATERM_INJ_HISTORY_PUSHED=$?;")
            );
            assert!(!script.contains("mktemp"));
            assert!(!script.contains(".LOCK"));
            let ready = script.find("NyaTermReady:zsh-history-lock").unwrap();
            let pop = script.find("fc -P 2>/dev/null").unwrap();
            assert!(ready < pop);
            assert!(script.contains("unset NYATERM_INJ_HISTORY_PUSHED NYATERM_INJ; fc -P"));
        }
    }

    #[test]
    fn zsh_script_marks_the_input_start_even_when_a_prompt_framework_rewrites_ps1() {
        let script = super::ZSH_PERSISTENT_SCRIPT;
        assert!(script.contains("__nyaterm_line_init(){"));
        assert!(script.contains("add-zle-hook-widget line-init __nyaterm_line_init"));
        // Only emitted when PS1 lost the mark, so ordinary prompts see one B.
        assert!(
            script.contains(r#"[[ "$PS1" == *$'\033]133;B\007'* ]] || printf '\033]133;B\007'"#)
        );
    }

    #[test]
    fn ready_marker_stays_on_the_final_physical_line() {
        // The shell echoes each injected physical line before executing it, so
        // any physical line after the ready marker's line is echoed past the
        // marker and shown to the user whenever SSH channel packetization
        // delivers it in a later arrival window (#1235).
        let ready_marker = build_ssh_ready_marker("final-marker-line");
        for shell in [ShellKind::Bash, ShellKind::Zsh, ShellKind::Fish] {
            for mode in [ShellIntegrationMode::Full, ShellIntegrationMode::CwdOnly] {
                let integration = super::prepare_shell_integration(shell, &ready_marker, mode)
                    .expect("prepared shell integration");
                let scripts = [
                    String::from_utf8(integration.inline_script()).expect("utf8 inline script"),
                    String::from_utf8(
                        integration
                            .uploaded_script("/tmp/nyaterm-probe/script.sh", "/tmp/nyaterm-probe"),
                    )
                    .expect("utf8 uploaded script"),
                ];
                for script in scripts {
                    let marker_line = script
                        .split_inclusive('\n')
                        .position(|line| line.contains("NyaTermReady:final-marker-line"))
                        .expect("script emits the ready marker");
                    let line_count = script.split_inclusive('\n').count();
                    assert_eq!(
                        marker_line + 1,
                        line_count,
                        "ready marker must stay on the final physical line for {shell:?} {mode:?}: {script:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn zsh_scripts_escape_percent_in_pwd_substitution() {
        // In zsh a leading `%` in a `//` pattern anchors the match at the end
        // of the string, so `${PWD//%/%25}` appends `%25` to the path instead
        // of encoding literal percent signs; the pattern must be `\%`. Bash
        // has no such anchor and keeps the plain `%` pattern.
        for script in [super::ZSH_PERSISTENT_SCRIPT, super::ZSH_CWD_ONLY_SCRIPT] {
            assert!(script.contains("${PWD//\\%/%25}"));
            assert!(!script.contains("${PWD//%/%25}"));
        }
        for script in [super::BASH_PERSISTENT_SCRIPT, super::BASH_CWD_ONLY_SCRIPT] {
            assert!(script.contains("${PWD//%/%25}"));
        }
    }

    #[test]
    fn wait_initial_passes_first_output_and_keeps_injection_pending() {
        let mut state = shell_integration_state("session-1");

        let output = state.filter_output(b"Welcome to Ubuntu\r\nLast login: today\r\n");

        assert_eq!(
            output.visible,
            b"Welcome to Ubuntu\r\nLast login: today\r\n"
        );
        assert!(output.cwd_paths.is_empty());
        assert!(output.accepted_commands.is_empty());
        assert!(state.is_waiting_initial());
        assert!(state.should_inject_on_initial_delay());
    }

    #[test]
    fn suppressing_discards_visible_output_until_ready_marker() {
        let mut state = shell_integration_state("session-1");
        mark_injection_sent(&mut state);

        let before_ready = state.filter_output(b"echoed injection and stale prompt# ");

        assert!(before_ready.visible.is_empty());
        assert!(before_ready.cwd_paths.is_empty());
        assert!(before_ready.accepted_commands.is_empty());
        assert!(state.is_suppressing());
    }

    #[test]
    fn ready_marker_enters_normal_and_preserves_only_visible_after_ready() {
        let mut state = shell_integration_state("session-1");
        mark_injection_sent(&mut state);
        let command = BASE64_STANDARD.encode("git status");

        let output = state.filter_output(
            format!(
                "old prompt# \x1b]7;file://host/home/user\x07\
                 \x1b]7777;NyaTermCommand:{command}\x07\
                 \x1b]7777;NyaTermReady:session-1\x07prompt# "
            )
            .as_bytes(),
        );

        assert_eq!(output.visible, b"prompt# ");
        assert_eq!(output.cwd_paths, vec!["/home/user".to_string()]);
        assert_eq!(output.accepted_commands, vec!["git status".to_string()]);
        assert!(state.is_normal());
    }

    #[test]
    fn osc7_cwd_paths_decode_percent_escapes_and_keep_literal_percent_signs() {
        let mut state = shell_integration_state("session-1");
        mark_injection_sent(&mut state);
        let ready = "\x1b]7777;NyaTermReady:session-1\x07";
        let osc7 = |path: &str| format!("\x1b]7;file://host{path}\x07").into_bytes();

        // A path may arrive before the ready marker; only post-marker output is
        // parsed, so feed the marker first.
        let _ = state.filter_output(ready.as_bytes());

        let output = state.filter_output(&osc7("/home/user/My%20Files"));
        assert_eq!(output.cwd_paths, vec!["/home/user/My Files".to_string()]);

        let output = state.filter_output(&osc7("/home/user/%E4%BD%A0%E5%A5%BD"));
        assert_eq!(output.cwd_paths, vec!["/home/user/你好".to_string()]);

        // NyaTerm emitters escape literal `%` as `%25`; it must round-trip.
        let output = state.filter_output(&osc7("/tmp/50%25ab"));
        assert_eq!(output.cwd_paths, vec!["/tmp/50%ab".to_string()]);

        // A `%` not followed by two hex digits is a literal percent sign.
        let output = state.filter_output(&osc7("/tmp/50%zz"));
        assert_eq!(output.cwd_paths, vec!["/tmp/50%zz".to_string()]);
        let output = state.filter_output(&osc7("/tmp/50%a"));
        assert_eq!(output.cwd_paths, vec!["/tmp/50%a".to_string()]);

        // Decoding to invalid UTF-8 keeps the original text.
        let output = state.filter_output(&osc7("/tmp/50%FF"));
        assert_eq!(output.cwd_paths, vec!["/tmp/50%FF".to_string()]);
    }

    #[test]
    fn tauri_parity_keeps_motd_discards_injection_noise_and_shows_final_prompt() {
        let mut state = shell_integration_state("session-1");
        let mut visible = Vec::new();

        let initial = state.filter_output(b"Welcome to Ubuntu\r\nLast login: today\r\n");
        visible.extend_from_slice(&initial.visible);
        assert!(state.is_waiting_initial());

        mark_injection_sent(&mut state);
        let stale_prompt = state.filter_output(b"root@host:~# ");
        visible.extend_from_slice(&stale_prompt.visible);

        let ready = state.filter_output(b"\x1b]7777;NyaTermReady:session-1\x07root@host:~# ");
        visible.extend_from_slice(&ready.visible);

        assert_eq!(
            visible,
            b"Welcome to Ubuntu\r\nLast login: today\r\nroot@host:~# "
        );
        assert_eq!(count_subsequence(&visible, b"root@host:~# "), 1);
        assert!(state.is_normal());
    }

    #[test]
    fn post_injection_prompt_after_visible_prompt_replaces_the_stale_line() {
        // A first arrival window that already contains the shell prompt
        // leaves the grid cursor mid-line. The suppressed injection echo
        // carried the line break the post-injection prompt relies on; the
        // ready tail must replace the stale prompt in place — moving it to
        // the next line would leave two visible prompt lines (#220).
        let mut state = shell_integration_state("dup-1");
        let initial = state.filter_output(b"Last login: today\r\nroot@host:~# ");
        assert_eq!(
            initial.visible,
            b"Last login: today\r\nroot@host:~# ".to_vec()
        );

        mark_injection_sent(&mut state);
        let ready = state.filter_output(
            b"\r\n> echo hi\r\n\x1b]7777;NyaTermReady:dup-1\x07\x1b]7;file://host/root\x07\x1b]133;A\x07root@host:~# ",
        );
        // The stale prompt line is cleared and the new prompt starts at
        // column zero of it instead of duplicating or taking a fresh line.
        assert_eq!(&ready.visible[..4], b"\r\x1b[K");
        assert!(ready.visible[4..].ends_with(b"root@host:~# "));

        let screen = render_visible(&[&initial.visible, &ready.visible]);
        let text = screen.join("\n");
        // Exactly one prompt across the whole grid, on its own line, with
        // no extra blank or stale prompt row.
        assert_eq!(
            text.matches("root@host:~#").count(),
            1,
            "prompt must appear exactly once: {screen:?}"
        );
        let prompt_rows: Vec<&String> = screen
            .iter()
            .filter(|line| line.contains("root@host:~#"))
            .collect();
        assert_eq!(prompt_rows.len(), 1);
        assert_eq!(prompt_rows[0], "root@host:~#");
    }

    #[test]
    fn post_injection_prompt_after_visible_newline_is_not_prefixed() {
        // When the last visible byte already put the cursor at column zero,
        // the tail must pass through untouched (no spurious blank line).
        let mut state = shell_integration_state("dup-2");
        let initial = state.filter_output(b"Welcome to Ubuntu\r\n");
        assert!(!initial.visible.is_empty());

        mark_injection_sent(&mut state);
        let ready = state.filter_output(b"\r\n\x1b]7777;NyaTermReady:dup-2\x07root@host:~# ");
        assert_eq!(ready.visible, b"root@host:~# ".to_vec());
    }

    #[test]
    fn post_injection_prompt_tail_that_repositions_is_not_prefixed() {
        // A tail starting with its own carriage control positions itself;
        // prefixing a newline would move it one line too far down.
        let mut state = shell_integration_state("dup-3");
        let initial = state.filter_output(b"Last login: today\r\nroot@host:~# ");
        assert!(!initial.visible.is_empty());

        mark_injection_sent(&mut state);
        let ready = state.filter_output(b"\x1b]7777;NyaTermReady:dup-3\x07\r\x1b[Kroot@host:~# ");
        assert_eq!(ready.visible, b"\r\x1b[Kroot@host:~# ".to_vec());
    }

    #[test]
    fn post_injection_prompt_tail_starting_with_newline_clears_stale_line() {
        // LF advances the terminal row while retaining the current column,
        // so it cannot replace a stale prompt by itself. The restore must be
        // inserted before the newline instead of treating it as a reposition.
        let mut state = shell_integration_state("dup-lf");
        let initial = state.filter_output(b"Last login: today\r\nroot@host:~# ");
        assert!(!initial.visible.is_empty());

        mark_injection_sent(&mut state);
        let ready = state.filter_output(b"\x1b]7777;NyaTermReady:dup-lf\x07\nroot@host:~# ");
        assert_eq!(
            &ready.visible[..LINE_RESTORE_PREFIX.len()],
            LINE_RESTORE_PREFIX
        );

        let screen = render_visible(&[&initial.visible, &ready.visible]);
        let text = screen.join("\n");
        assert_eq!(
            text.matches("root@host:~#").count(),
            1,
            "prompt must appear exactly once: {screen:?}"
        );
    }

    #[test]
    fn post_injection_shorter_prompt_after_carriage_return_clears_stale_suffix() {
        // A carriage return only repositions the cursor. If the replacement
        // prompt is shorter and does not erase the line, the old suffix must
        // still be removed by the transport restore.
        let mut state = shell_integration_state("dup-short");
        let initial = state.filter_output(b"Last login: today\r\nvery-long-prompt# ");
        assert!(!initial.visible.is_empty());

        mark_injection_sent(&mut state);
        let ready = state.filter_output(b"\x1b]7777;NyaTermReady:dup-short\x07\rshort$ ");
        assert_eq!(
            &ready.visible[..LINE_RESTORE_PREFIX.len()],
            LINE_RESTORE_PREFIX
        );

        let screen = render_visible(&[&initial.visible, &ready.visible]);
        let text = screen.join("\n");
        assert_eq!(
            text.matches("very-long-prompt#").count(),
            0,
            "stale prompt must be removed: {screen:?}"
        );
        assert_eq!(
            text.matches("short$").count(),
            1,
            "replacement prompt must remain: {screen:?}"
        );
    }

    #[test]
    fn post_injection_prompt_tail_after_ready_at_chunk_edge_is_restored() {
        // The ready marker may arrive as the very last bytes of an arrival
        // window (prompt tail comes in the NEXT window). The restore must
        // still fire on the deferred tail, not be lost with the marker.
        let mut state = shell_integration_state("dup-4");
        let initial = state.filter_output(b"Last login: today\r\nroot@host:~# ");
        assert!(!initial.visible.is_empty());

        mark_injection_sent(&mut state);
        let ready = state.filter_output(b"> echo hi\r\n\x1b]7777;NyaTermReady:dup-4\x07");
        assert!(
            ready.visible.is_empty(),
            "tail empty at chunk edge: {ready:?}"
        );
        assert!(state.is_normal());

        let tail = state.filter_output(b"\x1b]7;file://host/root\x07root@host:~# ");
        assert_eq!(&tail.visible[..4], b"\r\x1b[K");
        assert!(tail.visible[4..].ends_with(b"root@host:~# "));

        let screen = render_visible(&[&initial.visible, &tail.visible]);
        let text = screen.join("\n");
        assert_eq!(
            text.matches("root@host:~#").count(),
            1,
            "prompt must appear exactly once: {screen:?}"
        );
    }

    #[test]
    fn post_injection_zsh_prompt_tail_replaces_the_stale_prompt() {
        // Captured from a real zsh 5.9 PTY session driven by the exact
        // NyaTerm injection: the ready tail starts with the zle right-prompt
        // fill (SGR codes, cursor-neutral), then repaints the prompt at
        // column zero of the current line. With the stale prompt already
        // visible, the restore must clear that line so the grid ends with
        // exactly one prompt.
        let mut state = shell_integration_state("dup-zsh");
        let initial = state.filter_output(b"Last login: today\r\nmint% ");
        assert_eq!(initial.visible, b"Last login: today\r\nmint% ".to_vec());

        mark_injection_sent(&mut state);
        let ready = state.filter_output(
            b" fc -p\r\n\r\x1b]7777;NyaTermReady:dup-zsh\x07\
              \x1b[1m\x1b[7m%\x1b[27m\x1b[1m\x1b[0m                                                                               \r \r\x1b]133;D;0\x07\
              \x1b]7;file://mint/home/system\x07\x1b]133;A\x07\
              \x1b]7777;NyaTermFileContext;1;b6a28c9139114ea7917b4d49f6b3fd65;422707;1000;2;L2hvbWUvc3lzdGVt;L2hvbWUvc3lzdGVt\x07\
              \r\x1b[0m\x1b[27m\x1b[24m\x1b[Jmint% \x1b]133;B\x07\x1b[K\x1b[?1h\x1b=\x1b[?2004h",
        );
        assert_eq!(&ready.visible[..4], b"\r\x1b[K");

        let screen = render_visible(&[&initial.visible, &ready.visible]);
        let text = screen.join("\n");
        assert_eq!(
            text.matches("mint%").count(),
            1,
            "zsh prompt must appear exactly once: {screen:?}"
        );
        let prompt_rows: Vec<&String> = screen
            .iter()
            .filter(|line| line.contains("mint%"))
            .collect();
        assert_eq!(prompt_rows.len(), 1);
        assert_eq!(prompt_rows[0], "mint%");
    }

    #[test]
    fn post_injection_fish_prompt_tail_replaces_the_stale_prompt() {
        // Captured from a real fish 4.2.1 PTY session driven by the exact
        // NyaTerm injection: the ready tail opens with cursor-visible/SGR
        // sequences (cursor-neutral), erases the current line and repaints
        // the prompt. The restore prefix must not add a row, and the final
        // grid must hold exactly one prompt.
        let mut state = shell_integration_state("dup-fish");
        let initial = state.filter_output(b"Last login: today\r\nsystem@mint ~> ");
        assert_eq!(
            initial.visible,
            b"Last login: today\r\nsystem@mint ~> ".to_vec()
        );

        mark_injection_sent(&mut state);
        let ready = state.filter_output(
            b" set -gx NYATERM_INJ 1\r\n\r\x1b]7777;NyaTermReady:dup-fish\x07\
              \x1b]133;D;0\x07\x1b[?25h\x1b[2m\xe2\x8f\x8e\x1b[m                                                                               \r\xe2\x8f\x8e \r\x1b[K\
              \x1b]133;D;0\x07\x1b]7;file://mint/home/system\x07\x1b]133;A\x07\
              \x1b]7777;NyaTermFileContext;1;5364b7d9681c447bb9dd5dad41d3c005;422740;1000;2;L2hvbWUvc3lzdGVt;L2hvbWUvc3lzdGVt\x07\
              \x1b]0;~\x07\x1b[m\x1b[6n\x1b[0c\x1b[?2004h\x1b[>4;1m\x1b=\
              \x1b]133;A;click_events=1\x07\x1b[92msystem\x1b[m@\x1b[mmint\x1b[m \x1b[32m~\x1b[m\x1b[m> \
              \x1b]133;B\x07\x1b[K\r\x1b[15C",
        );
        assert_eq!(&ready.visible[..4], b"\r\x1b[K");

        let screen = render_visible(&[&initial.visible, &ready.visible]);
        let text = screen.join("\n");
        assert_eq!(
            text.matches("system@mint").count(),
            1,
            "fish prompt must appear exactly once: {screen:?}"
        );
        let prompt_rows: Vec<&String> = screen
            .iter()
            .filter(|line| line.contains("system@mint"))
            .collect();
        assert_eq!(prompt_rows.len(), 1);
        assert_eq!(prompt_rows[0], "system@mint ~>");
    }

    #[test]
    fn initial_delay_can_still_inject_when_remote_outputs_nothing() {
        let state = shell_integration_state("session-1");

        assert!(state.should_inject_on_initial_delay());
        assert!(state.is_waiting_initial());
    }

    #[test]
    fn suppressing_timeout_discards_buffered_output_and_enters_normal() {
        let mut state = shell_integration_state("session-1");
        mark_injection_sent(&mut state);
        assert!(
            state
                .filter_output(b"\x1b]0;partial title")
                .visible
                .is_empty()
        );
        state.suppress_started_at = Some(Instant::now() - Duration::from_secs(9));

        let output = state.filter_output(b"only output after timeout\r\n");

        assert_eq!(output.visible, b"only output after timeout\r\n");
        assert!(output.cwd_paths.is_empty());
        assert!(output.accepted_commands.is_empty());
        assert!(state.is_normal());

        let late_marker = state.filter_output(b"\x1b]7777;NyaTermReady:session-1\x07prompt# ");
        assert_eq!(late_marker.visible, b"prompt# ");
    }

    #[test]
    fn integration_timeout_is_bounded_to_eight_seconds() {
        assert_eq!(SSH_INTEGRATION_TIMEOUT, Duration::from_secs(8));
    }

    #[test]
    fn split_ready_marker_is_consumed_once() {
        let mut state = shell_integration_state("session-1");
        mark_injection_sent(&mut state);

        let first = state.filter_output(b"stale prompt\x1b]7777;NyaTermRe");
        let second = state.filter_output(b"ady:session-1\x07prompt# ");
        let after = state.filter_output(b"next output");

        assert!(first.visible.is_empty());
        assert_eq!(second.visible, b"prompt# ");
        assert_eq!(after.visible, b"next output");
        assert!(state.is_normal());
    }

    #[test]
    fn injected_scripts_qualify_external_helpers_with_command() {
        for kind in [ShellKind::Bash, ShellKind::Zsh, ShellKind::Fish] {
            for script in [
                super::persistent_script(kind).unwrap(),
                super::cwd_only_script(kind).unwrap(),
            ] {
                assert!(
                    script.contains("command base64 | command tr -d '\\r\\n'"),
                    "{kind:?} script missing `command base64 | command tr`"
                );
                assert!(
                    !script.contains("| base64 |") && !script.contains("| tr -d"),
                    "{kind:?} script invokes unqualified base64 or tr"
                );
                assert!(
                    script.contains("command hostname"),
                    "{kind:?} script invokes unqualified hostname"
                );
            }
        }
    }

    /// Renders the given visible byte chunks through the real terminal
    /// emulator and returns the viewport as trimmed text lines.
    fn render_visible(chunks: &[&[u8]]) -> Vec<String> {
        let mut screen = nyaterm_terminal::TerminalScreen::new(80, 24);
        for chunk in chunks {
            screen.advance(chunk);
        }
        let snapshot = screen.snapshot();
        (0..snapshot.row_count())
            .map(|row| {
                snapshot
                    .line(row)
                    .unwrap_or_default()
                    .trim_end()
                    .to_string()
            })
            .collect()
    }

    fn count_subsequence(haystack: &[u8], needle: &[u8]) -> usize {
        haystack
            .windows(needle.len())
            .filter(|window| *window == needle)
            .count()
    }
}

#[cfg(all(test, unix))]
mod file_context_tests {
    use super::{OscStripper, ShellKind, bind_file_context, cwd_only_script, persistent_script};
    use nyaterm_core::terminal::file_context::ShellFileContext;
    #[test]
    fn real_shells_emit_fresh_context_and_keep_their_identity() {
        for (program, kind) in [
            ("bash", ShellKind::Bash),
            ("zsh", ShellKind::Zsh),
            ("fish", ShellKind::Fish),
        ] {
            let script = bind_file_context(kind, persistent_script(kind).unwrap());
            let script = format!("{script}\n__nyaterm_file_context\n__nyaterm_file_context\n");
            let output = match std::process::Command::new(program)
                .args(["-c", &script])
                .env("HOME", "/tmp/nyaterm-test-home")
                .current_dir("/tmp")
                .output()
            {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    eprintln!("{program} unavailable: native context probe skipped");
                    continue;
                }
                output => output.unwrap(),
            };
            assert!(output.status.success(), "{program} context probe failed");
            let text = String::from_utf8(output.stdout).unwrap();
            let contexts: Vec<_> = text
                .split('\x07')
                .filter_map(|part| ShellFileContext::parse_osc(part.trim_start_matches("\x1b]")))
                .collect();
            assert_eq!(contexts.len(), 2, "{program}");
            assert!(contexts[0].same_shell(&contexts[1]));
            assert_eq!(contexts[0].sequence, 1);
            assert_eq!(contexts[1].sequence, 2);
            assert_eq!(contexts[0].home, "/tmp/nyaterm-test-home");
            let mut stripper = OscStripper::new("\x1b]7777;NyaTermReady:test\x07", None);
            assert_eq!(stripper.push(text.as_bytes()).visible, text.as_bytes());
        }
    }

    #[test]
    fn real_shells_emit_command_ignores_user_aliases_and_functions() {
        for (program, kind) in [
            ("bash", ShellKind::Bash),
            ("zsh", ShellKind::Zsh),
            ("fish", ShellKind::Fish),
        ] {
            let prefix = match kind {
                ShellKind::Bash => {
                    "shopt -s expand_aliases\ntr(){ echo FN_TR >&2; return 1; }\nbase64(){ echo FN_B64 >&2; return 1; }\nhostname(){ echo FN_HOST >&2; return 1; }\nalias tr='echo ALIAS_TR >&2; false'\nalias base64='echo ALIAS_B64 >&2; false'\nalias hostname='echo ALIAS_HOST >&2; false'\n"
                }
                ShellKind::Zsh => {
                    "setopt aliases\nfunction tr { echo FN_TR >&2; return 1; }\nfunction base64 { echo FN_B64 >&2; return 1; }\nfunction hostname { echo FN_HOST >&2; return 1; }\nalias tr='echo ALIAS_TR >&2; false'\nalias base64='echo ALIAS_B64 >&2; false'\nalias hostname='echo ALIAS_HOST >&2; false'\n"
                }
                ShellKind::Fish => {
                    "function tr; echo FN_TR >&2; return 1; end\nfunction base64; echo FN_B64 >&2; return 1; end\nfunction hostname; echo FN_HOST >&2; return 1; end\n"
                }
                _ => continue,
            };
            for base in [
                persistent_script(kind).unwrap(),
                cwd_only_script(kind).unwrap(),
            ] {
                let script = format!("{prefix}{base}\n__nyaterm_emit_command 'ls -la'\n");
                let output = match std::process::Command::new(program)
                    .args(["-c", &script])
                    .output()
                {
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        eprintln!("{program} unavailable: alias probe skipped");
                        continue;
                    }
                    output => output.unwrap(),
                };
                assert!(
                    output.status.success(),
                    "{program} emit_command probe failed: stderr={}",
                    String::from_utf8_lossy(&output.stderr)
                );
                assert!(
                    output.stderr.is_empty(),
                    "{program} leaked stderr when invoking aliases: {}",
                    String::from_utf8_lossy(&output.stderr)
                );
                let stdout = String::from_utf8_lossy(&output.stdout);
                assert!(
                    stdout.contains("\x1b]7777;NyaTermCommand:bHMgLWxh\x07"),
                    "{program} missing encoded command marker in stdout={stdout:?}"
                );
            }
        }
    }
}
