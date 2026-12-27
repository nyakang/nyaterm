# External Agent ACP migration

## Rollout status

This change introduces the ACP v1 backend, instance-based Agent configuration and desktop integration. It does **not** satisfy the final removal gate for the old protocol clients.

| Strategy | Adapter | Engine | Execution admission |
| --- | --- | --- | --- |
| Claude | claude-agent-acp 0.110.0 | Claude Code 2.1.330 (SDK 0.3.330) | Windows strict MCP-only policy; exact adapter and engine checks |
| Codex | @agentclientprotocol/codex-acp 2.10.0 | Codex 0.171.0 | Windows/Linux; inherited MCP servers disabled, native tools and startup hooks excluded |
| Gemini CLI | `gemini --acp` | Agent-owned | Generic ACP v1; Windows/Linux/macOS |
| [Antigravity CLI](https://antigravity.google/docs/cli/acp) | `agy acp` | Agent-owned | Generic ACP v1; Windows/Linux/macOS |
| OpenCode | `opencode acp` | Agent-owned | Generic ACP v1; Windows/Linux/macOS |
| Custom ACP | User-specified executable and argument array | Agent-owned | Generic ACP v1; Windows/Linux/macOS |
| Unknown strategy ID | Saved verbatim | Unknown | Disabled |

Codex ACP is enabled on Windows and Linux. Unix children now start in an owned process group; cleanup kills that group before joining pipe readers. Claude on Linux and both strict strategies on macOS remain gated pending platform acceptance. The generic strategies are enabled on all three desktop platforms; validation evidence is listed separately below.

Users install adapters themselves. Nothing in the product downloads an engine. The acceptance installation under `target/acp-validation` is a local test fixture, not a runtime dependency. Extra startup arguments are retained in configuration but refused by the strict Codex/Claude strategies. Generic strategies pass the array directly to the process. Npm and bundled Claude engine layouts are recognized; unrecognized layouts/versions fail closed instead of using an arbitrary CLI from PATH.

## Generic ACP agents

The preset directory is shared by profile creation and settings. New profiles are disabled until enabled and applied. Gemini uses the current `--acp` flag; older Gemini installations may require `--experimental-acp`, which can be set in Advanced settings. Antigravity CLI is a separate preset using `agy` with the `acp` subcommand; existing Gemini profiles retain their saved executable and arguments. OpenCode uses the `acp` subcommand. Custom ACP profiles require an executable and, if needed, arguments. NyaTerm does not download or install an Agent.

Generic agents retain their own local tools, hooks, settings, and other MCP servers. They run with the user's machine permissions, not in a NyaTerm sandbox. NyaTerm can only review permission requests the Agent actually sends over ACP. Each such request gets a single-use Allow once / Deny card; no approval is inferred from tool names, titles, or an Agent claiming to be NyaTerm. There is no Allow always fallback. NyaTerm MCP keeps its independent capability approvals, so an Agent-side confirmation can be followed by an MCP confirmation.

The client advertises neither file nor terminal execution capabilities. Approval replies are asynchronous, bounded to 32 pending requests, session/profile/job-bound, and invalidated on cancellation or task completion. Review payloads are bounded and never logged or persisted; incomplete payloads cannot be approved. Environment overrides cannot inject NyaTerm MCP credentials or process loaders. MCP credentials are delivered only to the injected helper. Generic configuration directories are supplied through the Agent's own arguments or environment, not a guessed cross-provider variable.

Generic startup negotiates ACP v1 without requiring `--version` or pinning an engine version. Authentication status and logout are optional capabilities; a successful handshake with no status API is shown as sign-in status unknown. Models use `configOptions` when available, falling back to legacy `models` and `session/set_model`. An explicit unsupported model fails rather than silently selecting another one. Resume/load requires advertised support and preserves history on failure; use New chat from history when the Agent cannot restore a session.

History uses the additive `acp` backend identifier for new generic strategies, retaining the existing Codex/Claude backend values. Profiles reuse schema 8 with new strategy IDs; unknown strategies and extension fields remain preserved, and existing profiles are not reseeded. Secrets keep their existing encryption and backup contracts.

## Architecture and ownership

- `nyaterm-core::ai::external_agents`: profile identity, secret environment values, legacy migration, compatibility aliases and session bindings. No UI or I/O.
- `nyaterm-agent-client::acp`: Rust SDK 5.5.1, discovery, exact-version policy, bounded protocol transport, authentication, session setup, model selection and cancellation. Child processes remain owned by the existing process-tree guard.
- Desktop: profile editing, worker scheduling, generation validation, MCP credentials/approvals, transcript persistence and presentation. The internal NyaTerm agent keeps its own runtime.
- Store: encrypted environment values using the existing credential/master-key formats and portable backup/sync path. No database table or key was renamed. ACP launch profiles are device-local in the current field-level cloud-sync schema (as the old Codex/Claude settings were); portable backup and legacy raw snapshot paths retain their encrypted values.

The old `codex`, `claude_code`, `account`, and `probe` clients are retained until the full acceptance gate passes. Desktop chat dispatch uses ACP for external agents; it never silently falls back to a private protocol when ACP fails. Codex now has a version-pinned execution path; the remaining migration and platform gates below still apply before removing the private-protocol clients.

## Policy details

ACP is a communication protocol, not a sandbox. The pinned Claude strategy removes native tools (`tools: []`), inherited settings sources and extra MCP servers, disables hooks and tool search, refuses bypass mode, and explicitly selects the advertised `default` approval mode before any prompt (including restored sessions). The adapter overwrites SDK `permissionMode`, so setting that SDK option alone is insufficient.

MCP servers and settings are sent through SDK initialization over stdin (`mcpServersDelivery` / `settingsDelivery`: `initialize`), not command-line JSON. The host chooses the verified engine; inherited engine overrides and Node preload settings are removed. No stderr, prompts, tokens, account identity or raw protocol errors are logged.

The strict Claude policy accepts only structured NyaTerm MCP identities for the active session and only `allow_once`. Actual capability/terminal approval remains in the NyaTerm MCP host. File and terminal ACP client capabilities are not advertised. Cancel/timeout revoke the request credential before sending cancellation and reaping the child tree. A periodic timer continues cancellation checks under a stream of notifications.

Codex admission pins both adapter 2.10.0 and engine 0.171.0. Before each launch, a bounded app-server `config/read` resolves the effective configuration and its layers, including untrusted project layers that ACP will make trusted. Every inherited MCP server is explicitly disabled through Codex's per-server `enabled` setting. The request's helper and credentials use the reserved `nyaterm_embedded` identity; a pre-existing definition of that identity fails admission rather than merging its transport or environment. Settings, authentication files and existing CLI MCP entries are not rewritten.

A private, temporary launcher applies native-tool, plugin, hook and notification restrictions before app-server initialization, as well as at session setup. It contains only the verified engine path and static restrictions. Read-only mode is explicitly selected on both new and resumed sessions. Configuration is resolved again on each launch; this adapter policy is not an OS sandbox against another process concurrently modifying the user's configuration.

Some Codex models require Code Mode even for MCP calls. NyaTerm enables the Code Mode host when it finds `codex-code-mode-host` (`.exe` on Windows) beside the pinned engine. The model still selects its tool format. Direct-tool models can run without that helper. Code Mode calls to NyaTerm use the same MCP approvals as direct calls. The pinned engine can list `apply_patch` in Code Mode, but NyaTerm rejects native edit approvals.

On Windows, the launcher and Codex session use ordinary drive or UNC paths after checking that they resolve to the original canonical paths. This lets Codex match project configuration on both new and resumed sessions. Saved session bindings retain their canonical spelling.

Codex permission requests reference partial tool updates. The client records pending calls only from structured notifications identifying `nyaterm_embedded`, requires the adapter's `is_mcp_tool_approval` marker, and consumes the matching ID once. Only `allow_once` is selected. Native approvals, unknown IDs, completed calls and foreign sessions are rejected. This permits the call to reach the NyaTerm MCP host, whose Confirm/Observer/session-scope policy remains authoritative; it does not grant terminal execution itself. Codex's three resource-list/read tools remain available but can only address the enabled NyaTerm server.

The retained private app-server client also accepts only current-thread NyaTerm MCP tool confirmations with an empty form schema. Resuming refreshes the MCP credential and approval policy, fixing #1318 for backports to the pre-ACP integration.

## Request timeouts

The configured AI request timeout bounds external ACP setup through initialization,
session creation/restoration, approval-mode negotiation and model selection. Once
`session/prompt` begins, the turn has no total deadline: reasoning, tool execution
and permission waits may continue until completion or explicit cancellation.
Cancellation still revokes pending approvals and MCP credentials, notifies the
Agent, and terminates its owned process tree after the existing grace period.
Inspect, authentication and logout operations retain their deadlines. Version and
Codex configuration probes retain their separate startup limits. Built-in AI
request and tool-step timeout policies are unchanged; no settings format changes
are required.

## Compatibility

Settings schema 8 adds `external_agents`. An absent field migrates legacy Codex and Claude settings exactly once to `builtin-codex` and `builtin-claude`; an empty list means intentionally deleted profiles and is not reseeded. Old executable paths remain legacy engine hints, never ACP adapter commands. Unknown strategy IDs and profile extension fields survive saves. Legacy fields remain serialized for supported-data compatibility.

Environment values remain masked in UI snapshots. Chat and account workers resolve those masks from encrypted storage by profile ID, row ID and variable name, preserving unsaved explicit values. Duplicating a profile clears its environment values and leaves the new instance disabled; credentials must be entered for that instance.

The model input accepts an Agent model ID and validates it against the session’s negotiated model options; changing the model does not invalidate the session binding.

An ACP binding records profile ID, protocol, configuration revision, working directory, configuration directory and external session ID. Launch-affecting edits increment the revision. A binding cannot resume under another instance, revision or directory. Restore uses advertised `session/resume`, falling back to advertised `session/load`; it never retries failed restoration as `session/new`. Replayed messages are not appended again.

Private-protocol sessions have no verified strict launch provenance. Their text and original IDs remain readable, but continuation requires the explicit **New chat from history** action. This opens a reviewable draft in a new local conversation, without sending it or executing command cards. It does not claim to restore the original agent's private state. Disabling history recording also means no external resume binding is persisted.

## Validation and removal gate

Build fixture executables:

```powershell
cargo build -p nyaterm-agent-client --examples
python -X utf8 scripts/tests/acp_adapter_acceptance.py claude PATH_TO_CLAUDE_AGENT_ACP
python -X utf8 scripts/tests/acp_adapter_acceptance.py claude PATH_TO_CLAUDE_AGENT_ACP --native
```

The real-adapter test uses a loopback synthetic model and a harmless MCP executable. It inspects the actual model tool catalog, requests the tool, restores the session in a new adapter process, and checks that the second invocation uses the new request's MCP environment. Both variants seed conflicting project MCP and startup-hook configuration and assert neither starts. The `--native` variant deliberately returns a Bash call from the synthetic model and verifies the engine rejects it without executing the marker command. It does not call a paid model or use user credentials. The Codex-specific acceptance probe below covers the restored execution path.

Unit/fixture coverage includes profile migration and deletion, unknown fields, masked secret identity, encrypted environment backup/sync, corruption rejection, instance-bound history, stale account results, replay suppression, foreign-session notifications, native permission denial, cancellation, timeout, EOF, refusals, oversized frames and consumer failure.

On Windows, run the workspace tests with `$env:RUST_MIN_STACK = '8388608'` in the test shell. The default Rust test-thread stack overflowed in the existing remote-monitor test `compact_login_entry_and_popover_fit_narrow_cards_in_both_themes`; increasing the stack allows that test to complete without changing product code.

### Recorded local validation (Windows)

| Check | Result |
| --- | --- |
| `cargo check --workspace` | Passed |
| Workspace unit/integration suites with the 8 MiB test stack | 7,588 passed, 73 ignored |
| Final credential change: core and desktop suites | Core: 1,085 passed including integration tests; desktop: 3,023 passed initially, and the new credential regression passed after correcting its fixture-directory prefix |
| `cargo test -p nyaterm-store` after the credential change | 375 passed, 3 ignored |
| `cargo test --workspace --doc` | 26 passed, 1 ignored |
| `cargo fmt --all -- --check` | Passed |
| `cargo clippy --workspace --all-targets` | Passed without warnings |
| `python scripts/ci/check_architecture.py` and `git diff --check` | Passed |
| Real Claude adapter, normal MCP + fresh-process resume | Passed |
| Real Claude adapter, forced native Bash + inherited MCP/hooks | Passed; native execution and inherited configuration stayed blocked |

The workspace test invocation completed all unit/integration suites, then its desktop doctest dependency lookup failed while a second Cargo build updated the shared target directory. All workspace doctests subsequently passed when rerun serially. Run Cargo validation commands sequentially. The final credential fix was revalidated in the affected core, desktop and store packages; the fixture-prefix correction changed no production behavior.

Before deleting legacy clients or making this a complete replacement release, require: old-session behavior; model selection; real authentication flows; desktop integration tests and visual verification; the remaining platform coverage. The local Windows synthetic-model tests are evidence for the paths exercised, not an OS sandbox guarantee.

### Codex approval regression validation

```sh
cargo build -p nyaterm-agent-client --examples
python scripts/tests/codex_acp_acceptance.py /path/to/codex-acp
python scripts/tests/codex_acp_acceptance.py /path/to/codex-acp --native
python scripts/tests/codex_acp_acceptance.py /path/to/codex-acp --code-mode
python scripts/tests/codex_acp_acceptance.py /path/to/codex-acp --code-mode --native
python scripts/tests/codex_acp_acceptance.py /path/to/codex-acp --patch
```

The Code Mode cases use a model from the pinned engine's bundled catalog. They check the tools exposed inside `exec` and exercise both a fresh and a resumed session. The separate `--patch` case expects the adapter to cancel the first turn and verifies that the file was never created.

The probe uses an isolated configuration, loopback Responses API and synthetic MCP tool. It verifies a real tool call, fresh credentials on a fresh-process resume, rejection of a forced native command, and that inherited public/project MCP servers and a startup hook do not execute. It checks that source configuration files are unchanged. `CARGO_TARGET_DIR` selects examples built outside the workspace target directory. The validated npm adapter resolves its own Codex 0.171.0 dependency; another global Codex version is not substituted. Windows end-to-end UI verification remains required.

### Generic strategy validation

Run the portable Rust fixture (no model calls, credentials, or shell dependencies):

```sh
cargo test -p nyaterm-agent-client --features test-support
cargo run -p nyaterm-agent-client --example acp_probe -- opencode /path/to/opencode
cargo run -p nyaterm-agent-client --example acp_probe -- gemini /path/to/gemini
cargo run -p nyaterm-agent-client --example acp_probe -- antigravity /path/to/agy
```

The default-off `test-support` feature supplies a deterministic peer executable and approval fixtures for desktop tests. Tests cover the Antigravity preset's `acp` startup arguments through inspection, authentication and prompting, concurrent permission requests, continued streaming while waiting for approval, foreign sessions, single-use decisions, cancellation, optional authentication, both model interfaces, replay suppression, unsupported resume, timeout, and process exit. Run real-Agent probes with isolated configuration and record the Agent version and OS. A handshake does not validate model calls, interactive login, or tool execution.

Linux handshake checks on 2026-11-28 passed with OpenCode 2.3.0 (`opencode acp`, one authentication method) and Gemini CLI 0.71.1 (`gemini --acp`, four authentication methods), using the Rust `acp_probe` and isolated empty configuration directories. No user credentials or model requests were used. Interactive authentication, real model/tool calls, and Windows/macOS native execution are not established by those checks.

Linux validation used an isolated Cargo target directory because concurrent builds were replacing artifacts in the shared target. `cargo check --workspace`, `cargo clippy --workspace --all-targets`, formatting, and architecture checks passed. Core (1,113 unit tests), store (398 unit tests), i18n, generic protocol fixtures, and Agent settings tests passed. The legacy Codex fixture hit a transient executable-busy error and passed on a separate rerun.

The remaining workspace suites initially reported an ACP approval click failure, an Android startup cancellation failure, and a file-permission failure. The approval callback was corrected to defer its panel snapshot update; the final `cargo test --workspace acp_ -- --test-threads=1` passed, including actual Allow once / Deny clicks and stale approval ownership checks. Android cancellation passed on a separate rerun; the file-permission test passed as a non-root user (the full run was root, which can write to read-only files). These reruns do not represent a second clean full-workspace run.
