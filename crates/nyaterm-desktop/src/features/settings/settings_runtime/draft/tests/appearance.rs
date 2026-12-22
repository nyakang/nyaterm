use super::{
    app, finish_settings_apply, finish_theme_jobs, stage_invalid_cloud_draft,
    stored_settings_and_cloud,
};
use crate::models::HeaderStatusMode;
use gpui::AppContext as _;
use gpui::TestAppContext;

#[test]
fn app_icon_color_previews_locally_and_commits_only_on_apply() {
    use nyaterm_core::themes::appearance::AppIconColor;
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    app.update(&mut cx, |app, cx| {
        app.begin_settings_draft(cx);
        app.update_app_icon_color(AppIconColor::Blue, cx);
        assert_eq!(app.settings.summary().app_icon_color, AppIconColor::Blue);
        assert!(app.settings_draft_dirty());
    });
    assert_eq!(
        stored_settings_and_cloud(&app, &mut cx).0.app_icon_color,
        AppIconColor::Theme
    );
    app.update(&mut cx, |app, cx| {
        app.cancel_settings(cx);
        assert_eq!(app.settings.summary().app_icon_color, AppIconColor::Theme);
        app.begin_settings_draft(cx);
        app.update_app_icon_color(AppIconColor::Pink, cx);
        app.update_app_icon_color(AppIconColor::Graphite, cx);
        app.apply_settings_draft(false, cx);
    });
    finish_settings_apply(&app, &mut cx);
    assert_eq!(
        stored_settings_and_cloud(&app, &mut cx).0.app_icon_color,
        AppIconColor::Graphite
    );
}

#[test]
fn font_smoothing_draft_cancel_and_apply_preserve_committed_preferences() {
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    app.update(&mut cx, |app, cx| {
        app.begin_settings_draft(cx);
        app.toggle_font_smoothing(cx);
        assert!(app.settings.summary().font_smoothing);
        assert!(app.settings_draft_dirty());
    });
    assert!(!stored_settings_and_cloud(&app, &mut cx).0.font_smoothing);
    app.update(&mut cx, |app, cx| {
        app.cancel_settings(cx);
        assert!(!app.settings.summary().font_smoothing);
        app.begin_settings_draft(cx);
        // Repeated edits must commit only the final selection.
        app.toggle_font_smoothing(cx);
        app.toggle_font_smoothing(cx);
        app.toggle_font_smoothing(cx);
        app.apply_settings_draft(false, cx);
    });
    finish_settings_apply(&app, &mut cx);
    assert!(stored_settings_and_cloud(&app, &mut cx).0.font_smoothing);
    app.update(&mut cx, |app, cx| {
        app.toggle_font_smoothing(cx);
        app.cancel_settings(cx);
        assert!(app.settings.summary().font_smoothing);
        app.begin_settings_draft(cx);
        app.toggle_font_smoothing(cx);
        app.apply_settings_draft(false, cx);
    });
    finish_settings_apply(&app, &mut cx);
    assert!(!stored_settings_and_cloud(&app, &mut cx).0.font_smoothing);
}

#[test]
fn invalid_draft_does_not_commit_font_smoothing() {
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    app.update(&mut cx, |app, cx| {
        app.begin_settings_draft(cx);
        app.toggle_font_smoothing(cx);
        stage_invalid_cloud_draft(app, cx);
        app.apply_settings_draft(false, cx);
        assert!(app.settings_draft_dirty());
    });
    cx.run_until_parked();
    assert!(!stored_settings_and_cloud(&app, &mut cx).0.font_smoothing);
    app.update(&mut cx, |app, cx| app.cancel_settings(cx));
}

