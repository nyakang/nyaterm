# NyaTerm fork sync — 2026-12-01

This update rebases the active `nyaterm` fork patch series onto the upstream
revisions frozen for this sync. It does not update independently released native
components. Application Rust remains **1.99.1**.

## Revisions

| Fork | Application pin at sync start | Frozen upstream | New fork pin |
| --- | --- | --- | --- |
| `nyakang/zed` | `09a3ce8a5212100818d5685a7a8cf60c2a3e5643` | `zed-industries/zed` main `9a1128236c49bf49e3e866be655f129838ab6e7c` | `abcd3fef5e5622bdd88e0e9bb7048bfa5da5316b` |
| `nyakang/gpui-kit` | `b831f6f794f6bef91aeec5fef4b3a1f08849e302` | `longbridge/gpui-kit` main `10e7ceaf17ae2c9d93ae1e7b4f9ff7b869380c84` (0.12.0) | `7d72d0cd91df794bb8ef22152d66c44a0fae86ac` |
| `nyakang/suppaftp` | `8a9882d1f591711cd83fad3ca370b14a44623025` | `veeso/suppaftp` main `6238c84db44921b3c76b19bfe81345ba315434cf` (13.1.0) | `8d8ea39d79579b80111f2050aff17dcbce02b303` |

Each updated fork retains its original remote tip on `backup/nyaterm-20261201`;
publication uses an explicit force-with-lease against that original tip. The
Kit remote tip was `99e31509feb5a1fb6f888d4726f1daeb7fa81554`, newer than the
application pin: its selectable code-block presentation patch is preserved.

Alacritty, russh, russh-sftp, zmodem2 and indirect xim-rs needed no upstream
advance. As requested, ssh-key stays on its published rc.12 baseline and
portable-pty on published 0.9.0. The native-protocol revision remains unchanged.

## Compatibility work

- Zed: replay the fork's native overlays/textures, clipboard/drag, input activity,
  XIM, accessibility and window patches. Upstream CADisplayLink supersedes the
  old CAMetalDisplayLink retirement implementation; retain independent closed
  window guards and migrate the visible lifecycle fixture to CADisplayLink.
  Separate the Windows native-drag message from upstream's new presentability
  message. Use scopeguard instead of Rust 1.100's `std::mem::DropGuard`, with an
  unwind regression, to preserve Rust 1.99.1 support.
- Kit: preserve menu appearance, disabled opacity, opt-in right-click capture,
  dialog lifetime and selectable code-block patches alongside upstream's new
  accessibility/focus behavior. Keep all six direct Zed dependencies on one
  revision. Fix observation/scrollbar composition with Base-only test support.
- SuppaFTP: upstream now includes the configured-stream implicit TLS connector;
  retain its implementation and the fork's socket regression tests. Preserve
  `abort_with_fence`.
