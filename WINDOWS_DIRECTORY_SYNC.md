# Windows local directory synchronization

Local PowerShell 5.1, PowerShell 7, CMD and Nushell report their filesystem
directory using OSC 9;9. Bash, Zsh, Fish, Git Bash and WSL retain their existing
integration. Both OSC 7 and OSC 9;9 can also be emitted by user-installed hooks.
Native hooks provide directory tracking only, not command history or execution
lifecycle events. Profiles are not edited and no directory probes are sent to
the interactive input stream.

Automatic installation supports ordinary launches with no arguments, plus:

| Shell | Supported startup options |
| --- | --- |
| PowerShell / pwsh | `-NoLogo`, `-NoProfile`, `-NoExit` |
| CMD | `/D`, `/Q`, `/V:ON`, `/V:OFF` |
| Nushell | `--no-config-file` |

Script launches, command launches and unrecognized options are not rewritten.
They can still report directories themselves. The browser distinguishes an
unconfigured launch from one waiting for its first report. Existing follow
preferences are retained; a valid directory report enables manual synchronization.
Automatic follow still requires a saved connection.

PowerShell wraps the prompt after profiles load and only reports FileSystem
locations. ConstrainedLanguage is respected. CMD extends the inherited prompt;
an AutoRun script or prompt framework that replaces `PROMPT` afterwards can
replace this hook too. Nushell appends to the existing PWD hooks. Hooks are
installed only at startup; redefining them later remains under the user's control.

Sending a path inserts literal text without executing `cd`. The separate enter
directory action builds a shell-specific command. CMD rejects insertion of paths
containing `%`, `!` or double quotes. It also rejects changing directory to UNC
paths, while safe UNC paths can still be inserted as text. Directory *reports*
retain `%`, `!`, Chinese characters, whitespace and semicolons literally.

## Automated validation

Windows CI installs Nushell 0.117.0 and runs the native ConPTY tests separately
from parallel workspace tests. PowerShell 5.1, PowerShell 7 and CMD must be on
PATH. To run locally in PowerShell:

```powershell
$env:NYATERM_TEST_NU = 'C:\path\to\nu.exe'
cargo test -p nyaterm-transport --lib local_shell_integration::windows_directory_tests -- --ignored --test-threads=1
cargo test -p nyaterm-transport --lib local_shell_integration::windows::tests -- --ignored --test-threads=1
$env:NYATERM_TEST_PWSH = 'powershell.exe'
cargo test -p nyaterm-transport --lib powershell_script_preserves_custom_prompt_status_and_error_collection -- --ignored --test-threads=1
```

The two script tests can also run with Linux PowerShell/Nushell by setting
`NYATERM_TEST_PWSH` and `NYATERM_TEST_NU`. This verifies script behavior, not
Windows console behavior.

## Windows 10/11 manual acceptance

For each native shell, verify the initial directory, automatic browser follow,
manual browser synchronization after navigating elsewhere, and both path
insertion and the separate enter-directory action. Include a directory named
`中文 空格;100% !`, a different drive, and an accessible UNC share where the shell
supports it. Confirm CMD reports special names but explains rejected insertions.

Repeat with existing Oh My Posh/Starship profiles, custom CMD prompts, and
Nushell PWD hooks. Check that visible prompts and previous-command status remain
correct. PowerShell registry/environment providers must not be reported as
filesystem paths. Also check unsupported command/script startup modes, sessions
with external OSC hooks, disconnect/reconnect, closing the terminal and switching
between sessions. Record the tested OS and shell versions with the results.
