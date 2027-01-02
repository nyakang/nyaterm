mod font_drag;

use super::SettingsPanel;
use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
use crate::features::NyaTermApp;
use crate::features::pages::settings::inputs::ALL_SETTINGS_TABS;
use crate::models::{AiActionEditorField, AiActionListKind, NavItem, SettingsTab};
use crate::test_support::TestConfigDir;
use gpui::{
    AppContext as _, Entity, IntoElement, Modifiers, ParentElement as _, Render, Styled as _,
    TestAppContext, VisualTestContext, div, prelude::FluentBuilder as _, px,
};
use nyaterm_core::{AppRuntime, RuntimeMode};
use std::path::Path;

fn app(cx: &mut TestAppContext, root: &Path) -> Entity<NyaTermApp> {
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
    cx.new(|cx| NyaTermApp::new(runtime, stores, cx))
}

#[test]
fn agent_executable_picker_updates_draft_and_input_and_ignores_cancelled_or_stale_choices() {
    let dir = TestConfigDir::new("nyaterm-agent-path-picker");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, dir.path());
    cx.update_entity(&app, |app, cx| {
        app.open_page(NavItem::Settings, cx);
        app.focus_settings_tab(SettingsTab::AiAgents, cx);
    });
    let selected = dir.path().join("adapter with spaces.cmd");
    for response in [Some(vec![selected.clone()]), None] {
        cx.update_entity(&app, |app, cx| {
            app.choose_acp_executable("builtin-codex".into(), cx);
        });
        cx.platform().simulate_path_prompt_response(|options| {
            assert!(options.files);
            assert!(!options.directories && !options.multiple);
            response
        });
        cx.run_until_parked();
        cx.update_entity(&app, |app, cx| {
            let pending = app.ai.pending_settings();
            let profile = nyaterm_core::ai::external_agents::profiles(&pending)
                .iter()
                .find(|profile| profile.id == "builtin-codex")
                .unwrap();
            assert_eq!(profile.executable, selected.to_str().unwrap());
            assert!(app.ai.agent_editor_view().dirty.contains("builtin-codex"));
            app.flush_settings_panel_snapshots(cx);
            let panel = app.settings_panel.read(cx);
            assert_eq!(
                panel
                    .snapshot()
                    .unwrap()
                    .text_inputs
                    .get("ai.agent.builtin-codex.executable")
                    .unwrap()
                    .read(cx)
                    .value(cx),
                selected.to_str().unwrap()
            );
        });
    }
    for action in ["edit", "reset", "delete", "close"] {
        cx.update_entity(&app, |app, cx| {
            app.choose_acp_executable("builtin-codex".into(), cx);
            match action {
                "edit" => {
                    app.edit_acp_profile("builtin-codex", "executable", "newer-choice".into(), cx)
                }
                "reset" => app.ai.close_settings_editors(),
                "delete" => app.edit_acp_profile("builtin-codex", "delete", String::new(), cx),
                "close" => app.cancel_settings(cx),
                _ => unreachable!(),
            }
        });
        let expected = app.read_with(&cx, |app, _| app.ai.pending_settings());
        cx.platform()
            .simulate_path_prompt_response(|_| Some(vec![dir.path().join("late-choice")]));
        cx.run_until_parked();
        app.read_with(&cx, |app, _| {
            assert_eq!(app.ai.pending_settings(), expected)
        });
    }
}

struct MainHost {
    app: Entity<NyaTermApp>,
    fill: bool,
}

impl Render for MainHost {
    fn render(
        &mut self,
        _window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl IntoElement {
        div()
            .w(px(360.))
            .h(px(720.))
            .when(self.fill, |host| host.size_full())
            .flex()
            .flex_col()
            .child(
                div().flex_1().min_h_0().overflow_hidden().child(
                    self.app
                        .read(cx)
                        .settings_panel
                        .clone()
                        .cached(crate::features::layout::cached_panel_style()),
                ),
            )
    }
}

struct PanelHost {
    panel: Entity<SettingsPanel>,
}

struct ResizablePanelHost {
    app: Entity<NyaTermApp>,
    width: f32,
}

struct SettingsBodyHost {
    panel: Entity<SettingsPanel>,
    width: f32,
}

impl Render for SettingsBodyHost {
    fn render(&mut self, _: &mut gpui::Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let body = self.panel.update(cx, |panel, cx| {
            panel.content_width = self.width;
            // Exercise provider cards without opening the credential editor.
            panel.ai.providers.selected_id = None;
            let snapshot = panel.snapshot.clone().unwrap();
            panel.settings_tab_content(&snapshot, false, cx)
        });
        div().w(px(self.width)).child(body)
    }
}

struct McpSetupHost {
    panel: Entity<SettingsPanel>,
    width: f32,
}

impl Render for McpSetupHost {
    fn render(&mut self, _: &mut gpui::Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let body = self.panel.update(cx, |panel, cx| {
            panel.content_width = self.width;
            panel.ai.agent_management.mcp_helper_path = Some(std::path::PathBuf::from(
                "/a long directory/with Unicode 猫/nyaterm-mcp",
            ));
            panel.ai.mcp_activity.open = true;
            div()
                .flex()
                .flex_col()
                .gap_3()
                .min_w_0()
                .child(panel.mcp_setup_content(cx))
                .child(panel.mcp_activity_content(cx))
        });
        div().w(px(self.width)).child(body)
    }
}

#[test]
fn mcp_setup_and_activity_controls_fit_narrow_settings_panes() {
    let dir = TestConfigDir::new("nyaterm-mcp-setup-layout");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, dir.path());
    cx.update_entity(&app, |app, cx| {
        app.sync_component_theme(cx);
        app.open_page(NavItem::Settings, cx);
        app.focus_settings_tab(SettingsTab::AiAgents, cx);
        app.flush_settings_panel_snapshots(cx);
    });
    let panel = cx.update_entity(&app, |app, _| app.settings_panel.clone());
    let (host, ref mut vcx) = cx.add_window_view(|_, _| McpSetupHost { panel, width: 280. });
    vcx.simulate_resize(gpui::size(px(1200.), px(3000.)));
    for width in [280., 519., 1050.] {
        host.update(vcx, |host, cx| {
            host.width = width;
            cx.notify();
        });
        for _ in 0..3 {
            vcx.run_until_parked();
            vcx.update(|window, cx| {
                window.refresh();
                _ = window.draw(cx);
            });
        }
        for id in [
            "ai-mcp-client",
            "ai-mcp-config-preview",
            "ai-mcp-activity-client",
            "ai-mcp-activity-target",
            "ai-mcp-activity-outcome",
        ] {
            let bounds = vcx
                .debug_bounds(id)
                .unwrap_or_else(|| panic!("{id} must be laid out at width {width}"));
            assert!(bounds.size.width > px(0.), "{id} at {width}");
            assert!(
                bounds.left() >= px(0.) && bounds.right() <= px(width),
                "{id} at {width}: {bounds:?}"
            );
        }
    }
}

#[test]
fn translation_settings_fit_narrow_panes_and_only_render_the_expanded_editor() {
    use crate::models::TranslateInputField;

    let dir = TestConfigDir::new("nyaterm-translation-settings-layout");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, dir.path());
    app.update(&mut cx, |app, cx| {
        app.sync_component_theme(cx);
        app.open_page(NavItem::Settings, cx);
        app.focus_settings_tab(SettingsTab::Translation, cx);
        app.flush_settings_panel_snapshots(cx);
    });
    let panel = app.read_with(&cx, |app, _| app.settings_panel.clone());
    let (host, ref mut vcx) = cx.add_window_view(|_, _| SettingsBodyHost {
        panel: panel.clone(),
        width: 640.,
    });
    vcx.simulate_resize(gpui::size(px(1200.), px(3000.)));
    let draw = |vcx: &mut VisualTestContext| {
        for _ in 0..3 {
            vcx.run_until_parked();
            vcx.update(|window, cx| {
                window.refresh();
                _ = window.draw(cx);
            });
        }
    };
    draw(vcx);
    let provider_ids = [
        "translation-provider-google",
        "translation-provider-microsoft",
        "translation-provider-deepl",
        "translation-provider-baidu",
        "translation-provider-ali",
        "translation-provider-youdao",
    ];
    for id in [
        "translation-editor-deepl",
        "translation-editor-baidu",
        "translation-editor-ali",
        "translation-editor-youdao",
    ] {
        assert!(vcx.debug_bounds(id).is_none());
    }
    for id in provider_ids {
        assert!(vcx.debug_bounds(id).is_some());
    }
    let expand = vcx.debug_bounds("translation-expand-baidu").unwrap();
    vcx.simulate_click(expand.center(), Modifiers::default());
    draw(vcx);
    let key = format!(
        "translation.input.{}",
        TranslateInputField::BaiduAppId.input_key()
    );
    let input = panel.read_with(vcx, |panel, _| panel.existing_text_input(&key).unwrap());
    vcx.update(|window, cx| {
        input.update(cx, |input, cx| input.focus_with_cursor_at_end(window, cx))
    });
    vcx.simulate_input("draft-app-id");
    draw(vcx);
    assert!(panel.read_with(vcx, |panel, _| panel.snapshot().unwrap().draft_dirty));
    let collapse = vcx.debug_bounds("translation-expand-baidu").unwrap();
    vcx.simulate_click(collapse.center(), Modifiers::default());
    draw(vcx);
    assert!(vcx.debug_bounds("translation-editor-baidu").is_none());
    let keystroke = gpui::Keystroke::parse("space").unwrap();
    vcx.simulate_event(gpui::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    vcx.simulate_event(gpui::KeyUpEvent { keystroke });
    draw(vcx);
    assert!(
        vcx.debug_bounds("translation-editor-baidu").is_some(),
        "collapse must restore keyboard focus to the disclosure"
    );
    assert_eq!(
        input.read_with(vcx, |input, cx| input.value(cx)),
        "draft-app-id"
    );
    for width in [280., 479., 480., 820., 1100.] {
        host.update(vcx, |host, cx| {
            host.width = width;
            cx.notify();
        });
        draw(vcx);
        let body = vcx.debug_bounds("translation-settings").unwrap();
        assert_eq!(body.size.width, px(width));
        assert_eq!(body.left(), px(0.));
        for id in provider_ids {
            let row = vcx.debug_bounds(id).unwrap();
            assert!(
                row.left() >= body.left() && row.right() <= body.right(),
                "provider at {width}: {row:?}"
            );
        }
        for id in [
            "translation-field-baidu-app-id",
            "translation-field-baidu-app-key",
            "translation-expand-baidu",
            "translation-expand-deepl",
            "translation-expand-ali",
            "translation-expand-youdao",
        ] {
            let bounds = vcx.debug_bounds(id).unwrap();
            assert!(
                bounds.size.width > px(0.)
                    && bounds.left() >= body.left()
                    && bounds.right() <= body.right(),
                "field at {width}: {bounds:?}"
            );
        }
    }
    let expand = vcx.debug_bounds("translation-expand-deepl").unwrap();
    vcx.simulate_click(expand.center(), Modifiers::default());
    draw(vcx);
    assert!(vcx.debug_bounds("translation-editor-baidu").is_none());
    assert!(vcx.debug_bounds("translation-editor-deepl").is_some());
    assert_eq!(
        input.read_with(vcx, |input, cx| input.value(cx)),
        "draft-app-id"
    );
}

#[test]
fn agent_cards_keep_switches_independent_and_restore_focus_when_collapsing_inputs() {
    let dir = TestConfigDir::new("nyaterm-agent-card-interactions");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, dir.path());
    cx.update_entity(&app, |app, cx| {
        app.sync_component_theme(cx);
        app.open_page(NavItem::Settings, cx);
        app.focus_settings_tab(SettingsTab::AiAgents, cx);
        app.flush_settings_panel_snapshots(cx);
    });
    let panel = cx.update_entity(&app, |app, _| app.settings_panel.clone());
    let (_, ref mut vcx) = cx.add_window_view(|_, _| SettingsBodyHost {
        panel: panel.clone(),
        width: 640.,
    });
    vcx.simulate_resize(gpui::size(px(900.), px(1100.)));
    for _ in 0..3 {
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            _ = window.draw(cx);
        });
    }
    assert!(
        vcx.debug_bounds("acp-profile-field-builtin-codex-name")
            .is_none()
    );
    assert!(
        vcx.debug_bounds("acp-status-builtin-codex").is_some(),
        "agent switch status label is rendered next to the switch"
    );
    let toggle = vcx.debug_bounds("acp-enabled-builtin-codex").unwrap();
    vcx.simulate_click(toggle.center(), Modifiers::default());
    vcx.run_until_parked();
    app.read_with(vcx, |app, _| {
        assert!(
            !app.ai
                .agent_editor_view()
                .expanded
                .contains("builtin-codex")
        )
    });
    let expand = vcx.debug_bounds("acp-expand-builtin-codex").unwrap();
    vcx.simulate_click(expand.center(), Modifiers::default());
    for _ in 0..3 {
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            _ = window.draw(cx);
        });
    }
    assert!(
        vcx.debug_bounds("acp-profile-field-builtin-codex-name")
            .is_some()
    );
    let input = panel.read_with(vcx, |panel, _| {
        panel
            .snapshot()
            .unwrap()
            .text_inputs
            .get("ai.agent.builtin-codex.name")
            .unwrap()
            .clone()
    });
    vcx.update(|window, cx| {
        input.update(cx, |input, cx| input.focus_with_cursor_at_end(window, cx));
    });
    vcx.simulate_input(" edited");
    vcx.run_until_parked();
    let value = input.read_with(vcx, |input, cx| input.value(cx));
    let collapse = vcx.debug_bounds("acp-expand-builtin-codex").unwrap();
    vcx.simulate_click(collapse.center(), Modifiers::default());
    for _ in 0..3 {
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            _ = window.draw(cx);
        });
    }
    assert!(
        vcx.debug_bounds("acp-profile-field-builtin-codex-name")
            .is_none()
    );
    vcx.update(|window, cx| {
        let focus = &panel.read(cx).agent_disclosure_focus[&("builtin-codex".into(), "expanded")];
        assert!(focus.is_focused(window));
        assert_eq!(input.read(cx).value(cx), value);
    });
    let expand = vcx.debug_bounds("acp-expand-builtin-codex").unwrap();
    vcx.simulate_click(expand.center(), Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(input.read_with(vcx, |input, cx| input.value(cx)), value);
}

