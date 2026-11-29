# Issue 1387: openEuler SSH-2.0 GM profile

NyaTerm supports the openEuler profile `sm2-sm3` / `sm2` / `sm4-ctr` /
`hmac-sm3`. In the SSH algorithm editor, choose **Apply GM preset (openEuler)**.
It populates the existing Custom lists. Compatible and Secure preferences keep
their existing algorithms; no settings, credential, backup or known-host schema
changes are needed. Existing Custom configurations can also select these names.

The application uses pure Rust crypto. SM2 keys support unencrypted and encrypted
**OpenSSH** private containers, public-key copying and ordinary known-host checks.
Explicit SM4-CBC selection and SM2 PKCS#8 PEM/DER import are covered by the
[extension acceptance tests](extensions/README.md). The openEuler preset remains
SM4-CTR. SM2 certificates, `ecgm-*`, CSSH, external agents and other Kylin/UOS
vendor profiles are not guaranteed by these tests.

## Reproduce

On Linux with Docker, Python 3 and the application's Rust build dependencies:

```sh
python3 scripts/test/ssh-gm/run.py
```

The runner binds both ports to random host **127.0.0.1** ports, uses generated
keys and a random fixture password, and removes its container in `finally`.
No host credentials are mounted. Logs include only disposable public handshake
fields and test diagnostics; private keys/passwords are never written to the
report directory. `--output PATH` changes the default `target/ssh-gm-validation`.
`--container NAME` reuses a prepared, labelled fixture and leaves its lifecycle
to the caller; it removes `/lab/password` on exit. `--cargo-config PATH` is an
optional development override; normal validation uses Cargo's pinned Git sources.

The fixture uses:

- Official image `openeuler/openeuler:24.03-lts@sha256:ace677f48c79ae6bc17046cb8c2940b38f7050afc752c8463e1553b9e7b60974`.
- OpenSSH packages `9.3p2-11.oe2403` (observed OpenSSL `3.0.12-47.oe2403`).
- Source RPM `openssh-9.3p2-11.oe2403.src.rpm`, SHA-256
  `1a92f9576e291e27a1ab1b81d755fd356bfd22d0e2a5466bd01bb5d31a5a1fba`.

The image/OpenSSH/source RPM are pinned; the complete build dependency RPM closure
is not. The runner records installed package versions and verifies the source
RPM digest. Package repositories must remain available.

## Server rekey defect

The **original** distribution sshd authenticates and transfers data, but fails
rekey with `unknown kex type 10`, including with its own reference client. The
runner first reproduces and records this as `known_server_defect`. Other failures
remain errors. It then builds an isolated sshd from the pinned source RPM and
adds exactly this missing callback alongside ECDH in `monitor.c`:

```c
kex->kex[KEX_SM2_SM3] = kex_gen_server;
```

Only the fixture's listener switches to this binary; packaged files are not
replaced. The fixed listener forces `RekeyLimit 16K`. The runner requires a
successful reference rekey and exercises NyaTerm bulk traffic without disabling
rekey. Production peers with this defect require a server-side fix; a successful
short login alone does not establish long-session compatibility.

## Acceptance checks

- Reference client: standard rekey; original GM password/SM2 authentication;
  original rekey defect; fixed GM rekey; binary SFTP round trip.
- NyaTerm: unchanged Compatible/Secure ordinary login and rejection of GM-only
  negotiation; explicit Custom GM password/plain/encrypted SM2 authentication;
  wrong password/host-key rejection; 1 MiB exec across server rekey.
- NyaTerm terminal: PTY input/output and shared exec connection across rekey,
  with successful command execution afterwards.
- NyaTerm SFTP: file-manager operations on ordinary and GM peers, including
  Unicode/name collisions, create/read/write/rename, and byte-exact 1 MiB
  upload/download crossing the GM server's rekey threshold.
- Independent KAP vector: `kap_reference.c` invokes openEuler's `kexsm2.c` for
  public test scalars client=1, server=2. Both roles must produce
  `41a59fc645a0db17e18c212b4543c1991ba2b2fbb49f7e850c7d9726688c4c1c`.