- Application: forward the dialog title's new `'static` bound, preserving the
  title's concrete type for accessibility. Align test-only usvg with GPUI's
  0.49 decoder while keeping default features disabled.
  Keep footer action/close wrappers mounted while saving: upstream's new initial
  focus otherwise loses the focused button when the old wrapper switches its
  element structure on disable. Disabled buttons still stop pointer activation.
  Extend the existing async-save regression to click both disabled footer
  buttons, then verify failure permits an Enter retry and success closes once.

No application persistence schema, encryption contract, credential format or
native helper protocol is changed.

## Fork verification

Run on Linux x86_64 from separate clones outside `temp/`. Each fork's
`NYATERM.md` records the rebase and validation.

- SuppaFTP, Rust 1.99.1: `cargo test -p suppaftp --features native-tls,deprecated --lib`
  passed (186 passed, 2 compile-only tests ignored). Corresponding all-target
  Clippy and formatting checks passed; an existing upstream test warning remains.
- Zed, Rust 1.99.1: `cargo check -p gpui -p gpui_platform -p gpui_linux -p gpui_wgpu`
  passed. `cargo test -p gpui -p gpui_linux -p gpui_wgpu --lib --features gpui/test-support -- --test-threads=1`
  passed (634 + 67 + 51 tests; 2 existing ignored tests). The pointer-cancel
  regression also passed after the final test-only clone cleanup.
  `script/clippy -p gpui -p gpui_linux -p gpui_wgpu` passed with release,
  all-target, all-feature and deny-warnings options. Scoped rustfmt passed.
- Apple ARM64: `cargo +1.99.1 check -p gpui_macos -p gpui_apple --tests --features gpui_macos/test-support,gpui_apple/runtime_shaders --target aarch64-apple-darwin`
  passed. An external copy of upstream's host-gated shader-generation code
  generated the real cbindgen header and runtime shader source; no placeholders
  or tracked build-script edits were used. Existing Objective-C macro warnings
  remain.
- Windows GNU x64: `cargo +1.99.1 check -p gpui_windows --tests --features test-support --target x86_64-pc-windows-gnu`
  passed.

These cross checks do not establish native macOS/Windows execution. GitHub
rejected dispatch of the native workflow with HTTP 422: “Actions has been
disabled for this repository.” Native lifecycle tests still need a visible
macOS desktop; no claim is made that this sync resolves every macOS display crash.

Kit verification used Rust 1.100.0 for upstream's development-only GPUI Fast
0.1.20 dependency; NyaTerm itself remains on Rust 1.99.1.

- Base library tests with `gpui-base/test-support`: **1,886 passed**.
- Component library tests with `test-support`: **915 passed**. An initial run
  enabled only Base test support and failed one Component accessibility
  expectation; enabling the matching Component feature passed the whole suite.
- The headless Kit profile-save UI fixture passed.
- `cargo +1.100.0 clippy -p gpui-base -p gpui-component -p gpui-kit --all-targets --features gpui-kit/test-support --locked`
  passed, including facade integration targets. Existing upstream manifest
  warnings remain. The new upstream table example needed an explicit native
  `gpui` alias for its Action derive.
- Tests used the matching local Zed clone; final metadata and Clippy resolved
  the published Git pin. The committed lockfile has no local overrides.
- All fork-modified Rust files pass scoped rustfmt. Full Kit workspace fmt
  reports four unchanged upstream files: `base/src/alert_dialog.rs`,
  `component/src/message_scroller.rs`, `component/src/sidebar/group.rs`, and
  `component/src/speech/system/winrt.rs` (under `crates/`).

## Application verification

The application lockfile was regenerated from its original committed baseline
with the final published pins. Metadata verifies exactly one revision of each
updated fork and no local dependency outside the application's workspace.

- File services: **423 passed, 1 ignored**, including FTP integration tests.
  Running as root initially bypassed a read-only file assertion. Re-running the
  test binary via `setpriv --bounding-set=-dac_override,-dac_read_search`
  passed without changing application behavior or weakening the test.
- `cargo fmt --all -- --check`: passed.
- `python3 scripts/ci/check_architecture.py`: passed.

- `cargo check --workspace --locked`: passed with Rust 1.99.1 and the final
  published fork revisions.

- `cargo clippy --workspace --all-targets --locked`: passed. Cargo reports the
  existing unmatched `rustybuzz` development-profile override; no Clippy errors.
- The first parallel workspace test run stopped on the Android owned-server
  startup fixture. Its full crate passed when run serially (64 passed, 1 ignored).
  Keep that crate's serial result and run the remaining workspace with
  `cargo test --workspace --exclude nyaterm-android --locked --no-fail-fast`.
  Both runs use `RUST_MIN_STACK=16777216` and the permission-sensitive test
  environment above. This partitions the whole workspace without skipping
  tests beyond their existing `#[ignore]` annotations.

The complete sweep (excluding the separately verified Android crate) finished:
**8,517 passed, 3 failed, 110 ignored** across 120 unit/integration/doc targets.
The ignored cases retain their existing benchmark/fixture/platform annotations.
Every failure received a focused follow-up:

1. Desktop async-form retry reproduced in isolation. The footer identity fix
   above resolves it, including new disabled-button click coverage; all **47
   desktop dialog regressions pass** on the corrected code.
2. MCP listener port-release assertion failed in the parallel sweep; the entire
   MCP host unit suite passes serially (**11 passed**).
3. The transport missing-variable probe also times out in a serial run using
   this container's default Bash login-shell environment. With `SHELL=/bin/sh`,
   all **33 environment tests pass**. Application shell discovery and its
   timeouts are unchanged. This is a validation environment limitation, not a
   claim that the unmodified default-environment sweep was green.

Android's **64 passed, 1 ignored** and its successful doc-test check complete the
workspace coverage. The corrected UI crate's full library suite passes
(**267 passed**, including the 1 MB asynchronous Markdown preview). Final
workspace check, all-target Clippy, formatting and architecture checks all pass
after the footer fix.

## Publication integration

Before pushing, rebase this application change onto remote main
`28ced6ac5`, preserving its four newer commits. That main already adopted Kit
`99e31509feb5a1fb6f888d4726f1daeb7fa81554`; the rebased 0.12.0 fork preserves
its selectable code-block API. Resolve only the dependency-pin and lockfile
conflicts, retaining the published revisions listed above.

The full validation results above precede this application rebase. After the
rebase, `cargo check -p nyaterm-app --locked`,
`cargo fmt --all -- --check`, and `git diff --check` pass.
