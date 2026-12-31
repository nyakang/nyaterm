mod approvals;
mod composer_height;
mod history_and_streaming;
mod native_decisions;
mod native_probe;
mod pickers;
mod process_layout;
mod questionnaire;
mod questionnaire_probe;
mod text_selection;
mod transcript_invalidation;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use super::layout::AiPanelLayout;
use super::{AiAgentStepPresentation, AiMentionCandidate, AiPanel, AiPanelSnapshot};
use crate::features::ai::panel::transcript::{AiTranscriptRow, transcript_update};
use crate::features::runtime_jobs::{AiAgentStepStatus, AiAgentStepView};
use gpui::{
    AppContext as _, Bounds, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, Render, Styled as _, TestAppContext, VisualTestContext, div, px,
};
use nyaterm_core::{
    AgentCommandExecutionMode, AiAgentKind, AiCommandCard, AiMessage, AiMessageRole, AiMode,
    AiModelConfigItem, AiModelSource, AiProviderKind, AiSettings, AppRuntime, RuntimeMode,
};
use nyaterm_ui::NyaInputEvent;

use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
use crate::features::{NyaTermApp, runtime_jobs::AiChatJobOutput};
use crate::models::SettingsTab;
use crate::test_support::TestConfigDir;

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

struct AppHost {
    app: Entity<NyaTermApp>,
}

impl Render for AppHost {
    fn render(
        &mut self,
        _window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl IntoElement {
        let app = self.app.read(cx);
        div()
            .w(px(360.))
            .h(px(720.))
            .flex()
            .gap_1()
            .child(
                div().flex_1().min_h_0().overflow_hidden().child(
                    app.ai_panel
                        .clone()
                        .cached(crate::features::layout::cached_panel_style()),
                ),
            )
            .child(
                div().w(px(260.)).min_h_0().overflow_hidden().child(
                    app.connection_panel
                        .clone()
                        .cached(crate::features::layout::cached_panel_style()),
                ),
            )
            .child(
                div().w(px(260.)).min_h_0().overflow_hidden().child(
                    app.transfer_panel
                        .clone()
                        .cached(crate::features::layout::cached_panel_style()),
                ),
            )
            .child(
                div().w(px(260.)).min_h_0().overflow_hidden().child(
                    app.settings_panel
                        .clone()
                        .cached(crate::features::layout::cached_panel_style()),
                ),
            )
    }
}

fn hosted(cx: &mut TestAppContext, root: &Path) -> (Entity<NyaTermApp>, VisualTestContext) {
    let app = app(cx, root);
    cx.update_entity(&app, |app, cx| {
        app.sync_component_theme(cx);
        app.flush_ai_panel_snapshot(cx);
        app.flush_connection_panel_snapshot(cx);
        app.flush_transfer_panel_snapshot(cx);
        app.flush_settings_panel_snapshots(cx);
    });
    let host_app = app.clone();
    let (_, mut vcx) = cx.add_window_view(move |_, _| AppHost {
        app: host_app.clone(),
    });
    vcx.run_until_parked();
    for _ in 0..3 {
        vcx.update(|window, cx| {
            app.update(cx, |_, cx| cx.notify());
            _ = window.draw(cx);
        });
        vcx.run_until_parked();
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

fn ai_paints(app: &Entity<NyaTermApp>, cx: &mut gpui::App) -> usize {
    app.read(cx).ai_panel.read(cx).paint_count()
}

fn ai_snapshot_sets(app: &Entity<NyaTermApp>, cx: &mut gpui::App) -> usize {
    app.read(cx).ai_panel.read(cx).snapshot_set_count()
}

fn connection_paints(app: &Entity<NyaTermApp>, cx: &mut gpui::App) -> usize {
    app.read(cx).connection_panel.read(cx).paint_count()
}

fn transfer_paints(app: &Entity<NyaTermApp>, cx: &mut gpui::App) -> usize {
    app.read(cx).transfer_panel.read(cx).paint_count()
}

fn settings_paints(app: &Entity<NyaTermApp>, cx: &mut gpui::App) -> usize {
    app.read(cx).settings_panel.read(cx).paint_count()
}

#[test]
fn detected_terminal_error_refreshes_ai_panel_only() {
    let test_dir = TestConfigDir::new("nyaterm-ai-panel");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, test_dir.path());
    let before_snapshots = vcx.update(|_, cx| ai_snapshot_sets(&app, cx));
    let before_ai_paints = vcx.update(|_, cx| ai_paints(&app, cx));
    let before_connection_paints = vcx.update(|_, cx| connection_paints(&app, cx));
    let before_transfer_paints = vcx.update(|_, cx| transfer_paints(&app, cx));
    let before_settings_paints = vcx.update(|_, cx| settings_paints(&app, cx));

    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            assert!(app.ai.note_detected_error(
                "session-a".to_string(),
                "permission denied".to_string(),
                Instant::now(),
            ));
            app.defer_ai_panel_snapshot_flush(cx);
        });
    });
    vcx.run_until_parked();

    assert_eq!(
        vcx.update(|_, cx| ai_snapshot_sets(&app, cx)),
        before_snapshots + 1,
        "detected terminal errors should rebuild the AiPanel snapshot"
    );
    draw(&app, vcx);
    assert!(
        vcx.update(|_, cx| ai_paints(&app, cx)) > before_ai_paints,
        "the AiPanel should repaint after its snapshot changes"
    );
    assert_eq!(
        vcx.update(|_, cx| connection_paints(&app, cx)),
        before_connection_paints,
        "AI-owned refreshes must not repaint the connections panel"
    );
    assert_eq!(
        vcx.update(|_, cx| transfer_paints(&app, cx)),
        before_transfer_paints,
        "AI-owned refreshes must not repaint the transfer panel"
    );
    assert_eq!(
        vcx.update(|_, cx| settings_paints(&app, cx)),
        before_settings_paints,
        "AI-owned refreshes must not repaint the settings panel"
    );
}

#[test]
fn repeated_ai_refresh_requests_coalesce() {
    let test_dir = TestConfigDir::new("nyaterm-ai-panel");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, test_dir.path());
    let before = vcx.update(|_, cx| ai_snapshot_sets(&app, cx));

    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.defer_ai_panel_snapshot_flush(cx);
            app.defer_ai_panel_snapshot_flush(cx);
            app.defer_ai_panel_snapshot_flush(cx);
        });
    });
    vcx.run_until_parked();

    let after = vcx.update(|_, cx| ai_snapshot_sets(&app, cx));
    assert_eq!(
        after,
        before + 1,
        "same-cycle refresh requests should build/set one snapshot"
    );

    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.defer_ai_panel_snapshot_flush(cx);
        });
    });
    vcx.run_until_parked();

    assert_eq!(
        vcx.update(|_, cx| ai_snapshot_sets(&app, cx)),
        after + 1,
        "a completed flush must not lock out the next refresh request"
    );

    let after_single = vcx.update(|_, cx| ai_snapshot_sets(&app, cx));
    vcx.update(|_, cx| {
        let panel = app.read(cx).ai_panel.clone();
        panel.update(cx, |panel, cx| {
            panel.with_app(cx, |app, cx| {
                app.defer_ai_panel_snapshot_flush(cx);
            });
        });
    });
    vcx.run_until_parked();

    assert_eq!(
        vcx.update(|_, cx| ai_snapshot_sets(&app, cx)),
        after_single + 1,
        "with_app fallback plus an explicit refresh should still coalesce"
    );
}

