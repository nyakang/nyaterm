# Release tooling

## Linux tag-release runners

For `v*` tag runs, `Release` sends Preflight, Linux tests and all Linux packages to the
repository's self-hosted Ubuntu 22.04 runners:

| Job | Required runner labels |
| --- | --- |
| Preflight | `self-hosted`, `Linux`, `X64`, `nyaterm-x64` |
| Linux rest tests (`linux-x64`) | `self-hosted`, `Linux`, `X64`, `nyaterm-x64` |
| Linux desktop tests (`linux-desktop`) | `self-hosted`, `Linux`, `ARM64`, `nyaterm-arm64` |
| Linux x64 | `self-hosted`, `Linux`, `X64`, `nyaterm-x64` |
| Linux x64 glibc 2.31 | `self-hosted`, `Linux`, `X64`, `nyaterm-x64` |
| Linux ARM64 | `self-hosted`, `Linux`, `ARM64`, `nyaterm-arm64` |

Both runners must be available to this repository and have Git, curl, tar,
gzip, unzip and passwordless sudo for the existing apt dependency installer.
The workflow installs Python 3.12, the pinned Rust toolchain, native build
dependencies and AppImage tooling. It checks Ubuntu 22.04 before building to
preserve the glibc 2.35 baseline. Keep enough free disk space for Cargo builds,
caches and package staging on these persistent machines.

The x64 runner also needs GitHub CLI (`gh`) and a running Docker daemon
accessible through `sudo -n docker`; Docker group membership is not required.
Preflight checks these tools before
checkout, uses the workflow token for GitHub requests, installs its script-test
dependencies. Self-hosted Cargo output persists outside the checkout in the
runner's local cache; hosted jobs use the GitHub Actions cache.
Ubuntu 22.04 has no `minisign` apt package; Preflight installs the upstream
static Linux release through `scripts/ci/install-minisign.sh`, with a pinned
version and SHA-256, before running the signature tests.
Package jobs start after Preflight and the three-platform tests succeed.
The standard x64 and glibc 2.31 jobs queue on the single x64 runner. Focal keeps
its pinned Ubuntu 20.04 container and explicitly forwards build metadata through
sudo, with the runner's UID/GID for output ownership. Its workflow installs
SHA-256-verified Buildx 0.20.1 through `scripts/ci/install-docker-buildx.sh` and
uses `sudo docker buildx build --builder default --load`, including on Docker
installations that otherwise select the legacy builder.

Branch-based manual releases default to hosted runners and can select
`self_hosted_linux=true` for a rehearsal matching tag builds. Main snapshots,
ordinary CI and standalone manual Focal builds use hosted runners. Windows/macOS
packages and publication also retain their existing runners.
A tag build queues until its matching self-hosted runner is
available; there is no automatic hosted-runner fallback.

## Release size and diagnostics

Ordinary release builds disable LTO (`lto = "off"`, which also disables
`.rlib` bitcode embedding and intra-crate ThinLocal LTO) and default to size
optimization (`opt-level = "s"`), `codegen-units = 16`, and symbol stripping
for the application and MCP on all desktop platforms. Latency- and
throughput-sensitive crates (terminal, GPUI, rendering, SSH/SFTP, files, PTY,
and ZMODEM) explicitly pin `opt-level = 3` and `codegen-units = 1`.
The default for `nyaterm-desktop` is four codegen units. Windows packaging
uses Cargo's `--config` to reduce this to one. The Windows ARM64 packaging
step also limits Cargo to two parallel jobs. Windows jobs log CPU use,
available memory, committed memory and paging activity once per minute.
The generated `nyaterm-i18n` catalog uses one codegen unit and keeps
`opt-level = 1` for the known macOS x64 compiler issue.
Linux Focal builds inherit the same release profile,
use `lld` inside the Ubuntu 20.04 container, and mount an isolated persistent
cache directory on self-hosted runners (or restore Cargo/OpenGL caches on hosted
runners). Development builds and separately released native components are
unaffected.

Panic unwinding remains enabled: executor and plugin workers rely on catching
panics. A stripped release still records the panic message and source location,
but its backtrace can contain addresses without function names. For a local
diagnostic build, override the release profile before building:

```sh
CARGO_PROFILE_RELEASE_STRIP=none CARGO_PROFILE_RELEASE_DEBUG=2 \
  cargo build --release --locked -p nyaterm-app --bin nyaterm
```

