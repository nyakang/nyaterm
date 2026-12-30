use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    Background, Context, Entity, InteractiveElement as _, IntoElement, Modifiers, MouseButton,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, TestAppContext,
    VisualTestContext, Window, deferred, div, point, px, rgb,
};

use super::{compact_app, compact_draw, compact_host};
use crate::features::NyaTermApp;
use crate::features::ai::panel::AiPanel;
use crate::test_support::{TestAppCleanup, TestConfigDir};

struct ModelMenuDividerHost {
    panel: Entity<AiPanel>,
    divider_hovered: Rc<Cell<bool>>,
    divider_pressed: Rc<Cell<bool>>,
}

impl Render for ModelMenuDividerHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let hovered = self.divider_hovered.clone();
        let pressed = self.divider_pressed.clone();
        div()
            .w(px(320.))
            .h(px(500.))
            .relative()
            .child(self.panel.clone())
            // Cover the panel to exercise the menu's overlap with a resize
            // handle regardless of the menu's measured position or height.
            .child(deferred(
                div()
                    .id("divider")
                    .debug_selector(|| "model-menu-divider".to_string())
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(px(320.))
                    .h(px(500.))
                    .bg(rgb(0xff1234))
                    .on_hover(move |value, _, _| hovered.set(*value))
                    .on_mouse_down(MouseButton::Left, move |_, _, _| pressed.set(true)),
            ))
    }
}

#[test]
fn model_menu_owns_pointer_above_deferred_dividers() {
    let root = TestConfigDir::new("nyaterm-ai-model-menu-divider");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = compact_app(&mut cx, root.path());
    let panel = app.read_with(&cx, |app, _| app.ai_panel.clone());
    let hovered = Rc::new(Cell::new(false));
    let pressed = Rc::new(Cell::new(false));
    let (_, ref mut vcx) = cx.add_window_view({
        let hovered = hovered.clone();
        let pressed = pressed.clone();
        move |_, _| ModelMenuDividerHost {
            panel,
            divider_hovered: hovered,
            divider_pressed: pressed,
        }
    });
    compact_draw(&app, vcx);
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.ai.toggle_discovery_menu(0);
            app.flush_ai_panel_snapshot(cx);
        });
    });
    compact_draw(&app, vcx);

    let menu = vcx.debug_bounds("ai-model-menu").unwrap();
    vcx.update(|window, cx| {
        let surface = app
            .read(cx)
            .ai_panel
            .read(cx)
            .snapshot()
            .unwrap()
            .chrome
            .surface;
        let scale = window.scale_factor();
        let quads = window.painted_quads();
        let divider_quad = quads
            .iter()
            .find(|quad| quad.background == Background::from(rgb(0xff1234)))
            .expect("divider must be painted");
        let menu_quad = quads
            .iter()
            .find(|quad| {
                quad.background == Background::from(surface)
                    && quad.bounds.map(|value| px(value.0 / scale)) == menu
            })
            .expect("model menu background must be painted");
        assert!(menu_quad.order > divider_quad.order);
    });
    let outside = point(px(8.), px(8.));
    for (position, expected_hover) in [(outside, true), (menu.center(), false)] {
        vcx.simulate_mouse_move(position, None, Modifiers::default());
        compact_draw(&app, vcx);
        assert_eq!(
            hovered.get(),
            expected_hover,
            "pointer={position:?}, menu={menu:?}, divider={:?}",
            vcx.debug_bounds("model-menu-divider")
        );
    }
    let model_row = point(menu.center().x, menu.bottom() - px(22.));
    vcx.simulate_click(model_row, Modifiers::default());
    compact_draw(&app, vcx);
    assert!(!pressed.get(), "the menu must not start a divider drag");
    assert!(
        vcx.debug_bounds("ai-model-menu").is_none(),
        "selecting a model must close the menu"
    );

    vcx.simulate_click(outside, Modifiers::default());
    assert!(
        pressed.get(),
        "the divider must still work outside the menu"
    );
}

