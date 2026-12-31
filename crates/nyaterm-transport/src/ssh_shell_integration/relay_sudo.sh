# Executed as the SSH user. Only Docker subcommands below cross sudo.
set -eu
route=$1
shift
fail() { echo "NyaTerm: $*" >&2; exit 1; }
automated=0
if [ "$1" = --agent ]; then
    automated=1
    shift
fi
[ -f "$route" ] && IFS=" " read -r socket engine < "$route" || fail "Docker Relay unavailable"
if [ "$socket" = off ]; then
    [ "$automated" = 0 ] || fail "Relay changed after approval. Retry the command."
    exec sudo "$@"
fi
[ -S "$socket" ] || fail "Docker Relay is not ready"
[ -z "${DOCKER_HOST+x}${DOCKER_CONTEXT+x}${DOCKER_TLS_VERIFY+x}${DOCKER_CERT_PATH+x}${DOCKER_TLS+x}" ] || fail "Explicit Docker contexts are unsupported for this relay command"
if [ "$automated" = 1 ]; then
    if [ "$1" = docker ]; then
        current=$(command docker context inspect --format "{{.Endpoints.docker.Host}}" 2>/dev/null) || fail "Cannot verify the Docker context"
        [ "$current" = "unix://$engine" ] || fail "Docker context changed"
        export DOCKER_HOST="unix://$socket"
        exec "$@"
    fi
    [ "$1" = sudo ] || fail "Invalid relay command"
    shift
    if [ "$1" = -n ]; then shift; fi
fi
privileged() {
    if [ "$automated" = 1 ]; then
        command sudo -n "$@" </dev/null
    else
        command sudo "$@"
    fi
}
[ "$1" = docker ] || fail "Expected docker"
command -v curl >/dev/null || fail "sudo relay requires curl"
shift
pull_one() {
    image=$1
    case "$image" in
        ""|-*|*@*|*[!a-zA-Z0-9._/:_-]*) fail "Expected a public image name with an optional tag" ;;
    esac
    # Keep a pipe open while sudo owns the foreground terminal. The response
    # is data, never shell code. Only an exact temporary repository is removed.
    curl -q -fsN --noproxy "*" --unix-socket "$socket" --get --data-urlencode "image=$image" http://localhost/nyaterm/cli-map |
    {
        IFS= read -r mapped || fail "Cannot map image through Docker Relay"
        printf "%s\\n" "$mapped" | grep -Eq "^127[.]0[.]0[.]1:[0-9]{1,5}/nyaterm/[a-f0-9]{32}/[a-f0-9]{32}:[A-Za-z0-9_][A-Za-z0-9_.-]{0,127}$" || fail "Invalid relay mapping"
        privileged docker pull "$mapped" <&3 || exit $?
        privileged docker tag "$mapped" "$image" <&3 || fail "Tag failed, image retained as $mapped"
        privileged docker image rm "$mapped" <&3 >/dev/null || fail "Could not remove $mapped"
        echo "NyaTerm: pulled $image"
    }
}
exec 3<&0
case "$1" in
    compose)
        [ "$#" -eq 2 ] && [ "$2" = pull ] || fail "sudo relay supports docker compose pull without extra options"
        images=$(docker compose config --images) || exit $?
        [ -n "$images" ] || fail "No Compose images found"
        set -f
        for image in $images; do pull_one "$image"; done
        ;;
    *)
        if [ "$1" = image ]; then shift; fi
        [ "$#" -eq 2 ] && [ "$1" = pull ] || fail "sudo relay supports docker pull IMAGE without extra options"
        pull_one "$2"
        ;;
esac
