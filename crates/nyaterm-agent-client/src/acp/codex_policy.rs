//! Version-specific Codex admission. No configuration files or saved credentials are edited.
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use nyaterm_core::ai::external_agents::ExternalAgentProfile;
use serde_json::{Value, json};

use crate::acp::{AgentError, policy};
use crate::external_process::{ExternalAgentChild, spawn_reader};

pub(super) const SERVER_NAME: &str = "nyaterm_embedded";

// Keep startup (including plugin/hook initialization) and thread creation in sync.
const DISABLED_FEATURES: &[&str] = &[
    "shell_tool",
    "unified_exec",
    "apply_patch_freeform",
    "js_repl",
    "code_mode",
    "code_mode_prewarm",
    "multi_agent",
    "multi_agent_v2",
    "collab",
    "apps",
    "connectors",
    "plugins",
    "hooks",
    "codex_hooks",
    "plugin_hooks",
    "browser_use",
    "computer_use",
    "image_generation",
    "view_image",
    "memory_tool",
    "memories",
    "shell_snapshot",
    "shell_snapshot_v2",
    "goals",
    "collaboration_modes",
    "request_permissions",
    "request_permissions_tool",
];

fn features(code_mode_host: bool) -> impl Iterator<Item = (&'static str, bool)> {
    DISABLED_FEATURES.iter().map(|&name| (name, false)).chain([
        ("code_mode_host", code_mode_host),
        ("default_mode_request_user_input", true),
        ("send_message_to_user_async", true),
    ])
}

fn startup_overrides(code_mode_host: bool) -> impl Iterator<Item = String> {
    features(code_mode_host)
        .map(|(name, enabled)| format!("features.{name}={enabled}"))
        .chain(
            [
                "web_search=\"disabled\"",
                "notify=[]",
                "tools.experimental_request_user_input.enabled=true",
                "tools.update_plan.enabled=false",
            ]
            .map(str::to_owned),
        )
}

pub(super) fn config(code_mode_host: bool) -> Value {
    let features = features(code_mode_host)
        .map(|(name, enabled)| (name.to_owned(), Value::Bool(enabled)))
        .collect::<serde_json::Map<_, _>>();
    json!({
        "sandbox_mode": "read-only",
        "approval_policy": "on-request",
        "approvals_reviewer": "user",
        "web_search": "disabled",
        "notify": [],
        "tools": {
            "experimental_request_user_input": {"enabled": true},
            "update_plan": {"enabled": false}
        },
        "features": features
    })
}

// Code Mode is a transport for models that require it. Do not opt direct-tool
// models into it or allow a helper from the workspace or PATH.
fn bundled_code_mode_host(engine: &Path) -> bool {
    let host = engine.with_file_name(if cfg!(windows) {
        "codex-code-mode-host.exe"
    } else {
        "codex-code-mode-host"
    });
    host.is_file() && host.canonicalize().is_ok_and(|resolved| resolved == host)
}

pub(super) struct CodexLaunch {
    // The shim contains only the verified engine path and static restrictions, never credentials.
    _directory: tempfile::TempDir,
    shim: PathBuf,
    config: Value,
}

impl CodexLaunch {
    pub(super) fn prepare(
        profile: &ExternalAgentProfile,
        engine: &Path,
        cwd: &Path,
        cancel: &AtomicBool,
    ) -> Result<Self, AgentError> {
        let effective = read_config(profile, engine, cwd, cancel)?;
        let code_mode_host = bundled_code_mode_host(engine);
        let mut config = config(code_mode_host);
        config["mcp_servers"] = session_config(&effective)?;
        let directory = tempfile::Builder::new()
            .prefix("nyaterm-codex-policy-")
            .tempdir()
            .map_err(|_| AgentError::Transport)?;
        let shim = directory
            .path()
            .join(if cfg!(windows) { "codex.cmd" } else { "codex" });
        std::fs::write(&shim, shim_source(engine, code_mode_host)?)
            .map_err(|_| AgentError::Transport)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o700))
                .map_err(|_| AgentError::Transport)?;
        }
        Ok(Self {
            _directory: directory,
            shim,
            config,
        })
    }

    pub(super) fn configure(&self, command: &mut Command) {
        command
            .env("CODEX_PATH", &self.shim)
            .env("CODEX_CONFIG", self.config.to_string());
    }
}

