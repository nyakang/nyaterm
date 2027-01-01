# Desktop architecture progress

Run `python3 scripts/ci/architecture_metrics.py` from the repository root.
The JSON includes every desktop source group and the declared Cargo graph.
Run `python3 -m unittest scripts.tests.test_architecture_metrics scripts.tests.test_check_architecture`
and `python3 scripts/ci/check_architecture.py` for regression checks.

## Baseline and checkpoints

| Revision or batch | Production / test lines | Rust files | App references / impl files / blocks / methods | Text / select branches | Workspace observers | Event panels | Direct deps / workspace direct / reachable |
| --- | --- | ---: | --- | --- | ---: | ---: | --- |
| 243f47886b | 362729 / 197126 | 1354 | 579 / 485 / 504 / 3830 | 79 / 81 | 21 | 6 | 85 / 42 / 45 |
| P1 tunnel batches | 362434 / 196841 | 1353 | 578 / 485 / 504 / 3829 | 79 / 81 | 21 | 6 | 85 / 42 / 45 |
| P1 visible sections | 362416 / 196883 | 1353 | 578 / 485 / 504 / 3829 | 79 / 81 | 21 | 6 | 85 / 42 / 45 |
| P1 async group form | 362421 / 196908 | 1354 | 578 / 485 / 504 / 3824 | 78 / 81 | 21 | 6 | 85 / 42 / 45 |
| Workspace shortcuts | 360507 / 195683 | 1349 | 578 / 485 / 504 / 3824 | 78 / 81 | 21 | 6 | 85 / 42 / 45 |
| P1 network profile panels | 359639 / 195512 | 1345 | 575 / 484 / 503 / 3808 | 76 / 76 | 21 | 7 | 85 / 42 / 45 |
| P2 variable prompt | 359597 / 195551 | 1345 | 574 / 483 / 502 / 3804 | 75 / 76 | 21 | 8 | 85 / 42 / 45 |
| P2 command categories | 359435 / 195631 | 1346 | 574 / 483 / 502 / 3797 | 73 / 76 | 21 | 8 | 85 / 42 / 45 |
| P2 session history | 359121 / 195426 | 1347 | 574 / 483 / 501 / 3796 | 72 / 76 | 21 | 8 | 85 / 42 / 45 |
| P2 quick command search | 359134 / 195438 | 1347 | 574 / 483 / 501 / 3795 | 71 / 76 | 21 | 8 | 85 / 42 / 45 |
| P2 macro parameters | 359225 / 195522 | 1348 | 574 / 483 / 501 / 3794 | 71 / 76 | 21 | 9 | 85 / 42 / 45 |
| P2 macro step editor | 358574 / 195440 | 1347 | 574 / 483 / 501 / 3788 | 71 / 76 | 21 | 9 | 85 / 42 / 45 |
| P2 trigger editor | 358245 / 195501 | 1347 | 573 / 482 / 500 / 3782 | 70 / 75 | 21 | 10 | 85 / 42 / 45 |
| P2 script editor | 358333 / 195537 | 1348 | 573 / 482 / 500 / 3774 | 70 / 75 | 21 | 11 | 85 / 42 / 45 |
| P2 script batches | 358302 / 195591 | 1348 | 573 / 482 / 500 / 3774 | 70 / 75 | 21 | 11 | 85 / 42 / 45 |
| P2 script bindings | 358396 / 195668 | 1349 | 573 / 482 / 500 / 3771 | 69 / 74 | 21 | 12 | 85 / 42 / 45 |
| P3 serial prompt | 358262 / 195727 | 1349 | 572 / 481 / 499 / 3767 | 67 / 73 | 21 | 12 | 85 / 42 / 45 |
| P3 temporary connections | 358042 / 195795 | 1348 | 571 / 480 / 498 / 3760 | 64 / 70 | 21 | 13 | 85 / 42 / 45 |
| P3 interactive login steps | 357385 / 195853 | 1349 | 572 / 480 / 498 / 3747 | 64 / 69 | 21 | 13 | 85 / 42 / 45 |
| P3 agent endpoint fields | 357041 / 195937 | 1349 | 572 / 480 / 498 / 3742 | 64 / 68 | 21 | 13 | 85 / 42 / 45 |
| P3 protocol drafts | 357040 / 195964 | 1349 | 572 / 480 / 498 / 3742 | 64 / 68 | 21 | 13 | 85 / 42 / 45 |
| P3 session order | 356928 / 195980 | 1349 | 572 / 480 / 498 / 3742 | 64 / 68 | 21 | 13 | 85 / 42 / 45 |
| P3 workspace tab projections | 356838 / 196000 | 1349 | 572 / 480 / 498 / 3744 | 64 / 68 | 21 | 13 | 85 / 42 / 45 |
| P4 external edit prompt | 356785 / 196004 | 1349 | 572 / 480 / 499 / 3743 | 64 / 68 | 20 | 13 | 85 / 42 / 45 |
| P4 creation forms | 356232 / 196069 | 1349 | 572 / 480 / 499 / 3726 | 60 / 68 | 20 | 13 | 85 / 42 / 45 |
| P4 move destinations | 356109 / 196142 | 1349 | 572 / 480 / 499 / 3724 | 59 / 68 | 20 | 13 | 85 / 42 / 45 |
| P4 transfer admission | 356022 / 196167 | 1349 | 572 / 480 / 499 / 3724 | 59 / 68 | 20 | 13 | 85 / 42 / 45 |
| P4 property forms | 355673 / 196185 | 1349 | 571 / 479 / 498 / 3723 | 58 / 68 | 20 | 13 | 85 / 42 / 45 |
| P4 preview events | 355731 / 196231 | 1349 | 572 / 479 / 498 / 3723 | 58 / 68 | 19 | 13 | 85 / 42 / 45 |
| P4 property requests | 355814 / 196316 | 1349 | 572 / 479 / 498 / 3723 | 58 / 68 | 19 | 13 | 85 / 42 / 45 |
| P5 recording index | 355782 / 196361 | 1349 | 572 / 479 / 498 / 3723 | 58 / 68 | 19 | 13 | 85 / 42 / 45 |
| P5 recording panel | 355883 / 196425 | 1349 | 572 / 479 / 499 / 3721 | 57 / 68 | 19 | 14 | 85 / 42 / 45 |
| P5 playback worker | 355647 / 196387 | 1348 | 572 / 479 / 499 / 3721 | 57 / 68 | 19 | 14 | 85 / 42 / 45 |
| P5 recording library edits | 355670 / 196455 | 1348 | 572 / 479 / 499 / 3721 | 57 / 68 | 19 | 14 | 85 / 42 / 45 |
| P3 saved connection lookup | 355564 / 196472 | 1348 | 572 / 479 / 499 / 3721 | 57 / 68 | 19 | 14 | 85 / 42 / 45 |
| P5 recording rows | 355638 / 196519 | 1349 | 572 / 479 / 499 / 3720 | 57 / 68 | 19 | 14 | 85 / 42 / 45 |
| P5 About dialog | 355348 / 196484 | 1349 | 572 / 479 / 499 / 3720 | 57 / 68 | 18 | 14 | 85 / 42 / 45 |
| P5 plugin inventory | 355367 / 196480 | 1349 | 572 / 479 / 499 / 3720 | 57 / 68 | 18 | 14 | 84 / 42 / 45 |
| P6 locale access | 355367 / 196455 | 1349 | 572 / 479 / 499 / 3720 | 57 / 68 | 18 | 14 | 83 / 42 / 45 |
| P5 shared plugin snapshots | 355369 / 196468 | 1349 | 572 / 479 / 499 / 3720 | 57 / 68 | 18 | 14 | 83 / 42 / 45 |
| P3 quick switch indexes | 355327 / 196514 | 1349 | 572 / 479 / 499 / 3720 | 57 / 68 | 18 | 14 | 83 / 42 / 45 |
| P5 Docker details | 354910 / 196497 | 1349 | 572 / 479 / 499 / 3720 | 57 / 68 | 18 | 14 | 83 / 42 / 45 |
| P1 diagnostic windows | 354999 / 196615 | 1349 | 572 / 479 / 499 / 3720 | 57 / 68 | 15 | 14 | 83 / 42 / 45 |
| P4 editor reads | 354946 / 196628 | 1349 | 572 / 479 / 499 / 3719 | 57 / 68 | 15 | 14 | 83 / 42 / 45 |
| P4 editor events | 355040 / 196737 | 1349 | 572 / 479 / 499 / 3719 | 57 / 68 | 13 | 14 | 83 / 42 / 45 |
| P5 keyword validation | 354797 / 196658 | 1348 | 572 / 479 / 499 / 3719 | 57 / 68 | 13 | 14 | 83 / 42 / 45 |
| P5 keyword list | 354713 / 196612 | 1347 | 572 / 479 / 499 / 3719 | 57 / 68 | 13 | 14 | 83 / 42 / 45 |
| P5 keyword pickers | 354732 / 196700 | 1347 | 572 / 479 / 499 / 3719 | 57 / 68 | 13 | 14 | 83 / 42 / 45 |
| P5 keyword inputs | 354750 / 196781 | 1347 | 572 / 479 / 499 / 3719 | 56 / 68 | 13 | 14 | 83 / 42 / 45 |
| P5 settings choices | 354684 / 196809 | 1347 | 572 / 479 / 499 / 3719 | 56 / 64 | 13 | 14 | 83 / 42 / 45 |
| P5 keyword presentation | 354209 / 196816 | 1346 | 572 / 479 / 499 / 3719 | 56 / 64 | 13 | 14 | 83 / 42 / 45 |
| P5 keyword window | 354293 / 196909 | 1346 | 572 / 479 / 499 / 3719 | 56 / 64 | 12 | 14 | 83 / 42 / 45 |
| P5 section selects | 354305 / 197002 | 1346 | 572 / 479 / 499 / 3719 | 56 / 53 | 12 | 14 | 83 / 42 / 45 |
| P5 input snapshots | 354395 / 197081 | 1346 | 572 / 479 / 499 / 3718 | 56 / 53 | 12 | 14 | 83 / 42 / 45 |
| P5 form initialization | 354396 / 197148 | 1346 | 572 / 479 / 499 / 3715 | 56 / 53 | 12 | 14 | 83 / 42 / 45 |
| P5 startup settings | 354248 / 197246 | 1346 | 572 / 479 / 499 / 3715 | 56 / 52 | 12 | 14 | 83 / 42 / 45 |
| P5 provider checks | 354029 / 197269 | 1346 | 572 / 479 / 499 / 3715 | 56 / 52 | 12 | 14 | 83 / 42 / 45 |
| P5 sync snapshot | 353991 / 197327 | 1346 | 572 / 479 / 499 / 3715 | 56 / 52 | 12 | 14 | 83 / 42 / 45 |
| P5 sync preview panel | 353847 / 197373 | 1346 | 572 / 479 / 499 / 3715 | 56 / 52 | 12 | 14 | 83 / 42 / 45 |
| P5 conflict cards | 353395 / 197383 | 1345 | 572 / 479 / 499 / 3716 | 56 / 52 | 12 | 14 | 83 / 42 / 45 |
| P5 sync history rows | 353114 / 197385 | 1344 | 572 / 479 / 499 / 3716 | 56 / 52 | 12 | 14 | 83 / 42 / 45 |
| P5 note refresh | 353158 / 197432 | 1344 | 572 / 479 / 499 / 3716 | 56 / 52 | 12 | 14 | 83 / 42 / 45 |
| P5 provider selection | 353148 / 197473 | 1344 | 572 / 479 / 499 / 3716 | 56 / 51 | 12 | 14 | 83 / 42 / 45 |
| P3 remote trust prompts | 353088 / 197529 | 1344 | 572 / 479 / 499 / 3715 | 56 / 51 | 12 | 14 | 83 / 42 / 45 |
| P3 remote recovery policy | 353043 / 197423 | 1344 | 572 / 479 / 499 / 3715 | 56 / 51 | 12 | 14 | 83 / 42 / 45 |

