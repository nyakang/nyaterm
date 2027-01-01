# Repository Guidelines

## Project Overview

NyaTerm is a native GPUI desktop application written in Rust. It provides SSH,
local shell, Telnet, Serial, RDP, VNC, SFTP, tunnels, OTP, AI assistance, and
encrypted sync and backup in one workspace.

This repository is a Rust 2024 Cargo workspace using resolver `3`. Preserve
compatibility with existing NyaTerm configuration, credentials, backups,
cloud-sync data, known hosts, and sessions. Any incompatible data-format change
must include explicit conversion logic and tests.

## Workspace Structure

* `crates/nyaterm-app`: executable entry point, bundled assets, logging setup,
  and root-window creation.
* `crates/nyaterm-core`: UI-independent domain models, parsing, policies, AI
  settings/risk/provider logic, schema-neutral serialization and encryption
  contracts, command-completion fill planning and candidate merging, quick-command
  variable parsing/substitution, time-injected capability idempotency,
  quick-switch matching, batch-field policy, keyword rule merging,
  session activation history and split-tab group ordering,
  and shared pure logic. Do not add GPUI
  dependencies here. Desktop authorizes and executes completion plans.
* `crates/nyaterm-desktop`: GPUI application composition, `AppShell`,
  `NyaTermApp`, feature state, views, platform adapters, background-job
  coordination, service adapters, and GPUI Entity stores.
* Presentation crates depend on core, ui and i18n, never desktop, store,
  transport, gpui-kit or another presentation crate, including tests:
  * `nyaterm-remote-monitor-gpui`: Stats/GPU/NPU/Processes/Docker panel entities,
    dashboard projections and rendering, Docker detail dialogs and typed
    actions, chart geometry and polling clocks.
    May also depend on remote-ops. Desktop owns refresh jobs, caches, host-token validation
    against the current session and SSH lease, and deferred snapshot delivery.
  * `nyaterm-file-browser-gpui`: file cells, path projections, transfer queue
    presentation, transfer-browser row/tree/queue components and typed interactions,
    path bar, two-pane navigation and table layout, favorites, toolbar,
    context menu policy, progress formatting, properties, creation forms, external edit prompts and preview components. May also depend on files and preview.
    Desktop owns panes, navigation, frozen operation targets and transfer jobs.
    The file creation panel owns controls and permission edits. Files owns
    creation defaults, character limits, backend-specific name validation
    and move planning. The move prompt freezes its source identities and
    keeps the destination in one local input until confirmation.
    File browser GPUI renders identity pickers and permission grids. Desktop
    owns the properties form, request validation and catalog generations.
  * `nyaterm-ai-gpui`: AI presentation contracts, layout, message/tool components,
    approval cards, model and history menus, mentions, composer layout, and
    immutable transcript indexing/grouping/diff plans. May also depend on mcp-protocol for tool names. Desktop
    owns execution, approval validation, transcript scheduling and input entities.
  * `nyaterm-notes-gpui`: note tree rows, visible-tree projection and editor
    presentation/formatting.
    Desktop owns document/input entities, 800ms autosave, conflicts and closing.
  * `nyaterm-settings-gpui`: settings tab/chrome models, form and navigation
    presentation, global search catalog/indexing/results, theme designer state
    and views, and settings section renderers including shortcuts, profile summaries,
    model rows, cloud provider fields and keyword controls. Its About dialog owns
    branding, motion and support information. Desktop supplies ConPTY status,
    routes typed link requests and retains only a weak appearance target. Desktop owns `NyaTermApp`
    wiring, input/select/picker entities, snapshot delivery, and store persistence.
  * `nyaterm-networktools-gpui`: network-tool service config forms and pure
    validation, bind-address option projection, host/port scan result tables,
    scan result reduction, port-scan preset group logic, and virtualized ping grid presentation.
    Desktop owns listeners, scan runners, child windows, text-input registries,
    and store persistence.
  * `nyaterm-commands-gpui`: quick command list, tile, compact, sidebar and
    command bar presentation, menus, drag previews, script editor and binding
    layouts, dialogs, variable prompt models and rows, run rows and macro controls.
    The presentation crate virtualizes history, macro step and trigger scope rows.
    Core owns trigger validation and submission, filtering, ordering, session
    command history reconciliation, staged macro edits, step transitions and the
    saved baseline. Desktop owns drafts, inputs, focus, drag validation,
    execution authorization, terminal writes and persistence.
  * `nyaterm-remote-desktop-gpui`: framebuffer and cursor painting, display
    scaling, pointer event translation, certificate and status views, fullscreen
    and SPICE toolbars. May also depend on remote-desktop. Desktop owns session
    and texture lifetimes, input routing, certificate decisions and native windows.
  * `nyaterm-workspace-gpui`: quick-switch overlay, activity bar layout, title
    status, session tab presentation, drag previews, transient reorder geometry
    and split layout. Its `shortcuts` module owns the keyboard grammar, registry,
    conflict policy, scoped resolution, GPUI actions and binding construction.
    Desktop installs the live keymap, maintains browser protocol mappings and
    routes actions. Desktop owns the search cache, tab identities, drag
    validation and commits, focus, window management and layout persistence.
  * `nyaterm-tunnels-gpui`: tunnel/proxy page state, editor validation, section grouping,
    row/section/page presentation, overflow menus, and tunnel/proxy editor layouts.
    Desktop owns SSH tunnel jobs, batch runs, input entities, and store persistence.
  * `nyaterm-connections-gpui`: connection list panel, immutable snapshots,
    typed interactions, menus, drag presentation, connection details,
    secret-free import wizard and editor projections, import table delegates
    and step components, batch field/layout metadata, and shared
    connection/batch editor presentation. Desktop owns catalogs, drafts, input
    entities, credentials, discovery, target validation, deferred snapshot delivery
    and saving. Its default-off `test-support` exposes controlled drag observations
    and render counters for desktop integration tests. Core's `connection_list`
    owns pure list projections, sorting, cache-key contracts and import summaries.
    Its IndexedConnections keeps the ordered records and ID positions together.
    Use connection_by_id for individual lookups in desktop.
  The default-off remote-monitor `test-support` feature exposes only fixtures
  and observations needed by desktop integration tests.
