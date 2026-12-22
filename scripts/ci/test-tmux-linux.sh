#!/usr/bin/env bash
set -euo pipefail

# The runner may be persistent. Keep every build separate from prior invocations
# and run Cargo in the checkout, never in the extracted tmux source directory.
test_dir=$(mktemp -d "${RUNNER_TEMP:?}/tmux-compat.XXXXXX")
trap 'rm -rf "$test_dir"' EXIT
status=0
for version in 3.2a 3.4 3.8; do
    echo "::group::tmux $version"
    archive="$test_dir/tmux-$version.tar.gz"
    prefix="$test_dir/tmux-$version-install"
    curl --fail --location --retry 3 \
        "https://github.com/tmux/tmux/releases/download/$version/tmux-$version.tar.gz" \
        --output "$archive"
    tar -xzf "$archive" -C "$test_dir"
    (
        cd "$test_dir/tmux-$version"
        ./configure --prefix="$prefix"
        make -j2
        make install
    )
    "$prefix/bin/tmux" -V
    # Preserve the old matrix's coverage when an earlier version fails.
    if ! NYATERM_TEST_TMUX="$prefix/bin/tmux" \
        cargo test -p nyaterm-transport --lib real_tmux --locked -- --ignored; then
        status=1
    fi
    echo '::endgroup::'
done
exit "$status"
