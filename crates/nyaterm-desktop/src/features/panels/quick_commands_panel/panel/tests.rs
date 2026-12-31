use gpui::{
    AppContext as _, Context, Entity, InputEvent as _, IntoElement, Modifiers, MouseButton,
    MouseDownEvent, MouseUpEvent, Render, TestAppContext, VisualTestContext, Window, div, point,
    prelude::*, px,
};
use nyaterm_core::quick_command_script::QuickCommandTextMode;
use nyaterm_core::quick_command_script::variables::QuickCommandVariableDef;
use nyaterm_core::{
    AppRuntime, QuickCommand, QuickCommandCategory, RuntimeMode, test_support::TestTempDir,
};
use nyaterm_ui::nya_root;

use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
use crate::features::NyaTermApp;
use crate::models::QuickCommandViewMode;

struct QuickCommandsFixture {
    app: Entity<NyaTermApp>,
}

impl Render for QuickCommandsFixture {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (panel, listeners, focus) = self.app.update(cx, |app, cx| {
            (
                app.quick_commands_panel(cx).into_any_element(),
                app.session_tab_drag_listener_layer(cx),
                app.terminal.input_focus().clone(),
            )
        });
        let app = self.app.clone();
        div()
            .relative()
            .track_focus(&focus)
            .w(px(800.))
            .h(px(500.))
            .child(listeners)
            .child(panel)
            .capture_key_down(move |event, window, cx| {
                app.update(cx, |app, cx| {
                    app.cancel_internal_drag_on_escape(event, window, cx);
                });
            })
    }
}

fn command(id: &str, text: &str) -> QuickCommand {
    serde_json::from_value(serde_json::json!({
        "id": id, "label": id, "command": text,
    }))
    .unwrap()
}

struct QuickCommandEditorFixture {
    panel: Entity<crate::features::panels::quick_command_editor_overlay::QuickCommandEditorPanel>,
}

impl Render for QuickCommandEditorFixture {
    fn render(&mut self, _: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let surface = self.panel.clone();
        div().relative().w(px(560.)).h(px(800.)).child(surface)
    }
}

#[test]
fn quick_command_editor_text_mode_preserves_the_editor_selection_and_undo_in_both_surfaces() {
    for native in [false, true] {
        let root = TestTempDir::new("nyaterm-quick-command-editor-literal");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx, &root);
        app.update(&mut cx, |app, cx| {
            app.start_quick_editor(crate::models::QuickCommandEditorState::blank(), native, cx);
        });
        let fixture_app = app.clone();
        let (_, ref mut cx) = cx.add_window_view(move |window, cx| {
            let panel = fixture_app
                .read(cx)
                .commands
                .quick_editor()
                .unwrap()
                .clone();
            let fixture = cx.new(|_| QuickCommandEditorFixture { panel });
            nya_root(fixture, window, cx)
        });
        draw(cx);
        let input = app.read_with(cx, |app, cx| {
            app.commands
                .editor_panel(cx)
                .form
                .field("quick-command.editor.command")
                .unwrap()
        });
        cx.update(|window, cx| {
            window.focus(&input.read(cx).component_focus_handle(cx), cx);
        });
        draw(cx);
        cx.simulate_input("abc");
        cx.simulate_keystrokes("shift-left shift-left");
        draw(cx);
        assert_eq!(input.read_with(cx, |input, cx| input.value(cx)), "abc");
        let control = cx
            .debug_bounds("quick-command-editor-text-mode-control")
            .unwrap();
        let script = cx.debug_bounds("quick-command.editor.command").unwrap();
        assert!(control.bottom() <= script.top());
        assert!(control.right() <= script.right());
        let select = app.read_with(cx, |app, cx| {
            app.commands
                .editor_panel(cx)
                .form
                .selects
                .field(&"quick-command-editor-text-mode".into())
                .unwrap()
        });
        for (value, mode) in [
            ("literal", QuickCommandTextMode::Literal),
            ("plain", QuickCommandTextMode::Plain),
        ] {
            select.update(cx, |_, cx| {
                cx.emit(nyaterm_ui::NyaSelectEvent::Changed(Some(value.into())));
            });
            draw(cx);
            app.read_with(cx, |app, cx| {
                assert_eq!(app.commands.editor_panel(cx).state.draft.text_mode, mode);
            });
        }
        app.read_with(cx, |app, cx| {
            assert_eq!(
                app.commands
                    .editor_panel(cx)
                    .form
                    .field("quick-command.editor.command")
                    .unwrap(),
                input
            );
        });
        assert_eq!(input.read_with(cx, |input, cx| input.value(cx)), "abc");
        cx.update(|window, cx| {
            window.focus(&input.read(cx).component_focus_handle(cx), cx);
        });
        draw(cx);
        cx.simulate_input("X");
        draw(cx);
        assert_eq!(input.read_with(cx, |input, cx| input.value(cx)), "aX");
        cx.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-z"
        } else {
            "ctrl-z"
        });
        draw(cx);
        assert_eq!(input.read_with(cx, |input, cx| input.value(cx)), "abc");
    }
}

