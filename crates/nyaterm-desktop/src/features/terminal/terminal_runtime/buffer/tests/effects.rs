use super::super::effects::{
    MAX_OSC52_REPLY_CHARS, limit_osc52_clipboard_reply_text, queue_osc52_clipboard_load_replies,
    terminal_effects_need_ui_apply,
};
use nyaterm_terminal::{TerminalClipboardLoad, TerminalEffects};
use std::sync::Arc;

#[test]
fn osc52_clipboard_reply_limit_borrows_small_text() {
    let text = "small clipboard";
    let limited = limit_osc52_clipboard_reply_text(text);
    assert!(matches!(limited, std::borrow::Cow::Borrowed(_)));
    assert_eq!(limited.as_ref(), text);
}
#[test]
fn osc52_clipboard_reply_limit_preserves_utf8_boundary() {
    let text = format!("{}界", "好".repeat(MAX_OSC52_REPLY_CHARS));
    let limited = limit_osc52_clipboard_reply_text(&text);
    assert!(matches!(limited, std::borrow::Cow::Owned(_)));
    assert_eq!(limited.chars().count(), MAX_OSC52_REPLY_CHARS);
    assert!(limited.chars().all(|ch| ch == '好'));
}
#[test]
fn osc52_clipboard_load_reply_uses_empty_text_when_clipboard_unavailable() {
    let mut formatters: Vec<TerminalClipboardLoad> = vec![Arc::new(|text| format!("reply:{text}"))];
    let mut replies = Vec::new();

    queue_osc52_clipboard_load_replies(&mut formatters, "", &mut replies);

    assert!(formatters.is_empty());
    assert_eq!(replies, vec![b"reply:".to_vec()]);
}
#[test]
fn terminal_effects_skip_ui_apply_for_plain_output() {
    assert!(!terminal_effects_need_ui_apply(&TerminalEffects::default()));

    let effects = TerminalEffects {
        bell: true,
        ..TerminalEffects::default()
    };
    assert!(terminal_effects_need_ui_apply(&effects));

    let mut effects = TerminalEffects::default();
    effects.pty_write.push(b"\x1b[6n".to_vec());
    assert!(terminal_effects_need_ui_apply(&effects));

    let effects = TerminalEffects {
        shell_command_finished: true,
        ..TerminalEffects::default()
    };
    assert!(terminal_effects_need_ui_apply(&effects));
}
