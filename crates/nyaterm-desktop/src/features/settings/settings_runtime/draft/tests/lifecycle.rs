use super::{app, finish_settings_apply, stored_header_status};
use crate::models::HeaderStatusMode;
use gpui::AppContext as _;
use gpui::TestAppContext;

#[test]
fn agent_custom_instructions_are_staged_until_apply_and_cancel_restores_saved_text() {
    use crate::models::{AiInputField, SettingsTab};
    use nyaterm_store::StoreDomain;

    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    let instructions = "Prefer read-only diagnostics.\n先检查日志。";
    app.update(&mut cx, |app, cx| {
        app.begin_settings_draft(cx);
        app.ensure_settings_tab_inputs(SettingsTab::AiGeneral, cx);
        app.apply_ai_input(
            AiInputField::AgentCustomInstructions,
            instructions.into(),
            cx,
        );
        assert!(app.settings_draft_dirty());
        let stored = app
            .store_blocking_client()
            .request_fn(StoreDomain::Ai, |store| store.load_ai_settings())
            .unwrap();
        assert!(stored.agent_custom_instructions.is_empty());
        app.apply_settings_draft(false, cx);
    });
    finish_settings_apply(&app, &mut cx);
    app.update(&mut cx, |app, cx| {
        let stored = app
            .store_blocking_client()
            .request_fn(StoreDomain::Ai, |store| store.load_ai_settings())
            .unwrap();
        assert_eq!(stored.agent_custom_instructions, instructions);
        app.reset_text_input("ai.input.agent-custom-instructions", "discarded", cx);
        app.apply_ai_input(
            AiInputField::AgentCustomInstructions,
            "discarded".into(),
            cx,
        );
        app.cancel_settings(cx);
        assert_eq!(
            app.ai.settings_config().agent_custom_instructions,
            instructions
        );
        assert_eq!(
            app.existing_text_input("ai.input.agent-custom-instructions")
                .unwrap()
                .read(cx)
                .value(cx),
            instructions
        );
        app.begin_settings_draft(cx);
        app.apply_ai_input(AiInputField::AgentCustomInstructions, String::new(), cx);
        app.apply_settings_draft(false, cx);
    });
    finish_settings_apply(&app, &mut cx);
    app.update(&mut cx, |app, _| {
        let stored = app
            .store_blocking_client()
            .request_fn(StoreDomain::Ai, |store| store.load_ai_settings())
            .unwrap();
        assert!(stored.agent_custom_instructions.is_empty());
        assert!(!app.settings_draft_dirty());
    });
}

#[test]
fn fixed_http_mcp_token_is_masked_and_follows_settings_apply_and_cancel() {
    use nyaterm_core::ai::mcp_http::validate_http_token;
    use nyaterm_core::cloud_sync::MASKED_SECRET_VALUE;
    use nyaterm_store::StoreDomain;

    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    let token = app.update(&mut cx, |app, cx| {
        app.begin_settings_draft(cx);
        app.toggle_http_mcp_fixed_token(cx);
        let first = app.http_mcp_settings().http_fixed_token.unwrap();
        assert!(validate_http_token(first.expose_secret()).is_ok());
        app.regenerate_http_mcp_fixed_token(cx);
        let token = app.http_mcp_settings().http_fixed_token.unwrap();
        assert_ne!(first, token);
        assert!(validate_http_token(token.expose_secret()).is_ok());
        assert_eq!(
            app.build_settings_snapshot(cx)
                .ai
                .config
                .external_mcp
                .http_fixed_token
                .as_deref(),
            Some(MASKED_SECRET_VALUE)
        );
        let stored = app
            .store_blocking_client()
            .request_fn(StoreDomain::Ai, |store| store.load_ai_settings())
            .unwrap();
        assert!(stored.external_mcp.http_fixed_token.is_none());
        app.apply_settings_draft(false, cx);
        token
    });
    finish_settings_apply(&app, &mut cx);
    app.update(&mut cx, |app, cx| {
        let stored = app
            .store_blocking_client()
            .request_fn(StoreDomain::Ai, |store| store.load_ai_settings())
            .unwrap();
        assert_eq!(stored.external_mcp.http_fixed_token.as_ref(), Some(&token));
        app.regenerate_http_mcp_fixed_token(cx);
        assert_ne!(
            app.http_mcp_settings().http_fixed_token.as_ref(),
            Some(&token)
        );
        app.cancel_settings(cx);
        assert_eq!(
            app.http_mcp_settings().http_fixed_token.as_ref(),
            Some(&token)
        );
        app.begin_settings_draft(cx);
        app.toggle_http_mcp_fixed_token(cx);
        assert!(app.http_mcp_settings().http_fixed_token.is_none());
        app.apply_settings_draft(false, cx);
    });
    finish_settings_apply(&app, &mut cx);
    app.update(&mut cx, |app, cx| {
        let stored = app
            .store_blocking_client()
            .request_fn(StoreDomain::Ai, |store| store.load_ai_settings())
            .unwrap();
        assert!(stored.external_mcp.http_fixed_token.is_none());
        app.regenerate_http_mcp_fixed_token(cx);
        assert!(app.http_mcp_settings().http_fixed_token.is_none());
        assert!(!app.settings_draft_dirty());
    });
}