#[test]
fn ai_settings_grids_follow_body_width_in_a_large_window() {
    let dir = TestConfigDir::new("nyaterm-settings-grid-width");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, dir.path());
    cx.update_entity(&app, |app, cx| {
        app.sync_component_theme(cx);
        app.open_page(NavItem::Settings, cx);
        for _ in 0..3 {
            app.add_ai_provider_preset(nyaterm_core::AiProviderKind::OpenaiCompatible, cx);
        }
        app.focus_settings_tab(SettingsTab::AiModels, cx);
        app.flush_settings_panel_snapshots(cx);
    });
    let panel = cx.update_entity(&app, |app, _| app.settings_panel.clone());
    let provider_selectors: Vec<&'static str> = panel.read_with(&cx, |panel, _| {
        panel
            .ai
            .config
            .provider_credentials
            .iter()
            .map(|credential| {
                &*Box::leak(format!("ai-provider-card-{}", credential.id).into_boxed_str())
            })
            .collect()
    });
    let (host, ref mut vcx) = cx.add_window_view(|_, _| SettingsBodyHost {
        panel: panel.clone(),
        width: 519.,
    });
    vcx.simulate_resize(gpui::size(px(1420.), px(960.)));
    for (width, columns) in [(519., 1), (520., 2), (799., 2), (800., 3)] {
        host.update(vcx, |host, cx| {
            host.width = width;
            cx.notify();
        });
        vcx.update(|window, cx| {
            _ = window.draw(cx);
        });
        vcx.run_until_parked();
        let first = vcx.debug_bounds(provider_selectors[0]).unwrap();
        let second = vcx.debug_bounds(provider_selectors[1]).unwrap();
        let third = vcx.debug_bounds(provider_selectors[2]).unwrap();
        assert_eq!(first.top() == second.top(), columns >= 2);
        assert_eq!(first.top() == third.top(), columns == 3);
        assert!(third.right() <= px(width));
    }
    for (tab, first, second, breakpoint) in [
        (
            SettingsTab::AiGeneral,
            "ai-general-context-field",
            "ai-general-timeout-field",
            f32::INFINITY,
        ),
        (
            SettingsTab::AiAgents,
            "acp-profile-field-builtin-codex-name",
            "acp-profile-field-builtin-codex-model",
            640.,
        ),
    ] {
        vcx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.focus_settings_tab(tab, cx);
                if tab == SettingsTab::AiAgents {
                    app.edit_acp_profile("builtin-codex", "expanded", String::new(), cx);
                }
                app.flush_settings_panel_snapshots(cx);
            });
        });
        for width in [360., 519., 639., 640., 1023., 1024.] {
            host.update(vcx, |host, cx| {
                host.width = width;
                cx.notify();
            });
            vcx.update(|window, cx| {
                _ = window.draw(cx);
            });
            vcx.run_until_parked();
            let first = vcx.debug_bounds(first).unwrap();
            let second = vcx.debug_bounds(second).unwrap();
            assert_eq!(
                first.top() == second.top(),
                width >= breakpoint,
                "{tab:?} at {width}"
            );
            assert!(second.right() <= px(width));
        }
    }
}

impl Render for ResizablePanelHost {
    fn render(&mut self, _: &mut gpui::Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        div().w(px(self.width)).h(px(720.)).flex().child(
            self.app
                .read(cx)
                .settings_panel
                .clone()
                .cached(crate::features::layout::cached_panel_style()),
        )
    }
}

#[test]
fn cached_settings_responds_to_pane_resize_without_window_resize() {
    let dir = TestConfigDir::new("nyaterm-settings-pane-resize");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, dir.path());
    cx.update_entity(&app, |app, cx| {
        app.sync_component_theme(cx);
        app.open_page(NavItem::Settings, cx);
        app.flush_settings_panel_snapshots(cx);
    });
    let (host, ref mut vcx) = cx.add_window_view(|_, _| ResizablePanelHost {
        app: app.clone(),
        width: 395.,
    });
    for (window_width, window_height) in [(1271., 877.), (1289., 919.), (1420., 960.)] {
        vcx.simulate_resize(gpui::size(px(window_width), px(window_height)));
        for (width, sidebar, padding) in [
            (395., 56., 32.),
            (639., 56., 32.),
            (640., 192., 48.),
            (1023., 192., 48.),
            (1024., 208., 48.),
            (395., 56., 32.),
        ] {
            host.update(vcx, |host, cx| {
                host.width = width;
                cx.notify();
            });
            for _ in 0..4 {
                draw(&app, vcx);
            }
            assert_eq!(
                vcx.debug_bounds("settings-sidebar").unwrap().size.width,
                px(sidebar)
            );
            vcx.update(|_, cx| {
                let panel = app.read(cx).settings_panel.read(cx);
                assert_eq!(panel.pane_width, width);
                assert_eq!(panel.content_width, (width - sidebar - padding).min(760.));
            });
            let before = vcx.update(|_, cx| paints(&app, cx));
            for _ in 0..3 {
                draw(&app, vcx);
            }
            assert_eq!(
                vcx.update(|_, cx| paints(&app, cx)),
                before,
                "stable measurements must not repaint the cached panel"
            );
        }
    }
}

impl Render for PanelHost {
    fn render(
        &mut self,
        _window: &mut gpui::Window,
        _cx: &mut gpui::Context<Self>,
    ) -> impl IntoElement {
        div().w(px(360.)).h(px(720.)).child(self.panel.clone())
    }
}

fn hosted(cx: &mut TestAppContext, root: &Path) -> (Entity<NyaTermApp>, VisualTestContext) {
    let app = app(cx, root);
    cx.update_entity(&app, |app, cx| {
        app.sync_component_theme(cx);
        app.open_page(NavItem::Settings, cx);
        app.flush_settings_panel_snapshots(cx);
    });
    let host_app = app.clone();
    let (_, mut vcx) = cx.add_window_view(move |_, _| MainHost {
        app: host_app.clone(),
        fill: false,
    });
    vcx.run_until_parked();
    for _ in 0..3 {
        draw(&app, &mut vcx);
    }
    (app, vcx)
}

fn draw(app: &Entity<NyaTermApp>, vcx: &mut VisualTestContext) {
    vcx.update(|window, cx| {
        app.update(cx, |_, cx| cx.notify());
        _ = window.draw(cx);
    });
    vcx.run_until_parked();
}

fn main_panel(app: &Entity<NyaTermApp>, cx: &mut gpui::App) -> Entity<SettingsPanel> {
    app.read(cx).settings_panel.clone()
}

fn paints(app: &Entity<NyaTermApp>, cx: &mut gpui::App) -> usize {
    app.read(cx).settings_panel.read(cx).paint_count
}

fn rebuilds(panel: &Entity<SettingsPanel>, cx: &mut gpui::App) -> usize {
    panel.read(cx).rebuild_count
}

fn click_footer(app: &Entity<NyaTermApp>, vcx: &mut VisualTestContext, selector: &'static str) {
    draw(app, vcx);
    let bounds = vcx
        .debug_bounds(selector)
        .expect("settings footer button is drawn");
    vcx.simulate_click(bounds.center(), Modifiers::default());
    draw(app, vcx);
}

#[test]
fn settings_footer_wraps_validation_and_keeps_actions_inside_narrow_panes() {
    let dir = TestConfigDir::new("nyaterm-settings-footer-layout");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, dir.path());
    cx.update_entity(&app, |app, cx| {
        app.sync_component_theme(cx);
        app.open_page(NavItem::Settings, cx);
        app.toggle_settings_master_password(cx);
        app.flush_settings_panel_snapshots(cx);
    });
    let (host, ref mut vcx) = cx.add_window_view(|_, _| ResizablePanelHost {
        app: app.clone(),
        width: 395.,
    });
    vcx.simulate_resize(gpui::size(px(1400.), px(900.)));
    for width in [300., 395., 639., 640., 1024., 1600.] {
        host.update(vcx, |host, cx| {
            host.width = width;
            cx.notify();
        });
        for _ in 0..4 {
            draw(&app, vcx);
        }
        let footer = vcx.debug_bounds("settings-footer").unwrap();
        let footer_content = vcx.debug_bounds("settings-footer-content").unwrap();
        if width >= 640. {
            let body = vcx.debug_bounds("settings-content-body").unwrap();
            assert_eq!(footer_content.left(), body.left());
            assert_eq!(footer_content.right(), body.right());
        }
        let status = vcx.debug_bounds("settings-footer-status").unwrap();
        let apply = vcx.debug_bounds("settings-apply").unwrap();
        let confirm = vcx.debug_bounds("settings-confirm").unwrap();
        assert!(status.size.height > px(0.));
        assert!(status.left() >= footer.left());
        assert!(status.right() <= footer.right());
        assert!(confirm.right() <= footer.right());
        assert!(confirm.bottom() <= footer.bottom());
        assert!(apply.right() <= confirm.left());
        if width < 640. {
            assert!(status.bottom() <= apply.top());
        } else {
            assert!(status.right() <= apply.left());
        }
        for tab in [
            SettingsTab::Keybindings,
            SettingsTab::AiModels,
            SettingsTab::AiAgents,
            SettingsTab::SyncBackup,
            SettingsTab::General,
        ] {
            app.update(vcx, |app, cx| app.focus_settings_tab(tab, cx));
            for _ in 0..4 {
                draw(&app, vcx);
            }
            let body = vcx.debug_bounds("settings-content-body").unwrap();
            assert!(
                body.size.width <= px(760.),
                "{tab:?} must use the shared width cap"
            );
            if width >= 640. {
                assert_eq!(footer_content.left(), body.left());
                assert_eq!(footer_content.right(), body.right());
            }
            let next = vcx.debug_bounds("settings-confirm").unwrap();
            assert_eq!(
                next.right(),
                confirm.right(),
                "save actions must stay fixed across tabs"
            );
        }
    }
}

#[test]
fn terminal_spacing_controls_resize_the_grid_and_cancel_restores_both_dimensions() {
    use crate::features::settings::spacing::TerminalSpacing;
    use nyaterm_ui::{NyaNumberInputEvent, NyaSliderEvent, NyaSliderValue};

    let dir = TestConfigDir::new("nyaterm-terminal-spacing");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, dir.path());
    cx.update(nyaterm_ui::init_components);
    let (panel, initial) = app.update(&mut cx, |app, cx| {
        app.sync_component_theme(cx);
        app.open_page(NavItem::Settings, cx);
        app.focus_settings_tab(SettingsTab::Appearance, cx);
        app.flush_settings_panel_snapshots(cx);
        app.refresh_terminal_cell_metrics(cx);
        (app.settings_panel.clone(), app.terminal_cell_size())
    });
    let (slider, input) = panel.read_with(&cx, |panel, _| {
        (
            panel.spacing_sliders[0].clone(),
            panel.snapshot().unwrap().number_inputs[TerminalSpacing::LetterSpacing.input_id()]
                .clone(),
        )
    });
    slider.update(&mut cx, |_, cx| {
        cx.emit(NyaSliderEvent::Change(NyaSliderValue::Single(1.2)))
    });
    input.update(&mut cx, |_, cx| {
        cx.emit(NyaNumberInputEvent::Changed("-0.5".into()))
    });
    app.update(&mut cx, |app, cx| {
        assert_eq!(app.settings.summary().terminal_line_height_percent, 120);
        assert_eq!(app.settings.summary().terminal_letter_spacing_tenths, -5);
        let adjusted = app.terminal_cell_size();
        assert!(adjusted.1 > initial.1);
        assert_eq!(adjusted.0, (initial.0 - 0.5).max(initial.0.min(4.)));
        app.refresh_terminal_cell_metrics(cx);
        assert_eq!(app.terminal_cell_size(), adjusted);
        app.cancel_settings(cx);
        assert_eq!(app.terminal_cell_size(), initial);
    });
}

