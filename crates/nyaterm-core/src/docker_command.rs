//! Recognize the literal CLI subset that automation can route without evaluating shell syntax.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PullCommand {
    Plain,
    Sudo,
    Unsupported,
}

pub const SUDO_NOTICE: &str = "One-time authorization for sudo Docker pull. With relay, sudo pulls the temporary image, tags the requested image and removes only the temporary reference. Compose resolves images as the login user. No password input is accepted.";
pub const UNSUPPORTED: &str = "Use a standalone docker pull IMAGE, docker image pull IMAGE or docker compose pull. Shell expressions, custom endpoints and unsupported sudo options cannot be relayed.";

pub fn classify(command: &str) -> Option<PullCommand> {
    if !command.contains("docker") || !command.contains("pull") {
        return None;
    }
    let words = command.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-');
    if !words.clone().any(|w| w == "docker") || !words.clone().any(|w| w == "pull") {
        return None;
    }
    let command = command.trim_ascii();
    if !command
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b" \t-._/:=@".contains(&b))
    {
        return Some(PullCommand::Unsupported);
    }
    let args = command.split_ascii_whitespace().collect::<Vec<_>>();
    let (sudo, args) = match args.as_slice() {
        ["sudo", "docker", rest @ ..] | ["sudo", "-n", "docker", rest @ ..] => (true, rest),
        ["docker", rest @ ..] => (false, rest),
        _ => return Some(PullCommand::Unsupported),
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
        PullCommand::Unsupported
    } else if sudo {
        PullCommand::Sudo
    } else {
        PullCommand::Plain
    })
}

pub fn needs_sudo_approval(command: &str) -> bool {
    classify(command).is_some()
        && command
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .any(|s| s == "sudo")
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
            "sudo -S docker pull image",
            "sh -c 'docker pull nginx'",
            "docker pull --help",
            "sudo docker compose pull web",
        ] {
            assert_eq!(classify(cmd), Some(PullCommand::Unsupported));
        }
        for cmd in [
            "docker ps",
            "sudo apt update",
            "git pull",
            "docker compose up --pull always",
            "docker puller",
        ] {
            assert_eq!(classify(cmd), None);
        }
    }
}