#[test]
fn startup_draft_cancel_and_apply_preserve_ordered_targets() {
    use nyaterm_core::models::startup::{StartupMode, StartupTarget};
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    app.update(&mut cx, |app, cx| {
        app.begin_settings_draft(cx);
        app.set_startup_mode(StartupMode::Specified, cx);
        app.set_startup_target(0, "group:g", cx);
        assert!(app.settings_draft_dirty());
        app.cancel_settings(cx);
        assert_eq!(app.settings.summary().startup_mode, StartupMode::None);
        assert!(app.settings.summary().startup_targets.is_empty());
        app.begin_settings_draft(cx);
        app.set_startup_mode(StartupMode::Specified, cx);
        app.set_startup_target(0, "connection:c", cx);
        app.set_startup_target(1, "group:g", cx);
        app.move_startup_target(1, 0, cx);
    });
    let before = app.update(&mut cx, |app, _| {
        app.store_blocking_client()
            .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                store.load_app_settings_summary()
            })
            .unwrap()
    });
    assert_eq!(before.startup_mode, StartupMode::None);
    assert!(before.startup_targets.is_empty());
    app.update(&mut cx, |app, cx| app.apply_settings_draft(false, cx));
    cx.run_until_parked();
    let saved = app.update(&mut cx, |app, _| {
        app.store_blocking_client()
            .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                store.load_app_settings_summary()
            })
            .unwrap()
    });
    assert_eq!(saved.startup_mode, StartupMode::Specified);
    assert_eq!(
        saved.startup_targets,
        [StartupTarget::group("g"), StartupTarget::connection("c")]
    );
}

