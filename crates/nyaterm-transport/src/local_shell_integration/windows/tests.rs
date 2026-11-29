use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use portable_pty::CommandBuilder;

use super::prepare;
use crate::local_shell::ResolvedLocalShell;
use crate::local_shell_integration::LocalShellIntegration;

fn shell(program: &str, args: &[&str]) -> ResolvedLocalShell {
    ResolvedLocalShell {
        program: program.into(),
        args: args.iter().map(|s| (*s).into()).collect(),
    }
}

#[test]
fn native_launches_preserve_options_and_encode_powershell_as_utf16le() {
    for program in ["powershell.exe", r"C:\Program Files\PowerShell\7\pwsh.exe"] {
        let (launch, cmd) = prepare(&shell(program, &["-NoProfile", "-nOeXiT"])).unwrap();
        assert!(!cmd);
        assert_eq!(launch.program, program);
        assert_eq!(
            &launch.args[..3],
            ["-NoProfile", "-nOeXiT", "-EncodedCommand"]
        );
        let bytes = STANDARD.decode(&launch.args[3]).unwrap();
        let units: Vec<_> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
            .collect();
        assert_eq!(
            String::from_utf16(&units).unwrap(),
            include_str!("../windows.ps1")
        );
    }
    let (cmd, needs_prompt) = prepare(&shell("CMD.EXE", &["/D", "/v:On"])).unwrap();
    assert!(needs_prompt);
    assert_eq!(cmd.args, ["/D", "/v:On"]);
    let (nu, needs_prompt) = prepare(&shell("nu.exe", &["--no-config-file"])).unwrap();
    assert!(!needs_prompt);
    assert_eq!(&nu.args[..2], ["--no-config-file", "--execute"]);
}

#[test]
fn native_commands_scripts_and_unknown_options_remain_untouched() {
    for (program, args) in [
        ("pwsh", vec!["-Command", "pwd"]),
        ("powershell", vec!["-File", "task.ps1"]),
        ("pwsh", vec!["-EncodedCommand", "AA=="]),
        ("pwsh", vec!["-NonInteractive"]),
        ("cmd", vec!["/K", "prompt custom"]),
        ("cmd", vec!["/C", "echo hi"]),
        ("nu", vec!["-c", "pwd"]),
        ("nu", vec!["--execute", "pwd"]),
        ("nu", vec!["task.nu"]),
        ("unknown", vec![]),
    ] {
        assert!(prepare(&shell(program, &args)).is_none(), "{program}");
    }
}

#[test]
fn cmd_prompt_wraps_the_final_child_environment_once_without_changing_the_process() {
    let mut integration = LocalShellIntegration::passive("test");
    integration.cmd_prompt = true;
    let mut command = CommandBuilder::new("cmd.exe");
    command.env_clear();
    integration.configure_environment(&mut command);
    assert_eq!(command.get_env("PROMPT").unwrap(), "$E]9;9;$P$E\\$P$G");
    command.env("PROMPT", "$T 中文 & %CUSTOM% ! $G");
    integration.configure_environment(&mut command);
    integration.configure_environment(&mut command);
    assert_eq!(
        command.get_env("PROMPT").unwrap(),
        "$E]9;9;$P$E\\$T 中文 & %CUSTOM% ! $G"
    );
}

#[test]
fn passive_cwd_observation_does_not_enable_command_tracking() {
    let mut integration = LocalShellIntegration::passive("test");
    assert!(!integration.command_events);
    let output = integration
        .filter(b"banner\x1b]9;9;D:\\folder\x07\x1b]7777;NyaTermCommand:ZWNobyBoaQ==\x07prompt");
    assert_eq!(output.cwd_paths, [r"D:\folder"]);
    assert_eq!(output.visible, b"bannerprompt");
    assert!(output.accepted_commands.is_empty());
    assert!(output.shell_identities.is_empty());
    assert_eq!(integration.filter(b"tail\x1b").visible, b"tail");
    assert_eq!(integration.finish(), b"\x1b");
}

