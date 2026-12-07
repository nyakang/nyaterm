//! Pure plans for explicitly requested scripts in an existing interactive terminal.
use base64::{Engine as _, engine::general_purpose::STANDARD};

pub mod commands;

/// Bounds both UI review and the eventual terminal input packet.
pub const MAX_SCRIPT_BYTES: usize = 16 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScriptLanguage {
    Sh,
    Bash,
    Zsh,
    Fish,
    Python,
    PowerShell,
    Pwsh,
}
impl ScriptLanguage {
    pub fn parse(language: &str) -> Option<Self> {
        Some(match language.trim().to_ascii_lowercase().as_str() {
            "sh" | "shell" => Self::Sh,
            "bash" => Self::Bash,
            "zsh" => Self::Zsh,
            "fish" => Self::Fish,
            "python" | "py" => Self::Python,
            "powershell" => Self::PowerShell,
            "pwsh" => Self::Pwsh,
            _ => return None,
        })
    }
    pub fn interpreter(self, environment: ScriptEnvironment) -> &'static str {
        if environment == ScriptEnvironment::RouterOs {
            // The device CLI is the interpreter; no child process is wrapped.
            return "routeros";
        }
        match self {
            Self::Sh => "sh",
            Self::Bash => "bash",
            Self::Zsh => "zsh",
            Self::Fish => "fish",
            Self::Python if environment == ScriptEnvironment::PowerShell => "python",
            Self::Python => "python3",
            Self::PowerShell => "powershell",
            Self::Pwsh => "pwsh",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptEnvironment {
    Posix,
    Fish,
    PowerShell,
    /// Network-device CLIs such as RouterOS: there is no parent-shell wrapper,
    /// no `;`/`&&` chaining, and every source line is submitted on its own.
    RouterOs,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptPlanError {
    Empty,
    TooLarge,
    ControlCharacter,
    IncompatibleEnvironment,
}

/// How the desktop must deliver an approved script to the terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptDispatch {
    /// Paste one command that starts a child interpreter.
    Interpreter,
    /// Type each source line and submit it with Enter, with no wrapper.
    LineByLine,
}

pub struct ScriptPlan {
    pub interpreter: &'static str,
    pub command: String,
    pub dispatch: ScriptDispatch,
}
impl std::fmt::Debug for ScriptPlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScriptPlan")
            .field("interpreter", &self.interpreter)
            .field("dispatch", &self.dispatch)
            .finish_non_exhaustive()
    }
}

pub fn normalize_script(source: &str) -> Result<String, ScriptPlanError> {
    if source.trim().is_empty() {
        return Err(ScriptPlanError::Empty);
    }
    if source.len() > MAX_SCRIPT_BYTES {
        return Err(ScriptPlanError::TooLarge);
    }
    if source
        .chars()
        .any(|ch| ch.is_control() && !matches!(ch, '\r' | '\n' | '\t'))
    {
        return Err(ScriptPlanError::ControlCharacter);
    }
    Ok(source.replace("\r\n", "\n").replace('\r', "\n"))
}

/// Quotes one argument without evaluating any part of the user's script in the
/// parent shell. The child inherits the terminal, including stdin and cwd.
fn quote(value: &str, environment: ScriptEnvironment) -> String {
    let body = match environment {
        ScriptEnvironment::Posix => value.replace('\'', "'\"'\"'"),
        ScriptEnvironment::Fish => value.replace('\\', "\\\\").replace('\'', "\\'"),
        ScriptEnvironment::PowerShell => value.replace('\'', "''"),
        // RouterOS never reaches quoting because it is not wrapped at all.
        ScriptEnvironment::RouterOs => value.to_string(),
    };
    format!("'{body}'")
}