All checkpoints use the corrected test import handling. At the baseline,
the old estimator classified 665 production lines as test code because a
multi-line test import consumed later items. Recounting the original trees
keeps every comparison on the same basis.

Physical line estimates cover src and tests, including comments and blanks.
Test paths, test_support and rustfmt-indented cfg(test) items count as tests.
App references and observer counts are production files matching a name or
the CI observer pattern. Methods are direct functions in inherent impls.
Registry counts include outer if branches and literal match arms in the two
change handlers. These are trends and may miss macro expansions, aliases,
multiline conditions or unusual formatting. Event panels are desktop Panel
types implementing Render and EventEmitter. Review actual ownership separately.
Cargo metadata includes optional, build and platform dependencies, deduplicated
by package name. Dev edges are listed separately and excluded from reachability.

## Findings and sequence

The baseline has 48 workspace crates and 133 direct workspace edges outside
dev dependencies. Desktop reaches 45 other crates, including et, mosh and
plugin-api indirectly. Existing transport, runtime and presentation boundaries
cover most candidates. A new crate needs its own workload and tests and a
measurable dependency benefit.

Zed's workspace crate depends on project, ui and gpui. In
`crates/workspace/src/workspace.rs`, workspace subscribes to typed pane events
when creating each pane and removes weak registrations on release. Use this
pattern for local forms in NyaTerm, retaining session checks, store writes
and job lifetimes in desktop. Keep the stricter GPUI-free domain boundary here.

