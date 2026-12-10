# Standalone GPUI migration — 2026-12-10

NyaTerm now uses standalone GPUI 0.3.0 and GPUI Kit 0.13.0. Rust is pinned to
1.100.1, as selected for this migration; standalone GPUI requires Rust 1.100+.
The application branch is `migration/standalone-gpui`.
Implementation is committed as `e36e26f81`; `5578bb97f` enables the Rust and
documentation CI gates on this migration branch.

## Frozen bases and fork publication

| Dependency | Previous application revision | Frozen upstream base | New application revision |
| --- | --- | --- | --- |
| GPUI | `nyakang/zed@abcd3fef5e5622bdd88e0e9bb7048bfa5da5316b` | `zed-industries/gpui@1ff0c269d9816775888a5d0bfba6e6e8a4472311` | `nyakang/gpui@5a6716f0292612565c41d8bb8e47f0eb9b18d23e` |
| Kit | `nyakang/gpui-kit@919d2467152b7a753873b3f480b50ead1d3f7ea8` (0.12.0) | PR [#4576](https://github.com/longbridge/gpui-kit/pull/4576), `ab4aa8c50092e916ad58b55089f4f0a432456869` (0.13.0) | `nyakang/gpui-kit@8f5d3757e83595f9784355122cd2646eee4b5bd6` |

The Kit PR is a frozen, unmerged base, not an upstream release. Each fork uses
branch `nyaterm`, concern-separated patches and `NYATERM.md` with historical
rationale. Kit's old published tip is backed up at
`backup/nyaterm-before-standalone-20261210`; replacement uses an exact lease.
The old Zed fork remains available. Work was performed in separate clones under
`/data/kang/nyaterm-forks`, never in the read-only `temp/vendor` references.

## Compatibility decisions

- Preserve mutable/planar textures, owned strided uploads, drag/clipboard promises,
  native overlay input/composition, pointer capture/activity, accessibility,
  macOS close/KVO guards and XIM recovery. Adapt Windows renderer patches to the
  new `gpui_renderer_d3d11` crate and renderer-session abstraction.
- WGPU 31 queues all updates to a tile in order, including its initial upload,
  and cancels the complete queue on removal. Actual GPU readback verifies two
  dirty regions, an overlapping overwrite and untouched pixels.
- NyaTerm's workspace/session routing requires window registration before its
  ID is returned. The fork exposes upstream's existing native constructor as
  `App::open_window_sync`, with a quitting guard. App call sites opt into it;
  no executor blocking or detached window-creation tasks are introduced.
  Upstream async `open_window` remains intact and native lifecycle fixtures use it.
- Kit retains NyaTerm input/Markdown geometry, scrollbars, popup behavior,
  notification layering and native overlay extensions. Its tracked-dialog
  handle coexists with upstream `DialogId`; close-by-ID and ordinary close
  invalidate the correct tracked lifetime. Nonmodal sheets preserve click-through.
- Keep all direct and transitive GPUI family packages at one published fork
  revision, including official macros. The legacy Kit feature name `gpui-pre`
  remains an API alias; no snapshot runtime is linked. CI rejects registry,
  local-path, duplicate or mismatched GPUI-family dependencies.
- Remove the obsolete Kit-only zed-reqwest Git patch. NyaTerm's own published
  zed-reqwest dependency remains. Native helper protocol pins, stored data,
  credentials, encryption, backups and sync formats are unchanged.
- Rust 1.100 Clippy requires equivalent direct boolean expressions for ASCII
  environment-name validation and the last Escape-handler branch. Identifier
  grammar, short-circuit evaluation and panel dismissal behavior are unchanged.
- Release-provenance fixtures read the pinned toolchain instead of hard-coding
  Rust 1.99.1; compiler identity validation remains strict.

## Fork verification

Linux x86_64, Rust 1.100.1:

- GPUI core/platform/renderer check passed; all-target Clippy passed.
- GPUI core: 678 passed, two existing ignored. Linux: 76 passed. WGPU: 58
  passed. Scheduler: 33 passed. Includes GPU pixel readback and immediate-window
  registration/quit behavior.
- Windows GNU x64 platform and D3D11 `--tests` cross check passed.
- Apple ARM64 platform and Metal `--tests` cross check passed. An external copy
  of the real upstream cbindgen/stitch generator supplied runtime shader source;
  no fake shaders or tracked build-script modifications.
- Kit Base: 2,072 tests passed. Component: 1,016 passed. Kit library has no unit tests.
- Kit all-target Clippy passed against the published GPUI revision. The existing
  unused `enum-iterator` Cargo manifest warning remains.
- The Kit profile edit/save UI test passed. The separate Kit-only macro fixture
  passed `cargo check --tests` using the documented `gpui_kit as gpui` alias.
- Kit pin checker passed for the published GPUI revision; scoped formatting
  covers every fork-modified Rust file.

## Application verification

Initial development used explicit command-local Cargo patches pointing to the
writable fork clones. Those overrides are never committed. Final pins and lock
must resolve published Git revisions with no command-local configuration.

- Initial `cargo check -p nyaterm-app` and `cargo check --workspace --all-targets`
  passed with the migrated sources, including application tests and examples.
- Architecture boundary check passed; the seven dependency-graph guard tests passed.

- Final `cargo check --workspace --locked`: passed with GPUI `5a6716f0` and
  Kit `8f5d3757`, without local overrides.
- Final dependency-tree guard: passed across all target platforms. Cargo
  metadata lists inactive optional packages; the guard uses Cargo tree's active
  selection and metadata's full source identities, conservatively rejecting
  same-name/version packages from multiple sources.
- `cargo fmt --all -- --check` and architecture checks: passed.
- Python script suite: 323 tests completed, eight skipped, no failures. The
  subsequently expanded dependency-graph guard suite has seven passing tests.
- Final CI selection and workflow wiring suite: 30 tests passed, including
  branch triggers for both required gates.

The full workspace test sweep started on published Kit `708ac06d`. The final
`8f5d3757` adds only a test-only redundant-clone cleanup, Kit-only consumer fixture
alias and verification documentation; application-facing code is identical.
Final workspace compilation and Clippy use `8f5d3757`. The environment-name
boolean simplification receives a focused transport test follow-up.

Workspace tests use `RUST_MIN_STACK=16777216`, `SHELL=/bin/sh`, and
`setpriv --bounding-set=-dac_override,-dac_read_search` for root-sensitive file
permission tests. Android and desktop/window tests run serially. Core's serial
unit target was interrupted for scheduling and its complete test binary rerun
with eight threads; the separate complete core run passed all 1,261 tests
(two existing ignored). The initial sweep continued through desktop's unit
target. Its Cargo parent was suspended while desktop continued, so subsequent
targets could run separately with eight test threads instead of serially.
The initial Cargo invocation is not reported as a successful command: it
contains the intentional core interruption and its suspended orchestrator was
terminated after desktop finished (exit 137). Completed targets are accounted
for by batch below; no test assertion failed.

The parallel batch uses `cargo test --workspace --locked --no-fail-fast` with
`--test-threads=8`, excluding the packages already covered by the initial sweep:
`nyaterm-agent-client`, `nyaterm-ai-client`, `nyaterm-ai-gpui`, `nyaterm-android`,
`nyaterm-app`, `nyaterm-automation-runtime`, `nyaterm-browser`,
`nyaterm-cloud-storage`, `nyaterm-completion-runtime`, `nyaterm-connections-gpui`,
`nyaterm-core`, and `nyaterm-desktop`. These excluded packages receive a separate
`cargo test --doc` batch. Desktop's three integration targets run separately
with one test thread. A Cargo-tree comparison identified three packages whose
`test-support` feature was lost by splitting the workspace; host-tools-gpui,
remote-monitor-gpui and terminal-runtime also receive an explicit feature-enabled
test batch. All these additional batches use the final published Kit revision.

- Focused final transport environment tests: 41 passed.
- Final `cargo clippy --workspace --all-targets --locked -- -D warnings`: passed.
  Existing Cargo manifest unused-dependency warnings remain; Rust/Clippy warnings
  were not suppressed.
- Linux native smoke: `xvfb-run -a cargo +stable run -p gpui_platform --example xim_input --features gpui/test-support -- 2` passed. Two real X11/WGPU windows opened and exited normally in an isolated display. This is startup/teardown coverage, not live IME candidate/input acceptance.

Final workspace coverage totals **9,374 passed, zero failed, 119 ignored**, without
double-counting the feature-enabled or focused transport reruns:

| Batch | Passed | Failed | Ignored | Evidence |
| --- | ---: | ---: | ---: | --- |
| Initial sweep: completed targets before desktop, excluding interrupted core | 435 | 0 | 1 | `app-tests-final.log` |
| Complete core unit rerun, eight threads | 1,261 | 0 | 2 | `app-core-parallel.log`, exit 0 |
| Desktop unit target, serial | 3,670 | 0 | 31 | `app-tests-final.log`, completed test result |
| Remaining workspace packages, eight threads, including their doctests | 4,007 | 0 | 84 | `app-tests-rest-final.log`, exit 0 |
| Excluded packages' doctests | 0 | 0 | 1 | `app-tests-doc-final.log`, exit 0 |
| Desktop integration targets, serial | 1 | 0 | 0 | `app-desktop-integration-final.log`, exit 0 |

The feature-enabled supplement passed 196 tests with two ignored, exit 0
(`app-test-support-final.log`); these overlap the remaining-workspace batch and
are not added to its totals. Both Windows-only desktop integration targets have
zero executable tests on Linux; the shell-history integration target passed.
Ignored tests retain their existing environment/native acceptance requirements.
Logs are retained outside the source tree under `/data/kang/nyaterm-forks/`.

## Native acceptance limits

Linux cross compilation does not execute Windows or macOS code. It does not
compile native D3D/Metal shaders. Before release, exercise native overlay
composition/device recovery, modal owners, clipboard/drag, relative pointers and
IME on Windows; visible CADisplayLink/KVO teardown and file promises on macOS.
The fork includes those regression fixtures. No native Windows/macOS runtime
acceptance is claimed by this migration report.
