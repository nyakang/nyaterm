use std::path::Path;
use std::sync::Arc;

use gpui::{
    AppContext as _, Entity, IntoElement, KeyDownEvent, KeyUpEvent, Keystroke, MouseButton,
    ParentElement as _, Render, Styled as _, TestAppContext, VisualTestContext, div, point, px,
};
use nyaterm_core::{AiMessage, AiMessageRole};
use nyaterm_ui::text::NyaTextState;

use super::{chat_card, compact_app, compact_draw, edit_panel_snapshot, transcript_message};
use crate::features::NyaTermApp;
use crate::features::ai::panel::texts::TextOwner;
use crate::test_support::TestConfigDir;

struct OffsetAiHost {
    panel: Entity<crate::features::ai::panel::AiPanel>,
}

impl Render for OffsetAiHost {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
            .w(px(900.))
            .h(px(700.))
            .flex()
            .child(div().w(px(500.)).flex_none())
            .child(div().w(px(320.)).h_full().child(self.panel.clone()))
    }
}

fn hosted(cx: &mut TestAppContext, root: &Path) -> (Entity<NyaTermApp>, VisualTestContext) {
    cx.update(nyaterm_ui::init_components);
    let app = compact_app(cx, root);
    let panel = app.read_with(cx, |app, _| app.ai_panel.clone());
    let (_, mut vcx) = cx.add_window_view(move |window, cx| {
        let host = cx.new(|_| OffsetAiHost { panel });
        nyaterm_ui::nya_root(host, window, cx)
    });
    compact_draw(&app, &mut vcx);
    (app, vcx)
}

fn load_messages(app: &Entity<NyaTermApp>, vcx: &mut VisualTestContext, messages: Vec<AiMessage>) {
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            let session = app.ai.chat_session_id().to_string();
            let job = app.ai.begin_history_operation("fixture").unwrap();
            let mut messages = messages;
            for message in &mut messages {
                message.session_id = session.clone();
            }
            assert!(app.ai.finish_history_message_load(
                job,
                &session,
                session.clone(),
                Ok(messages),
                "fixture".into()
            ));
            app.flush_ai_panel_snapshot(cx);
        })
    });
    compact_draw(app, vcx);
}

fn load_message(app: &Entity<NyaTermApp>, vcx: &mut VisualTestContext, text: &str) {
    let mut message: AiMessage = (*transcript_message(0)).clone();
    message.content = text.into();
    load_messages(app, vcx, vec![message]);
}

fn message_state(app: &Entity<NyaTermApp>, vcx: &mut VisualTestContext) -> NyaTextState {
    vcx.update(|_, cx| {
        app.read(cx)
            .ai_panel
            .read(cx)
            .text_state(TextOwner::Message("message-0".into()), "answer")
            .unwrap()
    })
}

fn press_key(vcx: &mut VisualTestContext, key: &str) {
    let keystroke =
        vcx.update(|_, cx| Keystroke::parse_with_os(key, cx.platform_info().os).unwrap());
    vcx.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    vcx.simulate_event(KeyUpEvent { keystroke });
}

fn open_menu(app: &Entity<NyaTermApp>, vcx: &mut VisualTestContext) {
    let text = vcx
        .debug_bounds("ai-text-Message(\"message-0\")-answer")
        .unwrap();
    assert!(text.left() >= px(500.));
    let position = point(text.right() - px(1.), text.top() + px(8.));
    vcx.simulate_mouse_down(position, MouseButton::Right, Default::default());
    vcx.simulate_mouse_up(position, MouseButton::Right, Default::default());
    compact_draw(app, vcx);
    vcx.update(|window, cx| assert!(nyaterm_ui::nya_popup_is_active(window, cx)));
}