#[test]
fn ai_header_running_transition_notifies_root() {
    let test_dir = TestConfigDir::new("nyaterm-ai-panel");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = app(&mut cx, test_dir.path());
    cx.update_entity(&app, |app, cx| {
        app.sync_component_theme(cx);

        let idle = app.ai_header_presentation();
        assert!(!idle.running);
        assert_eq!(idle.conversation_title, nyaterm_i18n::t!("ai.newChat"));
        let launch = app
            .ai
            .begin_chat_request("inspect".to_string(), AiMode::Ask, None);
        let running = app.ai_header_presentation();
        assert!(running.running);
        assert_eq!(running.conversation_title, "inspect");
        assert_ne!(idle, running, "idle -> running should move the header");

        assert!(app.ai.apply_chat_delta(launch.job_id, "hello", None));
        assert_eq!(
            app.ai_header_presentation(),
            running,
            "ordinary streaming deltas must not move the root header projection"
        );

        app.ai
            .finish_chat_job(
                launch.job_id,
                launch.session_id,
                Ok(AiChatJobOutput {
                    metadata: None,
                    native_decision: None,
                    mode: AiMode::Ask,
                    text: "done".to_string(),
                    reasoning: None,
                    command_cards: Vec::new(),
                    auto_execute_first: false,
                    approval_note: None,
                }),
            )
            .expect("matching job should finish");
        let finished = app.ai_header_presentation();
        assert!(!finished.running);
        assert_ne!(running, finished, "running -> idle should move the header");

        let cancel_launch = app
            .ai
            .begin_chat_request("cancel me".to_string(), AiMode::Ask, None);
        let cancel_running = app.ai_header_presentation();
        assert!(cancel_running.running);
        assert_eq!(cancel_running.conversation_title, "inspect");
        app.ai.cancel_chat_and_agent();
        assert!(
            cancel_launch
                .cancel
                .load(std::sync::atomic::Ordering::Relaxed)
        );
        let cancelled = app.ai_header_presentation();
        assert!(!cancelled.running);
        assert_ne!(
            cancel_running, cancelled,
            "cancel should move running back to idle"
        );

        let execution_before = app.ai_header_presentation();
        app.ai
            .set_settings_command_mode(AgentCommandExecutionMode::Auto);
        let execution_after = app.ai_header_presentation();
        assert_ne!(
            execution_before, execution_after,
            "execution mode is part of the root header projection"
        );

        let settings = AiSettings {
            models: vec![
                AiModelConfigItem {
                    supported_reasoning_efforts: None,
                    backend: Default::default(),
                    id: "openai:model-a".to_string(),
                    name: "Model A".to_string(),
                    provider_kind: Some(AiProviderKind::Openai),
                    credential_id: None,
                    enabled: true,
                    source: AiModelSource::Manual,
                    last_seen_at: None,
                },
                AiModelConfigItem {
                    supported_reasoning_efforts: None,
                    backend: Default::default(),
                    id: "openai:model-b".to_string(),
                    name: "Model B".to_string(),
                    provider_kind: Some(AiProviderKind::Openai),
                    credential_id: None,
                    enabled: true,
                    source: AiModelSource::Manual,
                    last_seen_at: None,
                },
            ],
            default_model_id: Some("openai:model-a".to_string()),
            ..AiSettings::default()
        };
        app.ai.replace_settings_config(settings, true);
        let model_before = app.ai_header_presentation();
        app.ai.set_settings_default_model("openai:model-b");
        let model_after = app.ai_header_presentation();
        assert_ne!(
            model_before, model_after,
            "selected model is part of the root header projection"
        );
        assert_eq!(model_after.model_label, "Model B");

        app.ai.set_chat_run_mode(AiMode::Ask, AiAgentKind::Nyaterm);
        let ask = app.ai_header_presentation();
        app.ai
            .set_chat_run_mode(AiMode::Agent, AiAgentKind::Nyaterm);
        let agent = app.ai_header_presentation();
        assert_ne!(ask.mode_label, agent.mode_label);
        assert!(agent.mode_label.contains("NyaTerm"));
        assert_eq!(agent.conversation_title, "inspect");
        let before_new = app.ai_header_presentation();
        app.start_new_ai_chat(cx);
        let new_chat = app.ai_header_presentation();
        assert_eq!(new_chat.conversation_title, nyaterm_i18n::t!("ai.newChat"));
        assert!(app.notify_root_if_ai_header_changed(before_new, cx));
    });
}

#[test]
fn unrelated_app_notify_does_not_repaint_cached_ai_panel() {
    let test_dir = TestConfigDir::new("nyaterm-ai-panel");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, test_dir.path());
    let before = vcx.update(|_, cx| ai_paints(&app, cx));
    assert!(
        before > 0,
        "the panel must have painted at least once, or this proves nothing"
    );

    for _ in 0..5 {
        draw(&app, vcx);
    }

    assert_eq!(
        vcx.update(|_, cx| ai_paints(&app, cx)),
        before,
        "unrelated app notifies must not repaint the cached AI panel"
    );
}

#[test]
fn streaming_delta_repaints_ai_panel_without_repainting_sibling_panels() {
    let test_dir = TestConfigDir::new("nyaterm-ai-panel");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, test_dir.path());

    let before = vcx.update(|_, cx| {
        (
            ai_paints(&app, cx),
            connection_paints(&app, cx),
            transfer_paints(&app, cx),
            settings_paints(&app, cx),
        )
    });

    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            let launch = app
                .ai
                .begin_chat_request("inspect".to_string(), AiMode::Ask, None);
            assert!(app.ai.apply_chat_delta(launch.job_id, "hello", None));
            app.flush_ai_panel_snapshot(cx);
        });
    });
    vcx.update(|window, cx| {
        _ = window.draw(cx);
    });
    vcx.run_until_parked();

    let after = vcx.update(|_, cx| {
        (
            ai_paints(&app, cx),
            connection_paints(&app, cx),
            transfer_paints(&app, cx),
            settings_paints(&app, cx),
        )
    });
    assert!(after.0 > before.0, "streaming delta must repaint AI panel");
    assert_eq!(after.1, before.1, "connections panel must stay cached");
    assert_eq!(after.2, before.2, "transfers panel must stay cached");
    assert_eq!(after.3, before.3, "settings panel must stay cached");
}

#[test]
fn prompt_subscription_refreshes_snapshot_before_next_paint() {
    let test_dir = TestConfigDir::new("nyaterm-ai-panel");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, test_dir.path());
    let prompt_input = vcx.update(|_, cx| {
        app.read(cx)
            .ai_panel
            .read(cx)
            .snapshot()
            .expect("hosted panel has snapshot")
            .prompt_input
            .clone()
    });

    vcx.update(|_, cx| {
        prompt_input.update(cx, |_, cx| {
            cx.emit(NyaInputEvent::Changed("explain status".to_string()));
        });
        assert_eq!(
            app.read(cx)
                .ai_panel
                .read(cx)
                .snapshot()
                .expect("snapshot remains available")
                .prompt_draft,
            "",
            "the snapshot must wait for the deferred input flush"
        );
    });
    vcx.run_until_parked();

    vcx.update(|window, cx| {
        let snapshot = app.read(cx).ai_panel.read(cx).snapshot().cloned();
        assert_eq!(
            snapshot.expect("deferred flush ran").prompt_draft,
            "explain status"
        );
        _ = window.draw(cx);
    });
}

struct CompactAiHost {
    panel: Entity<AiPanel>,
    width: f32,
    height: f32,
}

impl Render for CompactAiHost {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
            .debug_selector(|| "ai-compact-host".to_string())
            .w(px(self.width))
            .h(px(self.height))
            .child(self.panel.clone())
    }
}

fn compact_app(cx: &mut TestAppContext, root: &Path) -> Entity<NyaTermApp> {
    let app = app(cx, root);
    cx.update_entity(&app, |app, cx| {
        app.sync_component_theme(cx);
        let mut settings = app.ai.settings_config_cloned();
        settings.enabled = true;
        settings.models = vec![AiModelConfigItem {
            id: "fixture".to_string(),
            name: "A long model name that must truncate in a narrow panel".to_string(),
            provider_kind: Some(AiProviderKind::OpenaiCompatible),
            credential_id: None,
            enabled: true,
            source: AiModelSource::Manual,
            backend: Default::default(),
            last_seen_at: None,
            supported_reasoning_efforts: None,
        }];
        settings.default_model_id = Some("fixture".to_string());
        app.ai.replace_settings_config(settings, false);
        app.flush_ai_panel_snapshot(cx);
    });
    app
}

fn compact_host(cx: &mut TestAppContext, root: &Path) -> (Entity<NyaTermApp>, VisualTestContext) {
    sized_host(cx, root, 320.)
}

fn sized_host(
    cx: &mut TestAppContext,
    root: &Path,
    width: f32,
) -> (Entity<NyaTermApp>, VisualTestContext) {
    let app = compact_app(cx, root);
    let panel = app.read_with(cx, |app, _| app.ai_panel.clone());
    let (_, mut vcx) = cx.add_window_view(move |_, _| CompactAiHost {
        panel,
        width,
        height: 800.,
    });
    compact_draw(&app, &mut vcx);
    (app, vcx)
}

fn compact_draw(app: &Entity<NyaTermApp>, vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    for _ in 0..2 {
        vcx.update(|window, cx| {
            app.read(cx)
                .ai_panel
                .clone()
                .update(cx, |_, cx| cx.notify());
            window.refresh();
            _ = window.draw(cx);
        });
        vcx.run_until_parked();
    }
}

fn edit_panel_snapshot(
    app: &Entity<NyaTermApp>,
    vcx: &mut VisualTestContext,
    edit: impl FnOnce(&mut AiPanelSnapshot),
) {
    vcx.update(|_, cx| {
        let panel = app.read(cx).ai_panel.clone();
        panel.update(cx, |panel, cx| {
            let mut snapshot = panel.snapshot().unwrap().clone();
            edit(&mut snapshot);
            panel.set_snapshot(snapshot, cx);
        });
    });
    compact_draw(app, vcx);
}

#[test]
fn narrow_ai_panel_centers_empty_state_and_keeps_compact_controls_inside_composer() {
    let root = TestConfigDir::new("nyaterm-ai-compact");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (_, ref mut vcx) = compact_host(&mut cx, root.path());
    let viewport = vcx.debug_bounds("ai-transcript-viewport").unwrap();
    let empty = vcx.debug_bounds("ai-empty-transcript").unwrap();
    assert!((empty.center().y - viewport.center().y).abs() < px(16.));
    let composer = vcx.debug_bounds("ai-composer").unwrap();
    let prompt = vcx.debug_bounds("ai-prompt").unwrap();
    let mode = vcx.debug_bounds("ai-work-mode-toggle").unwrap();
    let model = vcx.debug_bounds("ai-model-control").unwrap();
    let send = vcx.debug_bounds("ai-send-control").unwrap();
    assert!(
        prompt.size.height >= px(48.),
        "an empty prompt starts at three rows, got {:?}",
        prompt.size.height
    );
    assert!(
        composer.size.height <= px(220.),
        "compact composer is a three-row prompt and two control rows, got {:?}",
        composer.size.height
    );
    for control in [mode, model, send] {
        assert!(control.top() >= prompt.bottom());
        assert!(control.left() >= composer.left());
        assert!(control.right() <= composer.right());
    }
    assert!(
        mode.top() >= model.bottom(),
        "session configuration sits below the card toolbar"
    );
    assert!((model.center().y - send.center().y).abs() <= px(2.));
    assert!(model.right() <= send.left());
}