#[test]
fn quick_command_editor_segmented_select_shows_options_and_saves_profile() {
    let native = false;
    let root = TestTempDir::new("nyaterm-quick-command-editor-segmented");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, &root);
    app.update(&mut cx, |app, cx| {
        app.start_quick_editor(crate::models::QuickCommandEditorState::blank(), native, cx);
    });
    let fixture_app = app.clone();
    let (_, ref mut cx) = cx.add_window_view(move |window, cx| {
        let panel = fixture_app
            .read(cx)
            .commands
            .quick_editor()
            .unwrap()
            .clone();
        let fixture = cx.new(|_| QuickCommandEditorFixture { panel });
        nya_root(fixture, window, cx)
    });
    draw(cx);
    assert!(
        cx.debug_bounds("quick-command-editor-segmented-mode")
            .is_none()
    );

    let panel = app.read_with(cx, |app, _| app.commands.quick_editor().unwrap().clone());
    panel.update(cx, |panel, cx| {
        panel.state.apply_quick_editor_input(
            crate::models::QuickCommandEditorField::Command,
            "one\ntwo".into(),
        );
        panel.set_quick_command_editor_text_mode(QuickCommandTextMode::Literal, cx);
    });
    draw(cx);
    assert!(
        cx.debug_bounds("quick-command-literal-newline-hint")
            .is_some()
    );
    panel.update(cx, |panel, cx| {
        panel.set_quick_command_editor_text_mode(QuickCommandTextMode::Plain, cx);
    });
    draw(cx);
    assert!(
        cx.debug_bounds("quick-command-literal-newline-hint")
            .is_none()
    );

    let select = app.read_with(cx, |app, cx| {
        app.commands
            .editor_panel(cx)
            .form
            .selects
            .field(&"quick-command-editor-execution-mode".into())
            .unwrap()
    });
    select.update(cx, |_, cx| {
        cx.emit(nyaterm_ui::NyaSelectEvent::Changed(Some(
            "segmented".into(),
        )));
    });
    draw(cx);
    app.read_with(cx, |app, cx| {
        assert_eq!(
            app.commands.editor_panel(cx).state.draft.execution_mode,
            "segmented"
        );
        assert!(
            app.commands
                .editor_panel(cx)
                .form
                .field("quick-command.editor.segmented-interval")
                .is_some()
        );
    });
    assert!(
        cx.debug_bounds("quick-command-editor-segmented-mode")
            .is_some()
    );
    assert!(
        cx.debug_bounds("quick-command.editor.segmented-interval")
            .is_some()
    );

    app.read_with(cx, |app, _| app.commands.quick_editor().unwrap().clone())
        .update(cx, |app, cx| {
            app.state.apply_quick_editor_input(
                crate::models::QuickCommandEditorField::Label,
                "Segmented".into(),
            );
            app.set_quick_command_editor_segmented_mode(
                nyaterm_core::QuickCommandSegmentedSendMode::Character,
                cx,
            );
        });
    draw(cx);
    let interval = app.read_with(cx, |app, cx| {
        app.commands
            .editor_panel(cx)
            .form
            .field("quick-command.editor.segmented-interval")
            .unwrap()
    });
    assert_eq!(interval.read_with(cx, |input, cx| input.value(cx)), "0.02");
    for text in ["18446744073709551.615", "300.001"] {
        cx.update(|window, cx| {
            window.focus(&interval.read(cx).component_focus_handle(cx), cx);
        });
        cx.simulate_keystrokes("secondary-a");
        cx.simulate_input(text);
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                window.focus(
                    &app.commands
                        .editor_panel(cx)
                        .form
                        .field("quick-command.editor.command")
                        .unwrap()
                        .read(cx)
                        .focus_handle(),
                    cx,
                );
            });
        });
        draw(cx);
        assert_eq!(interval.read_with(cx, |input, cx| input.value(cx)), text);
        app.read_with(cx, |app, cx| {
            assert_eq!(
                app.commands
                    .editor_panel(cx)
                    .state
                    .draft
                    .segmented_send_interval_input,
                text
            );
        });
    }
    app.read_with(cx, |app, _| app.commands.quick_editor().unwrap().clone())
        .update(cx, |panel, cx| panel.save_quick_command_editor(cx));
    // Saving uses the real blocking store worker, outside GPUI's test executor.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        draw(cx);
        if !app.read_with(cx, |app, cx| {
            app.commands
                .quick_editor()
                .is_some_and(|p| p.read(cx).state.quick_editor_save_in_flight())
        }) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "quick command save did not complete"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    app.read_with(cx, |app, _| {
        let command = app
            .commands
            .quick_commands()
            .iter()
            .find(|command| command.label == "Segmented")
            .unwrap();
        assert_eq!(command.text_mode(), QuickCommandTextMode::Plain);
        assert_eq!(command.execution_mode.as_deref(), Some("append"));
        let send = command.segmented_send.as_ref().unwrap();
        assert_eq!(
            send.mode,
            nyaterm_core::QuickCommandSegmentedSendMode::Character
        );
        assert_eq!(send.interval_ms, 300_001);
    });
}

fn app(cx: &mut TestAppContext, root: &TestTempDir) -> Entity<NyaTermApp> {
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
    app.update(cx, |app, cx| app.sync_component_theme(cx));
    app
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        _ = window.draw(cx);
    });
}

fn right_click(cx: &mut VisualTestContext, position: gpui::Point<gpui::Pixels>) {
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Right,
        position,
        modifiers: Modifiers::default(),
        click_count: 1,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        button: MouseButton::Right,
        position,
        modifiers: Modifiers::default(),
        click_count: 1,
    });
    draw(cx);
}

#[test]
fn quick_command_context_menu_copies_each_row_and_resets_to_blank_in_every_view() {
    for mode in [
        QuickCommandViewMode::List,
        QuickCommandViewMode::Compact,
        QuickCommandViewMode::Tile,
    ] {
        let root = TestTempDir::new("nyaterm-quick-command-context");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx, &root);
        app.update(&mut cx, |app, _| {
            app.commands.replace_quick_command_catalog(
                vec![
                    command("first", "  printf 'first'\n"),
                    command("second", "pwd\nprintf 'second'"),
                ],
                vec![QuickCommandCategory {
                    id: "docker".into(),
                    name: "Docker".into(),
                    parent_id: None,
                    sort_order: 0,
                }],
            );
            app.commands.set_quick_view_mode(mode);
        });
        let fixture_app = app.clone();
        let (_, ref mut cx) = cx.add_window_view(move |window, cx| {
            cx.observe(&fixture_app, |_, _, cx| cx.notify()).detach();
            let fixture = cx.new(|_| QuickCommandsFixture { app: fixture_app });
            nya_root(fixture, window, cx)
        });
        draw(cx);

        for (selector, text) in [
            ("quick-command-row-first", "  printf 'first'\n"),
            ("quick-command-row-second", "pwd\nprintf 'second'"),
        ] {
            let row = cx.debug_bounds(selector).unwrap();
            right_click(cx, row.center());
            cx.simulate_keystrokes("down down down enter");
            draw(cx);
            cx.update(|_, cx| {
                assert_eq!(
                    cx.read_clipboard(gpui::ClipboardKind::Standard)
                        .and_then(|item| item.text())
                        .as_deref(),
                    Some(text),
                    "{mode:?}: copied the wrong row"
                );
            });
        }

        // Select without rendering first: the action must use current state, and
        // the blank-area capture must clear the previous row's menu target.
        app.update(cx, |app, _| {
            app.commands.select_quick_category("docker".into())
        });
        let pane = cx.debug_bounds("quick-command-pane").unwrap();
        right_click(cx, point(pane.center().x, pane.bottom() - px(20.)));
        cx.simulate_keystrokes("down enter");
        draw(cx);
        app.read_with(cx, |app, cx| {
            let editor = &app
                .commands
                .quick_editor()
                .expect("blank menu should create a command")
                .read(cx)
                .state
                .draft;
            assert_eq!(editor.category_id.as_deref(), Some("docker"));
            assert!(editor.command.is_empty());
        });
    }
}

#[test]
fn quick_command_context_menu_duplicates_command_into_store_without_shortcut_conflict() {
    use nyaterm_store::StoreDomain;

    let root = TestTempDir::new("nyaterm-quick-command-duplicate");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, &root);
    app.update(&mut cx, |app, cx| {
        let mut first = command("first", "docker ps --format '{{.Names}}'");
        first.label = "List containers".into();
        first.shortcut = Some("ctrl+shift+9".into());
        first.category_id = Some("docker".into());
        first.description = Some("Running containers".into());
        first.pinned = Some(true);
        first.use_count = Some(7);
        first.sort_order = Some(0);
        let categories = vec![QuickCommandCategory {
            id: "docker".into(),
            name: "Docker".into(),
            parent_id: None,
            sort_order: 0,
        }];
        app.replace_quick_command_catalog(vec![first], categories, cx);
        let config = app.commands.quick_command_config();
        app.store_blocking_client()
            .request_fn(StoreDomain::Commands, move |store| {
                store.save_quick_commands(config)
            })
            .unwrap();
        app.commands.set_quick_view_mode(QuickCommandViewMode::List);
    });
    let fixture_app = app.clone();
    let (_, ref mut cx) = cx.add_window_view(move |window, cx| {
        cx.observe(&fixture_app, |_, _, cx| cx.notify()).detach();
        let fixture = cx.new(|_| QuickCommandsFixture { app: fixture_app });
        nya_root(fixture, window, cx)
    });
    draw(cx);

    let row = cx.debug_bounds("quick-command-row-first").unwrap();
    right_click(cx, row.center());
    cx.simulate_keystrokes("down down enter");

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app.read_with(cx, |app, _| app.commands.quick_commands().len()) < 2 {
        assert!(
            std::time::Instant::now() < deadline,
            "quick command duplicate did not complete"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
        draw(cx);
    }

    app.update(cx, |app, cx| {
        assert_eq!(app.commands.shortcut_registry.disabled_count(), 0);
        let copy = app
            .commands
            .quick_commands()
            .iter()
            .find(|item| item.id != "first")
            .expect("duplicated quick command in catalog")
            .clone();
        assert_eq!(copy.label, "List containers (copy)");
        assert_eq!(copy.command, "docker ps --format '{{.Names}}'");
        assert_eq!(copy.shortcut, None);
        assert_eq!(copy.category_id.as_deref(), Some("docker"));
        assert_eq!(copy.description.as_deref(), Some("Running containers"));
        assert_eq!(copy.pinned, Some(true));
        assert_eq!(copy.use_count, None);
        assert_eq!(copy.sort_order, None);
        assert!(copy.created_at.is_some());
        assert!(copy.updated_at.is_some());

        let stored = app
            .store_blocking_client()
            .request_fn(StoreDomain::Commands, |store| store.load_quick_commands())
            .unwrap();
        assert_eq!(stored.commands.len(), 2);
        assert!(stored.commands.iter().any(|item| item.id == copy.id));

        app.duplicate_quick_command("missing-command".into(), cx);
        assert_eq!(app.shell.status(), "quick command is no longer available");
    });
}