#[test]
fn rejected_settings_save_does_not_commit_font_smoothing() {
    use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
    use crate::features::NyaTermApp;
    use nyaterm_core::{AppRuntime, RuntimeMode};
    use nyaterm_store::{StoreConfig, StoreRuntime};

    let root = crate::test_support::TestConfigDir::new("nyaterm-font-rendering-rejected-save");
    let runtime = AppRuntime::from_parts_for_test(
        RuntimeMode::Portable,
        root.path().to_path_buf(),
        root.join("config"),
        root.join("logs"),
        root.join("cache"),
        None,
    );
    let store_runtime = StoreRuntime::spawn(StoreConfig {
        config_dir: runtime.config_dir().to_path_buf(),
        portable_key_path: None,
    })
    .unwrap();
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let stores = UiStoreHandles {
        startup_restore: cx.new(|_| StartupRestoreStore::default()),
        overlays: cx.new(|_| OverlayStore::default()),
    };
    let app = cx.new(|cx| NyaTermApp::new_with_test_store(runtime, stores, &store_runtime, cx));
    app.update(&mut cx, |app, cx| {
        app.begin_settings_draft(cx);
        app.toggle_font_smoothing(cx);
    });
    store_runtime.begin_shutdown();
    app.update(&mut cx, |app, cx| app.apply_settings_draft(false, cx));
    cx.run_until_parked();
    app.read_with(&cx, |app, _| assert!(app.settings_draft_dirty()));
    store_runtime.resume_after_failed_shutdown();
    assert!(!stored_settings_and_cloud(&app, &mut cx).0.font_smoothing);
    app.update(&mut cx, |app, cx| app.cancel_settings(cx));
}

#[test]
fn system_theme_events_do_not_dirty_or_persist_settings_and_cancel_uses_current_appearance() {
    use nyaterm_core::themes::appearance::{SystemAppearance, ThemeMode};
    use nyaterm_store::StoreDomain;
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    app.update(&mut cx, |app, cx| {
        app.sync_component_theme(cx);
        app.settings.set_theme_mode(ThemeMode::System);
        let preferences = app.settings.summary().clone();
        let stored_before = app
            .store_blocking_client()
            .request_fn(StoreDomain::Settings, |store| {
                store.load_app_settings_summary()
            })
            .unwrap();
        app.begin_settings_draft(cx);
        app.system_appearance_changed(SystemAppearance::Light, cx);
        assert_eq!(app.settings.effective_theme_id(), "github-light");
        assert!(!app.settings_draft_dirty());
        assert_eq!(app.settings.summary(), &preferences);
        let stored_after = app
            .store_blocking_client()
            .request_fn(StoreDomain::Settings, |store| {
                store.load_app_settings_summary()
            })
            .unwrap();
        assert_eq!(stored_before, stored_after);
        app.update_system_theme(SystemAppearance::Light, "nord-light", cx);
        assert!(app.settings_draft_dirty());
        app.system_appearance_changed(SystemAppearance::Dark, cx);
        app.cancel_settings(cx);
        assert_eq!(app.settings.summary(), &preferences);
        assert_eq!(app.settings.effective_theme_id(), "github-dark");
        app.system_appearance_changed(SystemAppearance::Light, cx);
        assert_eq!(app.settings.effective_theme_id(), "github-light");
    });
}

#[test]
fn canceling_a_draft_restores_ui_typography_source() {
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);

    cx.update_entity(&app, |app, cx| {
        app.sync_component_theme(cx);
        let original_family = app.gpui_ui_font().family;
        let original_size = app.settings.summary().ui_font_size;

        app.begin_settings_draft(cx);
        app.update_ui_font_family("Noto Sans", cx);
        app.set_ui_font_size_from_input(20, cx);

        assert_eq!(app.gpui_ui_font().family, "Noto Sans");
        assert_eq!(app.settings.summary().ui_font_size, 20);

        app.cancel_settings(cx);

        assert_eq!(app.gpui_ui_font().family, original_family);
        assert_eq!(app.settings.summary().ui_font_size, original_size);
    });
}

