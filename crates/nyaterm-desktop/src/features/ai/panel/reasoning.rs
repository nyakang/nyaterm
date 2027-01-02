//! The slider owns only an uncommitted preview; AI settings own the chosen effort.

use nyaterm_ui::visual::radius;
use std::sync::Arc;

use gpui::{
    Context, Entity, FocusHandle, IntoElement, MouseButton, Subscription, div, prelude::*, px, rgb,
};
use nyaterm_core::AiReasoningEffort;
use nyaterm_i18n::t;
use nyaterm_ui::{
    NyaButton, NyaButtonVariant, NyaIconButton, NyaSlider, NyaSliderEvent, NyaSliderState,
    NyaSliderValue,
};

use super::{AiPanel, AiPanelSnapshot};
use crate::features::NyaTermApp;
use crate::features::text_inputs::TextInputSetup;

impl NyaTermApp {
    pub(super) fn toggle_ai_model_picker(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let selected_index = self.ai_selected_model_index();
        if self.ai.toggle_discovery_menu(selected_index) {
            self.reset_text_input("ai.model-search", "", cx);
            let field = self.text_input(
                "ai.model-search",
                "",
                TextInputSetup::placeholder(t!("ai.searchModels")),
                cx,
            );
            if !self.ai_enabled_models().is_empty() {
                window.focus(&field.read(cx).focus_handle(), cx);
            }
        } else {
            self.focus_text_input_if_present("ai.chat.prompt", window, cx);
        }
    }
}

pub(super) struct ReasoningSlider {
    state: Entity<NyaSliderState>,
    focus: FocusHandle,
    choices: Arc<[AiReasoningEffort]>,
    committed: AiReasoningEffort,
    model_id: Option<String>,
    _subscription: Subscription,
}

impl AiPanel {
    pub(super) fn sync_reasoning_slider(
        &mut self,
        snapshot: &AiPanelSnapshot,
        cx: &mut Context<Self>,
    ) {
        if !snapshot.reasoning_menu_open
            || snapshot.external_agent
            || snapshot.reasoning_choices.len() <= 1
        {
            self.reasoning_slider = None;
            return;
        }
        if self.reasoning_slider.as_ref().is_some_and(|slider| {
            slider.choices == snapshot.reasoning_choices
                && slider.committed == snapshot.reasoning_effort
                && slider.model_id == snapshot.selected_model_id
        }) {
            return;
        }
        let index = snapshot
            .reasoning_choices
            .iter()
            .position(|effort| *effort == snapshot.reasoning_effort)
            .unwrap_or(0);
        if let Some(slider) = &mut self.reasoning_slider
            && slider.choices == snapshot.reasoning_choices
            && slider.model_id == snapshot.selected_model_id
            && slider.state.read(cx).value() == NyaSliderValue::Single(index as f32)
        {
            // Keep the thumb's keyboard focus when committing its preview.
            slider.committed = snapshot.reasoning_effort.clone();
            return;
        }
        let choices = snapshot.reasoning_choices.clone();
        let state = cx.new(|_| {
            NyaSliderState::new()
                .min(0.)
                .max((choices.len() - 1) as f32)
                .step(1.)
                .default_value(index as f32)
        });
        let subscription = cx.subscribe(&state, |panel, _, event, cx| {
            if let NyaSliderEvent::Release(NyaSliderValue::Single(value)) = event {
                let effort = panel
                    .reasoning_slider
                    .as_ref()
                    .and_then(|slider| slider.choices.get(value.round() as usize))
                    .cloned();
                if let Some(effort) = effort {
                    panel.with_app(cx, |app, cx| {
                        if app.ai.reasoning_menu_is_open() {
                            app.set_ai_reasoning_effort(effort, cx);
                        }
                    });
                }
            }
            cx.notify();
        });
        let focus = self
            .reasoning_slider
            .as_ref()
            .map(|slider| slider.focus.clone())
            .unwrap_or_else(|| cx.focus_handle());
        self.reasoning_slider = Some(ReasoningSlider {
            state,
            focus,
            choices,
            committed: snapshot.reasoning_effort.clone(),
            model_id: snapshot.selected_model_id.clone(),
            _subscription: subscription,
        });
    }

    pub(super) fn picker_height(&self) -> gpui::Pixels {
        // The editable body is behind the menu and does not consume its height budget.
        (self.composer_layout.panel_height - self.composer_layout.footer_height() - px(8.))
            .clamp(px(40.), px(360.))
    }