* `crates/nyaterm-executor`: UI-independent bounded blocking executor, cancellation,
  task results, metrics and worker shutdown. No workspace or GPUI dependencies,
  including tests. Desktop owns executor instances, scheduling and shutdown coordination.
* `crates/nyaterm-host-tools-gpui`: Ports/Services panel entities, presentation,
  filtering, refresh clocks and task application. May depend on core, executor,
  i18n, remote-ops and ui; never desktop, store or gpui-kit directly, including tests.
  Desktop resolves hosts and SSH leases, pushes appearance and visibility, and
  presents confirmation requests. Its default-off `test-support` exposes only
  controlled fixtures and observations for integration tests.
* `crates/nyaterm-i18n`: shared translation catalogs, locale normalization,
  one-time preload, and the declarative `nyaterm_i18n::t!` lookup macro (backed
  by non-generic functions to avoid proc-macro expansion bloat across consumer
  crates). No workspace dependencies, including tests. Desktop and presentation
  crates call `nyaterm_i18n::t!` rather than compiling another catalog or
  expanding `rust_i18n::t!` per call site. Use `active_locale()` for borrowed
  reads and `catalog_entry()` for exact catalog tests. Desktop retains language settings
  and component-label updates.
* `crates/nyaterm-completion-runtime`: UI-independent completion worker, bounded
  queue, history caches, user-spec loader and progressive result publication. Only core is allowed as a workspace
  dependency, including tests. Desktop injects the blocking history repository
  and event sink and owns persistence, approvals, settings and UI lifecycle.
* `crates/nyaterm-automation-runtime`: UI-independent NyaScript parser, bounded
  interpreter, structured tasks, batch admission and streaming output matching.
  Desktop freezes targets and connection snapshots at submission. Only core is
  allowed as a workspace dependency, including tests. Desktop injects connection,
  credential and terminal capabilities and owns input authorization and UI.
  Script source uses version 2 of the existing terminal-macro document envelope;
  version 1 macro behavior and opaque future-document preservation remain stable.
* `crates/nyaterm-mcp-host`: UI-independent loopback MCP service, authentication,
  client identities, cancellation routing, and atomic discovery-file I/O. It may
  depend on core and mcp-protocol only among workspace crates. Desktop injects
  discovery permissions and owns approval, capability execution, configuration
  paths, generation registration, and ephemeral credential lifetime.
* `crates/nyaterm-agent-client`: UI-independent ACP clients for Codex, Claude Code,
  Gemini CLI, Antigravity CLI, OpenCode and custom agents, executable discovery,
  account/version/authentication probes, and owned child
  process trees and pipe readers. Only core is allowed as a workspace dependency,
  including tests. Desktop injects MCP helper paths/environment and callbacks,
  retaining task scheduling, UI state, persistence, credential guards and single-use
  ACP approval state. Generic ACP agents retain their own local tools; Codex and
  Claude retain their strict execution policies. The default-off `test-support`
  feature exposes only a deterministic test peer and controlled approval fixtures.
* `crates/nyaterm-ai-client`: UI-independent native AI provider HTTP clients,
  request and streaming-response adapters, model discovery, and proxy handling.
  Runtime/task ownership and AI feature orchestration remain in desktop.