#[test]
fn native_window_material_preview_cancels_and_apply_persists_independent_opacity() {
    use nyaterm_core::models::window_material::WindowMaterial;
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    cx.update_entity(&app, |app, cx| {
        app.begin_settings_draft(cx);
        app.set_window_material(WindowMaterial::Blurred, cx);
        app.set_window_background_opacity(35, cx);
        assert_eq!(
            app.settings.summary().window_material,
            WindowMaterial::Blurred
        );
        assert_eq!(app.settings.summary().window_background_opacity, 35);
        assert!(app.settings_draft_dirty());
        let stored = app
            .store_blocking_client()
            .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                store.load_app_settings_summary()
            })
            .unwrap();
        assert_eq!(stored.window_material, WindowMaterial::Opaque);
        app.cancel_settings(cx);
        assert_eq!(
            app.settings.summary().window_material,
            WindowMaterial::Opaque
        );
        assert_eq!(app.settings.summary().window_background_opacity, 20);
        app.begin_settings_draft(cx);
        app.set_window_material(WindowMaterial::Transparent, cx);
        app.set_window_background_opacity(0, cx);
        app.apply_settings_draft(false, cx);
    });
    cx.run_until_parked();
    cx.update_entity(&app, |app, cx| {
        let stored = app
            .store_blocking_client()
            .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                store.load_app_settings_summary()
            })
            .unwrap();
        assert_eq!(stored.window_material, WindowMaterial::Transparent);
        assert_eq!(stored.window_background_opacity, 0);
        assert_eq!(stored.background_content_opacity, 82);
        app.cancel_settings(cx);
    });
}

#[test]
fn window_decorations_preview_cancels_and_apply_persists() {
    use nyaterm_core::models::window_decoration::WindowDecoration;

    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    app.update(&mut cx, |app, cx| {
        app.begin_settings_draft(cx);
        app.set_window_decorations(WindowDecoration::Client, cx);
        assert!(app.settings.draft_dirty_domains().is_empty());
        app.set_window_decorations(WindowDecoration::Server, cx);
        assert_eq!(
            app.window_decoration_preview(),
            Some(WindowDecoration::Server)
        );
        assert!(app.settings_draft_dirty());
        let stored = app
            .store_blocking_client()
            .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                store.load_app_settings_summary()
            })
            .unwrap();
        assert_eq!(stored.window_decorations, WindowDecoration::Client);
        app.cancel_settings(cx);
        assert_eq!(
            app.settings.summary().window_decorations,
            WindowDecoration::Client
        );
        assert!(app.window_decoration_preview().is_none());
        app.begin_settings_draft(cx);
        app.set_window_decorations(WindowDecoration::Server, cx);
        app.apply_settings_draft(false, cx);
    });
    cx.run_until_parked();
    app.update(&mut cx, |app, cx| {
        let stored = app
            .store_blocking_client()
            .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                store.load_app_settings_summary()
            })
            .unwrap();
        assert_eq!(stored.window_decorations, WindowDecoration::Server);
        app.cancel_settings(cx);
    });
}

#[test]
fn invalid_settings_actions_preserve_both_drafts_without_starting_a_theme_save() {
    use crate::features::settings::theme_designer::ThemeIntent;

    for close in [false, true] {
        for edit_theme in [false, true] {
            let mut cx = TestAppContext::single();
            let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
            let app = app(&mut cx);
            app.update(&mut cx, |app, cx| {
                app.open_page(crate::models::NavItem::Settings, cx);
                if edit_theme {
                    app.theme_designer_action(ThemeIntent::Copy("dracula".into()), cx);
                    assert!(app.save_theme_designer(None, cx));
                }
            });
            finish_theme_jobs(&app, &mut cx);
            let (original_settings, original_cloud) = stored_settings_and_cloud(&app, &mut cx);
            let (theme_draft, error) = app.update(&mut cx, |app, cx| {
                if edit_theme {
                    app.edit_theme_designer("primary", "#123456".into(), cx);
                }
                stage_invalid_cloud_draft(app, cx);
                let theme_draft = app.settings.theme_designer().draft.clone();
                let error = app.pending_settings_validation_error().unwrap();
                if close {
                    app.confirm_settings_draft(cx);
                } else {
                    app.apply_settings_draft(false, cx);
                }
                assert_eq!(app.settings.store_status().message, error);
                assert!(app.shell.status().contains(&error));
                assert!(app.settings.theme_designer().pending.is_none());
                assert!(!app.settings.theme_designer().submitting);
                (theme_draft, error)
            });
            cx.run_until_parked();
            let (saved_settings, saved_cloud) = stored_settings_and_cloud(&app, &mut cx);
            assert_eq!(saved_settings, original_settings);
            assert!(
                saved_cloud == original_cloud,
                "cloud configuration must not be saved"
            );
            app.read_with(&cx, |app, _| {
                assert!(app.settings_tab_is_open());
                assert!(app.settings.has_settings_draft());
                assert!(app.settings_draft_dirty());
                assert_eq!(app.cloud_sync.settings().webdav.endpoint, "   ");
                assert!(app.settings.master_password().enabled);
                assert!(!app.settings.master_password().draft.is_empty());
                assert!(app.settings.theme_designer().draft == theme_draft);
                assert_eq!(app.settings.theme_designer().dirty(), edit_theme);
                assert_eq!(app.pending_settings_validation_error(), Some(error));
            });
        }
    }
}

