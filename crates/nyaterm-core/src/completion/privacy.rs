//! Conservative learning policy; this cannot identify arbitrary secrets in text.
use crate::terminal::input_tracker::MAX_TRACKED_INPUT_BYTES;

#[derive(PartialEq, Eq)]
enum Retention {
    Completion,
    SessionHistory,
    Transcript,
}

pub fn command_may_be_learned(command: &str, sensitive: bool) -> bool {
    command_may_be_retained(command, sensitive, Retention::Completion)
}

/// Session-only automatic history accepts complete scripts, never terminal controls.
pub fn automatic_command_may_be_retained(command: &str, sensitive: bool) -> bool {
    command_may_be_retained(command, sensitive, Retention::SessionHistory)
}

/// Visible AI commands are copied to the transcript independently of history.
pub fn automatic_command_may_be_recorded(command: &str, sensitive: bool) -> bool {
    command_may_be_retained(command, sensitive, Retention::Transcript)
}

// systemctl's standalone switch disables prompting and takes no value. Limit
// the exception to a simple invocation so it cannot cover another shell command.
fn only_systemctl_password_switch(command: &str) -> bool {
    if !command
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b" \t-_.:/@".contains(&b))
    {
        return false;
    }
    let mut args = command.split_ascii_whitespace().peekable();
    if args.next_if_eq(&"sudo").is_some() {
        args.next_if_eq(&"-n");
    }
    matches!(
        args.next(),
        Some("systemctl" | "/bin/systemctl" | "/usr/bin/systemctl")
    ) && args
        .all(|arg| arg == "--no-ask-password" || !arg.to_ascii_lowercase().contains("password"))
}

fn command_may_be_retained(command: &str, sensitive: bool, target: Retention) -> bool {
    let multiline = target != Retention::Completion;
    if sensitive
        || command.is_empty()
        || command.len() > MAX_TRACKED_INPUT_BYTES
        || (multiline && command.trim().is_empty())
        || command
            .chars()
            .any(|ch| ch.is_control() && !(multiline && matches!(ch, '\r' | '\n' | '\t')))
    {
        return false;
    }
    let lower = command.to_ascii_lowercase();
    if lower.contains("$env:") || lower.contains("-----begin") {
        return false;
    }
    if lower.contains("password")
        && !(target == Retention::Transcript && only_systemctl_password_switch(command))
    {
        return false;
    }
    if [
        "passwd",
        "passphrase",
        "token",
        "secret",
        "api-key",
        "api_key",
        "apikey",
        "private-key",
        "private_key",
        "authorization",
        "bearer ",
        "cookie",
        "credential",
    ]
    .iter()
    .any(|word| lower.contains(word))
    {
        return false;
    }
    let tokens: Vec<_> = lower.split_whitespace().collect();
    if tokens.iter().any(|token| {
        token.rsplit('/').next() == Some("sshpass")
            || [
                "--key",
                "--access-key",
                "--auth",
                "--identity",
                "--identity-file",
                "--identity_file",
                "--privatekey",
                "--client-key",
                "-inkey",
                "-pass",
                "-pw",
            ]
            .iter()
            .any(|flag| {
                token == flag
                    || token
                        .strip_prefix(flag)
                        .is_some_and(|rest| rest.starts_with('='))
            })
    }) {
        return false;
    }
    let has_tool = |name| {
        tokens.iter().any(|token| {
            token
                .trim_matches(['\'', '"'])
                .rsplit(['/', '\\'])
                .next()
                .is_some_and(|base| base.strip_suffix(".exe").unwrap_or(base) == name)
        })
    };
    if ((has_tool("ssh") || has_tool("scp") || has_tool("sftp"))
        && tokens.iter().any(|token| token.starts_with("-i")))
        || (has_tool("curl")
            && tokens.iter().any(|token| {
                token.starts_with("-u")
                    || token.starts_with("--user")
                    || token.starts_with("--proxy-user")
            }))
        || (has_tool("docker")
            && tokens.contains(&"login")
            && tokens.iter().any(|token| token.starts_with("-p")))
        || ((has_tool("mysql") || has_tool("mariadb"))
            && tokens.iter().any(|token| token.starts_with("-p")))
        || lower.contains("passin")
        || lower.contains("passout")
    {
        return false;
    }
    for part in command.split_whitespace() {
        if let Some((_, rest)) = part.split_once("://")
            && rest
                .split('/')
                .next()
                .is_some_and(|authority| authority.contains('@'))
        {
            return false;
        }
    }
    true
}