#[test]
fn model_search_indexes_only_models_and_does_not_filter_reasoning() {
    let root = TestConfigDir::new("nyaterm-ai-independent-pickers");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = super::compact_host(&mut cx, root.path());
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            let efforts = app.ai_reasoning_choices();
            app.ai.toggle_discovery_menu(app.ai_selected_model_index());
            assert_eq!(app.ai.discovery_index(), 0);
            app.apply_ai_model_search("fixture".into(), cx);
            assert_eq!(app.ai_reasoning_choices(), efforts);
            let previous = app.ai.settings_config().default_reasoning_effort.clone();
            app.select_ai_model_choice(cx);
            assert!(!app.ai.discovery_menu_is_open());
            assert_eq!(app.ai.settings_config().default_reasoning_effort, previous);
        })
    });
}

fn click_control(app: &Entity<NyaTermApp>, vcx: &mut VisualTestContext, id: &'static str) {
    let control = vcx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"));
    vcx.simulate_click(control.center(), Modifiers::default());
    compact_draw(app, vcx);
}

fn open_reasoning(app: &Entity<NyaTermApp>, vcx: &mut VisualTestContext) {
    assert!(vcx.debug_bounds("ai-reasoning-control").is_none());
    click_control(app, vcx, "ai-model-control");
    super::assert_inside(
        vcx.debug_bounds("ai-model-menu").unwrap(),
        vcx.debug_bounds("ai-reasoning-control").unwrap(),
        "reasoning entry",
    );
    click_control(app, vcx, "ai-reasoning-control");
    assert!(vcx.debug_bounds("ai-model-menu").is_none());
    assert!(vcx.debug_bounds("ai-reasoning-menu").is_some());
}

#[test]
fn reasoning_picker_accepts_keyboard_and_closes_when_model_picker_opens() {
    let root = TestConfigDir::new("nyaterm-ai-reasoning-picker");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = super::compact_host(&mut cx, root.path());
    open_reasoning(&app, vcx);
    vcx.simulate_keystrokes("end");
    compact_draw(&app, vcx);
    app.read_with(vcx, |app, _| {
        assert_eq!(
            Some(&app.ai.settings_config().default_reasoning_effort),
            app.ai_reasoning_choices().last()
        );
    });
    vcx.simulate_keystrokes("home");
    compact_draw(&app, vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app
            .ai
            .settings_config()
            .default_reasoning_effort
            .clone()),
        nyaterm_core::AiReasoningEffort::Auto
    );
    vcx.simulate_keystrokes("escape");
    compact_draw(&app, vcx);
    assert!(vcx.debug_bounds("ai-reasoning-menu").is_none());
    assert!(vcx.update(|window, cx| {
        app.read(cx)
            .ai_panel
            .read(cx)
            .snapshot()
            .unwrap()
            .prompt_input
            .read(cx)
            .component_focus_handle(cx)
            .contains_focused(window, cx)
    }));
    open_reasoning(&app, vcx);
    click_control(&app, vcx, "ai-reasoning-back");
    assert!(vcx.debug_bounds("ai-reasoning-menu").is_none());
    assert!(vcx.debug_bounds("ai-model-menu").is_some());
    click_control(&app, vcx, "ai-model-control");
    assert!(vcx.debug_bounds("ai-model-menu").is_none());
}

