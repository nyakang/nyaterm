use gpui::{
    AppContext as _, Context, Entity, EntityInputHandler as _, IntoElement, KeyDownEvent,
    Keystroke, Modifiers, ParentElement as _, Render, Styled as _, TestAppContext,
    VisualTestContext, Window, div, px,
};
use nyaterm_core::{AppRuntime, QuickCommandCategory, QuickCommandsConfig, RuntimeMode};
use nyaterm_store::StoreDomain;
use nyaterm_ui::{NyaInputState, nya_root};

use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
use crate::features::NyaTermApp;
use crate::models::QuickCommandEditorState;
use crate::test_support::{TestAppCleanup, TestConfigDir};

struct EditorHost {
    panel: Entity<crate::features::panels::quick_command_editor_overlay::QuickCommandEditorPanel>,
}

impl Render for EditorHost {
    fn render(&mut self, _: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let editor = self.panel.clone();
        div().relative().w(px(560.)).h(px(800.)).child(editor)
    }
}

fn category(name: &str, order: i32) -> QuickCommandCategory {
    QuickCommandCategory {
        id: name.into(),
        name: name.into(),
        parent_id: None,
        sort_order: order,
    }
}

fn hosted_editor(
    cx: &mut TestAppContext,
    root: &TestConfigDir,
    native: bool,
    categories: Vec<QuickCommandCategory>,
) -> (Entity<NyaTermApp>, VisualTestContext) {
    let runtime = AppRuntime::from_parts_for_test(
        RuntimeMode::Portable,
        root.path().to_path_buf(),
        root.path().join("config"),
        root.path().join("logs"),
        root.path().join("cache"),
        None,
    );
    let stores = UiStoreHandles {
        startup_restore: cx.new(|_| StartupRestoreStore::default()),
        overlays: cx.new(|_| OverlayStore::default()),
    };
    let app = cx.new(|cx| NyaTermApp::new(runtime, stores, cx));
    app.update(cx, |app, cx| {
        app.sync_component_theme(cx);
        app.commands
            .replace_quick_command_catalog(Vec::new(), categories);
        let config = app.commands.quick_command_config();
        app.store_blocking_client()
            .request_mutation_fn(StoreDomain::Commands, move |store| {
                store.save_quick_commands(config)
            })
            .unwrap();
        let mut editor = QuickCommandEditorState::blank();
        // Valid fields make an accidental parent save observable in the database.
        editor.label = "Category keyboard regression".into();
        editor.command = "echo test".into();
        app.start_quick_editor(editor, native, cx);
    });
    let host_app = app.clone();
    let (_, mut vcx) = cx.add_window_view(move |window, cx| {
        let panel = host_app.read(cx).commands.quick_editor().unwrap().clone();
        let host = cx.new(|_| EditorHost { panel });
        nya_root(host, window, cx)
    });
    draw(&mut vcx);
    draw(&mut vcx);
    (app, vcx)
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        _ = window.draw(cx);
    });
    cx.run_until_parked();
}

fn open_picker(app: &Entity<NyaTermApp>, cx: &mut VisualTestContext) -> Entity<NyaInputState> {
    draw(cx);
    let trigger = cx
        .debug_bounds("quick-command-editor-category-trigger")
        .unwrap();
    cx.simulate_click(trigger.center(), Modifiers::none());
    draw(cx);
    draw(cx);
    let input = app.read_with(cx, |app, cx| {
        assert!(
            app.commands
                .editor_panel(cx)
                .state
                .quick_editor_category_picker_is_open()
        );
        assert!(
            app.commands
                .editor_panel(cx)
                .form
                .field("quick-command.editor.new-category")
                .is_none()
        );
        app.commands
            .editor_panel(cx)
            .form
            .field("quick-command.editor.category")
            .unwrap()
    });
    cx.update(|window, cx| {
        assert!(input.read(cx).component_focus_handle(cx).is_focused(window));
    });
    input
}

fn search(cx: &mut VisualTestContext, text: &str) {
    cx.simulate_keystrokes("secondary-a");
    cx.simulate_input(text);
    draw(cx);
}

fn stored(app: &Entity<NyaTermApp>, cx: &mut VisualTestContext) -> QuickCommandsConfig {
    let store = app.read_with(cx, |app, _| app.store_blocking_client());
    store
        .request_fn(StoreDomain::Commands, |store| store.load_quick_commands())
        .unwrap()
}