#[test]
fn quick_command_toolbar_and_empty_state_create_in_an_empty_selected_category() {
    for selector in ["quick-command-add", "quick-command-empty-add"] {
        let root = TestTempDir::new("nyaterm-quick-command-toolbar-category");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx, &root);
        app.update(&mut cx, |app, _| {
            app.commands.replace_quick_command_catalog(
                vec![command("elsewhere", "pwd")],
                vec![QuickCommandCategory {
                    id: "docker".into(),
                    name: "Docker".into(),
                    parent_id: None,
                    sort_order: 0,
                }],
            );
            app.commands.select_quick_category("docker".into());
        });
        let fixture_app = app.clone();
        let (_, ref mut cx) = cx.add_window_view(move |window, cx| {
            let fixture = cx.new(|_| QuickCommandsFixture { app: fixture_app });
            nya_root(fixture, window, cx)
        });
        draw(cx);
        let button = cx
            .debug_bounds(selector)
            .expect("empty category should offer creation even with commands elsewhere");
        cx.simulate_click(button.center(), Modifiers::default());
        draw(cx);
        app.read_with(cx, |app, cx| {
            assert_eq!(
                app.commands
                    .editor_panel(cx)
                    .state
                    .draft
                    .category_id
                    .as_deref(),
                Some("docker")
            );
        });
    }
}

#[test]
fn quick_command_category_blank_menu_creates_a_root_category() {
    let root = TestTempDir::new("nyaterm-quick-command-category-blank");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, &root);
    app.update(&mut cx, |app, _| {
        app.commands.replace_quick_command_catalog(
            Vec::new(),
            vec![QuickCommandCategory {
                id: "docker".into(),
                name: "Docker".into(),
                parent_id: None,
                sort_order: 0,
            }],
        );
        app.commands.select_quick_category("docker".into());
    });
    let fixture_app = app.clone();
    let (_, ref mut cx) = cx.add_window_view(move |window, cx| {
        let fixture = cx.new(|_| QuickCommandsFixture { app: fixture_app });
        nya_root(fixture, window, cx)
    });
    draw(cx);
    let blank = cx.debug_bounds("quick-command-category-blank").unwrap();
    right_click(cx, blank.center());
    cx.simulate_keystrokes("down enter");
    draw(cx);
    app.read_with(cx, |app, cx| {
        let panel = app
            .commands
            .category_panel()
            .expect("blank sidebar should open category creation");
        assert_eq!(
            panel.read(cx).edit(),
            &nyaterm_core::models::quick_commands::category_edit::CategoryEdit::Create {
                parent_id: None
            }
        );
    });
}

fn category(id: &str, parent: Option<&str>, order: i32) -> QuickCommandCategory {
    QuickCommandCategory {
        id: id.into(),
        name: id.into(),
        parent_id: parent.map(str::to_string),
        sort_order: order,
    }
}

#[test]
fn quick_command_clear_all_requires_confirmation_and_preserves_macros_across_filters() {
    use nyaterm_core::terminal_macro::TerminalMacro;
    use nyaterm_store::StoreDomain;

    let root = TestTempDir::new("nyaterm-clear-quick-commands");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, &root);
    let document = TerminalMacro::new("macro".into(), "Example".into());
    let mut grouped = document.clone();
    grouped.category_id = Some("child".into());
    app.update(&mut cx, |app, _| {
        let mut first = command("first", "pwd");
        first.category_id = Some("child".into());
        app.commands.replace_quick_command_catalog(
            vec![first, command("second", "ls")],
            vec![
                category("parent", None, 0),
                category("child", Some("parent"), 0),
            ],
        );
        app.commands.select_quick_category("child".into());
        app.commands.expand_quick_sidebar_category("parent".into());
        app.commands.set_quick_search_draft("first".into());
        let config = app.commands.quick_command_config();
        app.store_blocking_client()
            .request_fn(StoreDomain::Commands, move |store| {
                store.save_quick_commands(config)?;
                store.upsert_terminal_macro(grouped, None)?;
                Ok(())
            })
            .unwrap();
    });
    let cx = &mut host(&mut cx, &app);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    for button in ["nya-dialog-cancel-button", "nya-dialog-action-button"] {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.open_clear_quick_commands_confirm(window, cx)
            });
        });
        draw(cx);
        draw(cx);
        let bounds = cx.debug_bounds(button).unwrap();
        cx.simulate_click(bounds.center(), Modifiers::default());
        draw(cx);
        if button == "nya-dialog-cancel-button" {
            app.read_with(cx, |app, _| {
                assert_eq!(app.commands.quick_commands().len(), 2);
                assert_eq!(app.commands.quick_search_draft(), "first");
            });
        }
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app.read_with(cx, |app, _| app.commands.can_clear_quick_commands()) {
        assert!(
            std::time::Instant::now() < deadline,
            "clear all did not complete"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
        draw(cx);
    }
    app.update(cx, |app, _| {
        assert!(app.commands.quick_commands().is_empty());
        assert!(app.commands.quick_command_categories().is_empty());
        assert!(app.commands.quick_sidebar_expanded_categories().is_empty());
        assert_eq!(app.commands.quick_selected_category(), "all");
        assert_eq!(app.commands.quick_search_draft(), "");
        let (catalog, macros) = app
            .store_blocking_client()
            .request_fn(StoreDomain::Commands, |store| {
                Ok((store.load_quick_commands()?, store.load_terminal_macros()?))
            })
            .unwrap();
        assert_eq!(catalog, nyaterm_core::QuickCommandsConfig::default());
        assert_eq!(macros.macros, vec![document]);
    });
}

struct QuickCommandVariableFixture {
    app: Entity<NyaTermApp>,
}

impl Render for QuickCommandVariableFixture {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (overlay, focus) = self.app.update(cx, |app, cx| {
            let open = app.commands.quick_variables_open(cx);
            let overlay = open.then(|| {
                crate::features::view_widgets::full_window_overlay_layer(
                    "quick-command-variable-test-layer",
                    app.quick_command_variable_prompt_overlay(cx)
                        .into_any_element(),
                )
            });
            (overlay, app.terminal.input_focus().clone())
        });
        div()
            .relative()
            .track_focus(&focus)
            .w(px(800.))
            .h(px(600.))
            .children(overlay)
    }
}

