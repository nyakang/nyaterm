# Release size optimization

The measured release profile strips symbols, enables Thin LTO and uses one
codegen unit. The current profile subsequently added a `nyaterm-app` package
override of 16 codegen units; the measurements below do not cover that override.
Optimization level 3 and panic unwinding are retained, including the existing
`nyaterm-i18n` level-1 exception. No highlighter languages, plugin capabilities,
assets or application features were removed. Focal builds now inherit the
workspace stripping policy instead of overriding it with `debuginfo`.

## Linux measurements

These are local x86_64 Linux measurements of a frozen working-tree snapshot at
workspace version 2.0.9, based on commit `669a0563b`, with its pre-existing local
changes included. They are not measurements of an official 2.0.9 release.
Both builds used Rust 1.99.1, the same lockfile and source snapshot, ten Cargo
jobs and separate clean target directories. Sizes are logical file bytes in
MiB (1,048,576 bytes), excluding separately installed native components.

| Variant | Main executable | MCP | Installed DEB files | Compressed DEB |
| --- | ---: | ---: | ---: | ---: |
| Previous release profile | 284.40 | 14.02 | 298.51 | 60.88 |
| Previous profile, then symbol stripping | 212.12 | 6.77 | 218.97 | 53.60 |
| New release profile | 187.30 | 5.01 | 192.39 | 50.74 |

Installed files shrink by **106.12 MiB (35.55%)**. Thin LTO and one codegen unit
save a further **26.58 MiB (12.14%)** compared with symbol stripping alone.
The stripped-only variant is derived from the baseline executables using
`strip --strip-all`; `.text`, `.rodata` and `.eh_frame` were checked byte for
byte against the baseline for both executables and are identical.

The two full builds took 35m 31s and 48m 11s respectively. They ran concurrently
on a shared 24-logical-CPU host, so these wall times show the observed cost but
are not an isolated build-speed benchmark or a prediction for CI runners.
All three DEBs were built with the same packaging code and resource inventory
and passed `verify_native_package.verify_deb`. The packages use this host's
library requirements; official packages must still use the release builders.

## Terminal throughput

The existing `nyaterm-terminal` `throughput` example was built in each profile
with its `benchmark` feature. Runs were pinned to the same CPU, alternating
baseline and optimized order over five rounds. Each invocation performs a
warmup and selects the median of five samples; the table reports the median
across rounds. All cases use 10,000 history rows and 16,384-byte chunks.

| Workload | Viewport rows | Baseline MB/s | Optimized MB/s | Change |
| --- | ---: | ---: | ---: | ---: |
| Plain text | 24 | 13.806 | 14.283 | +3.46% |
| SGR color sequences | 24 | 12.107 | 12.254 | +1.21% |
| Unicode wrapping | 200 | 12.299 | 12.753 | +3.69% |
| Line rewriting | 24 | 10.545 | 10.650 | +1.00% |

No measured case regressed by more than the 5% acceptance threshold. These
shared-host measurements establish no observed regression in these parser
workloads; they do not establish a general UI speedup or input-latency result.

## Validation and reproduction

Local evidence is under `target/release-size-validation/`: the frozen source
manifest, compiler identity, build logs and timings, `sizes.json`, ELF section
inventories, `strip-equivalence.json`, benchmark samples and summaries, and
GUI smoke screenshots. Generated packages are under each variant's `dist/`.

To reproduce these historical profiles from the current manifest, first remove
the `nyaterm-app` codegen-unit override in an isolated checkout. The baseline
uses the same source with these environment overrides:

```sh
CARGO_PROFILE_RELEASE_STRIP=none \
CARGO_PROFILE_RELEASE_LTO=false \
CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 \
cargo build --release --locked --target x86_64-unknown-linux-gnu \
  -p nyaterm-app -p nyaterm-mcp --bin nyaterm --bin nyaterm-mcp
```

The optimized build uses the same command without the three overrides. Use
separate `CARGO_TARGET_DIR` directories. Build the throughput example with
`cargo build --release --locked -p nyaterm-terminal --example throughput
--features benchmark`, using the corresponding profile and target, then run
`throughput --matrix --case=plain,24,10000,16384` (or the other table cases).

Verified locally:

- Workspace check, Clippy with all targets, formatting check and Focal shell
  syntax check.
- Packaging/diagnostic regression suite: 79 tests, 77 passed and two skipped
  for unavailable platform prerequisites.
- Optimized application startup, local terminal command execution, note
  editing, autosave, reopening a saved note and Markdown/code-fence preview
  using an isolated portable directory under Xvfb with software graphics.
- All 11 scenarios in the stripped release `panic_report` integration harness,
  including caught, uncaught, background and concurrent panics. The completed
  harness was executed directly; Cargo's additional application binary rebuild
  was stopped afterwards. The original production build and measured packages
  had already completed successfully and were retained.
- Release executor and plugin-host library tests: 42 passed, including panic
  isolation, cancellation and interruption of running plugin guests.

The ordinary workspace test run hit the existing read-only-file permissions
test under root. That exact test passed when rerun as uid/gid 65534; the
full workspace rerun excluded that separately verified case and completed
successfully: 8,619 tests passed and 111 were ignored. This rerun used
`RUST_MIN_STACK=16777216` and `--test-threads=4`; it included the test that
verifies every document language has a working highlighter.

Windows, macOS, Linux ARM64 and the Focal container still require native CI
validation. In particular, retain the macOS x64 internationalization workaround
and run the Windows diagnostic PDB self-test and packaged portable updater
test. No release was published by this validation.

Ordinary packages no longer retain full symbol names. Panic messages and the
direct source location remain available; see the
[release diagnostics instructions](README.md#release-size-and-diagnostics)
for unstripped builds. A separately rebuilt diagnostic executable cannot
reliably symbolize addresses from a different release binary.