fn assert_picker_closed_without_save(app: &Entity<NyaTermApp>, cx: &mut VisualTestContext) {
    draw(cx);
    app.read_with(cx, |app, cx| {
        assert!(app.commands.quick_editor().is_some());
        assert!(
            !app.commands
                .editor_panel(cx)
                .state
                .quick_editor_category_picker_is_open()
        );
        assert!(
            !app.commands
                .quick_editor()
                .is_some_and(|p| p.read(cx).state.quick_editor_save_in_flight())
        );
        assert_eq!(
            app.commands
                .editor_panel(cx)
                .state
                .quick_editor_category_search_draft(),
            ""
        );
    });
    cx.update(|window, cx| {
        assert!(
            app.read(cx)
                .commands
                .quick_editor()
                .unwrap()
                .read(cx)
                .state
                .quick_editor_category_trigger_focus()
                .is_focused(window)
        );
    });
    assert!(stored(app, cx).commands.is_empty());
}

#[test]
fn category_enter_selects_existing_and_empty_search_without_saving_in_both_surfaces() {
    for native in [false, true] {
        let root = TestConfigDir::new("nyaterm-category-enter-existing");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let (app, ref mut cx) = hosted_editor(&mut cx, &root, native, vec![category("TEST123", 0)]);
        open_picker(&app, cx);
        search(cx, "TEST1");
        assert!(
            cx.debug_bounds("quick-command-editor-category-create")
                .is_some()
        );
        cx.simulate_keystrokes("enter");
        assert_picker_closed_without_save(&app, cx);
        app.read_with(cx, |app, cx| {
            let editor = &app.commands.editor_panel(cx).state.draft;
            assert_eq!(editor.category_id.as_deref(), Some("TEST123"));
            assert!(editor.category_draft.is_empty());
        });
        let input = open_picker(&app, cx);
        app.read_with(cx, |app, cx| {
            assert_eq!(
                app.commands
                    .editor_panel(cx)
                    .state
                    .quick_editor_category_search_draft(),
                ""
            );
            assert_eq!(
                app.commands
                    .editor_panel(cx)
                    .state
                    .quick_editor_category_highlight(),
                1
            );
        });
        assert_eq!(input.read_with(cx, |input, cx| input.value(cx)), "");
        cx.simulate_keystrokes("up");
        app.read_with(cx, |app, cx| {
            assert_eq!(
                app.commands
                    .editor_panel(cx)
                    .state
                    .quick_editor_category_highlight(),
                0
            )
        });
        cx.simulate_keystrokes("enter");
        assert_picker_closed_without_save(&app, cx);
        app.read_with(cx, |app, cx| {
            assert_eq!(app.commands.editor_panel(cx).state.draft.category_id, None)
        });
    }
}

#[test]
fn category_modified_enter_never_selects_creates_or_saves_in_both_surfaces() {
    for native in [false, true] {
        let root = TestConfigDir::new("nyaterm-category-modified-enter");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let (app, ref mut cx) = hosted_editor(&mut cx, &root, native, vec![category("TEST123", 0)]);
        open_picker(&app, cx);
        for query in ["NEW", "TEST123", "   "] {
            search(cx, query);
            cx.simulate_keystrokes("shift-enter ctrl-enter alt-enter cmd-enter");
            let mut key = Keystroke::parse("enter").unwrap();
            key.modifiers.function = true;
            cx.simulate_event(KeyDownEvent {
                keystroke: key,
                is_held: false,
                prefer_character_input: false,
            });
            draw(cx);
            app.read_with(cx, |app, cx| {
                assert!(
                    app.commands
                        .editor_panel(cx)
                        .state
                        .quick_editor_category_picker_is_open()
                );
                let editor = &app.commands.editor_panel(cx).state.draft;
                assert_eq!(editor.category_id, None);
                assert!(editor.category_draft.is_empty());
                assert!(editor.error.is_none());
            });
            assert!(stored(&app, cx).commands.is_empty());
        }
        cx.simulate_keystrokes("escape");
        assert_picker_closed_without_save(&app, cx);
    }
}