#[gpui::test]
fn menu_disables_actions_without_selection_and_copy_uses_opening_snapshot(cx: &mut TestAppContext) {
    let root = TestConfigDir::new("nyaterm-ai-text-menu");
    let _cleanup = crate::test_support::TestAppCleanup::new(cx);
    let (app, ref mut vcx) = hosted(cx, root.path());
    let source = "\n  中文 😀\n\tsecond line  \n";
    load_message(&app, vcx, source);
    vcx.update(|_, cx| {
        cx.write_clipboard(
            gpui::ClipboardKind::Standard,
            gpui::ClipboardItem::new_string("unchanged".into()),
        )
    });
    open_menu(&app, vcx);
    vcx.simulate_keystrokes("down down enter");
    compact_draw(&app, vcx);
    vcx.update(|_, cx| {
        assert_eq!(
            cx.read_clipboard(gpui::ClipboardKind::Standard)
                .unwrap()
                .text()
                .unwrap(),
            "unchanged"
        );
        assert_eq!(app.read(cx).ai.chat_quote(), None);
    });
    vcx.simulate_keystrokes("escape");
    compact_draw(&app, vcx);
    vcx.update(|window, cx| assert!(!nyaterm_ui::nya_popup_is_active(window, cx)));
    let state = message_state(&app, vcx);
    vcx.update(|window, cx| {
        state.select_all(cx);
        state.focus(window, cx);
    });
    compact_draw(&app, vcx);
    open_menu(&app, vcx);
    vcx.update(|_, cx| state.set_text("replacement", cx));
    compact_draw(&app, vcx);
    vcx.simulate_keystrokes("down down enter");
    compact_draw(&app, vcx);
    vcx.update(|_, cx| {
        assert_eq!(
            cx.read_clipboard(gpui::ClipboardKind::Standard)
                .unwrap()
                .text()
                .unwrap(),
            source
        )
    });
    // A fresh copy retains its live selection after dismissing the popup.
    vcx.update(|_, cx| state.set_text(source, cx));
    compact_draw(&app, vcx);
    vcx.update(|window, cx| {
        state.select_all(cx);
        state.focus(window, cx);
    });
    compact_draw(&app, vcx);
    open_menu(&app, vcx);
    vcx.simulate_keystrokes("down down enter");
    compact_draw(&app, vcx);
    vcx.update(|_, cx| assert_eq!(state.selected_text(cx), source));
}

#[gpui::test]
fn quote_trims_snapshot_and_leaves_focus_on_ai_prompt(cx: &mut TestAppContext) {
    let root = TestConfigDir::new("nyaterm-ai-text-quote");
    let _cleanup = crate::test_support::TestAppCleanup::new(cx);
    let (app, ref mut vcx) = hosted(cx, root.path());
    load_message(&app, vcx, "  first\n  second  \n");
    let state = message_state(&app, vcx);
    vcx.update(|window, cx| {
        state.select_all(cx);
        state.focus(window, cx);
    });
    compact_draw(&app, vcx);
    open_menu(&app, vcx);
    vcx.simulate_keystrokes("down enter");
    compact_draw(&app, vcx);
    vcx.update(|window, cx| {
        assert_eq!(app.read(cx).ai.chat_quote(), Some("first\n  second"));
        let input = app.read(cx).existing_text_input("ai.chat.prompt").unwrap();
        assert_eq!(
            window.focused(cx),
            Some(input.read(cx).component_focus_handle(cx))
        );
        assert!(!nyaterm_ui::nya_popup_is_active(window, cx));
    });
}

#[gpui::test]
fn streaming_reuses_text_state_and_switching_conversation_releases_selection(
    cx: &mut TestAppContext,
) {
    let root = TestConfigDir::new("nyaterm-ai-text-state");
    let _cleanup = crate::test_support::TestAppCleanup::new(cx);
    let (app, ref mut vcx) = hosted(cx, root.path());
    load_message(&app, vcx, "first");
    let state = message_state(&app, vcx);
    let bounds = vcx
        .debug_bounds("ai-text-Message(\"message-0\")-answer")
        .unwrap();
    let start = point(bounds.left(), bounds.top() + px(6.));
    let end = point(bounds.right() - px(1.), bounds.top() + px(6.));
    vcx.simulate_mouse_down(start, MouseButton::Left, Default::default());
    vcx.simulate_mouse_move(end, Some(MouseButton::Left), Default::default());
    vcx.simulate_mouse_up(end, MouseButton::Left, Default::default());
    compact_draw(&app, vcx);
    edit_panel_snapshot(&app, vcx, |snapshot| {
        let mut message = (*snapshot.messages[0]).clone();
        message.content.push_str("\nsecond");
        snapshot.messages = vec![Arc::new(message)].into();
    });
    vcx.update(|window, cx| {
        assert_eq!(state.selected_text(cx), "first");
        let scope = app.read(cx).ai_panel.read(cx).texts.scope.clone();
        assert_eq!(scope.selected_text(window, cx), "first");
    });
    vcx.simulate_keystrokes("secondary-c");
    vcx.update(|_, cx| {
        assert_eq!(
            cx.read_clipboard(gpui::ClipboardKind::Standard)
                .unwrap()
                .text()
                .unwrap(),
            "first"
        );
    });
    edit_panel_snapshot(&app, vcx, |snapshot| {
        let mut message = (*snapshot.messages[0]).clone();
        message.content = "replacement".into();
        snapshot.messages = vec![Arc::new(message)].into();
    });
    vcx.update(|_, cx| assert_eq!(state.selected_text(cx), ""));
    let current = message_state(&app, vcx);
    vcx.update(|_, cx| current.select_all(cx));
    edit_panel_snapshot(&app, vcx, |snapshot| {
        snapshot.current_ai_session_id = "another-session".into()
    });
    vcx.update(|window, cx| {
        assert_eq!(current.selected_text(cx), "");
        let scope = app.read(cx).ai_panel.read(cx).texts.scope.clone();
        assert_eq!(scope.selected_text(window, cx), "");
    });
    edit_panel_snapshot(&app, vcx, |snapshot| snapshot.messages = Vec::new().into());
    vcx.update(|_, cx| {
        assert!(
            app.read(cx)
                .ai_panel
                .read(cx)
                .text_state(TextOwner::Message("message-0".into()), "answer")
                .is_none()
        )
    });
}

