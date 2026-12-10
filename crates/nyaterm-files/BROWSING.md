# Progressive remote directory browsing

The desktop browser uses `FileBrowserService::browse_directory` for remote
listings. Transfers, recursive deletion, and other operations that require a
complete listing retain the existing `list_dir_path` contract.

## Ownership and delivery

`nyaterm-files` owns protocol work and emits `BrowseEvent` values. Entries arrive
before symlink target checks and owner/group name lookups. `Complete` means that
enumeration and symlink checks have finished; optional identity enrichment follows.
Raw SFTP filename bytes remain in path tokens and operation identities.

Desktop's `DirectoryBrowser` shares requests among the sidebar, file-manager panes,
path menus, and tree. It owns immutable snapshots, cancellation, read admission,
and a bounded directory cache. The first batch is delivered immediately; later
batches coalesce at 100 ms intervals, with completion and identity events flushing
the latest snapshot. Large filter/sort and tree projections run in the background.
Late results cannot replace a newer navigation, search, or authorization context.

Revisiting a cached directory displays its complete snapshot immediately while a
fresh request runs. Fresh data replaces the snapshot rather than merging with it,
so removed entries disappear. Errors preserve the displayed cache or partial
listing with an error indication. Partial listings and unresolved symlinks never
enter the complete cache. Refreshes, mutations, disconnects, and privilege changes
invalidate the corresponding context. These caches are memory-only.

## Bounds

- SFTP READDIR pipeline: 8 by default, using the existing configured pipeline depth
  when supplied, clamped to 1–16. Compatibility mode uses 1.
- Directory read admission: 4 globally, 2 per endpoint, 1 in compatibility mode.
  Foreground requests precede waiting tree requests; running operations are not
  preempted. Tree expansion has at most 2 outstanding requests.
- Browse channels: 2 per service, exclusively leased and reused after success;
  idle channels expire after 30 seconds. Cancelled/failed leases are discarded.
- Symlink checks: at most 16 concurrently, 1 in compatibility mode. Opening an
  unresolved symlink is deferred until its target classification is available.
- Identity caches: separate owner/group caches per service, at most 4096 entries
  each; positive results live for 300 seconds and negative results for 30 seconds.
  Queries contain at most 128 IDs and collect at most 1 MiB of output. Enrichment
  has a 10-second overall deadline and falls back to numeric IDs.
- Directory cache: at most 128 directories globally, 32 per endpoint, and 64 MiB
  of estimated entry storage. Oversized directories remain browsable but are not
  retained in this cache.
- Background projections: used for listings with at least 2000 entries, with one
  pending projection per list/tree and replacement by the newest input; selection
  restoration waits for the matching projection, and scrolling retains the top
  visible entry where possible.

## Protocol benchmark

The pinned `nyakang/russh-sftp` revision is
`3ed2a36c5e501e2c9bb3107cb1d25a24528e735a`. Its `NYATERM.md` records the cursor
implementation, cleanup/reply-order tests, and full synthetic latency matrix.
Reproduce it in the fork with:

```sh
cargo test --lib directory_latency_matrix -- --ignored --nocapture
```

Selected Linux debug-build measurements (512 entries per NAME packet, pipeline
8, injected 100 ms per request):

| Entries | Serial completion | Pipeline first batch | Pipeline completion |
| ---: | ---: | ---: | ---: |
| 10,000 | 2340 ms | 158 ms | 553 ms |
| 100,000 | 22206 ms | 161 ms | 3302 ms |

These measure the protocol cursor against a synthetic peer, not application paint
latency or WindTerm performance. Issue #1510 concerns Windows; actual Windows
browsing, scroll/input responsiveness, and a comparable real-server benchmark
still require verification on Windows.