| Phase | Baseline findings and work queue |
| --- | --- |
| P0 | Metrics and graph implemented. Track warm builds separately from cold builds and lock waits. |
| P1 | Localize tunnel and proxy drafts, controls and async save replies. Audit three possible networktools observers and window suspension. |
| P2 | Commands (242 app methods), variables and category prompts, history/search, automation editors, execution planning. Keep authorization at dispatch. |
| P3 | Session (296 methods), connections (163), terminal (546). Separate prompts, dynamic fields, directory and tab policies from session and window lifetimes. |
| P4 | Transfers (17399 production lines, three observer files), file manager and pages. Localize operation forms, properties and external edit, isolate queue policy from frozen targets and I/O. |
| P5 | Settings (345 methods), AI (211), sync, translation, recording, security, plugins and Android. Extract projections and scope refresh to visible panels. |
| P6 | Pages (42683 lines), shell (411 methods), layout and app_shell. Recheck global routing, lifecycle, dependencies and superseded adapters after each migration. |

No changes to persistence, credentials, configuration or execution policy in P0.

## P1 tunnel batches

`nyaterm-transport::tunnel_batch` schedules groups and aggregates results.
Desktop still owns membership, SSH jobs and notifications. A repeated action
does no member enumeration or manager reads. Cancelled and superseded jobs
hold their slots until completion, even though their old report is discarded.
Tests cover the three-job limit across groups and the late-result path through
desktop state. CI rejects transport dependencies on presentation crates even
via target-specific development aliases. No new dependency or data change.

## P1 section rendering

`nyaterm-tunnels-gpui::sections` keeps header counts and borrows visible
members. Desktop skips runtime snapshots when no tunnel row is visible.
An initially collapsed 1000-member group now creates zero row inputs instead
of 1000 cloned configurations. Expanded items retain catalog order. Tests
check pointer identity, zero collapsed row capacity, orphan fallback and
independent visibility of equally named tunnel and proxy groups.

A local Linux microbenchmark compared the baseline and new projection alone
with rustc -O, 1000 synthetic profiles evenly split among 20 groups and
200 iterations per sample. Median of six samples was 889 microseconds per
projection before, 63 collapsed and 80 expanded afterwards. Builds ran
concurrently, so use the allocation and identity tests for stable regression
checks. These timings exclude widgets, layout and painting.

## P1 async group form

The shared UI async dialog footer owns busy state and a per-attempt generation.
It rejects duplicate submissions, blocks cancellation during save and checks
the originating window and top dialog before closing. A network group dialog
owns its draft, validation, name control and subscription in NetworkGroupPanel.
It communicates through submit and cancel callbacks, so the event-emitter
metric excludes this additional autonomous panel. Desktop keeps a weak identity
for appearance, deletion and stale reply checks. The store request returns the
saved group vector for commit, avoiding a second full catalog clone.

CI guards the local control and workspace observer boundaries. GPUI tests
cover focus on create and rename, validation, stable field identity, local
edits and busy transitions without workspace notifications, retry and late
completion after replacement. The profile migration below removes the remaining
workspace-backed async form adapter.

## Workspace shortcuts

Workspace GPUI owns shortcut definitions, conflict resolution, GPUI action
bindings and command matching. Desktop installs bindings, restores protection
bindings, updates native menus and translates workspace invocations to the
browser protocol. UI owns the shared saved-connections key context. All three
use existing edges. The desktop shortcuts module preserves existing imports.

Resolved entries reference static definitions. A keyboard event normalizes
its key once per matcher, borrowing canonical names. Indexed tab matching
checks the exact digit and modifiers directly. The keymap rebuild retains
its baseline instead of cloning it twice. Scope, copy fallback, disabled and
unknown overrides, alternative chords and remote input exclusions remain
covered by tests. CI exercises the browser dependency ban on presentations.

## P1 network profiles

TunnelFeatureState now owns the active tab and section expansion. Connection
state no longer owns or forwards network editor actions. NetworkProfilePanel
owns one draft, the text, port and select subscriptions and the dialog handle.
Desktop handles status, validates live SSH and group references and commits
the vector returned by the store. A late reply cannot mutate a replacement
panel. Closing discards input contents and locking masks the proxy password.

Tunnel GPUI handles field changes, validation, port ranges, protocol changes,
copy semantics, credential retention and presentation. Profile controls and
SSH options are built once on open. Edits redraw the endpoint preview or clear
local validation without notifying the workspace. Selecting a target still
publishes the existing status. CI guards both text prefixes and all five
selector routes. The assembly uses the existing UI, core and tunnel crates.

## P2 variable prompt

QuickVariablePanel retains position-keyed text controls and their undo history.
The active draft, preview and first-field focus request belong to the panel.
Selectors are prepared when the prompt opens. The command presentation crate
synchronizes names and renders rows. A value change updates the preview
locally, and unrelated renders reuse its shared string. Submission still uses
core literal escaping and the desktop command dispatch path. Both panel
identity and prompt generation are checked before taking a draft once.

The global variable text and select routes are gone. The select metric
counts literal arms only, so removing a guarded prefix does not change it.
CI now rejects both prefix routes. Tests cover reused values, stale submission,
terminal bytes, initial focus after a select and keyboard return to the terminal.

## P2 category editing

A mounted QuickCategoryPanel uses its field as the name draft. Validation
errors refresh locally. The form retires on acceptance, and a delayed write
updates the catalog and store status only. A replacement cannot submit the
previous panel. This callback-based panel is outside the event-panel metric.

Core validates category names, sibling order and deleted-parent fallback.
The store holds the writer lock while loading the latest catalog, rechecking
the edit and publishing it under the existing settings key. Rejections return
the current catalog without writing it. The store returns the same owned
catalog to desktop, preserving existing command fields and macro references.

## P2 session history

Core owns per-session retention, source filters, deletion and reconciliation
of manual and automatic submissions with delayed shell reports. Desktop still
validates the active session, lock state and entry ID before acting. No new
storage or transport dependency is involved.

CommandHistoryPanel keeps a stable local search field across session changes.
The source filter stays with the session. A weak reference to the session's
rows expires on mutation, so a hidden panel cannot keep a deleted command
alive. Repeated workspace renders reuse the matching indices. The commands
presentation crate builds rows on demand from the visible range and a sizing
sample. The viewport test covers the start, middle and end of 128 entries.

## P2 quick command search and projections

The list state owns one search field and subscription across the five
layouts. Reopening preserves focus and editing history. An unchanged submit
keeps the highlighted row and skips workspace notification. A changed query
still updates workspace-owned headers and results. CI protects the search
route. Separating the remaining toolbar and tree actions is follow-up work.

Core filters catalog indices and orders borrowed rows. The command bar
reuses its rows for overflow, and shortcut rebuilds borrow both catalogs
and the keymap. Category choices count direct assignments in one pass.
The sidebar counts descendants in a reverse traversal and sorts visible
groups only. The 1000-command test checks counts across three depths,
zero row capacity for collapsed groups and references into the input catalog.

## Platform dependencies

The updater links ZIP on Windows and tar and flate2 on macOS. Tests still
exercise both formats on Linux. The Windows RDP system host uses zeroize
and remote-desktop only on Windows. This removes five unconditional direct
production edges across those two manifests on Linux. Other crates may
still use the same dependencies. The all-platform graph and desktop source
metrics are unchanged. CI rejects unconditional aliases of these dependencies.

## P2 macro parameters