#[test]
fn narrow_ai_setup_only_opens_model_settings_from_the_button() {
    let root = TestConfigDir::new("nyaterm-ai-setup");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = sized_host(&mut cx, root.path(), 266.);
    edit_panel_snapshot(&app, vcx, |snapshot| {
        snapshot.selected_model_id = None;
        snapshot.selected_model_exists = false;
        snapshot.enabled_models = Arc::from([]);
    });

    let viewport = vcx.debug_bounds("ai-transcript-viewport").unwrap();
    let hint = vcx.debug_bounds("ai-setup-hint").unwrap();
    let button = vcx.debug_bounds("ai-setup-action").unwrap();
    assert!(hint.bottom() < button.top());
    for bounds in [hint, button] {
        assert!((bounds.center().x - viewport.center().x).abs() <= px(1.));
        assert!(bounds.left() >= viewport.left() && bounds.right() <= viewport.right());
        assert!(bounds.top() >= viewport.top() && bounds.bottom() <= viewport.bottom());
    }

    vcx.simulate_click(hint.center(), gpui::Modifiers::default());
    vcx.update(|_, cx| assert!(!app.read(cx).settings_tab_is_open()));
    vcx.simulate_click(button.center(), gpui::Modifiers::default());
    vcx.update(|_, cx| {
        let app = app.read(cx);
        assert!(app.settings_tab_is_open());
        assert_eq!(app.shell.settings_active_tab(), SettingsTab::AiModels);
    });
}

#[test]
fn ai_prompt_grows_with_its_lines_up_to_six_rows() {
    let root = TestConfigDir::new("nyaterm-ai-prompt-grow");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = compact_host(&mut cx, root.path());
    let prompt_height = |text: &str, vcx: &mut VisualTestContext| {
        vcx.update(|_, cx| {
            app.update(cx, |app, cx| app.set_ai_prompt_draft(text.to_string(), cx));
        });
        compact_draw(&app, vcx);
        vcx.debug_bounds("ai-prompt").unwrap().size.height
    };
    let one = prompt_height("one", vcx);
    let three = prompt_height("1\n2\n3", vcx);
    let four = prompt_height("1\n2\n3\n4", vcx);
    let six = prompt_height("1\n2\n3\n4\n5\n6", vcx);
    let many = prompt_height(&vec!["line"; 20].join("\n"), vcx);
    assert_eq!(
        one, three,
        "the prompt starts at three rows: {one:?} {three:?}"
    );
    assert!(three < four && four < six, "{three:?} {four:?} {six:?}");
    assert_eq!(six, many, "the prompt stops growing at six rows");
}

#[test]
fn ai_composer_min_height_raises_the_prompt_box() {
    let root = TestConfigDir::new("nyaterm-ai-composer-floor");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = compact_host(&mut cx, root.path());
    let natural = vcx.debug_bounds("ai-prompt").unwrap().size.height;
    let floor = natural + px(120.);

    edit_panel_snapshot(&app, vcx, |snapshot| {
        snapshot.composer_min_height = f32::from(floor);
    });
    let raised = vcx.debug_bounds("ai-prompt").unwrap().size.height;
    assert_eq!(
        raised, floor,
        "a dragged composer height pins the prompt box exactly"
    );
}

fn assert_inside(outer: Bounds<Pixels>, inner: Bounds<Pixels>, what: &str) {
    assert!(
        inner.left() >= outer.left() - px(0.5) && inner.right() <= outer.right() + px(0.5),
        "{what} {inner:?} overflows {outer:?}"
    );
}

#[test]
fn narrowest_ai_panel_keeps_context_and_composer_controls_inside() {
    let root = TestConfigDir::new("nyaterm-ai-309");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = sized_host(&mut cx, root.path(), 309.);
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.set_ai_run_mode(AiMode::Agent, AiAgentKind::Nyaterm, cx);
        });
    });
    compact_draw(&app, vcx);
    assert_eq!(
        app.read_with(vcx, |app, cx| app.ai_panel.read(cx).layout()),
        AiPanelLayout::Compact
    );
    let host = vcx.debug_bounds("ai-compact-host").unwrap();
    for id in [
        "ai-composer",
        "ai-work-mode-toggle",
        "ai-agent-kind-control",
        "ai-model-control",
        "ai-execution-mode-chip",
        "ai-send-control",
    ] {
        let bounds = vcx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("{id} should render in agent mode"));
        assert_inside(host, bounds, id);
    }
}

#[test]
fn narrow_codex_composer_keeps_both_dynamic_selectors_and_send_visible() {
    use nyaterm_agent_client::acp::{CodexCatalog, CodexModel};
    use nyaterm_core::ai::external_agents::ExternalAgentProfile;

    let root = TestConfigDir::new("nyaterm-codex-composer");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = sized_host(&mut cx, root.path(), 309.);
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            let mut profile = ExternalAgentProfile::new("work".into(), "codex");
            profile.enabled = true;
            let kind = profile.agent_kind();
            let mut settings = app.ai.settings_config_cloned();
            settings.external_agents = Some(vec![profile]);
            app.ai.replace_settings_config(settings, true);
            app.ai.set_chat_run_mode(AiMode::Agent, kind);
            let (_, ticket) = app.ai.begin_codex_catalog(false).unwrap();
            app.ai.finish_codex_catalog(
                "work",
                &ticket,
                Some(CodexCatalog {
                    default_model: Some("model".into()),
                    models: vec![CodexModel {
                        id: "model".into(),
                        name: "Very long model name for compact windows".into(),
                        efforts: vec!["low".into(), "high".into()],
                    }],
                }),
            );
            app.flush_ai_panel_snapshot(cx);
        });
    });
    compact_draw(&app, vcx);
    let host = vcx.debug_bounds("ai-compact-host").unwrap();
    for id in [
        "ai-codex-model-control",
        "ai-codex-effort-control",
        "ai-send-control",
    ] {
        let bounds = vcx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"));
        assert_inside(host, bounds, id);
        assert!(bounds.size.width > px(16.));
    }
    let model = vcx.debug_bounds("ai-codex-model-control").unwrap();
    let effort = vcx.debug_bounds("ai-codex-effort-control").unwrap();
    let send = vcx.debug_bounds("ai-send-control").unwrap();
    let chip = vcx.debug_bounds("ai-execution-mode-chip").unwrap();
    let runtime = vcx.debug_bounds("ai-agent-kind-control").unwrap();
    assert!(model.right() <= effort.left() && effort.right() <= send.left());
    assert!(chip.size.width > px(28.) && chip.left() >= runtime.right());
    assert_inside(host, chip, "agent permissions");
    vcx.simulate_click(model.center(), gpui::Modifiers::default());
    // Start from Auto regardless of which item the popup initially highlights.
    vcx.simulate_keystrokes("home down enter");
    compact_draw(&app, vcx);
    let effort = vcx.debug_bounds("ai-codex-effort-control").unwrap();
    vcx.simulate_click(effort.center(), gpui::Modifiers::default());
    vcx.simulate_keystrokes("end enter");
    compact_draw(&app, vcx);
    let selected = app.read_with(vcx, |app, _| app.ai.codex_selection().unwrap());
    assert_eq!(selected.model.as_deref(), Some("model"));
    assert_eq!(selected.effort.as_deref(), Some("high"));
}

#[test]
fn execution_mode_menu_opens_from_the_composer_inside_the_panel() {
    let root = TestConfigDir::new("nyaterm-ai-exec-menu");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = sized_host(&mut cx, root.path(), 309.);
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.set_ai_run_mode(AiMode::Agent, AiAgentKind::Nyaterm, cx);
        });
    });
    compact_draw(&app, vcx);
    let chip = vcx.debug_bounds("ai-execution-mode-chip").unwrap();
    vcx.simulate_click(chip.center(), gpui::Modifiers::default());
    compact_draw(&app, vcx);
    let host = vcx.debug_bounds("ai-compact-host").unwrap();
    let menu = vcx
        .debug_bounds("ai-execution-mode-menu")
        .expect("clicking the chip opens the menu");
    assert_inside(host, menu, "execution menu");
    assert!(
        menu.bottom() <= chip.top() + px(1.),
        "the menu opens upward from the chip"
    );

    vcx.simulate_click(chip.center(), gpui::Modifiers::default());
    compact_draw(&app, vcx);
    assert!(
        vcx.debug_bounds("ai-execution-mode-menu").is_none(),
        "a second click on the chip closes the menu"
    );
}