#[test]
fn composer_menus_follow_their_controls_and_fit_all_width_tiers() {
    for width in [260., 280., 309., 360., 480., 600., 720.] {
        let root = TestConfigDir::new("nyaterm-ai-composer-widths");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let (app, ref mut vcx) = super::sized_host(&mut cx, root.path(), width);
        vcx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.set_ai_run_mode(
                    nyaterm_core::AiMode::Agent,
                    nyaterm_core::AiAgentKind::Nyaterm,
                    cx,
                );
                app.set_ai_command_mode(nyaterm_core::AgentCommandExecutionMode::Auto, cx);
            })
        });
        compact_draw(&app, vcx);
        let host = vcx.debug_bounds("ai-compact-host").unwrap();
        let card = vcx.debug_bounds("ai-composer-card").unwrap();
        for id in [
            "ai-model-control",
            "ai-mention-control",
            "ai-work-mode-toggle",
            "ai-agent-kind-control",
            "ai-execution-mode-chip",
            "ai-send-control",
        ] {
            super::assert_inside(card, vcx.debug_bounds(id).unwrap(), id);
        }
        let mode = vcx.debug_bounds("ai-work-mode-toggle").unwrap();
        let runtime = vcx.debug_bounds("ai-agent-kind-control").unwrap();
        let model = vcx.debug_bounds("ai-model-control").unwrap();
        let chip = vcx.debug_bounds("ai-execution-mode-chip").unwrap();
        assert!(mode.top() >= model.bottom());
        assert!(mode.right() <= runtime.left() && runtime.right() <= chip.left());
        assert!((mode.center().y - runtime.center().y).abs() <= px(0.5));
        assert!((mode.center().y - chip.center().y).abs() <= px(0.5));
        assert_eq!(mode.size.height, runtime.size.height);
        assert_eq!(mode.size.height, chip.size.height);
        assert!(model.size.width <= px(280.));
        assert!(chip.size.width > px(24.));
        if width <= 309. {
            assert_eq!(runtime.size.width, px(24.));
        } else if width >= 480. {
            assert!(
                runtime.size.width > px(48.) && runtime.size.width <= px(160.),
                "runtime pill hugs content without stretching: {runtime:?}"
            );
        }
        for (control, id) in [(chip, "ai-execution-mode-menu"), (model, "ai-model-menu")] {
            vcx.simulate_click(control.center(), Modifiers::default());
            compact_draw(&app, vcx);
            let menu = vcx
                .debug_bounds(id)
                .unwrap_or_else(|| panic!("{id} at {width}"));
            super::assert_inside(host, menu, id);
            let gap = control.top() - menu.bottom();
            assert!(gap >= px(0.) && gap <= px(8.), "{id} at {width}: {gap:?}");
            if width >= 480. {
                assert!(
                    (menu.right() - control.right()).abs() <= px(1.),
                    "{id} at {width}"
                );
            }
            vcx.simulate_click(control.center(), Modifiers::default());
            compact_draw(&app, vcx);
            assert!(vcx.debug_bounds(id).is_none());
        }
        open_reasoning(&app, vcx);
        super::assert_inside(
            host,
            vcx.debug_bounds("ai-reasoning-menu").unwrap(),
            "reasoning",
        );
        vcx.simulate_click(
            point(host.left() + px(4.), host.top() + px(4.)),
            Modifiers::default(),
        );
        compact_draw(&app, vcx);
        assert!(vcx.debug_bounds("ai-reasoning-menu").is_none());
    }
}

#[test]
fn short_model_name_sits_next_to_send_without_filling_the_toolbar() {
    let root = TestConfigDir::new("nyaterm-ai-short-model");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = super::sized_host(&mut cx, root.path(), 720.);
    super::edit_panel_snapshot(&app, vcx, |snapshot| {
        snapshot.model_label = "deepseek-flash".into();
    });
    let model = vcx.debug_bounds("ai-model-control").unwrap();
    let send = vcx.debug_bounds("ai-send-control").unwrap();
    assert!(
        model.size.width > px(28.) && model.size.width < px(180.),
        "{model:?}"
    );
    assert!((px(0.)..=px(8.)).contains(&(send.left() - model.right())));
}

#[test]
fn reasoning_drag_only_commits_on_release_and_reset_restores_auto() {
    let root = TestConfigDir::new("nyaterm-ai-reasoning-release");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = super::compact_host(&mut cx, root.path());
    open_reasoning(&app, vcx);
    let slider = vcx.debug_bounds("ai-reasoning-slider").unwrap();
    let end = point(slider.right() - px(2.), slider.center().y);
    vcx.simulate_mouse_down(end, MouseButton::Left, Modifiers::default());
    compact_draw(&app, vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app
            .ai
            .settings_config()
            .default_reasoning_effort
            .clone()),
        nyaterm_core::AiReasoningEffort::Auto
    );
    vcx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    compact_draw(&app, vcx);
    app.read_with(vcx, |app, _| {
        assert_eq!(
            Some(&app.ai.settings_config().default_reasoning_effort),
            app.ai_reasoning_choices().last()
        );
    });
    // Reset is a normal keyboard-accessible button inside the same popover.
    let reset = vcx.debug_bounds("ai-reasoning-reset-control").unwrap();
    vcx.simulate_click(reset.center(), Modifiers::default());
    compact_draw(&app, vcx);
    assert_eq!(
        app.read_with(vcx, |app, _| app
            .ai
            .settings_config()
            .default_reasoning_effort
            .clone()),
        nyaterm_core::AiReasoningEffort::Auto
    );
}

