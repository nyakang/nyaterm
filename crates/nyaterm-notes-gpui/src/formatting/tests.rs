use super::{FormatState, MarkdownCommand, MarkdownEditError, formatting_state, markdown_edit};
use nyaterm_ui::document_editor::NyaDocumentEdit;
use nyaterm_ui::markdown::navigation::{NyaMarkdownNode, NyaMarkdownNodeType, NyaMarkdownSyntax};
use std::{ops::Range, sync::Arc};

fn syntax(source: &str, nodes: Vec<NyaMarkdownNode>) -> NyaMarkdownSyntax {
    NyaMarkdownSyntax {
        token: 1,
        source: Arc::from(source),
        nodes: nodes.into(),
        headings: Arc::from([]),
    }
}
fn node(
    node_type: NyaMarkdownNodeType,
    source_range: Range<usize>,
    content_range: Range<usize>,
) -> NyaMarkdownNode {
    let marker_ranges = [
        source_range.start..content_range.start,
        content_range.end..source_range.end,
    ]
    .into_iter()
    .filter(|range| !range.is_empty())
    .collect();
    NyaMarkdownNode {
        node_type,
        source_range,
        content_range,
        marker_ranges,
        parent: None,
    }
}
fn apply(source: &str, edit: &NyaDocumentEdit) -> String {
    let mut result = source.to_string();
    result.replace_range(edit.replace_range.clone(), &edit.replacement);
    result
}

#[test]
fn toggle_removes_markers_outside_unicode_selection_and_preserves_direction() {
    let source = "a **中文** z";
    let parsed = syntax(source, vec![node(NyaMarkdownNodeType::Bold, 2..12, 4..10)]);
    let edit = markdown_edit(source, &parsed, 4..10, true, MarkdownCommand::Bold).unwrap();
    assert_eq!(apply(source, &edit), "a 中文 z");
    assert_eq!(edit.selected_after, 2..8);
    assert!(edit.reversed);
    let plain = apply(source, &edit);
    let again = markdown_edit(
        &plain,
        &syntax(&plain, vec![]),
        edit.selected_after,
        true,
        MarkdownCommand::Bold,
    )
    .unwrap();
    assert_eq!(apply(&plain, &again), source);
    assert_eq!(again.selected_after, 4..10);
}

#[test]
fn heading_replaces_level_at_current_line_and_preserves_caret_and_crlf() {
    let source = "before\r\n# Title\r\nafter";
    let parsed = syntax(
        source,
        vec![node(NyaMarkdownNodeType::Heading(1), 8..15, 10..15)],
    );
    let edit = markdown_edit(source, &parsed, 12..12, false, MarkdownCommand::Heading(6)).unwrap();
    assert_eq!(apply(source, &edit), "before\r\n###### Title\r\nafter");
    assert_eq!(edit.selected_after, 17..17);
    let setext = "Title\n=====\nnext";
    let parsed = syntax(
        setext,
        vec![node(NyaMarkdownNodeType::Heading(1), 0..11, 0..5)],
    );
    let edit = markdown_edit(setext, &parsed, 2..2, false, MarkdownCommand::Paragraph).unwrap();
    assert_eq!(apply(setext, &edit), "Title\nnext");
    assert_eq!(edit.selected_after, 2..2);
}

#[test]
fn task_conversion_preserves_existing_checks_and_excludes_next_line_boundary() {
    let source = "- [x] done\r\n- later\r\nuntouched";
    let parsed = syntax(source, vec![]);
    let end = source.find("untouched").unwrap();
    let edit = markdown_edit(source, &parsed, 0..end, false, MarkdownCommand::Task).unwrap();
    assert_eq!(
        apply(source, &edit),
        "- [x] done\r\n- [ ] later\r\nuntouched"
    );
    let source = "- [x] done\n- [ ] later";
    let edit = markdown_edit(
        source,
        &syntax(source, vec![]),
        0..source.len(),
        false,
        MarkdownCommand::Task,
    )
    .unwrap();
    assert_eq!(apply(source, &edit), "done\nlater");
}

#[test]
fn mixed_inline_formatting_adds_only_missing_markers_and_preserves_blank_lines() {
    let source = "**first**\n\nsecond";
    let parsed = syntax(source, vec![node(NyaMarkdownNodeType::Bold, 0..9, 2..7)]);
    assert_eq!(
        formatting_state(source, &parsed, 0..source.len()).state(MarkdownCommand::Bold),
        FormatState::Mixed
    );
    let edit = markdown_edit(
        source,
        &parsed,
        0..source.len(),
        false,
        MarkdownCommand::Bold,
    )
    .unwrap();
    assert_eq!(apply(source, &edit), "**first**\n\n**second**");
}