In PowerShell, set `$env:CARGO_PROFILE_RELEASE_STRIP = 'none'` and
`$env:CARGO_PROFILE_RELEASE_DEBUG = '2'` before running the same Cargo command.
Keep matching debug files alongside the diagnostic executable where applicable.
On Windows, prefer the diagnostic builder below, which validates the packaged
PDBs. Diagnostic overrides increase binary or symbol-file sizes and must not be
set in ordinary release jobs. This does not add a release-symbol archive; a
separately rebuilt diagnostic executable cannot symbolize an older release's
addresses reliably.

## Windows crash diagnostic builds (#1065)

Run from an x64 MSVC developer shell on Windows, with Python 3.11+, Git, and
the original compiler installed:

```powershell
rustup toolchain install 1.99.1 --profile minimal --component rustfmt
python scripts/release/package_diagnostic.py --source-ref v2.0.1 --toolchain 1.99.1 --id issue1065-test1
```

The manual `Windows Diagnostic` workflow runs the same command and retains its
outputs as an Actions artifact; it does not publish a release or post messages.
`--prepare-only` prepares the source and patch without compiling; `--resume`
continues the same ID/ref/toolchain after preparation or a failed compilation,
provided the recorded sources, compiler and lockfile still match.

The builder checks out the exact application revision in
`target/diagnostic-build/<id>/source`. It adds a narrowly scoped diagnostic
overlay there, leaving ordinary builds and release packaging untouched. Unknown
source layouts fail before applying any edits. The original dependency revisions,
lockfile and version remain frozen. In particular, v2.0.1's packaging includes
its ActiveX helper, even though current releases use a different architecture.
Rust 1.99.1's `58cf8f9c3` compiler matches the reports in #1065.

Release optimization is retained, with full debuginfo and no symbol stripping for
the application and dependencies. Every Rust executable ships with its matching
PDB. The builder runs an intentional, caught panic in a relocated copy of the
actual GUI executable while hiding the build-directory PDB. Packaging succeeds
only if its panic report resolves the named probe function and a source line.
This self-test exits before opening a database, acquiring the app instance or
starting GPUI. It does not reproduce or claim to fix the reported crash.

Diagnostic breadcrumbs track asset saving, editor closing, session startup,
PTY creation, shell spawning, layout, text shaping and painting. Callbacks only
update bounded process-wide atomic counters, first/last sequence numbers and
numeric font/cell/scale values. They do not capture names, paths, terminal text,
commands, credentials or keys, and do not perform render-path disk I/O. The
existing synchronous panic hook writes these values before resolving symbols.
Concurrent snapshots are best effort; sequence numbers establish instrumentation
order, not wall-clock timestamps or per-session attribution.

Outputs under `dist/diagnostic-<id>/` include the portable ZIP and SHA-256,
`build-info.json`, the exact `diagnostic.patch`, and `symbol-self-test.log`.
The manifest records the compiler, source SHA, patch SHA-256, lockfile SHA-256,
and packaged file hashes. Send the ZIP to the reporter, who should extract it
into a fresh writable directory, retain all PDB/ConPTY/helper files, and return
new `data/crashes/panic-*.log`, corresponding `data/logs/*.jsonl`, the build
manifest and reproduction steps. Panic reports are not part of the ordinary
diagnostic export. If clean settings do not reproduce, compare font/display
settings through the UI. Do not copy an installed database or keys into this
portable build, and do not request the entire `data` directory.

Validation:

```powershell
python -m unittest scripts.tests.test_package_diagnostic -v
```

## Release version

Linux packages stage the original 32/64/128/256/512 pixel icons with 0644
permissions and traversable 0755 directories, independent of checkout modes or
the builder's umask. Debian packages use `dpkg-deb --root-owner-group`; their
`postinst configure` repairs only the installed package's regular icon files.
`StartupWMClass` matches the X11 class (`NyaTerm` or `NyaTerm Preview`), while
Wayland retains the lowercase desktop ID. See the separate
[focal compatibility builder](../compat/linux-focal/README.md) for glibc 2.31 and
private software OpenGL artifacts.

Use Python 3.11 or newer to preview and apply a release version from the repository root:

```sh
python scripts/release/bump_version.py 2.0.0-preview.5 --dry-run
python scripts/release/bump_version.py 2.0.0-preview.5
git diff -- Cargo.toml Cargo.lock

# Update and commit the release version in one step:
python scripts/release/bump_version.py 2.0.0-preview.5 --commit

# Preview both the edits and the commit message:
python scripts/release/bump_version.py 2.0.0-preview.5 --commit --dry-run
```