fn variable_prompt_state() -> nyaterm_commands_gpui::variables::QuickCommandVariablePromptState {
    nyaterm_commands_gpui::variables::QuickCommandVariablePromptState {
        command_id: "cmd".into(),
        label: "cmd".into(),
        command: "ssh {{host}}".into(),
        execute: true,
        send_to_all: false,
        segmented_send: None,
        variables: ["host", "user"]
            .into_iter()
            .map(|name| QuickCommandVariableDef {
                raw: format!("{{{{{name}}}}}"),
                name: name.into(),
                options: Vec::new(),
                value: String::new(),
            })
            .collect(),
    }
}

fn text_variable(name: &str, value: &str) -> QuickCommandVariableDef {
    QuickCommandVariableDef {
        raw: format!("{{{{{name}}}}}"),
        name: name.into(),
        options: Vec::new(),
        value: value.into(),
    }
}

fn select_variable(name: &str, options: &[&str]) -> QuickCommandVariableDef {
    QuickCommandVariableDef {
        raw: format!("{{{{{name}}}}}"),
        name: name.into(),
        options: options.iter().map(ToString::to_string).collect(),
        value: options.first().map(ToString::to_string).unwrap_or_default(),
    }
}

fn variable_prompt_with(
    variables: Vec<QuickCommandVariableDef>,
) -> nyaterm_commands_gpui::variables::QuickCommandVariablePromptState {
    nyaterm_commands_gpui::variables::QuickCommandVariablePromptState {
        command_id: "cmd".into(),
        label: "cmd".into(),
        command: "ssh {{host}}".into(),
        execute: true,
        send_to_all: false,
        segmented_send: None,
        variables,
    }
}

#[test]
fn quick_command_variable_field_keeps_focus_after_a_click() {
    let root = TestTempDir::new("nyaterm-quick-command-variable-focus");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, &root);
    app.update(&mut cx, |app, cx| {
        app.open_quick_variables(variable_prompt_state(), cx);
    });
    let fixture_app = app.clone();
    let (_, ref mut cx) = cx.add_window_view(move |window, cx| {
        cx.observe(&fixture_app, |_, _, cx| cx.notify()).detach();
        let fixture = cx.new(|_| QuickCommandVariableFixture { app: fixture_app });
        nya_root(fixture, window, cx)
    });
    draw(cx);
    let field = app.read_with(cx, |app, cx| {
        app.commands
            .quick_variable_panel()
            .unwrap()
            .read(cx)
            .field("quick-command.variable.0")
            .expect("variable field should be built")
    });
    let bounds = cx
        .debug_bounds("quick-command.variable.0")
        .expect("variable field should be rendered");
    cx.simulate_click(bounds.center(), Modifiers::default());
    draw(cx);
    cx.update(|window, cx| {
        assert!(
            field.read(cx).component_focus_handle(cx).is_focused(window),
            "the variable field lost focus right after being clicked"
        );
    });
    cx.simulate_click(point(px(40.), px(40.)), Modifiers::default());
    draw(cx);
    cx.update(|window, cx| {
        assert!(
            app.read(cx)
                .commands
                .quick_variable_panel()
                .unwrap()
                .read(cx)
                .focus()
                .is_focused(window),
            "clicking the backdrop should still focus the prompt for the keyboard"
        );
    });
    let observation =
        cx.update(|_, cx| cx.observe(&app, |_, _| panic!("variable typing notified workspace")));
    for (id, text) in [
        ("quick-command.variable.0", "server"),
        ("quick-command.variable.1", "deploy"),
        ("quick-command.variable.0", ".example"),
    ] {
        let bounds = cx.debug_bounds(id).expect("field bounds");
        cx.simulate_click(bounds.center(), Modifiers::default());
        cx.simulate_input(text);
        draw(cx);
        let input = app.read_with(cx, |app, cx| {
            app.commands
                .quick_variable_panel()
                .unwrap()
                .read(cx)
                .field(id)
                .unwrap()
        });
        cx.update(|window, cx| {
            assert!(input.read(cx).component_focus_handle(cx).is_focused(window))
        });
    }
    assert_eq!(
        field.read_with(cx, |input, cx| input.value(cx)).len(),
        "server.example".len()
    );
    let second = app.read_with(cx, |app, cx| {
        app.commands
            .quick_variable_panel()
            .unwrap()
            .read(cx)
            .field("quick-command.variable.1")
            .unwrap()
    });
    assert_eq!(second.read_with(cx, |input, cx| input.value(cx)), "deploy");
    drop(observation);
    let cancel = cx.debug_bounds("quick-command-variable-cancel").unwrap();
    cx.simulate_click(cancel.center(), Modifiers::default());
    draw(cx);
    cx.update(|window, cx| {
        assert!(!app.read(cx).commands.quick_variables_open(cx));
        assert!(app.read(cx).terminal.input_focus().is_focused(window));
    });
    for key in ["escape", "enter"] {
        app.update(cx, |app, cx| {
            app.open_quick_variables(variable_prompt_state(), cx)
        });
        draw(cx);
        let bounds = cx.debug_bounds("quick-command.variable.0").unwrap();
        cx.simulate_click(bounds.center(), Modifiers::default());
        cx.simulate_input("again");
        draw(cx);
        cx.simulate_keystrokes(key);
        draw(cx);
        cx.update(|window, cx| {
            assert!(!app.read(cx).commands.quick_variables_open(cx), "{key}");
            assert!(
                app.read(cx).terminal.input_focus().is_focused(window),
                "{key}"
            );
        });
    }
}

#[test]
fn quick_command_variable_prompt_focuses_the_first_text_field_once() {
    let root = TestTempDir::new("nyaterm-quick-command-variable-autofocus");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, &root);
    app.update(&mut cx, |app, cx| {
        app.open_quick_variables(variable_prompt_state(), cx);
    });
    let fixture_app = app.clone();
    let (_, ref mut cx) = cx.add_window_view(move |window, cx| {
        cx.observe(&fixture_app, |_, _, cx| cx.notify()).detach();
        let fixture = cx.new(|_| QuickCommandVariableFixture { app: fixture_app });
        nya_root(fixture, window, cx)
    });
    draw(cx);
    draw(cx);
    let first = app.read_with(cx, |app, cx| {
        app.commands
            .quick_variable_panel()
            .unwrap()
            .read(cx)
            .field("quick-command.variable.0")
            .expect("first variable field")
    });
    cx.update(|window, cx| {
        assert!(
            first.read(cx).component_focus_handle(cx).is_focused(window),
            "opening the prompt should focus its first text field"
        );
    });
    let second_bounds = cx.debug_bounds("quick-command.variable.1").unwrap();
    cx.simulate_click(second_bounds.center(), Modifiers::default());
    draw(cx);
    let second = app.read_with(cx, |app, cx| {
        app.commands
            .quick_variable_panel()
            .unwrap()
            .read(cx)
            .field("quick-command.variable.1")
            .expect("second variable field")
    });
    for _ in 0..3 {
        draw(cx);
    }
    cx.update(|window, cx| {
        assert!(
            second
                .read(cx)
                .component_focus_handle(cx)
                .is_focused(window),
            "focus should stay where the user put it"
        );
        assert!(
            !first.read(cx).component_focus_handle(cx).is_focused(window),
            "later renders must not grab focus back"
        );
    });
}

