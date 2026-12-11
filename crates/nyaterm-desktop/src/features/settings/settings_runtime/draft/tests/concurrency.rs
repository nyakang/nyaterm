use super::{
    app, finish_settings_apply, pull_terminal_scrollback_into_store, stored_header_status,
    wait_for_the_pulled_settings,
};
use crate::features::settings::SettingsSaveKind;
use crate::models::HeaderStatusMode;
use gpui::AppContext as _;
use gpui::TestAppContext;

#[test]
fn connection_type_layout_draft_cancel_apply_and_reset_preserve_committed_preferences() {
    use crate::models::ConnectionKindTab;
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    let stored = |cx: &mut TestAppContext| {
        app.update(cx, |app, _| {
            app.store_blocking_client()
                .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                    store.load_app_settings_summary()
                })
                .unwrap()
                .connection_type_layout
        })
    };
    let baseline = stored(&mut cx);
    app.update(&mut cx, |app, cx| {
        app.begin_settings_draft(cx);
        app.set_connection_type_visible(ConnectionKindTab::Ssh, false, cx);
        app.move_connection_type(ConnectionKindTab::Ftp, false, cx);
        assert!(app.settings_draft_dirty());
    });
    assert_eq!(stored(&mut cx), baseline);
    app.update(&mut cx, |app, cx| {
        app.cancel_settings(cx);
        assert_eq!(app.settings.summary().connection_type_layout, baseline);
        app.begin_settings_draft(cx);
        app.set_connection_type_visible(ConnectionKindTab::Ssh, false, cx);
        app.move_connection_type(ConnectionKindTab::Ftp, false, cx);
        app.apply_settings_draft(false, cx);
    });
    cx.run_until_parked();
    let saved = stored(&mut cx);
    assert!(saved.hidden.iter().any(|id| id == "ssh"));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        cx.run_until_parked();
        if app.update(&mut cx, |app, _| !app.settings_draft_dirty()) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "settings apply completion"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let catalog = ConnectionKindTab::catalog_ids();
    let ordered = saved.ordered(&catalog);
    assert!(
        ordered.iter().position(|id| *id == "ftp") < ordered.iter().position(|id| *id == "adb")
    );
    app.update(&mut cx, |app, cx| {
        app.begin_settings_draft(cx);
        app.reset_connection_type_layout(cx);
        app.cancel_settings(cx);
        assert_eq!(app.settings.summary().connection_type_layout, saved);
    });
    assert_eq!(stored(&mut cx), saved);
}

/// The draft is opened while the live shell keeps persisting layout state.
/// Those workspace-local writes must not turn Apply into a false
/// "changed in another window" conflict.
#[test]
fn applying_a_draft_tolerates_shell_layout_progress_after_it_opened() {
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    cx.update_entity(&app, |app, cx| {
        app.sync_component_theme(cx);
        app.begin_settings_draft(cx);
        assert!(app.settings.set_terminal_font_family("Consolas".into()));
        app.save_appearance_settings(cx);

        // A panel resize or visibility toggle can persist UI layout after the
        // settings snapshot was captured. It is not a settings edit.
        app.store_blocking_client()
            .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                let mut persisted = store.load_app_settings_summary()?;
                persisted.ui_transfer_height = (persisted.ui_transfer_height + 37).clamp(60, 600);
                persisted.ui_quick_cmd_visible = !persisted.ui_quick_cmd_visible;
                store.save_ui_layout_settings(&persisted)
            })
            .expect("persist layout drift");
        app.apply_settings_draft(false, cx);
    });
    cx.run_until_parked();
    let stored = cx.update_entity(&app, |app, _| {
        app.store_blocking_client()
            .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                store.load_app_settings_summary()
            })
            .expect("load stored settings")
    });
    assert_eq!(stored.terminal_font_family, "Consolas");
}

