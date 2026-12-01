use super::{
    RunbookAction, RunbookHandler, RunbookView, Target, code_actions, has_executable_code, run_menu,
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
            available: true,
            insert_available: true,
            multiline_insert_available: false,
        }],
        ..Default::default()
    };
    let items = run_menu(&view, "pwd", "bash", &handler);
    assert!(items[1].test_presentation().3);
    assert!(items[2].test_presentation().3);
    let submenu = items.last().unwrap().children().unwrap()[0]
        .children()
        .unwrap();
    assert!(!submenu[0].test_presentation().3);
    assert!(!submenu[1].test_presentation().3);
    vcx.update(|window, cx| {
        submenu[1].test_on_click().unwrap()(&gpui::ClickEvent::default(), window, cx);
    });
    assert_eq!(
        *actions.lock().unwrap(),
        vec![(Some("other".into()), true, "pwd".into())]
    );
    assert_eq!(view.selected_key.as_deref(), Some("disconnected"));
    let multiline = run_menu(&view, "pwd\nls", "bash", &handler);
    let submenu = multiline.last().unwrap().children().unwrap()[0]
        .children()
        .unwrap();
    assert!(!submenu[0].test_presentation().3);
    assert!(submenu[1].test_presentation().3);
}

struct CodeFixture {
    text: NyaTextState,
    width: f32,
    theme: &'static str,
}
impl Render for CodeFixture {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let palette = theme_palette(self.theme);
        let actions = code_actions(RunbookView::default(), Arc::new(|_, _, _| {}), palette);
        div()
            .debug_selector(|| "note-code-document".into())
            .w(px(self.width))
            .child(
                NyaMarkdown::from_state(&self.text)
                    .style(NyaTextStyle::note_preview(palette))
                    .code_block_actions(move |block, w, cx| actions(block, w, cx)),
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
        assert!(actions.bottom() <= document.top() + px(38.));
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
