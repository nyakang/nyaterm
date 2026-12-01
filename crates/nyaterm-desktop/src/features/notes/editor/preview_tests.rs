use gpui::{AppContext as _, TestAppContext};
use nyaterm_core::{AppRuntime, NoteDocument, RuntimeMode};
use nyaterm_notes_gpui::editor::NoteViewMode;
use nyaterm_ui::{NyaDocumentEditorEvent, nya_root};

use super::NoteEditor;
use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
use crate::features::{NyaTermApp, view_widgets::ChildWindowSpec};
use crate::test_support::{TestAppCleanup, TestConfigDir};

#[test]
fn markdown_preview_follows_edits_and_survives_note_view_mode_changes() {
    let directory = TestConfigDir::new("nyaterm-note-markdown-preview");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    cx.update(nyaterm_ui::init_components);
    let root = directory.path();
    let runtime = AppRuntime::from_parts_for_test(
        RuntimeMode::Portable,
        root.to_path_buf(),
        root.join("config"),
        root.join("logs"),
        root.join("cache"),
        None,
    );
    let stores = UiStoreHandles {
        startup_restore: cx.new(|_| StartupRestoreStore::default()),
        overlays: cx.new(|_| OverlayStore::default()),
    };
    let app = cx.new(|cx| NyaTermApp::new(runtime, stores, cx));
    app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
    let note = NoteDocument {
        id: "preview-note".into(),
        parent_id: None,
        title: "Preview".into(),
        markdown: "# Original".into(),
        sort_order: 0,
        revision: 1,
        created_at_ms: 1,
        updated_at_ms: 1,
        extra: Default::default(),
    };
    let mut editor = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            NoteEditor::new(
                app.clone(),
                note,
                ChildWindowSpec::document("Note".into(), 640., 480.).chrome(),
                window,
                cx,
            )
        });
        editor = Some(view.clone());
        nya_root(view, window, cx)
    });
    let editor = editor.unwrap();
    vcx.run_until_parked();
    let text = editor.read_with(vcx, |editor, _| editor.markdown_preview.clone());
    let surface = editor.read_with(vcx, |editor, _| editor.editor.clone());
    surface.update(vcx, |surface, cx| {
        surface.set_content("# Updated 中文", cx);
        cx.emit(NyaDocumentEditorEvent::Changed("# Updated 中文".into()));
    });
    vcx.run_until_parked();
    editor.read_with(vcx, |editor, _| {
        assert_eq!(editor.note.markdown, "# Updated 中文");
        assert!(
            editor
                .markdown_preview
                .matches_source(&editor.note.markdown)
        );
        assert!(editor.dirty);
    });
    for mode in [
        NoteViewMode::Source,
        NoteViewMode::Preview,
        NoteViewMode::Split,
    ] {
        editor.update(vcx, |editor, cx| {
            editor.mode = mode;
            cx.notify();
        });
        vcx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();
        vcx.update(|_, cx| {
            assert!(text.matches_source("# Updated 中文"));
            text.select_all(cx);
            assert_eq!(text.selected_text(cx), "Updated 中文");
        });
    }
    assert!(vcx.debug_bounds("note-target-selector").is_none());
    let script = "```bash\necho first\necho second\n```";
    surface.update(vcx, |surface, cx| {
        surface.set_content(script, cx);
        cx.emit(NyaDocumentEditorEvent::Changed(script.into()));
    });
    editor.update(vcx, |editor, cx| {
        editor.mode = NoteViewMode::Preview;
        cx.notify();
    });
    for width in [320., 640., 900., 1400.] {
        vcx.simulate_resize(gpui::size(gpui::px(width), gpui::px(600.)));
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        vcx.run_until_parked();
        let toolbar = vcx.debug_bounds("note-editor-toolbar").unwrap();
        let target = vcx.debug_bounds("note-target-selector").unwrap();
        assert!(target.left() >= toolbar.left());
        assert!(
            target.right() <= toolbar.right(),
            "target exceeds toolbar at {width}px"
        );
        assert!(target.top() >= toolbar.top());
        assert!(target.bottom() <= toolbar.bottom());
        assert_eq!(toolbar.size.height, gpui::px(42.));
    }
    surface.update(vcx, |surface, cx| {
        surface.set_content("plain note", cx);
        cx.emit(NyaDocumentEditorEvent::Changed("plain note".into()));
    });
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("note-target-selector").is_none());
}

struct MovingNoteHost(gpui::Entity<NoteEditor>);
impl gpui::Render for MovingNoteHost {
    fn render(
        &mut self,
        _window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        use gpui::{ParentElement as _, Styled as _};
        let root = gpui::div().size_full();
        if self.0.read(cx).in_workspace {
            root.child(self.0.clone())
        } else {
            root
        }
    }
}

