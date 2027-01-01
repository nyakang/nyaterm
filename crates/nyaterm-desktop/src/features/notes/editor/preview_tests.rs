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
    let (_, ref mut vcx) = cx.add_window_view(|window, cx| {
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
    editor.read_with(vcx, |editor, cx| {
        assert!(editor.target_observation.is_none());
        assert!(editor.runbook_view(cx).command_groups.is_none());
    });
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
            editor.layout.mode = mode;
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
        editor.layout.mode = NoteViewMode::Preview;
        cx.notify();
    });
    editor.read_with(vcx, |editor, cx| {
        assert!(editor.target_observation.is_some());
        assert!(editor.runbook_view(cx).command_groups.is_some());
    });
    for width in [320., 640., 900., 1400.] {
        vcx.simulate_resize(gpui::size(gpui::px(width), gpui::px(600.)));
        // The first frame measures the editor, the next applies its toolbar layout.
        vcx.run_until_parked_with_frame();
        vcx.run_until_parked_with_frame();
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
    vcx.run_until_parked_with_frame();
    assert!(vcx.debug_bounds("note-target-selector").is_none());
    assert!(editor.read_with(vcx, |editor, _| editor.target_observation.is_none()));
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

fn workspace_note(
    cx: &mut TestAppContext,
    root: &TestConfigDir,
) -> (
    gpui::Entity<NyaTermApp>,
    gpui::Entity<NoteEditor>,
    gpui::VisualTestContext,
) {
    let app =
        crate::features::test_support::app_with_visible_local_session(cx, root.path(), "fixture");
    app.update(cx, |app, cx| app.sync_component_theme(cx));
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
    let (_, mut vcx) = cx.add_window_view(|window, cx| {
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
    app.update(&mut vcx, |app, _| {
        app.shell.remember_main_window(handle);
        app.notes
            .register_editor_view("moving-note".into(), view.clone());
    });
    (app, view, vcx)
}

#[test]
fn note_body_only_invalidates_the_workspace_when_dirty_state_changes() {
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let root = TestConfigDir::new("nyaterm-note-dirty-notifications");
    let (app, view, ref mut vcx) = workspace_note(&mut cx, &root);
    vcx.run_until_parked();
    let changes = std::rc::Rc::new(std::cell::Cell::new(0));
    let seen = changes.clone();
    let _subscription = vcx.update(|_, cx| cx.observe(&app, move |_, _| seen.set(seen.get() + 1)));
    view.update(vcx, |view, cx| view.mark_dirty(cx));
    assert_eq!(changes.get(), 1);
    view.update(vcx, |view, cx| view.mark_dirty(cx));
    assert_eq!(changes.get(), 1);
    let title = view.read_with(vcx, |view, _| view.title.clone());
    title.update(vcx, |_, cx| {
        cx.emit(nyaterm_ui::NyaInputEvent::Changed("new title".into()))
    });
    assert_eq!(changes.get(), 2);
    let renders = std::rc::Rc::new(std::cell::Cell::new(0));
    let seen = renders.clone();
    let _editor_subscription =
        vcx.update(|_, cx| cx.observe(&view, move |_, _| seen.set(seen.get() + 1)));
    app.update(vcx, |_, cx| cx.notify());
    assert_eq!(renders.get(), 0);
    app.update(vcx, |app, cx| app.notes.appearance_changed(cx));
    assert_eq!(renders.get(), 1);
}

#[test]
fn note_moves_between_workspace_and_window_without_replacing_editor_state() {
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let root = TestConfigDir::new("nyaterm-note-host-migration");
    let (app, view, ref mut vcx) = workspace_note(&mut cx, &root);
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
            assert_eq!(view.layout.mode, NoteViewMode::Split);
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

fn draw_runbook_note(cx: &mut gpui::VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    cx.run_until_parked();
    let toolbar = cx.debug_bounds("note-editor-toolbar").unwrap();
    let actions = cx.debug_bounds("note-code-actions-8").unwrap();
    assert!(actions.top() >= toolbar.bottom());
    for command in ["note-command-8-0", "note-command-8-4", "note-command-8-11"] {
        let bounds = cx.debug_bounds(command).unwrap();
        assert!(bounds.top() >= actions.bottom());
        assert!(bounds.size.height > gpui::px(0.));
    }
}

fn render_runbook_note_in_full_workspace_and_window() {
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let root = TestConfigDir::new("nyaterm-note-workspace-stack");
    let app = crate::features::test_support::app_with_visible_local_session(
        &mut cx,
        root.path(),
        "fixture",
    );
    app.update(&mut cx, |app, cx| {
        app.sync_component_theme(cx);
        app.session.mark_restore_complete();
        app.shell.set_workspace_pane_layout_restored(true);
        app.shell.complete_terminal_windows_restore();
        app.reconcile_terminal_windows();
    });
    let (_, ref mut vcx) = cx.add_window_view(|window, cx| nya_root(app.clone(), window, cx));
    let handle = vcx.update(|window, _| window.window_handle().downcast().unwrap());
    app.update(vcx, |app, _| app.shell.remember_main_window(handle));
    let source = "# test\n\n```bash\npwd\nls -la\ndocker ps\n```";
    let view = vcx.update(|window, cx| {
        cx.new(|cx| {
            NoteEditor::new(
                app.clone(),
                NoteDocument {
                    id: "stack-note".into(),
                    parent_id: None,
                    title: "Test".into(),
                    markdown: source.into(),
                    sort_order: 0,
                    revision: 1,
                    created_at_ms: 1,
                    updated_at_ms: 1,
                    extra: Default::default(),
                },
                ChildWindowSpec::document("Note".into(), 1040., 760.).chrome(),
                window,
                cx,
            )
        })
    });
    app.update(vcx, |app, cx| {
        app.notes
            .register_editor_view("stack-note".into(), view.clone());
        app.open_note_editor("stack-note".into(), cx);
    });
    // Use the complete application root: the shallow host used by the state
    // migration test misses the Windows main-window rendering stack depth.
    draw_runbook_note(vcx);
    let surface = view.read_with(vcx, |view, _| view.editor.entity_id());
    for detached in [true, false] {
        app.update(vcx, |app, cx| {
            if detached {
                app.open_note_editor_as_window("stack-note".into(), cx);
            } else {
                app.open_note_editor("stack-note".into(), cx);
            }
        });
        vcx.run_until_parked();
        if detached {
            let handle =
                app.read_with(vcx, |app, _| app.notes.editor_window("stack-note").unwrap());
            let mut detached_cx = gpui::VisualTestContext::from_window(handle.into(), vcx);
            draw_runbook_note(&mut detached_cx);
        } else {
            draw_runbook_note(vcx);
        }
        view.read_with(vcx, |view, cx| {
            assert_eq!(view.in_workspace, !detached);
            assert_eq!(view.editor.entity_id(), surface);
            assert_eq!(view.editor.read(cx).value(cx), source);
            assert!(!view.dirty);
        });
    }
}

#[test]
fn runbook_note_renders_in_full_workspace_with_limited_stack() {
    const CHILD: &str = "NYATERM_NOTE_STACK_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "features::notes::editor::preview_tests::runbook_note_renders_in_full_workspace_with_limited_stack",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("start note stack regression subprocess");
        let started = std::time::Instant::now();
        while child.try_wait().unwrap().is_none() {
            if started.elapsed() > std::time::Duration::from_secs(60) {
                child.kill().unwrap();
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "note stack regression failed: {}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
        return;
    }
    // Match the Windows main thread's one-MiB budget. Linux's smaller rendering
    // frames need a tighter budget to exercise the same nested button overflow.
    let stack_kib = if cfg!(target_os = "linux") { 896 } else { 1024 };
    std::thread::Builder::new()
        .name("limited-stack-note-workspace".into())
        .stack_size(stack_kib * 1024)
        .spawn(render_runbook_note_in_full_workspace_and_window)
        .unwrap()
        .join()
        .unwrap();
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
    let (_, ref mut vcx) = cx.add_window_view(|window, cx| {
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

#[test]
fn clean_deleted_note_tab_closes_and_clears_close_transaction() {
    use nyaterm_notes_gpui::editor::SaveStatus;
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let root = TestConfigDir::new("nyaterm-note-close-deleted-clean");
    let app = crate::features::test_support::app_with_visible_local_session(
        &mut cx,
        root.path(),
        "fixture",
    );
    app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
    let note = NoteDocument {
        id: "deleted-clean-note".into(),
        parent_id: None,
        title: "Deleted".into(),
        markdown: "saved".into(),
        sort_order: 0,
        revision: 1,
        created_at_ms: 1,
        updated_at_ms: 1,
        extra: Default::default(),
    };
    let mut editor = None;
    let (_, ref mut vcx) = cx.add_window_view(|window, cx| {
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
            .register_editor_view("deleted-clean-note".into(), editor.clone())
    });
    vcx.update(|_, cx| {
        super::super::workspace::mount_editor(app.clone(), editor.clone(), false, cx)
    });
    editor.update(vcx, |editor, _| {
        editor.dirty = false;
        editor.status = SaveStatus::Deleted;
    });
    let note_key = crate::models::WorkspaceTabId::Note("deleted-clean-note".into()).layout_key();
    let before = app.read_with(vcx, |app, _| app.workspace_tab_ids());
    assert!(before.contains(&note_key));
    app.update(vcx, |app, cx| {
        app.request_workspace_tabs_close(before.clone(), None, cx)
    });
    vcx.run_until_parked();
    app.read_with(vcx, |app, _| {
        assert!(!app.workspace_tab_ids().contains(&note_key));
        assert!(app.shell.workspace.editor_close.is_none());
    });
}

#[test]
fn deleted_note_with_unsaved_edits_cancels_without_native_window() {
    use nyaterm_notes_gpui::editor::SaveStatus;
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let root = TestConfigDir::new("nyaterm-note-close-deleted-dirty");
    let app = crate::features::test_support::app_with_visible_local_session(
        &mut cx,
        root.path(),
        "fixture",
    );
    app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
    let note = NoteDocument {
        id: "deleted-dirty-note".into(),
        parent_id: None,
        title: "Deleted dirty".into(),
        markdown: "unsaved".into(),
        sort_order: 0,
        revision: 1,
        created_at_ms: 1,
        updated_at_ms: 1,
        extra: Default::default(),
    };
    let mut editor = None;
    let (_, ref mut vcx) = cx.add_window_view(|window, cx| {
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
            .register_editor_view("deleted-dirty-note".into(), editor.clone())
    });
    vcx.update(|_, cx| {
        super::super::workspace::mount_editor(app.clone(), editor.clone(), false, cx)
    });
    editor.update(vcx, |editor, _| {
        editor.dirty = true;
        editor.status = SaveStatus::Deleted;
    });
    let before = app.read_with(vcx, |app, _| app.workspace_tab_ids());
    app.update(vcx, |app, cx| {
        app.request_workspace_tabs_close(before.clone(), None, cx)
    });
    vcx.run_until_parked();
    app.read_with(vcx, |app, cx| {
        assert_eq!(app.workspace_tab_ids(), before);
        assert!(app.shell.workspace.editor_close.is_none());
        assert!(app.has_unconfirmed_editor_changes(cx));
    });
    editor.read_with(vcx, |editor, _| {
        assert!(!editor.close_requested);
        assert!(!editor.close_prompt_open);
    });
}

#[test]
fn marking_deleted_document_stops_autosave_and_disables_title() {
    use nyaterm_notes_gpui::editor::SaveStatus;
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let root = TestConfigDir::new("nyaterm-note-deleted-autosave");
    let app = crate::features::test_support::app_with_visible_local_session(
        &mut cx,
        root.path(),
        "fixture",
    );
    app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
    let note = NoteDocument {
        id: "autosave-note".into(),
        parent_id: None,
        title: "Autosave".into(),
        markdown: "draft".into(),
        sort_order: 0,
        revision: 1,
        created_at_ms: 1,
        updated_at_ms: 1,
        extra: Default::default(),
    };
    let mut editor = None;
    let (_, ref mut vcx) = cx.add_window_view(|window, cx| {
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
    editor.update(vcx, |editor, cx| {
        editor.dirty = true;
        editor.status = SaveStatus::Unsaved;
        editor.mark_dirty(cx);
        assert!(editor.debounce.is_some());
        editor.mark_document_deleted(cx);
        assert!(editor.debounce.is_none());
        assert_eq!(editor.status, SaveStatus::Deleted);
    });
    vcx.run_until_parked();
    editor.read_with(vcx, |editor, cx| {
        assert!(editor.title.read(cx).is_disabled());
    });
}

#[test]
fn missing_parent_note_copy_falls_back_to_root() {
    use nyaterm_core::{NoteFolder, NoteTreePayload};
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let root = TestConfigDir::new("nyaterm-note-copy-parent");
    let app = crate::features::test_support::app_with_visible_local_session(
        &mut cx,
        root.path(),
        "fixture",
    );
    app.update(&mut cx, |app, _| {
        let generation = app.notes.begin_refresh();
        assert!(app.notes.apply_load(
            generation,
            NoteTreePayload {
                folders: vec![NoteFolder {
                    id: "folder".into(),
                    parent_id: None,
                    name: "Folder".into(),
                    sort_order: 0,
                    created_at_ms: 1,
                    updated_at_ms: 1,
                    extra: Default::default(),
                }],
                notes: vec![],
                ui: Default::default(),
            },
        ));
        assert_eq!(
            app.note_copy_parent(Some("folder".into())),
            Some("folder".into())
        );
        assert_eq!(app.note_copy_parent(Some("missing".into())), None);
        assert_eq!(app.note_copy_parent(None), None);
    });
}