#[test]
fn codex_toolbar_requires_its_own_full_access_confirmation_and_can_edit_custom_rules() {
    use nyaterm_ui::{NyaDialogWindowExt as _, nya_root};

    let root = TestConfigDir::new("nyaterm-codex-toolbar-policy");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let app = compact_app(&mut cx, root.path());
    let panel = app.read_with(&cx, |app, _| app.ai_panel.clone());
    let (_, ref mut vcx) = cx.add_window_view(move |window, cx| {
        let view = cx.new(|_| CompactAiHost {
            panel,
            width: 420.,
            height: 800.,
        });
        nya_root(view, window, cx)
    });
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.ai
                .edit_external_profile("builtin-codex", "enabled", String::new())
                .unwrap();
            let mut settings = app.ai.pending_settings();
            settings.agent_command_execution_mode = AgentCommandExecutionMode::Auto;
            app.ai.replace_settings_config(settings, true);
            app.set_ai_run_mode(AiMode::Agent, AiAgentKind::Acp("builtin-codex".into()), cx);
        });
    });
    compact_draw(&app, vcx);
    let click = |vcx: &mut VisualTestContext, id: &'static str| {
        let rect = vcx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"));
        vcx.simulate_click(rect.center(), gpui::Modifiers::default());
        compact_draw(&app, vcx);
    };
    for action in ["nya-dialog-cancel-button", "nya-dialog-action-button"] {
        click(vcx, "ai-execution-mode-chip");
        click(vcx, "ai-exec-auto");
        vcx.update(|window, cx| {
            assert!(window.has_active_nya_dialog(cx));
            assert_eq!(
                app.read(cx).ai_header_presentation().execution_mode,
                Some(AgentCommandExecutionMode::ConfirmEach)
            );
        });
        click(vcx, action);
    }
    for (next, expected) in [
        ("ai-exec-smart", AgentCommandExecutionMode::Auto),
        ("ai-exec-confirm", AgentCommandExecutionMode::Smart),
    ] {
        assert_eq!(
            app.read_with(vcx, |app, _| app.ai.command_execution_mode()),
            Some(expected)
        );
        click(vcx, "ai-execution-mode-chip");
        click(vcx, next);
    }
    app.read_with(vcx, |app, _| {
        assert_eq!(
            app.ai.command_execution_mode(),
            Some(AgentCommandExecutionMode::ConfirmEach)
        );
        assert_eq!(
            app.ai.settings_config().agent_command_execution_mode,
            AgentCommandExecutionMode::Auto
        );
    });
    use nyaterm_core::AiPermissionMode;
    use nyaterm_core::ai::external_agents::permissions::Rule;
    let current = |vcx: &mut VisualTestContext| {
        app.read_with(vcx, |app, _| app.ai.profile_policy().unwrap().current)
    };
    click(vcx, "ai-execution-mode-chip");
    click(vcx, "ai-exec-observer");
    assert_eq!(
        current(vcx).matching_preset(),
        Some(AiPermissionMode::Observer)
    );
    // Profile-level Observer can be changed back without lifting the shared restriction.
    click(vcx, "ai-execution-mode-chip");
    click(vcx, "ai-exec-confirm");
    for action in ["ai-rules-cancel", "ai-rules-apply"] {
        click(vcx, "ai-execution-mode-chip");
        click(vcx, "ai-exec-custom");
        click(vcx, "ai-rule-ReadFiles-Allow");
        assert_eq!(current(vcx).read_files, Rule::Ask);
        click(vcx, action);
        assert!(vcx.debug_bounds("ai-execution-mode-menu").is_none());
    }
    assert_eq!(current(vcx).matching_preset(), None);
    assert_eq!(current(vcx).read_files, Rule::Allow);
    assert_eq!(current(vcx).commands, Rule::Ask);
    assert_eq!(current(vcx).delete_files, Rule::Ask);
    click(vcx, "ai-execution-mode-chip");
    click(vcx, "ai-exec-custom");
    click(vcx, "ai-rule-Commands-Allow");
    click(vcx, "ai-rules-apply");
    vcx.update(|window, cx| assert!(window.has_active_nya_dialog(cx)));
    click(vcx, "nya-dialog-action-button");
    assert_eq!(current(vcx).commands, Rule::Allow);
    assert_eq!(current(vcx).read_files, Rule::Allow);
    assert_eq!(current(vcx).delete_files, Rule::Ask);
}

#[test]
fn ask_then_agent_restores_the_previous_agent_runtime() {
    let root = TestConfigDir::new("nyaterm-ai-mode-memory");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = compact_host(&mut cx, root.path());
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.ai
                .edit_external_profile("builtin-codex", "enabled", String::new())
                .unwrap();
            let settings = app.ai.pending_settings();
            app.ai.replace_settings_config(settings, true);
            app.set_ai_run_mode(AiMode::Agent, AiAgentKind::Codex, cx);
        });
    });
    compact_draw(&app, vcx);
    let mode = vcx.debug_bounds("ai-work-mode-toggle").unwrap();
    vcx.simulate_click(
        gpui::point(mode.left() + px(24.), mode.center().y),
        gpui::Modifiers::default(),
    );
    compact_draw(&app, vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app.ai.chat_run_mode()),
        AiMode::Ask
    );
    assert!(vcx.debug_bounds("ai-agent-kind-control").is_none());
    assert!(vcx.debug_bounds("ai-execution-mode-chip").is_none());

    let mode = vcx.debug_bounds("ai-work-mode-toggle").unwrap();
    vcx.simulate_click(
        gpui::point(mode.right() - px(24.), mode.center().y),
        gpui::Modifiers::default(),
    );
    compact_draw(&app, vcx);
    app.read_with(vcx, |app, _| {
        assert_eq!(app.ai.chat_run_mode(), AiMode::Agent);
        assert_eq!(app.ai.chat_agent_kind(), AiAgentKind::Codex);
    });
}

#[test]
fn enter_while_running_keeps_the_draft_and_starts_nothing() {
    let root = TestConfigDir::new("nyaterm-ai-enter-running");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = compact_host(&mut cx, root.path());
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.ai
                .begin_chat_request("first".to_string(), AiMode::Ask, None);
            app.set_ai_prompt_draft("follow-up", cx);
        });
    });
    compact_draw(&app, vcx);
    let messages_before = app.read_with(vcx, |app, _| app.ai.chat_messages().len());
    let prompt_input = vcx.update(|_, cx| {
        app.read(cx)
            .ai_panel
            .read(cx)
            .snapshot()
            .expect("hosted panel has snapshot")
            .prompt_input
            .clone()
    });
    vcx.update(|_, cx| {
        prompt_input.update(cx, |_, cx| {
            cx.emit(NyaInputEvent::Submitted("follow-up".to_string()));
        });
    });
    compact_draw(&app, vcx);
    app.read_with(vcx, |app, _| {
        assert!(app.ai.chat_or_agent_is_running());
        assert_eq!(app.ai.chat_prompt_draft(), "follow-up");
        assert_eq!(app.ai.chat_messages().len(), messages_before);
    });
    assert!(vcx.debug_bounds("ai-run-status").is_none());
    assert!(
        vcx.debug_bounds("ai-send-control").is_some(),
        "a running request keeps Stop on the send button"
    );
}

#[test]
fn mention_picker_reveals_keyboard_selection_beyond_eight_sessions() {
    let root = TestConfigDir::new("nyaterm-ai-mentions");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = compact_host(&mut cx, root.path());
    edit_panel_snapshot(&app, vcx, |snapshot| {
        snapshot.mention_open = true;
        snapshot.mention_index = 10;
        snapshot.mention_candidates = (0..12)
            .map(|index| AiMentionCandidate {
                session_id: format!("fixture-{index}"),
                label: format!("Terminal {index}"),
                kind: "Local".to_string(),
                selected: false,
            })
            .collect::<Vec<_>>()
            .into();
    });
    let selected = vcx.debug_bounds("ai-mention-row-10").unwrap();
    let prompt = vcx.debug_bounds("ai-prompt").unwrap();
    let scroll = vcx.update(|_, cx| app.read(cx).ai_panel.read(cx).mention_scroll.clone());
    assert!(
        scroll.offset().y < px(0.),
        "offset={:?}, max={:?}, viewport={:?}, selected={selected:?}",
        scroll.offset(),
        scroll.max_offset(),
        scroll.bounds()
    );
    assert!(selected.top() >= scroll.bounds().top());
    assert!(selected.bottom() <= scroll.bounds().bottom());
    assert!(selected.bottom() <= prompt.top());
    assert!(vcx.debug_bounds("ai-mention-row-11").is_some());
}

fn transcript_message(index: usize) -> Arc<AiMessage> {
    Arc::new(AiMessage {
        attachments: Vec::new(),
        id: format!("message-{index}"),
        session_id: "fixture".to_string(),
        role: AiMessageRole::User,
        content: "fixture output\n".repeat(6),
        created_at: "2026-10-02T00:00:00Z".to_string(),
        reasoning_content: None,
        command_cards: Vec::new(),
    })
}

