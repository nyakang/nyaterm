use super::{
    RunbookAction, RunbookHandler, RunbookView, Target, code_presentation, has_executable_code,
    run_menu, run_tooltip, target_items,
};
use gpui::{
    AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Styled as _, TestAppContext, Window, div, px,
};
use nyaterm_ui::markdown::NyaMarkdown;
use nyaterm_ui::text::{NyaTextFormat, NyaTextState, NyaTextStyle};
use nyaterm_ui::{nya_root, theme_palette};
use std::sync::{Arc, Mutex};

#[test]
fn execution_context_is_hidden_for_prose_and_non_executable_examples() {
    for source in [
        "# Note\nplain text",
        "`bash`",
        "```json\n{}\n```",
        "````markdown\n```bash\necho example\n```\n````",
    ] {
        assert!(!has_executable_code(source), "{source}");
    }
    for source in [
        "```bash\necho yes\n```",
        "~~~sh\npwd\n~~~",
        "> ```python\n> print(1)\n> ```",
        "- ```pwsh\n  Get-Date\n  ```",
        "```json\n{}\n```\n```bash\npwd\n```",
    ] {
        assert!(has_executable_code(source), "{source}");
    }
}

#[gpui::test]
fn unavailable_default_keeps_temporary_run_and_insert_actions(cx: &mut TestAppContext) {
    cx.update(nyaterm_ui::init_components);
    let fixture = cx.new(|cx| CodeFixture {
        text: NyaTextState::new(NyaTextFormat::Markdown, "", cx),
        width: 240.,
        theme: "github-dark",
        view: RunbookView::default(),
        handler: Arc::new(|_, _, _| {}),
    });
    let (_, vcx) = cx.add_window_view(|window, cx| nya_root(fixture.clone(), window, cx));
    let actions = Arc::new(Mutex::new(Vec::new()));
    let received = actions.clone();
    let handler: RunbookHandler = Arc::new(move |action, _, _| {
        if let RunbookAction::Run {
            target,
            insert,
            code,
            ..
        } = action
        {
            received.lock().unwrap().push((target, insert, code));
        }
    });
    let view = RunbookView {
        selected_key: Some("disconnected".into()),
        selected_label: Some("Production".into()),
        targets: vec![Target {
            key: "other".into(),
            label: "Development".into(),
            details: "Development localhost".into(),
            environment: Some(nyaterm_core::terminal::script::ScriptEnvironment::Posix),
            available: true,
            insert_available: true,
            multiline_insert_available: false,
        }],
        ..Default::default()
    };
    let items = run_menu(&view, "pwd", "bash", &handler);
    assert!(items[1].test_presentation().3);
    assert!(items[2].test_presentation().3);
    let run_targets = items[items.len() - 2].children().unwrap();
    let insert_targets = items.last().unwrap().children().unwrap();
    assert!(!run_targets[0].test_presentation().3);
    assert!(!insert_targets[0].test_presentation().3);
    assert!(run_targets[0].children().is_none());
    assert!(insert_targets[0].children().is_none());
    vcx.update(|window, cx| {
        insert_targets[0].test_on_click().unwrap()(&gpui::ClickEvent::default(), window, cx);
    });
    assert_eq!(
        *actions.lock().unwrap(),
        vec![(Some("other".into()), true, "pwd".into())]
    );
    assert_eq!(view.selected_key.as_deref(), Some("disconnected"));
    let multiline = run_menu(&view, "pwd\nls", "bash", &handler);
    let run_targets = multiline[multiline.len() - 2].children().unwrap();
    let insert_targets = multiline.last().unwrap().children().unwrap();
    assert!(!run_targets[0].test_presentation().3);
    assert!(insert_targets[0].test_presentation().3);
}

#[test]
fn disconnected_target_can_be_cleared_without_any_available_sessions() {
    let view = RunbookView {
        selected_key: Some("disconnected".into()),
        selected_label: Some("Production".into()),
        ..Default::default()
    };
    let handler: RunbookHandler = Arc::new(|_, _, _| {});
    let items = target_items(&view, &handler);
    assert_eq!(items.len(), 1);
    assert!(!items[0].test_presentation().3);
    assert!(items[0].test_on_click().is_some());
}