The fork tests additionally cover invalid points/scalars/mpints/DER, signature
identity/message mismatch, encrypted container corruption, SM4 standard vectors
and chunking, OpenSSL differential HMAC/tampering, and two shared channels across
three explicit client rekeys. Application regressions cover preset state,
existing Custom serialization, public copy, fingerprints and known-host changes.
RustCrypto sm2 0.14.0 documents that its curve arithmetic has not been
independently audited and generated assembly has not been thoroughly assessed
for constant-time execution. These interoperability and negative tests do not
replace a cryptographic audit or establish commercial-cryptography certification.
Validation is Linux x86_64; Windows/macOS and interactive GUI appearance require
verification on those platforms.

## Wire profile and sources

The peer identifies as `SSH-2.0-OpenSSH_9.3` and uses exchange messages 30/31.
The key blob is `string "sm2" || string "sm2" || string (04 || X || Y)` and
signatures are `string "sm2" || string DER(SEQUENCE(INTEGER r, INTEGER s))`.
The second key string is the curve name. Only uncompressed 65-byte valid points
are accepted.

This uses **SM2KAP**, not ECDH: each exchange key occupies both static and
ephemeral positions, with binary KAP identity `01 02 03 04 05 06 07 08` repeated
twice. SM2 signing uses the distinct ASCII identity `1234567812345678`. The
32-byte KAP output is encoded as an SSH mpint; exchange hashing and SSH key
derivation use SM3. `capture_proxy.py` records only public pre-NEWKEYS messages;
the independent C vector verifies the calculation hidden by the handshake.

Distribution patch:
<https://gitee.com/src-openeuler/openssh/blob/openEuler-24.03-LTS/feature-add-SMx-support.patch>
(SHA-256 `1180dcf5f86d63d73a00c9fe6f0e3f4298676b010e2ce55178f019c257a8ab3d`,
embedded commit `d2e28809c673f914b49147ca3fa31e08b9e885d7`).

Forks, both on `nyaterm` with rationale/tests in `NYATERM.md`:

- <https://github.com/nyakang/ssh-key/commit/247bb1c34740be552e98482c9eb33c7191718125>
- <https://github.com/nyakang/russh/commit/3d43008f171f95eab98942800be1b2e62569cd2e>

The application pins the production russh implementation above. Additional
malformed-exchange parser regressions are on the same branch in
[`434a8c4`](https://github.com/nyakang/russh/commit/434a8c48795c298d620eb99d5bc2a7ff08b3716e);
that follow-up changes tests/documentation only.

## Validation recorded on 2026-11-29

Linux x86_64, Rust 1.99.1. A fresh container run using the pinned Git dependencies
passed all reference/client transport and ordinary/GM SFTP checks. The original
server rekey defect was reproduced; the fixed reference transfer received 11
NEWKEYS messages. The complete fixed-server log recorded 160 received NEWKEYS
messages across the reference and NyaTerm sessions. Runtime reports are under
`target/ssh-gm-pinned/`; containers and generated private keys were removed.

`cargo check --workspace`, `cargo fmt --all -- --check`, and
`cargo clippy --workspace --all-targets` completed. The one new SFTP test style
warning was fixed and its targeted Clippy rerun passed without warnings.
The preset, Custom serialization, public-key copy, known-host and opt-in
regressions passed, as did the updated algorithm-list visual scrolling test.

Workspace tests use the same `RUST_MIN_STACK=16777216` as CI. The full run is not
reported as an all-green result: the existing local-session
`failure_page_enter_retries_an_existing_session` also fails in a pre-change
November 28 test binary. The Android zero-budget cleanup test encountered a
connection reset but passed alone; the existing read-only file test passes as
an ordinary user and fails when run as root. An initial Codex fixture `Text file
busy` failure also passed on retry. The previous MAC-list assumption that its
catalog fits the viewport was updated for the new HMAC-SM3 entry and passed its
focused rerun.

The completed CI-configured workspace run reported **8,368 passed, 4 failed,
101 ignored** across unit, integration and documentation test groups. The four
failures are the Android fixture, the old scrolling assertion, the pre-existing
failure-page test, and the root-only permission assertion described above.
The corrected scrolling test and the two environment-sensitive failures passed
their focused reruns; the failure-page regression remains outside this change.