* `crates/nyaterm-preview`: UI-independent image/PDF decoding, text preview
  parsing, delimited table ordering, pixel transformations and decoded-content contracts. Desktop owns
  fetching, job lifecycle, GPUI image conversion and preview caches.
  The preview window subscribes to PreviewChanged and shares the active
  document during rendering. Keep changes to tabs, content, session teardown
  and connection labels covered by preview events. Its `icons`,
  `wallpaper` and `qr` modules own decoding; OTP URI interpretation stays in desktop.
* `crates/nyaterm-translation-client`: UI-independent native translation HTTP
  clients and provider request/response adapters. Desktop owns translation
  tasks, settings persistence, credential state and presentation.
* `crates/nyaterm-cloud-storage`: UI-independent native and OpenDAL cloud-storage
  adapters, OAuth device authorization, token-refresh sinks, and HTTP I/O counters.
  Sync orchestration, caches, and credential persistence remain in desktop/store.
  Its default-off `test-support` feature exposes local fixtures only for tests.
* `crates/nyaterm-updater`: UI-independent native update HTTP checks, signed
  downloads, typed download/package errors, installation preparation, helper execution, and portable recovery.
  Desktop owns update state, scheduling, close guards, and native progress UI;
  cancellation and helper progress execution are injected through callbacks.
  These adapter crates may depend on `nyaterm-core`, but not GPUI, desktop,
  store, other business crates, or each other, including in development dependencies.
* `crates/nyaterm-plugin-host`: its `catalog::inventory` joins borrowed
  installed and store metadata and compares available versions. The service
  shares immutable catalog snapshots across windows. Desktop
  owns localized presentation, job state and live checks before submitting
  an update.
* `crates/nyaterm-browser`: UI-independent asynchronous helper supervision,
  bounded IPC queues, process-wide admission, watchdogs and ephemeral profile
  leases. It may depend on the pinned native protocol, never GPUI or desktop.
  Desktop owns tabs, credential resolution, component installation and presentation.
  WebView2 lives in the independent Browser helper in `nyaterm-plugins`.
* `crates/nyaterm-terminal`: terminal state machine, snapshots,
  control-sequence handling, encoding, and graphics protocols. It must remain
  independent of UI frameworks.
* `crates/nyaterm-terminal-runtime`: UI-independent frame commands, parsing worker,
  coalesced events, chunked search and transport session event bridge. Only core,
  terminal, transport and recording are allowed as workspace dependencies,
  including tests. Desktop owns visibility, event application, session/window
  ownership and shutdown scheduling. Transferred frame sessions are opaque;
  its default-off `test-support` feature exposes only integration fixtures.
* `crates/nyaterm-terminal-gpui`: GPUI-specific terminal layout, input,
  highlighting (including request keys and viewport range planning), images, and
  painting. Its `keywords::draft` owns validation generations, matching input
  changes and publication of accepted session rules. Desktop schedules the
  checks and retains editor controls, session updates and store writes.
  Its `scrollbar`, `decorations`, `gutter` and `ime`
  modules own reusable presentation; desktop retains drag/session routing,
  action-link cache selection and composition editing state.
* `crates/nyaterm-et`: UI-independent Eternal Terminal protocol, authenticated
  recovery, bounded replay and byte-stream client. It has no workspace dependencies.
  Transport owns dialing, SSH bootstrap and worker lifetimes; desktop owns auxiliary
  SSH recovery and notices. Session credentials are memory-only.
* `crates/nyaterm-mosh`: UI-independent authenticated Mosh UDP protocol, state synchronization, framebuffer and prediction engine, adapted from NyaMosh. It has no workspace dependencies. Transport owns SSH bootstrap and worker lifetimes; desktop owns auxiliary SSH recovery.
* `crates/nyaterm-transport`: local PTY, SSH authentication and channels, Mosh, ET, Telnet,
  Serial, tunnels, session lifecycle, tmux, and transfer-protocol runtime.
  Its `tunnel_batch` module owns pure group dispatch limits and result aggregation.
  Desktop owns live membership, individual jobs and notifications. Transport
  exposes file-session probe injection and must not depend on the file,
  recording, or remote-operations crates.
* `crates/nyaterm-files`: local and remote file services, SFTP and shell file
  backends, file revisions, path safety, listing/sort and navigation policies, and
  file-transfer policies, transfer path helpers, per-direction FIFO admission,
  job status and time-injected progress gating. Desktop owns worker lifetimes,
  terminal events, listing caches and navigation state. Its
  `external_edit` module owns private workspaces and blocking file watching;
  desktop injects platform permissions and owns editor/upload orchestration.
* `crates/nyaterm-remote-ops`: system metrics, process management, Docker, and
  GPU/NPU operations over transport execution APIs. Docker state is shared by
  the desktop SSH connection lease, not owned by transport. Its `query` module
  owns process/Docker/accelerator matching and ordering; desktop owns query caches.