#[test]
fn header_apply_preserves_other_windows_layout_even_if_memory_was_already_stale() {
    for drift_before_open in [false, true] {
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx);
        let (store, local) = cx.update_entity(&app, |app, cx| {
            app.sync_component_theme(cx);
            if !drift_before_open {
                app.begin_settings_draft(cx);
            }
            (app.store_blocking_client(), app.settings.summary().clone())
        });
        let external = store
            .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                let mut external = store.load_app_settings_summary()?;
                external.ui_activity_bar_left_top.reverse();
                external.ui_activity_bar_show_labels = !external.ui_activity_bar_show_labels;
                external.ui_activity_bar_hidden_items.push("notes".into());
                external.ui_transfer_height = 397;
                external.ui_serial_send_height = 311;
                external.ui_quick_cmd_visible = !external.ui_quick_cmd_visible;
                external.ui_left_panel_collapsed = !external.ui_left_panel_collapsed;
                external.ui_saved_connections_sort_mode = "name".into();
                external.ui_panel_stack_sizes.insert("notes".into(), 1234);
                store.save_ui_layout_settings(&external)
            })
            .unwrap();
        cx.update_entity(&app, |app, cx| {
            if drift_before_open {
                app.begin_settings_draft(cx);
            }
            app.set_header_status_mode(HeaderStatusMode::DateTime, cx);
            app.apply_settings_draft(false, cx);
        });
        finish_settings_apply(&app, &mut cx);
        let saved = store
            .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                store.load_app_settings_summary()
            })
            .unwrap();
        let mut expected = external;
        expected.ui_header_status_mode = "datetime".into();
        assert_eq!(saved, expected, "Apply only owns the header fields");
        cx.update_entity(&app, |app, _| {
            let mut expected = local;
            expected.ui_header_status_mode = "datetime".into();
            assert_eq!(
                app.settings.summary(),
                &expected,
                "the current workspace stays local"
            );
            assert!(!app.settings_draft_dirty());
        });
    }
}

#[test]
fn apply_preserves_unflushed_layout_from_before_and_after_draft_open() {
    for before_open in [false, true] {
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx);
        cx.update_entity(&app, |app, cx| {
            app.sync_component_theme(cx);
            if !before_open {
                app.begin_settings_draft(cx);
            }
            let mut layout = app.settings.summary().clone();
            layout.ui_left_panel_width = 419;
            layout.ui_quick_cmd_height = 317;
            layout.ui_activity_bar_left_top.reverse();
            app.settings.replace_summary(layout);
            app.shell.mark_ui_layout_persist_pending();
            if before_open {
                app.begin_settings_draft(cx);
            }
            app.settings.set_terminal_font_family("Consolas".into());
            app.save_appearance_settings(cx);
            app.apply_settings_draft(false, cx);
            // This newer change arrives after the submitted Apply snapshot.
            let mut layout = app.settings.summary().clone();
            layout.ui_right_panel_width = 439;
            app.settings.replace_summary(layout);
            app.shell.mark_ui_layout_persist_pending();
        });
        finish_settings_apply(&app, &mut cx);
        cx.update_entity(&app, |app, cx| {
            // Apply broadcasts a shared refresh after its immediate completion.
            let snapshot = app
                .store_blocking_client()
                .request(0, nyaterm_store::LoadBootstrap)
                .unwrap()
                .outcome
                .unwrap();
            app.apply_shared_state(
                snapshot,
                crate::app_shell::SharedStateEvent {
                    domain: crate::app_shell::SharedStateDomain::All,
                    revision: 1,
                    changed: true,
                },
                cx,
            );
            assert_eq!(app.settings.summary().ui_left_panel_width, 419);
            assert_eq!(app.settings.summary().ui_right_panel_width, 439);
            assert_eq!(app.settings.summary().ui_quick_cmd_height, 317);
            assert!(app.shell.ui_layout_persist_is_pending());
            app.cancel_settings(cx);
            assert_eq!(app.settings.summary().ui_left_panel_width, 419);
            assert_eq!(app.settings.summary().ui_right_panel_width, 439);
            assert!(app.shell.ui_layout_persist_is_pending());
        });
    }
}