#[test]
fn provider_draft_cancel_preserves_receipt_and_save_refreshes_it_before_another_sync() {
    use nyaterm_core::{CloudSyncSettings, CloudSyncState};
    use nyaterm_store::StoreDomain;
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    app.update(&mut cx, |app, cx| {
        let (settings, state) = app
            .store_blocking_client()
            .request_fn(StoreDomain::CloudSync, |store| {
                let settings = store.save_cloud_sync_settings(CloudSyncSettings {
                    provider: "webdav".into(),
                    protocol_version: 4,
                    ..Default::default()
                })?;
                let state = CloudSyncState {
                    device_id: "stable".into(),
                    last_synced_payload_hash: Some("previous-provider".into()),
                    last_synced_content_hash: Some("previous-content".into()),
                    ..Default::default()
                };
                store.save_cloud_sync_state(&state)?;
                Ok((settings, state))
            })
            .unwrap();
        app.cloud_sync.replace_loaded(settings, state.clone());
        app.begin_settings_draft(cx);
        app.cloud_sync.select_provider("github_gist");
        assert_eq!(app.cloud_sync.state(), &state);
        app.cancel_settings(cx);
        assert_eq!(app.cloud_sync.settings().provider, "webdav");
        assert_eq!(app.cloud_sync.state(), &state);
    });
    for (provider, protocol) in [("github_gist", 3), ("webdav", 4)] {
        app.update(&mut cx, |app, cx| {
            app.begin_settings_draft(cx);
            app.cloud_sync.select_provider(provider);
            app.apply_settings_draft(false, cx);
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            cx.run_until_parked();
            if app.read_with(&cx, |app, _| {
                app.cloud_sync.state().last_synced_payload_hash.is_none()
                    && !app.settings_draft_dirty()
            }) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "provider save did not finish"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        app.update(&mut cx, |app, _| {
            assert_eq!(app.cloud_sync.settings().provider, provider);
            assert_eq!(app.cloud_sync.settings().protocol_version, 4);
            assert_eq!(
                crate::features::sync::effective_protocol_version(app.cloud_sync.settings()),
                protocol
            );
            assert_eq!(app.cloud_sync.state().device_id, "stable");
            assert!(app.cloud_sync.state().last_synced_payload_hash.is_none());
            assert!(app.cloud_sync.state().last_synced_content_hash.is_none());
            let state = app
                .store_blocking_client()
                .request_fn(StoreDomain::CloudSync, |store| {
                    store.load_cloud_sync_state()
                })
                .unwrap();
            assert_eq!(&state, app.cloud_sync.state());
        });
    }
}

#[test]
fn internal_editor_font_input_and_draft_cancel_restore_the_same_authoritative_value() {
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    let input = app.update(&mut cx, |app, cx| {
        app.begin_settings_draft(cx);
        app.ensure_settings_tab_inputs(crate::models::SettingsTab::Transfer, cx);
        app.number_input_fields_snapshot()["settings.number.transfer-internal-editor-font-size"]
            .clone()
    });
    app.update(&mut cx, |app, cx| {
        let original = app.settings.summary().transfer_internal_editor_font_size;
        app.set_transfer_internal_editor_font_size(original, cx);
        assert!(app.settings.draft_dirty_domains().is_empty());
        app.adjust_transfer_internal_editor_font_size(100, cx);
        assert_eq!(input.read(cx).value(cx), "72");
        app.reset_transfer_internal_editor_font_size(cx);
        assert_eq!(input.read(cx).value(cx), "13");
        app.set_transfer_internal_editor_font_size(21, cx);
        assert!(app.settings_draft_dirty());
        app.cancel_settings(cx);
        assert_eq!(
            app.settings.summary().transfer_internal_editor_font_size,
            original
        );
        assert_eq!(input.read(cx).value(cx), original.to_string());
    });
    let saved = app.update(&mut cx, |app, _| {
        app.store_blocking_client()
            .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                store.load_app_settings_summary()
            })
            .unwrap()
    });
    assert_eq!(saved.transfer_internal_editor_font_size, 13);
}

#[test]
fn internal_editor_font_number_input_routes_valid_edits_and_ignores_invalid_text() {
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    let input = app.update(&mut cx, |app, cx| {
        app.begin_settings_draft(cx);
        app.ensure_settings_tab_inputs(crate::models::SettingsTab::Transfer, cx);
        app.number_input_fields_snapshot()["settings.number.transfer-internal-editor-font-size"]
            .clone()
    });
    for (text, expected) in [("20", 20), ("invalid", 20), ("0", 8), ("65535", 72)] {
        input.update(&mut cx, |_, cx| {
            cx.emit(nyaterm_ui::NyaNumberInputEvent::Changed(text.into()))
        });
        cx.run_until_parked();
        assert_eq!(
            app.read_with(&cx, |app, _| app
                .settings
                .summary()
                .transfer_internal_editor_font_size),
            expected
        );
    }
}

#[test]
fn internal_editor_font_saves_through_transfer_settings_with_and_without_a_draft() {
    for draft_open in [false, true] {
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx);
        app.update(&mut cx, |app, cx| {
            if draft_open {
                app.begin_settings_draft(cx);
            }
            app.set_transfer_internal_editor_font_size(19, cx);
        });
        cx.run_until_parked();
        if draft_open {
            let saved = app.update(&mut cx, |app, _| {
                app.store_blocking_client()
                    .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                        store.load_app_settings_summary()
                    })
                    .unwrap()
            });
            assert_eq!(saved.transfer_internal_editor_font_size, 13);
            app.update(&mut cx, |app, cx| app.apply_settings_draft(false, cx));
            cx.run_until_parked();
        }
        let saved = app.update(&mut cx, |app, _| {
            app.store_blocking_client()
                .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                    store.load_app_settings_summary()
                })
                .unwrap()
        });
        assert_eq!(saved.transfer_internal_editor_font_size, 19);
    }
}