#[test]
fn growing_transcript_follows_bottom_but_preserves_a_readers_scroll_position() {
    let root = TestConfigDir::new("nyaterm-ai-scroll");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = compact_host(&mut cx, root.path());
    edit_panel_snapshot(&app, vcx, |snapshot| {
        snapshot.messages = (0..24).map(transcript_message).collect::<Vec<_>>().into();
    });
    let scroll = vcx.update(|_, cx| app.read(cx).ai_panel.read(cx).transcript_scroll.clone());
    assert!(vcx.update(|_, cx| scroll.read(cx).is_following_tail()));
    assert!(vcx.debug_bounds("ai-message-message-23").is_some());
    assert!(vcx.debug_bounds("ai-message-message-0").is_none());
    vcx.update(|_, cx| scroll.update(cx, |state, cx| state.scroll_to_item(4, cx)));
    compact_draw(&app, vcx);
    let anchor = vcx.debug_bounds("ai-message-message-4").unwrap().top();
    edit_panel_snapshot(&app, vcx, |snapshot| {
        snapshot.messages = (0..25).map(transcript_message).collect::<Vec<_>>().into();
    });
    assert!(!vcx.update(|_, cx| scroll.read(cx).is_following_tail()));
    assert_eq!(
        vcx.debug_bounds("ai-message-message-4").unwrap().top(),
        anchor
    );
    vcx.update(|_, cx| scroll.update(cx, |state, cx| state.scroll_to_end(cx)));
    compact_draw(&app, vcx);
    edit_panel_snapshot(&app, vcx, |snapshot| {
        snapshot.messages = (0..26).map(transcript_message).collect::<Vec<_>>().into();
    });
    assert!(vcx.update(|_, cx| scroll.read(cx).is_following_tail()));
    assert!(vcx.debug_bounds("ai-message-message-25").is_some());
}

#[test]
fn prepending_history_preserves_the_visible_message_anchor() {
    let root = TestConfigDir::new("nyaterm-ai-prepend");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = compact_host(&mut cx, root.path());
    edit_panel_snapshot(&app, vcx, |snapshot| {
        snapshot.messages = (10..34).map(transcript_message).collect::<Vec<_>>().into();
    });
    let scroll = vcx.update(|_, cx| app.read(cx).ai_panel.read(cx).transcript_scroll.clone());
    vcx.update(|_, cx| scroll.update(cx, |state, cx| state.scroll_to_item(4, cx)));
    compact_draw(&app, vcx);
    let anchor = vcx.debug_bounds("ai-message-message-14").unwrap().top();
    edit_panel_snapshot(&app, vcx, |snapshot| {
        snapshot.messages = (0..34).map(transcript_message).collect::<Vec<_>>().into();
    });
    assert_eq!(
        vcx.debug_bounds("ai-message-message-14").unwrap().top(),
        anchor
    );
    assert!(!vcx.update(|_, cx| scroll.read(cx).is_following_tail()));
}

#[test]
fn streaming_remeasures_the_growing_row_and_preserves_a_readers_anchor() {
    let root = TestConfigDir::new("nyaterm-ai-stream-measure");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = compact_host(&mut cx, root.path());
    edit_panel_snapshot(&app, vcx, |snapshot| {
        let mut messages = (0..24).map(transcript_message).collect::<Vec<_>>();
        Arc::make_mut(&mut messages[23]).role = AiMessageRole::Assistant;
        snapshot.messages = messages.into();
        snapshot.streaming_assistant_id = Some("message-23".to_string());
    });
    let scroll = vcx.update(|_, cx| app.read(cx).ai_panel.read(cx).transcript_scroll.clone());
    let previous_height = vcx
        .debug_bounds("ai-message-message-23")
        .unwrap()
        .size
        .height;
    edit_panel_snapshot(&app, vcx, |snapshot| {
        let mut messages = snapshot.messages.to_vec();
        Arc::make_mut(&mut messages[23])
            .content
            .push_str(&"streamed line\n".repeat(6));
        snapshot.messages = messages.into();
    });
    assert!(
        vcx.debug_bounds("ai-message-message-23")
            .unwrap()
            .size
            .height
            > previous_height
    );
    assert!(vcx.update(|_, cx| scroll.read(cx).is_following_tail()));
    vcx.update(|_, cx| scroll.update(cx, |state, cx| state.scroll_to_item(4, cx)));
    compact_draw(&app, vcx);
    let anchor = vcx.debug_bounds("ai-message-message-4").unwrap().top();
    edit_panel_snapshot(&app, vcx, |snapshot| {
        let mut messages = snapshot.messages.to_vec();
        Arc::make_mut(&mut messages[23])
            .content
            .push_str(&"more streamed text\n".repeat(12));
        snapshot.messages = messages.into();
    });
    assert_eq!(
        vcx.debug_bounds("ai-message-message-4").unwrap().top(),
        anchor
    );
    assert!(!vcx.update(|_, cx| scroll.read(cx).is_following_tail()));
}

#[test]
fn switching_conversations_resumes_tail_following_even_with_the_same_message_ids() {
    let root = TestConfigDir::new("nyaterm-ai-scroll-session");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = compact_host(&mut cx, root.path());
    edit_panel_snapshot(&app, vcx, |snapshot| {
        snapshot.messages = (0..24).map(transcript_message).collect::<Vec<_>>().into();
    });
    let scroll = vcx.update(|_, cx| app.read(cx).ai_panel.read(cx).transcript_scroll.clone());
    vcx.update(|_, cx| scroll.update(cx, |state, cx| state.scroll_to_item(4, cx)));
    compact_draw(&app, vcx);
    assert!(!vcx.update(|_, cx| scroll.read(cx).is_following_tail()));
    edit_panel_snapshot(&app, vcx, |snapshot| {
        snapshot.current_ai_session_id = "another-conversation".to_string();
    });
    assert!(vcx.update(|_, cx| scroll.read(cx).is_following_tail()));
    assert!(vcx.debug_bounds("ai-message-message-23").is_some());
}

fn chat_card(id: &str) -> AiCommandCard {
    AiCommandCard {
        id: id.into(),
        title: "Inspect resources".into(),
        command: "echo fixture".into(),
        explanation: String::new(),
        risk_level: Some(nyaterm_core::RiskLevel::Low),
        risk_reason: Some("Read only".into()),
        expected_effect: "Show resources".into(),
        rollback: None,
        category: None,
        references: Vec::new(),
        target_terminal_session_id: Some("terminal-a".into()),
        target: None,
    }
}

fn linked_command_step(status: AiAgentStepStatus) -> AiAgentStepPresentation {
    AiAgentStepPresentation {
        step: AiAgentStepView {
            step_index: 0,
            status,
            kind: crate::features::ai::presentation::AiAgentStepKind::Command,
            source_message_id: Some("message-0".into()),
            command_card_id: Some("agent-fixture".into()),
            exit_code: None,
            title: "Inspect resources".into(),
            detail: String::new(),
            thought: None,
            command: Some("echo fixture".into()),
            observation: None,
        },
        thought_open: false,
        output_open: false,
    }
}

#[test]
fn reasoning_only_rows_leave_steps_to_the_final_message() {
    let root = TestConfigDir::new("nyaterm-ai-reasoning-row");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = compact_host(&mut cx, root.path());
    let mut snapshot =
        vcx.update(|_, cx| app.read(cx).ai_panel.read(cx).snapshot().unwrap().clone());
    let mut messages: Vec<_> = (0..3).map(transcript_message).collect();
    Arc::make_mut(&mut messages[1]).role = AiMessageRole::Assistant;
    Arc::make_mut(&mut messages[1]).command_cards = vec![chat_card("agent-first")];
    let final_message = Arc::make_mut(&mut messages[2]);
    final_message.role = AiMessageRole::Assistant;
    final_message.content = "final answer".into();
    final_message.reasoning_content = Some("thinking".into());
    snapshot.messages = messages.into();
    let mut step = linked_command_step(AiAgentStepStatus::NeedsApproval);
    step.step.command_card_id = None;
    step.step.source_message_id = Some("message-2".into());
    step.step.thought = Some("plan".into());
    step.step.observation = Some("output".into());
    step.thought_open = true;
    step.output_open = true;
    // The final message stays final while it also owns tool steps.
    let mut answer = linked_command_step(AiAgentStepStatus::Completed);
    answer.step.step_index = 1;
    answer.step.kind = crate::features::ai::presentation::AiAgentStepKind::FinalAnswer;
    answer.step.command_card_id = None;
    answer.step.command = None;
    answer.step.source_message_id = Some("message-2".into());
    snapshot.agent_steps = vec![step, answer].into();
    snapshot.expanded_execution_groups = vec!["message-0".into()].into();
    let rows = AiTranscriptRow::project(&snapshot.transcript_view());
    assert!(rows.iter().any(|row| matches!(
        row,
        AiTranscriptRow::ActivityMessage {
            index: 2,
            reasoning_only: true,
            ..
        }
    )));
    let order = vcx.update(|_, cx| {
        app.read(cx)
            .ai_panel
            .read(cx)
            .transcript_text_order(&snapshot, &rows)
    });
    let mut owners = std::collections::HashMap::new();
    for (row, key) in order {
        assert!(
            owners.insert(key.clone(), row).is_none(),
            "{key:?} is rendered by more than one transcript row"
        );
    }
}