PendingMacroRun owns a document, the session and instance captured at launch
and any parameter panel subscription. Parameter edits stay in the panel.
Replacing the request on the same page restores focus to the new fields.
Late actions must match the mounted entity and page, and launch still checks
the session instance, workspace lock and execution policy. Tests exercise
field edits without workspace notifications, replacement, cancellation,
repeated variable substitution and obsolete targets. CI guards the former
registry route. The panel adds 91 desktop production lines while separating
its lifetime from the program runner. The step editor remains a separate task.

## P2 macro step editor

Core owns the selected step, staged text and duration, validation, deletion,
reordering and save baselines. Existing, imported and newly recorded documents
retain distinct expected values for conditional writes. The initial snapshot
shares storage when it equals the expected value. Save receipts advance only
the submitted revision. Unsupported steps stay opaque.

Commands GPUI owns typed step actions and the virtualized editor layout.
A frame shares the document and decodes the selected step and visible rows.
The viewport regression test uses 1000 steps and visits both ends and the
middle. Desktop keeps input entities, scroll position, focus, authorization
and persistence. CI rejects a workspace observer in the editor adapter.
Localizing the remaining macro metadata and step inputs is follow-up work.

## P2 trigger editor

TriggerEditorPanel owns the local form, rule draft, connection search and
scroll position. The originating panel and automation page gate actions.
Closing discards window controls and preserves the draft. Save replies
still update the catalog, and only the originating panel receives its receipt.
Desktop supplies eligible connection IDs and labels at catalog revisions.
Commands GPUI filters known and missing connections and renders visible rows.

Core validates the pattern on pattern, mode or case changes. Option changes
reuse that result. The submission path validates the complete rule and checks
the existing version 3 envelope before persistence. Invalid cooldown text is
dirty even if the last parsed number still equals the saved value. The editor
no longer re-encodes the document on each field edit. CI guards both former
registry routes and the panel observer boundary.

## P2 script editor

ScriptEditorPanel owns the metadata form, source editor and diagnostics.
Edits and cursor movement refresh the panel locally. A 500 ms debounce
and one pending snapshot bound the queue behind an active syntax check.
Unmounting retains the source text and invalidates outstanding checks before
releasing window controls. Run requests also require the current application
generation. Desktop retains execution policy, library requests and store writes.

CI checks the local metadata routes and observer boundary. Tests cover the
debounce deadline, superseded results, warnings, closing and local edits.
Run parameters and target choices still use the application registry.

## P2 script batches

Automation runtime owns FIFO admission, the 256-target limit, concurrency
and result accounting. Desktop supplies current occupancy and reports each
run outcome at teardown, before trimming history. The scheduler ignores
unrelated and late completions. Lock checks, session ownership, connection
snapshots, credential checks and worker cleanup stay in desktop.

The queue used to clone the document and bindings for every target. With
256 targets and concurrency two, 254 entries now hold just target identities.
The integration test checks source and program allocation identity, FIFO
refill and cancellation. A separate test edits the catalog before the second
run and checks the original connection. CI checks that the runtime cannot
import the commands presentation crate, including through aliased dev edges.

## P2 script bindings

Each run prompt owns its choices, controls and selection. A single compiled
program determines both the requirements and the eventual run. Session,
connection and credential choices are built at most once per kind in the
prompt. Selects share immutable options. Batch search matches cached labels
and uses original indices in a virtual list, preserving hidden selections.

Cancel and submit must match the current panel, page and open window.
Validation uses the same bounds for enabling and accepting a run. The two
remaining script registry routes are removed. CI protects the prefix and
panel observer boundary. Local ownership adds 94 desktop production lines.

## P3 serial start and reconnect prompt

Core resolves a one-time selection and protects manual edits from delayed
discovery. Transport exposes searchable device identifiers. Connections GPUI
renders controls, load status and errors without importing transport.
SerialPromptPanel owns the fields. Desktop retains the continuation, updates
discovery and appearance, checks the originating entity on deferred open,
cancel and submit, and rechecks live occupancy before starting.

The dialog no longer constructs an AppDialogContent observer. Its confirm
and cancel callbacks are outside the EventEmitter metric. The delayed
discovery test types into the control and checks that editing stays local.
CI guards the two text routes, the port select and the observer boundary.
Native USB discovery and physical reconnect remain platform checks.

## P3 temporary connections

TemporaryLinkPanel owns protocol selection, the draft, validation feedback
and local controls. Core dispatches six protocols through the existing parsers.
The preview now validates on edit and submit. Rendering no longer parses links.
Connections GPUI owns the layout. External and dialog requests share the same
SSH, ET, Mosh and Telnet starts. Desktop retains device discovery and focus.

The Android tracker checks the mounted protocol and updates the picker on
device revisions and startup errors. Serial pickers receive discovery and
session changes. Temporary device projection computes port occupancy once per
snapshot, down from once per port per render. CI guards three text routes,
three select routes and the panel observer boundary. Tests cover input
isolation, stale events, focus, busy ports, cancellation and ADB retries.

Next P3 work covers connection editor projections, validation and ownership,
then session ordering and workspace tab policy. Physical device discovery and
platform focus checks remain outstanding.

## P3 interactive login steps

Core owns typed edits, timeout bounds, branch ordering and immediate-match
constraints. Desktop still checks the pending save and resolves credential
references. It looks up defaults for the selected send kind only and borrows
the current draft. Repeated picker values keep the configured account or OTP.

Dynamic inputs are keyed by field and row. The selector subscription captures
the row directly. It still uses the editor's shared focus registry for keyboard
navigation. CI rejects the old global string parser. Hidden sections skip
selector projection. Closing or saving clears inputs and subscriptions,
including number fields. Reordering invalidates indexed controls. Tests cover
a mounted selector, repeated renders, save exclusion and close.

Remaining P3 work includes validation and agent endpoints, editor lifecycle,
session ordering and workspace tabs. The editor still reads the application
when composing credential options and when processing input changes.

## P3 agent endpoint fields

Forwarding rows own their own inputs. Removing the selected-row index and its
two hidden inputs eliminates a full form synchronization on row clicks. The
editor projects pickers only on the Agent forwarding page. A row subscription
checks its original control before applying an edit. Moving or deleting rows
drops indexed subscriptions and invalidates old selectors. CI rejects the
former global index parser.

Core checks bounds, the existing endpoint limit and stale input types.
Connections GPUI maps picker values for authentication and forwarding.
The existing validation, allowlist and consent checks are unchanged. Tests
cover independent inputs, a delayed callback after reorder and picker values.
Next, narrow read-only access to connection drafts and review window observers.

## P3 protocol drafts

The editor moves the previous protocol draft into the inactive cache after
inheriting identity fields. A round-trip test checks that switching back
retains the same string allocation. Changing protocols also invalidates the
previous row controls. Serial defaults collect occupied ports once per search.

Title, password, connection test, and Android tracker reads borrow the draft.
The native editor keeps one render snapshot, down from three on first render.
The 200 ms tracker check no longer copies the draft. CI guards this read.
The save path takes its owned copy after checking for an in-flight operation.
The native window still observes the application for authentication, shared
catalog and appearance changes. Next work covers session and tab policy.