#[test]
#[ignore = "requires PowerShell; set NYATERM_TEST_PWSH or run on Windows"]
fn powershell_script_preserves_custom_prompt_status_and_error_collection() {
    let program = std::env::var("NYATERM_TEST_PWSH").unwrap_or_else(|_| "pwsh".into());
    let script = include_str!("../windows.ps1");
    let fixture = format!(
        r#"
function global:prompt {{ "STATUS=$($global:?),EXIT=$global:LASTEXITCODE" }}
{script}
{script}
$global:LASTEXITCODE = 23
$before = $Error.Count
Write-Error fixture -ErrorAction Ignore
prompt
if ($global:LASTEXITCODE -ne 23 -or $Error.Count -ne $before) {{ exit 12 }}
$global:LASTEXITCODE = 0
prompt
if ($global:LASTEXITCODE -ne 0) {{ exit 13 }}
Set-Location Env:
prompt
"#
    );
    let output = std::process::Command::new(&program)
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &fixture,
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "controlled PowerShell prompt fixture failed"
    );
    let output = String::from_utf8(output.stdout).unwrap();
    assert!(output.contains("STATUS=False,EXIT=23"));
    assert!(output.contains("STATUS=True,EXIT=0"));
    assert_eq!(
        output.matches("\x1b]9;9;").count(),
        2,
        "non-filesystem providers must not report a cwd"
    );

    for (setup, reports) in [
        (
            "Remove-Variable LASTEXITCODE -Scope Global -ErrorAction Ignore; Set-StrictMode -Version Latest",
            1,
        ),
        (
            "$ExecutionContext.SessionState.LanguageMode = 'ConstrainedLanguage'",
            0,
        ),
    ] {
        let fixture =
            format!("function global:prompt {{ 'ORIGINAL-PROMPT' }}\n{setup}\n{script}\nprompt");
        let output = std::process::Command::new(&program)
            .args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                &fixture,
            ])
            .output()
            .unwrap();
        assert!(output.status.success());
        assert!(
            output.stderr.is_empty(),
            "controlled prompt fixture must not emit errors"
        );
        let output = String::from_utf8_lossy(&output.stdout);
        assert!(output.contains("ORIGINAL-PROMPT"));
        assert_eq!(output.matches("\x1b]9;9;").count(), reports);
    }
}

#[test]
#[ignore = "requires Nushell; set NYATERM_TEST_NU or run on Windows"]
fn nushell_script_composes_existing_hooks_and_quotes_literal_arguments() {
    use crate::directory_command::{DirectoryShell, quote_path_for_shell};

    let program = std::env::var("NYATERM_TEST_NU").unwrap_or_else(|_| "nu".into());
    let paths = [
        r"D:\中文 空格;100% !",
        r#"O'Brien "quoted" $env.HOME (exit 9) \ end"#,
        r"\\server\share\[literal]",
        " trailing ",
    ];
    let literals: Vec<_> = paths
        .iter()
        .map(|path| quote_path_for_shell(path, DirectoryShell::Nushell).unwrap())
        .collect();
    let output = std::process::Command::new(&program)
        .args([
            "--no-config-file",
            "-c",
            &format!("[{}] | to json --raw", literals.join(" ")),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "controlled Nushell literal fixture failed"
    );
    assert_eq!(
        serde_json::from_slice::<Vec<String>>(&output.stdout).unwrap(),
        paths
    );

    let script = include_str!("../windows.nu");
    let fixture = format!(
        r#"
$env.config.hooks.env_change.PWD = [{{|before, after| $env.NYA_EXISTING = $after }}]
{script}
{script}
let hooks = $env.config.hooks.env_change.PWD
if ($hooks | length) != 2 {{ error make {{msg: 'hook was lost or duplicated'}} }}
$env.LAST_EXIT_CODE = 23
for hook in $hooks {{ do --env $hook $env.PWD {path} }}
if $env.NYA_EXISTING != {path} {{ error make {{msg: 'existing hook was not called'}} }}
if $env.LAST_EXIT_CODE != 23 {{ error make {{msg: 'exit status was changed'}} }}
"#,
        path = literals[0]
    );
    let output = std::process::Command::new(program)
        .args(["--no-config-file", "-c", &fixture])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "controlled Nushell hook fixture failed"
    );
    let output = String::from_utf8(output.stdout).unwrap();
    assert_eq!(output.matches("\x1b]9;9;").count(), 2);
    assert!(output.contains(&format!("\x1b]9;9;{}\x07", paths[0])));
}
