#!/usr/bin/env bash
set -euo pipefail

if [[ "${RUNNER_OS:-}" != Linux ]]; then
    echo 'self-hosted Linux verification requires RUNNER_OS=Linux' >&2
    exit 1
fi

# An optional metadata file lets regression tests exercise the real verifier
# without changing the machine's /etc/os-release.
os_release_file=${1:-/etc/os-release}
if [[ ! -f "$os_release_file" ]]; then
    echo 'Ubuntu release metadata is missing' >&2
    exit 1
fi
# shellcheck disable=SC1090
. "$os_release_file"
if [[ "${ID:-}" != ubuntu || "${VERSION_ID:-}" != 22.04 ]]; then
    echo "Expected Ubuntu 22.04, found ${ID:-unknown} ${VERSION_ID:-unknown}" >&2
    exit 1
fi

expected_toolchain=${NYATERM_RUST_TOOLCHAIN_VERSION:?Rust toolchain was not recorded}
actual_toolchain=$(rustc --version | awk '{print $2}')
if [[ "$actual_toolchain" != "$expected_toolchain" ]]; then
    echo "Expected Rust $expected_toolchain, found $actual_toolchain" >&2
    exit 1
fi

case "${RUNNER_ARCH:-}" in
    X64) expected_host=x86_64-unknown-linux-gnu ;;
    ARM64) expected_host=aarch64-unknown-linux-gnu ;;
    *) echo "Unsupported self-hosted Linux architecture: ${RUNNER_ARCH:-unknown}" >&2; exit 1 ;;
esac
actual_host=$(rustc -vV | awk '$1 == "host:" {print $2}')
if [[ "$actual_host" != "$expected_host" ]]; then
    echo "Expected Rust host $expected_host, found $actual_host" >&2
    exit 1
fi

for tool in clang ld.lld make pkg-config curl tar sudo; do
    command -v "$tool" >/dev/null || { echo "Missing self-hosted Linux tool: $tool" >&2; exit 1; }
done
sudo -n true
# Verify the installed commands execute, and record their versions for runner
# diagnostics. Use ld.lld: the generic lld driver deliberately exits with error.
for tool in clang ld.lld make pkg-config curl tar; do
    "$tool" --version
done

available_kib=$(df -Pk "$HOME" | awk 'NR == 2 {print $4}')
if [[ ! "$available_kib" =~ ^[0-9]+$ ]]; then
    echo 'Unable to determine free space on the self-hosted runner' >&2
    exit 1
fi
if (( available_kib < 40 * 1024 * 1024 )); then
    echo "Self-hosted runner has less than 40 GiB free: ${available_kib} KiB" >&2
    exit 1
fi

echo "Verified Ubuntu 22.04 / Rust $actual_toolchain / $actual_host / $((available_kib / 1024 / 1024)) GiB free"
