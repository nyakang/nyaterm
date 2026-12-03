use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};

use gpui::{Focusable as _, HighlightStyle, TestAppContext};
use gpui_kit::component::input::{FoldRange, HighlightStyleResolver, InputHighlighter};
use ropey::Rope;

use crate::document_editor::language::{
    DocumentLanguageSupport, SourceAnalysis, SourceCompletion, SourceHighlighter, SourceHover,
    SourceSpan, SourceStyle, location_offset, valid_range,
};
use crate::document_editor::{NyaDocumentEditorEvent, NyaDocumentEditorState};

#[derive(Default)]
struct FakeLanguage {
    analyzed: Mutex<Vec<String>>,
}

impl DocumentLanguageSupport for FakeLanguage {
    fn analyze(&self, source: &str) -> SourceAnalysis {
        self.analyzed.lock().unwrap().push(source.to_owned());
        let first = source.chars().next().map_or(0, char::len_utf8);
        SourceAnalysis {
            spans: vec![
                SourceSpan {
                    range: 0..first,
                    style: SourceStyle::Keyword,
                },
                // Adapters must reject provider ranges that split UTF-8 or exceed the text.
                SourceSpan {
                    range: 1..2,
                    style: SourceStyle::String,
                },
                SourceSpan {
                    range: source.len()..source.len() + 1,
                    style: SourceStyle::Comment,
                },
            ],
            folds: vec![0..2, 0..100],
        }
    }

    fn completions(&self, _: &str, _: usize) -> Vec<SourceCompletion> {
        Vec::new()
    }

    fn hover(&self, _: &str, _: usize) -> Option<SourceHover> {
        None
    }
}

struct KeywordStyle;

impl HighlightStyleResolver for KeywordStyle {
    fn style(&self, name: &str) -> Option<HighlightStyle> {
        (name == "keyword").then_some(HighlightStyle {
            color: Some(gpui::rgb(0x00ff00).into()),
            ..Default::default()
        })
    }
}

fn highlighter(language: Arc<FakeLanguage>) -> SourceHighlighter {
    SourceHighlighter {
        language: "fake".into(),
        support: language,
        analysis: Rc::new(RefCell::new(SourceAnalysis::default())),
        task: None,
    }
}

#[test]
fn diagnostic_locations_use_scalar_columns_and_clamp_at_line_boundaries() {
    let text = Rope::from_str("中🙂x\r\nnext\n");
    assert_eq!(location_offset(&text, 1, 2), "中".len());
    assert_eq!(location_offset(&text, 1, 3), "中🙂".len());
    assert_eq!(location_offset(&text, 1, 100), "中🙂x".len());
    assert_eq!(location_offset(&text, 2, 2), "中🙂x\r\nn".len());
    assert_eq!(location_offset(&text, 100, 100), text.len());
    assert_eq!(location_offset(&text, 0, 0), 0);
    assert!(!valid_range("🙂", &(1..4)));
}

#[gpui::test]
fn custom_highlights_apply_after_debounce_with_valid_utf8_and_fold_ranges(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let source = "猫\nline\n}";
    let (document, cx) = cx.add_window_view(|window, cx| {
        NyaDocumentEditorState::new_source(window, cx, source, "fake")
    });
    let language = Arc::new(FakeLanguage::default());
    let mut highlighter = highlighter(language.clone());
    cx.update(|window, cx| {
        document.read(cx).editor.clone().update(cx, |editor, cx| {
            let text = editor.text().clone();
            highlighter.update(None, &text, true, window, cx);
        });
    });
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(149));
    cx.run_until_parked();
    assert!(language.analyzed.lock().unwrap().is_empty());
    assert!(highlighter.analysis.borrow().spans.is_empty());
    cx.executor().advance_clock(Duration::from_millis(1));
    cx.run_until_parked();
    assert_eq!(*language.analyzed.lock().unwrap(), [source]);
    assert_eq!(highlighter.analysis.borrow().spans.len(), 1);
    let styles = highlighter.styles(&(0..source.len()), &KeywordStyle);
    assert_eq!(styles[0].0, 0.."猫".len());
    assert!(styles[0].1.color.is_some());
    assert_eq!(styles[1].0, "猫".len()..source.len());
    assert!(styles[1].1.color.is_none());
    cx.update(|_, cx| {
        let editor = document.read(cx).editor.read(cx);
        assert_eq!(editor.fold_candidates(), &[FoldRange::new(0, 2)]);
    });
}

