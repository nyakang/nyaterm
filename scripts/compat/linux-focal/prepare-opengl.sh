#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../../.."
work="$PWD/target/linux-focal"
cache_work="${NYATERM_FOCAL_OPENGL_CACHE:-$work}"
case "$(uname -m)" in
  x86_64)
    architecture=x86_64
    conda_platform=linux-64
    runtime_lock=scripts/compat/linux-focal/opengl-lock.txt
    tools_lock=scripts/compat/linux-focal/opengl-tools-lock.txt
    archive_checksum=9a97976244929bbae28fb1fae504e74a3e7e6d1932870e3a03321f01b7fbd07b
    mamba_checksum=701f39c06f8e6a670a0e186c8479b9e5c0502a2f0cda6cef65d83bdd2875e8bd
    ;;
  aarch64)
    architecture=aarch64
    conda_platform=linux-aarch64
    runtime_lock=scripts/compat/linux-focal/opengl-arm64-lock.txt
    tools_lock=scripts/compat/linux-focal/opengl-tools-arm64-lock.txt
    archive_checksum=890bc4906e6ab17f1b393f0da21547f75e000078e573a156316ec925b92a4a4c
    mamba_checksum=3bb56786e21b9b24024f599fe9185b4a59dc3f9f59937a42311ee583adbbb23c
    ;;
  *) echo 'Unsupported focal OpenGL architecture.' >&2; exit 1 ;;
esac
tools="$cache_work/opengl-tools/$architecture"
mkdir -p "$tools" "$work"
runtime_hash="$(sha256sum "$runtime_lock")"
runtime_hash="${runtime_hash%% *}"
tools_hash="$(sha256sum "$tools_lock")"
tools_hash="${tools_hash%% *}"
# A lock change selects a fresh prefix; old build caches are never used for a
# new lock and are left intact for other checkouts/builds that may use them.
runtime="${NYATERM_OPENGL_RUNTIME:-$cache_work/opengl-env-$runtime_hash}"
elf_tools="$tools/elf-$tools_hash"
patchelf_bin="${NYATERM_PATCHELF:-$elf_tools/bin/patchelf}"
stamp="$runtime/.nyaterm-lock.sha256"
runtime_ready=false
if [[ -d "$runtime/conda-meta" && -f "$stamp" && "$(<"$stamp")" == "$runtime_hash" ]]; then
  runtime_ready=true
elif [[ -e "$runtime" ]]; then
  # In particular, never delete or silently trust an externally supplied prefix.
  printf 'NyaTerm: incomplete or mismatched OpenGL cache: %s; select a fresh NYATERM_OPENGL_RUNTIME or remove this build cache.\n' "$runtime" >&2
  exit 1
fi
if [[ "$runtime_ready" != true || ! -x "$patchelf_bin" ]]; then
  mamba="$tools/micromamba"
  if [[ ! -x "$mamba" ]]; then
    # The standalone GitHub asset can be relocated in place for the same release.
    (
      staging="$(mktemp -d "$tools/micromamba.XXXXXXXX")"
      trap 'rm -rf "$staging"' EXIT
      archive="$staging/micromamba.tar.bz2"
      curl --proto '=https' --tlsv1.2 --fail --location --retry 3 \
        "https://conda.anaconda.org/conda-forge/$conda_platform/micromamba-2.10.0-0.tar.bz2" \
        -o "$archive"
      echo "$archive_checksum  $archive" | sha256sum -c -
      tar -xOjf "$archive" bin/micromamba > "$staging/micromamba"
      echo "$mamba_checksum  $staging/micromamba" | sha256sum -c -
      chmod +x "$staging/micromamba"
      mv "$staging/micromamba" "$mamba"
    )
  fi
  export MAMBA_ROOT_PREFIX="$tools/mamba"
  export CONDA_OVERRIDE_GLIBC=2.31 CONDA_OVERRIDE_ARCHSPEC="$architecture"
  ca="${SSL_CERT_FILE:-/etc/ssl/certs/ca-certificates.crt}"
  if [[ "$runtime_ready" != true ]]; then
    "$mamba" create -y -p "$runtime" --platform "$conda_platform" --ssl-verify "$ca" \
      --file "$runtime_lock"
    printf '%s\n' "$runtime_hash" > "$stamp"
  fi
  if [[ ! -x "$patchelf_bin" ]]; then
    if [[ -n "${NYATERM_PATCHELF:-}" ]]; then
      printf 'NyaTerm: NYATERM_PATCHELF is not executable: %s\n' "$patchelf_bin" >&2
      exit 1
    fi
    "$mamba" create -y -p "$elf_tools" --platform "$conda_platform" --ssl-verify "$ca" \
      --file "$tools_lock"
  fi
fi
python3 scripts/compat/linux-focal/prepare_opengl.py "$runtime" "$work/opengl"
lib="$work/opengl/lib"
# Keep the unmodified vendor dispatch library separate from our EGL adapter.
cp -L "$runtime/lib/libEGL.so.1" "$lib/libEGL_nyaterm.so.1"
"$patchelf_bin" --set-soname libEGL_nyaterm.so.1 "$lib/libEGL_nyaterm.so.1"
rm -f "$lib/libEGL.so.1"
cc -shared -fPIC -O2 -Wall -Wextra -Werror scripts/compat/linux-focal/egl_desktop.c \
  -Wl,--no-as-needed "$lib/libEGL_nyaterm.so.1" -Wl,--as-needed -ldl -lpthread \
  '-Wl,-rpath,$ORIGIN' -o "$lib/libEGL.so.1"