* `crates/nyaterm-recording`: recording, transcripts, rotation, and terminal
  history search over the core and terminal contracts. Its `library::index` owns
  history filtering, segment order and playback timeline projection. Desktop
  owns scan generations and writer status. Recording `playback` owns the blocking
  timeline, controls and bounded frame delivery. Desktop owns its thread,
  generation guards, terminal acknowledgements and window visibility.
  The recording `pipeline` module
  owns the recording writer, bounded queues, and coalesced events; desktop owns
  lifecycle coordination. Its default-off `test-support` feature exposes only
  cross-crate test helpers.
* These four crates remain independent of GPUI and desktop presentation types;
  the three business crates must not depend on each other.
* `crates/nyaterm-ui`: shared GPUI theme tokens, the `gpui-kit`
  integration boundary, static icon catalogs/resolvers/rendering, native table
  wrappers, and reusable NyaTerm presentation and interaction widgets. `NyaMarkdown` owns shared Markdown
  presentation; desktop owns persistent preview text states. Notes and file previews
  use its HTTPS-only image-source policy; other callers retain their existing policy.
  `keyword_editor` owns shared picker synchronization.
  `presentation` owns stateless menu rows and panel
  headers. `child_window::shell` and `window_chrome` own reusable child-window
  presentation and placement; desktop injects application and platform policies.
* `crates/nyaterm-sync`: UI-independent sync protocol and policies, including typed
  fixed/legacy publication decryption, parsing and identity validation. Its
  `auto_sync` schedule receives time from callers; desktop owns operations,
  task cancellation, safe-window checks, result mapping and history persistence.
* `crates/nyaterm-store`: persistence implementation, transactions, redb
  schema, encryption adapters, and database compatibility readers. Keep pure
  data models and serialization policies in `nyaterm-core`. The blocking store
  client exports and verifies migration safety backups off the UI thread.
* `crates/nyaterm-remote-desktop`: UI-independent RDP/VNC session management,
  framebuffer and input models, certificate policy, clipboard state, and the
  RDP/VNC helper IPC contracts. It owns no protocol decoder; both live in the
  helper crates below.
* `crates/nyaterm-android`: UI-independent ADB server client, shared device
  tracker, native Shell v2 and Sync channels, bounded Android helper IPC and
  screen process supervision. It may depend on core, but not GPUI, desktop,
  store, transport, files, or decoder libraries.
* Android, RDP, VNC and SPICE helpers live in the independent
  `nyakang/nyaterm-plugins` repository under `native/crates/`. The application
  consumes `nyaterm-native-protocol` at an exact Git revision. Decoder dependencies,
  scrcpy resources, helper versions and native component releases belong there.
  The VNC helper must continue enforcing view-only/shared/clipboard policy.
* `crates/nyaterm-windows-rdp`: explicitly selected Windows Native RDP system
  component exception. Thread-bound ActiveX/ATL host and staged controller;
  COM runs on the creating UI/STA thread outside all GPUI borrows. No GPUI
  production dependency, no protocol decoder or exposed COM interfaces.
* `crates/nyaterm-x11`: UI-independent X11 service discovery, authentication
  probes and native-helper process supervision. Only core and the pinned native
  protocol are allowed as workspace dependencies. Desktop owns preparation,
  prompts and settings; transport owns SSH forwarding and holds opaque runtime
  leases. Windows managed instances are application-wide, start only after authenticated X11 use,
  and stop after five minutes without active channels; system/external servers
  are never stopped by the application.
* `crates/nyaterm-otp`: bundled HOTP/TOTP implementation.
* `crates/nyaterm-app/assets`: bundled icons and images. Assets under
  `icons/**` are normally tintable and rendered through `svg()` or
  `mono_icon()`; full-color assets use `img()` or `color_icon()`. Preserve the
  rendering distinction when adding assets.
* Third-party dependencies that NyaTerm patches are not vendored. Each is a
  patch series on a fork under <https://github.com/nyakang> on branch
  `nyaterm`, consumed from a revision pinned in the root `Cargo.toml`:
  `alacritty` (`alacritty_terminal`), `gpui-kit`, `IronRDP`
  (`ironrdp-client`, `ironrdp-connector`), `russh`, `russh-sftp`, `ssh-key`
  (`RustCrypto/SSH`), `sspi-rs`,
  `picky-rs` (Picky and its ASN.1 crates),
  `suppaftp`, `vnc-rs`, `gpui` (`gpui`, `gpui_platform`), and `zmodem2`. Each branch carries
  a `NYATERM.md` recording its base revision, its patches, and how they were
  validated.
