//! Pure, tolerant editor projections. Ranges are UTF-8 byte offsets into the supplied source.

use std::ops::Range;

pub const KEYWORDS: &[&str] = &[
    "let", "if", "else", "while", "for", "in", "break", "continue", "return", "try", "catch",
    "spawn", "true", "false",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuiltinMetadata {
    pub name: &'static str,
    pub signature: &'static str,
    pub summary: &'static str,
}

pub const BUILTINS: &[BuiltinMetadata] = &[
    BuiltinMetadata {
        name: "connect",
        signature: "connect(\"alias\")",
        summary: "Open a bound saved connection and return its session.",
    },
    BuiltinMetadata {
        name: "attach",
        signature: "attach(\"alias\")",
        summary: "Use a bound open terminal and return its session.",
    },
    BuiltinMetadata {
        name: "secret",
        signature: "secret(\"alias\")",
        summary: "Return an opaque bound secret reference for sending.",
    },
    BuiltinMetadata {
        name: "send",
        signature: "send(session, value)",
        summary: "Send text or a secret reference to a session.",
    },
    BuiltinMetadata {
        name: "sendln",
        signature: "sendln(session, value)",
        summary: "Send text or a secret reference followed by Enter.",
    },
    BuiltinMetadata {
        name: "send_key",
        signature: "send_key(session, \"key\")",
        summary: "Send a supported terminal key using the terminal's current mode.",
    },
    BuiltinMetadata {
        name: "disconnect",
        signature: "disconnect(session)",
        summary: "Close the session.",
    },
    BuiltinMetadata {
        name: "discard_pending",
        signature: "discard_pending(session)",
        summary: "Discard unconsumed output preceding this call's ordered boundary.",
    },
    BuiltinMetadata {
        name: "wait",
        signature: "wait(session, text[, timeout])",
        summary: "Wait for literal text; the timeout defaults to 30000 milliseconds.",
    },
    BuiltinMetadata {
        name: "wait_regex",
        signature: "wait_regex(session, pattern[, timeout])",
        summary: "Wait for a Rust regular expression and return the match and groups.",
    },
    BuiltinMetadata {
        name: "wait_any",
        signature: "wait_any(session, patterns[, timeout])",
        summary: "Wait for the leftmost of up to 32 text or regex patterns.",
    },
    BuiltinMetadata {
        name: "text",
        signature: "text(value)",
        summary: "Create a literal pattern for wait_any.",
    },
    BuiltinMetadata {
        name: "regex",
        signature: "regex(value)",
        summary: "Create a regular-expression pattern for wait_any.",
    },
    BuiltinMetadata {
        name: "sleep",
        signature: "sleep(milliseconds)",
        summary: "Delay for 0 to 86400000 milliseconds; pausing freezes the delay.",
    },
    BuiltinMetadata {
        name: "log",
        signature: "log(message)",
        summary: "Append an explicit string to this run's log.",
    },
    BuiltinMetadata {
        name: "fail",
        signature: "fail(message)",
        summary: "Raise a catchable failure with an explicit message.",
    },
    BuiltinMetadata {
        name: "join",
        signature: "join(task)",
        summary: "Wait for an owned child task and return its result.",
    },
    BuiltinMetadata {
        name: "cancel",
        signature: "cancel(task)",
        summary: "Request cancellation of an owned child task.",
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemanticKind {
    Keyword,
    Builtin,
    String,
    Comment,
    Number,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticSpan {
    pub range: Range<usize>,
    pub kind: SemanticKind,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditorAnalysis {
    /// Sorted, nonoverlapping spans on UTF-8 character boundaries.
    pub spans: Vec<SemanticSpan>,
    /// Complete multiline brace pairs, including both braces, sorted by opening offset.
    /// Unclosed braces and braces inside comments or strings never produce folds.
    pub fold_ranges: Vec<Range<usize>>,
}

/// Scan unfinished source without requiring it to parse or type-check.
pub fn analyze(source: &str) -> EditorAnalysis {
    let bytes = source.as_bytes();
    let mut result = EditorAnalysis::default();
    let mut braces = Vec::new();
    let mut offset = 0;
    let mut line = 0;
    while offset < bytes.len() {
        let start = offset;
        let kind = if bytes[offset..].starts_with(b"//") {
            offset += 2;
            while offset < bytes.len() && bytes[offset] != b'\n' {
                offset += 1;
            }
            Some(SemanticKind::Comment)
        } else if bytes[offset] == b'"' || bytes[offset..].starts_with(b"r\"") {
            let raw = bytes[offset] == b'r';
            offset += if raw { 2 } else { 1 };
            while offset < bytes.len() {
                match bytes[offset] {
                    b'"' => {
                        offset += 1;
                        break;
                    }
                    b'\\' if !raw => {
                        offset += 1;
                        if let Some(ch) = source[offset..].chars().next() {
                            offset += ch.len_utf8();
                        }
                    }
                    _ => {
                        offset += source[offset..]
                            .chars()
                            .next()
                            .expect("source character")
                            .len_utf8();
                    }
                }
            }
            Some(SemanticKind::String)
        } else if bytes[offset].is_ascii_digit() {
            while offset < bytes.len() && bytes[offset].is_ascii_digit() {
                offset += 1;
            }
            Some(SemanticKind::Number)
        } else if bytes[offset].is_ascii_alphabetic() || bytes[offset] == b'_' {
            offset += 1;
            while offset < bytes.len()
                && (bytes[offset].is_ascii_alphanumeric() || bytes[offset] == b'_')
            {
                offset += 1;
            }
            let name = &source[start..offset];
            if KEYWORDS.contains(&name) {
                Some(SemanticKind::Keyword)
            } else if source[offset..].trim_start().starts_with('(')
                && BUILTINS.iter().any(|builtin| builtin.name == name)
            {
                Some(SemanticKind::Builtin)
            } else {
                None
            }
        } else {
            match bytes[offset] {
                b'{' => braces.push((offset, line)),
                b'}' => {
                    if let Some((open, opening_line)) = braces.pop()
                        && opening_line < line
                    {
                        result.fold_ranges.push(open..offset + 1);
                    }
                }
                _ => {}
            }
            offset += source[offset..]
                .chars()
                .next()
                .expect("source character")
                .len_utf8();
            None
        };
        if let Some(kind) = kind {
            result.spans.push(SemanticSpan {
                range: start..offset,
                kind,
            });
        }
        line += bytes[start..offset]
            .iter()
            .filter(|byte| **byte == b'\n')
            .count();
    }
    result.fold_ranges.sort_unstable_by_key(|range| range.start);
    result
}