Stable versions such as `2.0.0` and a leading `v` are also accepted. The script
validates SemVer and both files before writing. It preserves comments and line
endings and works without invoking Cargo, accessing the network, or updating
dependency resolutions. Repeating the same version is a no-op.

`--commit` creates `chore(release): bump version to <version>` containing only
`Cargo.toml` and `Cargo.lock`. Unrelated staged and unstaged changes are preserved.
Both version files must be tracked and clean before running this option, so
existing manifest or dependency edits cannot accidentally enter the release
commit. A branch, valid Git identity, and no conflicts or unfinished Git
operations are required. These checks run before editing files. If a commit
hook or Git commit fails, the version edits remain for review and manual commit.
An unchanged version creates no commit.

The script updates `[workspace.package].version` in the root `Cargo.toml` and the
local packages in `Cargo.lock` whose manifests use `version.workspace = true`.
Those member manifests need no edits. Application version strings use
`CARGO_PKG_VERSION`; native packaging reads the workspace version and generates
platform version metadata and release manifests automatically.

Windows application and installer numeric versions use four 16-bit components:
`major.minor.patch.revision`. The revision is the final prerelease identifier if
it is numeric, otherwise zero: `2.0.0-preview.9` becomes `2.0.0.9`, while `2.0.0`
and `2.0.0-beta` become `2.0.0.0`. Build metadata is ignored for numeric versions.
Components above 65535 fail the Windows build or packaging rather than truncate.
The application's product version retains the full Cargo SemVer string.

Other version values have separate meanings and remain unchanged:

- `nyaterm-otp`, `nyaterm-plugin-api`, and plugin guest packages have independent
  package versions.
- Plugin `host_version` constraints record the minimum compatible host release;
  example manifests, documentation, and compatibility fixtures retain that floor.
- The docs site's `package.json` and the pinned ConPTY package have independent
  versions.

Commit the version changes before creating the matching `v<version>` release
tag. The release workflow requires the tag/input version to match the Cargo
workspace version. The script can create a local commit with `--commit`; tags,
pushes, and release publishing remain separate steps.

## Signed rehearsal and GPUI cutover

See [GPUI_CUTOVER.md](GPUI_CUTOVER.md) for frozen sources, migration acceptance,
PowerShell commands, release gates and distribution recovery.

`Release` accepts `verify_release` (default `false`) in both dispatch and reusable
workflow calls. Set it to `true` with `upload_release=false` to build all targets,
verify all six native targets and the glibc 2.31 tar.gz/deb variant, sign updater
payloads, and generate/verify the manifests without publishing. The `release-candidate` Actions artifact retains
packages, manifests, hashes, release notes and per-target source records for 30
days. This is distinct from OS code signing/notarization.

Release does not run the Rust test matrix. Rust CI remains independent from
packaging. macOS x64 builds
run on the Apple Silicon `macos-15` runner by default, cross-compile the Intel
target, and perform a Rosetta smoke test on the packaged bundle. Set
`macos_x64_runner=intel` for an Intel-runner recovery. The native package
workflow also accepts `cargo_timings` for an optional Cargo timing artifact.

### Experimental macOS packages built on Linux

The independent `macOS packages on Linux (experimental)` workflow
(`.github/workflows/macos-linux.yml`) builds `aarch64-apple-darwin` and
`x86_64-apple-darwin` on Ubuntu 24.04. It runs when its workflow or cross-package
adapter changes, or manually with `architecture=both`, `arm64`, or `x64`.

It uses a revision-pinned `owngoal-dev/xcodebuild-linux-action-arm64` toolchain
and Apple's SDK. The pinned gpui-kit already enables GPUI's `runtime_shaders`:
the build embeds stitched Metal source, which compiles on the user's Mac at
runtime. No Apple Metal compiler or precompiled shader download is needed on
Linux. The deployment target remains macOS 12.0. Linux host linker flags are
removed for the cross-build so the Darwin linker wrapper handles native
dependencies.

`package_macos_cross.py` builds the application and MCP and stages the same
stable/preview bundle, icon, URL/document associations and license resources as
the native packager. The external packaging action signs the bundle ad hoc and
produces DMG and tar.gz packages on Linux. The workflow checks both executables'
architectures, signature structures and direct linkage, validates the archive
with NyaTerm's package checker and Rust updater, and uploads
`NyaTerm-macos-<arch>-linux-cross` artifacts with canonical filenames and
`SHA256SUMS` for 14 days.