#[test]
fn models_with_no_configurable_effort_hide_the_reasoning_control() {
    let root = TestConfigDir::new("nyaterm-ai-auto-only");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = super::compact_host(&mut cx, root.path());
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            let mut settings = app.ai.settings_config_cloned();
            settings.models[0].supported_reasoning_efforts = Some(vec![]);
            app.ai.replace_settings_config(settings, false);
            app.flush_ai_panel_snapshot(cx);
        })
    });
    compact_draw(&app, vcx);
    click_control(&app, vcx, "ai-model-control");
    assert!(vcx.debug_bounds("ai-model-menu").is_some());
    assert!(vcx.debug_bounds("ai-reasoning-control").is_none());
}

fn focus_prompt(app: &Entity<NyaTermApp>, vcx: &mut VisualTestContext, text: &str) {
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            // Avoid refreshing the fixture catalog from disk when seeding the prompt.
            app.ai.set_chat_prompt_draft(text.into());
            app.reset_text_input("ai.chat.prompt", text, cx);
            app.flush_ai_panel_snapshot(cx);
        });
    });
    compact_draw(app, vcx);
    vcx.update(|window, cx| {
        let field = app.read(cx).existing_text_input("ai.chat.prompt").unwrap();
        field.update(cx, |field, cx| field.focus_with_cursor_at_end(window, cx));
    });
    compact_draw(app, vcx);
}

#[test]
fn session_button_preserves_draft_and_reopens_a_dismissed_query() {
    let root = TestConfigDir::new("nyaterm-session-button");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = compact_host(&mut cx, root.path());
    focus_prompt(&app, vcx, "inspect ");
    click_control(&app, vcx, "ai-mention-control");
    app.read_with(vcx, |app, cx| {
        assert!(app.ai.chat_mention_is_open());
        assert_eq!(app.ai.chat_prompt_draft(), "inspect @");
        let field = app.existing_text_input("ai.chat.prompt").unwrap();
        assert_eq!(field.read(cx).value(cx), "inspect @");
    });
    focus_prompt(&app, vcx, "inspect @web");
    vcx.simulate_keystrokes("escape");
    compact_draw(&app, vcx);
    assert!(!app.read_with(vcx, |app, _| app.ai.chat_mention_is_open()));
    click_control(&app, vcx, "ai-mention-control");
    app.read_with(vcx, |app, _| {
        assert!(app.ai.chat_mention_is_open());
        assert_eq!(app.ai.chat_prompt_draft(), "inspect @web");
        assert_eq!(app.ai.chat_mention_query(), "web");
        assert!(!app.ai.chat_or_agent_is_running());
    });
}

#[test]
fn narrow_composer_keeps_permissions_and_send_visible_with_a_long_model_name() {
    use nyaterm_core::{AgentCommandExecutionMode, AiAgentKind, AiMode};

    let root = TestConfigDir::new("nyaterm-narrow-permissions");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = super::sized_host(&mut cx, root.path(), 260.);
    app.update(vcx, |app, cx| {
        app.set_ai_run_mode(AiMode::Agent, AiAgentKind::Nyaterm, cx)
    });
    compact_draw(&app, vcx);
    for (mode, font_size) in [
        (AgentCommandExecutionMode::ConfirmEach, 16),
        (AgentCommandExecutionMode::Smart, 18),
        (AgentCommandExecutionMode::Auto, 20),
    ] {
        super::edit_panel_snapshot(&app, vcx, |snapshot| {
            snapshot.chrome.metrics = snapshot.chrome.metrics.with_ui_font_size(font_size);
            snapshot.model_label = "long-model-name-".repeat(20);
            snapshot.command_execution_mode = Some(mode);
        });
        let card = vcx.debug_bounds("ai-composer-card").unwrap();
        let chip = vcx.debug_bounds("ai-execution-mode-chip").unwrap();
        let runtime = vcx.debug_bounds("ai-agent-kind-control").unwrap();
        let model = vcx.debug_bounds("ai-model-control").unwrap();
        let send = vcx.debug_bounds("ai-send-control").unwrap();
        let mention = vcx.debug_bounds("ai-mention-control").unwrap();
        assert!(chip.size.width > px(28.) && chip.left() >= runtime.right());
        assert!(model.left() >= mention.right() && model.right() <= send.left());
        super::assert_inside(card, chip, "permission");
        super::assert_inside(card, send, "send");
    }
}

