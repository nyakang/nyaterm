function __nyaterm_relay_cli
    command sh -c @SUDO_HELPER@ nyaterm '@ROUTE@' $argv
end
function __nyaterm_agent_pull
    __nyaterm_relay_cli --agent $argv
end
function __nyaterm_relay_refresh --on-event fish_preexec --on-event fish_prompt
    if test -n '@ROUTE@'
        test -f '@ROUTE@'; and not test -L '@ROUTE@'; or return 0
        read -l nya_state nya_rest < '@ROUTE@'; or return 0
        if test "$nya_state" = off
            if set -q __nyaterm_relay_bound
                for nya_fn in docker sudo
                    if string match -q '*@ROUTE@*' (functions $nya_fn)
                        functions -e $nya_fn
                    end
                end
                set -e __nyaterm_relay_bound
            end
            return 0
        end
    end
    __nyaterm_relay_bind
end
function __nyaterm_relay_bind
    set -q __nyaterm_relay_bound; and return 0
    set -g __nyaterm_relay_bound 1
if not functions -q docker; and not abbr -q docker
    function docker
        set -l nya_pull 0
        set -l skip 0
        set -l stage global
        set -l override 0
        for arg in $argv
            if test $skip = 1
                set skip 0
                continue
            end
            if test "$stage" = global
                switch "$arg"
                    case -H --host -c --context --config --tlscacert --tlscert --tlskey
                        set override 1
                        set skip 1
                    case '-H*' '--host=*' '-c*' '--context=*' '--config=*' '--tls*'
                        set override 1
                    case -l --log-level
                        set skip 1
                    case '-*'
                        continue
                    case compose image
                        set stage "$arg"
                    case pull
                        set nya_pull 1
                        break
                    case '*'
                        break
                end
            else
                switch "$arg"
                    case -f --file -p --project-name --project-directory --env-file --profile --ansi --parallel --progress
                        set skip 1
                    case '-*'
                        continue
                    case pull
                        set nya_pull 1
                        break
                    case '*'
                        break
                end
            end
        end
        if test $nya_pull = 1
            set -l nya_socket ''
            set -l nya_engine ''
            if test -n '@ROUTE@'; and test -f '@ROUTE@'; and read -l nya_route nya_target < '@ROUTE@'
                if test "$nya_route" = off
                    command docker $argv
                    return $status
                end
                set nya_socket "$nya_route"
                set nya_engine "$nya_target"
            end
            if test $override = 0; and test -S "$nya_socket"; and not set -q DOCKER_HOST; and not set -q DOCKER_CONTEXT; and not set -q DOCKER_TLS_VERIFY; and not set -q DOCKER_CERT_PATH; and not set -q DOCKER_TLS
                set -l nya_context (command docker context inspect --format '{{.Endpoints.docker.Host}}' 2>/dev/null)
                if test $status = 0; and test "$nya_context" = "unix://$nya_engine"
                    set -lx DOCKER_HOST "unix://$nya_socket"
                    command docker $argv
                    return $status
                end
            end
            echo 'NyaTerm: Docker Relay unavailable. Check Docker context or reconnect SSH.' >&2
            return 1
        end
        command docker $argv
    end
end

if not functions -q sudo; and not abbr -q sudo
    function sudo
        if test (count $argv) -ge 2; and test "$argv[1]" = docker
            if test "$argv[2]" = pull; or begin; contains -- "$argv[2]" image compose; and test (count $argv) -ge 3; and test "$argv[3]" = pull; end
                if test -n '@ROUTE@'; and test -f '@ROUTE@'; and read -l nya_mode nya_other < '@ROUTE@'
                    if test "$nya_mode" = off
                        command sudo $argv
                        return $status
                    end
                    __nyaterm_relay_cli $argv
                    return $status
                end
                echo 'NyaTerm: Docker Relay unavailable' >&2
                return 1
            end
        end
        command sudo $argv
    end
end

    return 0
end
if test '@INITIAL@' = 1
    __nyaterm_relay_bind
end
__nyaterm_relay_refresh