#[test]
fn dragging_font_handles_reorders_only_the_target_stack_and_saves_on_apply() {
    use gpui::{MouseButton, point};
    use nyaterm_store::StoreDomain;
    use std::time::Duration;

    let dir = TestConfigDir::new("nyaterm-font-reorder");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, dir.path());
    cx.update(nyaterm_ui::init_components);
    app.update(&mut cx, |app, cx| {
        app.sync_component_theme(cx);
        app.open_page(NavItem::Settings, cx);
        app.focus_settings_tab(SettingsTab::Appearance, cx);
        app.update_ui_font_family("Inter, Arial, Verdana", cx);
        app.update_terminal_font_family("JetBrains Mono, Consolas, Cascadia Mono", cx);
        app.flush_settings_panel_snapshots(cx);
    });
    let panel = app.read_with(&cx, |app, _| app.settings_panel.clone());
    let (_, ref mut vcx) = cx.add_window_view(|_, _| SettingsBodyHost { panel, width: 760. });
    vcx.simulate_resize(gpui::size(px(900.), px(3000.)));
    for _ in 0..4 {
        draw(&app, vcx);
    }

    let mut drag = |source: &'static str,
                    target: &'static str,
                    sliding_neighbor: Option<(&'static str, &'static str)>,
                    cancel: bool| {
        let stacks = |app: &NyaTermApp| {
            let summary = app.settings.summary();
            (
                summary.ui_font_family.clone(),
                summary.terminal_font_family.clone(),
            )
        };
        let initial = app.read_with(vcx, |app, _| stacks(app));
        let start = vcx.debug_bounds(source).unwrap().center();
        let row = vcx.debug_bounds(target).unwrap();
        let neighbor = sliding_neighbor.map(|(handle, destination)| {
            let from_y = vcx.debug_bounds(handle).unwrap().center().y;
            let to_y = vcx.debug_bounds(destination).unwrap().center().y;
            (handle, from_y, to_y)
        });
        let end = point(row.left() + px(52.), row.center().y);
        let modifiers = Modifiers::default();
        vcx.update(|window, _| {
            let viewport = gpui::Bounds::new(gpui::Point::default(), window.viewport_size());
            assert!(
                viewport.contains(&start),
                "{source} must be in {viewport:?}"
            );
            assert!(viewport.contains(&end), "{target} must be in {viewport:?}");
        });
        vcx.simulate_mouse_move(start, None, modifiers);
        vcx.simulate_mouse_down(start, MouseButton::Left, modifiers);
        draw(&app, vcx);
        let direction = if end.y < start.y { -1. } else { 1. };
        vcx.simulate_mouse_move(
            start + point(px(0.), px(8. * direction)),
            MouseButton::Left,
            modifiers,
        );
        vcx.update(|_, cx| assert!(cx.has_active_drag(), "{source} must start a drag"));
        if neighbor.is_some() {
            draw(&app, vcx);
            let lifted_y = vcx.debug_bounds(source).unwrap().center().y;
            assert!((lifted_y - start.y - px(8. * direction)).abs() < px(1.));
            let dy = px(16. * direction);
            vcx.simulate_mouse_move(start + point(px(0.), dy), MouseButton::Left, modifiers);
            draw(&app, vcx);
            let lifted_y = vcx.debug_bounds(source).unwrap().center().y;
            assert!((lifted_y - start.y - dy).abs() < px(1.));
        }
        vcx.simulate_mouse_move(end, MouseButton::Left, modifiers);
        draw(&app, vcx);
        let shown_at = vcx.debug_bounds(source).unwrap().center();
        if let Some((handle, from_y, to_y)) = neighbor {
            assert!(
                row.contains(&shown_at),
                "{source} must move to {target} before release"
            );
            assert!((vcx.debug_bounds(handle).unwrap().center().y - from_y).abs() < px(1.));
            vcx.advance_clock(Duration::from_millis(55));
            draw(&app, vcx);
            let sliding_y = vcx.debug_bounds(handle).unwrap().center().y;
            assert!(
                sliding_y > from_y.min(to_y) + px(1.) && sliding_y < from_y.max(to_y) - px(1.),
                "{handle} must render between its old and new positions: {from_y:?}, {sliding_y:?}, {to_y:?}"
            );
        } else {
            assert_eq!(shown_at, start);
        }
        app.read_with(vcx, |app, _| assert_eq!(stacks(app), initial));
        let release_at = if cancel {
            point(px(880.), px(16.))
        } else {
            end
        };
        if cancel {
            vcx.simulate_mouse_move(release_at, MouseButton::Left, modifiers);
        }
        vcx.simulate_mouse_up(release_at, MouseButton::Left, modifiers);
        draw(&app, vcx);
        if cancel {
            vcx.advance_clock(Duration::from_millis(600));
            draw(&app, vcx);
            assert_eq!(vcx.debug_bounds(source).unwrap().center(), start);
            app.read_with(vcx, |app, _| assert_eq!(stacks(app), initial));
        }
    };
    drag(
        "appearance-ui-font-drag-2",
        "appearance-terminal-font-row-0",
        None,
        false,
    );
    drag(
        "appearance-ui-font-drag-2",
        "appearance-ui-font-row-0",
        Some(("appearance-ui-font-drag-0", "appearance-ui-font-row-1")),
        true,
    );
    drag(
        "appearance-ui-font-drag-2",
        "appearance-ui-font-row-0",
        Some(("appearance-ui-font-drag-0", "appearance-ui-font-row-1")),
        false,
    );
    drag(
        "appearance-terminal-font-drag-0",
        "appearance-terminal-font-row-2",
        Some((
            "appearance-terminal-font-drag-2",
            "appearance-terminal-font-row-1",
        )),
        false,
    );

    app.update(vcx, |app, cx| {
        assert_eq!(
            app.settings.summary().ui_font_family,
            "Verdana, Inter, Arial"
        );
        assert_eq!(
            app.settings.summary().terminal_font_family,
            "Consolas, Cascadia Mono, JetBrains Mono"
        );
        app.apply_settings_draft(false, cx);
    });
    vcx.run_until_parked();
    app.read_with(vcx, |app, _| {
        let stored = app
            .store_blocking_client()
            .request_fn(StoreDomain::Settings, |store| {
                store.load_app_settings_summary()
            })
            .unwrap();
        assert_eq!(stored.ui_font_family, "Verdana, Inter, Arial");
        assert_eq!(
            stored.terminal_font_family,
            "Consolas, Cascadia Mono, JetBrains Mono"
        );
    });
}

#[test]
fn icon_color_cards_update_the_appearance_draft() {
    use nyaterm_core::themes::appearance::AppIconColor;
    let dir = TestConfigDir::new("nyaterm-icon-cards");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, dir.path());
    activate(&app, vcx, SettingsTab::Appearance);
    draw(&app, vcx);
    for (name, color) in [
        ("app-icon-blue", AppIconColor::Blue),
        ("app-icon-black_gold", AppIconColor::BlackGold),
        ("app-icon-theme", AppIconColor::Theme),
    ] {
        let bounds = vcx.debug_bounds(name).expect("visible icon card");
        vcx.simulate_click(bounds.center(), Modifiers::default());
        draw(&app, vcx);
        vcx.update(|_, cx| {
            let app = app.read(cx);
            assert_eq!(app.settings.summary().app_icon_color, color);
            assert_eq!(
                app.settings_panel
                    .read(cx)
                    .settings
                    .summary()
                    .app_icon_color,
                color
            );
        });
    }
}

#[test]
fn system_theme_mode_controls_update_cached_settings_and_can_return_to_manual() {
    use nyaterm_core::themes::appearance::{SystemAppearance, ThemeMode};
    fn choose_mode(app: &Entity<NyaTermApp>, vcx: &mut VisualTestContext, system: bool) {
        for _ in 0..3 {
            draw(app, vcx);
        }
        if vcx
            .debug_bounds("appearance-theme-mode-select-fallback")
            .is_some()
        {
            let panel = app.read_with(vcx, |app, _| app.settings_panel.clone());
            let select = panel.read_with(vcx, |panel, _| {
                panel
                    .selects
                    .field(&"appearance-theme-mode".into())
                    .unwrap()
            });
            select.update(vcx, |_, cx| {
                cx.emit(nyaterm_ui::NyaSelectEvent::Changed(Some(
                    if system { "system" } else { "manual" }.into(),
                )))
            });
        } else {
            let tabs = vcx.debug_bounds("appearance-theme-mode").unwrap();
            let mut target = tabs.center();
            target.x += tabs.size.width / if system { 4. } else { -4. };
            vcx.simulate_click(target, Modifiers::default());
        }
        draw(app, vcx);
    }
    let dir = TestConfigDir::new("nyaterm-system-theme-controls");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, dir.path());
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.focus_settings_tab(SettingsTab::Appearance, cx)
        });
    });
    choose_mode(&app, vcx, true);
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            assert_eq!(app.settings.summary().theme_mode, ThemeMode::System);
            app.system_appearance_changed(SystemAppearance::Light, cx);
            app.flush_settings_panel_snapshots(cx);
            let snapshot = app.settings_panel.read(cx).snapshot.as_ref().unwrap();
            assert_eq!(snapshot.settings.effective_theme, "github-light");
            assert_eq!(snapshot.chrome.palette, app.theme_palette());
        });
    });
    choose_mode(&app, vcx, false);
    vcx.update(|_, cx| {
        assert_eq!(
            app.read(cx).settings.summary().theme_mode,
            ThemeMode::Manual
        )
    });
}

#[test]
fn settings_segmented_choice_and_select_fallback_share_draft_and_cancel() {
    let dir = TestConfigDir::new("nyaterm-settings-choice");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, dir.path());
    app.update(&mut cx, |app, cx| {
        app.sync_component_theme(cx);
        app.open_page(NavItem::Settings, cx);
        app.flush_settings_panel_snapshots(cx);
    });
    let host_app = app.clone();
    let (host, ref mut vcx) = cx.add_window_view(move |_, _| ResizablePanelHost {
        app: host_app,
        width: 1280.,
    });
    vcx.simulate_resize(gpui::size(px(1280.), px(960.)));
    app.update(vcx, |app, cx| {
        app.update_ui_language("zh-CN", cx);
        app.focus_settings_tab(SettingsTab::Interaction, cx);
    });
    for _ in 0..3 {
        draw(&app, vcx);
    }
    let before = app.read_with(vcx, |app, _| {
        app.settings
            .summary()
            .interaction_terminal_right_click_action
    });
    let id = "settings.interaction.terminal-right-click-action";
    assert!(
        vcx.debug_bounds("settings.interaction.terminal-right-click-action-select-fallback")
            .is_none()
    );
    let choice = vcx
        .debug_bounds("settings.interaction.terminal-right-click-action-choice")
        .unwrap();
    let mut paste = choice.center();
    paste.x += choice.size.width / 3.;
    vcx.simulate_click(paste, Modifiers::default());
    for _ in 0..3 {
        draw(&app, vcx);
    }
    app.read_with(vcx, |app, _| {
        assert_eq!(
            app.settings
                .summary()
                .interaction_terminal_right_click_action
                .compat_value(),
            "paste"
        );
        assert!(app.settings_draft_dirty());
    });
    // Long translated labels in a narrow embedded pane require a select.
    // Both controls use the same select registry and draft validation.
    host.update(vcx, |host, cx| {
        host.width = 300.;
        cx.notify();
    });
    app.update(vcx, |app, cx| app.update_ui_language("fr", cx));
    for _ in 0..3 {
        draw(&app, vcx);
    }
    assert!(
        vcx.debug_bounds("settings.interaction.terminal-right-click-action-select-fallback")
            .is_some()
    );
    let panel = app.read_with(vcx, |app, _| app.settings_panel.clone());
    let select = panel.read_with(vcx, |panel, _| panel.selects.field(&id.into()).unwrap());
    select.update(vcx, |_, cx| {
        cx.emit(nyaterm_ui::NyaSelectEvent::Changed(Some("none".into())))
    });
    for _ in 0..3 {
        draw(&app, vcx);
    }
    app.update(vcx, |app, cx| {
        assert_eq!(
            app.settings
                .summary()
                .interaction_terminal_right_click_action
                .compat_value(),
            "none"
        );
        app.cancel_settings(cx);
        assert_eq!(
            app.settings
                .summary()
                .interaction_terminal_right_click_action,
            before
        );
    });
}