#[test]
fn skill_picker_arrows_wrap_and_enter_or_tab_completes_without_sending() {
    use nyaterm_core::{AiAgentKind, AiMode, ai::skills::Skill};

    let root = TestConfigDir::new("nyaterm-skill-picker-keys");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = compact_host(&mut cx, root.path());
    app.update(vcx, |app, _| {
        app.ai
            .set_chat_run_mode(AiMode::Agent, AiAgentKind::Nyaterm);
        app.ai.skills.set_test_catalog(vec![
            Skill::parse("---\nname: alpha\ndescription: first\n---\nsteps").unwrap(),
            Skill::parse("---\nname: beta\ndescription: second\n---\nsteps").unwrap(),
        ]);
    });
    for accept in ["enter", "tab"] {
        focus_prompt(&app, vcx, "/");
        for (key, expected) in [("down", 1), ("down", 0), ("up", 1)] {
            vcx.simulate_keystrokes(key);
            compact_draw(&app, vcx);
            app.read_with(vcx, |app, cx| {
                let snapshot = app.ai_panel.read(cx).snapshot().unwrap();
                assert!(snapshot.mention_open);
                assert_eq!(snapshot.mention_index, expected, "{key}");
                assert_eq!(snapshot.prompt_input.read(cx).value(cx), "/");
            });
        }
        vcx.simulate_keystrokes(accept);
        compact_draw(&app, vcx);
        app.read_with(vcx, |app, cx| {
            let snapshot = app.ai_panel.read(cx).snapshot().unwrap();
            assert!(!snapshot.mention_open);
            assert_eq!(app.ai.chat_prompt_draft(), "/beta ", "{accept}");
            assert_eq!(snapshot.prompt_input.read(cx).value(cx), "/beta ");
            assert!(app.ai.chat_messages().is_empty());
        });
    }
}

#[test]
fn note_picker_tab_attaches_highlighted_note_and_closed_picker_allows_caret_movement() {
    let root = TestConfigDir::new("nyaterm-note-picker-keys");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = compact_host(&mut cx, root.path());
    app.update(vcx, |app, _| {
        for (index, name) in ["first", "second"].into_iter().enumerate() {
            app.notes.upsert_note(nyaterm_core::NoteSummary {
                id: name.into(),
                title: name.into(),
                parent_id: None,
                sort_order: index as i64,
                revision: 0,
                created_at_ms: 0,
                updated_at_ms: 0,
                extra: Default::default(),
            });
        }
    });
    focus_prompt(&app, vcx, "a\nb #");
    vcx.simulate_keystrokes("down tab");
    compact_draw(&app, vcx);
    app.read_with(vcx, |app, _| {
        assert_eq!(app.ai.note_refs(), &[("second".into(), "second".into())]);
        assert_eq!(app.ai.chat_prompt_draft(), "a\nb ");
    });

    focus_prompt(&app, vcx, "a\nb #");
    vcx.simulate_keystrokes("escape");
    compact_draw(&app, vcx);
    vcx.simulate_keystrokes("up");
    vcx.simulate_input("x");
    compact_draw(&app, vcx);
    app.read_with(vcx, |app, _| {
        assert_eq!(app.ai.chat_prompt_draft(), "ax\nb #")
    });
}