#[test]
fn quick_command_variable_prompt_skips_a_leading_select() {
    let root = TestTempDir::new("nyaterm-quick-command-variable-select");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, &root);
    app.update(&mut cx, |app, cx| {
        app.open_quick_variables(
            variable_prompt_with(vec![
                select_variable("mode", &["prod", "dev"]),
                text_variable("host", ""),
            ]),
            cx,
        );
    });
    let fixture_app = app.clone();
    let (_, ref mut cx) = cx.add_window_view(move |window, cx| {
        cx.observe(&fixture_app, |_, _, cx| cx.notify()).detach();
        let fixture = cx.new(|_| QuickCommandVariableFixture { app: fixture_app });
        nya_root(fixture, window, cx)
    });
    draw(cx);
    draw(cx);
    app.read_with(cx, |app, cx| {
        assert!(
            app.commands
                .quick_variable_panel()
                .unwrap()
                .read(cx)
                .field("quick-command.variable.0")
                .is_none(),
            "an option-backed parameter must not register a text field"
        );
    });
    let second = app.read_with(cx, |app, cx| {
        app.commands
            .quick_variable_panel()
            .unwrap()
            .read(cx)
            .field("quick-command.variable.1")
            .expect("first text field after the select")
    });
    cx.update(|window, cx| {
        assert!(
            second
                .read(cx)
                .component_focus_handle(cx)
                .is_focused(window),
            "the first text field after a select should take focus"
        );
    });
}

#[test]
fn quick_command_variable_autofocus_keeps_the_prefilled_value() {
    let root = TestTempDir::new("nyaterm-quick-command-variable-prefill");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, &root);
    app.update(&mut cx, |app, cx| {
        app.open_quick_variables(
            variable_prompt_with(vec![
                text_variable("host", "server"),
                text_variable("user", ""),
            ]),
            cx,
        );
    });
    let fixture_app = app.clone();
    let (_, ref mut cx) = cx.add_window_view(move |window, cx| {
        cx.observe(&fixture_app, |_, _, cx| cx.notify()).detach();
        let fixture = cx.new(|_| QuickCommandVariableFixture { app: fixture_app });
        nya_root(fixture, window, cx)
    });
    draw(cx);
    draw(cx);
    cx.simulate_input("X");
    draw(cx);
    let first = app.read_with(cx, |app, cx| {
        app.commands
            .quick_variable_panel()
            .unwrap()
            .read(cx)
            .field("quick-command.variable.0")
            .expect("first variable field")
    });
    assert_eq!(first.read_with(cx, |input, cx| input.value(cx)), "serverX");
}

fn host(cx: &mut TestAppContext, app: &Entity<NyaTermApp>) -> VisualTestContext {
    let fixture_app = app.clone();
    let (_, mut cx) = cx.add_window_view(move |window, cx| {
        cx.observe(&fixture_app, |_, _, cx| cx.notify()).detach();
        let fixture = cx.new(|_| QuickCommandsFixture { app: fixture_app });
        nya_root(fixture, window, cx)
    });
    draw(&mut cx);
    cx
}

