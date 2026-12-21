use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
use crate::features::NyaTermApp;
use crate::features::pages::settings::panel::SettingsPanel;
use crate::models::{AiActionListKind, NavItem, SettingsTab};
use crate::test_support::TestConfigDir;
use gpui::{
    App, AppContext as _, Bounds, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, Styled as _, WindowBounds, WindowOptions, div, px, size,
};
use nyaterm_core::{AppRuntime, RuntimeMode};
use std::time::Duration;

/// Show only the keyword highlight section of the settings page.
struct KeywordSectionHost {
    panel: Entity<SettingsPanel>,
}

impl Render for KeywordSectionHost {
    fn render(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl IntoElement {
        let section = self.panel.update(cx, |panel, cx| {
            panel.content_width = f32::from(window.viewport_size().width);
            panel
                .keyword_highlights_settings_section(cx)
                .into_any_element()
        });
        // The built-in rules fill the page, so the viewport is anchored to
        // the bottom of the section where the custom rules live.
        div()
            .id("keyword-section-viewport")
            .relative()
            .h(px(1000.))
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .child(section),
            )
    }
}

/// Render every settings category plus narrow, light and high-contrast layouts.
#[test]
#[ignore = "native settings visual fixture; run alone with NYATERM_SETTINGS_PROBE_OUTPUT"]
fn settings_layout_native_probe() {
    crate::preload_i18n().unwrap();
    let output = std::env::var("NYATERM_SETTINGS_PROBE_OUTPUT").unwrap();
    let root = TestConfigDir::new("nyaterm-settings-layout-probe");
    let path = root.path().to_path_buf();
    gpui_platform::application()
        .with_assets(crate::test_support::ProbeAssets::new())
        .run(move |cx: &mut App| {
            let runtime = AppRuntime::from_parts_for_test(
                RuntimeMode::Portable,
                path.clone(),
                path.join("config"),
                path.join("logs"),
                path.join("cache"),
                None,
            );
            let stores = UiStoreHandles {
                startup_restore: cx.new(|_| StartupRestoreStore::default()),
                overlays: cx.new(|_| OverlayStore::default()),
            };
            let app = cx.new(|cx| NyaTermApp::new(runtime, stores, cx));
            app.update(cx, |app, cx| {
                app.open_page(NavItem::Settings, cx);
                app.sync_component_theme(cx);
            });
            cx.spawn(async move |cx| {
                let host_app = app.clone();
                let window = cx.update(|cx| {
                    cx.open_window_sync(
                        WindowOptions {
                            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                None,
                                size(px(1280.), px(960.)),
                                cx,
                            ))),
                            show: true,
                            focus: false,
                            ..Default::default()
                        },
                        move |window, cx| {
                            let panel = host_app.read(cx).settings_panel.clone();
                            cx.new(|cx| nyaterm_ui::nya_root(panel, window, cx))
                        },
                    )
                    .unwrap()
                });
                let tabs = [
                    SettingsTab::General,
                    SettingsTab::Appearance,
                    SettingsTab::Interaction,
                    SettingsTab::Keybindings,
                    SettingsTab::TerminalGeneral,
                    SettingsTab::Search,
                    SettingsTab::Translation,
                    SettingsTab::RemoteMonitoring,
                    SettingsTab::AiGeneral,
                    SettingsTab::AiModels,
                    SettingsTab::AiAgents,
                    SettingsTab::AiRules,
                    SettingsTab::Transfer,
                    SettingsTab::Security,
                    SettingsTab::SyncBackup,
                ];
                let cases = tabs
                    .into_iter()
                    .map(|tab| (tab, 1280., "github-dark", "zh-CN"))
                    .chain([
                        (SettingsTab::General, 395., "github-dark", "en"),
                        (SettingsTab::Keybindings, 395., "github-dark", "fr"),
                        (SettingsTab::AiAgents, 395., "github-dark", "fr"),
                        (SettingsTab::AiRules, 395., "github-dark", "zh-CN"),
                        (SettingsTab::AiRules, 760., "github-light", "en"),
                        (SettingsTab::AiRules, 1024., "nya-high-contrast", "en"),
                        (SettingsTab::SyncBackup, 395., "github-dark", "fr"),
                        (SettingsTab::AiModels, 640., "github-light", "en"),
                        (SettingsTab::Appearance, 640., "github-dark", "fr"),
                        (SettingsTab::Interaction, 395., "github-dark", "fr"),
                        (SettingsTab::Interaction, 1600., "github-light", "en"),
                        (SettingsTab::General, 1600., "github-light", "en"),
                        (SettingsTab::General, 1024., "nya-high-contrast", "en"),
                    ]);
                for (tab, width, theme, locale) in cases {
                    cx.update(|cx| {
                        app.update(cx, |app, cx| {
                            app.update_ui_language(locale, cx);
                            app.update_appearance_theme(theme, cx);
                            if tab == SettingsTab::AiModels
                                && !app
                                    .ai
                                    .pending_settings()
                                    .provider_credentials
                                    .iter()
                                    .any(|provider| provider.enabled)
                            {
                                for _ in 0..3 {
                                    app.add_ai_provider_preset(
                                        nyaterm_core::AiProviderKind::OpenaiCompatible,
                                        cx,
                                    );
                                }
                            }
                            app.focus_settings_tab(tab, cx);
                            if tab == SettingsTab::AiRules && width != 1280. {
                                let id =
                                    app.ai.pending_settings().terminal_ai_actions[0].id.clone();
                                if app.ai.action_editor().expanded(AiActionListKind::Terminal)
                                    != Some(id.as_str())
                                {
                                    app.ai.toggle_settings_action_editor(
                                        AiActionListKind::Terminal,
                                        &id,
                                    );
                                }
                            }
                            app.flush_settings_panel_snapshots(cx);
                        })
                    });
                    cx.update_window(window.into(), |_, window, _| {
                        window.resize(size(px(width), px(960.)));
                    })
                    .unwrap();
                    cx.background_executor()
                        .timer(Duration::from_millis(600))
                        .await;
                    let image = cx
                        .update_window(window.into(), |_, window, cx| {
                            let _ = window.draw(cx);
                            window.render_to_image().unwrap()
                        })
                        .unwrap();
                    let file = std::path::Path::new(&output)
                        .join(format!("settings-{tab:?}-{width}-{theme}-{locale}.png"));
                    cx.background_executor()
                        .spawn(async move {
                            crate::test_support::save_screenshot(image, file).unwrap();
                        })
                        .await;
                }
                for (width, theme, locale, query, jump) in [
                    (1280., "github-dark", "zh-CN", "字体", false),
                    (395., "github-dark", "fr", "proxy", false),
                    (640., "github-dark", "fr", "font", false),
                    (1600., "github-light", "en", "font", false),
                    (1280., "github-dark", "zh-CN", "终端字体系列", true),
                ] {
                    cx.update(|cx| {
                        app.update(cx, |app, cx| {
                            app.update_ui_language(locale, cx);
                            app.update_appearance_theme(theme, cx);
                            app.focus_settings_tab(SettingsTab::General, cx);
                            app.flush_settings_panel_snapshots(cx);
                        })
                    });
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    cx.update(|cx| {
                        let panel = app.read(cx).settings_panel.clone();
                        panel.update(cx, |panel, cx| {
                            panel.search.input.update(cx, |input, cx| {
                                input.set_content_silent(query, cx);
                                cx.emit(nyaterm_ui::NyaInputEvent::Changed(query.into()));
                            });
                        });
                    });
                    cx.update_window(window.into(), |_, window, _| {
                        window.resize(size(px(width), px(960.)))
                    })
                    .unwrap();
                    cx.background_executor()
                        .timer(Duration::from_millis(600))
                        .await;
                    if jump {
                        cx.update_window(window.into(), |_, window, cx| {
                            let panel = app.read(cx).settings_panel.clone();
                            panel.update(cx, |panel, cx| panel.focus_global_search(window, cx));
                        })
                        .unwrap();
                        cx.background_executor()
                            .timer(Duration::from_millis(100))
                            .await;
                        cx.update_window(window.into(), |_, window, cx| {
                            window.dispatch_event(
                                gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
                                    keystroke: gpui::Keystroke::parse("enter").unwrap(),
                                    is_held: false,
                                    prefer_character_input: false,
                                }),
                                cx,
                            );
                        })
                        .unwrap();
                        for _ in 0..40 {
                            // Xvfb may throttle an unfocused window; still run native layout
                            // so deferred anchor measurements can complete before capture.
                            cx.update_window(window.into(), |_, window, cx| {
                                let _ = window.draw(cx);
                            })
                            .unwrap();
                            cx.background_executor()
                                .timer(Duration::from_millis(50))
                                .await;
                            if cx.update(|cx| {
                                app.read(cx)
                                    .settings_panel
                                    .read(cx)
                                    .search
                                    .page_scroll
                                    .offset()
                                    .y
                                    < px(0.)
                            }) {
                                break;
                            }
                        }
                    }
                    let image = cx
                        .update_window(window.into(), |_, window, cx| {
                            let panel = app.read(cx).settings_panel.read(cx);
                            assert_eq!(panel.search.active(), !jump);
                            if jump {
                                assert_eq!(
                                    app.read(cx).shell.settings_active_tab(),
                                    SettingsTab::Appearance
                                );
                                assert!(
                                    panel.search.page_scroll.offset().y < px(0.),
                                    "search must scroll to the deep font setting"
                                );
                            } else {
                                assert!(panel.search.result_count() > 0);
                            }
                            let _ = window.draw(cx);
                            window.render_to_image().unwrap()
                        })
                        .unwrap();
                    let suffix = if jump { "-jump" } else { "" };
                    let file = std::path::Path::new(&output).join(format!(
                        "settings-global-search-{width}-{locale}{suffix}.png"
                    ));
                    cx.background_executor()
                        .spawn(async move {
                            crate::test_support::save_screenshot(image, file).unwrap();
                        })
                        .await;
                }
                cx.update(|cx| {
                    app.update(cx, |app, cx| {
                        app.update_ui_language("zh-CN", cx);
                        app.update_appearance_theme("github-dark", cx);
                        app.focus_settings_tab(SettingsTab::General, cx);
                        app.flush_settings_panel_snapshots(cx);
                        app.settings_panel.update(cx, |panel, cx| {
                            panel.connection_types_collapsed = true;
                            cx.notify();
                        });
                    })
                });
                cx.update_window(window.into(), |_, window, _| {
                    window.resize(size(px(1600.), px(960.)))
                })
                .unwrap();
                cx.background_executor()
                    .timer(Duration::from_millis(600))
                    .await;
                let image = cx
                    .update_window(window.into(), |_, window, cx| {
                        let _ = window.draw(cx);
                        window.render_to_image().unwrap()
                    })
                    .unwrap();
                let file = std::path::Path::new(&output).join("settings-General-collapsed.png");
                cx.background_executor()
                    .spawn(async move {
                        crate::test_support::save_screenshot(image, file).unwrap();
                    })
                    .await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    drop(root);
}