#[test]
fn enabled_cloud_sync_switch_can_be_clicked_without_a_master_password() {
    let dir = TestConfigDir::new("nyaterm-settings-cloud-sync-recovery");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, dir.path());
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            assert!(!app.settings.summary().has_master_password);
            app.cloud_sync.toggle_enabled();
            app.rebase_open_settings_draft(cx);
            app.focus_settings_tab(SettingsTab::SyncBackup, cx);
        });
    });
    draw(&app, vcx);
    let control = vcx.debug_bounds("cloud-sync-enabled-control").unwrap();
    vcx.simulate_click(control.center(), Modifiers::default());
    draw(&app, vcx);
    vcx.update(|_, cx| {
        let app = app.read(cx);
        assert!(!app.cloud_sync.settings().enabled);
        assert!(app.settings_draft_dirty());
        assert!(app.pending_settings_validation_error().is_none());
    });
    // Once disabled, the same rendered control must refuse re-enabling it.
    let control = vcx.debug_bounds("cloud-sync-enabled-control").unwrap();
    vcx.simulate_click(control.center(), Modifiers::default());
    draw(&app, vcx);
    vcx.update(|_, cx| assert!(!app.read(cx).cloud_sync.settings().enabled));
}

#[test]
fn invalid_draft_footer_buttons_report_validation_and_keep_settings_open() {
    let dir = TestConfigDir::new("nyaterm-settings-footer-invalid");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, dir.path());
    let error = vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.settings
                .toggle_master_password(false)
                .expect("stage enabled");
            app.request_settings_panel_refresh(cx);
            app.pending_settings_validation_error().unwrap()
        })
    });
    for selector in ["settings-apply", "settings-confirm"] {
        vcx.update(|_, cx| app.update(cx, |app, _| app.shell.set_status("before click")));
        click_footer(&app, vcx, selector);
        vcx.update(|_, cx| {
            let app = app.read(cx);
            assert!(
                app.shell.status().contains(&error),
                "{selector} must invoke validation"
            );
            assert_eq!(app.settings.store_status().message, error);
            assert!(app.settings_tab_is_open());
            assert!(app.settings.has_settings_draft());
            assert!(app.settings_draft_dirty());
            assert!(app.settings.master_password().enabled);
            assert_eq!(
                app.settings_panel
                    .read(cx)
                    .snapshot()
                    .unwrap()
                    .validation_error,
                Some(error.clone()),
                "the footer must retain its validation message"
            );
            let saved = app
                .store_blocking_client()
                .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                    store.load_app_settings_summary()
                })
                .expect("read stored settings");
            assert!(!saved.has_master_password);
        });
    }
}

#[test]
fn keyword_highlights_keep_all_rules_visible_and_disable_dependent_controls() {
    fn activate_key(vcx: &mut VisualTestContext, key: &str) {
        let keystroke =
            vcx.update(|_, cx| gpui::Keystroke::parse_with_os(key, cx.platform_info().os).unwrap());
        vcx.simulate_event(gpui::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        vcx.simulate_event(gpui::KeyUpEvent { keystroke });
    }

    struct KeywordHighlightsHost {
        panel: Entity<SettingsPanel>,
    }

    impl Render for KeywordHighlightsHost {
        fn render(
            &mut self,
            window: &mut gpui::Window,
            cx: &mut gpui::Context<Self>,
        ) -> impl IntoElement {
            self.panel.update(cx, |panel, cx| {
                panel.content_width = f32::from(window.viewport_size().width);
                panel
                    .keyword_highlights_settings_section(cx)
                    .into_any_element()
            })
        }
    }

    for theme in ["github-dark", "github-light"] {
        let dir = TestConfigDir::new("nyaterm-settings-keyword-highlights");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app(&mut cx, dir.path());
        let panel = cx.update_entity(&app, |app, cx| {
            app.open_page(NavItem::Settings, cx);
            app.focus_settings_tab(SettingsTab::TerminalGeneral, cx);
            app.update_appearance_theme(theme, cx);
            let mut config = app.settings.keyword_config().clone();
            config.enabled = true;
            app.settings.replace_keyword_config(config);
            app.request_settings_panel_refresh(cx);
            app.flush_settings_panel_snapshots(cx);
            app.settings_panel.clone()
        });
        let (_, ref mut vcx) = cx.add_window_view(|_, _| KeywordHighlightsHost { panel });
        vcx.update(|window, _| window.activate_window());
        for width in [360., 720.] {
            vcx.simulate_resize(gpui::size(px(width), px(1800.)));
            draw(&app, vcx);
            let left = vcx
                .debug_bounds("settings-keyword-builtin-row-builtin-command")
                .unwrap();
            let right = vcx
                .debug_bounds("settings-keyword-builtin-row-builtin-path")
                .unwrap();
            if width >= 520. {
                assert!(
                    left.right() <= right.left(),
                    "rule columns must not overlap"
                );
            } else {
                assert!(left.bottom() <= right.top(), "narrow rules must stack");
                assert_eq!(left.left(), right.left());
            }
            assert!(right.right() <= px(width));
            assert!(
                vcx.debug_bounds("settings-keyword-builtin-row-builtin-variable")
                    .is_some()
            );
            assert!(
                vcx.debug_bounds("settings-keyword-builtin-row-builtin-perm-special")
                    .is_some()
            );
        }

        let control = "settings-line-role-highlights-control";
        let output = vcx.debug_bounds(control).unwrap();
        vcx.simulate_click(output.center(), Modifiers::default());
        draw(&app, vcx);
        vcx.update(|_, cx| assert!(!app.read(cx).settings.summary().ui_highlight_line_roles));

        let specialized = vcx
            .debug_bounds("settings-keyword-builtin-control-builtin-net-address")
            .unwrap();
        vcx.simulate_click(specialized.center(), Modifiers::default());
        draw(&app, vcx);
        vcx.update(|_, cx| {
            assert!(
                app.read(cx)
                    .settings
                    .keyword_config()
                    .builtin_rules
                    .is_empty()
            )
        });

        let variable = vcx
            .debug_bounds("settings-keyword-builtin-control-builtin-variable")
            .unwrap();
        vcx.simulate_click(variable.center(), Modifiers::default());
        draw(&app, vcx);
        vcx.update(|_, cx| {
            assert!(!app.read(cx).settings.keyword_config().builtin_rules["builtin-variable"])
        });

        // Keep focus on the dependent switch while the master is disabled,
        // so keyboard activation exercises the disabled control itself.
        let output = vcx.debug_bounds(control).unwrap();
        vcx.simulate_click(output.center(), Modifiers::default());
        draw(&app, vcx);
        app.update(vcx, |app, cx| {
            app.toggle_keyword_highlights(cx);
            app.flush_settings_panel_snapshots(cx);
        });
        draw(&app, vcx);
        activate_key(vcx, "space");
        activate_key(vcx, "enter");
        vcx.simulate_click(output.center(), Modifiers::default());
        vcx.simulate_click(variable.center(), Modifiers::default());
        draw(&app, vcx);
        vcx.update(|_, cx| {
            let app = app.read(cx);
            assert!(app.settings.summary().ui_highlight_line_roles);
            assert!(!app.settings.keyword_config().enabled);
            assert!(!app.settings.keyword_config().builtin_rules["builtin-variable"]);
        });

        app.update(vcx, |app, cx| {
            app.toggle_keyword_highlights(cx);
            app.flush_settings_panel_snapshots(cx);
        });
        draw(&app, vcx);
        vcx.simulate_click(output.center(), Modifiers::default());
        draw(&app, vcx);
        vcx.update(|_, cx| assert!(!app.read(cx).settings.summary().ui_highlight_line_roles));
        activate_key(vcx, "space");
        draw(&app, vcx);
        vcx.update(|_, cx| assert!(app.read(cx).settings.summary().ui_highlight_line_roles));
    }
}

/// The pattern box of the settings page carries the same three matching
/// options as the session editor, and clicking one changes the rule.
#[test]
fn keyword_pattern_box_exposes_the_three_matching_options() {
    struct KeywordRuleHost {
        panel: Entity<SettingsPanel>,
    }

    impl Render for KeywordRuleHost {
        fn render(
            &mut self,
            window: &mut gpui::Window,
            cx: &mut gpui::Context<Self>,
        ) -> impl IntoElement {
            self.panel.update(cx, |panel, cx| {
                panel.content_width = f32::from(window.viewport_size().width);
                panel
                    .keyword_highlights_settings_section(cx)
                    .into_any_element()
            })
        }
    }

    let dir = TestConfigDir::new("nyaterm-settings-keyword-match-options");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, dir.path());
    let panel = cx.update_entity(&app, |app, cx| {
        app.open_page(NavItem::Settings, cx);
        app.focus_settings_tab(SettingsTab::TerminalGeneral, cx);
        app.update_appearance_theme("github-dark", cx);
        app.sync_component_theme(cx);
        let mut config = app.settings.keyword_config().clone();
        config.enabled = true;
        config.rules = vec![nyaterm_core::KeywordHighlightRule {
            id: "rule-1".into(),
            name: "Errors".into(),
            patterns: vec!["ERROR".into()],
            ..Default::default()
        }];
        app.settings.replace_keyword_config(config);
        app.request_settings_panel_refresh(cx);
        app.flush_settings_panel_snapshots(cx);
        app.settings_panel.clone()
    });
    let (_, ref mut vcx) = cx.add_window_view(|_, _| KeywordRuleHost { panel });
    vcx.simulate_resize(gpui::size(px(720.), px(1800.)));
    draw(&app, vcx);

    let engine = vcx.update(|_, cx| {
        app.read(cx)
            .settings_panel
            .read(cx)
            .selects
            .field(&"settings-keyword-regex-engine".into())
            .unwrap()
    });
    engine.update(vcx, |_, cx| {
        cx.emit(nyaterm_ui::NyaSelectEvent::Changed(Some(
            "linear_only".into(),
        )));
    });
    draw(&app, vcx);
    vcx.update(|_, cx| {
        let app = app.read(cx);
        assert_eq!(
            app.settings.keyword_config().engine_policy,
            nyaterm_core::regex_engine::RegexEnginePolicy::LinearOnly
        );
        assert!(
            app.settings_panel
                .read(cx)
                .selects
                .owns("settings-keyword-regex-engine", &engine)
        );
    });

    // The options only show up once the rule is expanded.
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.expand_keyword_highlight_rule("rule-1".into(), cx);
            app.flush_settings_panel_snapshots(cx);
        })
    });
    draw(&app, vcx);

    let field = vcx
        .debug_bounds("keyword.highlight.rule-1.patterns")
        .expect("the pattern box is drawn");
    for (option, selector) in [
        ("case-sensitive", "keyword-match-option-case-sensitive"),
        ("whole-word", "keyword-match-option-whole-word"),
        ("regex", "keyword-match-option-regex"),
    ] {
        let bounds = vcx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("the {option} option is drawn"));
        assert!(
            bounds.right() <= field.right() && bounds.bottom() <= field.bottom(),
            "the {option} option must sit inside the pattern box"
        );
    }

    let toggle = vcx
        .debug_bounds("keyword-match-option-case-sensitive")
        .unwrap();
    vcx.simulate_click(toggle.center(), Modifiers::default());
    draw(&app, vcx);
    vcx.update(|_, cx| {
        let app = app.read(cx);
        let rule = &app.settings.keyword_config().rules[0];
        assert!(rule.case_sensitive);
        assert!(!rule.whole_word);
        assert!(rule.use_regex);
    });
}

#[test]
fn row_stripes_subswitch_follows_main_switch_and_keeps_its_preference() {
    let dir = TestConfigDir::new("nyaterm-settings-row-stripes");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, dir.path());
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.focus_settings_tab(SettingsTab::TerminalGeneral, cx);
            app.toggle_terminal_zebra_stripes_by_row(cx);
        })
    });
    draw(&app, vcx);
    assert!(vcx.debug_bounds("terminal-row-stripes-setting").is_some());
    vcx.update(|_, cx| app.update(cx, |app, cx| app.toggle_terminal_zebra_stripes(cx)));
    draw(&app, vcx);
    assert!(vcx.debug_bounds("terminal-row-stripes-setting").is_none());
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            assert!(app.settings.summary().terminal_zebra_stripes_by_row);
            app.toggle_terminal_zebra_stripes(cx);
        })
    });
    draw(&app, vcx);
    assert!(vcx.debug_bounds("terminal-row-stripes-setting").is_some());
}

#[test]
fn clean_footer_disables_apply_and_allows_confirm_even_with_a_validation_error() {
    for invalid_baseline in [false, true] {
        let dir = TestConfigDir::new("nyaterm-settings-footer-clean");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let (app, ref mut vcx) = hosted(&mut cx, dir.path());
        vcx.update(|_, cx| {
            app.update(cx, |app, cx| {
                if invalid_baseline {
                    app.cloud_sync.toggle_enabled();
                    app.rebase_open_settings_draft(cx);
                }
                assert!(!app.settings_draft_dirty());
                assert_eq!(
                    app.pending_settings_validation_error().is_some(),
                    invalid_baseline
                );
                app.shell.set_status("disabled apply must not run");
                app.settings
                    .set_store_message("disabled apply must not run");
            })
        });
        click_footer(&app, vcx, "settings-apply");
        vcx.update(|_, cx| {
            let app = app.read(cx);
            assert_eq!(app.shell.status(), "disabled apply must not run");
            assert_eq!(
                app.settings.store_status().message,
                "disabled apply must not run"
            );
            assert!(app.settings_tab_is_open());
        });
        click_footer(&app, vcx, "settings-confirm");
        vcx.update(|_, cx| {
            let app = app.read(cx);
            assert!(!app.settings_tab_is_open());
            assert!(!app.settings.has_settings_draft());
        });
    }
}