These packages have no notarization or macOS GUI/runtime verification. The
workflow does not publish releases, update manifests, or distribution channels;
the existing native macOS release jobs and Rosetta validation remain the release
path.

`source_ref` is resolved once to a full SHA. Reusing `source_run_id` requires a
completed run of this repository's Release workflow and complete v2
source/version/target/variant/compiler/lockfile/build-configuration records and
package hashes. Recovery automatically selects one of two paths:

- An existing signed `release-candidate` is verified and reused byte for byte,
  without resigning or regenerating manifests. An expired or ambiguous candidate
  fails recovery rather than falling back to raw packages.
- If no candidate exists, all seven `NyaTerm-*` and seven `provenance-*` artifacts
  must be present, unexpired and carry GitHub SHA256 digests. The source Preflight
  and all six Rust test jobs must have succeeded. Package jobs may have been
  cancelled after uploading their artifacts. Recovery strictly verifies each
  downloaded archive digest, then the original provenance and package inventory,
  before signing updater payloads and generating a new candidate. It skips Rust
  tests and compilation in the new run.

Incomplete raw inventories must rebuild the missing packages in the original
run before recovery. Supported v1 records remain
readable with `release_provenance.py verify --legacy`, but cannot authorize a
new publication. Reuse is
allowed for signed rehearsals as well as publication; build-only mode does not
accept it. A recovery dispatch can use an updated workflow on `main` while
`source_ref` remains the full original source SHA. The standalone recovery helper
is loaded from the workflow revision into `RUNNER_TEMP`; the frozen checkout and
its build-configuration identity remain unchanged.

Release notes use `scripts/release/notes/<version>.md` when present, otherwise a
local Git history summary. The 2.0.0 notes include the required manual portable
and MSI migration instructions. Check in version-specific notes before the
candidate is frozen.

## macOS update recovery after native component separation

The v2.0.9 and v2.1.0 macOS updaters still require bundled RDP/VNC helpers,
although these versions package native helpers as independently installed
components. They reject a valid base application with
`update bundle is missing an application helper`, displayed as a download
failure. Retrying cannot repair the installed updater. Affected users must quit
NyaTerm and manually replace the application using the matching architecture's
DMG from Releases, retaining the same stable/preview identity and existing user
data. Include this manual upgrade requirement in the next release notes.

The corrected updater and packager share
`crates/nyaterm-core/src/packaging/macos-bundle.json`. Only the main executable
and MCP are required; missing required binaries produce a package error with
the missing path. Release and snapshot jobs validate their actual `.app.tar.gz`
through the Rust bundle validator before upload. To repeat this check locally:

```sh
NYATERM_TEST_MACOS_ARCHIVE="$PWD/dist/NyaTerm_2.1.0_macos_arm64.app.tar.gz" \
  cargo test -p nyaterm-updater --lib --locked macos_release_archive_validation -- --ignored
```

The test extracts into an isolated temporary directory and does not execute
the packaged binaries. Use a package with the same stable/preview identity as
the source version; verify application replacement and restart on macOS too.
The shared contract prevents same-release packaging drift; changing required
files still needs compatibility checks against already released updaters.

## Windows portable update recovery (#1089)

The v2.0.0 portable updater rejects the ConPTY files in normal release ZIPs.
Updating the published ZIP cannot repair that already installed updater.
For affected users, close NyaTerm and back up the entire `data/` directory, then
download the matching architecture's portable ZIP and replace the complete
program file set, including helpers and `conpty/`. Preserve the existing `data/`
directory; do not replace it with the ZIP's empty data directory.

Portable packaging and update validation share
`crates/nyaterm-core/src/packaging/windows-portable.json`. Change this contract
when adding a packaged component. Release and snapshot jobs test their actual
ZIPs through the Rust extraction and replacement code before uploading them.
To repeat this check locally in PowerShell:

```powershell
$env:NYATERM_TEST_PORTABLE_ARCHIVE = (Resolve-Path 'dist/NyaTerm_2.0.1_windows_x64_portable.zip').Path
$env:NYATERM_TEST_PORTABLE_ARCH = 'x86_64' # 'aarch64' for the ARM64 ZIP
cargo test -p nyaterm-updater --lib --locked portable_release_archive_round_trip -- --ignored
```