## P3 session order

Core owns activation generations, bounded history, handover and split group
moves. Desktop retains the live catalog, tab identity and invalidation. A
handover checks membership directly against the catalog. Group moves reuse
the existing ID allocations. A stable-partition oracle covers all 729
placements across five tabs, including missing targets and no-op moves.

Eight count and emptiness queries now use the catalog length. This includes
disconnected entries and provisional reconnects that have no slot in tab
order. Desktop tests cover that difference and CI guards the removed list
projections. Next work covers tab ordering and layout consumers.

## P3 workspace tab projections

Catalog and workspace order now operate on borrowed IDs. Core traverses
restored groups without copying IDs and preserves the order of unplaced
sessions. Window creation and reconciliation share the same live tab list
builder. Workspace ID queries borrow the tree. Drag validation and layout
indexing skip display names and working directories. Quick switch builds
the layout index once and computes each sort key once.

Pane serialization looks up one session per leaf, replacing a full catalog
projection per leaf. Focus and lock checks stop on the first matching pane.
The restore test checks the temporary SPICE root and its eligible sibling
separately. CI guards the direct lookup path. Next work targets file operation
forms and broad window subscriptions. Native focus and drag checks remain.

## P4 external editor confirmation

File browser GPUI renders the same typed upload choices in the window and
inline fallback. Only the displayed path and conflict flag reach the view.
Desktop retains watchers, conflict authorization, sudo checks and upload
policy. Prompt queries borrow the state, including the root visibility check.

The topmost prompt no longer subscribes to every workspace notification.
It reads a display snapshot and holds a weak owner with a release hook.
A repeated conflict refreshes its own window. Appearance updates refresh
open prompts. Session teardown
closes only the affected windows. Decisions check the originating window
or inline slot. CI guards the observer boundary. Tests cover fallback slot
admission, Escape and each button. Native stacking still needs platform checks.
Next work targets file, folder and symlink creation forms.

## P4 creation forms

A dialog-owned CreatePanel and LocalForm replace separate file, folder and
symlink state on the workspace. The transfer state holds a weak reference.
The panel redraws only when the name crosses the invalid-name threshold,
options change or appearance changes. File browser GPUI owns the layout and
permission controls. Files owns defaults, character limits and validation.
Desktop checks the original session, instance and backend before scheduling.

CI guards four retired global input paths and the panel observer boundary.
The focus and permission integration tests exercise real controls. Additional
coverage checks workspace notifications, an empty link target and stale
submission. Next work covers move destinations and frozen source selections.

## P4 move destinations

Files now plans single-path and directory moves from the same frozen
selection. It preserves opaque source identities, skips unchanged entries
and shares the child-path filter with delete. The dialog no longer re-queries
the selection for a single file or clones the selection on every keystroke.
The input owns the destination until confirmation, with no edit subscription.

Creation and move dialogs check session identity, input instance and backend
before dispatch. Tests cover raw identities, invalid paths, batch ordering,
empty destinations and session changes. CI guards the destination route.
Next work covers transfer queue scheduling, properties and editor windows.

## P4 transfer admission

Files owns job status, directional quotas and FIFO readmission. The queue
retains one slot per managed task and returns retired payloads for desktop
cleanup. Desktop owns cancellation events, blocking work and thread handles.
The previous scheduler cloned an ID for every row and built a separate set
of waiting IDs on each pass. The new pass borrows row IDs, queues a new ID
only for readmission and skips the scan when no workers remain.

Independent tests exercise paused and cancelling slots, row reordering,
quota changes and 10000 historical rows. Desktop tests cover removed work,
spawn failure and retry. CI checks for the old history projection. Next work
targets property dialog catalogs and permissions.

A Linux allocation probe used rustc -O, a counting System allocator and a
steady-state queue with 10000 completed rows and one running download.
The previous row index alone took 10002 allocations per pass. The new
reconciliation took zero after warm-up. Median times over nine samples of
100 passes were 1715 and 546 microseconds respectively. Concurrent builds
and the narrower baseline make this an allocation comparison only.

## P4 property forms

The transfer feature owns a LocalForm for the four fields. Closing or replacing
the dialog releases its subscriptions. Both manager and sidebar property loads
populate the existing draft in place, after checking their respective targets.
The update path keeps the post-write check but drops its unused event payload.
The property dialog still uses the application-backed dialog host.

File browser GPUI borrows the entry and attributes and renders the permission
grid and identity pickers. A closed menu builds no identity rows. An open
menu stops after the first 200 matches, retaining the original order. The
old projection cloned both complete catalogs and filtered each on every
render. Tests cover 10000 identities, numeric lookup, control retention,
filtering, layout, stale manager requests and numeric fallback. CI guards
the retired global input branch and full dialog clones.

## P4 preview events

The preview window subscribes to PreviewChanged. Tab operations, active
document results, privilege changes, session removal and connection labels invalidate the
window. Appearance changes refresh the existing window. An unrelated app
notification triggers zero view notifications in the GPUI test. Failed PDF
pages still clear pending work without scheduling an immediate retry.

The frame now shares the active tab. The snapshot test verifies pointer
identity of a 1 MB document and that later edits preserve a held frame.
Tab lookup and delimited row projection borrow the data. CI rejects a new
workspace observer in the preview window. Next work covers delayed property
results when a dialog is reopened for the same path.

## P4 property requests

A single optional dialog now owns the draft, controls and either a sidebar
request or a file manager target. Sidebar completions and failures consume
the exact job once. Loading the same path again cannot redirect a late
reply. Only the originating top dialog can be dismissed on success.
Editor, external-open and AI failures no longer reach property fields.

The integration test reopens the same path with new controls, delivers
stale load, save and failure callbacks and checks duplicate delivery.
CI guards the result routing. Sidebar saves reject session changes and
failed service resolution clears the busy flag. Next work covers the
remaining broad observers and repeated transfer queue row projections.

## P5 recording index

RecordingIndex owns history filtering, segment order and playback metadata.
An empty query without active paths shares the scan vector. The 10000-row
test checks pointer identity. Multi-part metadata now scans the library once
with a lookup table bounded by the requested paths. Playback still follows
caller order and caps markers at 4096. Invalid segment groups stay disabled.

Desktop owns scans and invalidates the visible rows when a writer stops
even if its final status still names its previous path. Unchanged byte
progress reuses the same rows. CI guards against nested library scans.
Next work covers search controls, rename and recording session projection.

## P5 recording panel

RecordingPanel owns the search control, normalized query, list measurements
and local clock. The header can host an independently updated count.
Typing requests a new projection without notifying the workspace. Escape
also updates the shell status. A clock tick reuses the rows and cannot
re-arm if the panel is hidden. History is weakly held by the panel.

Row measurement compares the existing snapshots and no longer clones a
vector of session IDs each time. The GPUI tests cover measurements,
search counts, control reuse and clock isolation. CI guards the retired
registry path and the observer boundary. Next work covers playback workers.

## P5 playback worker