#[test]
fn stale_syntax_partial_markup_and_code_contents_are_never_rewritten() {
    let source = "**first** rest";
    let parsed = syntax(source, vec![node(NyaMarkdownNodeType::Bold, 0..9, 2..7)]);
    assert!(matches!(
        markdown_edit("new content", &parsed, 0..0, false, MarkdownCommand::Bold),
        Err(MarkdownEditError::StaleSyntax)
    ));
    for command in [MarkdownCommand::Bold, MarkdownCommand::Italic] {
        assert!(matches!(
            markdown_edit(source, &parsed, 4..12, false, command),
            Err(MarkdownEditError::UnsupportedSelection)
        ));
        assert_eq!(
            formatting_state(source, &parsed, 4..12).state(command),
            FormatState::Unavailable
        );
    }
    let source = "```sh\n# literal\n```";
    let parsed = syntax(
        source,
        vec![node(
            NyaMarkdownNodeType::CodeBlock,
            0..source.len(),
            0..source.len(),
        )],
    );
    assert!(matches!(
        markdown_edit(source, &parsed, 8..8, false, MarkdownCommand::Heading(2)),
        Err(MarkdownEditError::UnsupportedSelection)
    ));
}

#[test]
fn code_wrappers_choose_fences_longer_than_selected_backticks() {
    let source = "echo ```";
    let edit = markdown_edit(
        source,
        &syntax(source, vec![]),
        0..source.len(),
        false,
        MarkdownCommand::CodeBlock("bash"),
    )
    .unwrap();
    assert_eq!(apply(source, &edit), "````bash\necho ```\n````");
    let source = "a`b";
    let edit = markdown_edit(
        source,
        &syntax(source, vec![]),
        0..source.len(),
        false,
        MarkdownCommand::InlineCode,
    )
    .unwrap();
    assert_eq!(apply(source, &edit), "``a`b``");

    let source = "`";
    let edit = markdown_edit(
        source,
        &syntax(source, vec![]),
        0..1,
        false,
        MarkdownCommand::InlineCode,
    )
    .unwrap();
    let wrapped = apply(source, &edit);
    assert_eq!(wrapped, "`` ` ``");
    let parsed = syntax(
        &wrapped,
        vec![node(NyaMarkdownNodeType::InlineCode, 0..7, 2..5)],
    );
    let unwrapped = markdown_edit(
        &wrapped,
        &parsed,
        edit.selected_after,
        false,
        MarkdownCommand::InlineCode,
    )
    .unwrap();
    assert_eq!(apply(&wrapped, &unwrapped), source);
}

#[test]
fn code_language_edits_preserve_fence_metadata_and_incomplete_openings() {
    for (source, expected) in [
        (
            "``` bash title=\"check\"\r\necho ok\r\n```",
            "``` python title=\"check\"\r\necho ok\r\n```",
        ),
        ("```bash", "```python"),
    ] {
        let parsed = syntax(
            source,
            vec![node(
                NyaMarkdownNodeType::CodeBlock,
                0..source.len(),
                0..source.len(),
            )],
        );
        let edit = markdown_edit(
            source,
            &parsed,
            3..3,
            false,
            MarkdownCommand::CodeBlock("python"),
        )
        .unwrap();
        assert_eq!(apply(source, &edit), expected);
    }
}

#[test]
fn underline_toggle_uses_exact_html_tags_and_preserves_other_markup() {
    let source = "<u>**text**</u>";
    let parsed = syntax(
        source,
        vec![
            node(NyaMarkdownNodeType::Html, 0..3, 0..3),
            node(NyaMarkdownNodeType::Bold, 3..11, 5..9),
            node(NyaMarkdownNodeType::Html, 11..15, 11..15),
        ],
    );
    let edit = markdown_edit(source, &parsed, 7..7, false, MarkdownCommand::Underline).unwrap();
    assert_eq!(apply(source, &edit), "**text**");
    assert_eq!(edit.selected_after, 4..4);
}

