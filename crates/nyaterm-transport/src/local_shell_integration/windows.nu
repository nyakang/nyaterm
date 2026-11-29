# --execute runs after the user's configuration and before the first prompt.
if (($env | get -o __NYATERM_CWD_PID | default 0 | into int) != $nu.pid) {
    let report = {|| print -n $"(ansi escape)]9;9;($env.PWD)(char bel)" }
    let existing = $env.config.hooks.env_change.PWD? | default []
    $env.config.hooks.env_change.PWD = ($existing | append {|before, after|
        print -n $"(ansi escape)]9;9;($after)(char bel)"
    })
    $env.__NYATERM_CWD_PID = $nu.pid
    do $report
}