The recording crate now prepares a bounded playback queue and a blocking
reader. It owns segment transitions, the playback clock, UTF-8 batching
and pause, seek and speed handling. Desktop starts the reader, checks the
active session and presents frames. The dependency graph stays unchanged.

Tests cover paused seeks, invalid speeds, skipped output, multi-byte
characters split across chunks and receiver shutdown. CI keeps the reader
out of desktop. Next work covers recording rename policy and dialog state.

## P5 recording library edits

The rename dialog owns its input and uses a weak workspace reference.
Rename and delete consume the source once and check the original library
and lock state before submitting a job. The recording library normalizes
display names and completes extensions before its existing checks for
active paths, root containment and destination collisions.

Tests cover both file formats, Unicode, conflicts, active recordings,
stale confirmations, repeated submission and canceling a local draft.
CI guards the dialog and library boundary. Next work covers session row
projection and elapsed-time refresh costs.

## P3 saved connection lookup

Individual lookups in recording, session recovery, tab menus, connection
editors and other consumers use the same ordered catalog. Core indexes
positions without copying IDs or saved records. Small catalogs below 64
entries retain linear lookup. Replacement rebuilds the index, while an
update preserves the ID, its position and the first match for duplicate
IDs. Tests cover both paths, missing IDs, order, revisions and reloads.
CI checks for direct scans of the catalog by ID.

A local optimized Rust microbenchmark used 36-byte synthetic IDs, 10000
queries in permuted order with 20% misses and three runs under build load.
At 10000 entries, median linear / sorted / owned-key hash lookup times were
567 / 6.8 / 2.9 ms. The position array used 80000 bytes on x86-64 and
took 3.4 ms to build. The map needed at least 818752 bytes for keys and
slots. At 16 entries a scan took 1.8 ms versus 2.3 ms for binary search.
These measurements isolate ID comparisons and exclude UI and I/O.
Next work covers recording list rendering and visible session projections.

## P5 recording rows

The virtual list borrows each visible session and its status. History rows
use the indexed file directly, without a synthetic transport session or a
copy of the parent path. Visible rows use shared IDs for listeners and
can draw without updating the workspace. Only opening a menu or requesting
a start tooltip resolves live settings. Typed requests route selection,
opening a file and toggling playback or recording back to desktop.

A standalone GPUI test draws a panel with failing menu and tooltip callbacks,
then checks selection and toggle events. CI keeps NyaTermApp out of the
row view. Next work covers remaining window observers and settings inputs.

## P5 About dialog

The settings presentation crate owns the About view, motion state and
support text. Its typed website and issue requests keep external link
policy in desktop. A weak reference delivers changed palette, icon and
locale values. Windows still supplies ConPTY state through the desktop
adapter. No new Cargo edges were needed.

The blink and reduced-motion tests now run without an application workspace.
Desktop tests cover dialog opening, notification isolation, closing and
reopening. CI guards the removed workspace listener. Native Windows status
and appearance remain platform checks. Next work covers the other broad
observers and settings controls.

## P5 plugin inventory

The plugin host merges borrowed installed records and store listings by
ID in one ordered map. For N installed records and M listings, the join
uses O((N + M) log(N + M)) work. The old code searched both slices again
for every unique ID. Titles skip release selection, and plugin details
and per-install checks resolve only the requested entry. Each update
still reloads live eligibility, progress, compatibility and pending removal.

The strict version comparison and its tests now live with the host.
Desktop drops its direct semver dependency. Tests check ordering, missing
listings, duplicate IDs, borrowed identity and agreement between list and
single-item results. CI covers dependency aliases. Next work covers shared
locale access and avoiding whole plugin snapshot copies.

## P6 locale access

Desktop and six presentation crates drop their direct rust-i18n dependency.
The shared catalog owns locale reads and normalization. Its borrowed reader
preserves the allocation behavior of status, tray and tooltip updates.
The UI bridge still checks the underlying component locale independently.
The backend remains a transitive dependency. No clean build speedup is assumed.

Shortcut tests now check individual entries without materializing eight
owned catalog maps. Tooltip and batch field coverage requires an entry in
the requested language even if the runtime would fall back to English.
CI rejects direct or aliased backend dependencies in desktop and presentation
manifests, including target-specific tests. Next work covers plugin snapshots
and the quick-switch refresh path.

## P5 shared plugin snapshots

The host publishes each changed catalog once as an immutable Arc. The
process, detail and list panels, file menus and quick switch share this
allocation. The host lock now covers a reference count increment per read.
Manager publication still builds a candidate and checks it for changes.
Plugin-only changes invalidate quick switch matches when contributions
change and leave the session and saved connection index intact.

Host tests retain a reader across shutdown. Desktop checks shared identity
between two windows and the host after installation. Execution still checks
the current revision and lease. CI guards against returning to owned window
catalogs. Next work covers quick switch search and per-session refresh.

## P3 quick switch indexes

Session and saved indexes now rank together with one global cutoff. Session
changes preserve the saved index and comparisons use the indexed rows,
removing a second vector of five formatted strings per session. The saved
projection keeps only its ID, presentation and searchable fields. Selection
continues to resolve the current record. GPUI filtering was already disabled,
so command rows no longer build unused keyword strings.

Core reuses one matcher across terms, drops nonmatches before the next
term and partitions the best 50 before sorting. The original title still
drives fuzzy scores. Tests cover independent catalog boundaries, ties,
Unicode, mixed digits, pending failures, endpoint changes and GPUI cache
reuse. CI guards the removed connection copies and session keys.

A Linux release harness compared the previous and current core source with
10,000 synthetic rows and 24 queries. All returned positions matched. Median
microseconds across seven runs during concurrent builds were 62796 to 12247
for `s t`, 1792 to 683 for `:22`, and 9369 to 9560 for `no-match`. These
samples exclude UI work and do not establish a general latency bound.
Next work covers remaining workspace observers and window lifetimes.

## P5 Docker details

The remote monitor presentation crate owns the details dialog, width and
wrapping behavior, field formatting and typed copy and refresh events.
The sidebar snapshot no longer copies container details. The dialog shares
the overview and details by Arc and only borrows its selected row on paint.
Desktop validates the current session, container ID, generation and host
lease at dispatch and keeps the tracked dialog subscriptions alive.

An open dialog still watches the workspace for resets while the Docker
sidebar is hidden. Revision, palette and locale comparisons suppress
unrelated deliveries. Tests cover sharing, unrelated notifications, target
changes, focus restoration and wrapping at seven widths and three scales.
CI guards the dedicated snapshot and rendering boundary. Next work covers
independent window updates and eliminating remaining broad subscriptions.

## P1 diagnostic windows

Ping, host and port result windows each own a scoped subscription for
control and appearance changes. Closing clears the event source. A new
window seeds its controls from current state and subscribes afresh.
The event pump still refreshes only the native windows with new results.
The transport, runner and target parsing are unchanged.

