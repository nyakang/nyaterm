# Rust CI caches

`setup-rust` keeps Cargo registry/git dependencies and build output warm without
changing which runners execute a workflow.

* Hosted runners restore `Swatinem/rust-cache`. Its automatic keys include the
  OS, architecture, compiler, Rust environment, manifests and lockfiles; callers
  provide a purpose/target/tier discriminator through `cache-key`.
* `cache-targets` defaults to `true`. Set it to `false` on a caller to retain
  registry/git caching while evaluating sccache without a second target archive.
  Cache archive errors are nonfatal; Cargo can rebuild missing artifacts.
* `sccache: 'true'` enables the GitHub Actions backend on hosted runners. No cloud
  credentials are needed. Setup failures leave Cargo using rustc directly, and
  server I/O errors fall back to compilation. Successful setup normalizes source
  paths using `SCCACHE_BASEDIRS`. Native tests, lint, release preflight and native
  packaging opt in; the wasm SDK retains its separate cache configuration.
* `save-cache: auto` uploads Cargo archives only from the three trunk branches
  declared in the Rust workflow. PRs restore available branch/base caches.
  `always` supports release/tag jobs; `never` disables Cargo archive uploads.
  This setting does not control sccache's per-compilation entries, which follow
  GitHub Actions cache branch access rules.

Self-hosted release/manual jobs skip hosted cache restore/upload and sccache.
Their target path remains:

```text
~/.cache/nyaterm-ci/<repository>/runner-<runner>/<OS>-<arch>/build-<scope>-<targets>/target
```

Each runner has its own scope. Below 80 GiB the target is retained; 80--100 GiB
is reported as a monitoring band; above 100 GiB, `cargo clean --workspace` removes
workspace artifacts from that scope while preserving dependencies and all other
runner caches. This is a workspace cleanup trigger, not a hard disk usage cap:
dependency artifacts alone may exceed the threshold. Symlinked cache paths and
invalid repository identities are rejected before cleanup.

After setup, Step Summary contains exact-hit status, restore status, the caller's
key input and registry/git/target sizes. The upstream action logs the complete
key with automatic hashes; it only exposes `cache-hit` as an output, so the
summary does not claim the input is the complete key. The opt-in jobs use
`report-rust-cache` at the end, including on failure, to append final sizes,
elapsed time since cache setup, and numeric sccache counts and hit rate. That
elapsed time includes tests and other steps; compilation timings remain in Cargo
logs and test timings in nextest/test reports. Diagnostic failures are nonfatal.

## Checking the benefit

Compare three runs on the same runner image, Rust version, target, test tier and
cache scope: a cold cache, an unchanged warm cache, then a small workspace-crate
edit. Use a trusted trunk run to populate `save-cache: auto` archives; rerunning
the same source in a PR alone does not populate those archives. Do not delete
repository-wide caches to create a cold baseline. Use a temporary unique
`cache-key` on a benchmark branch for a cold Cargo archive, accounting for any
independently warm sccache entries.

Check archive restore/save time, Cargo compilation time, sccache cacheable
requests/hits/misses, and total job time separately. A warm target may avoid
rustc entirely and show zero sccache requests. A high sccache hit rate excludes
non-cacheable work such as linking test executables; it is not the percentage of
the whole build avoided. Test execution is not cached.

Monitor the repository's Actions cache usage alongside timings. If target
archives plus sccache cause repeated eviction near the configured repository
quota, compare `cache-targets: 'false'` on the affected job before expanding
cache scopes or adding a backend. Misses and evictions should result in builds,
not skipped tests.