#[test]
fn external_editor_auto_upload_saves_through_transfer_settings_with_and_without_a_draft() {
    for draft_open in [false, true] {
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx);
        app.update(&mut cx, |app, cx| {
            if draft_open {
                app.begin_settings_draft(cx);
            }
            app.toggle_transfer_external_editor_auto_upload(cx);
        });
        cx.run_until_parked();
        if draft_open {
            let saved = app.update(&mut cx, |app, _| {
                app.store_blocking_client()
                    .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                        store.load_app_settings_summary()
                    })
                    .unwrap()
            });
            assert!(!saved.transfer_external_editor_auto_upload);
            app.update(&mut cx, |app, cx| app.apply_settings_draft(false, cx));
            cx.run_until_parked();
        }
        let saved = app.update(&mut cx, |app, _| {
            app.store_blocking_client()
                .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                    store.load_app_settings_summary()
                })
                .unwrap()
        });
        assert!(saved.transfer_external_editor_auto_upload);
    }
}

#[test]
fn editing_or_clearing_external_editor_refreshes_the_draft_and_persists() {
    for next in ["", r"D:\Softwares\Microsoft VS Code\Code.exe"] {
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx);
        let input = cx.update_entity(&app, |app, cx| {
            let saved = app
                .store_blocking_client()
                .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                    let mut settings = store.load_app_settings_summary()?;
                    settings.transfer_default_editor = r"D:\Softwares\Zed\Zed.exe".into();
                    store.save_transfer_settings(&settings)?;
                    store.load_app_settings_summary()
                })
                .unwrap();
            app.apply_gpui_settings(saved, cx);
            app.begin_settings_draft(cx);
            app.ensure_settings_tab_inputs(crate::models::SettingsTab::Transfer, cx);
            app.existing_text_input("settings.transfer.default-editor")
                .unwrap()
        });
        cx.update_entity(&input, |_, cx| {
            cx.emit(nyaterm_ui::NyaInputEvent::Changed(next.to_string()));
        });
        cx.run_until_parked();
        cx.update_entity(&app, |app, cx| {
            assert_eq!(app.settings.summary().transfer_default_editor, next);
            assert!(app.settings_panel.read(cx).snapshot().unwrap().draft_dirty);
            assert!(
                app.settings
                    .draft_dirty_domains()
                    .contains(&crate::features::settings::SettingsPersistenceDomain::Transfer)
            );
            app.apply_settings_draft(false, cx);
        });
        cx.run_until_parked();
        let saved = cx.update_entity(&app, |app, _| {
            app.store_blocking_client()
                .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                    store.load_app_settings_summary()
                })
                .unwrap()
        });
        assert_eq!(saved.transfer_default_editor, next);
    }
}

#[test]
fn tray_preference_persists_without_saving_unrelated_settings_drafts() {
    for draft_open in [false, true] {
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx);
        let baseline = cx
            .update_entity(&app, |app, _| {
                app.store_blocking_client()
                    .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                        store.load_app_settings_summary()
                    })
            })
            .unwrap();
        cx.update_entity(&app, |app, cx| {
            if draft_open {
                app.begin_settings_draft(cx);
                app.toggle_confirm_on_close(cx);
            }
            app.toggle_minimize_to_tray_from_tray(cx);
        });
        cx.run_until_parked();
        let persisted = cx
            .update_entity(&app, |app, _| {
                app.store_blocking_client()
                    .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                        store.load_app_settings_summary()
                    })
            })
            .unwrap();
        assert_eq!(persisted.minimize_to_tray, !baseline.minimize_to_tray);
        assert_eq!(persisted.confirm_on_close, baseline.confirm_on_close);
    }
}