#[gpui::test]
fn empty_parser_projection_enables_first_heading_and_code_edits(cx: &mut gpui::TestAppContext) {
    use nyaterm_ui::NyaDocumentEditorState;
    use nyaterm_ui::text::{NyaTextFormat, NyaTextState};
    use std::{cell::Cell, rc::Rc};

    cx.update(nyaterm_ui::init_components);
    let preview = cx.update(|cx| NyaTextState::new(NyaTextFormat::Markdown, "", cx));
    let (document, ref mut window_cx) = cx.add_window_view(|window, cx| {
        NyaDocumentEditorState::new_source(window, cx, "", "markdown")
    });
    let notifications = Rc::new(Cell::new(0));
    let observed = notifications.clone();
    window_cx.update(|_, cx| {
        document.update(cx, |_, cx| {
            preview
                .observe_layout(cx, move |_, _| observed.set(observed.get() + 1))
                .detach();
            preview.enable_markdown_navigation(cx);
        });
    });
    window_cx.run_until_parked();
    let parsed = window_cx.update(|_, cx| {
        preview
            .markdown_syntax(cx)
            .expect("source tracking commits an empty document")
    });
    assert!(parsed.source.is_empty());
    assert!(parsed.nodes.is_empty());
    assert!(
        notifications.get() > 0,
        "the toolbar is notified after parsing"
    );
    let state = formatting_state("", &parsed, 0..0);
    for (command, prefix) in [
        (MarkdownCommand::Heading(2), "## "),
        (MarkdownCommand::CodeBlock("bash"), "```bash\n"),
    ] {
        assert_eq!(state.state(command), FormatState::Off);
        window_cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            document.update(cx, |document, cx| {
                let edit = markdown_edit("", &parsed, 0..0, false, command).unwrap();
                document.apply_edit_transaction(edit, window, cx).unwrap();
                assert!(document.value(cx).starts_with(prefix));
                assert!(!document.selected_range(cx).is_empty());
                assert!(document.can_undo(cx));
                document.undo(window, cx);
            });
        });
        window_cx.run_until_parked();
        window_cx.update(|_, cx| assert!(document.read(cx).value(cx).is_empty()));
    }
}

#[gpui::test]
fn parser_projection_drives_atomic_toggle_and_undo_in_document_editor(
    cx: &mut gpui::TestAppContext,
) {
    use nyaterm_ui::NyaDocumentEditorState;
    use nyaterm_ui::text::{NyaTextFormat, NyaTextState};

    cx.update(nyaterm_ui::init_components);
    let source = "# Heading\n\nSome **中文** text.";
    let preview = cx.update(|cx| {
        let preview = NyaTextState::new(NyaTextFormat::Markdown, source, cx);
        preview.enable_markdown_navigation(cx);
        preview
    });
    cx.run_until_parked();
    let parsed = cx.update(|cx| {
        preview
            .markdown_syntax(cx)
            .expect("the real parser committed")
    });
    let selected = parsed
        .nodes
        .iter()
        .find(|node| node.node_type == NyaMarkdownNodeType::Bold)
        .unwrap()
        .content_range
        .clone();
    let (document, ref mut window_cx) = cx.add_window_view(|window, cx| {
        NyaDocumentEditorState::new_source(window, cx, source, "markdown")
    });
    window_cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        document.update(cx, |document, cx| {
            document
                .apply_edit_transaction(
                    NyaDocumentEdit {
                        replace_range: 0..0,
                        replacement: String::new(),
                        selected_after: selected.clone(),
                        reversed: true,
                    },
                    window,
                    cx,
                )
                .unwrap();
            assert!(!document.can_undo(cx));
            let edit = markdown_edit(
                source,
                &parsed,
                selected.clone(),
                true,
                MarkdownCommand::Bold,
            )
            .unwrap();
            document.apply_edit_transaction(edit, window, cx).unwrap();
            assert_eq!(document.value(cx), "# Heading\n\nSome 中文 text.");
            assert!(document.can_undo(cx));
            assert!(document.selection_reversed(cx));
            document.undo(window, cx);
        });
    });
    window_cx.run_until_parked();
    window_cx.update(|window, cx| {
        assert_eq!(document.read(cx).value(cx), source);
        assert_eq!(document.read(cx).selected_range(cx), selected);
        assert!(document.read(cx).selection_reversed(cx));
        document.update(cx, |document, cx| document.redo(window, cx));
    });
    window_cx.run_until_parked();
    window_cx
        .update(|_, cx| assert_eq!(document.read(cx).value(cx), "# Heading\n\nSome 中文 text."));
}