#[test]
#[ignore = "native settings visual fixture; run alone with NYATERM_SETTINGS_PROBE_OUTPUT"]
fn keyword_highlight_settings_native_probe() {
    crate::preload_i18n().unwrap();
    let output = std::env::var("NYATERM_SETTINGS_PROBE_OUTPUT").unwrap();
    let locale =
        std::env::var("NYATERM_SETTINGS_PROBE_LOCALE").unwrap_or_else(|_| "en".to_string());
    let root = TestConfigDir::new("nyaterm-settings-keyword-probe");
    let path = root.path().to_path_buf();
    gpui_platform::application()
        // The probe renders with the very asset source the application
        // uses, so an icon the shell cannot resolve shows up as the blank
        // button it really is.
        .with_assets(crate::test_support::ProbeAssets::new())
        .run(move |cx: &mut App| {
            let runtime = AppRuntime::from_parts_for_test(
                RuntimeMode::Portable,
                path.clone(),
                path.join("config"),
                path.join("logs"),
                path.join("cache"),
                None,
            );
            let stores = UiStoreHandles {
                startup_restore: cx.new(|_| StartupRestoreStore::default()),
                overlays: cx.new(|_| OverlayStore::default()),
            };
            let app = cx.new(|cx| NyaTermApp::new(runtime, stores, cx));
            app.update(cx, |app, cx| {
                app.open_page(NavItem::Settings, cx);
                app.focus_settings_tab(SettingsTab::TerminalGeneral, cx);
                let mut config = app.settings.keyword_config().clone();
                config.enabled = true;
                config.rules = vec![nyaterm_core::KeywordHighlightRule {
                    id: "rule-1".into(),
                    name: "Errors".into(),
                    patterns: vec!["ERROR".into(), "WARN".into()],
                    ..Default::default()
                }];
                app.settings.replace_keyword_config(config);
                app.expand_keyword_highlight_rule("rule-1".into(), cx);
                app.request_settings_panel_refresh(cx);
                app.flush_settings_panel_snapshots(cx);
                app.sync_component_theme(cx);
                // The app applies the language of its settings, so the probe
                // switches the catalog afterwards.
                nyaterm_i18n::apply_locale(&locale);
            });

            cx.spawn(async move |cx| {
                let app = app.clone();
                let window = cx.update(|cx| {
                    cx.open_window_sync(
                        WindowOptions {
                            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                                None,
                                size(px(900.), px(1200.)),
                                cx,
                            ))),
                            show: true,
                            focus: false,
                            ..Default::default()
                        },
                        move |window, cx| {
                            let panel = app.read(cx).settings_panel.clone();
                            let host = cx.new(|_| KeywordSectionHost { panel });
                            cx.new(|cx| nyaterm_ui::nya_root(host, window, cx))
                        },
                    )
                    .unwrap()
                });
                cx.background_executor()
                    .timer(Duration::from_millis(600))
                    .await;

                let image = cx
                    .update_window(window.into(), |_, window, cx| {
                        let _ = window.draw(cx);
                        window.render_to_image().unwrap()
                    })
                    .unwrap();
                let file = std::path::Path::new(&output).join("settings-keyword-match-options.png");
                cx.background_executor()
                    .spawn(async move {
                        crate::test_support::save_screenshot(image, file).unwrap();
                    })
                    .await;

                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    drop(root);
}