fn drag(
    cx: &mut VisualTestContext,
    source: gpui::Point<gpui::Pixels>,
    target: gpui::Point<gpui::Pixels>,
) {
    cx.simulate_mouse_down(source, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(
        source + point(px(8.), px(0.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    cx.simulate_mouse_move(target, MouseButton::Left, Modifiers::none());
    draw(cx);
}

#[test]
fn category_drag_tracks_only_the_hovered_row_and_shows_before_after_inside() {
    use crate::features::commands::QuickCommandDropPosition;
    for (fraction, position, expected_parent) in [
        (0.1, QuickCommandDropPosition::Before, None),
        (0.9, QuickCommandDropPosition::After, None),
        (0.5, QuickCommandDropPosition::Inside, Some("peer")),
    ] {
        let root = TestTempDir::new("nyaterm-category-drag");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx, &root);
        app.update(&mut cx, |app, _| {
            app.commands.replace_quick_command_catalog(
                vec![command("cmd", "pwd")],
                vec![
                    category("root", None, 0),
                    category("child", Some("root"), 0),
                    category("peer", None, 1),
                    category("last", None, 2),
                ],
            )
        });
        let cx = &mut host(&mut cx, &app);
        let source = cx
            .debug_bounds("quick-command-category-child")
            .unwrap()
            .center();
        let bounds = cx.debug_bounds("quick-command-category-peer").unwrap();
        let target = point(source.x, bounds.top() + bounds.size.height * fraction);
        drag(cx, source, target);
        app.read_with(cx, |app, _| {
            let target = app.commands.quick_drop_target().unwrap();
            assert_eq!(target.id, "peer");
            assert_eq!(target.position, position);
        });
        if position != QuickCommandDropPosition::Inside {
            assert!(
                cx.debug_bounds("quick-command-category-insertion-peer")
                    .is_some()
            );
            assert!(
                cx.debug_bounds("quick-command-category-insertion-last")
                    .is_none()
            );
        }
        cx.simulate_mouse_up(target, MouseButton::Left, Modifiers::none());
        draw(cx);
        app.read_with(cx, |app, _| {
            let child = app
                .commands
                .quick_command_categories()
                .iter()
                .find(|item| item.id == "child")
                .unwrap();
            assert_eq!(child.parent_id.as_deref(), expected_parent);
            assert_eq!(
                child.sort_order,
                match position {
                    QuickCommandDropPosition::Before => 1,
                    QuickCommandDropPosition::After => 2,
                    QuickCommandDropPosition::Inside => 0,
                }
            );
            assert!(app.commands.quick_drop_target().is_none());
        });
    }
}

#[test]
fn category_drag_to_all_moves_to_root_and_keeps_children() {
    let root = TestTempDir::new("nyaterm-category-root-drag");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, &root);
    app.update(&mut cx, |app, _| {
        app.commands.replace_quick_command_catalog(
            Vec::new(),
            vec![
                category("root", None, 0),
                category("child", Some("root"), 0),
                category("leaf", Some("child"), 0),
            ],
        )
    });
    let cx = &mut host(&mut cx, &app);
    let source = cx
        .debug_bounds("quick-command-category-child")
        .unwrap()
        .center();
    let target = cx
        .debug_bounds("quick-command-category-all")
        .unwrap()
        .center();
    drag(cx, source, target);
    app.read_with(cx, |app, _| {
        assert_eq!(app.commands.quick_drop_target().unwrap().id, "all")
    });
    assert!(
        cx.debug_bounds("quick-command-category-drop-hint")
            .is_some()
    );
    cx.simulate_mouse_up(target, MouseButton::Left, Modifiers::none());
    draw(cx);
    app.read_with(cx, |app, _| {
        let categories = app.commands.quick_command_categories();
        assert!(app.commands.quick_drop_target().is_none());
        assert_eq!(
            categories
                .iter()
                .find(|item| item.id == "child")
                .unwrap()
                .parent_id,
            None
        );
        assert_eq!(
            categories
                .iter()
                .find(|item| item.id == "leaf")
                .unwrap()
                .parent_id
                .as_deref(),
            Some("child")
        );
    });
    assert!(
        cx.debug_bounds("quick-command-category-drop-hint")
            .is_none()
    );
    let stored = app.update(cx, |app, _| {
        app.store_blocking_client()
            .request_fn(nyaterm_store::StoreDomain::Commands, |store| {
                store.load_quick_commands()
            })
            .unwrap()
    });
    assert_eq!(
        stored
            .categories
            .iter()
            .find(|item| item.id == "child")
            .unwrap()
            .parent_id,
        None
    );
}

#[test]
fn category_drag_rejects_descendants_and_clears_marks_on_leave_and_cancel() {
    let root = TestTempDir::new("nyaterm-category-drag-cancel");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, &root);
    app.update(&mut cx, |app, _| {
        app.commands.replace_quick_command_catalog(
            Vec::new(),
            vec![
                category("root", None, 0),
                category("child", Some("root"), 0),
                category("peer", None, 1),
            ],
        )
    });
    let cx = &mut host(&mut cx, &app);
    let source = cx
        .debug_bounds("quick-command-category-root")
        .unwrap()
        .center();
    let invalid = cx
        .debug_bounds("quick-command-category-child")
        .unwrap()
        .center();
    drag(cx, source, invalid);
    app.read_with(cx, |app, _| {
        assert!(app.commands.quick_drop_target().is_none())
    });
    let target = cx
        .debug_bounds("quick-command-category-peer")
        .unwrap()
        .center();
    cx.simulate_mouse_move(target, MouseButton::Left, Modifiers::none());
    draw(cx);
    app.read_with(cx, |app, _| {
        assert!(app.commands.quick_drop_target().is_some())
    });
    cx.simulate_mouse_move(
        point(px(790.), px(490.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    draw(cx);
    app.read_with(cx, |app, _| {
        assert!(app.commands.quick_drop_target().is_none())
    });
    cx.simulate_mouse_move(target, MouseButton::Left, Modifiers::none());
    cx.update(|window, cx| {
        assert!(cx.stop_active_drag(window));
    });
    cx.advance_clock(std::time::Duration::from_millis(32));
    draw(cx);
    app.read_with(cx, |app, _| {
        assert!(app.commands.quick_drop_target().is_none())
    });
}

#[test]
fn quick_command_external_release_escape_and_capture_loss_preserve_order() {
    for cancellation in [None, Some(false), Some(true)] {
        let root = TestTempDir::new("nyaterm-command-external-cancel");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx, &root);
        app.update(&mut cx, |app, _| {
            app.commands.replace_quick_command_catalog(
                vec![command("first", "pwd"), command("second", "ls")],
                Vec::new(),
            );
            app.commands.set_quick_view_mode(QuickCommandViewMode::List);
        });
        let cx = &mut host(&mut cx, &app);
        let source = cx.debug_bounds("quick-command-row-first").unwrap().center();
        let target = cx
            .debug_bounds("quick-command-row-second")
            .unwrap()
            .center();
        drag(cx, source, target);
        app.read_with(cx, |app, _| {
            assert!(app.commands.quick_drop_target().is_some())
        });
        match cancellation {
            None => {
                let outside = point(px(-30.), px(-30.));
                cx.simulate_mouse_move(outside, MouseButton::Left, Modifiers::none());
                cx.simulate_mouse_up(outside, MouseButton::Left, Modifiers::none());
                cx.advance_clock(std::time::Duration::from_millis(32));
            }
            Some(false) => {
                cx.update(|window, cx| {
                    let focus = app.read(cx).terminal.input_focus().clone();
                    window.focus(&focus, cx);
                });
                cx.simulate_keystrokes("escape");
                cx.read(|cx| assert!(!cx.has_active_drag()));
                app.read_with(cx, |app, _| {
                    assert!(app.commands.quick_drop_target().is_none())
                });
                cx.simulate_mouse_up(target, MouseButton::Left, Modifiers::none());
            }
            Some(true) => {
                cx.update(|window, cx| {
                    window.dispatch_event(
                        gpui::PointerCancelEvent {
                            reason: gpui::PointerCancelReason::CaptureLost,
                        }
                        .to_platform_input(),
                        cx,
                    );
                });
                app.read_with(cx, |app, _| {
                    assert!(app.commands.quick_drop_target().is_none())
                });
                cx.simulate_mouse_up(target, MouseButton::Left, Modifiers::none());
            }
        }
        draw(cx);
        app.read_with(cx, |app, _| {
            assert!(app.commands.quick_drop_target().is_none());
            assert_eq!(
                app.commands
                    .quick_commands()
                    .iter()
                    .map(|command| command.id.as_str())
                    .collect::<Vec<_>>(),
                ["first", "second"]
            );
        });
    }
}

#[test]
fn category_rename_resets_cached_input_and_retires_it_on_cancel_and_confirm() {
    let root = TestTempDir::new("nyaterm-category-rename");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, &root);
    app.update(&mut cx, |app, _| {
        app.commands.replace_quick_command_catalog(
            Vec::new(),
            vec![category("first", None, 0), category("second", None, 1)],
        );
        let config = app.commands.quick_command_config();
        app.store_blocking_client()
            .request_fn(nyaterm_store::StoreDomain::Commands, move |store| {
                store.save_quick_commands(config)
            })
            .unwrap();
    });
    let cx = &mut host(&mut cx, &app);
    let open = |id: &str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.open_rename_quick_command_category(id.into(), window, cx)
            })
        });
        draw(cx);
        let panel = app.read_with(cx, |app, _| {
            app.commands.category_panel().expect("mounted category")
        });
        let input = panel.read_with(cx, |panel, _| panel.field().unwrap());
        assert_eq!(input.read_with(cx, |input, cx| input.value(cx)), id);
        (panel, input)
    };
    let (first, input) = open("first", cx);
    input.update(cx, |field, cx| field.set_content_silent("stale", cx));
    // A replacement retires the previous form even if its dialog is still mounted.
    let (second, second_input) = open("second", cx);
    assert_ne!(input, second_input);
    first.read_with(cx, |panel, _| assert!(panel.field().is_none()));
    assert!(input.read_with(cx, |input, cx| input.value(cx).is_empty()));
    app.update(cx, |app, cx| {
        assert!(app.submit_category_edit(&first, cx));
        assert_eq!(app.commands.category_panel().as_ref(), Some(&second));
    });
    let cancel = cx.debug_bounds("nya-dialog-cancel-button").unwrap();
    cx.simulate_click(cancel.center(), Modifiers::default());
    draw(cx);
    second.read_with(cx, |panel, _| assert!(panel.field().is_none()));
    app.read_with(cx, |app, _| {
        assert!(app.commands.category_panel().is_none())
    });

    let (panel, fresh) = open("first", cx);
    assert_ne!(fresh.entity_id(), input.entity_id());
    assert_ne!(fresh.entity_id(), second_input.entity_id());
    let observation =
        cx.update(|_, cx| cx.observe(&app, |_, _| panic!("category typing notified workspace")));
    for invalid in ["", " SECOND "] {
        fresh.update(cx, |field, cx| {
            field.set_content_silent(invalid, cx);
            cx.emit(nyaterm_ui::NyaInputEvent::Changed(invalid.into()));
        });
        draw(cx);
        assert_eq!(fresh.read_with(cx, |field, cx| field.value(cx)), invalid);
        app.update(cx, |app, cx| assert!(!app.submit_category_edit(&panel, cx)));
        panel.read_with(cx, |panel, _| {
            assert!(panel.error().is_some());
            assert_eq!(panel.field().unwrap().entity_id(), fresh.entity_id());
        });
    }
    fresh.update(cx, |field, cx| {
        field.set_content_silent("renamed", cx);
        cx.emit(nyaterm_ui::NyaInputEvent::Changed("renamed".into()));
    });
    draw(cx);
    assert_eq!(fresh.read_with(cx, |field, cx| field.value(cx)), "renamed");
    panel.read_with(cx, |panel, _| assert_eq!(panel.error(), None));
    drop(observation);
    app.update(cx, |app, cx| {
        assert!(app.submit_category_edit(&panel, cx));
        assert!(app.commands.category_panel().is_none());
    });
    panel.read_with(cx, |panel, _| assert!(panel.field().is_none()));
    let (replacement, next) = open("second", cx);
    assert_ne!(fresh.entity_id(), next.entity_id());
    let saved = app.update(cx, |app, _| {
        app.store_blocking_client()
            .request_fn(nyaterm_store::StoreDomain::Commands, |store| {
                store.load_quick_commands()
            })
            .unwrap()
    });
    assert_eq!(
        saved
            .categories
            .iter()
            .find(|c| c.id == "first")
            .unwrap()
            .name,
        "renamed"
    );
    draw(cx);
    app.read_with(cx, |app, cx| {
        assert_eq!(app.commands.category_panel().as_ref(), Some(&replacement));
        assert_eq!(
            replacement.read(cx).edit(),
            &nyaterm_core::models::quick_commands::category_edit::CategoryEdit::Rename {
                id: "second".into()
            }
        );
        assert_eq!(next.read(cx).value(cx), "second");
    });
}