* `temp/vendor/`: untracked, read-only copies of those sources, kept only so
  they can be read locally. Reference copies under `temp/vendor/` are not compiled.
  `temp/nyaterm-plugins` is a separate Git checkout with its own build. **Editing
  anything there has no effect on the build and produces no error** — change
  the fork branch instead.

## Application Architecture

Native windows use the standalone GPUI fork's explicit `App::open_window_sync`
entry point. Workspace/session routing depends on registering a window before
returning its workspace ID. Preserve that ordering; upstream `open_window`
returns a cancellable task and is not a drop-in replacement for these calls.

`NyaTermApp` is the central GPUI composition owner. Feature-specific state
lives in focused structs for connections, commands, remote operations, remote
desktop, security, settings, AI, terminal presentation, sessions, transfers,
sync, translation, updates, tunnels, recording, and shell behavior.

Command completion state belongs to `TerminalAssistState.commands`, whose
`CommandSuggestionFeatureState` owns the popup, selection, suppression, pending
history entry, path runtime, search generation and refresh task. Input/echo stays
in `TerminalEditingState`; history and the runtime client stay in `CommandFeatureState`.
The completion feature separates input, search, interaction, fill, view and diagnostics;
core owns candidate merging, and completion-runtime publishes caller-owned futures.
Desktop retains path I/O, scheduling, stale-result checks and terminal fill authorization.

Quick command layouts share a LocalForm search control owned by the list.
Keep virtual row indices paired with their immutable catalog snapshot.

A pending macro run binds one document and terminal instance to its optional
MacroVariablesPanel. The panel owns parameter values and controls. Retire it
on replacement, close, cancellation and successful handoff to the runner.
Revalidate the target and input permissions when starting the runner.

CommandHistoryPanel owns the search field, query, visible indices and scroll
handle. Session state owns the history and source filter. The panel receives
a weak row snapshot and emits session and entry IDs for desktop to revalidate.

Settings transaction baselines and dirty domains belong to
`SettingsFeatureState.draft`; shell owns settings navigation only. Retained terminal
snapshots, rows and window synthesis belong to the desktop surface's
`RetainedSnapshotCache`; the surface retains authoritative history, viewport state
and GPUI lifecycle.

Persisted collections and compatibility-sensitive catalogs belong to their
feature owners. Schema-neutral persistence formats and parsing contracts belong
in `nyaterm-core`; database execution and compatibility readers belong in
`nyaterm-store`.

The GPUI Entity stores each own state that `NyaTermApp` does not own:

* `StartupRestoreStore`: startup-restore queue.
* `OverlayStore`: authoritative quick-switch overlay state.

Borrow active connection drafts for read-only decisions. Keep the active
draft out of the inactive protocol cache and transfer ownership on a switch.

Each SSH Agent forwarding endpoint has one indexed editor. Core checks row
bounds and endpoint types. Never bind a second pair of generic fields to a
selected endpoint. Keep agent identity policy and explicit consent separate.

`models::sessions::post_login_editor` in core owns interactive step edits.
Connection editor controls use typed row addresses. Preserve focused inputs
on redraw and release indexed controls on reorder, removal and close.
Resolve credential references in desktop and keep resolved values out of edits.

`TemporaryLinkPanel` owns the protocol and temporary connection draft.
Core parses links and validates the live preview. Desktop delivers device
snapshots, manages discovery leases and dispatches accepted targets through
the same session start paths as external links.

`SerialPromptPanel` owns the deferred port and baud draft and its local controls.
Core validates the one-time selection. Desktop holds the saved start or reconnect
continuation, delivers discovery results and rechecks device occupancy on submit.
The connections presentation crate renders the fields without transport types.

`ScriptEditorPanel` owns metadata, the mounted source or dormant text, and
automatic checks. Keep at most one compile in flight and one latest pending
snapshot per mounted editor. Validate the originating panel and run generation
before preparing bindings. Desktop authorizes runs and coordinates writes.

`ScriptBindingsPanel` owns each pending run's parameter choices and controls.
Share one immutable option list per binding kind. Presentation receives only
option labels and indices. Desktop validates the originating panel and page
and resolves the selected targets before dispatch.

`TriggerEditorPanel` owns the rule draft, query, local fields and select
subscriptions. It receives terminal IDs and labels when the connection catalog
changes. The automation window retains the draft across closes and drops its
controls. Desktop checks the originating panel before applying save replies.

`RecordingPanel` owns the search control, normalized query, measured list,
count view and elapsed-time clock. It requests filtered rows through typed
events. The recording feature owns scans, writers and the history projection.
Clock ticks must stay local and reuse the existing rows. Render visible
rows from borrowed session snapshots and indexed files. Resolve live
menu items and start labels only when requested. Recording rename
controls live with the dialog. Revalidate the source library at confirmation
and keep name normalization and filesystem checks in nyaterm-recording.