#[test]
fn theme_save_resumes_valid_apply_and_confirm_intents() {
    use crate::features::settings::theme_designer::ThemeIntent;

    for close in [false, true] {
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx);
        app.update(&mut cx, |app, cx| {
            app.open_page(crate::models::NavItem::Settings, cx);
            app.set_header_status_mode(HeaderStatusMode::Host, cx);
            app.theme_designer_action(ThemeIntent::Copy("dracula".into()), cx);
            app.edit_theme_designer("primary", "#123456".into(), cx);
            if close {
                app.confirm_settings_draft(cx);
            } else {
                app.apply_settings_draft(false, cx);
            }
            assert_eq!(
                app.settings.theme_designer().pending,
                Some(ThemeIntent::Apply(close))
            );
            app.resolve_theme_designer_pending(Some(true), cx);
        });
        finish_theme_jobs(&app, &mut cx);
        finish_settings_apply(&app, &mut cx);
        let (saved, _) = stored_settings_and_cloud(&app, &mut cx);
        assert_eq!(saved.ui_header_status_mode, "host");
        assert_eq!(saved.custom_themes.available()[0].colors.primary, "#123456");
        app.read_with(&cx, |app, _| {
            assert_eq!(app.settings_tab_is_open(), !close);
            assert!(!app.settings_draft_dirty());
            assert!(!app.settings.theme_designer().dirty());
            assert!(app.settings.theme_designer().pending.is_none());
            assert!(!app.settings.theme_designer().submitting);
        });
    }
}

#[test]
fn theme_only_actions_do_not_validate_unchanged_ordinary_settings() {
    use crate::features::settings::theme_designer::ThemeIntent;

    for invalid_baseline in [false, true] {
        for close in [false, true] {
            let mut cx = TestAppContext::single();
            let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
            let app = app(&mut cx);
            app.update(&mut cx, |app, cx| {
                if invalid_baseline {
                    app.cloud_sync.toggle_enabled();
                }
                app.open_page(crate::models::NavItem::Settings, cx);
                assert!(!app.settings_draft_dirty());
                assert_eq!(
                    app.pending_settings_validation_error().is_some(),
                    invalid_baseline
                );
                app.theme_designer_action(ThemeIntent::Copy("dracula".into()), cx);
                if close {
                    app.confirm_settings_draft(cx);
                } else {
                    app.apply_settings_draft(false, cx);
                }
                assert_eq!(
                    app.settings.theme_designer().pending,
                    Some(ThemeIntent::Apply(close))
                );
                app.resolve_theme_designer_pending(Some(true), cx);
            });
            finish_theme_jobs(&app, &mut cx);
            finish_settings_apply(&app, &mut cx);
            let (saved, cloud) = stored_settings_and_cloud(&app, &mut cx);
            assert_eq!(saved.custom_themes.available().len(), 1);
            assert!(
                !cloud.enabled,
                "unchanged cloud configuration must not be persisted"
            );
            app.read_with(&cx, |app, _| {
                assert_eq!(app.settings_tab_is_open(), !close);
                assert!(!app.settings.theme_designer().dirty());
            });
        }
    }
}

#[test]
fn explicit_theme_save_still_succeeds_with_an_invalid_ordinary_draft() {
    use crate::features::settings::theme_designer::ThemeIntent;

    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    let (original, original_cloud) = stored_settings_and_cloud(&app, &mut cx);
    app.update(&mut cx, |app, cx| {
        app.open_page(crate::models::NavItem::Settings, cx);
        stage_invalid_cloud_draft(app, cx);
        app.theme_designer_action(ThemeIntent::Copy("dracula".into()), cx);
        assert!(app.save_theme_designer(None, cx));
    });
    finish_theme_jobs(&app, &mut cx);
    let (saved, cloud) = stored_settings_and_cloud(&app, &mut cx);
    assert_eq!(saved.custom_themes.available().len(), 1);
    assert_eq!(saved.has_master_password, original.has_master_password);
    assert!(cloud == original_cloud);
    app.read_with(&cx, |app, _| {
        assert!(app.settings_tab_is_open());
        assert!(app.settings_draft_dirty());
        assert!(app.pending_settings_validation_error().is_some());
        assert!(!app.settings.theme_designer().dirty());
    });
}