#[test]
fn category_creation_commits_once_and_leaves_a_later_draft_untouched() {
    let root = TestTempDir::new("nyaterm-category-create");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, &root);
    let cx = &mut host(&mut cx, &app);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_new_quick_command_category(None, window, cx);
        })
    });
    draw(cx);
    let first = app.read_with(cx, |app, _| app.commands.category_panel().unwrap());
    let name = first.read_with(cx, |panel, _| panel.field().unwrap());
    name.update(cx, |field, cx| field.set_content_silent("Created", cx));
    draw(cx);
    assert_eq!(name.read_with(cx, |field, cx| field.value(cx)), "Created");
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            assert!(app.submit_category_edit(&first, cx));
            assert!(app.submit_category_edit(&first, cx));
            app.open_new_quick_command_category(None, window, cx);
        })
    });
    let current = app.read_with(cx, |app, _| app.commands.category_panel().unwrap());
    let input = current.read_with(cx, |panel, _| panel.field().unwrap());
    assert_ne!(input, name);
    input.update(cx, |input, cx| input.set_content_silent("Later", cx));
    let saved = app.update(cx, |app, _| {
        app.store_blocking_client()
            .request_fn(nyaterm_store::StoreDomain::Commands, |store| {
                store.load_quick_commands()
            })
            .unwrap()
    });
    assert_eq!(
        saved
            .categories
            .iter()
            .filter(|item| item.name == "Created")
            .count(),
        1
    );
    draw(cx);
    app.read_with(cx, |app, cx| {
        assert_eq!(app.commands.category_panel().as_ref(), Some(&current));
        assert_eq!(input.read(cx).value(cx), "Later");
        assert_eq!(current.read(cx).error(), None);
    });
}

#[test]
fn category_menu_outdents_one_level_at_a_time_and_persists() {
    let root = TestTempDir::new("nyaterm-category-menu-outdent");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, &root);
    app.update(&mut cx, |app, _| {
        app.commands.replace_quick_command_catalog(
            Vec::new(),
            vec![
                category("a", None, 0),
                category("b", Some("a"), 0),
                category("c", Some("b"), 0),
                category("leaf", Some("c"), 0),
            ],
        )
    });
    let cx = &mut host(&mut cx, &app);
    for (keys, parent) in [
        ("down down down enter", Some("a")),
        ("down down down down enter", None),
    ] {
        let row = cx.debug_bounds("quick-command-category-c").unwrap();
        right_click(cx, row.center());
        cx.simulate_keystrokes(keys);
        draw(cx);
        app.read_with(cx, |app, _| {
            let categories = app.commands.quick_command_categories();
            assert_eq!(
                categories
                    .iter()
                    .find(|item| item.id == "c")
                    .unwrap()
                    .parent_id
                    .as_deref(),
                parent
            );
            assert_eq!(
                categories
                    .iter()
                    .find(|item| item.id == "leaf")
                    .unwrap()
                    .parent_id
                    .as_deref(),
                Some("c")
            );
        });
    }
    let stored = app.update(cx, |app, _| {
        app.store_blocking_client()
            .request_fn(nyaterm_store::StoreDomain::Commands, |store| {
                store.load_quick_commands()
            })
            .unwrap()
    });
    assert_eq!(
        stored
            .categories
            .iter()
            .find(|item| item.id == "c")
            .unwrap()
            .parent_id,
        None
    );
}

#[test]
fn command_drop_near_category_edges_always_means_inside() {
    use crate::features::commands::QuickCommandDropPosition;
    for fraction in [0.1, 0.9] {
        let root = TestTempDir::new("nyaterm-command-category-drag");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx, &root);
        app.update(&mut cx, |app, _| {
            app.commands.replace_quick_command_catalog(
                vec![command("cmd", "pwd")],
                vec![category("root", None, 0), category("peer", None, 1)],
            )
        });
        let cx = &mut host(&mut cx, &app);
        let source = cx.debug_bounds("quick-command-row-cmd").unwrap().center();
        let bounds = cx.debug_bounds("quick-command-category-root").unwrap();
        let target = point(
            bounds.center().x,
            bounds.top() + bounds.size.height * fraction,
        );
        drag(cx, source, target);
        app.read_with(cx, |app, _| {
            let drop = app.commands.quick_drop_target().unwrap();
            assert_eq!(drop.id, "root");
            assert_eq!(drop.position, QuickCommandDropPosition::Inside);
        });
        cx.simulate_mouse_up(target, MouseButton::Left, Modifiers::none());
        draw(cx);
        app.read_with(cx, |app, _| {
            assert_eq!(
                app.commands.quick_commands()[0].category_id.as_deref(),
                Some("root")
            )
        });
    }
}

#[test]
fn category_after_marker_follows_the_whole_subtree_and_root_target_stays_visible() {
    let root = TestTempDir::new("nyaterm-category-tree-indicator");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, &root);
    app.update(&mut cx, |app, _| {
        let mut categories = vec![
            category("root", None, 0),
            category("child", Some("root"), 0),
            category("peer", None, 1),
        ];
        categories.extend((2..24).map(|index| category(&format!("extra-{index}"), None, index)));
        app.commands
            .replace_quick_command_catalog(Vec::new(), categories);
    });
    let cx = &mut host(&mut cx, &app);
    let all = cx.debug_bounds("quick-command-category-all").unwrap();
    assert!(
        all.top() > px(0.) && all.bottom() <= px(500.),
        "root target must stay in the visible viewport"
    );
    let source = cx
        .debug_bounds("quick-command-category-peer")
        .unwrap()
        .center();
    let row = cx.debug_bounds("quick-command-category-root").unwrap();
    let target = point(row.center().x, row.bottom() - px(2.));
    drag(cx, source, target);
    let line = cx
        .debug_bounds("quick-command-category-insertion-child")
        .unwrap();
    let child = cx.debug_bounds("quick-command-category-child").unwrap();
    assert_eq!(line.bottom(), child.bottom());
    assert!(
        cx.debug_bounds("quick-command-category-insertion-root")
            .is_none()
    );
    // "All" remains pinned when the tree is scrolled during a drag.
    cx.simulate_event(gpui::ScrollEvent {
        position: child.center(),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-200.))),
        ..Default::default()
    });
    draw(cx);
    assert_eq!(cx.debug_bounds("quick-command-category-all").unwrap(), all);
    assert!(
        cx.debug_bounds("quick-command-category-root")
            .unwrap()
            .top()
            < row.top()
    );
    let target = all.center();
    cx.simulate_mouse_move(target, MouseButton::Left, Modifiers::none());
    draw(cx);
    app.read_with(cx, |app, _| {
        assert_eq!(app.commands.quick_drop_target().unwrap().id, "all")
    });
    cx.simulate_mouse_up(target, MouseButton::Left, Modifiers::none());
    draw(cx);
}

