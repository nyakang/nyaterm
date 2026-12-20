use super::app;
use crate::features::NyaTermApp;
use gpui::AppContext as _;
use gpui::TestAppContext;

#[test]
fn command_output_highlighting_draft_cancel_and_apply_preserve_committed_preferences() {
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    let load = |cx: &mut TestAppContext| {
        app.update(cx, |app, _| {
            app.store_blocking_client()
                .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                    store.load_app_settings_summary()
                })
                .unwrap()
                .ui_highlight_line_roles
        })
    };
    app.update(&mut cx, |app, cx| {
        let mut keywords = app.settings.keyword_config().clone();
        keywords.enabled = true;
        let keywords = app
            .store_blocking_client()
            .request_fn(nyaterm_store::StoreDomain::Settings, move |store| {
                store.save_keyword_highlights(&keywords)
            })
            .unwrap();
        app.settings.replace_keyword_config(keywords);
        assert!(app.settings.summary().ui_highlight_line_roles);
        app.begin_settings_draft(cx);
        app.toggle_line_role_highlights(cx);
        assert!(!app.settings.summary().ui_highlight_line_roles);
        assert!(app.settings_draft_dirty());
        app.cancel_settings(cx);
        assert!(app.settings.summary().ui_highlight_line_roles);
    });
    assert!(load(&mut cx));
    for enabled in [false, true, false] {
        app.update(&mut cx, |app, cx| {
            app.begin_settings_draft(cx);
            app.toggle_line_role_highlights(cx);
            assert_eq!(app.settings.summary().ui_highlight_line_roles, enabled);
            assert!(app.settings_draft_dirty());
        });
        assert_eq!(load(&mut cx), !enabled);
        app.update(&mut cx, |app, cx| app.apply_settings_draft(false, cx));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            cx.run_until_parked();
            if app.read_with(&cx, |app, _| !app.settings_draft_dirty()) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "command-output highlighting save did not finish"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(load(&mut cx), enabled);
        app.update(&mut cx, |app, _| {
            assert_eq!(app.settings.summary().ui_highlight_line_roles, enabled);
            assert!(!app.settings_draft_dirty());
        });
    }
}

#[test]
fn terminal_display_draft_cancel_and_save_preserve_committed_preferences() {
    use nyaterm_core::models::settings::TerminalWrapMode;
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    let original_format = app.read_with(&cx, |app, _| {
        app.settings.summary().terminal_timestamp_format.clone()
    });
    app.update(&mut cx, |app, cx| {
        app.begin_settings_draft(cx);
        app.set_terminal_wrap_mode(TerminalWrapMode::None, cx);
        app.toggle_terminal_wrap_markers(cx);
        assert!(!app.settings.summary().terminal_show_timestamps);
        app.apply_terminal_timestamp_format("[HH:mm:ss.SSS]".into(), cx);
        assert!(app.settings_draft_dirty());
        app.cancel_settings(cx);
        assert_eq!(
            app.settings.summary().terminal_wrap_mode,
            TerminalWrapMode::Character
        );
        assert!(!app.settings.summary().terminal_show_wrap_markers);
        assert_eq!(
            app.settings.summary().terminal_timestamp_format,
            original_format
        );
        app.begin_settings_draft(cx);
        app.set_terminal_wrap_mode(TerminalWrapMode::None, cx);
        app.toggle_terminal_wrap_markers(cx);
        app.apply_terminal_timestamp_format("[HH:mm:ss.SSS]".into(), cx);
    });
    let before_save = app.update(&mut cx, |app, _| {
        app.store_blocking_client()
            .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                store.load_app_settings_summary()
            })
            .unwrap()
    });
    assert_eq!(before_save.terminal_wrap_mode, TerminalWrapMode::Character);
    assert!(!before_save.terminal_show_wrap_markers);
    assert_eq!(before_save.terminal_timestamp_format, original_format);
    app.update(&mut cx, |app, cx| app.apply_settings_draft(false, cx));
    cx.run_until_parked();
    let saved = app.update(&mut cx, |app, _| {
        app.store_blocking_client()
            .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                store.load_app_settings_summary()
            })
            .unwrap()
    });
    assert_eq!(saved.terminal_wrap_mode, TerminalWrapMode::None);
    assert!(saved.terminal_show_wrap_markers);
    assert!(!saved.terminal_show_timestamps);
    assert_eq!(saved.terminal_timestamp_format, "[HH:mm:ss.SSS]");
    app.update(&mut cx, |app, cx| {
        app.toggle_terminal_timestamps(cx);
        assert!(app.settings.summary().terminal_show_timestamps);
        assert_eq!(
            app.settings.summary().terminal_timestamp_format,
            "[HH:mm:ss.SSS]"
        );
    });
}