fn session_config(effective: &Value) -> Result<Value, AgentError> {
    let config = effective
        .get("config")
        .and_then(Value::as_object)
        .ok_or(AgentError::PolicyUnavailable)?;
    let mut servers = serde_json::Map::new();
    // ACP marks the requested workspace trusted. Include currently ignored layers,
    // because their servers can become effective when the adapter starts the thread.
    let layers = effective["layers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|layer| layer["config"].as_object());
    for config in std::iter::once(config).chain(layers) {
        if let Some(existing) = config.get("mcp_servers") {
            let existing = existing.as_object().ok_or(AgentError::PolicyUnavailable)?;
            // Never deep-merge our credential or transport with a user-defined server of the same name.
            if existing.contains_key(SERVER_NAME) {
                return Err(AgentError::PolicyUnavailable);
            }
            for name in existing.keys() {
                servers.insert(name.clone(), json!({"enabled": false}));
            }
        }
    }
    Ok(Value::Object(servers))
}

#[cfg(windows)]
pub(super) fn windows_path(canonical: &str) -> Result<String, AgentError> {
    // cmd.exe and Codex project matching both require ordinary paths. Win32
    // can trim trailing dots or spaces, so verify the converted path as well.
    let path = strip_windows_extended_prefix(canonical);
    if path.starts_with(r"\\?\")
        || (path != canonical
            && !std::fs::canonicalize(&path).is_ok_and(|target| target.as_os_str() == canonical))
    {
        return Err(AgentError::Configuration("Invalid Codex path"));
    }
    Ok(path)
}

fn shim_source(engine: &Path, code_mode_host: bool) -> Result<String, AgentError> {
    let engine = engine
        .to_str()
        .ok_or(AgentError::Configuration("Invalid Codex executable path"))?;
    if engine.contains(['\r', '\n', '\0']) {
        return Err(AgentError::Configuration("Invalid Codex executable path"));
    }
    #[cfg(windows)]
    {
        // No delayed expansion; double percent signs in a batch literal. The verified
        // engine is a native executable, so no CALL reparsing is needed.
        if engine.contains('"') {
            return Err(AgentError::Configuration("Invalid Codex executable path"));
        }
        let engine = windows_path(engine)?;
        let flags = startup_overrides(code_mode_host)
            .map(|flag| format!(" -c \"{}\"", flag.replace('"', "\\\"")))
            .collect::<String>();
        Ok(format!(
            "@echo off\r\nsetlocal DisableDelayedExpansion\r\n\"{}\" %*{flags}\r\nexit /b %errorlevel%\r\n",
            engine.replace('%', "%%")
        ))
    }
    #[cfg(not(windows))]
    {
        let quote = |value: &str| format!("'{}'", value.replace('\'', "'\\''"));
        let flags = startup_overrides(code_mode_host)
            .map(|flag| format!(" -c {}", quote(&flag)))
            .collect::<String>();
        Ok(format!("#!/bin/sh\nexec {} \"$@\"{flags}\n", quote(engine)))
    }
}

/// Convert a Windows extended-length DOS or UNC path to the equivalent path
/// accepted by `cmd.exe`. Other device namespaces remain unchanged because
/// removing their marker would change the target rather than its spelling.
#[cfg(any(windows, test))]
fn strip_windows_extended_prefix(path: &str) -> String {
    const UNC_PREFIX: &str = "\\\\?\\UNC\\";
    const EXTENDED_PREFIX: &str = "\\\\?\\";
    let has_prefix = |prefix: &str| {
        path.as_bytes()
            .get(..prefix.len())
            .is_some_and(|actual| actual.eq_ignore_ascii_case(prefix.as_bytes()))
    };

    if has_prefix(UNC_PREFIX) {
        return format!("\\\\{}", &path[UNC_PREFIX.len()..]);
    }
    if has_prefix(EXTENDED_PREFIX) {
        let rest = &path[EXTENDED_PREFIX.len()..];
        if rest.as_bytes().get(1) == Some(&b':')
            && matches!(rest.as_bytes().get(2).copied(), Some(b'\\' | b'/'))
        {
            return rest.to_owned();
        }
    }
    path.to_owned()
}

fn read_config(
    profile: &ExternalAgentProfile,
    engine: &Path,
    cwd: &Path,
    cancel: &AtomicBool,
) -> Result<Value, AgentError> {
    inspect_engine(profile, engine, cwd, cancel, |query| {
        query("config/read", json!({"cwd":cwd,"includeLayers":true}))
    })
}

pub(super) fn catalog(
    profile: &ExternalAgentProfile,
    engine: &Path,
    cwd: &Path,
    cancel: &AtomicBool,
) -> Result<super::CodexCatalog, AgentError> {
    inspect_engine(profile, engine, cwd, cancel, |query| {
        let config = query("config/read", json!({"cwd":cwd,"includeLayers":false}))?;
        let mut catalog = super::CodexCatalog::default();
        let mut cursor = None::<String>;
        for _ in 0..16 {
            let page = query("model/list", json!({"cursor":cursor,"limit":100}))?;
            catalog.append_page(&page)?;
            cursor = page["nextCursor"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            if cursor.is_none() {
                catalog.select_default(config["config"]["model"].as_str());
                return Ok(catalog);
            }
        }
        Err(AgentError::Protocol("too many model pages"))
    })
}

type Query<'a> = dyn FnMut(&str, Value) -> Result<Value, AgentError> + 'a;

fn inspect_engine<T>(
    profile: &ExternalAgentProfile,
    engine: &Path,
    cwd: &Path,
    cancel: &AtomicBool,
    read: impl FnOnce(&mut Query<'_>) -> Result<T, AgentError>,
) -> Result<T, AgentError> {
    let mut command = Command::new(engine);
    policy::configure(&mut command, profile)?;
    command
        .arg("app-server")
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // Inspecting config never needs a Code Mode process.
    for flag in startup_overrides(false) {
        command.arg("-c").arg(flag);
    }
    let mut child = ExternalAgentChild::spawn(&mut command).map_err(|_| AgentError::Transport)?;
    let mut stdin = child.take_stdin().ok_or(AgentError::Transport)?;
    let stdout = child.take_stdout().ok_or(AgentError::Transport)?;
    let (tx, rx) = mpsc::sync_channel(16);
    child.own_reader(spawn_reader("nyaterm-codex-policy", move || {
        let mut reader = BufReader::new(stdout);
        loop {
            let mut bytes = Vec::new();
            if !matches!(reader.by_ref().take(8 * 1024 * 1024 + 1).read_until(b'\n', &mut bytes), Ok(n) if n > 0 && n <= 8 * 1024 * 1024) { break; }
            let value = serde_json::from_slice::<Value>(&bytes).map_err(|_| AgentError::Protocol("config encoding"));
            if tx.send(value).is_err() { break; }
        }
    }).map_err(|_| AgentError::Transport)?);
    let deadline = Instant::now() + Duration::from_secs(20);
    let result = (|| {
        let mut id = 0u32;
        let mut query = |method: &str, params: Value| {
            id += 1;
            serde_json::to_writer(
                &mut stdin,
                &json!({"id":id,"method":method,"params":params}),
            )
            .map_err(|_| AgentError::Transport)?;
            stdin
                .write_all(b"\n")
                .and_then(|_| stdin.flush())
                .map_err(|_| AgentError::Transport)?;
            loop {
                if cancel.load(Ordering::Acquire) {
                    return Err(AgentError::Cancelled);
                }
                if Instant::now() >= deadline {
                    return Err(AgentError::Timeout);
                }
                let response = match rx.recv_timeout(Duration::from_millis(25)) {
                    Ok(value) => value?,
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(_) => return Err(AgentError::Transport),
                };
                if response["id"] != id {
                    continue;
                }
                if response.get("error").is_some() {
                    return Err(AgentError::PolicyUnavailable);
                }
                if id == 1 {
                    stdin
                        .write_all(b"{\"method\":\"initialized\"}\n")
                        .and_then(|_| stdin.flush())
                        .map_err(|_| AgentError::Transport)?;
                }
                return response
                    .get("result")
                    .cloned()
                    .ok_or(AgentError::PolicyUnavailable);
            }
        };
        query(
            "initialize",
            json!({"clientInfo":{"name":"nyaterm","version":env!("CARGO_PKG_VERSION")},"capabilities":{"experimentalApi":true}}),
        )?;
        read(&mut query)
    })();
    // Release the bounded channel before joining the reader during child cleanup.
    drop(rx);
    result
}

#[cfg(test)]
mod tests {
    use super::{
        SERVER_NAME, bundled_code_mode_host, config, session_config, shim_source,
        strip_windows_extended_prefix,
    };
    use serde_json::json;
    use std::path::Path;

    #[test]
    fn code_mode_requires_a_regular_host_beside_the_engine() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let engine = root.join("codex");
        let host = root.join(format!(
            "codex-code-mode-host{}",
            std::env::consts::EXE_SUFFIX
        ));
        assert!(!bundled_code_mode_host(&engine));
        std::fs::create_dir(&host).unwrap();
        assert!(!bundled_code_mode_host(&engine));
        std::fs::remove_dir(&host).unwrap();
        std::fs::write(&host, b"fixture").unwrap();
        assert!(bundled_code_mode_host(&engine));
    }

    #[test]
    fn enabling_the_code_mode_host_preserves_startup_and_thread_restrictions() {
        for enabled in [false, true] {
            let source = shim_source(Path::new("/fixture/codex"), enabled).unwrap();
            let thread = config(enabled);
            assert_eq!(thread["sandbox_mode"], "read-only");
            assert_eq!(thread["approval_policy"], "on-request");
            assert_eq!(thread["approvals_reviewer"], "user");
            assert_eq!(thread["features"]["code_mode_host"], enabled);
            for name in [
                "default_mode_request_user_input",
                "send_message_to_user_async",
            ] {
                assert_eq!(thread["features"][name], true);
                assert!(source.contains(&format!("features.{name}=true")));
            }
            assert_eq!(
                thread["tools"]["experimental_request_user_input"]["enabled"],
                true
            );
            assert!(source.contains("tools.experimental_request_user_input.enabled=true"));
            assert!(source.contains(&format!("features.code_mode_host={enabled}")));
            for name in [
                "code_mode",
                "code_mode_prewarm",
                "shell_tool",
                "unified_exec",
                "apply_patch_freeform",
                "js_repl",
                "plugins",
                "hooks",
            ] {
                assert_eq!(thread["features"][name], false);
                assert!(source.contains(&format!("features.{name}=false")));
            }
        }
    }

    #[test]
    fn inherited_servers_are_disabled_and_reserved_identity_cannot_be_merged() {
        let config = session_config(&json!({"config":{"mcp_servers":{"nyaterm":{"url":"https://fixture.invalid"},"other":{"command":"forbidden"}}}})).unwrap();
        assert_eq!(
            config,
            json!({"nyaterm":{"enabled":false},"other":{"enabled":false}})
        );
        assert!(
            session_config(
                &json!({"config":{"mcp_servers":{SERVER_NAME:{"command":"forbidden"}}}})
            )
            .is_err()
        );
        assert!(session_config(&json!({})).is_err());
        assert_eq!(
            session_config(&json!({"config":{},"layers":[{"config":{"mcp_servers":{"untrusted_project":{"command":"forbidden"}}}}]})).unwrap(),
            json!({"untrusted_project":{"enabled":false}})
        );
    }

    #[test]
    fn launcher_quotes_engine_path_without_putting_credentials_in_arguments() {
        assert!(shim_source(Path::new("/fixture/bad\npath"), false).is_err());
        let source = shim_source(Path::new("/fixture/some path/codex"), false).unwrap();
        assert!(source.contains("features.plugins=false"));
        assert!(!source.contains("TOKEN"));
    }

    #[test]
    fn windows_extended_local_paths_are_made_cmd_compatible() {
        assert_eq!(
            strip_windows_extended_prefix(r"\\?\C:\Program Files\Codex\codex.exe"),
            r"C:\Program Files\Codex\codex.exe"
        );
    }

    #[test]
    fn windows_prefix_checks_preserve_unicode_directory_names() {
        for path in [r"C:\工具\codex.exe", r"\\主机\共享\codex.exe"] {
            assert_eq!(strip_windows_extended_prefix(path), path);
        }
        assert_eq!(
            strip_windows_extended_prefix(r"\\?\C:\工具\codex.exe"),
            r"C:\工具\codex.exe"
        );
        assert_eq!(
            strip_windows_extended_prefix(r"\\?\unc\主机\共享\codex.exe"),
            r"\\主机\共享\codex.exe"
        );
    }

    #[test]
    fn windows_extended_unc_paths_are_made_cmd_compatible() {
        assert_eq!(
            strip_windows_extended_prefix(r"\\?\UNC\server\share\codex.exe"),
            r"\\server\share\codex.exe"
        );
    }

    #[test]
    fn ordinary_windows_paths_are_left_unchanged() {
        assert_eq!(
            strip_windows_extended_prefix(r"C:\Program Files\Codex\codex.exe"),
            r"C:\Program Files\Codex\codex.exe"
        );
    }

    #[test]
    fn unsupported_windows_device_namespaces_are_left_unchanged() {
        assert_eq!(
            strip_windows_extended_prefix(r"\\?\GLOBALROOT\Device\HarddiskVolume1\codex.exe"),
            r"\\?\GLOBALROOT\Device\HarddiskVolume1\codex.exe"
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_shim_does_not_emit_an_extended_path_for_cmd() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("Codex engine.exe");
        std::fs::write(&file, b"").unwrap();
        let engine = file.canonicalize().unwrap();
        let source = shim_source(&engine, false).expect("valid Windows Codex path");
        assert!(
            source.contains(
                &strip_windows_extended_prefix(engine.to_str().unwrap()).replace('%', "%%")
            )
        );
        assert!(!source.contains(r"\\?\"));
    }

    #[cfg(windows)]
    #[test]
    fn windows_launcher_rejects_paths_without_an_equivalent_batch_spelling() {
        assert!(shim_source(Path::new(r"\\?\Volume{fixture}\codex.exe"), true).is_err());
        let directory = tempfile::tempdir().unwrap();
        let engine = directory.path().join("codex.exe");
        std::fs::write(&engine, b"").unwrap();
        // A trailing dot is significant for verbatim paths but trimmed by Win32.
        let alias = directory.path().canonicalize().unwrap().join("codex.exe.");
        assert!(shim_source(&alias, true).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn windows_launcher_runs_the_canonical_engine_with_startup_restrictions() {
        use std::os::windows::process::CommandExt as _;
        use std::process::Command;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

        let directory = tempfile::tempdir().unwrap();
        let engine = directory.path().join("Codex %PATH% !.exe");
        // Use cmd's echo as a stand-in for the engine so the test observes its arguments.
        std::fs::copy(std::env::var_os("ComSpec").unwrap(), &engine).unwrap();
        let engine = engine.canonicalize().unwrap();
        let shim = directory.path().join("codex.cmd");
        std::fs::write(&shim, shim_source(&engine, true).unwrap()).unwrap();
        let output = Command::new(shim)
            .args(["/d", "/c", "echo", "app-server"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", output.status);
        let args = String::from_utf8(output.stdout).unwrap();
        assert!(args.starts_with("app-server "));
        assert!(args.contains("features.code_mode_host=true"));
        assert!(args.contains("features.plugins=false"));
        assert!(args.contains("features.shell_tool=false"));
    }
}