#[test]
fn theme_browsing_is_local_and_saved_themes_survive_settings_cancel() {
    use crate::features::settings::theme_designer::ThemeIntent;
    use nyaterm_core::themes::management::ThemeApplyTarget;
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    let original = cx.update_entity(&app, |app, cx| {
        let original = app.settings.summary().clone();
        app.begin_settings_draft(cx);
        app.settings.set_terminal_font_size(27);
        app.theme_designer_action(ThemeIntent::Toggle, cx);
        assert!(!app.settings.theme_designer().dirty());
        app.theme_designer_action(ThemeIntent::Select("dracula".into()), cx);
        assert_eq!(app.settings.summary().theme, original.theme);
        app.theme_designer_action(ThemeIntent::Copy("dracula".into()), cx);
        app.edit_theme_designer("primary", "#123456".into(), cx);
        assert!(app.save_theme_designer(Some(ThemeApplyTarget::BothFollowUi), cx));
        assert_eq!(app.settings.summary().theme, original.theme);
        original
    });
    finish_theme_jobs(&app, &mut cx);
    let id = cx.update_entity(&app, |app, cx| {
        let id = app.settings.summary().theme.clone();
        assert_eq!(app.theme_palette().primary, 0x123456);
        assert_eq!(app.settings.summary().terminal_theme, None);
        assert_eq!(app.settings.summary().terminal_font_size, 27);
        assert!(app.settings_draft_dirty());
        app.cancel_settings(cx);
        assert_eq!(app.settings.summary().theme, id);
        assert_eq!(
            app.settings.summary().terminal_font_size,
            original.terminal_font_size
        );
        id
    });
    let saved = cx.update_entity(&app, |app, _| {
        app.store_blocking_client()
            .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                store.load_app_settings_summary()
            })
            .unwrap()
    });
    assert_eq!(saved.theme, id);
    assert_eq!(saved.terminal_font_size, original.terminal_font_size);
    assert_eq!(
        saved.custom_themes.resolve(&id).unwrap().colors.primary,
        "#123456"
    );
}

#[test]
fn saving_an_active_theme_refreshes_it_without_committing_other_settings() {
    use crate::features::settings::theme_designer::ThemeIntent;
    use nyaterm_core::themes::management::ThemeApplyTarget;
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    cx.update_entity(&app, |app, cx| {
        app.begin_settings_draft(cx);
        app.theme_designer_action(ThemeIntent::Copy("github-dark".into()), cx);
        assert!(app.save_theme_designer(Some(ThemeApplyTarget::Ui), cx));
    });
    finish_theme_jobs(&app, &mut cx);
    cx.update_entity(&app, |app, cx| {
        app.edit_theme_designer("primary", "#abcdef".into(), cx);
        assert!(app.save_theme_designer(None, cx));
    });
    finish_theme_jobs(&app, &mut cx);
    cx.update_entity(&app, |app, cx| {
        assert_eq!(app.theme_palette().primary, 0xabcdef);
        assert_eq!(app.terminal_theme_palette().primary, 0xabcdef);
        assert!(!app.settings_draft_dirty());
        app.settings.set_terminal_font_size(29);
        app.save_appearance_settings(cx);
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
    assert_eq!(saved.terminal_font_size, 29);
    assert_eq!(
        saved
            .custom_themes
            .resolve(&saved.theme)
            .unwrap()
            .colors
            .primary,
        "#abcdef"
    );
}

#[test]
fn theme_conflicts_preserve_edits_and_do_not_apply_the_theme() {
    use crate::features::settings::theme_designer::ThemeIntent;
    use nyaterm_core::themes::management::ThemeApplyTarget;
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    cx.update_entity(&app, |app, cx| {
        app.begin_settings_draft(cx);
        app.theme_designer_action(ThemeIntent::Copy("github-dark".into()), cx);
        app.edit_theme_designer("primary", "#123456".into(), cx);
        app.store_blocking_client()
            .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                let mut settings = store.load_app_settings_summary()?;
                settings.theme = "dracula".into();
                store.save_appearance_settings(&settings)
            })
            .unwrap();
        assert!(app.save_theme_designer(Some(ThemeApplyTarget::Ui), cx));
        assert!(!app.save_theme_designer(Some(ThemeApplyTarget::Ui), cx));
        app.theme_designer_action(ThemeIntent::Toggle, cx);
        assert!(app.settings.theme_designer().open);
    });
    finish_theme_jobs(&app, &mut cx);
    cx.update_entity(&app, |app, _| {
        assert!(app.settings.theme_designer().dirty());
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
        assert!(!app.settings.theme_designer().message.is_empty());
        assert!(app.settings.summary().custom_themes.available().is_empty());
    });
}