The test operates on isolated temporary directories and does not run the ZIP's
executables. Before release, also verify helper launch, file-lock recovery and
application restart on Windows 10 and Windows 11. If rollback fails, retain the
reported `portable-backup` directory for recovery; it must not be automatically
cleaned or followed by an automatic application restart. Include
[the prepared upgrade notice](notes/portable-update-recovery.md) in the next
version's release notes.

## CI and publication topology

Rust and Docs select jobs for PRs, branch pushes and Merge Queue revisions.
Manual runs and the Sunday 03:00 Asia/Shanghai schedule (`0 19 * * 6` UTC) run
full regular CI. `Rust gate` and `Docs gate` always report. Rust changes retain
Linux x64, macOS arm64 and Windows x64 tests. Rust 1.100.1 is pinned in the root
`rust-toolchain.toml`; frozen diagnostic builds keep their requested compiler.

Rust CI and snapshots call the same `rust-tests.yml` workflow at a frozen full
source SHA. Snapshots, manual dispatches, the weekly schedule and PRs carrying
`run-full-tests` run the `full` tier: six jobs
covering desktop/rest separately on Linux, macOS and Windows. Ordinary PRs,
branch pushes and Merge Queue checks select the `fast` tier, which runs full
`rest` + `desktop` on Linux while exercising the OS-sensitive `platform` crate
suite (and native shell/WKWebView/resource probes) on macOS and Windows without
spinning up separate Windows/macOS desktop runners. Release packaging is
independent from this test matrix and performs its own package, updater and
provenance validation gates.
Linux tests use Ubuntu 22.04. Pull requests stay on hosted x64 runners; version
tags and self-hosted rehearsals run rest tests on `nyaterm-x64` and desktop tests
natively on `nyaterm-arm64`, allowing both suites to run on separate machines.
Each test job allows 90 minutes, with separate caches and reports per matrix label.

`python scripts/ci/test_rust.py --suite full` is the local and CI test entry point.
`desktop` and `rest` select the disjoint full-coverage stages; `platform` selects
the non-GPUI OS-sensitive crate subset for fast Windows/macOS runs. Install
cargo-nextest 0.9.152 first. The script sets the CI compilation flags (no dev/test
debug info or incremental builds) and a 16 MiB test stack. Pure in-memory crates
run inside Cargo's single-process test binaries (`rest-fast`), while stateful,
UI, network and subprocess crates run under nextest (`desktop`, `rest`, `platform`).
Process lifecycle fixtures have an additional single-test group. There are no
automatic failure retries. Ordinary tests have a five-minute deadline; encrypted
sync and store tests allow fifteen minutes. Application custom harnesses and all
doctests remain on Cargo, and ACP fixtures retain their explicit test-support feature.
Run as an ordinary user so permission tests exercise the actual OS restrictions.
Do not rebuild into the same target directory while tests are executing.

Test logs, JUnit and stage summaries live under `artifacts/rust-tests/` and
`artifacts/nextest/`; CI uploads them on success or failure for 14 days. Reports
record the source SHA, tool versions, test counts, exit status and durations.
Compilation/discovery failures and unexpectedly empty test suites fail the job.
Existing Windows native shell/resource, SSH lifecycle and tmux jobs remain gates.

For a rehearsal matching the release Linux machines, dispatch `Release` from the
reviewed candidate revision with `source_ref` set to that same full SHA,
`verify_release=true`, `upload_release=false`, and `self_hosted_linux=true`.
The runner choice covers preflight, native packages and focal packages.
A tag still automatically builds, verifies and publishes; rehearsals do not move
tags, alter the existing draft or publish downstream channels. After a rehearsal
passes, the existing `source_run_id` flow can publish the identical signed bytes.

`python scripts/ci/test_scripts.py` discovers script tests. Real Cargo/WiX
integration classes are excluded from this common suite and run explicitly on
Windows using `--suite windows-resources`, `--suite windows-msi` and
`--suite diagnostic`. Selected native suites fail on missing tools, and every
suite records its run/skip/failure counts in Job Summary.

Release and Main Snapshot call the same native packaging workflow. Release also
calls Linux glibc 2.31, whose ABI audit, helper lifecycle and CPU fallback smoke
must pass. All compatibility packages and their sidecars enter `SHA256SUMS` and
versioned GitHub/R2 assets. Existing `latest.json` and `downloads.json` platform
keys are unchanged; compatibility users continue to upgrade manually.