#[test]
fn command_buttons_and_running_animation_match_execution_phase_in_a_narrow_panel() {
    use crate::features::ai::presentation::{AiAgentStepKind, AiCommandPhase};
    let root = TestConfigDir::new("nyaterm-ai-command-controls");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = compact_host(&mut cx, root.path());
    for status in [
        AiAgentStepStatus::NeedsApproval,
        AiAgentStepStatus::Running,
        AiAgentStepStatus::Completed,
        AiAgentStepStatus::Failed,
        AiAgentStepStatus::Rejected,
        AiAgentStepStatus::Cancelled,
    ] {
        let mut step = linked_command_step(status);
        if status == AiAgentStepStatus::Completed {
            step.step.kind = AiAgentStepKind::Observation;
            step.step.exit_code = Some(0);
        }
        let phase = AiCommandPhase::from_step(&step.step);
        edit_panel_snapshot(&app, vcx, |snapshot| {
            let mut message = transcript_message(0);
            Arc::make_mut(&mut message).command_cards = vec![chat_card("agent-fixture")];
            snapshot.messages = vec![message].into();
            snapshot.command_cards = vec![chat_card("agent-fixture")].into();
            snapshot.agent_steps = vec![step].into();
        });
        assert_eq!(
            vcx.debug_bounds("ai-command-run-agent-fixture").is_some(),
            phase.offers_approval()
        );
        assert_eq!(
            vcx.debug_bounds("ai-command-reject-agent-fixture")
                .is_some(),
            phase.offers_approval()
        );
        assert!(
            vcx.debug_bounds("ai-command-insert-agent-fixture")
                .is_none()
        );
        assert!(vcx.debug_bounds("ai-command-save-agent-fixture").is_none());
        assert!(vcx.debug_bounds("ai-command-more-agent-fixture").is_some());
        assert!(vcx.debug_bounds("ai-command-copy-agent-fixture").is_some());
        assert_eq!(
            vcx.debug_bounds("ai-running-agent-fixture").is_some(),
            phase == AiCommandPhase::Running
        );
        let card = vcx.debug_bounds("ai-command-agent-fixture").unwrap();
        let viewport = vcx.debug_bounds("ai-transcript-viewport").unwrap();
        assert!(card.left() >= viewport.left() && card.right() <= viewport.right());
    }
    edit_panel_snapshot(&app, vcx, |snapshot| {
        snapshot.agent_steps = Vec::new().into()
    });
    assert!(vcx.debug_bounds("ai-command-run-agent-fixture").is_none());
    assert!(
        vcx.debug_bounds("ai-command-reject-agent-fixture")
            .is_none()
    );
    assert!(
        vcx.debug_bounds("ai-command-insert-agent-fixture")
            .is_none()
    );
    assert!(vcx.debug_bounds("ai-command-more-agent-fixture").is_some());
}

#[test]
fn reasoning_disclosure_accepts_keyboard_and_persists_when_body_text_starts() {
    let root = TestConfigDir::new("nyaterm-ai-thought-keyboard");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = compact_host(&mut cx, root.path());
    let (job, id) = vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            let launch = app
                .ai
                .begin_chat_request("inspect".into(), AiMode::Ask, None);
            app.ai
                .apply_chat_delta(launch.job_id, "", Some("A useful thought"));
            let id = app.ai.chat_streaming_assistant_id().unwrap().to_string();
            app.flush_ai_panel_snapshot(cx);
            (launch.job_id, id)
        })
    });
    compact_draw(&app, vcx);
    assert!(vcx.update(|_, cx| app.read(cx).ai.expanded_message_thoughts().is_empty()));
    // The user's copy button precedes the reasoning disclosure in Tab order.
    vcx.update(|window, cx| {
        window.blur(cx);
        window.focus_next(cx);
        window.focus_next(cx);
        window.draw(cx).clear(cx);
    });
    let enter = gpui::Keystroke::parse("enter").unwrap();
    vcx.simulate_event(gpui::KeyDownEvent {
        keystroke: enter.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    vcx.simulate_event(gpui::KeyUpEvent { keystroke: enter });
    compact_draw(&app, vcx);
    assert!(vcx.update(|_, cx| app.read(cx).ai.expanded_message_thoughts().contains(&id)));
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.ai.apply_chat_delta(job, "Answer", None);
            app.flush_ai_panel_snapshot(cx);
        })
    });
    compact_draw(&app, vcx);
    assert!(vcx.update(|_, cx| app.read(cx).ai.expanded_message_thoughts().contains(&id)));
    let space = gpui::Keystroke::parse("space").unwrap();
    vcx.simulate_event(gpui::KeyDownEvent {
        keystroke: space.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    vcx.simulate_event(gpui::KeyUpEvent { keystroke: space });
    compact_draw(&app, vcx);
    assert!(!vcx.update(|_, cx| app.read(cx).ai.expanded_message_thoughts().contains(&id)));
}

#[test]
fn native_plan_stays_in_request_history_but_questions_remain_visible_and_focused() {
    use nyaterm_core::ai::harness::{
        AgentPlan, AgentPlanTask, AgentQuestion, AgentTaskStatus, AgentToolRegistry,
    };
    let root = TestConfigDir::new("nyaterm-ai-native-disclosure");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = compact_host(&mut cx, root.path());
    let user_id = vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.ai
                .begin_chat_request("inspect".into(), AiMode::Agent, None);
            let user_id = app.ai.chat_snapshot_messages()[0].id.clone();
            app.ai.begin_native_run(
                serde_json::from_value(serde_json::json!({
                    "mode": "agent", "action": "generate_command", "userInput": "inspect"
                }))
                .unwrap(),
            );
            app.ai
                .update_native_plan(AgentPlan {
                    tasks: vec![AgentPlanTask {
                        id: "inspect".into(),
                        description: "Inspect resources".into(),
                        status: AgentTaskStatus::InProgress,
                        verification: None,
                    }],
                })
                .unwrap();
            app.flush_ai_panel_snapshot(cx);
            user_id
        })
    });
    compact_draw(&app, vcx);
    assert!(vcx.debug_bounds("ai-native-run").is_none());
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.ai.toggle_execution_group(user_id.clone());
            app.flush_ai_panel_snapshot(cx);
        })
    });
    compact_draw(&app, vcx);
    assert!(
        vcx.debug_bounds("ai-native-run").is_none(),
        "the plan lives in the activity card, not a separate native-run row"
    );
    let plan_selector: &'static str =
        Box::leak(format!("ai-activity-plan-{user_id}").into_boxed_str());
    assert!(
        vcx.debug_bounds(plan_selector).is_none(),
        "opening the request keeps the plan collapsed"
    );
    let toggle_selector: &'static str =
        Box::leak(format!("ai-activity-plan-toggle-{user_id}-content").into_boxed_str());
    let toggle = vcx.debug_bounds(toggle_selector).unwrap();
    vcx.simulate_click(toggle.center(), gpui::Modifiers::default());
    compact_draw(&app, vcx);
    assert!(vcx.debug_bounds(plan_selector).is_some());
    vcx.update(|_, cx| app.update(cx, |app, cx| {
        app.ai.toggle_execution_group(user_id.clone());
        let call = AgentToolRegistry::parse(&[], r#"{"action":"request_user_input","arguments":{"questions":[{"id":"service","question":"Which service?"}]}}"#).unwrap();
        app.ai.begin_native_call(call).unwrap();
        app.ai.wait_native_user(vec![AgentQuestion {
            id: "service".into(), question: "Which service?".into(), options: None,
        }]).unwrap();
        app.flush_ai_panel_snapshot(cx);
    }));
    compact_draw(&app, vcx);
    let question = vcx.debug_bounds("ai-native-run").unwrap();
    let viewport = vcx.debug_bounds("ai-transcript-viewport").unwrap();
    assert!(question.top() >= viewport.top());
    assert!(question.bottom() <= viewport.bottom());
    vcx.update(|window, cx| {
        let panel = app.read(cx).ai_panel.read(cx);
        let snapshot = panel.snapshot().unwrap();
        assert!(snapshot.expanded_execution_groups.is_empty());
        assert!(
            snapshot
                .native_questionnaire
                .as_ref()
                .unwrap()
                .read(cx)
                .input(0)
                .unwrap()
                .read(cx)
                .component_focus_handle(cx)
                .is_focused(window)
        );
        assert!(
            AiTranscriptRow::project(&snapshot.transcript_view())
                .iter()
                .any(|row| { matches!(row, AiTranscriptRow::NativeRun { history: false, .. }) })
        );
    });
}

