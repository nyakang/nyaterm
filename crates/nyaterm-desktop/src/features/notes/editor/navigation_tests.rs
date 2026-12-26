use gpui::{
    AppContext as _, Entity, Focusable as _, KeyUpEvent, Keystroke, Modifiers, MouseButton,
    MouseDownEvent, PlatformInput, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext,
    point, px, size,
};
use nyaterm_core::NoteDocument;
use nyaterm_notes_gpui::editor::NoteViewMode;
use nyaterm_ui::nya_root;

use super::NoteEditor;
use super::navigation::{NoteSurface, map_scroll};
use crate::features::layout::title_bar::definition::TitleMenuCommand;
use crate::features::test_support::app_with_visible_local_session;
use crate::features::view_widgets::ChildWindowSpec;
use crate::test_support::{TestAppCleanup, TestConfigDir};

fn long_markdown() -> String {
    let mut source = String::new();
    for section in 0..8 {
        source.push_str(&format!("# Heading {section}\n\n"));
        for paragraph in 0..10 {
            source.push_str(&format!(
                "Paragraph {paragraph}: 中文内容 with **bold text**, a [link](https://example.com), and enough words to wrap across several lines in the split editor.\n\n"
            ));
        }
    }
    source.push_str("```bash\npwd\n```\n");
    source
}

fn draw(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
    }
    cx.run_until_parked();
}

fn with_note(
    mode: NoteViewMode,
    width: f32,
    test: impl FnOnce(Entity<NoteEditor>, &mut VisualTestContext),
) {
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let directory = TestConfigDir::new("nyaterm-note-navigation");
    let app = app_with_visible_local_session(&mut cx, directory.path(), "fixture");
    cx.update(nyaterm_ui::init_components);
    app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
    let mut editor = None;
    let (_, ref mut vcx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            NoteEditor::new(
                app.clone(),
                NoteDocument {
                    id: "navigation-note".into(),
                    parent_id: None,
                    title: "Navigation".into(),
                    markdown: long_markdown(),
                    sort_order: 0,
                    revision: 7,
                    created_at_ms: 1,
                    updated_at_ms: 1,
                    extra: Default::default(),
                },
                ChildWindowSpec::document("Note".into(), width, 600.).chrome(),
                window,
                cx,
            )
        });
        view.update(cx, |editor, cx| {
            editor.in_workspace = true;
            editor.set_view_mode(mode, cx);
        });
        editor = Some(view.clone());
        nya_root(view, window, cx)
    });
    vcx.simulate_resize(size(px(width), px(600.)));
    draw(vcx);
    test(editor.unwrap(), vcx);
}

#[test]
fn layout_changes_preserve_note_content_revision_selection_and_editor_identity() {
    with_note(NoteViewMode::Split, 1400., |view, cx| {
        let source = view.read_with(cx, |view, _| view.editor.clone());
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.execute_edit_command(&TitleMenuCommand::TerminalSelectAll, window, cx)
            });
        });
        draw(cx);
        let original = view.read_with(cx, |view, cx| {
            (
                view.note.markdown.clone(),
                view.note.revision,
                view.edit_generation,
                source.read(cx).selected_range(cx),
            )
        });
        assert!(!original.3.is_empty());
        let preview_focus = cx.update(|window, cx| {
            let preview = view.read(cx).markdown_preview.clone();
            preview.focus(window, cx);
            let focus = window.focused(cx).unwrap();
            source.update(cx, |source, cx| source.focus(window, cx));
            focus
        });
        for mode in [
            NoteViewMode::Preview,
            NoteViewMode::Split,
            NoteViewMode::Source,
        ] {
            view.update(cx, |view, cx| view.set_view_mode(mode, cx));
            draw(cx);
            cx.update(|window, cx| {
                if mode == NoteViewMode::Source {
                    assert!(source.read(cx).focus_handle(cx).is_focused(window));
                } else {
                    assert!(preview_focus.is_focused(window));
                }
            });
        }
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.toggle_sync_scroll(cx);
                view.toggle_outline(window, cx);
                view.layout.split_percent = 35;
                view.reset_split(cx);
            })
        });
        draw(cx);
        cx.simulate_keystrokes("escape");
        draw(cx);
        view.read_with(cx, |view, cx| {
            assert_eq!(view.note.markdown, original.0);
            assert_eq!(view.note.revision, original.1);
            assert_eq!(view.edit_generation, original.2);
            assert_eq!(view.editor.entity_id(), source.entity_id());
            assert_eq!(source.read(cx).selected_range(cx), original.3);
            assert_eq!(view.layout.split_percent, 50);
            assert!(!view.dirty);
            assert!(!view.saving);
            assert!(view.debounce.is_none());
        });
    });
}