#[test]
fn theme_manager_can_render_browsing_editing_and_unsaved_navigation() {
    use crate::features::settings::theme_designer::ThemeIntent;
    let dir = TestConfigDir::new("nyaterm-theme-manager-view");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, dir.path());
    cx.update_entity(&app, |app, cx| {
        app.sync_component_theme(cx);
        app.begin_settings_draft(cx);
        app.flush_settings_panel_snapshots(cx);
    });
    let host_app = app.clone();
    let (_, ref mut vcx) = cx.add_window_view(move |_, _| MainHost {
        app: host_app,
        fill: true,
    });
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.focus_settings_tab(SettingsTab::Appearance, cx);
            app.theme_designer_action(ThemeIntent::Toggle, cx);
        })
    });
    draw(&app, vcx);
    assert_theme_manager_stays_side_by_side(&app, vcx);
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            assert!(!app.settings.theme_designer().editable());
            app.theme_designer_action(ThemeIntent::Copy("dracula".into()), cx);
            app.edit_theme_designer(
                "name",
                "A long custom theme name that must not displace the editor".into(),
                cx,
            );
        })
    });
    draw(&app, vcx);
    let name_input = vcx.update(|_, cx| {
        app.read(cx)
            .existing_text_input("theme.designer.name")
            .unwrap()
            .entity_id()
    });
    assert_theme_manager_stays_side_by_side(&app, vcx);
    vcx.update(|_, cx| {
        assert_eq!(
            app.read(cx)
                .existing_text_input("theme.designer.name")
                .unwrap()
                .entity_id(),
            name_input,
        );
        assert!(app.read(cx).settings.theme_designer().dirty());
    });
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            assert!(app.existing_text_input("theme.designer.name").is_some());
            app.edit_theme_designer("primary", "invalid".into(), cx);
            app.theme_designer_action(ThemeIntent::Toggle, cx);
        })
    });
    draw(&app, vcx);
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            assert!(app.settings.theme_designer().open);
            assert!(app.settings.theme_designer().pending.is_some());
            app.resolve_theme_designer_pending(Some(false), cx);
        })
    });
    draw(&app, vcx);
    vcx.update(|_, cx| assert!(!app.read(cx).settings.theme_designer().open));
}

fn assert_theme_manager_stays_side_by_side(app: &Entity<NyaTermApp>, vcx: &mut VisualTestContext) {
    for width in [640., 849., 850., 1000., 640.] {
        vcx.simulate_resize(gpui::size(px(width), px(480.)));
        vcx.run_until_parked_with_frame();
        draw(app, vcx);
        let list = vcx.debug_bounds("theme-designer-list").unwrap();
        let editor = vcx.debug_bounds("theme-designer-editor").unwrap();
        assert_eq!(list.size.width, px(if width < 850. { 192. } else { 248. }));
        assert_eq!(list.top(), editor.top());
        assert_eq!(list.size.height, editor.size.height);
        assert!(list.right() <= editor.left());
        assert!(editor.size.width > px(0.));
        assert!(editor.right() <= px(width));
        assert!(editor.bottom() <= px(480.));
    }
}

#[test]
fn window_material_and_content_opacity_reach_the_cached_settings_panel() {
    use nyaterm_core::models::window_material::WindowMaterial;
    let dir = TestConfigDir::new("nyaterm-settings-panel-background");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, dir.path());
    cx.update_entity(&app, |app, cx| {
        app.open_page(NavItem::Settings, cx);
        app.begin_settings_draft(cx);
    });
    for material in [
        WindowMaterial::Blurred,
        WindowMaterial::Transparent,
        WindowMaterial::Opaque,
    ] {
        cx.update_entity(&app, |app, cx| {
            app.set_window_material(material, cx);
            app.set_background_content_opacity(45, cx);
        });
        cx.run_until_parked();
        cx.read_entity(&app, |app, cx| {
            let native = app.shell_background().native_transparent;
            let chrome = app.settings_panel.read(cx).snapshot().unwrap().chrome;
            assert_eq!(chrome.surface, app.shell_surface_color(chrome.palette.bg));
            assert_eq!(chrome.transparent_bg.a, if native { 0. } else { 1. });
            assert_eq!(
                chrome.transparent_section_header.a,
                if native { 0. } else { 1. }
            );
            if native {
                assert!((chrome.surface.a - 0.45).abs() < 0.002);
            } else {
                assert_eq!(chrome.surface.a, 1.);
            }
        });
    }
    cx.update_entity(&app, |app, cx| app.cancel_settings(cx));
}

#[test]
fn panel_lease_callback_does_not_double_lease() {
    let test_dir = TestConfigDir::new("nyaterm-settings-panel");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, test_dir.path());
    cx.update_entity(&app, |app, cx| {
        app.sync_component_theme(cx);
        app.open_page(NavItem::Settings, cx);
        app.flush_settings_panel_snapshots(cx);
    });
    let panel = cx.update_entity(&app, |app, _| app.settings_panel.clone());
    let host_panel = panel.clone();
    let (_, ref mut vcx) = cx.add_window_view(move |_, _| PanelHost {
        panel: host_panel.clone(),
    });
    vcx.run_until_parked();

    let mut before = false;
    vcx.update(|_, cx| {
        panel.update(cx, |panel, cx| {
            before = panel
                .snapshot()
                .expect("hosted panel has an initial snapshot")
                .settings
                .summary()
                .startup_mode
                .restores_last_session();
            panel.with_app(cx, |app, cx| {
                app.toggle_startup_restore(cx);
            });
            assert_eq!(
                panel
                    .snapshot()
                    .expect("snapshot remains available")
                    .settings
                    .summary()
                    .startup_mode
                    .restores_last_session(),
                before,
                "the panel snapshot must not be flushed while the panel is leased"
            );
        });
    });
    vcx.run_until_parked();

    vcx.update(|_, cx| {
        assert_ne!(
            panel
                .read(cx)
                .snapshot()
                .expect("deferred flush ran")
                .settings
                .summary()
                .startup_mode
                .restores_last_session(),
            before,
            "the deferred refresh must publish the app mutation"
        );
    });
}

#[test]
fn startup_catalog_is_shared_only_while_the_target_list_is_visible() {
    use nyaterm_core::models::startup::StartupMode;
    use nyaterm_ui::NyaSelectEvent;
    use std::sync::Arc;

    let root = TestConfigDir::new("nyaterm-startup-catalog");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, root.path());
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.focus_settings_tab(SettingsTab::General, cx);
            app.set_startup_mode(StartupMode::None, cx);
            assert!(
                app.build_settings_snapshot(cx)
                    .settings
                    .startup_options
                    .is_none()
            );
            app.connection_state.replace_loaded(
                Vec::new(),
                vec![nyaterm_core::Group {
                    id: "first".into(),
                    name: "First".into(),
                    ..Default::default()
                }],
            );
            app.set_startup_mode(StartupMode::Specified, cx);
            app.flush_settings_panel_snapshots(cx);
            let panel = app.settings_panel.read(cx);
            let first = panel.settings.startup_options.clone().unwrap();
            let next = app
                .build_settings_snapshot(cx)
                .settings
                .startup_options
                .unwrap();
            assert!(Arc::ptr_eq(&first, &next));
            app.connection_state.replace_loaded(
                Vec::new(),
                vec![nyaterm_core::Group {
                    id: "first".into(),
                    name: "Renamed".into(),
                    ..Default::default()
                }],
            );
            let updated = app
                .build_settings_snapshot(cx)
                .settings
                .startup_options
                .unwrap();
            assert!(!Arc::ptr_eq(&first, &updated));
            assert!(updated.choices(0, None).0[0].label().contains("Renamed"));
            app.flush_settings_panel_snapshots(cx);
        });
    });
    draw(&app, vcx);
    let select = vcx.update(|_, cx| {
        let select = main_panel(&app, cx)
            .read(cx)
            .selects
            .field(&"settings.startup.target.0".into())
            .unwrap();
        select.update(cx, |_, cx| {
            cx.emit(NyaSelectEvent::Changed(Some("group:first".into())))
        });
        select
    });
    draw(&app, vcx);
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            assert_eq!(app.settings.summary().startup_targets.len(), 1);
            app.focus_settings_tab(SettingsTab::Appearance, cx);
            app.flush_settings_panel_snapshots(cx);
            let panel = app.settings_panel.read(cx);
            assert!(panel.settings.startup_options.is_none());
            assert!(
                panel
                    .selects
                    .field(&"settings.startup.target.0".into())
                    .is_none()
            );
        });
        select.update(cx, |_, cx| {
            cx.emit(NyaSelectEvent::Changed(Some("group:stale".into())))
        });
    });
    vcx.update(|_, cx| {
        assert_eq!(
            app.read(cx).settings.summary().startup_targets[0]
                .reference()
                .unwrap()
                .1,
            "first"
        );
    });
}

#[test]
fn startup_settings_render_long_lists_and_publish_reordered_selections() {
    use nyaterm_core::models::startup::StartupMode;
    let root = TestConfigDir::new("nyaterm-startup-settings-view");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, root.path());
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.set_startup_mode(StartupMode::Specified, cx);
            for index in 0..12 {
                app.set_startup_target(index, &format!("connection:missing-{index}"), cx);
            }
        })
    });
    draw(&app, vcx);
    vcx.update(|_, cx| {
        let panel = main_panel(&app, cx);
        let field = panel
            .read(cx)
            .selects
            .field(&"settings.startup.target.0".into())
            .unwrap();
        assert_eq!(
            field.read(cx).selected_value(),
            Some("connection:missing-0")
        );
        app.update(cx, |app, cx| app.move_startup_target(1, 0, cx));
    });
    draw(&app, vcx);
    vcx.update(|_, cx| {
        let panel = main_panel(&app, cx);
        let field = panel
            .read(cx)
            .selects
            .field(&"settings.startup.target.0".into())
            .unwrap();
        assert_eq!(
            field.read(cx).selected_value(),
            Some("connection:missing-1")
        );
        app.update(cx, |app, cx| {
            app.set_startup_mode(StartupMode::LastSession, cx)
        });
    });
    draw(&app, vcx);
    vcx.update(|_, cx| app.update(cx, |app, cx| app.set_startup_mode(StartupMode::None, cx)));
    draw(&app, vcx);
    assert!(vcx.update(|_, cx| paints(&app, cx)) > 0);
}

#[test]
fn repeated_refresh_requests_coalesce_and_clear_for_next_cycle() {
    let test_dir = TestConfigDir::new("nyaterm-settings-panel");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, test_dir.path());
    let panel = vcx.update(|_, cx| main_panel(&app, cx));
    let initial = vcx.update(|_, cx| rebuilds(&panel, cx));

    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.toggle_startup_restore(cx);
            app.request_settings_panel_refresh(cx);
            app.request_settings_panel_refresh(cx);
        });
    });
    vcx.run_until_parked();
    assert_eq!(
        vcx.update(|_, cx| rebuilds(&panel, cx)),
        initial + 1,
        "duplicate requests in one cycle must publish one snapshot"
    );

    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.toggle_startup_restore(cx);
            app.request_settings_panel_refresh(cx);
        });
    });
    vcx.run_until_parked();
    assert_eq!(
        vcx.update(|_, cx| rebuilds(&panel, cx)),
        initial + 2,
        "the request flag must clear so a later cycle can rebuild"
    );
}

#[test]
fn unrelated_app_notify_does_not_repaint_cached_settings_panel() {
    let test_dir = TestConfigDir::new("nyaterm-settings-panel");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, test_dir.path());
    let before = vcx.update(|_, cx| paints(&app, cx));
    assert!(
        before > 0,
        "the panel must have painted at least once, or this proves nothing"
    );

    for _ in 0..5 {
        draw(&app, vcx);
    }

    assert_eq!(
        vcx.update(|_, cx| paints(&app, cx)),
        before,
        "unrelated app notifications must not repaint the cached settings panel"
    );
}