pub fn plan_script(
    language: ScriptLanguage,
    environment: ScriptEnvironment,
    source: &str,
) -> Result<ScriptPlan, ScriptPlanError> {
    let source = normalize_script(source)?;
    if environment == ScriptEnvironment::RouterOs {
        // RouterOS rejects POSIX connectors and cannot run a bash wrapper, so
        // the approved source is typed line by line without any prefix/suffix.
        return Ok(ScriptPlan {
            interpreter: "routeros",
            command: source,
            dispatch: ScriptDispatch::LineByLine,
        });
    }
    if matches!(language, ScriptLanguage::PowerShell | ScriptLanguage::Pwsh)
        != (environment == ScriptEnvironment::PowerShell)
        && language != ScriptLanguage::Python
    {
        return Err(ScriptPlanError::IncompatibleEnvironment);
    }
    let interpreter = language.interpreter(environment);
    let command = if matches!(language, ScriptLanguage::PowerShell | ScriptLanguage::Pwsh) {
        let utf16: Vec<u8> = source.encode_utf16().flat_map(u16::to_le_bytes).collect();
        format!(
            "& {interpreter} -NoLogo -NoProfile -EncodedCommand {}",
            STANDARD.encode(utf16)
        )
    } else if language == ScriptLanguage::Python {
        // ASCII envelope also works with a Windows terminal's legacy encoding.
        let program = format!(
            "import base64;exec(compile(base64.b64decode('{}'),'<note>','exec'))",
            STANDARD.encode(source.as_bytes())
        );
        let prefix = if environment == ScriptEnvironment::PowerShell {
            "& "
        } else {
            ""
        };
        format!("{prefix}{interpreter} -c {}", quote(&program, environment))
    } else {
        format!("{interpreter} -c {}", quote(&source, environment))
    };
    Ok(ScriptPlan {
        interpreter,
        command,
        dispatch: ScriptDispatch::Interpreter,
    })
}

#[cfg(test)]
mod tests {
    use super::{
        ScriptDispatch, ScriptEnvironment, ScriptLanguage, ScriptPlanError, normalize_script,
        plan_script,
    };
    use base64::{Engine as _, engine::general_purpose::STANDARD};

    #[test]
    fn routeros_is_sent_line_by_line_without_any_wrapper() {
        let source = "/ip address add address=10.0.0.1/24 interface=ether1\n/system identity set name=R1\r\n";
        for language in [
            ScriptLanguage::Sh,
            ScriptLanguage::Bash,
            ScriptLanguage::Zsh,
            ScriptLanguage::Fish,
            ScriptLanguage::Python,
            ScriptLanguage::PowerShell,
            ScriptLanguage::Pwsh,
        ] {
            let plan = plan_script(language, ScriptEnvironment::RouterOs, source).unwrap();
            assert_eq!(
                plan.command,
                "/ip address add address=10.0.0.1/24 interface=ether1\n/system identity set name=R1\n",
                "{language:?}"
            );
            assert_eq!(plan.dispatch, ScriptDispatch::LineByLine);
            assert_eq!(plan.interpreter, "routeros");
            assert!(!plan.command.contains("-EncodedCommand"));
            assert!(!plan.command.contains("-c "));
        }
    }

    #[test]
    fn existing_environments_keep_interpreter_dispatch() {
        let plan = plan_script(ScriptLanguage::Bash, ScriptEnvironment::Posix, "pwd").unwrap();
        assert_eq!(plan.dispatch, ScriptDispatch::Interpreter);
        assert_eq!(plan.command, "bash -c 'pwd'");
    }