#[gpui::test]
fn collapsing_reasoning_clears_only_its_selection(cx: &mut TestAppContext) {
    let root = TestConfigDir::new("nyaterm-ai-text-collapse");
    let _cleanup = crate::test_support::TestAppCleanup::new(cx);
    let (app, ref mut vcx) = hosted(cx, root.path());
    edit_panel_snapshot(&app, vcx, |snapshot| {
        let mut message = (*transcript_message(0)).clone();
        message.role = AiMessageRole::Assistant;
        message.content = "answer".into();
        message.reasoning_content = Some("reasoning".into());
        snapshot.messages = vec![Arc::new(message)].into();
        snapshot.expanded_message_thoughts = vec!["message-0".into()].into();
    });
    let thought = vcx.update(|_, cx| {
        app.read(cx)
            .ai_panel
            .read(cx)
            .text_state(TextOwner::Message("message-0".into()), "thought")
            .unwrap()
    });
    vcx.update(|_, cx| thought.select_all(cx));
    edit_panel_snapshot(&app, vcx, |snapshot| {
        snapshot.expanded_message_thoughts = Default::default()
    });
    vcx.update(|_, cx| assert_eq!(thought.selected_text(cx), ""));
}

#[gpui::test]
fn message_copy_buttons_write_the_displayed_text_to_clipboard(cx: &mut TestAppContext) {
    let root = TestConfigDir::new("nyaterm-ai-copy");
    let _cleanup = crate::test_support::TestAppCleanup::new(cx);
    let (app, ref mut vcx) = hosted(cx, root.path());
    let mut user = (*transcript_message(0)).clone();
    user.content = "copy this <think>literal prompt</think>".into();
    let mut assistant = (*transcript_message(1)).clone();
    assistant.role = AiMessageRole::Assistant;
    assistant.content = "<think>embedded reasoning</think>**bold** answer".into();
    assistant.reasoning_content = Some("separate reasoning".into());
    load_messages(&app, vcx, vec![user, assistant]);
    for (selector, expected) in [
        (
            "ai-copy-message-0",
            "copy this <think>literal prompt</think>",
        ),
        ("ai-copy-message-1", "**bold** answer"),
    ] {
        let button = vcx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("missing copy control for {selector}"));
        vcx.simulate_click(button.center(), gpui::Modifiers::default());
        compact_draw(&app, vcx);
        vcx.update(|_, cx| {
            assert_eq!(
                cx.read_clipboard(gpui::ClipboardKind::Standard)
                    .unwrap()
                    .text()
                    .unwrap(),
                expected
            );
        });
    }
}