#[test]
fn layout_generations_during_a_draft_do_not_commit_or_rollback_header_preview() {
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    let (store, workspace_id) = cx.update_entity(&app, |app, cx| {
        app.begin_settings_draft(cx);
        app.set_header_status_mode(HeaderStatusMode::DateTime, cx);
        // Queue two generations without yielding the UI to the first completion.
        for width in [401, 423] {
            // Resize owns geometry in the shell; persistence projects it into
            // both the settings summary and this window's saved profile.
            app.shell.set_left_panel_width_for_test(width as f32);
            app.persist_ui_layout();
            app.queue_settings_save(SettingsSaveKind::UiLayout, cx);
        }
        (app.store_blocking_client(), app.workspace_id)
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        if app.read_with(&cx, |app, _| {
            !app.settings
                .dirty_persistence_domains()
                .contains(&crate::features::settings::SettingsPersistenceDomain::UiLayout)
        }) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "layout generations did not drain"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let (saved, workspace_ui) = store
        .request_fn(nyaterm_store::StoreDomain::Settings, move |store| {
            let settings = store.load_app_settings_summary()?;
            let manifest = store.load_workspace_restore_manifest()?;
            let workspace_ui = manifest
                .workspaces
                .into_iter()
                .find(|workspace| workspace.id == workspace_id)
                .expect("the resized workspace was saved")
                .ui;
            Ok((settings, workspace_ui))
        })
        .unwrap();
    assert_eq!(saved.ui_left_panel_width, 423);
    assert_eq!(workspace_ui.left_panel_width, 423);
    assert_eq!(
        workspace_ui
            .layout_profiles
            .unwrap()
            .standard
            .panels
            .left_panel_width,
        423
    );
    assert_eq!(saved.ui_header_status_mode, "session");
    cx.update_entity(&app, |app, cx| {
        assert_eq!(app.settings.summary().ui_header_status_mode, "datetime");
        assert_eq!(app.settings.summary().ui_left_panel_width, 423);
        assert_eq!(app.shell.left_panel_width(), 423.);
        app.cancel_settings(cx);
        assert_eq!(app.settings.summary().ui_header_status_mode, "session");
        assert_eq!(app.settings.summary().ui_left_panel_width, 423);
    });
}

#[test]
fn mixed_navigation_domains_preserve_unedited_fields_and_save_explicit_edits() {
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    let store = cx.update_entity(&app, |app, cx| {
        app.begin_settings_draft(cx);
        let mut edited = app.settings.summary().clone();
        edited.ui_quick_cmd_selected_category = "draft-category".into();
        edited.ui_file_manager.auto_collapse_sidebar =
            !edited.ui_file_manager.auto_collapse_sidebar;
        edited.ui_file_manager.queue_height = 321;
        app.settings.replace_summary(edited);
        app.queue_settings_save(SettingsSaveKind::QuickCommands, cx);
        app.queue_settings_save(SettingsSaveKind::FileExplorer, cx);
        app.store_blocking_client()
    });
    let external = store
        .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
            let mut external = store.load_app_settings_summary()?;
            external.ui_quick_cmd_sort_mode = "name".into();
            external.ui_file_manager.split_percent = 67;
            external.ui_file_manager.left.path = "/other-window".into();
            store.save_quick_command_ui_settings(&external)?;
            store.save_file_explorer_favorite_dirs(&external)
        })
        .unwrap();
    cx.update_entity(&app, |app, cx| app.apply_settings_draft(false, cx));
    finish_settings_apply(&app, &mut cx);
    let saved = store
        .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
            store.load_app_settings_summary()
        })
        .unwrap();
    assert_eq!(
        saved.ui_quick_cmd_sort_mode,
        external.ui_quick_cmd_sort_mode
    );
    assert_eq!(saved.ui_quick_cmd_selected_category, "draft-category");
    assert_eq!(saved.ui_file_manager.split_percent, 67);
    assert_eq!(saved.ui_file_manager.left, external.ui_file_manager.left);
    assert_eq!(saved.ui_file_manager.queue_height, 321);
    assert_ne!(
        saved.ui_file_manager.auto_collapse_sidebar,
        external.ui_file_manager.auto_collapse_sidebar
    );
}