#[test]
fn python_tooltip_uses_the_selected_shell_and_preserves_target_details() {
    use nyaterm_core::terminal::script::ScriptEnvironment;
    let mut view = RunbookView {
        selected_label: Some("Target".into()),
        selected_details: Some("Target at localhost".into()),
        selected_environment: Some(ScriptEnvironment::Posix),
        ..Default::default()
    };
    let posix = run_tooltip(&view, "python");
    assert!(posix.contains("python3"));
    assert!(posix.contains("Target at localhost"));
    view.selected_environment = Some(ScriptEnvironment::PowerShell);
    let powershell = run_tooltip(&view, "python");
    assert!(powershell.contains("python"));
    assert!(!powershell.contains("python3"));
    view.selected_environment = None;
    assert!(!run_tooltip(&view, "python").contains("python3"));
}

struct CodeFixture {
    text: NyaTextState,
    width: f32,
    theme: &'static str,
    view: RunbookView,
    handler: RunbookHandler,
}
impl Render for CodeFixture {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let palette = theme_palette(self.theme);
        let actions = code_presentation(self.view.clone(), self.handler.clone(), palette);
        div()
            .debug_selector(|| "note-code-document".into())
            .w(px(self.width))
            .child(
                NyaMarkdown::from_state(&self.text)
                    .style(NyaTextStyle::note_runbook(palette))
                    .code_block_presenter(actions),
            )
    }
}

