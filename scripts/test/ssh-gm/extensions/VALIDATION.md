# SM4-CBC / SM2 PKCS#8 validation record

Validated on Linux x86_64 on 2026-11-29 against the application's production
dependency pins. The russh fork branch is `nyaterm`, revision
`34b35b8f888ac40db648248caabe4d20fad4fdef`. Its three separate commits add
opt-in CBC, SM2 PKCS#8 decoding, and plaintext PKCS#8 handling when a saved
passphrase exists. The ssh-key revision remains
`247bb1c34740be552e98482c9eb33c7191718125`.

## Acceptance results

| Check | Result |
| --- | --- |
| russh library tests and library Clippy | 252 tests passed; Clippy passed |
| OpenSSL-generated plain, AES-128/256-CBC + PBKDF2-SHA256, and AES-256-CBC + scrypt keys, each as PEM and DER | All eight stored imports, public-key copies and public-key authentications passed |
| Wrong/missing passphrase and unsupported PKCS#8 encryption | Expected typed failures passed |
| CBC reference client/server | Passed before testing NyaTerm |
| CBC bulk exec | 1 MiB with byte validation for each of the eight imported keys passed |
| Rekey | Three explicit client rekeys passed; server logged 373 received NEWKEYS messages across the live suite |
| Terminal and shared exec | Passed across rekey |
| SFTP file-manager operations | Passed with encrypted PKCS#8 authentication and password fallback disabled, including byte-exact 1 MiB upload/download |
| Existing ordinary SSH and SM4-CTR fixture regression | Passed, including SFTP |
| Storage compatibility | DER normalization, rejected replacement preserving the old key, backup/sync snapshots and `.nya` restoration passed |
| Public-key copy UI | Masking, decryption retry, success, cancellation, locking and superseded-result guards passed |

Commands and local reports (reports are generated under ignored `target/`):

```sh
python3 scripts/test/ssh-gm/extensions/run.py --output target/ssh-gm-extensions-final
python3 scripts/test/ssh-gm/extensions/run.py --offline --output target/ssh-gm-offline-final
python3 scripts/test/ssh-gm/run.py --output target/ssh-gm-regression
```

Each report directory contains `report.json` and supporting test logs. The
offline run was repeated after fixing public-key copy to accept the legacy
76-column PEM wrapping emitted by russh. Its dedicated unit test also passed.

## Workspace checks and existing failures

`cargo check --workspace`, `cargo clippy --workspace --all-targets`,
`cargo fmt --all -- --check`, Python syntax checks and `git diff --check`
passed. Clippy reported one needless borrow in the new fixture test, which
was removed and checked again. The full
`cargo test --workspace --no-fail-fast` invocation was **not all green**.
Failures were investigated individually:

- AI, connections, desktop, file-browser and host-tools GPUI groups exceeded
  the default thread stack. Retrying with `RUST_MIN_STACK=16777216`, as required
  by the parent fixture instructions, resolved the stack failures. Desktop's
  retry had 3291 passed, 2 failed and 24 ignored; the WindTerm prompt failure
  subsequently passed in isolation.
- The files permission test passed as an unprivileged user; running it as root
  bypasses the permission restriction it exercises.
- MCP and environment-cache timeout failures passed in isolation.
- This change's missing translation key and strict PEM-width failures were
  fixed; source-key validation, the public-copy unit test and the eight-format
  offline acceptance matrix passed afterward.
- Two failures remained and were independently reproduced using pre-change
  test binaries: desktop's
  `failure_page_enter_retries_an_existing_session`, and transport's
  `zmodem::lrzsz_tests::download_from_sz_preserves_binary_batches`.
  They were not changed as part of this work.

Evidence is in `target/gm-workspace-tests.log`, the `target/gm-*-retry.log`
files, `target/gm-key-copy-final-tests.log`,
`target/gm-failure-page-baseline.log`, and `target/gm-zmodem-baseline.log`.
These results do not constitute a clean full-workspace test pass.

## Compatibility boundaries

The CBC server is an experimental openEuler/OpenSSH peer extended with
OpenSSL SM4-CBC and the documented SM2 rekey fix. No unmodified vendor CBC
server was validated. Windows and macOS were not tested. SM4-encrypted PKCS#8,
PBKDF2-HMAC-SHA1 PKCS#8, SM2 certificates and other vendor wire profiles remain
outside the supported scope described in [README.md](README.md).

Compatible/Secure defaults and the openEuler CTR preset remain unchanged;
CBC requires explicit Custom selection. Credential storage and backup/sync
formats remain unchanged. Temporary public-copy passphrases are not saved.
Issue #1387 has not been closed by this work.