#[test]
fn unsaved_theme_transition_can_continue_discard_or_save_before_leaving() {
    use crate::features::settings::theme_designer::ThemeIntent;
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    cx.update_entity(&app, |app, cx| {
        app.begin_settings_draft(cx);
        app.theme_designer_action(ThemeIntent::Copy("github-dark".into()), cx);
        app.theme_designer_action(ThemeIntent::Toggle, cx);
        assert_eq!(
            app.settings.theme_designer().pending,
            Some(ThemeIntent::Toggle)
        );
        app.resolve_theme_designer_pending(None, cx);
        assert!(app.settings.theme_designer().dirty());
        app.theme_designer_action(ThemeIntent::Toggle, cx);
        app.resolve_theme_designer_pending(Some(false), cx);
        assert!(!app.settings.theme_designer().open);
        app.theme_designer_action(ThemeIntent::Copy("github-dark".into()), cx);
        app.edit_theme_designer("primary", "#abcdef".into(), cx);
        app.theme_designer_action(ThemeIntent::Toggle, cx);
        app.resolve_theme_designer_pending(Some(true), cx);
        assert!(app.settings.theme_designer().open);
    });
    finish_theme_jobs(&app, &mut cx);
    cx.update_entity(&app, |app, _| {
        assert!(!app.settings.theme_designer().open);
        assert_eq!(
            app.settings.summary().custom_themes.available()[0]
                .colors
                .primary,
            "#abcdef"
        );
    });
}

#[test]
fn deleting_an_active_theme_requires_confirmation_and_preserves_unrelated_drafts() {
    use crate::features::settings::theme_designer::ThemeIntent;
    use nyaterm_core::themes::management::ThemeApplyTarget;
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx);
    cx.update_entity(&app, |app, cx| {
        app.begin_settings_draft(cx);
        app.theme_designer_action(ThemeIntent::Copy("github-dark".into()), cx);
        assert!(app.save_theme_designer(Some(ThemeApplyTarget::BothFollowUi), cx));
    });
    finish_theme_jobs(&app, &mut cx);
    cx.update_entity(&app, |app, cx| {
        let id = app.settings.summary().theme.clone();
        app.settings.set_terminal_font_size(28);
        app.theme_designer_action(ThemeIntent::Delete, cx);
        assert!(app.settings.theme_designer().delete_confirmation);
        assert!(app.settings.summary().custom_themes.resolve(&id).is_some());
        app.settings.theme_designer_mut().delete_confirmation = false;
        assert!(app.settings.summary().custom_themes.resolve(&id).is_some());
        app.theme_designer_action(ThemeIntent::Delete, cx);
        app.confirm_theme_delete(cx);
    });
    finish_theme_jobs(&app, &mut cx);
    cx.update_entity(&app, |app, cx| {
        assert_eq!(app.settings.summary().theme, "github-dark");
        assert_eq!(app.settings.summary().terminal_theme, None);
        assert!(app.settings.summary().custom_themes.available().is_empty());
        assert_eq!(app.settings.summary().terminal_font_size, 28);
        app.cancel_settings(cx);
        assert!(app.settings.summary().custom_themes.available().is_empty());
    });
}