#[test]
fn terminal_bell_draft_cancel_and_apply_preserve_committed_preferences() {
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    app.update(&mut cx, |app, cx| {
        app.begin_settings_draft(cx);
        app.toggle_terminal_bell(cx);
        app.toggle_terminal_tab_bell(cx);
        app.toggle_terminal_tab_activity(cx);
        app.toggle_terminal_taskbar_flash(cx);
        assert!(!app.settings.summary().terminal_bell_enabled);
        assert!(app.settings_draft_dirty());
        app.cancel_settings(cx);
        assert!(app.settings.summary().terminal_bell_enabled);
        assert!(app.settings.summary().terminal_tab_bell_enabled);
        assert!(!app.settings.summary().terminal_tab_activity_enabled);
        assert!(app.settings.summary().terminal_taskbar_flash_enabled);
        app.begin_settings_draft(cx);
        app.toggle_terminal_bell(cx);
        app.toggle_terminal_tab_bell(cx);
        app.toggle_terminal_tab_activity(cx);
        app.toggle_terminal_taskbar_flash(cx);
    });
    let load = |cx: &mut TestAppContext| {
        app.update(cx, |app, _| {
            app.store_blocking_client()
                .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                    store.load_app_settings_summary()
                })
                .unwrap()
        })
    };
    assert!(load(&mut cx).terminal_bell_enabled);
    app.update(&mut cx, |app, cx| app.apply_settings_draft(false, cx));
    cx.run_until_parked();
    let saved = load(&mut cx);
    assert!(!saved.terminal_bell_enabled);
    assert!(!saved.terminal_tab_bell_enabled);
    assert!(saved.terminal_tab_activity_enabled);
    assert!(!saved.terminal_taskbar_flash_enabled);
}

#[test]
fn row_stripes_draft_cancel_and_apply_preserve_committed_preferences() {
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    app.update(&mut cx, |app, cx| {
        app.begin_settings_draft(cx);
        app.toggle_terminal_zebra_stripes_by_row(cx);
        app.toggle_terminal_zebra_stripes(cx);
        assert!(app.settings.summary().terminal_zebra_stripes_by_row);
        assert!(!app.settings.summary().terminal_zebra_stripes_enabled);
        assert!(app.settings_draft_dirty());
        app.cancel_settings(cx);
        assert!(!app.settings.summary().terminal_zebra_stripes_by_row);
        assert!(app.settings.summary().terminal_zebra_stripes_enabled);
        app.begin_settings_draft(cx);
        app.toggle_terminal_zebra_stripes_by_row(cx);
    });
    let load = |cx: &mut TestAppContext| {
        app.update(cx, |app, _| {
            app.store_blocking_client()
                .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                    store.load_app_settings_summary()
                })
                .unwrap()
        })
    };
    assert!(!load(&mut cx).terminal_zebra_stripes_by_row);
    app.update(&mut cx, |app, cx| app.apply_settings_draft(false, cx));
    cx.run_until_parked();
    assert!(load(&mut cx).terminal_zebra_stripes_by_row);
}

#[test]
fn scrollback_number_input_retains_business_bounds_and_draft_rollback() {
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    let (input, original) = app.update(&mut cx, |app, cx| {
        let original = app.settings.summary().terminal_scrollback_lines;
        app.begin_settings_draft(cx);
        app.ensure_settings_tab_inputs(crate::models::SettingsTab::TerminalGeneral, cx);
        (
            app.number_input_fields_snapshot()["settings.number.terminal-scrollback-lines"].clone(),
            original,
        )
    });
    for (text, expected) in [
        ("100000", 100_000),
        ("999999", 999_999),
        ("1", 100),
        ("inf", 0),
        ("0", 100),
        ("∞", 0),
    ] {
        input.update(&mut cx, |_, cx| {
            cx.emit(nyaterm_ui::NyaNumberInputEvent::Changed(text.into()));
        });
        cx.run_until_parked();
        assert_eq!(
            app.read_with(&cx, |app, _| app
                .settings
                .summary()
                .terminal_scrollback_lines),
            expected,
        );
    }
    app.update(&mut cx, |app, cx| {
        let mut screen = nyaterm_terminal::TerminalScreen::new(4, 3);
        screen.set_scrollback_limit(app.terminal_scrollback_line_limit());
        screen.advance(&b"x\r\n".repeat(100_010));
        assert!(screen.scrollback_len() > 100_000);
        screen.set_scrollback_limit(original as usize);
        assert_eq!(screen.scrollback_len(), original as usize);
        app.cancel_settings(cx);
        assert_eq!(app.settings.summary().terminal_scrollback_lines, original);
        assert_eq!(input.read(cx).value(cx), original.to_string());
    });
}