#[gpui::test]
fn code_actions_have_their_own_lane_at_narrow_and_wide_widths(cx: &mut TestAppContext) {
    cx.update(nyaterm_ui::init_components);
    let fixture = cx.new(|cx| CodeFixture {
        text: NyaTextState::new(
            NyaTextFormat::Markdown,
            "```bash\necho first\necho second\n```",
            cx,
        ),
        width: 240.,
        theme: "github-dark",
        view: RunbookView::default(),
        handler: Arc::new(|_, _, _| {}),
    });
    let (_, vcx) = cx.add_window_view(|window, cx| nya_root(fixture.clone(), window, cx));
    for (width, theme) in [(240., "github-dark"), (640., "github-light")] {
        fixture.update(vcx, |f, cx| {
            f.width = width;
            f.theme = theme;
            cx.notify();
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();
        let document = vcx.debug_bounds("note-code-document").unwrap();
        let actions = vcx.debug_bounds("note-code-actions-0").unwrap();
        assert!(actions.left() >= document.left());
        assert!(actions.right() <= document.right());
        assert!(actions.bottom() <= document.top() + px(48.));
        assert!(
            document.size.height >= px(88.),
            "header and both code lines need independent space"
        );
        fixture.update(vcx, |f, cx| {
            f.text.select_all(cx);
            assert!(f.text.selected_text(cx).contains("echo first\necho second"));
        });
    }
}

#[gpui::test]
fn command_icons_execute_exact_groups_and_body_selection_never_runs(cx: &mut TestAppContext) {
    cx.update(nyaterm_ui::init_components);
    let sent = Arc::new(Mutex::new(Vec::new()));
    let received = sent.clone();
    let code = "docker pull nginx\ndocker run -d \\\n  --name nginx \\\n  nginx:latest\ndocker ps";
    let fixture = cx.new(|cx| CodeFixture {
        text: NyaTextState::new(
            NyaTextFormat::Markdown,
            &format!("```bash\n{code}\n```"),
            cx,
        ),
        width: 300.,
        theme: "github-dark",
        view: RunbookView {
            selected_key: Some("session".into()),
            selected_label: Some("Local".into()),
            selected_available: true,
            ..Default::default()
        },
        handler: Arc::new(move |action, _, _| {
            if let RunbookAction::Run {
                code,
                target,
                insert,
                ..
            } = action
            {
                received.lock().unwrap().push((code, target, insert));
            }
        }),
    });
    let (_, vcx) = cx.add_window_view(|window, cx| nya_root(fixture.clone(), window, cx));
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    let middle = vcx.debug_bounds("note-command-0-18").unwrap();
    vcx.simulate_click(
        gpui::point(middle.left() + px(14.), middle.top() + px(10.)),
        gpui::Modifiers::default(),
    );
    assert_eq!(
        sent.lock().unwrap().as_slice(),
        &[(
            "docker run -d \\\n  --name nginx \\\n  nginx:latest".into(),
            Some("session".into()),
            false
        )]
    );
    for _ in 0..4 {
        press_key(vcx, "tab");
    }
    vcx.update(|window, cx| {
        assert!(window.focused(cx).is_some());
        let _ = window.draw(cx);
    });
    press_key(vcx, "space");
    assert_eq!(sent.lock().unwrap().len(), 2);
    press_key(vcx, "tab");
    press_key(vcx, "enter");
    assert_eq!(sent.lock().unwrap().last().unwrap().0, "docker ps");
    sent.lock().unwrap().clear();
    vcx.simulate_click(
        gpui::point(middle.left() + px(60.), middle.top() + px(10.)),
        gpui::Modifiers::default(),
    );
    assert!(sent.lock().unwrap().is_empty());
    let first = vcx.debug_bounds("note-command-0-0").unwrap();
    let last_start = code.rfind("docker ps").unwrap();
    let last = vcx
        .debug_bounds(Box::leak(
            format!("note-command-0-{last_start}").into_boxed_str(),
        ))
        .unwrap();
    let start = gpui::point(first.left() + px(29.), first.top() + px(8.));
    let end = gpui::point(last.right() - px(2.), last.bottom() - px(2.));
    vcx.simulate_mouse_down(start, gpui::MouseButton::Left, gpui::Modifiers::default());
    vcx.simulate_mouse_move(end, gpui::MouseButton::Left, gpui::Modifiers::default());
    vcx.simulate_mouse_up(end, gpui::MouseButton::Left, gpui::Modifiers::default());
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    assert!(sent.lock().unwrap().is_empty());
    fixture.read_with(vcx, |fixture, cx| {
        assert!(fixture.text.selected_text(cx).contains("--name nginx"))
    });
    let all = vcx.debug_bounds("note-run-all-0").unwrap();
    vcx.simulate_click(all.center(), gpui::Modifiers::default());
    assert_eq!(sent.lock().unwrap()[0].0.trim_end_matches('\n'), code);
    sent.lock().unwrap().clear();
    fixture.update(vcx, |fixture, cx| {
        fixture.view.selected_available = false;
        cx.notify();
    });
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    vcx.simulate_click(
        gpui::point(first.left() + px(14.), first.top() + px(10.)),
        gpui::Modifiers::default(),
    );
    assert!(sent.lock().unwrap().is_empty());
}

#[gpui::test]
fn complex_and_other_language_blocks_keep_header_without_command_buttons(cx: &mut TestAppContext) {
    cx.update(nyaterm_ui::init_components);
    let fixture = cx.new(|cx| CodeFixture {
        text: NyaTextState::new(NyaTextFormat::Markdown, "", cx),
        width: 300.,
        theme: "github-dark",
        view: RunbookView::default(),
        handler: Arc::new(|_, _, _| {}),
    });
    let (_, vcx) = cx.add_window_view(|window, cx| nya_root(fixture.clone(), window, cx));
    for source in [
        "```bash\nif true; then\npwd\nfi\n```",
        "```python\nprint(1)\n```",
    ] {
        fixture.update(vcx, |fixture, cx| {
            fixture.text.set_text(source, cx);
            cx.notify();
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        assert!(vcx.debug_bounds("note-run-all-0").is_some());
        assert!(vcx.debug_bounds("note-command-0-0").is_none());
    }
}

fn press_key(cx: &mut gpui::VisualTestContext, key: &'static str) {
    let keystroke = gpui::Keystroke::parse(key).unwrap();
    cx.simulate_event(gpui::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
}