#[test]
fn category_navigation_and_click_share_creation_draft_and_escape_preserves_it() {
    for native in [false, true] {
        let root = TestConfigDir::new("nyaterm-category-create-draft");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let (app, ref mut cx) = hosted_editor(&mut cx, &root, native, vec![category("TEST123", 0)]);
        open_picker(&app, cx);
        search(cx, "TEST1");
        cx.simulate_keystrokes("up down down enter");
        assert_picker_closed_without_save(&app, cx);
        app.read_with(cx, |app, cx| {
            assert_eq!(
                app.commands.editor_panel(cx).state.draft.category_draft,
                "TEST1"
            )
        });
        assert_eq!(stored(&app, cx).categories.len(), 1);
        open_picker(&app, cx);
        search(cx, "TEST123");
        cx.simulate_keystrokes("escape");
        assert_picker_closed_without_save(&app, cx);
        app.read_with(cx, |app, cx| {
            assert_eq!(
                app.commands.editor_panel(cx).state.draft.category_draft,
                "TEST1"
            )
        });
        open_picker(&app, cx);
        search(cx, "Operations");
        let row = cx
            .debug_bounds("quick-command-editor-category-create")
            .unwrap();
        cx.simulate_click(row.center(), Modifiers::none());
        assert_picker_closed_without_save(&app, cx);
        app.read_with(cx, |app, cx| {
            assert_eq!(
                app.commands.editor_panel(cx).state.draft.category_draft,
                "Operations"
            )
        });
        app.update(cx, |app, cx| app.close_quick_command_editor(cx));
        draw(cx);
        assert_eq!(stored(&app, cx).categories.len(), 1);
        assert!(stored(&app, cx).commands.is_empty());
    }
}

#[test]
fn category_ime_confirmation_does_not_create_or_save_before_a_separate_enter() {
    for native in [false, true] {
        let root = TestConfigDir::new("nyaterm-category-ime");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let (app, ref mut cx) = hosted_editor(&mut cx, &root, native, Vec::new());
        let input = open_picker(&app, cx);
        search(cx, "draft");
        cx.update(|window, cx| {
            let component = input.read(cx).component_state().unwrap();
            component.update(cx, |state, cx| {
                state.replace_and_mark_text_in_range(
                    Some(0..5),
                    "中文分类",
                    Some(0..4),
                    window,
                    cx,
                );
            });
            assert!(input.update(cx, |state, cx| state.is_composing(window, cx)));
        });
        draw(cx);
        let row = cx
            .debug_bounds("quick-command-editor-category-create")
            .unwrap();
        cx.simulate_click(row.center(), Modifiers::none());
        draw(cx);
        app.read_with(cx, |app, cx| {
            assert!(
                app.commands
                    .editor_panel(cx)
                    .state
                    .quick_editor_category_picker_is_open()
            );
            assert!(
                app.commands
                    .editor_panel(cx)
                    .state
                    .draft
                    .category_draft
                    .is_empty()
            );
        });
        for key in ["down", "up"] {
            cx.simulate_keystrokes(key);
            cx.update(|window, cx| {
                assert!(
                    input.update(cx, |state, cx| state.is_composing(window, cx)),
                    "{key} must leave composition active"
                );
            });
        }
        cx.simulate_keystrokes("enter");
        draw(cx);
        app.read_with(cx, |app, cx| {
            assert!(
                app.commands
                    .editor_panel(cx)
                    .state
                    .quick_editor_category_picker_is_open()
            );
            assert!(
                app.commands
                    .editor_panel(cx)
                    .state
                    .draft
                    .category_draft
                    .is_empty()
            );
        });
        assert!(stored(&app, cx).commands.is_empty());
        app.read_with(cx, |app, cx| {
            assert_eq!(
                app.commands
                    .editor_panel(cx)
                    .state
                    .quick_editor_category_search_draft(),
                "中文分类"
            )
        });
        assert!(
            cx.debug_bounds("quick-command-editor-category-create")
                .is_some()
        );
        cx.update(|window, cx| {
            let component = input.read(cx).component_state().unwrap();
            component.update(cx, |state, cx| state.unmark_text(window, cx));
        });
        draw(cx);
        cx.simulate_keystrokes("enter");
        assert_picker_closed_without_save(&app, cx);
        app.read_with(cx, |app, cx| {
            assert_eq!(
                app.commands.editor_panel(cx).state.draft.category_draft,
                "中文分类"
            )
        });
        assert!(stored(&app, cx).categories.is_empty());
        let input = open_picker(&app, cx);
        cx.update(|window, cx| {
            let component = input.read(cx).component_state().unwrap();
            component.update(cx, |state, cx| {
                state.replace_and_mark_text_in_range(None, "候选", Some(0..2), window, cx);
            });
        });
        draw(cx);
        cx.simulate_keystrokes("escape");
        draw(cx);
        app.read_with(cx, |app, cx| {
            assert!(
                app.commands
                    .editor_panel(cx)
                    .state
                    .quick_editor_category_picker_is_open()
            )
        });
        cx.simulate_keystrokes("escape");
        assert_picker_closed_without_save(&app, cx);
        app.read_with(cx, |app, cx| {
            assert_eq!(
                app.commands.editor_panel(cx).state.draft.category_draft,
                "中文分类"
            )
        });
    }
}