    #[test]
    fn languages_and_environment_are_explicit() {
        assert_eq!(ScriptLanguage::parse(" Shell "), Some(ScriptLanguage::Sh));
        for language in ["", "console", "shell-session", "json", "bat", "javascript"] {
            assert_eq!(ScriptLanguage::parse(language), None);
        }
        assert!(matches!(
            plan_script(ScriptLanguage::Bash, ScriptEnvironment::PowerShell, "pwd"),
            Err(ScriptPlanError::IncompatibleEnvironment)
        ));
    }
    #[test]
    fn unsafe_or_unbounded_terminal_content_is_rejected() {
        for text in ["echo\x1b[201~", "echo\0", "echo\x7f"] {
            assert_eq!(
                normalize_script(text),
                Err(ScriptPlanError::ControlCharacter)
            );
        }
        assert_eq!(normalize_script(" \n"), Err(ScriptPlanError::Empty));
        assert_eq!(
            normalize_script(&"a".repeat(16385)),
            Err(ScriptPlanError::TooLarge)
        );
        assert_eq!(normalize_script("a\r\nb\rc"), Ok("a\nb\nc".into()));
    }
    #[test]
    fn powershell_encoding_preserves_unicode_and_quotes() {
        let source = "Write-Output '中文'\nWrite-Output \"$HOME\"";
        let plan =
            plan_script(ScriptLanguage::Pwsh, ScriptEnvironment::PowerShell, source).unwrap();
        let bytes = STANDARD
            .decode(plan.command.split_whitespace().last().unwrap())
            .unwrap();
        let units: Vec<_> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|v| u16::from_le_bytes([v[0], v[1]]))
            .collect();
        assert_eq!(String::from_utf16(&units).unwrap(), source);
        assert!(!format!("{plan:?}").contains("中文"));
    }
    #[cfg(unix)]
    #[test]
    fn posix_child_preserves_multiline_quotes_and_does_not_expand_in_parent() {
        let source = "printf '%s\\n' \"a'b\" '$(echo injected)' '中文'\ncat <<'END'\n$HOME\nEND\n";
        let plan = plan_script(ScriptLanguage::Sh, ScriptEnvironment::Posix, source).unwrap();
        let result = std::process::Command::new("sh")
            .args(["-c", &plan.command])
            .output()
            .unwrap();
        assert!(result.status.success());
        assert_eq!(
            String::from_utf8(result.stdout).unwrap(),
            "a'b\n$(echo injected)\n中文\n$HOME\n"
        );
    }
    #[cfg(unix)]
    #[test]
    fn python_preserves_source_including_unicode_and_nested_quotes() {
        let plan = plan_script(
            ScriptLanguage::Python,
            ScriptEnvironment::Posix,
            "print(\"中文 '$HOME'\")\n",
        )
        .unwrap();
        let result = std::process::Command::new("sh")
            .args(["-c", &plan.command])
            .output()
            .unwrap();
        assert!(result.status.success());
        assert_eq!(String::from_utf8(result.stdout).unwrap(), "中文 '$HOME'\n");
    }
    #[cfg(unix)]
    #[test]
    fn installed_shells_preserve_script_arguments_across_outer_shells() {
        let source = "printf '%s\\n' \"a'b\" '$(echo injected)' '中文'\nprintf '%s\\n' 'C:\\path'";
        for (outer, environment) in [
            ("sh", ScriptEnvironment::Posix),
            ("bash", ScriptEnvironment::Posix),
            ("zsh", ScriptEnvironment::Posix),
            ("fish", ScriptEnvironment::Fish),
        ] {
            if std::process::Command::new(outer)
                .arg("--version")
                .output()
                .is_err()
            {
                continue;
            }
            for language in [
                ScriptLanguage::Sh,
                ScriptLanguage::Bash,
                ScriptLanguage::Zsh,
                ScriptLanguage::Fish,
            ] {
                if std::process::Command::new(language.interpreter(environment))
                    .arg("--version")
                    .output()
                    .is_err()
                {
                    continue;
                }
                let plan = plan_script(language, environment, source).unwrap();
                let output = std::process::Command::new(outer)
                    .args(["-c", &plan.command])
                    .output()
                    .unwrap();
                assert!(output.status.success(), "{outer}, {language:?}");
                assert_eq!(
                    String::from_utf8(output.stdout).unwrap(),
                    "a'b\n$(echo injected)\n中文\nC:\\path\n",
                    "{outer}, {language:?}"
                );
            }
        }
    }
}