#[test]
fn concurrent_file_explorer_preferences_still_reject_the_stale_draft() {
    for preference in 0..4 {
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx);
        let original_font = cx.update_entity(&app, |app, cx| {
            app.sync_component_theme(cx);
            app.begin_settings_draft(cx);
            let original = app.settings.summary().terminal_font_family.clone();
            assert!(app.settings.set_terminal_font_family("Consolas".into()));
            app.save_appearance_settings(cx);
            let mut external = app.settings.summary().clone();
            match preference {
                0 => {
                    external.ui_file_explorer_show_hidden_files =
                        !external.ui_file_explorer_show_hidden_files
                }
                1 => {
                    external.ui_file_explorer_view_mode =
                        nyaterm_core::models::settings::TransferBrowserViewMode::Tree
                }
                2 => external
                    .ui_file_explorer_auto_sync_cwd_connection_ids
                    .push("other".into()),
                _ => {
                    external
                        .ui_file_explorer_favorite_dirs_by_connection_id
                        .insert("other".into(), vec!["/tmp".into()]);
                }
            }
            app.store_blocking_client()
                .request_fn(nyaterm_store::StoreDomain::Settings, move |store| {
                    store.save_file_explorer_favorite_dirs(&external)
                })
                .expect("external File Explorer save");
            app.apply_settings_draft(false, cx);
            original
        });
        cx.run_until_parked();
        let (stored, draft_font) = cx.update_entity(&app, |app, _| {
            let stored = app
                .store_blocking_client()
                .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                    store.load_app_settings_summary()
                })
                .expect("load stored settings");
            (stored, app.settings.summary().terminal_font_family.clone())
        });
        assert_eq!(stored.terminal_font_family, original_font);
        assert_eq!(draft_font, "Consolas");
        cx.update_entity(&app, |app, _| {
            assert!(app.settings.has_settings_draft());
        });
    }
}

#[test]
fn completing_host_tool_slots_does_not_mask_concurrent_visibility_or_placement_changes() {
    for move_left in [false, true] {
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx);
        let (store, mut external) = cx.update_entity(&app, |app, cx| {
            app.begin_settings_draft(cx);
            app.apply_interaction_word_separators("fixture changed separators".into(), cx);
            (
                app.store_blocking_client().clone(),
                app.settings.summary().clone(),
            )
        });
        if move_left {
            external
                .ui_activity_bar_right_top
                .retain(|id| id != "portsManager");
            external
                .ui_activity_bar_left_top
                .push("portsManager".into());
        } else {
            external
                .ui_activity_bar_hidden_items
                .retain(|id| id != "portsManager");
        }
        let original_separators = store
            .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                store.load_app_settings_summary()
            })
            .unwrap()
            .interaction_word_separators;
        let expected = external.clone();
        store
            .request_fn(nyaterm_store::StoreDomain::Settings, move |store| {
                store.save_ui_layout_settings(&external)
            })
            .unwrap();
        cx.update_entity(&app, |app, cx| app.apply_settings_draft(false, cx));
        cx.run_until_parked();
        let saved = store
            .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                store.load_app_settings_summary()
            })
            .unwrap();
        assert_ne!(saved.interaction_word_separators, original_separators);
        assert_eq!(
            saved.interaction_word_separators,
            "fixture changed separators"
        );
        // The concurrent layout edit is preserved instead of blocking the
        // unrelated Interaction save.
        assert_eq!(
            saved.ui_activity_bar_left_top,
            expected.ui_activity_bar_left_top
        );
        assert_eq!(
            saved.ui_activity_bar_hidden_items,
            expected.ui_activity_bar_hidden_items
        );
        cx.update_entity(&app, |app, _| assert!(app.settings.has_settings_draft()));
    }
}

#[test]
fn cancelling_a_stale_mcp_draft_preserves_another_windows_token_change() {
    use crate::app_shell::{GlobalStateMutation, SharedStateDomain};
    use nyaterm_core::SecretString;
    use nyaterm_core::ai::mcp_http::McpTransport;
    use nyaterm_store::StoreDomain;

    for fixed_token in [Some(SecretString::new("b".repeat(64))), None] {
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx);
        app.update(&mut cx, |app, cx| {
            let store = app.store_blocking_client();
            let baseline = store
                .request_fn(StoreDomain::Ai, |store| {
                    let mut settings = store.load_ai_settings()?;
                    settings.external_mcp.enabled = true;
                    settings.external_mcp.transport = McpTransport::StreamableHttp;
                    settings.external_mcp.http_fixed_token =
                        Some(SecretString::new("a".repeat(64)));
                    store.save_ai_settings(settings)
                })
                .unwrap();
            let mut shared = app.process_state.read(cx).snapshot().clone();
            shared.ai_settings = baseline;
            let event = app.process_state.update(cx, |state, cx| {
                state.mutate(
                    GlobalStateMutation::ReplaceSnapshot {
                        snapshot: Box::new(shared.clone()),
                        domain: SharedStateDomain::Ai,
                    },
                    cx,
                )
            });
            app.apply_shared_state(shared, event, cx);
            app.begin_settings_draft(cx);
            app.regenerate_http_mcp_fixed_token(cx);
            let staged = app.http_mcp_settings().http_fixed_token;
            assert!(app.settings_draft_dirty());

            // The other window commits while this window keeps an edited draft.
            let next_token = fixed_token.clone();
            let saved = store
                .request_fn(StoreDomain::Ai, move |store| {
                    let mut settings = store.load_ai_settings()?;
                    settings.external_mcp.http_fixed_token = next_token;
                    store.save_ai_settings(settings)
                })
                .unwrap();
            let mut shared = app.process_state.read(cx).snapshot().clone();
            shared.ai_settings = saved;
            let event = app.process_state.update(cx, |state, cx| {
                state.mutate(
                    GlobalStateMutation::ReplaceSnapshot {
                        snapshot: Box::new(shared.clone()),
                        domain: SharedStateDomain::Ai,
                    },
                    cx,
                )
            });
            app.apply_shared_state(shared, event, cx);
            assert_eq!(app.http_mcp_settings().http_fixed_token, staged);

            app.cancel_settings(cx);
            assert_eq!(app.http_mcp_settings().http_fixed_token, fixed_token);
            assert!(!app.settings.has_settings_draft());
            assert_eq!(
                store
                    .request_fn(StoreDomain::Ai, |store| store.load_ai_settings())
                    .unwrap()
                    .external_mcp
                    .http_fixed_token,
                fixed_token
            );
        });
    }
}

