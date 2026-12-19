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
    let (_, vcx) = cx.add_window_view({
        let hovered = hovered.clone();
        let pressed = pressed.clone();
        move |_, _| ModelMenuDividerHost {
            panel,
            divider_hovered: hovered,
            divider_pressed: pressed,
        }
    });
    let vcx: &mut VisualTestContext = vcx;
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
    let (app, vcx) = super::compact_host(&mut cx, root.path());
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

#[test]
fn reasoning_picker_accepts_keyboard_and_closes_when_model_picker_opens() {
    let root = TestConfigDir::new("nyaterm-ai-reasoning-picker");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, vcx) = super::compact_host(&mut cx, root.path());
    let effort = vcx.debug_bounds("ai-reasoning-control").unwrap();
    vcx.simulate_click(effort.center(), Modifiers::default());
    compact_draw(&app, vcx);
    assert!(vcx.debug_bounds("ai-reasoning-menu").is_some());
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
    vcx.simulate_click(effort.center(), Modifiers::default());
    compact_draw(&app, vcx);
    let model = vcx.debug_bounds("ai-model-control").unwrap();
    vcx.simulate_click(model.center(), Modifiers::default());
    compact_draw(&app, vcx);
    assert!(vcx.debug_bounds("ai-reasoning-menu").is_none());
    assert!(vcx.debug_bounds("ai-model-menu").is_some());
    vcx.simulate_click(model.center(), Modifiers::default());
    compact_draw(&app, vcx);
    assert!(vcx.debug_bounds("ai-model-menu").is_none());
    vcx.simulate_click(effort.center(), Modifiers::default());
    compact_draw(&app, vcx);
    assert!(vcx.debug_bounds("ai-reasoning-menu").is_some());
    vcx.simulate_click(effort.center(), Modifiers::default());
    compact_draw(&app, vcx);
    assert!(vcx.debug_bounds("ai-reasoning-menu").is_none());
}

#[test]
fn composer_menus_follow_their_controls_and_fit_all_width_tiers() {
    for width in [280., 309., 360., 480., 600.] {
        let root = TestConfigDir::new("nyaterm-ai-composer-widths");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let (app, vcx) = super::sized_host(&mut cx, root.path(), width);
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
            "ai-reasoning-control",
            "ai-execution-mode-chip",
            "ai-send-control",
        ] {
            super::assert_inside(card, vcx.debug_bounds(id).unwrap(), id);
        }
        let mode = vcx.debug_bounds("ai-work-mode-toggle").unwrap();
        assert!(mode.top() >= card.bottom());
        let model = vcx.debug_bounds("ai-model-control").unwrap();
        let effort = vcx.debug_bounds("ai-reasoning-control").unwrap();
        let chip = vcx.debug_bounds("ai-execution-mode-chip").unwrap();
        assert!(model.left() >= chip.right() && model.right() <= effort.left());
        assert!(model.size.width <= px(280.));
        for (control, id, align_left) in [
            (chip, "ai-execution-mode-menu", true),
            (effort, "ai-reasoning-menu", false),
            (model, "ai-model-menu", false),
        ] {
            vcx.simulate_click(control.center(), Modifiers::default());
            compact_draw(&app, vcx);
            let menu = vcx
                .debug_bounds(id)
                .unwrap_or_else(|| panic!("{id} at {width}"));
            super::assert_inside(host, menu, id);
            let gap = control.top() - menu.bottom();
            assert!(gap >= px(0.) && gap <= px(8.), "{id} at {width}: {gap:?}");
            if width >= 480. {
                let offset = if align_left {
                    menu.left() - control.left()
                } else {
                    menu.right() - control.right()
                };
                assert!(offset.abs() <= px(1.), "{id} at {width}: {offset:?}");
            }
        }
        vcx.simulate_click(
            point(host.left() + px(4.), host.top() + px(4.)),
            Modifiers::default(),
        );
        compact_draw(&app, vcx);
        assert!(vcx.debug_bounds("ai-model-menu").is_none());
    }
}

#[test]
fn short_model_name_sits_next_to_reasoning_without_filling_the_toolbar() {
    let root = TestConfigDir::new("nyaterm-ai-short-model");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, vcx) = super::sized_host(&mut cx, root.path(), 720.);
    super::edit_panel_snapshot(&app, vcx, |snapshot| {
        snapshot.model_label = "deepseek-flash".into();
    });
    let model = vcx.debug_bounds("ai-model-control").unwrap();
    let effort = vcx.debug_bounds("ai-reasoning-control").unwrap();
    assert!(
        model.size.width > px(28.) && model.size.width < px(180.),
        "{model:?}"
    );
    assert!((px(0.)..=px(8.)).contains(&(effort.left() - model.right())));
}

#[test]
fn reasoning_drag_only_commits_on_release_and_reset_restores_auto() {
    let root = TestConfigDir::new("nyaterm-ai-reasoning-release");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, vcx) = super::compact_host(&mut cx, root.path());
    let control = vcx.debug_bounds("ai-reasoning-control").unwrap();
    vcx.simulate_click(control.center(), Modifiers::default());
    compact_draw(&app, vcx);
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
    let (app, vcx) = super::compact_host(&mut cx, root.path());
    vcx.update(|_, cx| {
        app.update(cx, |app, cx| {
            let mut settings = app.ai.settings_config_cloned();
            settings.models[0].supported_reasoning_efforts = Some(vec![]);
            app.ai.replace_settings_config(settings, false);
            app.flush_ai_panel_snapshot(cx);
        })
    });
    compact_draw(&app, vcx);
    assert!(vcx.debug_bounds("ai-model-control").is_some());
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
fn skill_picker_arrows_wrap_and_enter_or_tab_completes_without_sending() {
    use nyaterm_core::{AiAgentKind, AiMode, ai::skills::Skill};

    let root = TestConfigDir::new("nyaterm-skill-picker-keys");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, vcx) = compact_host(&mut cx, root.path());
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
    let (app, vcx) = compact_host(&mut cx, root.path());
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

#[test]
fn session_picker_enter_selects_the_session_highlighted_by_down() {
    use crate::models::{SessionLaunchConfig, SessionRuntimeMetadata};

    let root = TestConfigDir::new("nyaterm-session-picker-keys");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, vcx) = compact_host(&mut cx, root.path());
    app.update(vcx, |app, _| {
        for id in ["first", "second"] {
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
                    disconnected: false,
                },
            );
        }
    });
    focus_prompt(&app, vcx, "check @");
    vcx.simulate_keystrokes("down enter");
    compact_draw(&app, vcx);
    app.read_with(vcx, |app, cx| {
        assert_eq!(app.ai.chat_target_session_ids(), &["second"]);
        let snapshot = app.ai_panel.read(cx).snapshot().unwrap();
        assert_eq!(snapshot.prompt_input.read(cx).value(cx), "check ");
        assert!(!snapshot.mention_open);
    });
}
