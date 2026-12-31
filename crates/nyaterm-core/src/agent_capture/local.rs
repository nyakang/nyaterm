//! Local shell selection for inline capture and independent commands.
use crate::models::connection::AiExecutionProfile;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalCommandShell {
    PowerShell,
    Cmd,
    Posix,
    Wsl,
    Unsupported,
    Unknown,
}

impl LocalCommandShell {
    pub fn from_program(program: &str) -> Self {
        let name = program
            .trim()
            .trim_matches(['"', '\''])
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        match name.strip_suffix(".exe").unwrap_or(&name) {
            "powershell" | "pwsh" => Self::PowerShell,
            "cmd" => Self::Cmd,
            "bash" | "zsh" | "sh" | "dash" | "ash" | "ksh" => Self::Posix,
            "wsl" => Self::Wsl,
            "nu" | "fish" | "wt" => Self::Unsupported,
            _ => Self::Unknown,
        }
    }

    /// Older editors always saved POSIX, including for PowerShell and Windows
    /// Terminal aliases. Keep explicit POSIX available for custom launchers.
    pub fn setting(self, configured: AiExecutionProfile) -> AiExecutionProfile {
        if configured == AiExecutionProfile::Posix
            && matches!(self, Self::PowerShell | Self::Cmd | Self::Unsupported)
        {
            AiExecutionProfile::Auto
        } else {
            configured
        }
    }

    pub fn execution_profile(self, configured: AiExecutionProfile) -> AiExecutionProfile {
        match self.setting(configured) {
            AiExecutionProfile::Auto => match self {
                Self::PowerShell => AiExecutionProfile::Powershell,
                Self::Cmd => AiExecutionProfile::Cmd,
                Self::Posix | Self::Wsl => AiExecutionProfile::Posix,
                Self::Unsupported | Self::Unknown => AiExecutionProfile::SendOnly,
            },
            profile => profile,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::LocalCommandShell;
    use crate::models::connection::AiExecutionProfile::{
        Auto, Cmd, Disabled, Posix, Powershell, SendOnly,
    };

    #[test]
    fn local_capture_uses_the_program_and_preserves_restrictions() {
        for (program, expected) in [
            ("pwsh.exe", Powershell),
            (r#" "C:\Program Files\PowerShell\7\PWSH.EXE" "#, Powershell),
            ("/opt/microsoft/powershell/7/pwsh", Powershell),
            ("PowerShell", Powershell),
            (r"C:\Windows\System32\cmd.exe", Cmd),
            ("wsl.exe", Posix),
            (r"C:\Program Files\Git\bin\bash.exe", Posix),
            ("/bin/sh", Posix),
            ("/bin/zsh", Posix),
            ("nu.exe", SendOnly),
            ("fish", SendOnly),
        ] {
            for configured in [Auto, Posix] {
                assert_eq!(
                    LocalCommandShell::from_program(program).execution_profile(configured),
                    expected,
                    "{program}"
                );
            }
            for configured in [SendOnly, Disabled, Powershell, Cmd] {
                assert_eq!(
                    LocalCommandShell::from_program(program).execution_profile(configured),
                    configured
                );
            }
        }
        assert_eq!(
            LocalCommandShell::from_program("wt.exe").setting(Posix),
            Auto
        );
        assert_eq!(
            LocalCommandShell::from_program("mypwsh.exe").execution_profile(Auto),
            SendOnly
        );
        assert_eq!(
            LocalCommandShell::from_program("custom").execution_profile(Posix),
            Posix
        );
    }
}