#[test]
fn stale_draft_cannot_overwrite_settings_saved_by_another_window() {
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    cx.update_entity(&app, |app, cx| {
        app.begin_settings_draft(cx);
        app.set_header_status_mode(HeaderStatusMode::Host, cx);
        let mut other_window = app.settings.summary().clone();
        other_window.ui_header_status_mode = "session".to_string();
        other_window.confirm_on_close = !other_window.confirm_on_close;
        app.store_blocking_client()
            .request_fn(nyaterm_store::StoreDomain::Settings, move |store| {
                store.save_general_settings(&other_window)
            })
            .expect("external save");
        app.apply_settings_draft(false, cx);
    });
    cx.run_until_parked();
    assert_eq!(stored_header_status(&app, &mut cx).0, "session");
    cx.update_entity(&app, |app, _| {
        assert!(
            app.settings.has_settings_draft(),
            "the rejected draft must survive"
        );
    });
}

#[test]
fn imports_are_unsaved_and_stale_import_results_cannot_replace_edits() {
    use crate::features::settings::theme_designer::ThemeIntent;
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    cx.update_entity(&app, |app, cx| {
        app.begin_settings_draft(cx);
        app.theme_designer_action(ThemeIntent::Copy("github-dark".into()), cx);
        let generation = app.settings.theme_designer().generation;
        app.edit_theme_designer("primary", "#123456".into(), cx);
        let imported = nyaterm_core::themes::builtins()[1].copy_as_custom();
        app.finish_theme_import(generation, Ok(Some(imported.clone())), cx);
        assert_eq!(
            app.settings
                .theme_designer()
                .draft
                .as_ref()
                .unwrap()
                .colors
                .primary,
            "#123456"
        );
        let generation = app.settings.theme_designer().generation;
        app.finish_theme_import(generation, Ok(Some(imported)), cx);
        assert!(app.settings.theme_designer().dirty());
        assert!(app.settings.summary().custom_themes.available().is_empty());
        app.cancel_settings(cx);
        assert_eq!(
            app.settings.theme_designer().pending,
            Some(ThemeIntent::CloseSettings)
        );
    });
}

#[test]
fn store_refresh_after_a_pull_rebases_an_untouched_settings_draft() {
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    cx.update_entity(&app, |app, cx| {
        app.begin_settings_draft(cx);
        assert!(!app.settings_draft_dirty());
    });
    pull_terminal_scrollback_into_store(&app, &mut cx);
    cx.update_entity(&app, |app, cx| {
        app.refresh_store_from_runtime_and_sync_theme(cx)
    });
    wait_for_the_pulled_settings(&app, &mut cx);
    cx.update_entity(&app, |app, _| {
        assert!(
            !app.settings_draft_dirty(),
            "a pull must not turn an untouched draft into unsaved edits"
        );
    });
}