pub(crate) fn bare_word(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 1024
        && value
            .chars()
            .all(|ch| ch.is_alphanumeric() || "-_.:/+@,%=\\".contains(ch))
}
pub(crate) fn safe_word(value: &str, dialect: crate::completion::types::ShellDialect) -> bool {
    bare_word(value)
        && match dialect {
            crate::completion::types::ShellDialect::Cmd => !value.contains('%'),
            crate::completion::types::ShellDialect::PowerShell => {
                !value.starts_with('@') && !value.contains(',')
            }
            _ => !value.contains('\\'),
        }
}

#[cfg(test)]
mod tests {
    use crate::completion::privacy::command_may_be_learned;

    #[test]
    fn learns_ordinary_assignments_and_proxy_settings() {
        for line in [
            "export FOO=bar",
            "export PATH=/usr/local/bin:$PATH",
            "export http_proxy=http://127.0.0.1:7890",
            "export https_proxy=\"http://127.0.0.1:7890\"",
            "FOO=bar tool",
            "set X=y",
        ] {
            assert!(command_may_be_learned(line, false));
            assert!(!command_may_be_learned(line, true));
        }
    }

    #[test]
    fn rejects_secret_assignments_and_authentication_records() {
        for line in [
            "TOKEN=x tool",
            "export API_KEY=fixture",
            "export PASSWORD=fixture",
            "export SECRET=fixture",
            "export http_proxy=http://user:pass@example.test:7890",
            "export https_proxy=\"http://user:pass@example.test:7890\"",
            "$env:FOO='bar'",
            "echo '-----BEGIN PRIVATE KEY-----'",
            "curl -H 'Authorization: Bearer x' url",
            "tool --password x",
            "tool --auth=fixture",
            "curl https://user:pass@example.test/a",
            "ssh -i /home/example/.ssh/id_rsa host",
            "scp -i/home/example/key file host:/path",
            "tool --identity-file /home/example/key",
            r#""/usr/bin/curl" -u user:pass https://example.test"#,
            "docker login -pattached",
        ] {
            assert!(!command_may_be_learned(line, false));
        }
        assert!(!command_may_be_learned("echo ordinary", true));
        assert!(command_may_be_learned("docker run -d redis", false));
        assert!(command_may_be_learned("cat /home/example/config", false));
    }
}

#[cfg(test)]
mod automatic_history_tests {
    use super::{
        automatic_command_may_be_recorded, automatic_command_may_be_retained,
        command_may_be_learned,
    };
    use crate::terminal::input_tracker::MAX_TRACKED_INPUT_BYTES;

    #[test]
    fn transcript_recognizes_systemctl_no_ask_password_without_relaxing_history() {
        for line in [
            "sudo -n systemctl --no-ask-password --no-block reboot",
            "systemctl --no-ask-password status ssh.service",
            "sudo /usr/bin/systemctl status --no-ask-password",
        ] {
            assert!(automatic_command_may_be_recorded(line, false));
            assert!(!automatic_command_may_be_recorded(line, true));
            assert!(!automatic_command_may_be_retained(line, false));
            assert!(!command_may_be_learned(line, false));
        }
        for line in [
            "systemctl --no-ask-password=fixture",
            "systemctl --no-ask-password --password fixture",
            "systemctl --no-ask-password --TOKEN fixture",
            "systemctl --no-ask-password --auth fixture",
            "systemctl --no-ask-password status password.service",
            "systemctl status; tool --no-ask-password fixture",
            "systemctl --no-ask-password\nexport PASSWORD=fixture",
            "other --no-ask-password fixture",
        ] {
            assert!(!automatic_command_may_be_recorded(line, false));
        }
    }

    #[test]
    fn session_history_accepts_complete_scripts_without_changing_learning_policy() {
        for script in [
            "printf first\nprintf second",
            "cat <<'EOF'\n\thello\nEOF",
            "echo first\r\necho second",
        ] {
            assert!(automatic_command_may_be_retained(script, false));
            assert!(!command_may_be_learned(script, false));
            assert!(!automatic_command_may_be_retained(script, true));
        }
    }

    #[test]
    fn session_history_rejects_controls_secrets_and_oversize_scripts() {
        for script in [
            "echo first\nexport TOKEN=fixture",
            "echo first\npassword=fixture",
            "echo \x1b[0m",
            "echo \0",
            "echo \x7f",
        ] {
            assert!(!automatic_command_may_be_retained(script, false));
        }
        assert!(!automatic_command_may_be_retained(
            &"x".repeat(MAX_TRACKED_INPUT_BYTES + 1),
            false
        ));
        assert!(automatic_command_may_be_retained(
            &"x".repeat(MAX_TRACKED_INPUT_BYTES),
            false
        ));
    }
}