#[test]
fn split_preview_copy_and_select_all_keep_source_selection_and_preview_focus() {
    with_note(NoteViewMode::Split, 1400., |view, cx| {
        let source_selection =
            view.read_with(cx, |view, cx| view.editor.read(cx).selected_range(cx));
        let position = cx.debug_bounds("note-preview-pane").unwrap().center();
        cx.simulate_click(position, Modifiers::default());
        draw(cx);
        cx.update(|window, cx| {
            let preview_focus = window.focused(cx).expect("preview receives focus on click");
            view.update(cx, |view, cx| {
                assert_eq!(view.navigation.driver, NoteSurface::Preview);
                view.execute_edit_command(&TitleMenuCommand::TerminalSelectAll, window, cx);
                let preview_text = view.markdown_preview.selected_text(cx);
                assert!(preview_text.starts_with("Heading 0"));
                assert!(!preview_text.starts_with('#'));
                view.execute_edit_command(&TitleMenuCommand::TerminalCopy, window, cx);
                assert_eq!(
                    cx.read_clipboard(gpui::ClipboardKind::Standard)
                        .and_then(|item| item.text()),
                    Some(preview_text)
                );
                assert_eq!(view.editor.read(cx).selected_range(cx), source_selection);
                assert_eq!(view.navigation.driver, NoteSurface::Preview);
                assert_eq!(view.layout.mode, NoteViewMode::Split);
                assert!(preview_focus.is_focused(window));
                assert!(!view.editor.read(cx).focus_handle(cx).is_focused(window));
                assert!(!view.dirty);
            });
        });
    });
}

#[test]
fn preview_only_outline_navigates_before_source_has_ever_been_laid_out() {
    with_note(NoteViewMode::Preview, 640., |view, cx| {
        assert!(cx.debug_bounds("note-source-pane").is_none());
        view.read_with(cx, |view, cx| {
            let syntax = view.markdown_preview.markdown_syntax(cx).unwrap();
            assert_eq!(syntax.headings.len(), 8);
            assert!(view.navigation.preview_layout.is_some());
        });
        cx.update(|window, cx| view.update(cx, |view, cx| view.toggle_outline(window, cx)));
        draw(cx);
        cx.update(|window, cx| {
            assert!(
                view.read(cx)
                    .navigation
                    .outline_focus
                    .contains_focused(window, cx)
            );
            let scroll = &view.read(cx).navigation.outline_scroll;
            let last = scroll.bounds_for_item(7).unwrap();
            assert_eq!(last.bottom() + scroll.offset().y, scroll.bounds().bottom());
        });
        cx.simulate_keystrokes("down enter");
        draw(cx);
        view.read_with(cx, |view, _| {
            assert!(view.navigation.preview_scroll.offset().y < px(-100.));
            assert!(view.navigation.pending_heading.is_none());
            assert_eq!(view.navigation.active_heading, Some(1));
            assert!(!view.layout.outline_visible);
            assert!(!view.dirty);
            assert_eq!(view.note.revision, 7);
        });
    });
}

#[test]
fn keyboard_outline_selection_scrolls_into_view_in_a_short_popup() {
    with_note(NoteViewMode::Preview, 640., |view, cx| {
        cx.simulate_resize(size(px(640.), px(240.)));
        draw(cx);
        cx.update(|window, cx| {
            view.update(cx, |view, cx| view.toggle_outline(window, cx));
        });
        draw(cx);
        cx.simulate_keystrokes("down down down down down down down");
        draw(cx);
        view.read_with(cx, |view, _| {
            assert_eq!(view.navigation.selected_heading, Some(7));
            let scroll = &view.navigation.outline_scroll;
            let selected = scroll.bounds_for_item(7).unwrap();
            assert!(scroll.offset().y < px(0.));
            assert!(selected.top() + scroll.offset().y >= scroll.bounds().top());
            assert!(selected.bottom() + scroll.offset().y <= scroll.bounds().bottom());
        });
        cx.simulate_keystrokes("escape");
        draw(cx);
        view.read_with(cx, |view, _| {
            assert!(!view.layout.outline_visible);
            assert!(!view.dirty);
        });
    });
}