    pub(super) fn ai_reasoning_selector(
        &self,
        snapshot: &AiPanelSnapshot,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .debug_selector(|| "ai-reasoning-control".to_string())
            .flex_none()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                NyaButton::new(
                    "ai-reasoning-selector",
                    format!(
                        "{} · {}",
                        t!("ai.reasoningIntensity"),
                        super::super::reasoning_effort_label(&snapshot.reasoning_effort)
                    ),
                )
                .full_width()
                .label_left()
                .content(
                    gpui::svg()
                        .size(px(12.))
                        .flex_none()
                        .path("icons/menu/chevron-right.svg"),
                )
                .variant(NyaButtonVariant::Ghost)
                .small()
                .compact()
                .height(px(28.))
                .tooltip(t!("ai.reasoningIntensity"))
                .on_click(cx.listener(|panel, _, window, cx| {
                    let open = panel.with_app(cx, |app, cx| {
                        let open = app.ai.toggle_reasoning_menu();
                        app.defer_ai_panel_snapshot_flush(cx);
                        if !open {
                            app.focus_text_input_if_present("ai.chat.prompt", window, cx);
                        }
                        open
                    });
                    if open {
                        // Build the input before the deferred snapshot arrives, so
                        // keyboard focus can move immediately with this click.
                        if let Some(mut snapshot) = panel.snapshot.clone() {
                            snapshot.reasoning_menu_open = true;
                            panel.sync_reasoning_slider(&snapshot, cx);
                            if let Some(slider) = &panel.reasoning_slider {
                                window.focus(&slider.focus, cx);
                            }
                        }
                    }
                })),
            )
    }

    pub(super) fn ai_reasoning_menu(
        &self,
        snapshot: &AiPanelSnapshot,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let Some(slider) = &self.reasoning_slider else {
            return div().into_any_element();
        };
        let NyaSliderValue::Single(value) = slider.state.read(cx).value() else {
            return div().into_any_element();
        };
        let current = slider
            .choices
            .get(value.round() as usize)
            .unwrap_or(&AiReasoningEffort::Auto);
        let palette = snapshot.chrome.palette;
        div()
            .id("ai-reasoning-menu")
            .debug_selector(|| "ai-reasoning-menu".to_string())
            .occlude()
            .w_full()
            .rounded(radius::DIALOG)
            .border_1()
            .border_color(rgb(palette.border))
            .bg(snapshot.chrome.surface)
            .shadow_lg()
            .track_focus(&slider.focus)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(|panel, event: &gpui::MouseDownEvent, _, cx| {
                if event.button == MouseButton::Left
                    && !panel
                        .composer_layout
                        .toolbar
                        .is_some_and(|toolbar| toolbar.bounds().contains(&event.position))
                {
                    // A toolbar click owns the toggle/transition; dismissing on
                    // mouse-down would reopen the same menu on the later click.
                    panel.with_app(cx, |app, cx| {
                        app.ai.close_transient_menus();
                        app.defer_ai_panel_snapshot_flush(cx);
                    });
                }
            }))
            .on_key_down(
                cx.listener(|panel, event: &gpui::KeyDownEvent, window, cx| {
                    match event.keystroke.key.as_str() {
                        "escape" | "enter" => {
                            panel.with_app(cx, |app, cx| {
                                app.ai.close_transient_menus();
                                app.defer_ai_panel_snapshot_flush(cx);
                                app.focus_text_input_if_present("ai.chat.prompt", window, cx);
                            });
                            cx.stop_propagation();
                        }
                        "left" | "right" | "up" | "down" | "home" | "end" => {
                            if let Some(slider) = &panel.reasoning_slider {
                                let NyaSliderValue::Single(value) = slider.state.read(cx).value()
                                else {
                                    return;
                                };
                                let last = slider.choices.len() - 1;
                                let index = match event.keystroke.key.as_str() {
                                    "home" => 0,
                                    "end" => last,
                                    "left" | "down" => (value as usize).saturating_sub(1),
                                    _ => (value as usize + 1).min(last),
                                };
                                let effort = slider.choices[index].clone();
                                slider.state.update(cx, |state, cx| {
                                    state.set_value(index as f32, window, cx)
                                });
                                panel.with_app(cx, |app, cx| {
                                    app.set_ai_reasoning_effort(effort, cx)
                                });
                                cx.stop_propagation();
                            }
                        }
                        _ => {}
                    }
                }),
            )
            .child(nyaterm_ai_gpui::composer::reasoning_content(
                palette,
                super::super::reasoning_effort_label(current),
                div()
                    .debug_selector(|| "ai-reasoning-back".to_string())
                    .child(
                        NyaIconButton::new("ai-reasoning-back", "icons/fe/arrow-left.svg")
                            .size(px(28.))
                            .tooltip(t!("ai.models"))
                            .on_click(cx.listener(|panel, _, window, cx| {
                                panel
                                    .with_app(cx, |app, cx| app.toggle_ai_model_picker(window, cx));
                            })),
                    )
                    .into_any_element(),
                div()
                    .debug_selector(|| "ai-reasoning-reset-control".to_string())
                    .child(
                        NyaIconButton::new("ai-reasoning-reset", "icons/menu/reset.svg")
                            .size(px(28.))
                            .tooltip(t!("ai.resetReasoningAuto"))
                            .on_click(cx.listener(|panel, _, _, cx| {
                                panel.with_app(cx, |app, cx| {
                                    app.set_ai_reasoning_effort(AiReasoningEffort::Auto, cx)
                                });
                            })),
                    )
                    .into_any_element(),
                NyaSlider::new(&slider.state)
                    .accessibility_label(t!("ai.reasoningIntensity"))
                    .w_full()
                    .into_any_element(),
                &slider
                    .choices
                    .iter()
                    .map(super::super::reasoning_effort_label)
                    .collect::<Vec<_>>(),
                self.picker_height(),
            ))
            .into_any_element()
    }
}
