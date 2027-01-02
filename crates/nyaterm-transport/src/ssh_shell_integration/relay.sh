# Use the existing shell integration callbacks. A dormant shell has no
# docker/sudo functions, remote state or extra SSH command.
__nyaterm_relay_cli() {
    command sh -c @SUDO_HELPER@ nyaterm '@ROUTE@' "$@"
}
__nyaterm_agent_pull() {
    __nyaterm_relay_cli --agent "$@"
}
__nyaterm_relay_refresh() {
    local _nya_state= _nya_rest=
    if [ -n '@ROUTE@' ]; then
        [ -f '@ROUTE@' ] && [ -O '@ROUTE@' ] && [ ! -L '@ROUTE@' ] || return 0
        IFS=' ' read -r _nya_state _nya_rest < '@ROUTE@' || return 0
        if [ "$_nya_state" = off ]; then
            if [ -n "${__nyaterm_relay_bound:-}" ]; then
                # Only remove our own functions, including after a user redefinition.
                case "$(typeset -f docker 2>/dev/null || :)" in *'@ROUTE@'*) unset -f docker ;; esac
                case "$(typeset -f sudo 2>/dev/null || :)" in *'@ROUTE@'*) unset -f sudo ;; esac
                unset __nyaterm_relay_bound
            fi
            return 0
        fi
    fi
    __nyaterm_relay_bind
}
__nyaterm_relay_bind() {
    [ -z "${__nyaterm_relay_bound:-}" ] || return 0
    __nyaterm_relay_bound=1
# Scoped to this interactive shell. Never replace an existing alias or function.
if ! alias docker >/dev/null 2>&1 && ! typeset -f docker >/dev/null 2>&1; then
    function docker {
        local _nya_pull=0 _nya_skip=0 _nya_arg _nya_stage=global _nya_override=0 _nya_context
        for _nya_arg in "$@"; do
            if [ "$_nya_skip" = 1 ]; then _nya_skip=0; continue; fi
            case "$_nya_stage" in
                global)
                    case "$_nya_arg" in
                        -H|--host|-c|--context|--config|--tlscacert|--tlscert|--tlskey)
                            _nya_override=1; _nya_skip=1 ;;
                        -H*|--host=*|-c*|--context=*|--config=*|--tls*) _nya_override=1 ;;
                        -l|--log-level) _nya_skip=1 ;;
                        -*) ;;
                        compose|image) _nya_stage=$_nya_arg ;;
                        pull) _nya_pull=1; break ;;
                        *) break ;;
                    esac ;;
                compose|image)
                    case "$_nya_arg" in
                        -f|--file|-p|--project-name|--project-directory|--env-file|--profile|--ansi|--parallel|--progress) _nya_skip=1 ;;
                        -*) ;;
                        pull) _nya_pull=1; break ;;
                        *) break ;;
                    esac ;;
            esac
        done
        if [ "$_nya_pull" = 1 ]; then
            local _nya_socket= _nya_engine=
            if [ -n '@ROUTE@' ] && [ -f '@ROUTE@' ] && IFS=' ' read -r _nya_socket _nya_engine < '@ROUTE@'; then
                if [ "$_nya_socket" = off ]; then
                    command docker "$@"
                    return $?
                fi
            fi
            if [ "$_nya_override" = 0 ] && [ -S "$_nya_socket" ] &&
                    [ -z "${DOCKER_HOST+x}${DOCKER_CONTEXT+x}${DOCKER_TLS_VERIFY+x}${DOCKER_CERT_PATH+x}${DOCKER_TLS+x}" ] &&
                    _nya_context=$(command docker context inspect --format '{{.Endpoints.docker.Host}}' 2>/dev/null) &&
                    [ "$_nya_context" = "unix://$_nya_engine" ]; then
                DOCKER_HOST="unix://$_nya_socket" command docker "$@"
                return $?
            fi
            printf '%s\n' 'NyaTerm: Docker Relay unavailable. Check Docker context or reconnect SSH.' >&2
            return 1
        fi
        command docker "$@"
    }
fi

# Local to the integrated shell. Never override user aliases or functions.
if ! alias sudo >/dev/null 2>&1 && ! typeset -f sudo >/dev/null 2>&1; then
    function sudo {
        if [ "${1-}" = docker ] && { [ "${2-}" = pull ] ||
            { [ "${3-}" = pull ] && { [ "${2-}" = image ] || [ "${2-}" = compose ]; }; }; }; then
            local _nya_mode= _nya_other=
            if [ -n '@ROUTE@' ] && [ -f '@ROUTE@' ] && IFS=' ' read -r _nya_mode _nya_other < '@ROUTE@'; then
                if [ "$_nya_mode" = off ]; then
                    command sudo "$@"
                    return $?
                fi
                __nyaterm_relay_cli "$@"
                return $?
            fi
            printf '%s\n' 'NyaTerm: Docker Relay unavailable' >&2
            return 1
        fi
        command sudo "$@"
    }
fi

    return 0
}
__nyaterm_relay_debug() {
    __nyaterm_relay_refresh
    __bp_preexec_invoke_exec "$1"
}
# The built-in Bash DEBUG hook refreshes before looking up history.
if [ -z "${BASH_VERSION:-}" ] || [ -n "${bash_preexec_imported:-}" ]; then
    preexec_functions+=(__nyaterm_relay_refresh)
fi
precmd_functions+=(__nyaterm_relay_refresh)
if [ '@INITIAL@' = 1 ]; then __nyaterm_relay_bind; fi
__nyaterm_relay_refresh