#[test]
fn keyword_swatches_follow_independent_terminal_themes_in_the_cached_panel() {
    let dir = TestConfigDir::new("nyaterm-settings-keyword-palette");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, dir.path());
    let panel = vcx.update(|_, cx| main_panel(&app, cx));
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.settings.set_appearance_theme("github-dark".into());
            let mut keywords = app.settings.keyword_config().clone();
            keywords.enabled = true;
            app.settings.replace_keyword_config(keywords);
            app.focus_settings_tab(SettingsTab::TerminalGeneral, cx);
        });
    });

    for theme in [Some("dracula"), Some("github-light"), None] {
        vcx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.settings.set_terminal_theme(theme.map(str::to_string));
                app.invalidate_paint_theme_caches();
                app.request_settings_panel_refresh(cx);
            });
        });
        draw(&app, vcx);
        vcx.update(|_, cx| {
            let app = app.read(cx);
            let panel = panel.read(cx);
            let snapshot = panel.snapshot().expect("published settings snapshot");
            assert_eq!(
                snapshot.chrome.palette.terminal_ansi,
                nyaterm_ui::theme_palette("github-dark").terminal_ansi
            );
            assert_eq!(
                snapshot.settings.terminal_ansi,
                app.terminal_theme_palette().terminal_ansi
            );
            assert_eq!(
                snapshot.settings.terminal_theme_is_dark(),
                app.terminal_theme_is_dark()
            );
            assert_eq!(
                snapshot.settings.terminal_background,
                app.terminal_theme_palette().terminal_bg
            );
            for rule in app.resolved_keyword_highlight_rules().iter() {
                assert_eq!(
                    snapshot
                        .settings
                        .keyword_terminal_colors()
                        .builtin_swatch(&rule.id),
                    rule.color,
                    "{} under terminal theme {theme:?}",
                    rule.id
                );
            }
        });
    }
}

#[test]
fn inactive_cloud_sync_state_does_not_rebuild_settings_snapshot() {
    let test_dir = TestConfigDir::new("nyaterm-settings-panel");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, test_dir.path());
    let panel = vcx.update(|_, cx| main_panel(&app, cx));
    let (initial_rebuilds, initial_status) = vcx.update(|_, cx| {
        let panel = panel.read(cx);
        (
            panel.rebuild_count,
            panel
                .snapshot()
                .expect("initial snapshot")
                .cloud_sync
                .status
                .clone(),
        )
    });

    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.shell.set_settings_active_tab(SettingsTab::General);
            app.cloud_sync.set_status("background cloud sync status");
            app.request_settings_panel_refresh(cx);
        });
    });
    vcx.run_until_parked();

    vcx.update(|_, cx| {
        let panel = panel.read(cx);
        assert_eq!(
            panel.rebuild_count, initial_rebuilds,
            "inactive Cloud Sync state must not move the active Settings snapshot"
        );
        assert_eq!(
            panel
                .snapshot()
                .expect("snapshot still present")
                .cloud_sync
                .status,
            initial_status,
            "inactive facade data must not be copied into the panel"
        );
    });
}

fn activate(app: &Entity<NyaTermApp>, vcx: &mut VisualTestContext, tab: SettingsTab) {
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| app.focus_settings_tab(tab, cx));
    });
    draw(app, vcx);
}

/// Drive an app action the way one of the panel's own controls would.
///
/// Every listener on the panel goes through `with_app`, which requests a snapshot
/// refresh afterwards, so a test that calls the action directly has to as well.
fn from_panel(
    app: &Entity<NyaTermApp>,
    vcx: &mut VisualTestContext,
    f: impl FnOnce(&mut NyaTermApp, &mut gpui::Window, &mut gpui::Context<NyaTermApp>),
) {
    vcx.update(|window, cx| {
        app.update(cx, |app, cx| {
            f(app, window, cx);
            app.request_settings_panel_refresh(cx);
        });
    });
    draw(app, vcx);
}

fn drawn_text_inputs(app: &Entity<NyaTermApp>, vcx: &mut VisualTestContext, ids: &[&str]) {
    vcx.update(|_, cx| {
        let panel = app.read(cx).settings_panel.read(cx);
        let snapshot = panel.snapshot().expect("the panel drew with a snapshot");
        for id in ids {
            assert!(
                snapshot.text_inputs.contains_key(id),
                "{id} is drawn but no boundary built it"
            );
        }
    });
}

/// Every tab, and every row a tab can reveal, must draw only inputs that some
/// boundary already built.
///
/// Ignored: with this fixture, activating a tab that holds a registry-backed input
/// never parks. `General` (selects only) is fine, while `Appearance` (number
/// inputs) and `Security` (a masked text input and a number input) both spin in the
/// window's effect flush. It reproduces with the snapshot's input-map comparison
/// reverted, so it is not that; the cause has not been identified. Note that those
/// same sections do render without spinning in
/// `inputs::tests::reveal_boundaries_build_the_inputs_their_rows_draw`, so the
/// problem is something about this host, not the inputs themselves.
///
/// The boundary coverage this was written for lives in that `inputs.rs` test
/// instead: it asserts the published snapshot carries every id a revealed row looks
/// up, and the settings tab renders those rows, so a miss still trips the
/// `debug_assert!` in `existing_text_input_box`.
#[test]
#[ignore = "this fixture never parks once a tab with a registry input is active; cause unknown"]
fn every_settings_surface_draws_only_inputs_it_built() {
    let test_dir = TestConfigDir::new("nyaterm-settings-panel");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, test_dir.path());

    // First, before the loop below has visited Security: enabling cloud sync
    // without a master password redirects there, and that jump is not the tab
    // strip.
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| app.toggle_cloud_sync_enabled(cx));
    });
    draw(&app, vcx);
    vcx.update(|_, cx| {
        assert_eq!(
            app.read(cx).shell.settings_active_tab(),
            SettingsTab::Security,
            "enabling cloud sync without a master password must land on Security"
        );
    });
    drawn_text_inputs(&app, vcx, &["settings.security.master-password"]);

    let before = vcx.update(|_, cx| paints(&app, cx));
    for tab in ALL_SETTINGS_TABS {
        activate(&app, vcx, tab);
    }
    assert!(
        vcx.update(|_, cx| paints(&app, cx)) > before,
        "the hosted panel must actually paint for this test to prove anything"
    );

    // Adding a custom engine expands its row, and only an expanded row draws the
    // two fields. The ids carry the row index, so the add forgets the whole prefix
    // and has to rebuild.
    activate(&app, vcx, SettingsTab::Search);
    from_panel(&app, vcx, |app, _, cx| app.add_search_engine(cx));
    let engine_ids = [
        "settings.search-engine.0.name",
        "settings.search-engine.0.url",
    ];
    drawn_text_inputs(&app, vcx, &engine_ids);
    // Closing and re-opening the row goes through the same boundary.
    from_panel(&app, vcx, |app, _, cx| app.expand_search_engine(0, cx));
    from_panel(&app, vcx, |app, _, cx| app.expand_search_engine(0, cx));
    drawn_text_inputs(&app, vcx, &engine_ids);

    // A freshly added provider credential draws three fields.
    activate(&app, vcx, SettingsTab::AiModels);
    from_panel(&app, vcx, |app, _, cx| {
        app.add_ai_provider_preset(nyaterm_core::AiProviderKind::OpenaiCompatible, cx)
    });
    let credential_id = vcx.update(|_, cx| {
        app.read(cx)
            .ai
            .settings_config()
            .provider_credentials
            .first()
            .expect("the credential was added")
            .id
            .clone()
    });
    drawn_text_inputs(
        &app,
        vcx,
        &[
            &format!("ai.credential.{credential_id}.name"),
            &format!("ai.credential.{credential_id}.base-url"),
            &format!("ai.credential.{credential_id}.api-key"),
        ],
    );

    // A freshly added action draws a name and a prompt, in both lists.
    activate(&app, vcx, SettingsTab::AiRules);
    for kind in [AiActionListKind::Terminal, AiActionListKind::File] {
        from_panel(&app, vcx, |app, window, cx| {
            app.add_ai_action(kind, window, cx)
        });
        let action_id = vcx.update(|_, cx| {
            let config = app.read(cx).ai.settings_config().clone();
            let actions = match kind {
                AiActionListKind::Terminal => config.terminal_ai_actions,
                AiActionListKind::File => config.file_ai_actions,
            };
            actions.last().expect("the action was added").id.clone()
        });
        drawn_text_inputs(
            &app,
            vcx,
            &[
                &SettingsPanel::ai_action_text_input_id(
                    kind,
                    &action_id,
                    AiActionEditorField::Name,
                ),
                &SettingsPanel::ai_action_text_input_id(
                    kind,
                    &action_id,
                    AiActionEditorField::Prompt,
                ),
            ],
        );
    }
}

#[test]
fn settings_action_menus_support_keyboard_selection_and_cancel_restores_the_draft() {
    use crate::models::ConnectionKindTab;
    use nyaterm_core::ai::external_agents::profiles;

    let dir = TestConfigDir::new("nyaterm-settings-action-menus");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, dir.path());
    app.update(&mut cx, |app, cx| {
        app.sync_component_theme(cx);
        app.open_page(NavItem::Settings, cx);
        app.flush_settings_panel_snapshots(cx);
    });
    let panel = app.read_with(&cx, |app, _| app.settings_panel.clone());
    let initial_layout = app.read_with(&cx, |app, _| {
        app.settings.summary().connection_type_layout.clone()
    });
    let initial_agents = app.read_with(&cx, |app, _| profiles(&app.ai.pending_settings()).len());
    let (_, ref mut vcx) = cx.add_window_view(|_, _| SettingsBodyHost { panel, width: 760. });
    vcx.simulate_resize(gpui::size(px(900.), px(1200.)));
    for _ in 0..4 {
        draw(&app, vcx);
    }
    let select_first = |vcx: &mut VisualTestContext, selector: &'static str| {
        let menu = vcx.debug_bounds(selector).unwrap();
        vcx.simulate_click(menu.center(), Modifiers::default());
        vcx.run_until_parked_with_frame();
        draw(&app, vcx);
        vcx.update(|window, cx| assert!(nyaterm_ui::nya_popup_menu_is_active(window, cx)));
        vcx.simulate_keystrokes("down enter");
        vcx.run_until_parked_with_frame();
        draw(&app, vcx);
    };
    select_first(vcx, "connection-type-actions-sftp");
    app.read_with(vcx, |app, _| {
        let catalog = ConnectionKindTab::catalog_ids();
        assert_eq!(
            app.settings
                .summary()
                .connection_type_layout
                .ordered(&catalog)[0],
            "sftp"
        );
    });
    app.update(vcx, |app, cx| {
        app.focus_settings_tab(SettingsTab::AiAgents, cx)
    });
    for _ in 0..4 {
        draw(&app, vcx);
    }
    select_first(vcx, "settings-add-agent");
    app.read_with(vcx, |app, _| {
        assert_eq!(
            profiles(&app.ai.pending_settings()).len(),
            initial_agents + 1
        )
    });
    app.update(vcx, |app, cx| app.cancel_settings(cx));
    app.read_with(vcx, |app, _| {
        assert_eq!(
            app.settings.summary().connection_type_layout,
            initial_layout
        );
        assert_eq!(profiles(&app.ai.pending_settings()).len(), initial_agents);
    });
}

#[test]
fn cloud_provider_fields_fill_their_columns_and_stack_in_narrow_panes() {
    let dir = TestConfigDir::new("nyaterm-cloud-settings-columns");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, dir.path());
    app.update(&mut cx, |app, cx| {
        app.sync_component_theme(cx);
        app.open_page(NavItem::Settings, cx);
        app.focus_settings_tab(SettingsTab::SyncBackup, cx);
        app.flush_settings_panel_snapshots(cx);
    });
    let panel = app.read_with(&cx, |app, _| app.settings_panel.clone());
    let (host, ref mut vcx) = cx.add_window_view(|_, _| SettingsBodyHost { panel, width: 760. });
    vcx.simulate_resize(gpui::size(px(1100.), px(1600.)));
    for width in [1024., 760., 619., 307.] {
        host.update(vcx, |host, cx| {
            host.width = width;
            cx.notify();
        });
        for _ in 0..4 {
            draw(&app, vcx);
        }
        let endpoint = vcx
            .debug_bounds("cloud-provider-field-webdav-endpoint")
            .unwrap();
        let root = vcx
            .debug_bounds("cloud-provider-field-webdav-root")
            .unwrap();
        assert!(endpoint.left() >= px(0.) && root.right() <= px(width));
        assert!((f32::from(endpoint.size.width - root.size.width)).abs() < 1.);
        if width >= 620. {
            assert_eq!(endpoint.top(), root.top());
            assert!(endpoint.right() < root.left());
            assert!(endpoint.size.width > px(260.));
        } else {
            assert_eq!(endpoint.left(), root.left());
            assert!(endpoint.bottom() < root.top());
        }
    }
}

struct WorkspaceLayoutHost {
    panel: Entity<SettingsPanel>,
    width: f32,
}

impl Render for WorkspaceLayoutHost {
    fn render(&mut self, _: &mut gpui::Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let body = self.panel.update(cx, |panel, cx| {
            panel.content_width = self.width;
            panel.workspace_layout_settings_section(cx)
        });
        div().w(px(self.width)).child(body)
    }
}

