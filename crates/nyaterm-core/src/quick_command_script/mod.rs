pub mod variables;

use std::time::Duration;

use crate::send_command::{
    SendCommandLineEnding, SendCommandMode, SendCommandPlan, TextInterpretation,
};

/// How a quick command interprets its editor text, independent of delivery timing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickCommandTextMode {
    Script,
    Plain,
    Literal,
}

impl crate::QuickCommand {
    pub fn text_mode(&self) -> QuickCommandTextMode {
        if !self.raw_send.unwrap_or_default() {
            QuickCommandTextMode::Script
        } else if self.normalize_newlines.unwrap_or_default() {
            QuickCommandTextMode::Plain
        } else {
            QuickCommandTextMode::Literal
        }
    }
}

impl QuickCommandTextMode {
    pub fn interpretation(self) -> TextInterpretation {
        match self {
            Self::Script => TextInterpretation::Script,
            Self::Plain => TextInterpretation::Plain,
            Self::Literal => TextInterpretation::Literal,
        }
    }
}

/// One write of a quick command script.
///
/// Scripts are split only where a `\p` pause separates them; everything else
/// travels in a single chunk so the ordinary path stays one write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickCommandChunk {
    /// Waited out before this chunk is written. Zero for the first chunk and
    /// for every chunk that directly follows another.
    pub delay: Duration,
    pub bytes: Vec<u8>,
}

/// Use the same delay and literal newline rules for local and remote shells.
pub fn plan_post_login(config: &crate::ConnectionPostLogin) -> Vec<QuickCommandChunk> {
    if config.interactive_enabled || !config.enabled || config.command.trim().is_empty() {
        return Vec::new();
    }
    let mut chunks = if config.interpret_escapes {
        plan_quick_command(&config.command, true)
    } else {
        let mut text = config.command.replace("\r\n", "\r").replace('\n', "\r");
        if !text.ends_with('\r') {
            text.push('\r');
        }
        vec![QuickCommandChunk {
            bytes: text.into_bytes(),
            delay: Duration::ZERO,
        }]
    };
    if let Some(first) = chunks.first_mut() {
        first.delay += Duration::from_millis(config.delay_ms.min(60_000));
    }
    chunks
}

/// Rewrite a quick command script into the writes it should perform.
///
/// Recognised escapes:
///
/// | script | sent |
/// | --- | --- |
/// | `\r` | carriage return |
/// | `\n` | line feed |
/// | `\t` | tab |
/// | `\p` | one second pause before whatever follows |
/// | `\\` | a literal backslash |
///
/// Anything else keeps its backslash, so `\d` in a regex and `C:\Users` in a
/// Windows path still reach the terminal as typed. A trailing `\p` has nothing
/// to wait for and is dropped.
///
/// A real line break that follows `\r\p` is script layout, not input: the
/// carriage return already ended the line, so the editor's newline must not
/// add a second Enter. This keeps SecureCRT-style scripts, where each input
/// sits on its own `command\r\p` line, working unchanged. A line break after a
/// pause that did not follow `\r` is still sent, so multi-line command scripts
/// use the same CR as pressing Enter. Explicit escapes keep their exact bytes.
///
/// Execution adds a final CR only when the script has no trailing CR or LF.
pub fn plan_quick_command(text: &str, execute: bool) -> Vec<QuickCommandChunk> {
    plan_quick_command_text(text, execute, QuickCommandTextMode::Script)
}

/// Plain text keeps backslashes and placeholders, but sends one Enter per editor
/// newline. A bare LF can mean Ctrl+Enter (insert line above) in PSReadLine.
pub fn plan_quick_command_text(
    text: &str,
    execute: bool,
    mode: QuickCommandTextMode,
) -> Vec<QuickCommandChunk> {
    if mode == QuickCommandTextMode::Literal || text.is_empty() {
        return plan_literal_quick_command(text, execute);
    }
    // Packet mode shares the segmented script parser but splits only at pauses.
    let mut chunks = SendCommandPlan::text(
        text,
        SendCommandMode::Packet,
        SendCommandLineEnding::Cr,
        mode.interpretation(),
        Duration::ZERO,
    )
    .collect();
    if execute {
        append_execution_return(&mut chunks);
    }
    chunks
}

/// Whether a plan must go through the staged writer instead of the ordinary
/// single-write input path.
///
/// The chunk count alone is not enough: a script that starts with `\p` plans
/// as one chunk that still carries the pause, and dropping that delay would
/// send the text immediately.
pub fn quick_command_needs_staging(chunks: &[QuickCommandChunk]) -> bool {
    chunks.len() > 1 || chunks.iter().any(|chunk| !chunk.delay.is_zero())
}

/// Literal mode bypasses both variable substitution and script escapes. Only
/// the independently selected execution mode may add a final carriage return.
pub fn plan_literal_quick_command(text: &str, execute: bool) -> Vec<QuickCommandChunk> {
    let mut chunks = vec![QuickCommandChunk {
        delay: Duration::ZERO,
        bytes: text.as_bytes().to_vec(),
    }];
    if execute {
        append_execution_return(&mut chunks);
    }
    chunks
}