#[test]
fn store_refresh_keeps_a_draft_the_user_actually_edited() {
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    cx.update_entity(&app, |app, cx| {
        app.begin_settings_draft(cx);
        app.set_transfer_internal_editor_font_size(19, cx);
        assert!(app.settings_draft_dirty());
    });
    pull_terminal_scrollback_into_store(&app, &mut cx);
    cx.update_entity(&app, |app, cx| {
        app.refresh_store_from_runtime_and_sync_theme(cx)
    });
    wait_for_the_pulled_settings(&app, &mut cx);
    cx.update_entity(&app, |app, _| {
        assert!(
            app.settings_draft_dirty(),
            "refreshing must not silently drop the user's edit"
        );
    });
}

#[test]
fn cancelling_settings_restores_real_edits_and_preserves_live_navigation() {
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    cx.update_entity(&app, |app, cx| {
        let original_font = app.settings.summary().transfer_internal_editor_font_size;
        app.begin_settings_draft(cx);
        app.open_page(crate::models::NavItem::Notes, cx);
        let live = app.settings.summary().clone();
        app.set_transfer_internal_editor_font_size(19, cx);
        assert!(app.settings_draft_dirty());
        app.cancel_settings(cx);
        assert_eq!(
            app.settings.summary().transfer_internal_editor_font_size,
            original_font
        );
        assert_eq!(
            app.settings.summary().ui_active_left_panel,
            live.ui_active_left_panel
        );
        assert_eq!(
            app.settings.summary().ui_left_open_panels,
            live.ui_left_open_panels
        );
        assert_eq!(
            app.settings.summary().ui_left_panel_width,
            live.ui_left_panel_width
        );
    });
}

#[test]
fn action_layouts_apply_cancel_and_reset_update_live_panels_and_persistence() {
    use nyaterm_core::models::settings::action_layout::{ActionSurface, LayoutEdit};
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    let stored = |cx: &mut TestAppContext| {
        app.update(cx, |app, _| {
            app.store_blocking_client()
                .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                    store.load_app_settings_summary()
                })
                .unwrap()
                .action_layouts
        })
    };
    let baseline = stored(&mut cx);
    app.update(&mut cx, |app, cx| {
        app.begin_settings_draft(cx);
        for surface in ActionSurface::ALL {
            app.edit_action_layout(
                surface,
                LayoutEdit::Visibility {
                    id: surface.catalog()[0].into(),
                    visible: false,
                },
                cx,
            );
            app.edit_action_layout(
                surface,
                LayoutEdit::Move {
                    id: surface.catalog().last().unwrap().to_string(),
                    index: 0,
                },
                cx,
            );
        }
        assert!(app.settings_draft_dirty());
    });
    cx.run_until_parked();
    assert_eq!(stored(&mut cx), baseline);
    app.update(&mut cx, |app, cx| {
        let expected = &app.settings.summary().action_layouts;
        assert_eq!(
            app.connection_panel
                .read(cx)
                .snapshot_key()
                .unwrap()
                .toolbar_layout(),
            &expected.connections_toolbar
        );
        assert_eq!(
            app.transfer_panel.read(cx).toolbar_layout_for_test(),
            &expected.file_browser_toolbar
        );
        app.cancel_settings(cx);
        assert_eq!(app.settings.summary().action_layouts, baseline);
        assert_eq!(
            app.connection_panel
                .read(cx)
                .snapshot_key()
                .unwrap()
                .toolbar_layout(),
            &baseline.connections_toolbar
        );
        assert_eq!(
            app.transfer_panel.read(cx).toolbar_layout_for_test(),
            &baseline.file_browser_toolbar
        );
        app.begin_settings_draft(cx);
        for surface in ActionSurface::ALL {
            app.edit_action_layout(
                surface,
                LayoutEdit::Visibility {
                    id: surface.catalog()[0].into(),
                    visible: false,
                },
                cx,
            );
        }
        app.apply_settings_draft(false, cx);
    });
    finish_settings_apply(&app, &mut cx);
    let saved = stored(&mut cx);
    for surface in ActionSurface::ALL {
        assert!(!saved.get(surface).is_visible(surface.catalog()[0]));
    }
    app.update(&mut cx, |app, cx| {
        for surface in ActionSurface::ALL {
            app.edit_action_layout(surface, LayoutEdit::Reset, cx);
        }
        app.cancel_settings(cx);
        assert_eq!(app.settings.summary().action_layouts, saved);
    });
    assert_eq!(stored(&mut cx), saved);
}