#[gpui::test]
fn command_copy_keeps_the_complete_script_when_only_a_preview_is_visible(cx: &mut TestAppContext) {
    let root = TestConfigDir::new("nyaterm-ai-preview-copy");
    let _cleanup = crate::test_support::TestAppCleanup::new(cx);
    let (app, ref mut vcx) = hosted(cx, root.path());
    let user = (*transcript_message(0)).clone();
    let mut assistant = (*transcript_message(1)).clone();
    assistant.role = AiMessageRole::Assistant;
    let command = "printf '%s\\n' '中文 😀'\n".repeat(24);
    let mut card = chat_card("agent-fixture");
    card.command = command.clone();
    assistant.command_cards = vec![card];
    load_messages(&app, vcx, vec![user, assistant]);
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.ai.toggle_execution_group("message-0".into());
            app.flush_ai_panel_snapshot(cx);
        });
    });
    compact_draw(&app, vcx);
    let preview = vcx.debug_bounds("ai-command-body-agent-fixture").unwrap();
    assert!(preview.size.height <= px(116.));
    vcx.simulate_mouse_move(preview.center(), None, Default::default());
    compact_draw(&app, vcx);
    let copy = vcx.debug_bounds("ai-command-copy-agent-fixture").unwrap();
    vcx.simulate_click(copy.center(), Default::default());
    compact_draw(&app, vcx);
    vcx.update(|_, cx| {
        assert_eq!(
            cx.read_clipboard(gpui::ClipboardKind::Standard)
                .unwrap()
                .text()
                .unwrap(),
            command
        );
        assert!(app.read(cx).ai.expanded_command_scripts().is_empty());
    });
    assert_eq!(
        vcx.debug_bounds("ai-command-body-agent-fixture")
            .unwrap()
            .size,
        preview.size
    );
}

#[gpui::test]
fn tool_more_menu_can_toggle_command_details_with_the_keyboard(cx: &mut TestAppContext) {
    let root = TestConfigDir::new("nyaterm-ai-command-more");
    let _cleanup = crate::test_support::TestAppCleanup::new(cx);
    let (app, ref mut vcx) = hosted(cx, root.path());
    let user = (*transcript_message(0)).clone();
    let mut assistant = (*transcript_message(1)).clone();
    assistant.role = AiMessageRole::Assistant;
    assistant.command_cards = vec![chat_card("agent-fixture")];
    load_messages(&app, vcx, vec![user, assistant]);
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.ai.toggle_execution_group("message-0".into());
            app.flush_ai_panel_snapshot(cx);
        });
    });
    compact_draw(&app, vcx);
    for expected_open in [true, false] {
        let more = vcx.debug_bounds("ai-command-more-agent-fixture").unwrap();
        vcx.simulate_mouse_move(more.center(), None, Default::default());
        compact_draw(&app, vcx);
        vcx.simulate_click(more.center(), Default::default());
        compact_draw(&app, vcx);
        vcx.update(|window, cx| assert!(nyaterm_ui::nya_popup_is_active(window, cx)));
        // Details is last and may already be selected when the menu reopens checked.
        press_key(vcx, "end");
        press_key(vcx, "enter");
        compact_draw(&app, vcx);
        vcx.update(|window, cx| {
            assert!(!nyaterm_ui::nya_popup_is_active(window, cx));
            assert_eq!(
                app.read(cx)
                    .ai
                    .expanded_command_details()
                    .contains("agent-fixture"),
                expected_open
            );
        });
    }
}

#[gpui::test]
fn code_copy_buttons_copy_each_blocks_literal_code(cx: &mut TestAppContext) {
    let root = TestConfigDir::new("nyaterm-ai-code-copy");
    let _cleanup = crate::test_support::TestAppCleanup::new(cx);
    let (app, ref mut vcx) = hosted(cx, root.path());
    let mut assistant = (*transcript_message(0)).clone();
    assistant.role = AiMessageRole::Assistant;
    assistant.content =
        "```rust\nlet answer = 42;\n```\n\n```python\nprint(\"中文 😀\")\n```".into();
    load_messages(&app, vcx, vec![assistant]);
    for (selector, expected) in [
        ("ai-code-copy-0", "let answer = 42;"),
        ("ai-code-copy-30", "print(\"中文 😀\")"),
    ] {
        let button = vcx.debug_bounds(selector).expect("code copy button");
        vcx.simulate_click(button.center(), Default::default());
        compact_draw(&app, vcx);
        vcx.update(|_, cx| {
            assert_eq!(
                cx.read_clipboard(gpui::ClipboardKind::Standard)
                    .unwrap()
                    .text()
                    .unwrap(),
                expected
            );
        });
    }
}

