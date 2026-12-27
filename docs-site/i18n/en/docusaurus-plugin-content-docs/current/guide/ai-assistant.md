# AI Assistant

NyaTerm includes an AI Assistant panel that can start from terminal context, selected text, file operations, or a manual prompt. It supports two working modes: **Ask** and **Agent**.

## Working modes

### Ask mode

Ask is the default mode and fits one-off help:

- Generate commands
- Explain terminal output
- Analyze errors
- Derive a fix command from selected text

Commands returned by AI are shown as structured cards with risk labels.

### Agent mode

Agent mode lets AI perform multi-step work. It uses a ReAct-style loop: observe terminal output → decide the next command → execute → observe again until the task is complete or a step limit is reached.

Agent mode characteristics:

- Requires an active terminal session
- Shows each command's state: running, completed, failed, timed out, needs approval, or blocked by policy
- Configurable maximum steps and per-step timeout in **Settings → AI → Agent Settings**
- Uses `Terminal Output Lines` to control how much AI-executed command output is shown inline near the terminal
- The selected agent’s permissions determine when NyaTerm asks for approval

## Agent tools, plans and questions

When Codex asks a structured question, a card appears above the chat input. Choose an option or type a custom answer when offered. For a group of questions, use **Previous** and **Next** to review your answers. **Skip** dismisses the request without cancelling the task. Command and file approvals remain separate.

The card tells you whether Codex is waiting or still working. Answer a background question before the current turn ends. Switching terminals keeps the draft with its original task. The pending requests menu takes you back to it. The model decides when to use a question card. Answer ordinary text questions in chat as usual.

Native Agent and external MCP share capability contracts, scope, risk checks, approvals, output paging and redacted audits. Native does not need the MCP service or helper. Claude/Codex continue to access capabilities exclusively through MCP.

Native can query the environment and sessions, execute terminal commands, read recent output, list/stat/read text through SFTP, and read subsequent output pages. SFTP writes are outside this stage. Available targets are fixed when the run starts; calls with multiple targets must select one explicitly.

Multi-step tasks can maintain a plan with stable task IDs and pending, in-progress, completed or blocked states. At most one task is in progress. Simple tasks may finish directly. Agent can ask 1–3 questions with optional choices and free-text answers. Answers require submission; the same run then resumes. Cancel ends the run, while switching conversations preserves the waiting state.

Each tool decision, including planning and questions, consumes one step. At the limit only the final summary is allowed. Waiting for approval or answers does not start a command timeout. Final answers include verified, unverified or blocked status and verification notes. An unfinished plan cannot be marked verified.

Foreground execution keeps terminal capture; background execution keeps the existing separate backend. Unknown exit codes from quiet observation, timeouts and lost output are explicit and cannot mean a successful exit. Large output is paged per run or MCP connection and cleared when the owner ends or credentials expire.

Runs, plans and tool transcripts live only in memory. Chat history stores display text and does not resume execution. Settings, history, audit and MCP wire formats stay compatible. Capability audits contain no commands, output, file content or user answers.

## Conversation management

AI Assistant supports multiple conversations:

- **New conversation** creates an independent context
- **History** groups conversations by time, such as today, yesterday, last 7 days, and older
- **Search history** fuzzy-searches conversation content
- **Delete conversation** removes history you no longer need

## Session mentions

Type `@` in the input box to mention other terminal sessions and bring their context into the current AI conversation, for cross-session analysis or comparison.

## Command cards and risk control

AI commands are displayed as structured cards with:

- Command text
- Risk level: low / medium / high / critical
- Execute or approval actions
- Save-as-quick-command option

### How the risk level is decided

The risk level is not the model's call alone. NyaTerm takes the **higher** of the model's self-reported level and the **local rule verdict** as the effective level, so a model that underestimates risk still gets stopped by local rules. The command card shows the effective risk.

Local rules use four tiers, and they classify by command *shape* rather than command name:

| Level | Examples |
|-------|----------|
| Critical | `rm -rf /`, `mkfs`, `wipefs`, `dd` to a block device, fork bombs, `shutdown` / `reboot` / `poweroff`, stopping sshd |
| High | anything starting with `sudo`, `rm -r` / `rm -f`, `chmod -R` / `chown -R`, package installs and removals, `docker rm` / `system prune`, `kubectl delete` / `drain` / `apply`, `git reset --hard` |
| Medium | bare `chmod` / `chown`, redirects `>` / `>>`, `cp` / `mv` / `mkdir` / `touch`, `git pull` / `merge`, `npm run`; anything matching no rule also lands here |
| Low | read-only diagnostics such as `ls`, `cat`, `ps`, `df`, `docker ps`, `kubectl get`, `git status` |

Note that tiers look at command shape: bare `chmod` / `chown` is medium and only the recursive `-R` flag raises it to high; `rm -rf /` is critical while `rm -rf ./build` is high.

Commands you type manually go through the same rules — see [Terminal Features → Command risk assessment](./terminal#command-risk-assessment).

### Command execution policy

For the built-in NyaTerm agent, open **Command execution policy** in the chat toolbar.

| Policy | Behavior |
|--------|----------|
| Confirm first | Approve each command individually |
| Smart allow | Run recognized commands within the configured risk limit and ask about the rest |
| Auto | Run all commands without individual approval, including high-risk commands |

When approval is required, a session grant cannot cover critical or destructive operations. NyaTerm rechecks the target, live session and execution restrictions after approval.

**Settings → AI** also configures:

- **Smart mode auto-execute ceiling**
- Whether command risk checking is enabled
- Whether generated commands may be saved as quick commands

### External agent permissions

Select Codex, Claude Code or another external agent in **Agent** mode and open **Agent permissions** in the chat toolbar. The choice applies to future requests from that profile. The built-in agent, other profiles, public MCP clients and the agent's own local tools keep their separate settings.

| Selection | What the agent can do through NyaTerm |
|---|---|
| Observer | Inspect session metadata and request access to files and output. Commands and changes are blocked. |
| Confirm | Request approval for commands, sensitive reads and changes. |
| Smart | Read files and output, run recognized low-risk commands, open sessions, interrupt its own jobs and make routine file changes. Higher-risk actions and deletion require approval. |
| Full Access | After one warning, use all available tools without individual approvals, including remote deletion. Session scope and host file transfer restrictions still apply. |
| Custom | Choose rules separately for commands, output, job interruption, opening sessions, file reads, file changes and deletion. |

If you previously selected **Auto** for commands while other actions required confirmation, the toolbar shows **Custom**. To stop prompts for directory listings and file reads, choose **Custom → Browse and read files → Allow** and click **Apply**. Leave file changes and deletion on **Ask** to review those direct operations. Shell commands can also read, change or delete files, so choose **Ask** or **Deny** for commands if you need to review or block those effects.

### Safer alternatives

When a command is judged high risk, AI may also provide a safer alternative command.

## Recent output and inline terminal output

AI Assistant can work around "what just happened" instead of only selected text.

- Use **Explain recent output** from the terminal context menu to send recent output from the current session to AI
- In Agent mode, AI command execution events are captured and summarized near the terminal workflow
- `Terminal Output Lines` controls the maximum number of inline feedback lines; set it to `0` to disable them

## Reasoning content

If the selected model exposes a reasoning channel, such as DeepSeek R1 or QwQ-style models, AI Assistant can show reasoning content in the response. Reasoning content is collapsed by default and can be expanded when needed.

## Provider and model configuration

Manage providers and models in **Settings → AI**.

### Provider configuration

- Built-in providers such as OpenAI, Anthropic, Google, and DeepSeek
- Custom **OpenAI Compatible** providers
- Each provider needs an API key and optional Base URL

### Model management

- Fetch available models from providers
- Manually add models that a provider does not return automatically
- Group models by provider and credential group
- Enable / disable individual models
- Choose a default model

### Other settings

- **Context lines**: maximum terminal output lines sent to AI
- **Request timeout**: timeout for one AI request
- **Record history**: whether to save AI conversation history
- **Sensitive redaction**: redact sensitive content before sending

## Invoke from terminal and file explorer

AI Assistant can be invoked from context menus, not only from the panel input.

### Terminal context menu

- **Explain recent output** sends recent output from the current session
- **Explain selected text** explains the selected log, error, or fragment
- **Analyze error** asks AI to generate repair suggestions from an error context
- **Fix selected text** derives the next command from selected error text
- **Generate command** asks AI to produce a command for your goal

### File explorer context menu

For files in the SFTP file explorer, you can send file content to AI for analysis from the context menu. File size limits apply and can be adjusted in settings.

### Error auto-detection

When terminal output matches error patterns, AI Assistant can suggest analyzing the error automatically.

## MCP execution lifecycle

Public external MCP has separate **Execution mode** and **Terminal result display** settings. Automatic is the default: `terminal_start` uses background `ssh_exec` for saved SSH connections and `inline_pty` for sessions, with an explicit `backend` overriding the default. Inline and Background override the client’s `backend`; background requires SSH. Inline saved connections reuse or open a terminal and return a session job containing the actual `sessionId`. Result display controls summaries in an associated terminal. Codex and Claude Code launched inside NyaTerm retain their own execution policies.

`session_open` creates a new session by default. Set `mode: "reuse_or_create"` to reuse a connected, executable terminal from the same saved connection within the current scope. Names and addresses do not identify a saved connection. An explicit scope is never widened automatically.

Use `idempotencyKey` on session opens and terminal executions to recover the original operation after a lost response. Keys bind the client, tool and normalized parameters. Changed parameters conflict; confirmed failures require a new key. Expired keys cannot execute again, and a full ledger rejects new records.

`terminal_execute` accepts an explicit `timeoutMs`. If a client supports the job lifecycle and omits `timeoutMs`, an inline command with exit-marker capture has no execution deadline. After 30 seconds, `execution_pending` returns the `jobId` in its message for use with `terminal_poll` or `terminal_stop`. Unknown CLI and synchronous background commands retain a 30-second default execution timeout. For long work, call `terminal_start` with `sessionId`, `command`, and optional `backend`, `timeoutMs` and `idempotencyKey`. Omitting `timeoutMs` gives `inline_pty` no execution deadline. The default for `ssh_exec` is five minutes. Poll the returned `jobId` with `terminal_poll`, passing the previous `nextOffset`. Pages default to 16 KiB and use UTF-8 byte boundaries. `baseOffset`, `droppedBeforeOffset` and `sourceTruncated` describe lost output separately from pagination. Job status, remote exit evidence and terminal availability are separate fields.

The integrated client's legacy local background mode remains available, but rejects `returnJob: true`. Use `terminal_start` with `inline_pty` for a pollable local job.

The `inline_pty` backend preserves the current shell directory and variables. Only one automatic command can occupy a shell. Timeout, uncertain writes, cancellation or output loss require recovery before further automatic execution. Manually interrupt and inspect the shell, then use **Confirm shell is ready** in the terminal tab menu. A matching late END marker also confirms recovery. Ordinary output, time passing and Ctrl+C alone do not prove recovery. Commands are never replayed automatically.

SSH sessions may explicitly select `ssh_exec`, an auxiliary channel that does not inherit interactive shell state. `terminal_stop` sends at most one safe Ctrl+C or channel INT and never escalates to KILL. It distinguishes accepted, sent, confirmed, unconfirmed, manual recovery and invalid targets. EOF does not prove process exit. Stop remains unconfirmed after two seconds without exit evidence; reaching the execution deadline closes only the auxiliary channel.

An explicit job timeout can be one second through twenty-four hours. Rolling output limits are 4 MiB per job, 16 MiB per client and 64 MiB globally. Active limits are eight jobs per client and thirty-two globally. Completed results remain for ten minutes. Every poll, stop and result recovery checks owner and current scope. Startup approval grants access to that job's output. If credentials are revoked or owner recovery expires, the Host releases the unbounded capture. The user can recover the shell from the terminal tab.

The Host issues an in-memory recovery credential for reconnecting the same sidecar process. A sidecar restart cannot inherit previous jobs. Submitted jobs continue after an RPC disconnect, and the bridge never replays a side-effect request. Old Hosts omit unsupported job tools and parameters; old sidecars retain the original result shape on new Hosts.