fn register_picker_session(app: &mut NyaTermApp, id: &str, name: &str, disconnected: bool) {
    use crate::models::{SessionLaunchConfig, SessionRuntimeMetadata};

    app.session.register_session_metadata(
        id,
        SessionRuntimeMetadata {
            temporary_encoding: None,
            confirmed_ssh_runtime_mode: None,
            pending_ssh_startup_command: None,
            ssh_config: None,
            ssh_multiplex_key: None,
            source_connection_id: None,
            ai_execution_profile: nyaterm_core::AiExecutionProfile::Posix,
            launch_config: SessionLaunchConfig::Local(Default::default()),
            disconnected,
        },
    );
    app.session.set_custom_name(id.into(), name.into());
}

#[test]
fn session_picker_uses_tab_positions_for_duplicate_names() {
    use crate::models::{TerminalWindowNode, WorkspaceTabId};

    let root = TestConfigDir::new("nyaterm-session-picker-tabs");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = compact_host(&mut cx, root.path());
    app.update(vcx, |app, _| {
        register_picker_session(app, "first", "same SSH", false);
        register_picker_session(app, "second", "same SSH", false);
        register_picker_session(app, "other", "other", false);
        register_picker_session(app, "closed", "closed", true);
        let tabs = vec![
            "closed".into(),
            WorkspaceTabId::Settings.layout_key(),
            "second".into(),
            "other".into(),
            "first".into(),
        ];
        app.shell
            .restore_terminal_window_tree(Some(TerminalWindowNode::leaf(tabs, None)));
        let strip = app.session_strip_tabs(&app.shell.first_terminal_group());
        assert_eq!(strip[2].id.layout_key(), "second");
        assert_eq!(strip[4].id.layout_key(), "first");
    });
    focus_prompt(&app, vcx, "check @");
    app.read_with(vcx, |app, cx| {
        let candidates = &app.ai_panel.read(cx).snapshot().unwrap().mention_candidates;
        assert_eq!(candidates.len(), 3);
        assert_eq!(candidates[0].session_id, "first");
        assert_eq!(candidates[0].label, "5. same SSH");
        assert_eq!(candidates[1].session_id, "second");
        assert_eq!(candidates[1].label, "3. same SSH");
        assert_eq!(candidates[2].label, "other");
    });
    focus_prompt(&app, vcx, "check @first");
    app.read_with(vcx, |app, cx| {
        let candidates = &app.ai_panel.read(cx).snapshot().unwrap().mention_candidates;
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].label, "5. same SSH");
    });
    vcx.simulate_keystrokes("enter");
    compact_draw(&app, vcx);
    app.read_with(vcx, |app, cx| {
        let ids = app.ai.chat_target_session_ids();
        assert_eq!(ids, &["first"]);
        let snapshot = app.ai_panel.read(cx).snapshot().unwrap();
        assert_eq!(snapshot.target_sessions[0].label, "5. same SSH");
        let targets = app.ai_terminal_targets_for_sessions(ids);
        assert_eq!(targets[0].label, "5. same SSH");
    });
}

#[test]
fn session_labels_refresh_after_reordering_a_non_session_tab() {
    use crate::models::{TerminalWindowNode, WorkspaceTabId};

    for tab in [
        WorkspaceTabId::Note("note".into()),
        WorkspaceTabId::Browser("browser".into()),
    ] {
        let root = TestConfigDir::new("nyaterm-session-picker-reorder");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let (app, ref mut vcx) = compact_host(&mut cx, root.path());
        let key = tab.layout_key();
        app.update(vcx, |app, cx| {
            register_picker_session(app, "first", "same SSH", false);
            register_picker_session(app, "second", "same SSH", false);
            app.shell
                .restore_terminal_window_tree(Some(TerminalWindowNode::leaf(
                    vec!["first".into(), "second".into(), key.clone()],
                    Some("first".into()),
                )));
            app.select_session("first".into(), cx);
        });
        focus_prompt(&app, vcx, "check @first");
        vcx.simulate_keystrokes("enter");
        focus_prompt(&app, vcx, "check @");
        app.read_with(vcx, |app, cx| {
            let snapshot = app.ai_panel.read(cx).snapshot().unwrap();
            assert_eq!(snapshot.target_sessions[0].label, "1. same SSH");
            assert_eq!(snapshot.mention_candidates[1].label, "2. same SSH");
        });

        app.update(vcx, |app, cx| {
            let group = app.shell.first_terminal_group();
            app.commit_session_strip_order(
                &group,
                &[key.clone(), "first".into(), "second".into()],
                &key,
                cx,
            );
        });
        compact_draw(&app, vcx);
        app.read_with(vcx, |app, cx| {
            assert_eq!(app.session.active_id(), Some("first"));
            assert_eq!(app.ai.chat_target_session_ids(), &["first"]);
            let snapshot = app.ai_panel.read(cx).snapshot().unwrap();
            assert_eq!(snapshot.target_sessions[0].label, "2. same SSH");
            assert_eq!(snapshot.mention_candidates[0].label, "2. same SSH");
            assert_eq!(snapshot.mention_candidates[1].label, "3. same SSH");
            let targets = app.ai_terminal_targets_for_sessions(app.ai.chat_target_session_ids());
            assert_eq!(targets[0].label, snapshot.target_sessions[0].label);
        });
    }
}

