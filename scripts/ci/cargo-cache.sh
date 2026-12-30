#!/usr/bin/env bash
# Cache maintenance never touches registry/git data or another runner's target.
set -euo pipefail

size_kib() {
    if [[ -d "$1" ]]; then
        du -sk "$1" | cut -f1
    else
        echo 0
    fi
}

validate_cache_identity() {
    if [[ ! "$GITHUB_REPOSITORY" =~ ^[a-zA-Z0-9_.-]+/[a-zA-Z0-9_.-]+$ ||
          "$GITHUB_REPOSITORY" == *'..'* ||
          "$GITHUB_REPOSITORY" == */. || "$GITHUB_REPOSITORY" == ./* ||
          ! "$RUNNER_OS" =~ ^[a-zA-Z0-9_-]+$ || ! "$RUNNER_ARCH" =~ ^[a-zA-Z0-9_-]+$ ]]; then
        echo 'Invalid runner cache identity' >&2
        return 1
    fi
}

reject_symlinked_ancestors() {
    local ancestor=$1
    while [[ "$ancestor" != / && "$ancestor" != . ]]; do
        if [[ -L "$ancestor" ]]; then
            echo 'Refusing to clean a symlinked runner cache' >&2
            return 1
        fi
        ancestor=$(dirname "$ancestor")
    done
}

configure_local() {
    local runner_key cache_scope target_dir size
    runner_key="runner-${RUNNER_NAME//[^a-zA-Z0-9._-]/_}"
    cache_scope="${CACHE_KEY}-${CACHE_TARGETS:-host}"
    cache_scope="build-${cache_scope//[^a-zA-Z0-9._-]/_}"
    validate_cache_identity
    target_dir="$HOME/.cache/nyaterm-ci/$GITHUB_REPOSITORY/$runner_key/$RUNNER_OS-$RUNNER_ARCH/$cache_scope/target"
    reject_symlinked_ancestors "$target_dir"
    mkdir -p "$target_dir"
    printf 'CARGO_TARGET_DIR=%s\n' "$target_dir" >> "$GITHUB_ENV"
    size=$(size_kib "$target_dir")
    # 80--100 GiB is a monitoring band. Above 100 GiB, reclaim only workspace
    # artifacts; keep dependency builds so the next release does not start cold.
    if (( size > 100 * 1024 * 1024 )); then
        echo 'Runner target exceeds 100 GiB; cleaning workspace artifacts'
        CARGO_TARGET_DIR="$target_dir" cargo clean --workspace
    elif (( size >= 80 * 1024 * 1024 )); then
        echo 'Runner target is between 80 and 100 GiB; retaining warm cache'
    fi
}

configure_focal() {
    local runner_key cache_scope cache_root target_dir size
    runner_key="runner-${RUNNER_NAME//[^a-zA-Z0-9._-]/_}"
    cache_scope="focal-glibc231-${CACHE_TARGETS:-host}"
    cache_scope="${cache_scope//[^a-zA-Z0-9._-]/_}"
    validate_cache_identity
    cache_root="$HOME/.cache/nyaterm-ci/$GITHUB_REPOSITORY/$runner_key/$RUNNER_OS-$RUNNER_ARCH/$cache_scope"
    target_dir="$cache_root/target"
    reject_symlinked_ancestors "$target_dir"
    mkdir -p "$cache_root/cargo" "$target_dir" "$cache_root/opengl"
    size=$(size_kib "$target_dir")
    if (( size > 100 * 1024 * 1024 )); then
        echo 'Focal runner target exceeds 100 GiB; resetting focal target cache'
        rm -rf "$target_dir"
        mkdir -p "$target_dir"
    elif (( size >= 80 * 1024 * 1024 )); then
        echo 'Focal runner target is between 80 and 100 GiB; retaining warm cache'
    fi
    printf 'NYATERM_FOCAL_CACHE_ROOT=%s\n' "$cache_root" >> "$GITHUB_ENV"
}

report() {
    local phase=$1 target_dir=${CARGO_TARGET_DIR:-target} cargo_dir=${CARGO_HOME:-$HOME/.cargo}
    local label directory size statistics line started
    {
        printf '### Cargo cache (%s)\n\n' "$phase"
        if [[ "${NYATERM_RUNNER_ENVIRONMENT:-}" == self-hosted ]]; then
            printf 'Storage: persistent runner target (hosted cache restore/upload disabled).\n\n'
        elif [[ "$phase" == restored ]]; then
            # rust-cache exposes only cache-hit. The action log contains its full
            # key, including automatic OS/arch, compiler/environment and lock hashes.
            printf "Key input: \`%s\` (plus automatic OS/arch, compiler, flags and manifest/lock hashes).\n\n" \
                "${NYATERM_CACHE_KEY//[^a-zA-Z0-9._-]/_}"
            printf "Exact hit: \`%s\`; restore: \`%s\`; cache target artifacts: \`%s\`.\n\n" \
                "${NYATERM_CACHE_HIT:-false}" "${NYATERM_CACHE_RESTORE:-unavailable}" "${NYATERM_CACHE_TARGETS:-true}"
        fi
        printf '| Directory | MiB |\n| --- | ---: |\n'
        for label in registry git target; do
            directory="$cargo_dir/$label"
            if [[ "$label" == target ]]; then directory="$target_dir"; fi
            if size=$(size_kib "$directory" 2>/dev/null); then
                printf '| %s | %s |\n' "$label" "$(( size / 1024 ))"
            else
                printf '| %s | unavailable |\n' "$label"
            fi
        done
        if [[ "$phase" == final ]]; then
            started=${NYATERM_CACHE_STARTED:-}
            if [[ "$started" =~ ^[0-9]+$ ]]; then
                printf '\nElapsed since cache setup: %s seconds (includes build, tests and other job steps).\n' \
                    "$(( $(date +%s) - started ))"
            fi
            if [[ "${RUSTC_WRAPPER:-}" == sccache ]]; then
                if statistics=$(sccache --show-stats 2>/dev/null); then
                    printf '\n```text\n'
                    # Only publish numeric metrics, never paths, endpoints or
                    # environment values from the full sccache diagnostic output.
                    while IFS= read -r line; do
                        if [[ "$line" =~ ^(Compile\ requests(\ executed)?|Cache\ hits(\ rate)?|Cache\ misses|Non-cacheable\ calls)[[:space:]]+[0-9.-]+([[:space:]]*%)?$ ]]; then
                            printf '%s\n' "$line"
                        fi
                    done <<< "$statistics"
                    printf '```\n'
                else
                    printf '\nsccache statistics unavailable.\n'
                fi
            fi
        fi
        printf '\n'
    } >> "${GITHUB_STEP_SUMMARY:-/dev/stdout}"
}

case "${1:-}" in
    configure-local) configure_local ;;
    configure-focal) configure_focal ;;
    report)
        case "${2:-}" in
            restored|final) report "$2" ;;
            *) echo 'Expected report restored|final' >&2; exit 1 ;;
        esac
        ;;
    *) echo 'Expected configure-local|configure-focal|report' >&2; exit 1 ;;
esac
