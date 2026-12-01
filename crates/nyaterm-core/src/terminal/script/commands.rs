//! Conservative, source-preserving command boundaries for note run buttons.
use std::ops::Range;

use super::{MAX_SCRIPT_BYTES, ScriptLanguage};

// Each group creates an interactive control. Large runbooks keep whole-script
// execution rather than constructing thousands of buttons in one UI update.
const MAX_COMMAND_GROUPS: usize = 256;

/// `None` means that the entire block must remain a single script. This is a
/// deliberately small lexical subset, not a shell parser or authorization check.
pub fn command_ranges(language: ScriptLanguage, source: &str) -> Option<Vec<Range<usize>>> {
    if !matches!(
        language,
        ScriptLanguage::Sh | ScriptLanguage::Bash | ScriptLanguage::Zsh
    ) || source.len() > MAX_SCRIPT_BYTES
        || source
            .chars()
            .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\r' | '\t'))
    {
        return None;
    }
    let bytes = source.as_bytes();
    let mut ranges = Vec::new();
    let mut start = 0;
    let mut index = 0;
    let mut quote = None;
    let mut word = String::new();
    let mut in_word = false;
    let mut has_command = false;
    let mut continued = false;
    let mut comment = false;
    while index < bytes.len() {
        let byte = bytes[index];
        if matches!(byte, b'\r' | b'\n') {
            if quote.is_some() {
                return None;
            }
            check_word(&mut word)?;
            let end = index;
            index += if byte == b'\r' && bytes.get(index + 1) == Some(&b'\n') {
                2
            } else {
                1
            };
            if has_command {
                ranges.push(start..end);
            }
            start = index;
            has_command = false;
            in_word = false;
            continued = false;
            comment = false;
            continue;
        }
        if comment {
            index += 1;
            continue;
        }
        if byte == b'\\' && quote != Some(b'\'') {
            let next = *bytes.get(index + 1)?;
            if matches!(next, b'\n' | b'\r') {
                if quote.is_some() {
                    return None;
                }
                index += if next == b'\r' && bytes.get(index + 2) == Some(&b'\n') {
                    3
                } else {
                    2
                };
                continued = true;
                continue;
            }
            // Preserve escaped reserved words for conservative rejection below.
            word.push(next as char);
            in_word = true;
            has_command = true;
            continued = false;
            index += 2;
            continue;
        }
        if let Some(delimiter) = quote {
            if byte == delimiter {
                quote = None;
            } else if delimiter == b'"'
                && (byte == b'`'
                    || (byte == b'$' && matches!(bytes.get(index + 1), Some(b'(' | b'{'))))
            {
                return None;
            }
            index += 1;
            continue;
        }
        match byte {
            b'\'' | b'"' => {
                quote = Some(byte);
                in_word = true;
                has_command = true;
                continued = false;
            }
            b'#' if !in_word => comment = true,
            b' ' | b'\t' => {
                check_word(&mut word)?;
                in_word = false;
            }
            b';' | b'&' | b'|' | b'(' | b')' | b'{' | b'}' | b'<' | b'>' | b'`' => return None,
            _ => {
                word.push(byte as char);
                in_word = true;
                has_command = true;
                continued = false;
            }
        }
        index += 1;
    }
    if quote.is_some() || continued {
        return None;
    }
    check_word(&mut word)?;
    if has_command {
        ranges.push(start..source.len());
    }
    (ranges.len() <= MAX_COMMAND_GROUPS).then_some(ranges)
}

fn check_word(word: &mut String) -> Option<()> {
    // Reject even ambiguous argument positions: false negatives only remove
    // individual run buttons, whereas false positives could split a program.
    let reserved = matches!(
        word.as_str(),
        "if" | "then"
            | "elif"
            | "else"
            | "fi"
            | "for"
            | "while"
            | "until"
            | "do"
            | "done"
            | "case"
            | "esac"
            | "in"
            | "function"
            | "select"
            | "time"
            | "coproc"
            | "!"
            | "[["
            | "]]"
            | "repeat"
            | "foreach"
            | "end"
            | "always"
    );
    word.clear();
    (!reserved).then_some(())
}

#[cfg(test)]
mod tests {
    use super::command_ranges;
    use crate::terminal::script::ScriptLanguage;

    #[test]
    fn keeps_docker_continuations_together_and_preserves_source() {
        let source = "docker pull nginx\ndocker run -d \\\n  --name nginx \\\n  -p 8080:80 \\\n  nginx:latest\ndocker ps";
        let ranges = command_ranges(ScriptLanguage::Bash, source).unwrap();
        let commands: Vec<_> = ranges.into_iter().map(|range| &source[range]).collect();
        assert_eq!(
            commands,
            [
                "docker pull nginx",
                "docker run -d \\\n  --name nginx \\\n  -p 8080:80 \\\n  nginx:latest",
                "docker ps"
            ]
        );
    }

    #[test]
    fn ignores_blank_lines_and_comments_without_changing_unicode_or_crlf() {
        let source =
            "# comment\r\n\r\n  echo '中文 | ; $(x)' # comment\r\nprintf hi \\\r\n there\r\n";
        let ranges = command_ranges(ScriptLanguage::Sh, source).unwrap();
        assert_eq!(
            ranges
                .iter()
                .map(|r| &source[r.clone()])
                .collect::<Vec<_>>(),
            ["  echo '中文 | ; $(x)' # comment", "printf hi \\\r\n there"]
        );
        assert!(
            command_ranges(ScriptLanguage::Bash, "# only\n\n")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn refuses_to_split_complex_or_unfinished_programs() {
        for source in [
            "echo ok\nif true; then\npwd\nfi",
            "for x in a\ndo\necho $x\ndone",
            "f() { pwd; }",
            "cat <<'EOF'\npwd\nEOF",
            "echo $(pwd)",
            "echo \"$(pwd)\"",
            "echo `pwd`",
            "echo ${x}",
            "pwd | cat",
            "pwd && ls",
            "echo 'a\nb'",
            "echo \"unfinished",
            "echo hi \\",
            "echo hi \\\n",
            "i\\\nf true\nthen\npwd",
            "echo \u{1b}",
            "echo ok\nrepeat 3\npwd",
        ] {
            assert!(
                command_ranges(ScriptLanguage::Bash, source).is_none(),
                "{source:?}"
            );
        }
        assert!(command_ranges(ScriptLanguage::Python, "print(1)").is_none());
    }

    #[test]
    fn escaped_operators_and_hash_inside_words_are_literal() {
        let source = "echo a#b \\| \\;\necho \"hello $USER\"\npwd";
        assert_eq!(
            command_ranges(ScriptLanguage::Zsh, source).unwrap().len(),
            3
        );
    }

    #[test]
    fn excessive_group_counts_fall_back_to_the_complete_script() {
        assert_eq!(
            command_ranges(ScriptLanguage::Bash, &"pwd\n".repeat(256))
                .unwrap()
                .len(),
            256
        );
        assert!(command_ranges(ScriptLanguage::Bash, &"pwd\n".repeat(257)).is_none());
    }

    #[test]
    fn hash_after_a_quoted_word_does_not_start_a_comment() {
        let source = "echo ''#\\\ncontinued\npwd";
        let ranges = command_ranges(ScriptLanguage::Bash, source).unwrap();
        assert_eq!(ranges.len(), 2);
        assert_eq!(&source[ranges[0].clone()], "echo ''#\\\ncontinued");
        assert!(command_ranges(ScriptLanguage::Bash, "echo ''#x | cat").is_none());
    }
}