#[test]
fn session_labels_refresh_after_tiling_without_switching_sessions() {
    use crate::models::SmartSplitMode;

    let root = TestConfigDir::new("nyaterm-session-picker-tile");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = compact_host(&mut cx, root.path());
    app.update(vcx, |app, cx| {
        register_picker_session(app, "first", "same SSH", false);
        register_picker_session(app, "second", "same SSH", false);
        app.select_session("first".into(), cx);
    });
    focus_prompt(&app, vcx, "check @first");
    vcx.simulate_keystrokes("enter");
    focus_prompt(&app, vcx, "check @");
    app.update(vcx, |app, cx| {
        app.apply_smart_split(SmartSplitMode::Vertical, cx)
    });
    compact_draw(&app, vcx);
    app.read_with(vcx, |app, cx| {
        assert_eq!(app.session.active_id(), Some("first"));
        let snapshot = app.ai_panel.read(cx).snapshot().unwrap();
        assert_eq!(snapshot.target_sessions[0].label, "1. same SSH (first)");
        assert_eq!(snapshot.mention_candidates[0].label, "1. same SSH (first)");
        assert_eq!(snapshot.mention_candidates[1].label, "1. same SSH (second)");
    });
}

#[test]
fn session_picker_distinguishes_same_numbered_tabs_in_split_groups() {
    use crate::models::SmartSplitMode;

    let root = TestConfigDir::new("nyaterm-session-picker-split");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = compact_app(&mut cx, root.path());
    app.update(&mut cx, |app, _| {
        register_picker_session(app, "left", "same SSH", false);
        register_picker_session(app, "right", "same SSH", false);
        app.shell
            .apply_smart_split(
                &["left".into(), "right".into()],
                SmartSplitMode::Vertical,
                None,
            )
            .unwrap();
        let labels = app.ai_session_display_labels();
        assert!(labels["left"].starts_with("1. same SSH"));
        assert!(labels["right"].starts_with("1. same SSH"));
        assert_ne!(labels["left"], labels["right"]);
    });
}

#[test]
fn session_picker_enter_selects_the_session_highlighted_by_down() {
    let root = TestConfigDir::new("nyaterm-session-picker-keys");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, ref mut vcx) = compact_host(&mut cx, root.path());
    app.update(vcx, |app, _| {
        for id in ["first", "second"] {
            register_picker_session(app, id, "same SSH", false);
        }
    });
    focus_prompt(&app, vcx, "check @");
    app.read_with(vcx, |app, cx| {
        let candidates = &app.ai_panel.read(cx).snapshot().unwrap().mention_candidates;
        assert_eq!(candidates[0].label, "1. same SSH");
        assert_eq!(candidates[1].label, "2. same SSH");
    });
    vcx.simulate_keystrokes("down enter");
    compact_draw(&app, vcx);
    app.read_with(vcx, |app, cx| {
        assert_eq!(app.ai.chat_target_session_ids(), &["second"]);
        let snapshot = app.ai_panel.read(cx).snapshot().unwrap();
        assert_eq!(snapshot.prompt_input.read(cx).value(cx), "check ");
        assert!(!snapshot.mention_open);
    });
}