/// Applying a draft must write the header-status mode it changed.
///
/// `persist_header_status_settings` deliberately defers while a draft is open,
/// telling the user to apply settings to persist. Apply then reloads the summary
/// from the store and replaces the in-memory one wholesale, so a value its save
/// batch failed to write comes back as whatever is still on disk -- which is the
/// reported symptom: the header reverts the instant settings are applied.
///
/// **The assertion is on disk, not on the summary.** In this harness the store
/// reply is not delivered inside `run_until_parked`, so the in-memory summary keeps
/// the value the draft set and an assertion on it passes whether or not anything
/// was written -- which it did, before the disk check was added. Disk is also the
/// more fundamental property: a value that never lands there is lost at the next
/// launch regardless of what this session shows.
///
/// `DateTime` rather than `Session`, because `session` is the stored default -- a
/// test that set the mode to the default could not tell a successful apply from a
/// dropped one.
#[test]
fn applying_a_draft_persists_the_header_status_mode() {
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    assert_eq!(
        stored_header_status(&app, &mut cx),
        ("session".to_string(), true),
        "fixture baseline"
    );

    cx.update_entity(&app, |app, cx| {
        app.begin_settings_draft(cx);
        app.set_header_status_mode(HeaderStatusMode::DateTime, cx);
        assert_eq!(
            app.settings.summary().ui_header_status_mode,
            "datetime",
            "the draft changes the in-memory summary immediately"
        );
        app.apply_settings_draft(false, cx);
    });
    cx.run_until_parked();

    assert_eq!(
        stored_header_status(&app, &mut cx),
        ("datetime".to_string(), true),
        "apply must write the header status, not leave the stored value behind for \
         its own reload to restore"
    );
}

#[test]
fn shared_native_material_settings_refresh_other_workspaces_and_respect_dirty_drafts() {
    use crate::app_shell::{SharedStateDomain, SharedStateEvent};
    use nyaterm_core::models::window_material::WindowMaterial;
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let first = app(&mut cx);
    let second = app(&mut cx);
    let mut snapshot = cx.update_entity(&first, |app, _| {
        app.store_blocking_client()
            .request(0, nyaterm_store::LoadBootstrap)
            .unwrap()
            .outcome
            .unwrap()
    });
    snapshot.settings.window_material = WindowMaterial::Blurred;
    snapshot.settings.window_background_opacity = 48;
    let event = SharedStateEvent {
        domain: SharedStateDomain::Settings,
        revision: 1,
        changed: true,
    };
    cx.update_entity(&second, |app, cx| {
        app.apply_shared_state(snapshot.clone(), event, cx);
        assert_eq!(
            app.settings.summary().window_material,
            WindowMaterial::Blurred
        );
        assert_eq!(app.settings.summary().window_background_opacity, 48);
        app.begin_settings_draft(cx);
        app.set_window_material(WindowMaterial::Transparent, cx);
        app.apply_shared_state(snapshot.clone(), event, cx);
        assert_eq!(
            app.settings.summary().window_material,
            WindowMaterial::Transparent
        );
        app.cancel_settings(cx);
        assert_eq!(
            app.settings.summary().window_material,
            WindowMaterial::Blurred
        );
    });
}

/// And must write a header status turned back on from hidden.
///
/// This is the direction the bug was reported in: the header reads as "hidden"
/// again the moment settings are applied. Seeded through the store so the stale
/// on-disk value is genuinely `false` rather than the `true` default, which is what
/// makes the revert visible at all.
#[test]
fn applying_a_draft_persists_a_header_status_turned_back_on() {
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    cx.update_entity(&app, |app, cx| {
        // No draft open, so this takes the immediate-persist path.
        app.set_header_status_visible(false, cx);
    });
    cx.run_until_parked();
    assert_eq!(
        stored_header_status(&app, &mut cx),
        ("session".to_string(), false),
        "the seed must reach disk, or there is no stale value to revert to"
    );

    cx.update_entity(&app, |app, cx| {
        app.begin_settings_draft(cx);
        app.set_header_status_mode(HeaderStatusMode::Host, cx);
        app.apply_settings_draft(false, cx);
    });
    finish_settings_apply(&app, &mut cx);

    assert_eq!(
        stored_header_status(&app, &mut cx),
        ("host".to_string(), true),
        "apply must write the header back on, not leave it hidden on disk"
    );
}

