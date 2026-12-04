#!/usr/bin/env bash
# Ubuntu 22.04 does not package minisign. Use the upstream static Linux build.
set -euo pipefail

version='0.12'
archive_sha256='9a599b48ba6eb7b1e80f12f36b94ceca7c00b7a5173c95c3efc88d9822957e73'
case "$(uname -m)" in
  x86_64) architecture='x86_64' ;;
  aarch64|arm64) architecture='aarch64' ;;
  *) echo 'Unsupported Linux architecture for minisign' >&2; exit 1 ;;
esac

work_dir="$(mktemp -d)"
trap 'rm -rf "$work_dir"' EXIT
archive="$work_dir/minisign.tar.gz"
curl --fail --location --retry 3 --connect-timeout 15 --max-time 180 \
  "https://github.com/jedisct1/minisign/releases/download/$version/minisign-$version-linux.tar.gz" \
  --output "$archive"
echo "$archive_sha256  $archive" | sha256sum --check --strict
tar -xzf "$archive" -C "$work_dir" "minisign-linux/$architecture/minisign"
sudo -n install -m 0755 "$work_dir/minisign-linux/$architecture/minisign" /usr/local/bin/minisign
/usr/local/bin/minisign -v