#[test]
fn execution_disclosures_accept_keyboard_and_mouse_without_following_a_long_script_to_the_end() {
    let root = TestConfigDir::new("nyaterm-ai-execution-interaction");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = compact_host(&mut cx, root.path());
    let user_id = vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            let launch = app
                .ai
                .begin_chat_request("inspect".into(), AiMode::Agent, None);
            let user_id = app.ai.chat_snapshot_messages()[0].id.clone();
            let mut card = chat_card("agent-fixture");
            card.command = "echo fixture\n".repeat(100);
            app.ai
                .finish_chat_job(
                    launch.job_id,
                    launch.session_id,
                    Ok(AiChatJobOutput {
                        metadata: None,
                        native_decision: None,
                        mode: AiMode::Agent,
                        text: "Inspect resources".into(),
                        reasoning: None,
                        command_cards: vec![card],
                        auto_execute_first: false,
                        approval_note: None,
                    }),
                )
                .unwrap();
            app.ai.upsert_agent_step(
                0,
                AiAgentStepStatus::Completed,
                crate::features::ai::presentation::AiAgentStepKind::Observation,
                "Observed",
                "Resources are available",
            );
            app.flush_ai_panel_snapshot(cx);
            user_id
        })
    });
    compact_draw(&app, vcx);
    let scroll = vcx.update(|_, cx| app.read(cx).ai_panel.read(cx).transcript_scroll.clone());
    assert!(vcx.update(|_, cx| app.read(cx).ai.expanded_execution_groups().is_empty()));
    vcx.update(|window, cx| {
        window.blur(cx);
        // Pass the user's copy button to reach the execution disclosure.
        window.focus_next(cx);
        window.focus_next(cx);
        window.draw(cx).clear(cx);
    });
    let enter = gpui::Keystroke::parse("enter").unwrap();
    vcx.simulate_event(gpui::KeyDownEvent {
        keystroke: enter.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    vcx.simulate_event(gpui::KeyUpEvent { keystroke: enter });
    compact_draw(&app, vcx);
    assert!(vcx.update(|_, cx| {
        app.read(cx)
            .ai
            .expanded_execution_groups()
            .contains(&user_id)
    }));
    assert!(
        vcx.debug_bounds("ai-command-body-agent-fixture")
            .unwrap()
            .size
            .height
            <= px(116.)
    );
    let command_toggle = vcx
        .debug_bounds("ai-command-script-agent-fixture-content")
        .unwrap();
    vcx.simulate_click(command_toggle.center(), gpui::Modifiers::default());
    compact_draw(&app, vcx);
    assert!(vcx.update(|_, cx| {
        app.read(cx)
            .ai
            .expanded_command_scripts()
            .contains("agent-fixture")
    }));
    assert!(!vcx.update(|_, cx| scroll.read(cx).is_following_tail()));
    let viewport = vcx.debug_bounds("ai-transcript-viewport").unwrap();
    let command_toggle = vcx
        .debug_bounds("ai-command-script-agent-fixture-content")
        .unwrap();
    assert!(command_toggle.top() >= viewport.top());
    assert!(command_toggle.bottom() <= viewport.bottom());
    assert!(
        vcx.debug_bounds("ai-command-body-agent-fixture")
            .unwrap()
            .size
            .height
            > viewport.size.height
    );
    vcx.simulate_click(command_toggle.center(), gpui::Modifiers::default());
    compact_draw(&app, vcx);
    assert!(!vcx.update(|_, cx| {
        app.read(cx)
            .ai
            .expanded_command_scripts()
            .contains("agent-fixture")
    }));
    assert!(
        vcx.debug_bounds("ai-command-body-agent-fixture")
            .unwrap()
            .size
            .height
            <= px(116.)
    );
    let selector = Box::leak(format!("ai-execution-toggle-{user_id}-content").into_boxed_str());
    let execution_toggle = vcx.debug_bounds(selector).unwrap();
    vcx.simulate_click(execution_toggle.center(), gpui::Modifiers::default());
    compact_draw(&app, vcx);
    assert!(!vcx.update(|_, cx| {
        app.read(cx)
            .ai
            .expanded_execution_groups()
            .contains(&user_id)
    }));
    assert!(
        vcx.debug_bounds("ai-command-script-agent-fixture")
            .is_none()
    );
}

#[test]
fn historic_steps_without_a_command_card_show_a_preview_inside_the_request() {
    let root = TestConfigDir::new("nyaterm-ai-historic-command");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = compact_host(&mut cx, root.path());
    edit_panel_snapshot(&app, vcx, |snapshot| {
        let mut messages: Vec<_> = (0..3).map(transcript_message).collect();
        for message in &mut messages[1..] {
            Arc::make_mut(message).role = AiMessageRole::Assistant;
        }
        let mut step = linked_command_step(AiAgentStepStatus::Completed);
        step.step.source_message_id = Some("message-1".into());
        step.step.command_card_id = None;
        snapshot.messages = messages.into();
        snapshot.agent_steps = vec![step].into();
        snapshot.expanded_execution_groups = vec!["message-0".into()].into();
    });
    assert!(vcx.debug_bounds("ai-step-command-body-0").is_some());
    assert!(vcx.debug_bounds("ai-answer-message-2").is_some());
    edit_panel_snapshot(&app, vcx, |snapshot| {
        snapshot.expanded_command_scripts = vec!["step-command-message-1-0".into()].into();
    });
    assert!(vcx.debug_bounds("ai-step-command-body-0").is_some());
    assert!(vcx.debug_bounds("ai-answer-message-2").is_some());
}

#[test]
fn request_disclosure_keeps_the_user_and_final_answer_visible_and_hides_commands() {
    let root = TestConfigDir::new("nyaterm-ai-request-disclosure");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = compact_host(&mut cx, root.path());
    edit_panel_snapshot(&app, vcx, |snapshot| {
        let mut messages: Vec<_> = (0..4).map(transcript_message).collect();
        for message in &mut messages[1..] {
            Arc::make_mut(message).role = AiMessageRole::Assistant;
        }
        Arc::make_mut(&mut messages[1]).content = "I will inspect current resource usage.".into();
        let mut card = chat_card("agent-fixture");
        card.command = "echo resource\n".repeat(12);
        card.explanation = "Collect current resource metrics.".into();
        Arc::make_mut(&mut messages[2]).content = card.explanation.clone();
        Arc::make_mut(&mut messages[2]).command_cards = vec![card];
        Arc::make_mut(&mut messages[3]).content = "Resource usage is within normal limits.".into();
        snapshot.messages = messages.into();
        let mut step = linked_command_step(AiAgentStepStatus::Completed);
        step.step.source_message_id = Some("message-2".into());
        step.step.exit_code = Some(0);
        step.step.observation = Some("CPU 2%\nMemory 40%".into());
        snapshot.agent_steps = vec![step].into();
    });
    let collapsed = vcx.update(|_, cx| app.read(cx).ai_panel.read(cx).snapshot().unwrap().clone());
    let rows = AiTranscriptRow::project(&collapsed.transcript_view());
    assert_eq!(rows.len(), 3);
    assert!(matches!(
        &rows[0],
        AiTranscriptRow::Message { index: 0, .. }
    ));
    assert!(matches!(&rows[1], AiTranscriptRow::Execution { group } if group.id == "message-0"));
    assert!(matches!(
        &rows[2],
        AiTranscriptRow::FinalMessage { index: 3, .. }
    ));
    assert!(vcx.debug_bounds("ai-message-message-0").is_some());
    assert!(vcx.debug_bounds("ai-execution-toggle-message-0").is_some());
    assert!(vcx.debug_bounds("ai-answer-message-3").is_some());
    assert!(vcx.debug_bounds("ai-message-message-1").is_none());
    assert!(vcx.debug_bounds("ai-command-body-agent-fixture").is_none());
    edit_panel_snapshot(&app, vcx, |snapshot| {
        snapshot.expanded_execution_groups = vec!["message-0".into()].into();
    });
    assert!(vcx.debug_bounds("ai-message-message-1").is_some());
    assert!(
        vcx.debug_bounds("ai-command-script-agent-fixture")
            .is_some()
    );
    assert!(
        vcx.debug_bounds("ai-command-body-agent-fixture")
            .unwrap()
            .size
            .height
            <= px(116.)
    );
    assert!(vcx.debug_bounds("ai-answer-message-3").is_some());
    edit_panel_snapshot(&app, vcx, |snapshot| {
        snapshot.expanded_command_scripts = vec!["agent-fixture".into()].into();
    });
    assert!(
        vcx.debug_bounds("ai-command-body-agent-fixture")
            .unwrap()
            .size
            .height
            > px(116.)
    );
    assert!(
        vcx.debug_bounds("ai-command-output-agent-fixture")
            .is_some()
    );
    edit_panel_snapshot(&app, vcx, |snapshot| {
        snapshot.expanded_execution_groups = Vec::new().into();
    });
    assert!(vcx.debug_bounds("ai-command-body-agent-fixture").is_none());
    assert!(vcx.debug_bounds("ai-answer-message-3").is_some());
    assert_eq!(
        AiTranscriptRow::project(&collapsed.transcript_view()).len(),
        3
    );
}

#[test]
fn tool_preparation_updates_the_summary_without_a_duplicate_step_row() {
    use nyaterm_ai_gpui::transcript::{AiActivityStatus, AiActivitySummary};

    use crate::features::ai::presentation::{AiAgentStepKind, AiResponsePhase};
    let root = TestConfigDir::new("nyaterm-ai-inline-progress");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = compact_host(&mut cx, root.path());
    let mut previous =
        vcx.update(|_, cx| app.read(cx).ai_panel.read(cx).snapshot().unwrap().clone());
    let mut message = transcript_message(0);
    Arc::make_mut(&mut message).role = AiMessageRole::Assistant;
    Arc::make_mut(&mut message).content.clear();
    previous.messages = vec![message].into();
    previous.running = true;
    previous.streaming_assistant_id = Some("message-0".into());
    previous.response_phase = AiResponsePhase::ToolArguments;
    let mut next = previous.clone();
    let mut step = linked_command_step(AiAgentStepStatus::Tool);
    step.step.kind = AiAgentStepKind::ToolProgress;
    step.step.command_card_id = None;
    step.step.source_message_id = None;
    step.step.command = None;
    step.step.title = "Tool tool".into();
    step.step.detail = "Streaming arguments (+2 chars)".into();
    next.agent_steps = vec![step].into();
    let rows = AiTranscriptRow::project(&next.transcript_view());
    assert_eq!(rows.len(), 1, "preparation becomes one execution header");
    assert!(matches!(&rows[0], AiTranscriptRow::Execution { .. }));
    let update = transcript_update(
        Some(&previous),
        &next,
        &AiTranscriptRow::project(&previous.transcript_view()),
        &rows,
    );
    assert!(update.splice.is_some());
    next.expanded_execution_groups = vec!["message-0".into()].into();
    edit_panel_snapshot(&app, vcx, |snapshot| *snapshot = next.clone());
    assert!(vcx.debug_bounds("ai-thinking-message-0").is_none());
    assert!(vcx.debug_bounds("ai-agent-step-0").is_none());
    assert!(vcx.debug_bounds("ai-activity-detail-message-0").is_some());
    let AiTranscriptRow::Execution { group } = &rows[0] else {
        panic!("preparation must belong to the request activity summary");
    };
    assert_eq!(
        AiActivitySummary::project(&next.transcript_view(), group).status,
        AiActivityStatus::Running
    );
}

#[test]
fn command_expansion_preserves_results_and_approval_shows_the_complete_script() {
    let root = TestConfigDir::new("nyaterm-ai-script-expansion");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = compact_host(&mut cx, root.path());
    edit_panel_snapshot(&app, vcx, |snapshot| {
        let mut message = transcript_message(0);
        Arc::make_mut(&mut message).role = AiMessageRole::Assistant;
        let mut card = chat_card("agent-fixture");
        card.title = "Agent Command".into();
        card.explanation = "Inspect current resource usage".into();
        card.command = "echo resource\n".repeat(12);
        Arc::make_mut(&mut message).content = card.explanation.clone();
        Arc::make_mut(&mut message).command_cards = vec![card];
        snapshot.messages = vec![message].into();
        let mut step = linked_command_step(AiAgentStepStatus::Completed);
        step.step.exit_code = Some(0);
        step.step.observation = Some("CPU 2%\nMemory 40%".into());
        step.step.thought = Some("Inspect current resource usage".into());
        snapshot.agent_steps = vec![step].into();
        snapshot.expanded_execution_groups = vec!["message-0".into()].into();
    });
    assert!(vcx.debug_bounds("ai-answer-message-0").is_none());
    assert!(
        vcx.debug_bounds("ai-command-thought-agent-fixture")
            .is_none()
    );
    assert!(
        vcx.debug_bounds("ai-command-body-agent-fixture")
            .unwrap()
            .size
            .height
            <= px(116.)
    );
    assert!(
        vcx.debug_bounds("ai-command-script-agent-fixture")
            .is_some()
    );
    let previous = vcx.update(|_, cx| app.read(cx).ai_panel.read(cx).snapshot().unwrap().clone());
    edit_panel_snapshot(&app, vcx, |snapshot| {
        snapshot.expanded_command_scripts = vec!["agent-fixture".into()].into();
    });
    assert!(
        vcx.debug_bounds("ai-command-body-agent-fixture")
            .unwrap()
            .size
            .height
            > px(116.)
    );
    let next = vcx.update(|_, cx| app.read(cx).ai_panel.read(cx).snapshot().unwrap().clone());
    let update = transcript_update(
        Some(&previous),
        &next,
        &AiTranscriptRow::project(&previous.transcript_view()),
        &AiTranscriptRow::project(&next.transcript_view()),
    );
    assert_eq!(update.remeasure, vec![1..2]);
    edit_panel_snapshot(&app, vcx, |snapshot| {
        snapshot.expanded_command_scripts = Vec::new().into();
        snapshot.expanded_execution_groups = Vec::new().into();
        let mut steps = snapshot.agent_steps.to_vec();
        steps[0].step.status = AiAgentStepStatus::NeedsApproval;
        steps[0].step.observation = None;
        snapshot.agent_steps = steps.into();
    });
    assert!(
        vcx.debug_bounds("ai-command-body-agent-fixture")
            .unwrap()
            .size
            .height
            > px(116.)
    );
    assert!(
        vcx.debug_bounds("ai-command-script-agent-fixture")
            .is_none()
    );
    assert!(vcx.debug_bounds("ai-command-run-agent-fixture").is_some());
}

#[test]
fn long_commands_and_collapsed_output_fit_light_and_dark_panel_layouts() {
    let root = TestConfigDir::new("nyaterm-ai-command-themes");
    let mut cx = TestAppContext::single();
    let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = compact_host(&mut cx, root.path());
    for theme in ["github-dark", "solarized-light"] {
        let palette = nyaterm_ui::theme_palette(theme);
        vcx.update(|_, cx| {
            nyaterm_ui::apply_component_theme(palette, gpui::font("Arial"), px(12.), cx)
        });
        edit_panel_snapshot(&app, vcx, |snapshot| {
            let mut card = chat_card("agent-fixture");
            card.command = "printf '%s' ".repeat(32);
            let mut message = transcript_message(0);
            Arc::make_mut(&mut message).command_cards = vec![card];
            snapshot.messages = vec![message].into();
            snapshot.chrome.palette = palette;
            let mut step = linked_command_step(AiAgentStepStatus::Completed);
            step.step.kind = crate::features::ai::presentation::AiAgentStepKind::Observation;
            step.step.exit_code = Some(0);
            step.step.observation = Some("resource output\n".repeat(400));
            snapshot.agent_steps = vec![step].into();
        });
        let command = vcx.debug_bounds("ai-command-body-agent-fixture").unwrap();
        let viewport = vcx.debug_bounds("ai-transcript-viewport").unwrap();
        assert!(command.left() >= viewport.left() && command.right() <= viewport.right());
        assert!(
            command.size.height <= px(116.),
            "long command preview must stay bounded"
        );
        assert!(
            vcx.debug_bounds("ai-command-script-agent-fixture")
                .is_some()
        );
        let result = vcx.debug_bounds("ai-command-output-agent-fixture").unwrap();
        assert!(
            result.top() >= command.bottom(),
            "output follows its command"
        );
        assert!(
            vcx.debug_bounds("ai-command-output-agent-fixture")
                .is_some()
        );
        let content = vcx
            .debug_bounds("ai-command-output-agent-fixture-content")
            .unwrap();
        let card = vcx.debug_bounds("ai-command-agent-fixture").unwrap();
        assert_eq!(content.size.height, px(20.));
        assert!(content.left() >= card.left() && content.right() <= card.right());
        assert!(
            vcx.debug_bounds("ai-command-output-body-agent-fixture")
                .is_none()
        );
        assert!(
            vcx.debug_bounds("ai-command-details-agent-fixture-content")
                .is_none()
        );
        assert!(vcx.debug_bounds("ai-command-more-agent-fixture").is_some());
        assert!(vcx.debug_bounds("ai-command-copy-agent-fixture").is_some());
    }
}

#[test]
fn skill_picker_keeps_commands_and_task_snapshots_separate() {
    use nyaterm_core::ai::skills::{Skill, SkillContext};
    let test_dir = TestConfigDir::new("nyaterm-ai-skill-picker");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, test_dir.path());
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.ai
                .set_chat_run_mode(AiMode::Agent, AiAgentKind::Nyaterm);
            let doc =
                Skill::parse("---\nname: demo\ndescription: example\n---\nprocedure").unwrap();
            app.ai.skills.set_test_catalog(vec![doc]);
            app.ai.set_chat_prompt_draft("/de".into());
            app.flush_ai_panel_snapshot(cx);
            assert!(
                app.ai_panel.read(cx).snapshot().unwrap().picker == super::ComposerPicker::Skills
            );
            assert!(app.skill_key("escape", cx));
            assert!(app.skill_candidates().is_empty());
            app.set_ai_prompt_draft("/dem", cx);
            assert!(app.skill_key("tab", cx));
            assert_eq!(app.ai.chat_prompt_draft(), "/demo ");
            let snapshot = app.resolve_skill().unwrap();
            app.ai.skills.set_test_catalog(Vec::new());
            assert_eq!(snapshot, Some(SkillContext::Invoke("procedure".into())));
            assert_eq!(app.resolve_skill().unwrap(), None);
        })
    });
}