The desktop `ImportWizardPanel` owns the only connection import draft, its
inputs, table entities and local interactions. The application subscribes to
typed requests, supplies appearance changes and coordinates blocking jobs.
Check the originating panel and operation generation before applying replies.
Closing the window invalidates preview work. A submitted transaction retains
the workspace's import slot until the application handles its result, including
catalog refresh and status delivery, even when the window has closed.

`NetworkGroupPanel` owns the tunnel or proxy group name input and validation.
`NetworkProfilePanel` owns one tunnel or proxy draft and its text, port and
select controls. Desktop validates SSH and group selections against live
catalogs on selection and save. It masks proxy input when locking.
Desktop keeps a weak panel identity and commits successful writes even when
the dialog has closed. `nyaterm_ui::dialog::async_form` owns the pending
footer and checks the originating dialog before closing on completion.

Each network service has its own `NetworkToolConfigPanel`. Locking the
workspace suspends its native window and preserves the panel. The
`AssetBatchEditPanel` owns its scoped drafts and controls. Closing it releases
the editor immediately, including during a save. Apply a delayed save result
to the originating panel only. Catalog refresh and workspace feedback still
belong to the application.

`QuickCommandEditorPanel` owns the draft, recorder focus, category picker,
controls and pending save generation. Native and inline surfaces share the
same entity. Reopening preserves the draft. Desktop validates shortcuts against
the live catalogs and applies store results to the originating panel only.
Successful writes still refresh the catalog after the editor closes.

`QuickCategoryPanel` owns one create or rename field. Core validates names
and sibling placement. The store checks again under the writer lock. Once
submitted, completion updates the catalog and status only.

`QuickVariablePanel` owns the active variable draft, preview, focus and local
subscriptions. Retain text controls by position across prompts until clearing
the command catalog. Rebuild choices on open and validate the originating
panel and generation before dispatch. Desktop owns execution authorization.

`SyncGroupsPanel` owns local search, filters and input controls. It receives
coalesced session and group snapshots only while open. `SyncInputFeatureState`
owns group selection, membership, pauses, broadcast and routing revisions
across window lifetimes. Validate the originating panel, group and session
before applying a request.

For new or substantially changed features:

* Prefer a focused feature-state struct or a deliberately authoritative GPUI
  Entity over new top-level `NyaTermApp` fields.
* Keep exactly one authoritative mutable owner for each piece of state. Do not
  mirror independently mutable state between `NyaTermApp`, feature state, and
  Entity stores.
* If a method only reads and writes one feature-state struct, place that logic
  on the state and keep the `NyaTermApp` method as a notifier or adapter when
  needed.
* Keep GPUI element construction in views. Pure state types should not render
  UI.
* Use typed events to communicate from background jobs to GPUI state.
* Never perform filesystem, database, network, SSH, SFTP, subprocess, image
  decoding, or other blocking work in a render path or a long-running GPUI
  update callback.
* Keep terminal parsing, snapshots, graphics protocols, and wire handling in
  `nyaterm-terminal`.
* Keep terminal layout, GPUI input adapters, highlighting, image presentation,
  and painting in `nyaterm-terminal-gpui`.
* Keep transport, files, remote operations, and recording code independent of
  GPUI and desktop presentation types.
* Keep remote-desktop protocol and session logic in
  `nyaterm-remote-desktop`; keep reusable GPUI presentation in
  `nyaterm-remote-desktop-gpui` and application wiring in `nyaterm-desktop`.
* Keep protocol decoders that parse server-controlled bytes in the helper
  crates, never in a crate the application links. Both helpers must translate a
  decoder panic into a fatal IPC error rather than dying silently. Windows Native,
  selected explicitly by the user, hosts the installed Windows system component
  in process; the IronRDP/VNC decoder isolation requirement continues to apply.
* Keep persistence logic out of GPUI views.

Use normal Rust module trees with `mod.rs` files or sibling module
declarations. Do not add `#[path = "..."]` declarations or `use super::*`
imports. Name dependencies explicitly, including in tests.

Avoid broad exports from crate roots and shared feature preludes. Import
models, services, GPUI types, and helpers from their authoritative modules.

## UI and Input Rules

Ordinary forms, prompts, searches, menus, selects, switches, and dialogs should
use the wrappers exposed by `nyaterm-ui`. That crate owns the
`gpui-kit` integration, theme mapping, and stable NyaTerm component API;
desktop feature modules must not depend directly on `gpui-kit`.

Ordinary text inputs should use `nyaterm-ui::NyaInput` and `NyaInputState`,
either owned by a focused feature or through the id-keyed registry in
`features/text_inputs.rs`. Do not add hand-painted ordinary text inputs.