#[test]
fn outline_uses_one_tab_stop_and_enter_activates_the_keyboard_selection() {
    with_note(NoteViewMode::Split, 1400., |view, cx| {
        cx.update(|window, cx| view.update(cx, |view, cx| view.toggle_outline(window, cx)));
        draw(cx);
        cx.simulate_keystrokes("down");
        draw(cx);
        view.read_with(cx, |view, _| {
            assert_eq!(view.navigation.selected_heading, Some(1));
        });
        cx.simulate_keystrokes("tab");
        draw(cx);
        cx.update(|window, cx| {
            let focus = view.read(cx).navigation.outline_focus.clone();
            assert!(!focus.contains_focused(window, cx));
            window.focus(&focus, cx);
        });
        cx.simulate_keystrokes("enter");
        draw(cx);
        view.read_with(cx, |view, _| {
            assert_eq!(view.navigation.active_heading, Some(1));
            assert!(view.navigation.preview_scroll.offset().y < px(-100.));
            assert!(view.layout.outline_visible);
            assert!(!view.dirty);
        });
    });
}

#[test]
fn user_scroll_changes_sync_driver_and_moves_the_other_surface_without_a_feedback_loop() {
    with_note(NoteViewMode::Split, 1400., |view, cx| {
        view.read_with(cx, |view, _| assert!(!view.navigation.blocks.is_empty()));
        let source_position = cx.debug_bounds("note-source-pane").unwrap().center();
        cx.update(|window, cx| {
            window.dispatch_event(
                PlatformInput::Scroll(ScrollEvent {
                    position: source_position,
                    delta: ScrollDelta::Pixels(point(px(0.), px(-180.))),
                    ..Default::default()
                }),
                cx,
            );
        });
        draw(cx);
        let first_source_y = view.read_with(cx, |view, cx| {
            assert_eq!(view.navigation.driver, NoteSurface::Source);
            assert!(view.navigation.preview_scroll.offset().y < px(0.));
            view.editor.read(cx).source_viewport_y(cx).unwrap()
        });
        let preview_position = cx.debug_bounds("note-preview-pane").unwrap().center();
        cx.update(|window, cx| {
            window.dispatch_event(
                PlatformInput::Scroll(ScrollEvent {
                    position: preview_position,
                    delta: ScrollDelta::Pixels(point(px(0.), px(-220.))),
                    ..Default::default()
                }),
                cx,
            );
        });
        draw(cx);
        let settled = view.read_with(cx, |view, cx| {
            assert_eq!(view.navigation.driver, NoteSurface::Preview);
            let source_y = view.editor.read(cx).source_viewport_y(cx).unwrap();
            assert!(source_y > first_source_y);
            assert!(!view.dirty);
            (source_y, view.navigation.preview_scroll.offset().y)
        });
        draw(cx);
        view.read_with(cx, |view, cx| {
            assert!((view.editor.read(cx).source_viewport_y(cx).unwrap() - settled.0).abs() < 1.);
            assert!((f32::from(view.navigation.preview_scroll.offset().y - settled.1)).abs() < 1.);
        });
    });
}

#[test]
fn all_view_modes_keep_execution_target_and_save_state_inside_narrow_toolbars() {
    with_note(NoteViewMode::Split, 1400., |view, cx| {
        for mode in [
            NoteViewMode::Source,
            NoteViewMode::Split,
            NoteViewMode::Preview,
        ] {
            view.update(cx, |view, cx| view.set_view_mode(mode, cx));
            for width in [320., 840., 1250.] {
                cx.simulate_resize(size(px(width), px(600.)));
                draw(cx);
                let toolbar = cx.debug_bounds("note-editor-toolbar").unwrap();
                let target = cx.debug_bounds("note-target-selector").unwrap();
                let saved = cx.debug_bounds("note-save-status").unwrap();
                assert!(target.left() >= toolbar.left(), "{mode:?}, {width}px");
                assert!(target.right() <= saved.left(), "{mode:?}, {width}px");
                assert!(saved.right() <= toolbar.right(), "{mode:?}, {width}px");
                assert_eq!(toolbar.size.height, px(42.));
            }
        }
    });
}