/// Editing only the word separators must still be written when the draft is applied.
///
/// The box used to update memory and nothing else, so no persistence domain was
/// marked dirty and applying the draft saved no interaction settings at all. The
/// assertion is on disk for the same reason as the header-status test above.
#[test]
fn applying_a_draft_persists_word_separators() {
    const SEPARATORS: &str = " ()[]{}\"':=,;|&<>";
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    let stored = |app: &gpui::Entity<NyaTermApp>, cx: &mut TestAppContext| {
        cx.update_entity(app, |app, _| {
            app.store_blocking_client()
                .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                    store.load_app_settings_summary()
                })
        })
        .expect("load stored settings")
        .interaction_word_separators
    };
    assert_ne!(stored(&app, &mut cx), SEPARATORS, "fixture baseline");

    cx.update_entity(&app, |app, cx| {
        app.begin_settings_draft(cx);
        app.apply_interaction_word_separators(SEPARATORS.to_string(), cx);
        app.apply_settings_draft(false, cx);
    });
    cx.run_until_parked();

    assert_eq!(stored(&app, &mut cx), SEPARATORS);
}

#[test]
fn local_shell_draft_validates_rolls_back_and_only_launches_committed_settings() {
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    let (path, args) = app.update(&mut cx, |app, cx| {
        app.begin_settings_draft(cx);
        app.ensure_settings_tab_inputs(crate::models::SettingsTab::TerminalGeneral, cx);
        app.on_select_changed("settings.terminal.local-shell-preset", Some("pwsh.exe"), cx);
        let input = app
            .existing_text_input("settings.terminal.local-shell")
            .unwrap();
        assert_eq!(input.read(cx).value(cx), "pwsh.exe");
        (
            input,
            app.existing_text_input("settings.terminal.local-shell-args")
                .unwrap(),
        )
    });
    args.update(&mut cx, |_, cx| {
        cx.emit(nyaterm_ui::NyaInputEvent::Changed("\"unterminated".into()))
    });
    cx.run_until_parked();
    app.update(&mut cx, |app, cx| {
        assert!(app.pending_settings_validation_error().is_some());
        app.apply_settings_draft(false, cx);
        assert!(app.settings_draft_dirty());
        assert!(
            app.temporary_local_config(None, None)
                .unwrap()
                .shell_path
                .is_none()
        );
        app.cancel_settings(cx);
        assert!(path.read(cx).value(cx).is_empty());
        assert!(args.read(cx).value(cx).is_empty());
        app.begin_settings_draft(cx);
    });
    path.update(&mut cx, |_, cx| {
        cx.emit(nyaterm_ui::NyaInputEvent::Changed("wsl.exe".into()))
    });
    args.update(&mut cx, |_, cx| {
        cx.emit(nyaterm_ui::NyaInputEvent::Changed(
            r#"-d "Ubuntu Dev""#.into(),
        ))
    });
    cx.run_until_parked();
    app.update(&mut cx, |app, cx| {
        assert!(app.pending_settings_validation_error().is_none());
        assert!(
            app.settings
                .draft_dirty_domains()
                .contains(&crate::features::settings::SettingsPersistenceDomain::Terminal)
        );
        app.apply_settings_draft(false, cx);
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        if app.read_with(&cx, |app, _| !app.settings_draft_dirty()) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "local shell settings save did not finish"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    app.update(&mut cx, |app, _| {
        let saved = app
            .store_blocking_client()
            .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                store.load_app_settings_summary()
            })
            .unwrap();
        assert_eq!(saved.default_local_shell, "wsl.exe");
        let default = app.temporary_local_config(None, None).unwrap();
        assert_eq!(default.shell_path.as_deref(), Some("wsl.exe"));
        assert_eq!(default.shell_args, ["-d", "Ubuntu Dev"]);
        let dir = r"D:\中文 Projects";
        let custom = app
            .temporary_local_config(Some("pwsh.exe".into()), Some(dir.into()))
            .unwrap();
        assert_eq!(custom.shell_path.as_deref(), Some("pwsh.exe"));
        assert!(custom.shell_args.is_empty());
        assert_eq!(
            custom.working_dir.as_deref(),
            Some(std::path::Path::new(dir))
        );
    });
}