Network profile, network group, network tool, asset batch, quick command and sync group forms use
`LocalForm` for panel-local input and select subscriptions. Keep service-specific
parsing in the feature. Retain control identities across redraws and lock
suspension. Discard the controls and their subscriptions when leaving a
batch scope or ending a session.
`FormWindow` hosts the cached panel and listens for appearance changes.

Terminal input, paste review, and `RemoteTextEditor` are full editing surfaces
with dedicated selection, undo, IME, and command handling. Do not replace them
with single-line registry fields.

Text-field wrappers must have a definite height and width. Parent click
handlers must not immediately steal focus from a field. Keep controls usable
with keyboard navigation and ensure overlays and child windows restore focus
predictably.

GPUI's `overflow_y_scroll()` enables scrolling but paints nothing, and `scrollbar_width` only reserves gutter space, so use `NyaScrollable` (the `ScrollableElement` trait re-exported by `nyaterm-ui`):

* In-flow containers: use `overflow_*_scrollbar()` instead of
  `overflow_*_scroll()`, and do not also reserve a `scrollbar_width` gutter -
  the bar overlays the content.
* Virtualized lists (`uniform_list`) and any caller-owned scroll handle: keep
  `track_scroll` on the list and attach `.vertical_scrollbar(&handle)` to the
  non-scrolling parent. An absolutely positioned overlay inside a scrolling
  element is translated by the scroll offset and would scroll away.
* Absolutely positioned popups must not use `overflow_*_scrollbar()`. The
  wrapper inherits only size and flex styles, so `position`/`top`/`left` would
  move onto the inner content node and break the popup's placement. Give the
  popup a non-scrolling shell and scroll an in-flow child instead.
* A `Scrollbar` inside a caller-positioned overlay needs
  `viewport_from_layout()`; otherwise it paints at the scroll handle's own
  bounds and ignores the overlay.

Scrollbars auto-hide (`ScrollbarMode::Hover`), installed once in
`theme_bridge.rs`. A bar fades in while the pointer is anywhere over its scroll
viewport or that axis is scrolling, and out after idle, so a horizontal bar is
discoverable without pinning it open. Two further consequences:

* A hand-positioned `Scrollbar` overlay must span the whole scroll viewport,
  not just the strip the track occupies. Reveal-on-hover watches the bar's own
  hitbox, so a strip-sized overlay only reacts within a track width of the edge.
  `overflow_*_scrollbar()` and `vertical_scrollbar(&handle)` already do this.
* Where the two axes ride different scroll handles they are separate
  `Scrollbar` elements with separate reveal state, and the upstream
  component's corner-avoidance does not apply, so inset one overlay by a track
  width.

Anything that writes `Theme::scrollbar_mode` or the `scrollbar*` colors directly
must call `Theme::sync_base(cx)` afterwards. `Scrollbar` reads the
`gpui_base::Theme` projection, which those assignments do not touch.

The terminal scrollback scrollbar is hand-rolled as a reserved flex column with
its own drag and overview ruler, and is deliberately exempt from all of the
above.

## Persistence and Compatibility

Changes involving redb, credentials, known hosts, OTP, cloud sync, portable
snapshots, `.nya` backups, AI or translation secrets, and application settings
are compatibility-sensitive.

Before changing these areas:

* Preserve table names, keys, serialized field names, document keys,
  encryption prefixes, master-key wrapping, backup formats, and fallback
  decryption behavior unless the change explicitly updates the data contract.
* Test both new-data round trips and loading representative data written by
  supported NyaTerm versions.
* Do not silently discard unknown or unsupported fields.
* Validate fully before overwriting existing user data.
* Keep secret-bearing values masked when returning settings to the UI.

`nyaterm-store/src/storage/mod.rs` owns the database implementation, with
domain-specific modules under `nyaterm-store/src/storage/`. Treat existing
redb data, `.nya` backups, master-key wrapping, encrypted payload formats, and
text-document fallbacks as public compatibility contracts.

## Security Rules

Never log or commit:

* passwords or decrypted saved credentials;
* private-key contents or passphrases;
* OTP secrets or generated codes;
* AI, cloud-sync, OAuth, snippet, or translation API secrets;
* unredacted diagnostics containing terminal output, command context, or user
  data.

Use custom redacted `Debug` implementations for secret-bearing structs when
debug output is required. Prefer typed secret wrappers and zeroize sensitive
buffers where practical.

Patching a third-party dependency means committing to its fork branch, pushing,
and bumping the pinned revision in the root `Cargo.toml`. Do not edit `temp/`.
Record the reason for the change and the validation performed on the patch
commit and in that branch's `NYATERM.md`, and keep the patch series split by
concern rather than squashed. Prefer rebasing the series onto a newer upstream
revision over accumulating snapshots.