#[test]
fn preview_driver_realigns_source_after_resize_without_repeated_scroll_drift() {
    with_note(NoteViewMode::Split, 1400., |view, cx| {
        let position = cx.debug_bounds("note-preview-pane").unwrap().center();
        cx.update(|window, cx| {
            window.dispatch_event(
                PlatformInput::Scroll(ScrollEvent {
                    position,
                    delta: ScrollDelta::Pixels(point(px(0.), px(-350.))),
                    ..Default::default()
                }),
                cx,
            );
        });
        draw(cx);
        cx.simulate_resize(size(px(900.), px(600.)));
        draw(cx);
        let aligned = view.read_with(cx, |view, cx| {
            assert_eq!(view.navigation.driver, NoteSurface::Preview);
            let preview_y = -f64::from(f32::from(view.navigation.preview_scroll.offset().y));
            let expected =
                map_scroll(&view.navigation.blocks, NoteSurface::Preview, preview_y).unwrap();
            let source_y = view.editor.read(cx).source_viewport_y(cx).unwrap();
            assert!(
                (source_y - expected).abs() < 1.,
                "expected {expected}, got {source_y}"
            );
            (source_y, preview_y)
        });
        draw(cx);
        view.read_with(cx, |view, cx| {
            assert!((view.editor.read(cx).source_viewport_y(cx).unwrap() - aligned.0).abs() < 1.);
            assert!(
                (-f64::from(f32::from(view.navigation.preview_scroll.offset().y)) - aligned.1)
                    .abs()
                    < 1.
            );
        });
    });
}

#[test]
fn disabled_sync_keeps_source_position_when_preview_scrolls_and_reflows() {
    with_note(NoteViewMode::Split, 1400., |view, cx| {
        view.update(cx, |view, cx| view.toggle_sync_scroll(cx));
        let source_y = view.read_with(cx, |view, cx| {
            view.editor.read(cx).source_viewport_y(cx).unwrap()
        });
        let position = cx.debug_bounds("note-preview-pane").unwrap().center();
        cx.update(|window, cx| {
            window.dispatch_event(
                PlatformInput::Scroll(ScrollEvent {
                    position,
                    delta: ScrollDelta::Pixels(point(px(0.), px(-350.))),
                    ..Default::default()
                }),
                cx,
            );
        });
        draw(cx);
        cx.simulate_resize(size(px(900.), px(600.)));
        draw(cx);
        view.read_with(cx, |view, cx| {
            assert!(!view.layout.sync_scroll);
            assert_eq!(view.navigation.driver, NoteSurface::Preview);
            assert!(view.navigation.preview_scroll.offset().y < px(-100.));
            assert!((view.editor.read(cx).source_viewport_y(cx).unwrap() - source_y).abs() < 1.);
            assert!(!view.dirty);
        });
    });
}

#[test]
fn splitter_drag_releases_over_each_surface_and_supports_reset_and_keyboard_changes() {
    with_note(NoteViewMode::Split, 1400., |view, cx| {
        for target_x in [420., 980.] {
            let source = cx.debug_bounds("note-source-pane").unwrap();
            let preview = cx.debug_bounds("note-preview-pane").unwrap();
            let divider = point(
                (source.right() + preview.left()) / 2.,
                source.top() + px(100.),
            );
            let destination = point(px(target_x), divider.y);
            cx.simulate_mouse_down(divider, MouseButton::Left, Modifiers::default());
            view.read_with(cx, |view, _| assert!(view.navigation.dragging_split));
            cx.simulate_mouse_move(destination, MouseButton::Left, Modifiers::default());
            cx.simulate_mouse_up(destination, MouseButton::Left, Modifiers::default());
            draw(cx);
            view.read_with(cx, |view, _| {
                assert_eq!(
                    view.layout.split_percent,
                    (target_x / 1400. * 100.).round() as u8
                );
                assert!(!view.navigation.dragging_split);
                assert!(!view.navigation.pending_split_save);
                assert!(!view.dirty);
            });
        }
        let source = cx.debug_bounds("note-source-pane").unwrap();
        let preview = cx.debug_bounds("note-preview-pane").unwrap();
        let divider = point(
            (source.right() + preview.left()) / 2.,
            source.top() + px(100.),
        );
        cx.update(|window, cx| {
            let editor = view.read(cx).editor.clone();
            editor.update(cx, |editor, cx| editor.focus(window, cx));
        });
        cx.simulate_event(MouseDownEvent {
            position: divider,
            button: MouseButton::Left,
            click_count: 2,
            ..Default::default()
        });
        cx.simulate_mouse_up(divider, MouseButton::Left, Modifiers::default());
        draw(cx);
        view.read_with(cx, |view, _| assert_eq!(view.layout.split_percent, 50));
        for (key, expected) in [("left", 45), ("right", 50), ("right", 55), ("home", 50)] {
            cx.simulate_keystrokes(key);
            cx.simulate_event(KeyUpEvent {
                keystroke: Keystroke::parse(key).unwrap(),
            });
            draw(cx);
            view.read_with(cx, |view, _| {
                assert_eq!(view.layout.split_percent, expected);
                assert!(!view.navigation.pending_split_save);
                assert!(!view.dirty);
                assert_eq!(view.note.revision, 7);
            });
        }
    });
}