#[test]
fn note_moves_between_workspace_and_window_without_replacing_editor_state() {
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let root = TestConfigDir::new("nyaterm-note-host-migration");
    let app = crate::features::test_support::app_with_visible_local_session(
        &mut cx,
        root.path(),
        "fixture",
    );
    app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
    let note = NoteDocument {
        id: "moving-note".into(),
        parent_id: None,
        title: "Moving".into(),
        markdown: "original".into(),
        sort_order: 0,
        revision: 1,
        created_at_ms: 1,
        updated_at_ms: 1,
        extra: Default::default(),
    };
    let mut view = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let editor = cx.new(|cx| {
            NoteEditor::new(
                app.clone(),
                note,
                ChildWindowSpec::document("Note".into(), 640., 480.).chrome(),
                window,
                cx,
            )
        });
        editor.update(cx, |editor, _| editor.in_workspace = true);
        view = Some(editor.clone());
        let host = cx.new(|cx| {
            cx.observe(&editor, |_, _, cx| cx.notify()).detach();
            MovingNoteHost(editor)
        });
        nya_root(host, window, cx)
    });
    let view = view.unwrap();
    let handle = vcx.update(|window, _| window.window_handle().downcast().unwrap());
    app.update(vcx, |app, _| {
        app.shell.remember_main_window(handle);
        app.notes
            .register_editor_view("moving-note".into(), view.clone());
    });
    let surface = view.read_with(vcx, |view, _| view.editor.clone());
    vcx.update(|window, cx| {
        surface.update(cx, |surface, cx| {
            surface.apply_edit("draft ".into(), 6..6, window, cx)
        });
    });
    vcx.run_until_parked();
    let before = surface.read_with(vcx, |surface, cx| surface.value(cx));
    assert_ne!(before, "original");
    for detached in [true, false, true, false] {
        vcx.update(|_, cx| {
            super::super::workspace::mount_editor(app.clone(), view.clone(), detached, cx)
        });
        vcx.run_until_parked();
        view.read_with(vcx, |view, cx| {
            assert_eq!(view.in_workspace, !detached);
            assert_eq!(view.editor.entity_id(), surface.entity_id());
            assert_eq!(view.editor.read(cx).value(cx), before);
            assert_eq!(view.mode, NoteViewMode::Split);
        });
        app.read_with(vcx, |app, _| {
            assert_eq!(
                app.notes.workspace_keys().contains(
                    &crate::models::WorkspaceTabId::Note("moving-note".into()).layout_key()
                ),
                !detached
            );
        });
    }
    vcx.update(|window, cx| surface.update(cx, |surface, cx| surface.undo(window, cx)));
    vcx.run_until_parked();
    assert_eq!(
        surface.read_with(vcx, |surface, cx| surface.value(cx)),
        "original"
    );
}

#[test]
fn cancelling_conflicted_note_batch_close_keeps_all_tabs() {
    use nyaterm_notes_gpui::editor::SaveStatus;
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let root = TestConfigDir::new("nyaterm-note-close-conflict");
    let app = crate::features::test_support::app_with_visible_local_session(
        &mut cx,
        root.path(),
        "fixture",
    );
    app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
    let note = NoteDocument {
        id: "conflicted-note".into(),
        parent_id: None,
        title: "Conflict".into(),
        markdown: "draft".into(),
        sort_order: 0,
        revision: 1,
        created_at_ms: 1,
        updated_at_ms: 1,
        extra: Default::default(),
    };
    let mut editor = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            NoteEditor::new(
                app.clone(),
                note,
                ChildWindowSpec::document("Note".into(), 640., 480.).chrome(),
                window,
                cx,
            )
        });
        editor = Some(view.clone());
        nya_root(view, window, cx)
    });
    let editor = editor.unwrap();
    app.update(vcx, |app, _| {
        app.notes
            .register_editor_view("conflicted-note".into(), editor.clone())
    });
    vcx.update(|_, cx| {
        super::super::workspace::mount_editor(app.clone(), editor.clone(), false, cx)
    });
    editor.update(vcx, |editor, _| {
        editor.dirty = true;
        editor.status = SaveStatus::Conflict;
    });
    let before = app.read_with(vcx, |app, _| app.workspace_tab_ids());
    app.update(vcx, |app, cx| {
        app.request_workspace_tabs_close(before.clone(), None, cx)
    });
    vcx.run_until_parked();
    assert_eq!(app.read_with(vcx, |app, _| app.workspace_tab_ids()), before);
    editor.update(vcx, |editor, cx| editor.cancel_close(cx));
    vcx.run_until_parked();
    app.read_with(vcx, |app, cx| {
        assert_eq!(app.workspace_tab_ids(), before);
        assert!(app.has_unconfirmed_editor_changes(cx));
        assert!(app.session.has_session("fixture"));
    });
    editor.read_with(vcx, |editor, _| assert!(!editor.close_requested));
}
