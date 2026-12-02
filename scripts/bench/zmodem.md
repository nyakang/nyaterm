# ZMODEM performance validation

## Changes

- Reliable transports send up to 8192 standard 1 KiB subpackets between ACK
  waits, up from 1024. Serial policy and peer-advertised bounded buffers retain
  their existing pacing. Runtime turns remain at most 64 KiB of wire output and
  the writer queue remains bounded at 8 MiB.
- Cancellation detection uses `memmem` and updates split-sequence state from
  the consumed suffix, removing a second full scan of downloaded data. ACK
  diagnostics also use a bulk search. Unconsumed bytes, including shell output
  following ZFIN, do not change cancellation state.
- Downloads answer the initiating ZRQINIT once instead of also sending the
  decoder's unsolicited initial ZRINIT. Retries still receive replies. This
  avoids lrzsz repeating file offers, including empty files.
- Raw TCP now preserves consecutive `0xff` bytes. Previously it applied
  Telnet IAC unescaping, corrupting real sz output and causing CRC retries.
  Telnet sessions continue to use their stateful Telnet decoder.

No persistence format or forked dependency revision changes. `memchr` was
already present in the lockfile and is now a direct transport dependency.

## Measurements (2026-12-02)

Linux x86_64, kernel 7.0.0-38-generic, glibc 2.43, Rust 1.99.1,
GNU lrzsz 0.12.21rc. Release profile: opt-level 3, thin LTO, one codegen unit.
Baseline production code: `c3ce1113dfe5cf324812d5ddb25d3ca1ac573c90`, with
the real-peer benchmark harness added before building the baseline executable.

Each case transfers 64 MiB of deterministic binary data. Values below are
medians of five runs; baseline/optimized order alternates between repetitions.
Every successful run compares the complete received file and emits its SHA-256.
All 55 measured transfers matched. Individual samples are in
[`zmodem_results.csv`](zmodem_results.csv).

| Case | Baseline MiB/s | Optimized MiB/s | Change |
| --- | ---: | ---: | ---: |
| Runtime TCP upload to real rz | 64.75 | 70.81 | +9.4% |
| Same upload, receiver replies delayed 50 ms | 14.31 | 41.70 | +191.5% (2.91x) |
| Runtime TCP upload to internal peer | 44.29 | 54.18 | +22.3% |
| Runtime TCP download from internal peer | 32.42 | 37.30 | +15.0% |
| Protocol/file I/O, both fixed at 1024 subpackets | 33.93 | 37.42 | +10.3% |
| Runtime TCP download from real sz | Failed CRC/retry loop | 26.05 | Correctness fix; no speed ratio |

Real-rz upload ACK-wait markers fell from 65 to 9 per 64 MiB transfer. The
counter includes the file metadata terminator as well as data-frame waits.

These are localhost measurements on a shared runner, with temporary files and
warm page-cache effects. Modest throughput differences are sensitive to host
load. `--reply-delay-ms` delays each upload receiver response delivery; it does
not emulate a full network path. Neither SSH encryption nor remote PTY overhead
is included, and no Windows/macOS throughput is claimed.

## Reproduce

Install `rz` and `sz` for the optional Unix real-peer cases, then run:

```sh
cargo build --release -p nyaterm-transport --example zmodem_bench
target/release/examples/zmodem_bench --layer runtime --peer lrzsz --bytes 67108864
target/release/examples/zmodem_bench --layer runtime --peer lrzsz --bytes 67108864 --reply-delay-ms 50
target/release/examples/zmodem_bench --layer runtime --peer lrzsz --bytes 67108864 --direction download
target/release/examples/zmodem_bench --bytes 67108864 --window 1024 --rtt-ms 0
```

Use `--window 1024` versus `--window 8192` on the same executable to isolate
window sizing. `--rtt-ms` only affects the protocol layer's simulated projection;
use `--reply-delay-ms` for real delayed upload responses. Real-sz ACK-wait counts
are reported as null because the external sender does not expose that metric.

The broader matrix also covers bounded receivers and slow internal peers:

```sh
python3 scripts/bench/zmodem_matrix.py --release --lrzsz --bytes 67108864 --repeats 5 --output target/zmodem-results.jsonl
```

## Validation

- `cargo test -p nyaterm-transport --lib`: 636 passed, 15 ignored.
- Both real rz/sz batch tests passed in ten consecutive additional runs,
  covering empty files, binary payloads larger than the 8 MiB window and a
  subsequent file.
- Regression coverage includes fragmented cancellation and initialization,
  handshake retries, bounded-peer pacing, corrupted-data retransmission,
  full-queue cancellation, shell suffix preservation and Raw TCP binary bytes.
- Upload and download also completed against an internal peer limited to
  4096 KiB/s, with matching 16 MiB payloads and writer queue peaks below 8 MiB.
- `cargo check --workspace`, `cargo clippy --workspace --all-targets` and
  `cargo fmt --all -- --check` passed (existing unrelated warnings remain).
- `cargo test --workspace` stopped at the unrelated stack overflow in
  `nyaterm-ai-gpui::tool_call::tests::tool_call_title_joins_the_kind_and_target`.
  The complete transport test suite was run separately and passed.
