#!/usr/bin/env bash
# Ubuntu's docker.io package may have no Buildx plugin. Use the same verified
# client for hosted and self-hosted focal builds, including sudo Docker access.
set -euo pipefail

version='0.20.1'
case "$(uname -m)" in
  x86_64)
    architecture='amd64'
    checksum='8c38f60308a895fa570f1410e453c5de11aafd65a99fa99965d96d24b6225a78'
    ;;
  aarch64|arm64)
    architecture='arm64'
    checksum='f7d867e9f1a3c00b32dd580f56594e229df05e3fb1b083b7099c91c2e7d2ce1e'
    ;;
  *) echo 'Unsupported Linux architecture for Docker Buildx' >&2; exit 1 ;;
esac

installed="$(sudo -n docker buildx version 2>/dev/null || true)"
if [[ "$installed" == *" v$version "* ]]; then
  exit 0
fi

work_dir="$(mktemp -d)"
trap 'rm -rf "$work_dir"' EXIT
binary="$work_dir/docker-buildx"
curl --fail --location --retry 3 --connect-timeout 15 --max-time 180 \
  "https://github.com/docker/buildx/releases/download/v$version/buildx-v$version.linux-$architecture" \
  --output "$binary"
echo "$checksum  $binary" | sha256sum --check --strict
# System plugin discovery works for the root Docker client invoked through sudo.
sudo -n install -D -m 0755 "$binary" /usr/local/lib/docker/cli-plugins/docker-buildx
installed="$(sudo -n docker buildx version)"
echo "$installed"
[[ "$installed" == *" v$version "* ]] || {
  echo 'A higher-priority Docker CLI plugin shadows the verified Buildx installation.' >&2
  exit 1
}