#[test]
fn all_category_drop_target_clears_on_leave_and_cancel() {
    let root = TestTempDir::new("nyaterm-category-all-cancel");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, &root);
    app.update(&mut cx, |app, _| {
        app.commands.replace_quick_command_catalog(
            Vec::new(),
            vec![
                category("root", None, 0),
                category("child", Some("root"), 0),
            ],
        );
    });
    let cx = &mut host(&mut cx, &app);
    let source = cx
        .debug_bounds("quick-command-category-child")
        .unwrap()
        .center();
    let target = cx
        .debug_bounds("quick-command-category-all")
        .unwrap()
        .center();
    drag(cx, source, target);
    cx.simulate_mouse_move(
        point(px(790.), px(490.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    draw(cx);
    app.read_with(cx, |app, _| {
        assert!(app.commands.quick_drop_target().is_none())
    });
    assert!(
        cx.debug_bounds("quick-command-category-drop-hint")
            .is_none()
    );
    cx.simulate_mouse_move(target, MouseButton::Left, Modifiers::none());
    draw(cx);
    app.read_with(cx, |app, _| {
        assert_eq!(app.commands.quick_drop_target().unwrap().id, "all")
    });
    cx.update(|window, cx| assert!(cx.stop_active_drag(window)));
    cx.advance_clock(std::time::Duration::from_millis(32));
    draw(cx);
    app.read_with(cx, |app, _| {
        assert!(app.commands.quick_drop_target().is_none());
        assert_eq!(
            app.commands.quick_command_categories()[1]
                .parent_id
                .as_deref(),
            Some("root")
        );
    });
    assert!(
        cx.debug_bounds("quick-command-category-drop-hint")
            .is_none()
    );
}

#[test]
fn command_drag_to_all_keeps_category_but_uncategorized_removes_it() {
    let root = TestTempDir::new("nyaterm-command-all-drag");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, &root);
    app.update(&mut cx, |app, _| {
        let mut cmd = command("cmd", "pwd");
        cmd.category_id = Some("root".into());
        app.commands
            .replace_quick_command_catalog(vec![cmd], vec![category("root", None, 0)]);
    });
    let cx = &mut host(&mut cx, &app);
    for (selector, expected_category) in [
        ("quick-command-category-all", Some("root")),
        ("quick-command-category-uncategorized", None),
    ] {
        let source = cx.debug_bounds("quick-command-row-cmd").unwrap().center();
        let target = cx.debug_bounds(selector).unwrap().center();
        drag(cx, source, target);
        app.read_with(cx, |app, _| {
            assert!(app.commands.quick_drop_target().is_none())
        });
        assert!(
            cx.debug_bounds("quick-command-category-drop-hint")
                .is_none()
        );
        cx.simulate_mouse_up(target, MouseButton::Left, Modifiers::none());
        draw(cx);
        app.read_with(cx, |app, _| {
            assert_eq!(
                app.commands.quick_commands()[0].category_id.as_deref(),
                expected_category
            );
        });
    }
}

struct QuickCommandHoverFixture {
    app: Entity<NyaTermApp>,
    lower_events: std::rc::Rc<std::cell::Cell<usize>>,
}

impl Render for QuickCommandHoverFixture {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let items = self.app.update(cx, |app, cx| {
            app.quick_command_items(
                &app.commands
                    .quick_commands_snapshot()
                    .iter()
                    .collect::<Vec<_>>(),
                app.theme_palette(),
                &std::rc::Rc::new(std::cell::RefCell::new(None)),
                cx,
            )
        });
        let down = self.lower_events.clone();
        let click = self.lower_events.clone();
        let scroll = self.lower_events.clone();
        div()
            .size_full()
            .relative()
            .child(
                div()
                    .id("lower-layer")
                    .absolute()
                    .inset_0()
                    .on_any_mouse_down(move |_, _, _| down.set(down.get() + 1))
                    .on_click(move |_, _, _| click.set(click.get() + 1))
                    .on_scroll(move |_, _, _| scroll.set(scroll.get() + 1)),
            )
            .child(
                div()
                    .absolute()
                    .top(px(300.))
                    .left(px(200.))
                    .children(items),
            )
    }
}

#[test]
fn tile_preview_copies_verbatim_and_blocks_pointer_input_to_lower_layers() {
    let root = TestTempDir::new("nyaterm-quick-command-hover");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, &root);
    let text = "  printf 'hello'\npwd\n";
    app.update(&mut cx, |app, _| {
        app.commands
            .replace_quick_command_catalog(vec![command("preview", text)], Vec::new());
        app.commands.set_quick_view_mode(QuickCommandViewMode::Tile);
    });
    let lower_events = std::rc::Rc::new(std::cell::Cell::new(0));
    let events = lower_events.clone();
    let (_, ref mut cx) = cx.add_window_view(move |window, cx| {
        cx.observe(&app, |_, _, cx| cx.notify()).detach();
        let fixture = cx.new(|_| QuickCommandHoverFixture {
            app,
            lower_events: events,
        });
        nya_root(fixture, window, cx)
    });
    cx.update(|window, _| window.activate_window());
    draw(cx);
    let trigger = cx.debug_bounds("quick-command-row-preview").unwrap();
    cx.simulate_mouse_move(trigger.center(), None, Modifiers::default());
    cx.advance_clock(std::time::Duration::from_millis(750));
    draw(cx);
    let surface = cx.debug_bounds("quick-command-hover-surface").unwrap();
    let copy = cx.debug_bounds("quick-command-tile-copy").unwrap();
    cx.simulate_mouse_move(copy.center(), None, Modifiers::default());
    cx.advance_clock(std::time::Duration::from_millis(500));
    draw(cx);
    assert!(
        cx.debug_bounds("quick-command-hover-surface").is_some(),
        "entering the card must cancel the delayed close"
    );
    cx.simulate_click(copy.center(), Modifiers::default());
    draw(cx);
    cx.update(|_, cx| {
        assert_eq!(
            cx.read_clipboard(gpui::ClipboardKind::Standard)
                .and_then(|item| item.text())
                .as_deref(),
            Some(text)
        )
    });
    cx.simulate_click(surface.origin + point(px(8.), px(8.)), Modifiers::default());
    cx.simulate_event(gpui::ScrollEvent {
        position: surface.center(),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-48.))),
        ..Default::default()
    });
    draw(cx);
    assert_eq!(lower_events.get(), 0);
    assert!(cx.debug_bounds("quick-command-hover-surface").is_some());
    // Right-click dismisses; a fresh physical hover must reopen a usable card.
    cx.simulate_mouse_down(trigger.center(), MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(trigger.center(), MouseButton::Right, Modifiers::default());
    draw(cx);
    assert!(cx.debug_bounds("quick-command-hover-surface").is_none());
    cx.simulate_mouse_move(point(px(700.), px(450.)), None, Modifiers::default());
    cx.simulate_mouse_move(trigger.center(), None, Modifiers::default());
    cx.advance_clock(std::time::Duration::from_millis(750));
    draw(cx);
    assert!(cx.debug_bounds("quick-command-tile-copy").is_some());
}