#[gpui::test]
fn tab_navigation_can_activate_code_and_message_copy_buttons(cx: &mut TestAppContext) {
    let root = TestConfigDir::new("nyaterm-ai-keyboard-copy");
    let _cleanup = crate::test_support::TestAppCleanup::new(cx);
    let (app, ref mut vcx) = hosted(cx, root.path());
    let mut assistant = (*transcript_message(0)).clone();
    assistant.role = AiMessageRole::Assistant;
    let markdown = "```sh\nprintf hello\n```";
    assistant.content = markdown.into();
    load_messages(&app, vcx, vec![assistant]);
    let state = message_state(&app, vcx);
    vcx.update(|window, cx| state.focus(window, cx));
    compact_draw(&app, vcx);
    press_key(vcx, "tab");
    compact_draw(&app, vcx);
    press_key(vcx, "enter");
    compact_draw(&app, vcx);
    vcx.update(|_, cx| {
        assert_eq!(
            cx.read_clipboard(gpui::ClipboardKind::Standard)
                .unwrap()
                .text()
                .unwrap(),
            "printf hello"
        );
    });
    press_key(vcx, "tab");
    compact_draw(&app, vcx);
    press_key(vcx, "space");
    compact_draw(&app, vcx);
    vcx.update(|_, cx| {
        assert_eq!(
            cx.read_clipboard(gpui::ClipboardKind::Standard)
                .unwrap()
                .text()
                .unwrap(),
            markdown
        );
    });
}

#[gpui::test]
fn more_menu_copies_only_conversation_bubbles_and_rejects_stale_actions(cx: &mut TestAppContext) {
    let root = TestConfigDir::new("nyaterm-ai-more");
    let _cleanup = crate::test_support::TestAppCleanup::new(cx);
    let (app, ref mut vcx) = hosted(cx, root.path());
    let menu = |vcx: &mut VisualTestContext| {
        vcx.update(|_, cx| app.update(cx, |app, cx| app.ai_more_items(cx)))
    };
    let empty = menu(vcx);
    assert_eq!(empty.len(), 3);
    assert!(empty[..2].iter().all(|item| item.test_presentation().3));
    assert_eq!(empty[2].test_label(), nyaterm_i18n::t!("settings.title"));
    assert!(!empty[2].test_presentation().3);

    let mut messages: Vec<_> = (0..6).map(|i| (*transcript_message(i)).clone()).collect();
    messages[0].role = AiMessageRole::System;
    messages[0].content = "system instructions".into();
    messages[1].content = "first question".into();
    messages[2].role = AiMessageRole::Assistant;
    messages[2].content = "<think>private</think>**first answer**".into();
    messages[3].content = "second question".into();
    messages[4].role = AiMessageRole::Assistant;
    messages[4].content = "tool narration".into();
    messages[4].command_cards.push(chat_card("agent-test"));
    messages[5].role = AiMessageRole::Assistant;
    messages[5].reasoning_content = Some("private reasoning".into());
    messages[5].content = "final answer".into();
    load_messages(&app, vcx, messages);
    let items = menu(vcx);
    assert_eq!(items[0].test_label(), nyaterm_i18n::t!("skills.library"));
    let choices = items[0].children().unwrap();
    assert_eq!(choices.len(), 2);
    assert_eq!(
        choices[0].test_label(),
        nyaterm_i18n::t!("skills.summarize")
    );
    assert_eq!(choices[1].test_label(), nyaterm_i18n::t!("skills.generate"));
    assert_eq!(items[1].test_label(), nyaterm_i18n::t!("ai.copyContent"));
    assert!(!items[1].test_presentation().3);
    vcx.update(|window, cx| {
        use nyaterm_ui::NyaDialogWindowExt as _;
        let click = gpui::ClickEvent::default();
        items[1].test_on_click().unwrap()(&click, window, cx);
        let you = nyaterm_i18n::t!("ai.you");
        assert_eq!(
            cx.read_clipboard(gpui::ClipboardKind::Standard).unwrap().text().unwrap(),
            format!("**{you}**\n\nfirst question\n\n**AI**\n\n**first answer**\n\n**{you}**\n\nsecond question\n\n**AI**\n\nfinal answer")
        );
        app.update(cx, |app, cx| app.start_new_ai_chat(cx));
        choices[0].test_on_click().unwrap()(&click, window, cx);
        assert!(!window.has_active_nya_dialog(cx));
        items[2].test_on_click().unwrap()(&click, window, cx);
        assert_eq!(app.read(cx).shell.settings_active_tab(), crate::models::SettingsTab::AiGeneral);
    });
}
