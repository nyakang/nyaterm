//! Recognize the literal CLI subset that automation can route without evaluating shell syntax.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PullCommand {
    Plain,
    Sudo,
    Unsupported,
    UnsupportedSudo,
}

pub const SUDO_NOTICE: &str = "One-time authorization for sudo Docker pull. With relay, sudo pulls the temporary image, tags the requested image and removes only the temporary reference. Compose resolves images as the login user. No password input is accepted.";
pub const UNSUPPORTED: &str = "Use a standalone docker pull IMAGE, docker image pull IMAGE or docker compose pull. Shell expressions, custom endpoints and unsupported sudo options cannot be relayed.";

pub fn classify(command: &str) -> Option<PullCommand> {
    if !command.contains("docker") || !command.contains("pull") {
        return None;
    }
    let (tokens, _) =
        crate::capabilities::tokenize_shell(command, crate::capabilities::CommandShell::Unknown);
    let sudo = pull_position(&tokens, 0)?;
    let unsupported = if sudo {
        PullCommand::UnsupportedSudo
    } else {
        PullCommand::Unsupported
    };
    let command = command.trim_ascii();
    if !command
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b" \t-._/:=@".contains(&b))
    {
        return Some(unsupported);
    }
    let args = command.split_ascii_whitespace().collect::<Vec<_>>();
    let (sudo, args) = match args.as_slice() {
        ["sudo", "docker", rest @ ..] | ["sudo", "-n", "docker", rest @ ..] => (true, rest),
        ["docker", rest @ ..] => (false, rest),
        _ => return Some(unsupported),
    };
    let simple = |arg: &&str| !arg.starts_with('-') && !arg.contains(['@', '=']);
    let valid = match args {
        ["pull", image] | ["image", "pull", image] => simple(image),
        ["compose", "pull"] => true,
        ["compose", "pull", services @ ..] if !sudo => services.iter().all(simple),
        ["compose", "-f" | "--file", file, "pull", services @ ..] if !sudo => {
            simple(file) && services.iter().all(simple)
        }
        ["pull", "--platform", platform, image] if !sudo => simple(platform) && simple(image),
        _ => false,
    };
    Some(if !valid {
        unsupported
    } else if sudo {
        PullCommand::Sudo
    } else {
        PullCommand::Plain
    })
}

fn is_pull_subcommand<'a>(mut words: impl Iterator<Item = &'a str>) -> bool {
    let mut group = false;
    while let Some(word) = words.next() {
        match word {
            "pull" => return true,
            "compose" | "image" if !group => group = true,
            "-H"
            | "--host"
            | "-c"
            | "--context"
            | "--config"
            | "--tlscacert"
            | "--tlscert"
            | "--tlskey"
            | "-l"
            | "--log-level"
            | "-f"
            | "--file"
            | "-p"
            | "--project-name"
            | "--project-directory"
            | "--env-file"
            | "--profile"
            | "--ansi"
            | "--parallel"
            | "--progress" => {
                words.next();
            }
            _ if word.starts_with('-') => (),
            _ => return false,
        }
    }
    false
}

// Inspect command positions only. This pass can reject an unsupported expression,
// but only the original literal grammar above can authorize a rewrite.
fn pull_position(tokens: &[String], depth: u8) -> Option<bool> {
    let mut found = None;
    for stage in tokens.split(|word| matches!(word.as_str(), ";" | "|" | "||" | "&" | "&&")) {
        let mut sudo = false;
        let mut words = stage.iter().map(String::as_str);
        while let Some(word) = words.next() {
            let name = word.trim_start_matches(['(', '{']).rsplit('/').next()?;
            match name {
                "sudo" => sudo = true,
                "command" | "env" | "exec" | "time" | "if" | "then" | "else" | "do" | "!" => (),
                "-u" | "-g" | "-h" if sudo => {
                    words.next();
                }
                "sh" | "bash" | "zsh" | "fish" if depth < 4 => {
                    if words
                        .next()
                        .is_some_and(|arg| arg.starts_with('-') && arg.contains('c'))
                        && let Some(body) = words.next()
                    {
                        let (inner, _) = crate::capabilities::tokenize_shell(
                            body,
                            crate::capabilities::CommandShell::Unknown,
                        );
                        if let Some(privileged) = pull_position(&inner, depth + 1) {
                            if sudo || privileged {
                                return Some(true);
                            }
                            found = Some(false);
                        }
                    }
                    break;
                }
                "docker" => {
                    if is_pull_subcommand(words) {
                        if sudo {
                            return Some(true);
                        }
                        found = Some(false);
                    }
                    break;
                }
                _ if word.starts_with('-') || word.contains('=') => (),
                _ => break,
            }
        }
    }
    found
}

pub fn needs_sudo_approval(command: &str) -> bool {
    matches!(
        classify(command),
        Some(PullCommand::Sudo | PullCommand::UnsupportedSudo)
    )
}

#[cfg(test)]
mod tests {
    use super::{PullCommand, classify, needs_sudo_approval};
    #[test]
    fn docker_relay_only_for_literal_pulls() {
        for cmd in [
            "docker pull alpine:3",
            "docker image pull nginx",
            "docker compose -f apps.yml pull web",
        ] {
            assert_eq!(classify(cmd), Some(PullCommand::Plain));
        }
        for cmd in ["sudo docker pull alpine", "sudo -n docker compose pull"] {
            assert_eq!(classify(cmd), Some(PullCommand::Sudo));
            assert!(needs_sudo_approval(cmd));
        }
        for cmd in [
            "docker -H other pull x",
            "docker pull $IMAGE",
            "docker pull x; id",
            "docker pull x\nid",
            "sh -c 'docker pull nginx'",
            "docker pull --help",
            "sudo docker compose pull web",
        ] {
            assert_eq!(classify(cmd), Some(PullCommand::Unsupported));
        }
        for cmd in [
            "sudo -S docker pull image",
            "sudo -u user docker pull x",
            "true && sudo docker pull x",
        ] {
            assert_eq!(classify(cmd), Some(PullCommand::UnsupportedSudo));
            assert!(needs_sudo_approval(cmd));
        }
        for cmd in [
            "git -C /srv/docker pull",
            "grep pull docker.log",
            "echo 'sudo docker pull alpine'",
            "echo docker pull",
            "docker compose ps pull",
            "docker run alpine echo pull",
            "docker ps",
            "sudo apt update",
            "git pull",
            "docker compose up --pull always",
            "docker puller",
        ] {
            assert_eq!(classify(cmd), None);
            assert!(!needs_sudo_approval(cmd));
        }
    }
}
