//! Startup arguments only: scripts never enter the interactive input stream.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

use super::program_name;
use crate::local_shell::ResolvedLocalShell;

pub(super) fn prepare(shell: &ResolvedLocalShell) -> Option<(ResolvedLocalShell, bool)> {
    let kind = program_name(&shell.program);
    let allowed = shell.args.iter().all(|arg| match kind.as_str() {
        "powershell" | "pwsh" => matches!(
            arg.to_ascii_lowercase().as_str(),
            "-nologo" | "-noprofile" | "-noexit"
        ),
        "cmd" => matches!(
            arg.to_ascii_lowercase().as_str(),
            "/d" | "/q" | "/v:on" | "/v:off"
        ),
        "nu" => arg == "--no-config-file",
        _ => false,
    });
    if !allowed {
        return None;
    }
    let mut args = shell.args.clone();
    match kind.as_str() {
        "powershell" | "pwsh" => {
            if !args.iter().any(|arg| arg.eq_ignore_ascii_case("-noexit")) {
                args.push("-NoExit".into());
            }
            let bytes: Vec<u8> = include_str!("windows.ps1")
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect();
            args.extend(["-EncodedCommand".into(), STANDARD.encode(bytes)]);
        }
        "cmd" => {}
        "nu" => args.extend(["--execute".into(), include_str!("windows.nu").into()]),
        _ => return None,
    }
    Some((
        ResolvedLocalShell {
            program: shell.program.clone(),
            args,
        },
        kind == "cmd",
    ))
}

#[cfg(test)]
mod tests;