## Build and Development Commands

Use package-specific checks while iterating:

* `cargo check -p nyaterm-app`
* `cargo test -p <crate-name>`
* `cargo run -p nyaterm-app --bin nyaterm`

SPICE, Builtin/IronRDP, VNC and Android run in isolated, independently released
helpers acquired through `nyaterm-plugin-host`. Windows Native RDP remains the
explicit in-process MSVC/ATL system-component exception.

`cargo run -p nyaterm-app --bin nyaterm` and the workspace default build compile
only application-owned crates. Install native components from Plugins or build
in `temp/nyaterm-plugins/native` and set `NYATERM_RDP_HELPER`,
`NYATERM_VNC_HELPER`, `NYATERM_SPICE_HELPER` or `NYATERM_ANDROID_HELPER`.
Debug builds also look beside the application executable. Android requires its
ADB/FFmpeg resources; use the independent repository's packaging instructions.

`scripts/release/package_native.py` produces application packages with MCP only.
Component publication uses the independent repository's protected signing pipeline
and signed `native/v1/index.json`. Updates are manual; compatible installed
versions survive app upgrades. See `NATIVE_COMPONENTS.md`.

Before review, run the relevant broader checks:

* `cargo check --workspace`
* `cargo test --workspace`
* `cargo fmt --all -- --check`
* `cargo clippy --workspace --all-targets`

Use `cargo fmt --all` only when intentionally applying formatting changes.

Platform-specific GPUI, PTY, Serial, SSH, clipboard, window, path, RDP/VNC,
and icon-rendering behavior must be verified on the affected operating system.

## Coding Style

Use standard `rustfmt` formatting and Rust 2024 idioms.

* Use `snake_case` for modules, functions, fields, and variables.
* Use `PascalCase` for structs, enums, and traits.
* Use `SCREAMING_SNAKE_CASE` for constants.
* Prefer explicit imports and narrow public interfaces.
* Prefer typed models and errors over loosely structured strings.
* Use small adapters at crate boundaries instead of importing
  application-wide models into low-level crates.
* Comments should explain invariants, compatibility constraints, ownership, or
  non-obvious performance decisions rather than restating code.

When splitting a large file, preserve its public facade where practical so
structural changes do not cause unrelated call-site churn. Prefer domain cuts
that move constants, records, helpers, tests, and dependencies together over
type-only splits that leave coupling behind.

## Testing Guidelines

Add tests beside the behavior being changed.

* Blocking executor queue, cancellation, panic and shutdown tests belong in
  `nyaterm-executor`; application shutdown integration remains in desktop.
* Ports/Services panel state, jobs and rendering tests belong in
  `nyaterm-host-tools-gpui`; application navigation, host resolution and
  confirmation-dialog integration tests remain in desktop.

* Frame queue, search worker, ingress routing, recording order and shutdown tests
  belong in `nyaterm-terminal-runtime`; GPUI event-application tests stay in desktop.
* Terminal parsing, snapshots, graphics, selection, input, and rendering tests
  belong in `nyaterm-terminal` or `nyaterm-terminal-gpui`.
* SSH, Telnet, Serial, tunnel, protocol transfer, and terminal-session lifecycle
  tests belong in `nyaterm-transport`. File and SFTP tests belong in
  `nyaterm-files`; operation and recording tests belong in their owning crates.
* RDP/VNC protocol, framebuffer, input mapping, IPC, certificate, clipboard,
  and reconnect tests belong in `nyaterm-remote-desktop`, `nyaterm-rdp-helper`,
  or `nyaterm-vnc-helper`. Helper crates carry a `tests/lifecycle.rs` covering
  the handshake, an ordinary disconnect, and crash/hang reaping; keep both in
  step when the IPC contract changes.
* Storage changes require round-trip and supported-format compatibility tests.
* Update HTTP, signature, package validation, replacement, and recovery tests
  belong in `nyaterm-updater`. GPUI update state and native progress presentation
  tests remain in desktop. Release jobs run `portable_release_archive_round_trip`
  from the updater crate against the actual packaged ZIP.
* Credential and encryption changes require success, invalid-password,
  corrupted-data, and compatibility-format tests.
* GPUI state changes should test state transitions separately from visual
  rendering where possible.

Use descriptive, behavior-oriented test names.

## Commits and Pull Requests

Use Conventional Commit-style subjects:

`type(scope): imperative summary`

Common scopes include `terminal`, `transport`, `desktop`, `storage`, `ui`,
`remote-desktop`, `ai`, and `sync`.

Pull requests should include:

* a concise description of behavior and architectural impact;
* linked issues where applicable;
* commands and platforms tested;
* explicit notes for persistence, credentials, data compatibility, or forked
  dependency changes, including the fork branch and revision a bump moves to.