Host and port views reuse endpoint labels by catalog revision. Shared
connection changes update both views and actions resolve live records.
The tests exercise isolation, closure, repeated target requests, draft
preservation and cache invalidation without starting a network job.
CI guards all three removed workspace observers. The windows still borrow
workspace state during rendering. Next work covers editor and dialog updates.

## P4 editor reads

Window title and tab rendering now borrow the window documents directly,
eliminating two whole workspace copies per draw. The old copies shared
text but duplicated paths, metadata and other strings even for workspace
tabs. Tab chrome, quick switch and close checks now borrow individual
records. The editor still takes an owned initial record at creation.

Save dispatch freezes the text snapshot alongside its revision and encoding.
The writer materializes text off the UI thread. Tests cover mixed display
ordering, borrowed identity, hidden documents, conflicting saves and failed
encoding conversions. CI guards against whole workspace copies and eager
save conversion. Next work covers document notifications and cleanup.

## P4 editor events

The standalone editor subscribes to window changes. Workspace document views
observe their own editor and follow their enclosing surface for app changes.
Loading, saving, encoding, privilege invalidation, settings and closing still
reach the visible window. Unrelated notifications no longer fan out to every
retained editor. A local content change publishes a new immutable snapshot,
and only the clean-to-dirty transition updates the enclosing tab strip.

Session removal releases retained views. Input events must match the current
view ID even when the same path reopens. GPUI tests cover window activation
and closure, two consecutive edits, reopening and delivery from an obsolete
editor. CI guards both observer boundaries. Next work covers terminal keyword
editor projections and list selection.

## P5 keyword validation

The terminal presentation crate shares its matching policy with the editor
through `keywords::draft`. It selects the global inputs requiring validation,
tracks session generations and computes accepted rules in draft order.
Desktop still schedules work, delivers results to the owning window and
checks global conflicts before saving. Resetting the draft preserves the
generation counter, including across a reload of identical IDs.

Validation jobs share pattern arrays. A pending rule keeps its previous
applied value and a rejected addition remains local. The publisher avoids
copying the output vector for unchanged rules and builds a fallback index
only when needed. Tests cover metadata edits, engine policy, reload, rejected
inputs and ordering. CI guards the validation boundary. Next work covers
rule lists and the global draft index.

## P5 keyword list

Core computes global rule changes with temporary borrowed indexes. The
window retains changed IDs and the relative order flag. The unused session
index is gone. Navigation borrows the two ordered groups and copies only
the destination ID. Selection and appearance update the list independently
of draft revisions. Rendering borrows visible rules, and editing one group
leaves the other group's search results and pattern storage intact.

Tests cover reverting edits, deletion, shared order, Unicode filtering and
drag targets, including identity checks for unchanged rows. CI guards the
selection and paint paths. Next work covers remaining workspace observers
and the terminal editor's application lifetime.

## P5 keyword pickers

The settings owner publishes the keyword config by Arc. Mutations preserve
older snapshots through copy on write. Collapsed rows skip the detail
controls, including joining the pattern text. Settings now retains four
picker entities and subscriptions for one expanded, enabled rule on the
active tab and zero for a hidden editor. Previously it retained four per
rule. Both the popup and settings pass a borrowed rule to the shared
controls. Matching picker values reuse their stored strings.

Tests cover snapshot identity, previous values, switching rules, releasing
old pickers, collapsing, tab navigation and disabling highlighting. CI
guards the snapshot and rendering paths against deep copies. Next work
covers text inputs and the regex engine choice.

## P5 keyword inputs

The expanded rule owns its LocalForm. Only its input handles enter settings
snapshots. Switching, closing, disabling, removing or replacing a rule drops
its subscriptions. Reopening seeds from the current draft. The control ID
still supports dotted rule IDs, but edits now carry a rule ID and field
directly. Keyboard navigation can still focus background fields on demand.
Explicitly adding a rule prepares its fields even with highlighting off.
The change handler continues to reject edits while disabled.

Tests retain old handles across switching, removing, reopening and cancelling
and check multiline edits and snapshot membership. CI checks the workspace
text dispatcher. Next work covers the settings select registry.

## P5 settings choices

Settings now uses SelectRegistry for both owned and shared option lists,
removing duplicate creation, initialization and subscription storage.
Four responsive choices bind their tabs and fallback menus to the same
local handler. The engine, cursor, theme mode and right-click action no
longer travel through the application's general select dispatcher.

GPUI tests exercise the fallback after resizing, theme mode changes,
cancellation, engine selection and entity reuse. CI guards the four routes
and single registry. Next work covers keyword section presentation.

## P5 keyword presentation

The settings presentation crate renders built-in groups, custom rule headers,
detail layout and both terminal previews. Actions return typed requests.
Desktop supplies the current field entities, handles key events and commits
changes to the draft. Including the terminal background in the snapshot
removes a workspace read during paint. The inactive preview still uses
its stock theme.

Presentation tests cover preview selection and the number of detail
builders invoked. Desktop compares published colors with live terminal
appearance. CI guards the rendering and snapshot boundary. Next work
covers session keyword editor lifetimes.

## P5 keyword window

The child owns its subscription task. The workspace keeps the window
slot, editor identity, target session and a coalescing notification sender.
It no longer retains the editor entity. Session changes wake only the
matching window. Theme and engine changes refresh the local presentation
including the independent terminal background. Rendering no longer reads
the workspace for font or terminal colors.

Tests cover unrelated notifications, transfer rollback, rekeying, pending
validation cancellation, repeated opening and release. An obsolete close
or save completion cannot clear the replacement's slot. CI guards the old
workspace observation. Next work covers typed settings controls.

## P5 section selects

Recording, transfer, security and terminal sections pass typed fields to the
settings host. The registry captures the field at creation. Widget IDs stay
stable and no longer select an application action. The panel reads the live
draft on commit and still uses the same validation and persistence adapters.
Recording rotation selection has its own presentation tests for custom limits
and the existing 50 MiB default.

Integration checks exercise local handles, invalid encodings, host key policy,
live size changes and cancellation. CI guards the retired string routes.
Next work covers remaining presentation boundaries and settings input costs.

## P5 input snapshots

The input registry partitions handles when a settings tab registers its
fields. Each input has one subscription and belongs to one partition.
Successive snapshots share both settings maps until membership changes.
The active keyword row contributes its small local map separately.
The panel reads its snapshot directly. Numeric updates and password
focus look up individual handles without copying a registry.

GPUI tests check shared map identity across unrelated prompt changes,
existing control identities and isolation after registration. CI guards
against restoring whole-workspace copies in settings. Next work covers
AI form initialization and rollback.

## P5 form initialization

The registry creates controls and subscriptions while the caller borrows
the configuration. Opening AI rules or models scans each list once.
Previously each action copied its entire list and each credential was
looked up again from the start. Agent activation no longer assembles two
pending AI configurations. Rollback visits the applied profiles once,
using the same field mapping. The editor still merges permissions when
projecting settings for persistence.

Tests exercise profile draft ownership, cancellation, provider input
identity, masking and replacement drafts. CI guards against copying
configuration and action lists for input registration. Next work covers
the cost of publishing settings snapshots.