#[test]
fn applying_unrelated_settings_does_not_rewrite_updated_keyword_catalog() {
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    cx.update_entity(&app, |app, cx| {
        app.begin_settings_draft(cx);
        app.set_header_status_mode(HeaderStatusMode::Host, cx);
        let mut external = app.settings.keyword_config().clone();
        external.enabled = !external.enabled;
        app.store_blocking_client()
            .request_fn(nyaterm_store::StoreDomain::Settings, move |store| {
                store.save_keyword_highlights(&external)
            })
            .expect("external keyword save");
        app.apply_settings_draft(false, cx);
    });
    cx.run_until_parked();
    let saved = cx.update_entity(&app, |app, _| {
        app.store_blocking_client()
            .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                store.load_keyword_highlights()
            })
            .expect("load keyword catalog")
    });
    assert!(saved.enabled);
    assert_eq!(stored_header_status(&app, &mut cx).0, "host");
}

/// Opening another panel must not make an untouched settings draft dirty.
///
/// Navigation writes the active panel, its collapse state, the open-panel
/// stack and the dock sizes into the live summary through `persist_ui_layout`.
/// A draft compares against the clone taken when it opened, so a wholesale
/// comparison treats that navigation as an unsaved setting edit and the tab
/// close starts asking to discard changes.
#[test]
fn switching_panels_leaves_an_untouched_settings_draft_clean() {
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    cx.update_entity(&app, |app, cx| {
        app.begin_settings_draft(cx);
        assert!(!app.settings_draft_dirty());

        app.open_page(crate::models::NavItem::Connections, cx);
        assert!(
            !app.settings_draft_dirty(),
            "opening the saved-connections panel must not dirty the draft"
        );

        app.open_page(crate::models::NavItem::Notes, cx);
        assert!(
            !app.settings_draft_dirty(),
            "switching panels must not dirty the draft"
        );

        // The guard has to stay able to see real edits, or a permanently
        // clean draft would pass the assertions above.
        app.set_transfer_internal_editor_font_size(19, cx);
        assert!(
            app.settings_draft_dirty(),
            "a real settings edit must still mark the draft dirty"
        );
    });
}

#[test]
fn header_and_file_manager_preferences_still_dirty_the_whole_settings_comparison() {
    let baseline = nyaterm_core::AppSettingsSummary::default();
    for field in 0..4 {
        let mut edited = baseline.clone();
        match field {
            0 => edited.ui_header_status_visible = !edited.ui_header_status_visible,
            1 => edited.ui_highlight_line_roles = !edited.ui_highlight_line_roles,
            2 => {
                edited.ui_file_manager.auto_collapse_sidebar =
                    !edited.ui_file_manager.auto_collapse_sidebar
            }
            _ => edited.ui_file_manager.remember_layout = !edited.ui_file_manager.remember_layout,
        }
        assert!(!super::super::merge::settings_draft_matches(
            &baseline, &edited
        ));
    }
}

#[test]
fn quake_mode_rejected_registration_rolls_back_only_the_shortcut() {
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    app.update(&mut cx, |app, cx| {
        app.begin_settings_draft(cx);
        app.toggle_minimize_to_tray(cx);
        app.settings.stage_quake_hotkey("a".into());
        app.save_general_settings(cx);
        app.apply_settings_draft(false, cx);
    });
    cx.run_until_parked();
    app.update(&mut cx, |app, cx| {
        assert_eq!(
            app.settings.store_status().message,
            nyaterm_i18n::t!("settings.quakeInvalid")
        );
        assert!(app.settings.summary().quake_mode_hotkey.is_empty());
        assert!(app.settings.summary().minimize_to_tray);
        assert!(app.settings_draft_dirty());
        app.settings.stage_quake_hotkey("ctrl+alt+k".into());
        app.save_general_settings(cx);
        app.cancel_settings(cx);
        assert!(app.settings.summary().quake_mode_hotkey.is_empty());
    });
    let saved = super::stored_settings_and_cloud(&app, &mut cx).0;
    assert!(saved.quake_mode_hotkey.is_empty());
    assert!(!saved.minimize_to_tray);
}
