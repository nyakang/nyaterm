# SM4-CBC and SM2 PKCS#8 acceptance tests

See [VALIDATION.md](VALIDATION.md) for the verified dependency revision,
acceptance results, workspace-test failures and platform limitations.

NyaTerm supports explicitly selected SSH `sm4-cbc`, and imports SM2 PKCS#8
private keys in PEM or DER form. The existing openEuler preset still uses
`sm4-ctr`; choose `sm4-cbc` in the Custom cipher list when required by the peer.
Compatible and Secure preferences do not enable these algorithms.

## Supported key containers

| PKCS#8 container | PEM | DER file import |
| --- | --- | --- |
| Unencrypted SM2 | Supported | Supported |
| AES-128/256-CBC + PBKDF2-HMAC-SHA256 | Supported | Supported |
| AES-256-CBC + scrypt | Supported | Supported |
| PBKDF2-HMAC-SHA1 | Not enabled | Not enabled |
| SM4-CBC-encrypted private-key file | Not supported | Not supported |

SSH transport encryption and encryption of a private-key file are separate
capabilities. Supporting SSH `sm4-cbc` does not add that cipher to PKCS#8 PBES2.

DER file import checks the container and normalizes it to PEM without decrypting
it. Stored credential fields, master-key wrapping, `.nya` backups and sync
formats are unchanged. Existing OpenSSH key imports remain supported.
PKCS#8 public-key copying uses a saved passphrase when present, or prompts for
a temporary passphrase. Temporary input is not saved. OpenSSH public sections
can still be copied without decrypting the private container.

## Reproduce

On Linux with Docker, Python 3, OpenSSL with SM2/SM4 enabled, and NyaTerm's Rust
build environment:

```sh
python3 scripts/test/ssh-gm/extensions/run.py
python3 scripts/test/ssh-gm/run.py
```

The first runner uses **the application's pinned production dependencies**.
It generates eight independent OpenSSL PEM/DER combinations, imports them
through `nyaterm-store`, and uses the values read back from storage for public-key
copy and actual SSH authentication through `nyaterm-transport`. It also tests:

- missing/wrong passphrases and explicitly unsupported key-encryption formats;
- 1 MiB exec through repeated server rekeys for all eight imported combinations;
- three explicit client rekeys, followed by successful exec;
- terminal input/output and shared exec across rekey;
- file-manager operations and byte-exact 1 MiB SFTP upload/download using an
  encrypted PKCS#8 key, with password-authentication fallback disabled.

The second runner regresses ordinary SSH and the existing SM4-CTR profile.
For a quick import/copy check without Docker, run the extension script with
`--offline --output target/ssh-gm-offline`.

Both runners bind random host ports only on `127.0.0.1`. Generated keys and
passwords are removed with the temporary directory/container on normal
completion or a handled exception. No host credentials are mounted.
`--output PATH` selects reports (default `target/ssh-gm-extensions/` for CBC).
The fixtures require reachable package repositories; their full build dependency
RPM closure is not pinned.

Unit tests additionally cover OpenSSL CBC vectors, packet chaining, length
inspection, altered MAC rejection, malformed SM2 key data, bounded DER imports,
backup/sync restoration, failure without overwriting a saved key, and prompt
cancellation/lock/stale-result handling.

## Peer qualification

The public openEuler source provides `sm4-ctr`, **not `sm4-cbc`**. The CBC peer
is explicitly experimental: `extend_server.py` adds OpenSSL's `EVP_sm4_cbc` to
OpenSSH's existing CBC framing. The existing fixture also restores a missing SM2
rekey callback. The modified OpenSSL reference client must connect successfully
before the application is tested. This proves interoperability with that
independent implementation, not compatibility with every unmodified vendor
CBC dialect.

The image digest, OpenSSH 9.3p2-11.oe2403 source RPM hash and rekey defect are
recorded in [the parent fixture](../README.md). Source:
[openEuler SMx patch](https://gitee.com/src-openeuler/openssh/blob/openEuler-24.03-LTS/feature-add-SMx-support.patch).
The application uses `nyakang/russh`, branch `nyaterm`, with separate SM4-CBC and
SM2 PKCS#8 patches; the exact revision is pinned in the root Cargo manifest.
SM2 certificates, other vendor wire profiles and cryptographic certification
are outside this change. Windows/macOS require native platform verification.

Related issue: [#1387](https://github.com/nyakang/nyaterm/issues/1387).