## P5 startup settings

The presentation crate builds group paths with a single core index and
renders the mode, target rows, actions and search anchors. Desktop retains
the searchable controls and binds their indexes locally. Only the General
tab with specified targets in an open draft requests the catalog. Connection
and group revisions and the current locale determine whether it can reuse
the previous snapshot. Valid rows and the add control share one option
array. Missing targets still receive an individual disabled fallback.

Tests cover cyclic paths, shared arrays, invalidation, reordering and
callbacks after navigation. CI guards the removed select route and the
catalog boundary. Next work covers other inactive settings sections.

## P5 provider checks

Core owns the non-serialized credential draft, replacement rules and typed
provider issues. The sync feature maps those issues to existing translation
keys. Draft validation borrows the selected provider and its replacements.
Operations continue to check applied credentials. The workspace still
enforces the master password and authorizes the operation.

Provider tests compare draft checks with validation after resolution,
including blank input, explicit whitespace, paired credentials, drive
settings and unsupported provider names. Desktop tests verify that
editing the draft leaves live status unchanged. CI guards against adding
a separate provider policy to settings. Next work reduces the data sent
to the sync settings page.

## P5 sync snapshot

The sync settings projection contains display flags, timestamps, the
validation key and visible job details. The panel reads this projection
directly from its retained snapshot. It receives no provider configuration,
secret draft or sync clock. Security tracks whether sync is enabled.
Other tabs omit provider details entirely. Seeding controls now borrows
input strings, and preview actions borrow the shared conflict list.

Tests cover draft and stored connection indicators, validation and
navigation to Security and General. CI guards the projection types and
preview callback. Next work covers sync preview interactions and layout.

## P5 conflict grouping

The settings presentation crate builds one sorted, deduplicated identity
key per conflict and indexes the first group with that key. It preserves
the first row's choice order and borrows every member. For 256 distinct
pairs this replaces 32,640 comparisons that each built two ordered sets
with 256 key constructions. Tooltip labels are copied only for the first
12 members. Tests cover duplicates, reordered candidates, pointer identity
and encounter order. CI guards group scans and member copies. Desktop
metrics are unchanged. Next work covers staged conflict decisions.

## P5 sync preview panel

CloudSyncPreviewPanel in nyaterm-settings-gpui owns row visibility,
selection and staged choices. These edits notify only the preview. The
parent and child share one projected summary. The child releases it when
hidden and rejects old controls. Returning to the same generation and
conflict identity restores choices. Only run, cancel, apply and resolve
requests reach desktop, where the live tab, draft, generation and presence
of a preview are checked before the existing job authorization runs.
The event panel count above covers desktop only.

Tests cover ambiguous remote candidates, batch ordering, stale controls,
tab changes, generation changes and draft validation. CI rejects desktop
ownership of staged choices. Next work covers provider and category rows.

## P5 conflict cards

Settings and the history sidebar use one conflict card in the settings
presentation crate. It builds branch labels and readable choices together
and formats each branch time once. Both layouts keep their original
control IDs, focus handling, scroll bounds and recovery and overwrite
conditions. The sync state shares an immutable conflict with both views.
Selecting a different readable revision detaches it from retained cards.
Desktop checks the reviewed conflict and job state before invoking the
existing resolution and session guards.

Tests cover readable choices, timestamp calls, retained snapshots and
stale requests alongside the sidebar keyboard and resolution scenarios.
CI checks ownership of the card and snapshot. Next work covers history
sorting, presentation and the cost of preparing copy actions.

## P5 sync history rows

History is stably ordered when loaded or replaced. Rendering borrows
the ordered entries and expansion set, looks ahead by one match for
paging and stops at the first matching provider success. With a full
100-entry history and the initial 20 visible rows, a repaint previously
cloned 100 records, sorted the copy and serialized 20 diagnostics. It
now does none of those operations. Copy serializes the displayed entry
on demand, retaining the exact original data even after a refresh.

The settings presentation crate owns rows, trigger labels, duration,
status colors and localized outcomes. It indexes immutable translations
once and looks up the current label at render time. Desktop retains
the local calendar, filter controls, clipboard access and history jobs.
Tests cover stable ties, old snapshots, language changes and formatting.
CI guards against per-render copies, sorting and eager serialization.
Next work targets the remaining settings controls and observers.

## P5 note refresh

Plain notes skip terminal enumeration and no longer subscribe to every
workspace change. Editors receive explicit appearance updates and retain
the typed note catalog subscription. A runbook subscribes while executable
code or an existing terminal context needs live availability, dialect,
locking and paste status. This conditional observation still counts as
one observer file. A future session event must cover all those changes
before it can replace this subscription.

After the first body edit, repeated typing keeps the debounce and edit
generation local. Title changes still update workspace tabs. An edit
after close approval invalidates that approval and alerts the workspace.
Tests cover notification counts, appearance and entering and leaving
runbook mode. CI checks the editor constructor for broad observations.
Next work covers remaining editor and window refresh paths.

## P5 provider selection

The cloud settings selector and the overview use one ordered catalog.
Repaints reuse all seven option descriptors and their normalized search
strings. The settings panel binds the control directly and checks its
identity, active draft and tab before calling the existing provider change
handler. That handler still checks master password availability and cancels
pending GitHub authentication when switching away.

Tests cover option reuse, labels, unknown providers, selection, leaving the
tab and canceling the draft. CI guards the catalog and global dispatcher.
The next batch covers remote desktop recovery and trust prompt presentation.

## P3 remote trust prompts

The remote desktop presentation crate renders the VNC server key prompt and
offers one-time trust only on first use. A single reviewed request feeds the
typed actions, replacing four request copies and a previous fingerprint copy.
The RDP prompt borrows the certificate and retains just the request and session
IDs. Desktop verifies the pending request and submits the decision.

Tests exercise the first-use and changed-key choices, stale button clicks
after a request replacement and rejection of the current key. CI checks
that desktop does not construct the prompt buttons or clone whole prompts.
Next work covers recovery policy and error presentation.

## P3 remote recovery policy

`nyaterm_remote_desktop::recovery_policy` owns the retryable RDP error
set, capped backoff and VNC password rules for launch and authentication
failure. Desktop supplies jitter, schedules retries, resolves credentials
and checks the active session before presenting a prompt. The three policy
tests moved with their rules. A new test covers attempt zero and saturation
at the largest attempt and jitter. CI checks the lifecycle module for
duplicate implementations.

## Pause checkpoint

Since `243f47886b`, desktop has shed 9,686 production lines and 115
application methods. Global text and select branches fell from 160 to 107.
Production files observing the workspace fell from 21 to 12. These are
structural measures. No build time or frame latency improvement is assumed.

On resumption, review RDP negotiation error classification and localized
recovery views. Keep automatic retry authorization and current session
validation in desktop. Then revisit the largest remaining groups of
`NyaTermApp` methods in terminal (546), shell (412) and settings (345).
Separate local state transitions from cross-feature routing before moving
code. The application still owns session and window lifetimes, input
authorization, native integration and job coordination.