fn append_execution_return(chunks: &mut Vec<QuickCommandChunk>) {
    if let Some(last) = chunks.last_mut() {
        if !last.bytes.ends_with(b"\r") && !last.bytes.ends_with(b"\n") {
            last.bytes.push(b'\r');
        }
        return;
    }
    chunks.push(QuickCommandChunk {
        delay: Duration::ZERO,
        bytes: vec![b'\r'],
    });
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{plan_literal_quick_command, plan_quick_command, quick_command_needs_staging};

    #[test]
    fn plain_text_normalizes_real_newlines_without_expanding_paths_or_adding_extra_enters() {
        use super::{QuickCommandTextMode, plan_quick_command_text};

        for ending in ["\n", "\r\n", "\r"] {
            let body = ["if ($true) {", r"  '{{name}} D:\project\target\n'", "", "}"];
            let normalized = body.join("\r");
            for trailing in [false, true] {
                let mut text = body.join(ending);
                if trailing {
                    text.push_str(ending);
                }
                for execute in [false, true] {
                    let chunks =
                        plan_quick_command_text(&text, execute, QuickCommandTextMode::Plain);
                    let suffix = if execute || trailing { "\r" } else { "" };
                    assert_eq!(chunks.len(), 1);
                    assert_eq!(chunks[0].bytes, format!("{normalized}{suffix}").as_bytes());
                    assert!(!quick_command_needs_staging(&chunks));
                }
            }
        }
    }

    #[test]
    fn literal_commands_preserve_variables_escapes_whitespace_and_unicode_without_pausing() {
        let text = "  {{变量}} \\r\\n\\t\\p\\\\ C:\\temp\n下一行\t ";
        let plan = plan_literal_quick_command(text, false);
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].bytes, text.as_bytes());
        assert!(!quick_command_needs_staging(&plan));
        assert_eq!(
            plan_literal_quick_command(text, true)[0].bytes,
            format!("{text}\r").as_bytes()
        );
    }

    #[test]
    fn literal_execution_only_adds_a_missing_actual_line_ending() {
        for ending in ["\r", "\n", "\r\n"] {
            let text = format!("echo ready{ending}");
            assert_eq!(
                plan_literal_quick_command(&text, true)[0].bytes,
                text.as_bytes()
            );
        }
        assert_eq!(
            plan_literal_quick_command(r"echo ready\r", true)[0].bytes,
            b"echo ready\\r\r"
        );
    }

    fn chunks(text: &str, execute: bool) -> Vec<(Duration, Vec<u8>)> {
        plan_quick_command(text, execute)
            .into_iter()
            .map(|chunk| (chunk.delay, chunk.bytes))
            .collect()
    }

    fn single(text: &str, execute: bool) -> Vec<u8> {
        let chunks = chunks(text, execute);
        assert_eq!(chunks.len(), 1, "expected one chunk for {text:?}");
        assert_eq!(chunks[0].0, Duration::ZERO);
        chunks[0].1.clone()
    }

    #[test]
    fn plain_scripts_keep_their_single_write_and_trailing_return() {
        assert_eq!(single("pwd", true), b"pwd\r".to_vec());
        assert_eq!(single("pwd", false), b"pwd".to_vec());
    }

    #[test]
    fn escape_sequences_become_control_characters() {
        // The execution return still lands at the end: `a\r` in the middle does
        // not make the script end in a return.
        assert_eq!(single("a\\rb", true), b"a\rb\r".to_vec());
        assert_eq!(single("a\\rb", false), b"a\rb".to_vec());
        assert_eq!(single("a\\nb", false), b"a\nb".to_vec());
        assert_eq!(single("a\\tb", false), b"a\tb".to_vec());
        assert_eq!(single("a\\\\b", false), b"a\\b".to_vec());
    }

    #[test]
    fn unknown_escapes_reach_the_terminal_unchanged() {
        // Regex classes, Windows paths and a lone trailing backslash.
        assert_eq!(single("grep '\\d+'", false), b"grep '\\d+'".to_vec());
        assert_eq!(
            single("cd C:\\Users\\me", false),
            b"cd C:\\Users\\me".to_vec()
        );
        assert_eq!(single("echo \\", false), b"echo \\".to_vec());
        assert_eq!(single("\\x41", false), b"\\x41".to_vec());
    }

    #[test]
    fn execution_return_is_not_duplicated_after_an_escape_carriage_return() {
        assert_eq!(single("reboot\\r", true), b"reboot\r".to_vec());
        assert_eq!(single("reboot\\n", true), b"reboot\n".to_vec());
        assert_eq!(single("reboot\\r", false), b"reboot\r".to_vec());
    }

    #[test]
    fn pause_splits_the_script_and_delays_what_follows() {
        assert_eq!(
            chunks("enable\\psecret", true),
            vec![
                (Duration::ZERO, b"enable".to_vec()),
                (Duration::from_secs(1), b"secret\r".to_vec()),
            ]
        );
    }

    #[test]
    fn stacked_pauses_wait_once_per_escape() {
        assert_eq!(
            chunks("a\\p\\pb", false),
            vec![
                (Duration::ZERO, b"a".to_vec()),
                (Duration::from_secs(2), b"b".to_vec()),
            ]
        );
    }

    #[test]
    fn a_pause_before_text_is_not_sent_before_it_finishes_waiting() {
        assert_eq!(
            chunks("\\pwhoami", true),
            vec![(Duration::from_secs(1), b"whoami\r".to_vec())]
        );
    }

    #[test]
    fn a_pause_with_nothing_after_it_changes_nothing() {
        // The trailing pause has nothing to wait for, so the execution return
        // still lands on the text the user typed.
        assert_eq!(single("reboot\\p", true), b"reboot\r".to_vec());
        assert_eq!(single("reboot\\p", false), b"reboot".to_vec());
    }

    #[test]
    fn a_script_of_only_pauses_stays_literal() {
        assert_eq!(single("\\p", false), b"\\p".to_vec());
        assert_eq!(single("\\p\\p", true), b"\\p\\p\r".to_vec());
    }

    #[test]
    fn multiline_commands_send_one_enter_per_editor_break_in_one_write() {
        for ending in ["\n", "\r\n", "\r"] {
            let script = ["echo 1", "echo 2", "echo 3"].join(ending);
            assert_eq!(single(&script, true), b"echo 1\recho 2\recho 3\r");
            assert_eq!(single(&script, false), b"echo 1\recho 2\recho 3");
            for execute in [false, true] {
                assert_eq!(
                    single(&format!("{script}{ending}"), execute),
                    b"echo 1\recho 2\recho 3\r"
                );
            }
        }
    }

    #[test]
    fn mixed_editor_breaks_preserve_blank_lines_and_explicit_escapes() {
        assert_eq!(
            single("a\n\r\nb\\n c\\r\\n\rd", true),
            b"a\r\rb\n c\r\n\rd\r"
        );
    }

    #[test]
    fn pauses_split_multi_line_scripts_into_staged_writes() {
        assert_eq!(
            chunks("conf t\\pinterface gi0/1\\pshutdown", true),
            vec![
                (Duration::ZERO, b"conf t".to_vec()),
                (Duration::from_secs(1), b"interface gi0/1".to_vec()),
                (Duration::from_secs(1), b"shutdown\r".to_vec()),
            ]
        );
    }

    #[test]
    fn securecrt_style_layout_breaks_after_a_cr_pause_are_not_sent() {
        let script = "user\\r\\p\npassword\\r\\p\nsu\\r\\p\nroot-password\\r\\p\n";
        assert_eq!(
            chunks(script, true),
            vec![
                (Duration::ZERO, b"user\r".to_vec()),
                (Duration::from_secs(1), b"password\r".to_vec()),
                (Duration::from_secs(1), b"su\r".to_vec()),
                (Duration::from_secs(1), b"root-password\r".to_vec()),
            ]
        );
    }

    #[test]
    fn layout_breaks_after_a_cr_pause_drop_crlf_and_blank_lines() {
        assert_eq!(
            chunks("a\\r\\p\r\n\r\nb", false),
            vec![
                (Duration::ZERO, b"a\r".to_vec()),
                (Duration::from_secs(1), b"b".to_vec()),
            ]
        );
    }

    #[test]
    fn escaped_line_feed_after_a_cr_pause_is_still_sent() {
        assert_eq!(
            chunks("a\\r\\p\\nb", false),
            vec![
                (Duration::ZERO, b"a\r".to_vec()),
                (Duration::from_secs(1), b"\nb".to_vec()),
            ]
        );
    }

    #[test]
    fn line_breaks_after_a_pause_without_a_cr_remain_input() {
        assert_eq!(
            chunks("conf t\\p\ninterface gi0/1\\p\nshutdown", true),
            vec![
                (Duration::ZERO, b"conf t".to_vec()),
                (Duration::from_secs(1), b"\rinterface gi0/1".to_vec()),
                (Duration::from_secs(1), b"\rshutdown\r".to_vec()),
            ]
        );
    }

    #[test]
    fn a_lone_chunk_with_a_leading_pause_still_stages() {
        // `\pwhoami` plans as one delayed chunk: a staging gate keyed only on
        // the chunk count would drop the wait and send immediately.
        assert!(quick_command_needs_staging(&plan_quick_command(
            "\\pwhoami",
            true
        )));
        assert!(quick_command_needs_staging(&plan_quick_command(
            "\\p\\pwhoami",
            false
        )));
    }

    #[test]
    fn scripts_without_a_delayed_chunk_do_not_stage() {
        assert!(!quick_command_needs_staging(&plan_quick_command(
            "pwd", true
        )));
        // A trailing pause has nothing to wait for and is dropped.
        assert!(!quick_command_needs_staging(&plan_quick_command(
            "reboot\\p",
            true
        )));
        // A pauses-only script falls back to its literal text, not a wait.
        assert!(!quick_command_needs_staging(&plan_quick_command(
            "\\p", false
        )));
        assert!(quick_command_needs_staging(&plan_quick_command(
            "enable\\psecret",
            false
        )));
    }
}