#[gpui::test]
fn edits_clear_old_styles_and_late_results_cannot_style_another_snapshot(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (document, cx) = cx.add_window_view(|window, cx| {
        NyaDocumentEditorState::new_source(window, cx, "猫\nold\n}", "fake")
    });
    let language = Arc::new(FakeLanguage::default());
    let mut highlighter = highlighter(language.clone());
    cx.update(|window, cx| {
        document.read(cx).editor.clone().update(cx, |editor, cx| {
            let text = editor.text().clone();
            highlighter.update(None, &text, true, window, cx);
        });
    });
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(150));
    cx.run_until_parked();
    assert!(!highlighter.analysis.borrow().spans.is_empty());

    cx.update(|window, cx| {
        document.read(cx).editor.clone().update(cx, |editor, cx| {
            editor.set_value("狗\nsecond\n}", window, cx);
            let text = editor.text().clone();
            highlighter.update(None, &text, true, window, cx);
        });
    });
    assert!(highlighter.analysis.borrow().spans.is_empty());
    assert!(
        highlighter
            .styles(&(0..3), &KeywordStyle)
            .iter()
            .all(|(_, style)| style.color.is_none())
    );
    cx.run_until_parked();
    // Change the source without scheduling this manual highlighter again: its pending
    // analysis still finishes, so the snapshot guard must independently reject it.
    cx.update(|window, cx| {
        document.read(cx).editor.clone().update(cx, |editor, cx| {
            editor.set_value("🙂\nnewest\n}", window, cx);
        });
    });
    cx.executor().advance_clock(Duration::from_millis(150));
    cx.run_until_parked();
    assert!(highlighter.analysis.borrow().spans.is_empty());
    assert_eq!(language.analyzed.lock().unwrap().len(), 2);

    cx.update(|window, cx| {
        document.read(cx).editor.clone().update(cx, |editor, cx| {
            let text = editor.text().clone();
            highlighter.update(None, &text, true, window, cx);
        });
    });
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(150));
    cx.run_until_parked();
    assert_eq!(highlighter.analysis.borrow().spans[0].range, 0.."🙂".len());
}

#[gpui::test]
fn replacing_a_pending_highlight_cancels_the_previous_debounce(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (document, cx) = cx.add_window_view(|window, cx| {
        NyaDocumentEditorState::new_source(window, cx, "猫\nold\n}", "fake")
    });
    let language = Arc::new(FakeLanguage::default());
    let mut highlighter = highlighter(language.clone());
    cx.update(|window, cx| {
        document.read(cx).editor.clone().update(cx, |editor, cx| {
            highlighter.update(None, &editor.text().clone(), true, window, cx);
        });
    });
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(75));
    cx.update(|window, cx| {
        document.read(cx).editor.clone().update(cx, |editor, cx| {
            editor.set_value("狗\nnew\n}", window, cx);
            highlighter.update(None, &editor.text().clone(), true, window, cx);
        });
    });
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(75));
    cx.run_until_parked();
    assert!(language.analyzed.lock().unwrap().is_empty());
    cx.executor().advance_clock(Duration::from_millis(75));
    cx.run_until_parked();
    assert_eq!(*language.analyzed.lock().unwrap(), ["狗\nnew\n}"]);
}

#[gpui::test]
fn reveal_location_unfolds_unicode_target_and_focuses_read_only_document_without_editing(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    let source = "{\r\n中🙂x\r\n}";
    let (document, cx) = cx.add_window_view(|window, cx| {
        let mut document = NyaDocumentEditorState::new_source(window, cx, source, "fake");
        document.set_read_only(true, cx);
        document
    });
    let changes = Arc::new(Mutex::new(0));
    cx.update(|window, cx| {
        _ = window.draw(cx);
        document.update(cx, |document, cx| {
            let changes = changes.clone();
            cx.subscribe(
                &cx.entity(),
                move |_, _, event: &NyaDocumentEditorEvent, _| {
                    if matches!(event, NyaDocumentEditorEvent::Changed(_)) {
                        *changes.lock().unwrap() += 1;
                    }
                },
            )
            .detach();
            document.editor.update(cx, |editor, cx| {
                editor.apply_highlighter_fold_candidates(vec![FoldRange::new(0, 2)], cx);
                assert!(editor.set_folded(0, true, cx));
            });
            document.reveal_location(2, 3, window, cx);
        });
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        let document = document.read(cx);
        assert_eq!(document.value(cx), source);
        assert_eq!(document.cursor_position(cx), (2, 3));
        let offset = "{\r\n中🙂".len();
        assert_eq!(document.selected_range(cx), offset..offset);
        assert!(document.focus_handle(cx).is_focused(window));
        assert!(
            document
                .editor
                .read(cx)
                .display_map()
                .folded_ranges()
                .is_empty()
        );
        assert!(document.read_only);
    });
    cx.simulate_keystrokes("a");
    cx.run_until_parked();
    cx.update(|_, cx| assert_eq!(document.read(cx).value(cx), source));
    assert_eq!(*changes.lock().unwrap(), 0);
}