Publication first validates the candidate, stages matching GitHub assets and
conditionally creates immutable R2 version assets. Existing bytes must match;
changed bytes require a new version. Stable and preview promotion jobs have
separate non-cancelling locks. Within the lock, both old manifests (including
recorded absence) are backed up before any writes. SemVer downgrades and
same-version/different-byte changes are refused. Origin and public manifests
are verified before making the GitHub release public. GitHub and R2 do not
provide a shared atomic transaction; the journal records completed stages.
GitHub concurrency does not guarantee FIFO and can replace a pending job; rerun
an affected candidate explicitly. The version guard still prevents regression.

A successful run uploads `published-release/release-receipt.json` with schema,
tag, frozen source SHA, channel, run ID and `SHA256SUMS` digest. Homebrew, AUR, Nix
and Gitee use the shared resolver and verify the actual published release. During
migration the resolver also accepts the old `published-release-tag` artifact.
Signing rehearsals and build-only runs have no publication receipt and cannot
start distribution. Homebrew/AUR/Nix accept stable versions; Gitee also accepts
previews. Each channel retains its manual retry input; no package rebuild is
needed when just one distributor fails. Gitee's `upload_small_assets=false`
remains false on manual runs.

`Publish Nix update` dispatches `update.yml` on `nyakang/nix-nyaterm`'s `main`
branch after a stable publication. Configure the source repository secret
`NIX_UPDATE_TOKEN` with a fine-grained token granting **Actions: write** on
`nyakang/nix-nyaterm`; the source repository's `GITHUB_TOKEN` cannot dispatch
workflows in another repository. For retries, run `Publish Nix update` manually
with the published version. The downstream updater selects the latest stable
release in its supported major line, builds both Linux architectures and opens
or refreshes an update PR. Follow that workflow for build results; dispatch
success means the update was requested, and the PR still needs review and merge.
Its weekly schedule remains a fallback.

## Channel interruption and recovery

Prefer **Re-run failed jobs** on the original Release run. A partial channel
write can resume with the same verified candidate; a published GitHub release
can finish a failed receipt upload without changing its bytes. For a new
publication run, use `source_run_id` from a complete signed rehearsal or an
interrupted publication, and the same frozen `source_ref`. If interruption
occurred before candidate creation, the raw recovery requirements above apply.
The source run must have completed; its overall conclusion may be failed or
cancelled. Keep repository build variables unchanged; build configuration
identity is checked during reuse. Keep the existing tag and draft release.

For example, after the recovery workflow changes reach `main`:

```sh
gh workflow run release.yml --ref main \
  -f version=2.1.0 -f upload_release=true \
  -f source_run_id=47499437141 \
  -f source_ref=13013b0b79ca88e1030e358f30e0b0e0994f6460
```

Use `upload_release=false` and `verify_release=true` to validate and sign without
publishing. Do not omit `source_ref` after updating `main`: it must still match
the original package provenance and, for publication, the existing version tag.

The `channel-preimage-<attempt>` artifact is saved before writes, and
`channel-recovery-<attempt>` records progress even on failure (90-day retention).
To restore a failed channel, first stop competing publishing runs. Download the
chosen artifact into a fresh recovery directory, configure the same existing
R2 credentials used by CI, and run from the matching source checkout:

```sh
python scripts/release/release_channel.py restore --version 2.0.2 --recovery /path/to/channel-recovery
```

Restore checks every backup before writing, preserves original absence, refuses
to overwrite a newer channel, and verifies both origin bytes and public
responses. It does not delete immutable versioned packages or change installed
applications. GitHub Latest/publication state and downstream package-manager
metadata must be recovered separately following the existing cutover runbook.

## Fixed Snapshot recovery

Main Snapshot remains manual, globally serialized and not automatically
cancelled. Before overwriting any fixed-name asset, the workflow saves the old
release metadata, tag object and all assets in `snapshot-preimage-<attempt>`.
It uploads and reads back every new asset before changing the tag/notes, then
removes obsolete assets. Fixed attachment replacement is not atomic; partial
uploads retain the old tag and can be restored. A first-ever snapshot is created
as a draft until uploads pass. Recovery artifacts are retained for seven days.

After stopping competing Snapshot runs, download the matching preimage or
recovery artifact into a fresh directory and use an existing repository token
with the same release permissions as the workflow:

```sh
python scripts/release/snapshot_release.py restore --recovery /path/to/snapshot-recovery
```

Restore verifies backup hashes and refuses a tag moved by a later snapshot. It
restores old attachments, metadata and the exact previous tag object, or removes
only the initial snapshot created by the interrupted first run. The progress
journal is retained as `snapshot-recovery-<attempt>` even when publication fails.