#[test]
fn category_keyboard_navigation_scrolls_and_mouse_hover_updates_the_highlight() {
    for native in [false, true] {
        let root = TestConfigDir::new("nyaterm-category-scroll");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let categories = (0..20)
            .map(|i| category(&format!("Category{i:02}"), i))
            .collect();
        let (app, ref mut cx) = hosted_editor(&mut cx, &root, native, categories);
        open_picker(&app, cx);
        search(cx, "Category");
        for _ in 0..20 {
            cx.simulate_keystrokes("down");
            draw(cx);
        }
        let viewport = cx
            .debug_bounds("quick-command-editor-category-list")
            .unwrap();
        let create = cx
            .debug_bounds("quick-command-editor-category-create")
            .unwrap();
        assert!(create.top() >= viewport.top() && create.bottom() <= viewport.bottom());
        app.read_with(cx, |app, cx| {
            assert_eq!(
                app.commands
                    .editor_panel(cx)
                    .state
                    .quick_editor_category_highlight(),
                20
            );
            assert!(
                app.commands
                    .editor_panel(cx)
                    .state
                    .quick_editor_category_scroll()
                    .offset()
                    .y
                    < px(0.)
            );
        });
        let row = cx
            .debug_bounds("quick-command-editor-category-Category19")
            .unwrap();
        cx.simulate_mouse_move(row.center(), None, Modifiers::none());
        draw(cx);
        app.read_with(cx, |app, cx| {
            assert_eq!(
                app.commands
                    .editor_panel(cx)
                    .state
                    .quick_editor_category_highlight(),
                19
            )
        });
        cx.simulate_keystrokes("enter");
        assert_picker_closed_without_save(&app, cx);
        app.read_with(cx, |app, cx| {
            assert_eq!(
                app.commands
                    .editor_panel(cx)
                    .state
                    .draft
                    .category_id
                    .as_deref(),
                Some("Category19")
            )
        });
    }
}

#[test]
fn category_creation_persists_once_only_after_explicit_editor_save() {
    for native in [false, true] {
        let root = TestConfigDir::new("nyaterm-category-save");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let (app, ref mut cx) = hosted_editor(&mut cx, &root, native, Vec::new());
        open_picker(&app, cx);
        search(cx, "Operations");
        cx.simulate_keystrokes("enter");
        assert_picker_closed_without_save(&app, cx);
        assert!(stored(&app, cx).categories.is_empty());
        cx.simulate_keystrokes("secondary-s");
        draw(cx);
        let config = stored(&app, cx);
        draw(cx);
        assert_eq!(config.categories.len(), 1);
        assert_eq!(config.categories[0].name, "Operations");
        assert_eq!(config.commands.len(), 1);
        assert_eq!(
            config.commands[0].category_id.as_deref(),
            Some(config.categories[0].id.as_str())
        );
        app.read_with(cx, |app, _| assert!(app.commands.quick_editor().is_none()));
    }
}