#[test]
fn workspace_layout_cards_switch_immediately_and_paint_one_selection_in_both_themes() {
    use nyaterm_core::models::workspace_layout::BaseLayoutMode;

    let dir = TestConfigDir::new("nyaterm-layout-card-selection");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, dir.path());
    app.update(&mut cx, |app, cx| {
        app.open_page(NavItem::Settings, cx);
        app.focus_settings_tab(SettingsTab::Appearance, cx);
        app.sync_component_theme(cx);
        app.flush_settings_panel_snapshots(cx);
    });
    let panel = app.read_with(&cx, |app, _| app.settings_panel.clone());
    let (host, ref mut vcx) = cx.add_window_view(|_, _| WorkspaceLayoutHost { panel, width: 900. });
    vcx.simulate_resize(gpui::size(px(1200.), px(4000.)));
    let draw = |vcx: &mut VisualTestContext| {
        for _ in 0..3 {
            vcx.run_until_parked();
            vcx.update(|window, cx| {
                window.refresh();
                _ = window.draw(cx);
            });
        }
    };
    let ids = [
        "workspace-layout-standard",
        "workspace-layout-compact",
        "workspace-layout-modern",
        "workspace-layout-focus",
    ];
    for theme in ["github-dark", "github-light"] {
        app.update(vcx, |app, cx| {
            app.update_appearance_theme(theme, cx);
            app.sync_component_theme(cx);
            app.flush_settings_panel_snapshots(cx);
        });
        for width in [900., 360.] {
            host.update(vcx, |host, cx| {
                host.width = width;
                cx.notify();
            });
            draw(vcx);
            for selected in [0, 1, 2, 3, 3, 0] {
                let before = ids.map(|id| vcx.debug_bounds(id).expect("layout card"));
                vcx.simulate_click(before[selected].center(), Modifiers::default());
                draw(vcx);
                let palette = app.read_with(vcx, |app, _| {
                    assert_eq!(app.workspace_focus_active(), selected == 3);
                    assert_eq!(
                        app.workspace_layout_mode(),
                        match selected {
                            0 => BaseLayoutMode::Standard,
                            1 => BaseLayoutMode::Compact,
                            _ => BaseLayoutMode::Modern,
                        }
                    );
                    app.theme_palette()
                });
                for (index, id) in ids.iter().enumerate() {
                    let bounds = vcx.debug_bounds(id).expect("layout card after selection");
                    assert_eq!(bounds, before[index], "selection must not move cards");
                    assert!(bounds.left() >= px(0.) && bounds.right() <= px(width));
                    let (fill, border) = vcx.update(|window, _| {
                        let scale = window.scale_factor();
                        let background: gpui::Background = gpui::rgb(palette.surface_elevated)
                            .blend(gpui::rgb(palette.primary).opacity(0.12))
                            .into();
                        let quads = window.painted_quads();
                        // GPUI snaps to device pixels and paints rounded fills and borders separately.
                        let card_quads = quads
                            .iter()
                            .filter(|quad| {
                                let painted = quad.bounds.map(|value| px(value.0 / scale));
                                [
                                    (painted.left(), bounds.left()),
                                    (painted.top(), bounds.top()),
                                    (painted.right(), bounds.right()),
                                    (painted.bottom(), bounds.bottom()),
                                ]
                                .iter()
                                .all(|(painted, layout)| {
                                    f32::from(*painted - *layout).abs() <= 0.51 / scale
                                })
                            })
                            .collect::<Vec<_>>();
                        (
                            card_quads.iter().any(|quad| quad.background == background),
                            card_quads.iter().any(|quad| {
                                quad.border_color == gpui::Hsla::from(gpui::rgb(palette.primary))
                                    && quad.border_widths.top.0 > 0.
                            }),
                        )
                    });
                    assert_eq!(fill, index == selected, "{id}: {theme}, width {width}");
                    if index == selected {
                        assert!(border, "selected card needs an accent border: {id}");
                    }
                    // An unselected card can retain a separate accent-colored keyboard focus ring.
                }
            }
            // Pointer activation deliberately preserves focus. Traverse from the section's start.
            vcx.update(|window, cx| {
                window.blur(cx);
                window.focus_next(cx);
            });
            draw(vcx);
            vcx.update(|window, cx| window.focus_next(cx));
            draw(vcx);
            let keystroke = gpui::Keystroke::parse("enter").unwrap();
            vcx.simulate_event(gpui::KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            vcx.simulate_event(gpui::KeyUpEvent { keystroke });
            draw(vcx);
            app.read_with(vcx, |app, _| {
                assert_eq!(app.workspace_layout_mode(), BaseLayoutMode::Compact);
                assert!(!app.workspace_focus_active());
            });
        }
    }
}

#[test]
fn ai_rules_disclosure_keeps_input_drafts_and_keyboard_focus_and_fits_narrow_panes() {
    let dir = TestConfigDir::new("nyaterm-ai-rules-disclosure");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, dir.path());
    app.update(&mut cx, |app, cx| {
        app.sync_component_theme(cx);
        app.open_page(NavItem::Settings, cx);
        app.focus_settings_tab(SettingsTab::AiRules, cx);
        app.flush_settings_panel_snapshots(cx);
    });
    let baseline = app.read_with(&cx, |app, _| app.ai.pending_settings());
    let first_id = baseline.terminal_ai_actions[0].id.clone();
    let second_id = baseline.terminal_ai_actions[1].id.clone();
    let file_id = baseline.file_ai_actions[0].id.clone();
    let panel = app.read_with(&cx, |app, _| app.settings_panel.clone());
    let (host, ref mut vcx) = cx.add_window_view(|_, _| SettingsBodyHost {
        panel: panel.clone(),
        width: 760.,
    });
    vcx.simulate_resize(gpui::size(px(1200.), px(3000.)));
    let redraw = |vcx: &mut VisualTestContext| {
        for _ in 0..3 {
            vcx.run_until_parked();
            vcx.update(|window, cx| {
                window.refresh();
                _ = window.draw(cx);
            });
        }
    };
    let selector = |kind: &str, id: &str, control: &str| -> &'static str {
        Box::leak(format!("ai-rule-{kind}-{id}-{control}").into_boxed_str())
    };
    let editor = |kind: &str, id: &str| -> &'static str {
        Box::leak(format!("ai-action-editor-{kind}-{id}").into_boxed_str())
    };
    redraw(vcx);
    assert!(vcx.debug_bounds(editor("terminal", &first_id)).is_none());
    for (kind, id) in [("terminal", &first_id), ("file", &file_id)] {
        let bounds = vcx.debug_bounds(selector(kind, id, "expand")).unwrap();
        vcx.simulate_click(bounds.center(), Modifiers::default());
        redraw(vcx);
        assert!(vcx.debug_bounds(editor(kind, id)).is_some());
    }
    assert!(!app.read_with(vcx, |app, _| app.settings_draft_dirty()));
    let input_id = SettingsPanel::ai_action_text_input_id(
        AiActionListKind::Terminal,
        &first_id,
        AiActionEditorField::Prompt,
    );
    let input = panel.read_with(vcx, |panel, _| {
        panel.existing_text_input(&input_id).unwrap()
    });
    vcx.update(|window, cx| {
        input.update(cx, |input, cx| input.focus_with_cursor_at_end(window, cx))
    });
    vcx.simulate_input(" edited draft");
    redraw(vcx);
    let edited = input.read_with(vcx, |input, cx| input.value(cx));
    assert!(edited.ends_with(" edited draft"));
    let bounds = vcx
        .debug_bounds(selector("terminal", &first_id, "expand"))
        .unwrap();
    vcx.simulate_click(bounds.center(), Modifiers::default());
    redraw(vcx);
    assert!(vcx.debug_bounds(editor("terminal", &first_id)).is_none());
    let keystroke = gpui::Keystroke::parse("space").unwrap();
    vcx.simulate_event(gpui::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    vcx.simulate_event(gpui::KeyUpEvent { keystroke });
    redraw(vcx);
    assert!(vcx.debug_bounds(editor("terminal", &first_id)).is_some());
    assert_eq!(input.read_with(vcx, |input, cx| input.value(cx)), edited);
    let toggle = vcx
        .debug_bounds(selector("terminal", &first_id, "enabled"))
        .unwrap();
    vcx.simulate_click(toggle.center(), Modifiers::default());
    redraw(vcx);
    assert!(vcx.debug_bounds(editor("terminal", &first_id)).is_some());
    for width in [280., 395., 640., 760.] {
        host.update(vcx, |host, cx| {
            host.width = width;
            cx.notify();
        });
        redraw(vcx);
        for id in [
            editor("terminal", &first_id),
            selector("terminal", &first_id, "expand"),
            selector("terminal", &first_id, "enabled"),
            selector("terminal", &first_id, "delete"),
        ] {
            let bounds = vcx.debug_bounds(id).unwrap();
            assert!(
                bounds.left() >= px(0.) && bounds.right() <= px(width),
                "{id} at {width}: {bounds:?}"
            );
        }
    }
    let delete = vcx
        .debug_bounds(selector("terminal", &first_id, "delete"))
        .unwrap();
    vcx.simulate_click(delete.center(), Modifiers::default());
    redraw(vcx);
    assert!(vcx.debug_bounds(editor("terminal", &first_id)).is_none());
    let keystroke = gpui::Keystroke::parse("enter").unwrap();
    vcx.simulate_event(gpui::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    vcx.simulate_event(gpui::KeyUpEvent { keystroke });
    redraw(vcx);
    assert!(vcx.debug_bounds(editor("terminal", &second_id)).is_some());
    let add = vcx
        .debug_bounds(selector("terminal", "add", "button"))
        .unwrap();
    vcx.simulate_click(add.center(), Modifiers::default());
    redraw(vcx);
    vcx.simulate_input(" typed on add");
    redraw(vcx);
    app.read_with(vcx, |app, _| {
        let config = app.ai.pending_settings();
        let added = config.terminal_ai_actions.last().unwrap();
        assert!(added.name.ends_with(" typed on add"));
        assert_eq!(
            app.ai.action_editor().expanded(AiActionListKind::Terminal),
            Some(added.id.as_str())
        );
        assert_eq!(
            app.ai.action_editor().expanded(AiActionListKind::File),
            Some(file_id.as_str())
        );
    });
    app.update(vcx, |app, cx| app.cancel_settings(cx));
    app.read_with(vcx, |app, _| {
        assert_eq!(app.ai.pending_settings(), baseline);
        assert_eq!(
            app.ai.action_editor().expanded(AiActionListKind::Terminal),
            None
        );
        assert_eq!(
            app.ai.action_editor().expanded(AiActionListKind::File),
            None
        );
    });
}

#[test]
fn ai_rule_drafts_apply_while_collapsed_and_cancel_restores_the_applied_values() {
    use std::time::{Duration, Instant};

    let dir = TestConfigDir::new("nyaterm-ai-rules-apply");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, dir.path());
    let id = app.update(&mut cx, |app, cx| {
        app.open_page(NavItem::Settings, cx);
        let id = app.ai.pending_settings().terminal_ai_actions[0].id.clone();
        app.toggle_ai_agent_auto_match_skills(cx);
        app.ai
            .toggle_settings_action_editor(AiActionListKind::Terminal, &id);
        app.apply_ai_action_input(
            &format!("terminal.{id}.prompt"),
            "saved rule prompt".into(),
            cx,
        );
        app.ai
            .toggle_settings_action_editor(AiActionListKind::Terminal, &id);
        assert!(app.settings_draft_dirty());
        assert!(app.pending_settings_validation_error().is_none());
        app.apply_settings_draft(false, cx);
        id
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        if app.read_with(&cx, |app, _| !app.settings_draft_dirty()) {
            break;
        }
        assert!(Instant::now() < deadline, "settings apply did not complete");
        std::thread::sleep(Duration::from_millis(10));
    }
    app.update(&mut cx, |app, cx| {
        assert_eq!(
            app.ai.pending_settings().terminal_ai_actions[0].prompt,
            "saved rule prompt"
        );
        app.ai
            .toggle_settings_action_editor(AiActionListKind::Terminal, &id);
        app.apply_ai_action_input(
            &format!("terminal.{id}.prompt"),
            "discard this edit".into(),
            cx,
        );
        let applied = app.ai.pending_settings().agent_auto_match_skills;
        app.toggle_ai_agent_auto_match_skills(cx);
        assert_ne!(app.ai.pending_settings().agent_auto_match_skills, applied);
        app.cancel_settings(cx);
        assert_eq!(app.ai.pending_settings().agent_auto_match_skills, applied);
        assert_eq!(
            app.ai.pending_settings().terminal_ai_actions[0].prompt,
            "saved rule prompt"
        );
        assert_eq!(
            app.ai.action_editor().expanded(AiActionListKind::Terminal),
            None
        );
    });
}

#[test]
fn keyword_pickers_follow_only_the_expanded_rule_on_the_visible_tab() {
    use crate::models::KeywordHighlightEditorField;
    let dir = TestConfigDir::new("nyaterm-settings-keyword-pickers");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, dir.path());
    let picker = |cx: &gpui::App, id: &str| {
        app.read(cx)
            .settings_panel
            .read(cx)
            .keyword_color_pickers
            .get(id, KeywordHighlightEditorField::ColorDark)
            .cloned()
    };
    app.update(vcx, |app, cx| {
        app.focus_settings_tab(SettingsTab::TerminalGeneral, cx);
        let mut config = app.settings.keyword_config().clone();
        config.enabled = true;
        config.rules = ["first", "second"]
            .map(|id| nyaterm_core::KeywordHighlightRule {
                id: id.to_string(),
                ..Default::default()
            })
            .into();
        app.settings.replace_keyword_config(config);
        app.flush_settings_panel_snapshots(cx);
    });
    draw(&app, vcx);
    vcx.update(|_, cx| assert!(picker(cx, "first").is_none()));
    let expand = |vcx: &mut VisualTestContext, id: &str| {
        app.update(vcx, |app, cx| {
            app.expand_keyword_highlight_rule(id.to_string(), cx);
            app.flush_settings_panel_snapshots(cx);
        });
        draw(&app, vcx);
    };
    expand(vcx, "first");
    let first = vcx.update(|_, cx| {
        assert!(picker(cx, "second").is_none());
        picker(cx, "first").unwrap().downgrade()
    });
    expand(vcx, "second");
    vcx.update(|_, cx| {
        assert!(picker(cx, "first").is_none());
        assert!(first.upgrade().is_none());
        assert!(picker(cx, "second").is_some());
    });
    expand(vcx, "second");
    vcx.update(|_, cx| assert!(picker(cx, "second").is_none()));
    expand(vcx, "first");
    app.update(vcx, |app, cx| {
        app.focus_settings_tab(SettingsTab::General, cx);
        app.flush_settings_panel_snapshots(cx);
    });
    draw(&app, vcx);
    vcx.update(|_, cx| assert!(picker(cx, "first").is_none()));
    app.update(vcx, |app, cx| {
        app.focus_settings_tab(SettingsTab::TerminalGeneral, cx);
        app.flush_settings_panel_snapshots(cx);
    });
    draw(&app, vcx);
    vcx.update(|_, cx| assert!(picker(cx, "first").is_some()));
    app.update(vcx, |app, cx| {
        app.toggle_keyword_highlights(cx);
        app.flush_settings_panel_snapshots(cx);
    });
    draw(&app, vcx);
    vcx.update(|_, cx| assert!(picker(cx, "first").is_none()));
}