#[test]
fn note_picker_filters_and_attaches_without_inserting_body_into_draft() {
    use crate::features::ai::state::references::note_query;
    assert!(note_query("url#fragment").is_none());
    assert!(note_query("# heading").is_none());
    let test_dir = TestConfigDir::new("nyaterm-ai-note-picker");
    let mut cx = TestAppContext::single();
    let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = hosted(&mut cx, test_dir.path());
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.ai.set_chat_run_mode(AiMode::Ask, AiAgentKind::Nyaterm);
            app.notes.upsert_note(nyaterm_core::NoteSummary {
                id: "doc".into(),
                title: "Example".into(),
                parent_id: None,
                sort_order: 0,
                revision: 1,
                created_at_ms: 0,
                updated_at_ms: 0,
                extra: Default::default(),
            });
            app.ai.set_chat_prompt_draft("Explain #exam".into());
            app.flush_ai_panel_snapshot(cx);
            assert!(
                app.ai_panel.read(cx).snapshot().unwrap().picker == super::ComposerPicker::Notes
            );
            assert!(app.note_key("escape", cx));
            assert!(app.note_candidates().is_empty());
            app.ai.move_note_picker(Some(0));
            assert!(app.note_key("tab", cx));
            assert_eq!(app.ai.chat_prompt_draft(), "Explain ");
            assert_eq!(app.ai.note_refs(), &[("doc".into(), "Example".into())]);
            app.ai.toggle_note_ref("doc".into(), "Example".into());
            assert!(app.ai.note_refs().is_empty());
        })
    });
}
