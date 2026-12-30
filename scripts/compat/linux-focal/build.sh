#!/usr/bin/env bash
# Run inside the focal image with the checkout mounted at /src (see README).
set -euo pipefail
cd "$(dirname "$0")/../../.."
if [[ "$(getconf GNU_LIBC_VERSION)" != 'glibc 2.31' ]]; then
  echo 'This build must run on Ubuntu 20.04 / glibc 2.31.' >&2
  exit 1
fi
case "$(uname -m)" in
  x86_64) target=x86_64-unknown-linux-gnu ;;
  aarch64) target=aarch64-unknown-linux-gnu ;;
  *) echo 'Only x86_64 and aarch64 focal builders are supported.' >&2; exit 1 ;;
esac
# Keep host compiler flags, modern pkg-config paths and build outputs isolated.
unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS PKG_CONFIG_PATH PKG_CONFIG_SYSROOT_DIR LD_LIBRARY_PATH NYATERM_SPICE_RUNTIME
if command -v lld >/dev/null 2>&1; then
  export RUSTFLAGS="-C link-arg=-fuse-ld=lld"
fi
output_dir="$PWD/target/linux-focal"
mkdir -p "$output_dir"
export CARGO_TARGET_DIR="${NYATERM_FOCAL_TARGET_DIR:-$output_dir}"
export CARGO_HOME="${NYATERM_FOCAL_CARGO_HOME:-$CARGO_TARGET_DIR/cargo}"
export CARGO_INCREMENTAL=0
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-$(nproc)}"
# Use the workspace release profile, including symbol stripping. Explicit Cargo
# profile environment overrides remain available for diagnostic builds.
# The updater selects the signed glibc231 deb only when this binary is owned by
# nyaterm-compat. Keep data isolation baked in for direct launches and MCP too.
unset NYATERM_PACKAGE_MANAGER
export NYATERM_LINUX_COMPAT=glibc231
export NYATERM_COMPONENT_TARGET="$target"
export NYATERM_COMPONENT_RUNTIME=glibc-2.31
cargo build --release --locked --target "$target"
rustc -Vv > "$output_dir/compiler.txt"
binary_dir="$CARGO_TARGET_DIR/$target/release"
export NYATERM_FOCAL_BINARY_DIR="$binary_dir"
bash scripts/compat/linux-focal/prepare-opengl.sh
package_options=()
if [[ "${NYATERM_FOCAL_DEB:-0}" == 1 ]]; then
  package_options+=(--deb)
fi
if [[ -n "${NYATERM_FOCAL_VERSION:-}" ]]; then
  package_options+=(--version "$NYATERM_FOCAL_VERSION")
fi
python3 scripts/compat/linux-focal/package.py --binary-dir "$binary_dir" \
  --opengl "$output_dir/opengl" --output "${NYATERM_FOCAL_DIST:-dist}" "${package_options[@]}"
if [[ "${NYATERM_FOCAL_TESTS:-1}" == 1 ]]; then
  cargo test --release --locked --target "$target" -p nyaterm-remote-desktop -p nyaterm-android
fi