#[test]
fn shortcut_recording_appends_deduplicates_and_cancels_without_submitting_the_editor() {
    for native in [false, true] {
        let root = TestConfigDir::new("nyaterm-quick-shortcut");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let (app, ref mut cx) = hosted_editor(&mut cx, &root, native, vec![]);
        let handle = cx.update(|window, _| window.window_handle().downcast().unwrap());
        app.update(cx, |app, cx| {
            app.shell.remember_main_window(handle);
            app.ensure_shortcut_interceptor(cx);
        });
        for (key, expected, conflict) in [
            ("ctrl-alt-1", "ctrl+alt+1", false),
            ("ctrl-alt-1", "ctrl+alt+1", false),
            ("ctrl-alt-2", "ctrl+alt+1,ctrl+alt+2", false),
            ("escape", "ctrl+alt+1,ctrl+alt+2", false),
            ("secondary-shift-c", "ctrl+alt+1,ctrl+alt+2", true),
        ] {
            draw(cx);
            let bounds = cx.debug_bounds("quick-command-shortcut-record").unwrap();
            cx.simulate_click(bounds.center(), Modifiers::none());
            draw(cx);
            cx.update(|window, cx| {
                assert!(
                    app.read(cx)
                        .commands
                        .quick_editor()
                        .unwrap()
                        .read(cx)
                        .state
                        .quick_shortcut_recorder()
                        .is_focused(window)
                );
            });
            cx.simulate_keystrokes(key);
            draw(cx);
            app.read_with(cx, |app, cx| {
                let draft = &app.commands.editor_panel(cx).state.draft;
                assert_eq!(draft.shortcut, expected, "{key}");
                assert_eq!(draft.error.is_some(), conflict, "{key}");
                assert!(
                    !app.commands
                        .quick_editor()
                        .is_some_and(|p| p.read(cx).state.quick_editor_save_in_flight())
                );
            });
        }
        assert!(stored(&app, cx).commands.is_empty());
        let clear = cx.debug_bounds("quick-command-shortcut-clear").unwrap();
        cx.simulate_click(clear.center(), Modifiers::none());
        draw(cx);
        app.read_with(cx, |app, cx| {
            let draft = &app.commands.editor_panel(cx).state.draft;
            assert!(draft.shortcut.is_empty());
            assert!(draft.error.is_none());
        });
        let record = cx.debug_bounds("quick-command-shortcut-record").unwrap();
        cx.simulate_click(record.center(), Modifiers::none());
        draw(cx);
        cx.simulate_keystrokes("ctrl-s");
        draw(cx);
        assert!(stored(&app, cx).commands.is_empty());
        cx.simulate_keystrokes("secondary-s");
        draw(cx);
        let config = stored(&app, cx);
        assert_eq!(config.commands.len(), 1);
        assert_eq!(config.commands[0].shortcut.as_deref(), Some("ctrl+s"));
    }
}

#[test]
fn quick_editor_is_local_and_reopen_preserves_draft() {
    let root = TestConfigDir::new("nyaterm-editor-local");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, ref mut cx) = hosted_editor(&mut cx, &root, false, vec![category("One", 0)]);
    let panel = app.read_with(cx, |app, _| {
        assert!(!app.commands.can_clear_quick_commands());
        app.commands.quick_editor().unwrap().clone()
    });
    let renders = panel.read_with(cx, |panel, _| panel.renders);
    app.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert_eq!(panel.read_with(cx, |panel, _| panel.renders), renders);
    let _guard = cx.update(|_, cx| cx.observe(&app, |_, _| panic!("editor notified workspace")));
    open_picker(&app, cx);
    search(cx, "One");
    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_quick_command_editor_with_command("replacement".into(), window, cx);
            assert_eq!(app.commands.quick_editor(), Some(&panel));
            assert_eq!(panel.read(cx).state.draft.command, "echo test");
            assert_eq!(
                panel.read(cx).state.draft.category_id.as_deref(),
                Some("One")
            );
        })
    });
}

#[test]
fn quick_editor_old_save_cannot_close_a_replacement() {
    let root = TestConfigDir::new("nyaterm-editor-reopen");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, ref mut cx) = hosted_editor(&mut cx, &root, false, vec![]);
    let panel = app.read_with(cx, |app, _| app.commands.quick_editor().unwrap().clone());
    cx.update(|_, cx| {
        panel.update(cx, |panel, cx| {
            panel.save_quick_command_editor(cx);
            panel.save_quick_command_editor(cx);
            panel.close(cx);
        });
    });
    let next = app.update(cx, |app, cx| {
        app.start_quick_editor(
            QuickCommandEditorState::from_terminal_selection("next".into()),
            false,
            cx,
        )
    });
    assert_ne!(panel, next);
    let config = stored(&app, cx);
    assert_eq!(config.commands.len(), 1);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app.read_with(cx, |app, _| app.commands.quick_commands().is_empty()) {
        assert!(std::time::Instant::now() < deadline);
        draw(cx);
    }
    app.read_with(cx, |app, cx| {
        assert_eq!(app.commands.quick_editor(), Some(&next));
        assert_eq!(next.read(cx).state.draft.command, "next");
        assert!(next.read(cx).state.draft.error.is_none());
    });
}