#[test]
fn section_selects_apply_to_the_live_draft_and_cancel_restores_the_original_settings() {
    use nyaterm_core::RecordingRotationPolicy;
    use nyaterm_settings_gpui::models::SettingsSelect;
    let dir = TestConfigDir::new("nyaterm-settings-section-selects");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, dir.path());
    let before = app.read_with(vcx, |app, _| app.settings.summary().clone());
    let choose =
        |vcx: &mut VisualTestContext, tab: SettingsTab, field: SettingsSelect, value: &str| {
            app.update(vcx, |app, cx| {
                app.focus_settings_tab(tab, cx);
                app.flush_settings_panel_snapshots(cx);
            });
            draw(&app, vcx);
            let select = app.read_with(vcx, |app, cx| {
                let id = field.id().into();
                assert!(app.selects.field(&id).is_none());
                app.settings_panel
                    .read(cx)
                    .selects
                    .field(&id)
                    .expect("select is mounted")
            });
            select.update(vcx, |_, cx| {
                cx.emit(nyaterm_ui::NyaSelectEvent::Changed(Some(value.into())))
            });
            vcx.run_until_parked();
        };
    choose(
        vcx,
        SettingsTab::TerminalGeneral,
        SettingsSelect::RecordingRotation,
        "size",
    );
    app.update(vcx, |app, _| {
        assert!(matches!(
            app.settings.summary().recording_rotation,
            RecordingRotationPolicy::Size { .. }
        ));
        app.settings.set_recording_rotation_size_mib(73);
    });
    choose(
        vcx,
        SettingsTab::TerminalGeneral,
        SettingsSelect::RecordingRotation,
        "size",
    );
    choose(
        vcx,
        SettingsTab::TerminalGeneral,
        SettingsSelect::Encoding,
        "invalid-encoding",
    );
    app.read_with(vcx, |app, _| {
        assert_eq!(
            app.settings.summary().interaction_default_encoding,
            before.interaction_default_encoding
        );
        assert!(
            nyaterm_i18n::available_locales()
                .iter()
                .any(|locale| app.shell.status()
                    == nyaterm_i18n::t!("terminal.encodingUnsupported", locale = locale.as_ref()))
        );
        assert_eq!(
            app.settings.summary().recording_rotation,
            RecordingRotationPolicy::Size {
                max_bytes: 73 * 1024 * 1024
            }
        );
    });
    choose(
        vcx,
        SettingsTab::Security,
        SettingsSelect::HostKeyPolicy,
        "strict",
    );
    app.update(vcx, |app, cx| {
        assert_eq!(app.settings.summary().host_key_policy, "strict");
        app.cancel_settings(cx);
        assert_eq!(
            app.settings.summary().host_key_policy,
            before.host_key_policy
        );
        assert_eq!(
            app.settings.summary().recording_rotation,
            before.recording_rotation
        );
    });
}

#[test]
fn settings_snapshots_share_registered_handles_and_exclude_workspace_prompts() {
    use crate::features::text_inputs::TextInputSetup;
    use std::rc::Rc;
    let dir = TestConfigDir::new("nyaterm-settings-registered-handles");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, dir.path());
    let (previous, weak) = cx.update_entity(&app, |app, cx| {
        app.open_page(NavItem::Settings, cx);
        app.focus_settings_tab(SettingsTab::TerminalGeneral, cx);
        app.flush_settings_panel_snapshots(cx);
        let previous = app.build_settings_snapshot(cx);
        let builds = app.settings_panel.read(cx).rebuild_count;
        let field = app.text_input("unrelated.prompt", "", TextInputSetup::default(), cx);
        app.number_input("unrelated.number", "5", Default::default(), cx);
        app.flush_settings_panel_snapshots(cx);
        let panel = app.settings_panel.read(cx);
        assert_eq!(panel.rebuild_count, builds);
        let current = app.build_settings_snapshot(cx);
        assert!(Rc::ptr_eq(
            &previous.text_inputs.registered,
            &current.text_inputs.registered
        ));
        assert!(Rc::ptr_eq(&previous.number_inputs, &current.number_inputs));
        assert!(!current.text_inputs.contains_key("unrelated.prompt"));
        assert!(!current.number_inputs.contains_key("unrelated.number"));
        app.forget_text_inputs("unrelated.");
        (previous, field.downgrade())
    });
    cx.run_until_parked();
    assert!(weak.upgrade().is_none());
    cx.update_entity(&app, |app, cx| {
        let id = "settings.terminal.local-shell";
        assert!(previous.text_inputs.contains_key(id));
        app.forget_text_inputs(id);
        let next = app.build_settings_snapshot(cx);
        assert!(!next.text_inputs.contains_key(id));
        assert!(previous.text_inputs.contains_key(id));
        assert!(Rc::ptr_eq(&previous.number_inputs, &next.number_inputs));
    });
}

#[test]
fn cloud_snapshot_projects_validation_and_connection_status_only_for_relevant_tabs() {
    use nyaterm_core::cloud_sync::provider_config::CloudSyncSecretDraft;

    let dir = TestConfigDir::new("nyaterm-settings-sync-projection");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, dir.path());
    cx.update_entity(&app, |app, cx| {
        app.open_page(NavItem::Settings, cx);
        let mut settings = nyaterm_core::CloudSyncSettings {
            enabled: true,
            provider: "github_gist".into(),
            ..Default::default()
        };
        settings.github_gist.gist_id = "example".into();
        app.cloud_sync
            .replace_settings(settings.clone(), Default::default());
        app.focus_settings_tab(SettingsTab::SyncBackup, cx);
        let before = app.build_settings_snapshot(cx);
        assert!(!before.cloud_sync.github_connected);
        assert_eq!(
            before.cloud_sync.validation_key,
            Some("settings.githubGistTokenRequired")
        );
        app.cloud_sync.replace_settings(
            settings.clone(),
            CloudSyncSecretDraft {
                github_token: "pending-fixture".into(),
                ..Default::default()
            },
        );
        let pending = app.build_settings_snapshot(cx);
        assert!(pending.cloud_sync.github_connected);
        assert!(pending.cloud_sync.validation_key.is_none());
        assert!(app.cloud_sync.settings().github_gist.access_token.is_none());
        settings.github_gist.access_token = Some("stored-fixture".into());
        app.cloud_sync
            .replace_settings(settings, Default::default());
        app.cloud_sync.set_status("test status");
        let stored = app.build_settings_snapshot(cx);
        assert!(stored.cloud_sync.github_connected);
        assert_eq!(stored.cloud_sync.status, "test status");
        app.focus_settings_tab(SettingsTab::Security, cx);
        let security = app.build_settings_snapshot(cx);
        assert!(security.cloud_sync.enabled);
        assert!(security.cloud_sync.gist_id.is_empty());
        assert!(security.cloud_sync.status.is_empty());
        assert!(!security.cloud_sync.github_connected);
        app.cloud_sync.toggle_enabled();
        let disabled = app.build_settings_snapshot(cx);
        assert!(!disabled.cloud_sync.enabled);
        assert!(security != disabled);
        app.focus_settings_tab(SettingsTab::General, cx);
        assert!(app.build_settings_snapshot(cx).cloud_sync.as_ref() == &Default::default());
    });
}

#[test]
fn sync_preview_requests_require_the_current_tab_generation_and_preview() {
    use nyaterm_settings_gpui::sections::cloud_sync_preview::{PreviewCommand, PreviewRequest};

    let dir = TestConfigDir::new("nyaterm-sync-preview-routing");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, dir.path());
    let (panel, generation) = cx.update_entity(&app, |app, cx| {
        app.open_page(NavItem::Settings, cx);
        app.focus_settings_tab(SettingsTab::General, cx);
        app.cloud_sync.toggle_enabled();
        assert!(app.settings_draft_dirty());
        app.cloud_sync.set_status("unchanged");
        (
            app.settings_panel.read(cx).sync_preview.clone(),
            app.cloud_sync.preview_generation(),
        )
    });
    let run = |cx: &mut TestAppContext, generation, has_preview| {
        cx.update_entity(&panel, |_, cx| {
            cx.emit(PreviewRequest {
                generation,
                has_preview,
                command: PreviewCommand::Run,
            })
        });
        cx.run_until_parked();
        cx.update_entity(&app, |app, _| {
            assert!(!app.cloud_sync.job_running());
            app.cloud_sync.status().to_string()
        })
    };
    assert_eq!(run(&mut cx, generation, false), "unchanged");
    cx.update_entity(&app, |app, cx| {
        app.focus_settings_tab(SettingsTab::SyncBackup, cx)
    });
    assert_eq!(run(&mut cx, generation.wrapping_sub(1), false), "unchanged");
    assert_eq!(run(&mut cx, generation, true), "unchanged");
    // A current request reaches the app, which still enforces draft validation.
    assert_eq!(
        run(&mut cx, generation, false),
        nyaterm_i18n::t!("settings.applySettingsFirst").to_string()
    );
}

#[test]
fn cloud_provider_select_applies_only_on_the_live_sync_tab() {
    let dir = TestConfigDir::new("nyaterm-cloud-provider-select");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, dir.path());
    let before = app.update(vcx, |app, cx| {
        let mut summary = app.settings.summary().clone();
        summary.has_master_password = true;
        app.settings.replace_summary(summary);
        app.settings.rebase_master_password();
        app.focus_settings_tab(SettingsTab::SyncBackup, cx);
        app.flush_settings_panel_snapshots(cx);
        assert!(app.cloud_sync_form_enabled());
        app.cloud_sync.settings().provider.clone()
    });
    draw(&app, vcx);
    let select = app.read_with(vcx, |app, cx| {
        let id = "cloud-provider-select".into();
        assert!(app.selects.field(&id).is_none());
        app.settings_panel.read(cx).selects.field(&id).unwrap()
    });
    let choose = |vcx: &mut VisualTestContext, provider: &str| {
        select.update(vcx, |_, cx| {
            cx.emit(nyaterm_ui::NyaSelectEvent::Changed(Some(provider.into())))
        });
        vcx.run_until_parked();
    };
    choose(vcx, "s3");
    app.update(vcx, |app, cx| {
        assert_eq!(app.cloud_sync.settings().provider, "s3");
        app.focus_settings_tab(SettingsTab::General, cx);
    });
    choose(vcx, "google_drive");
    app.update(vcx, |app, cx| {
        assert_eq!(app.cloud_sync.settings().provider, "s3");
        app.cancel_settings(cx);
        assert_eq!(app.cloud_sync.settings().provider, before);
    });
}
