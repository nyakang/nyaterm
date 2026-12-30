//! Codex model IDs and effort levels are scoped to one external profile.
use super::super::state::CodexControls;
use super::AiPanel;
use gpui::{AnyElement, Context, div, prelude::*, px};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaDropdownMenu, NyaMenuAnchor, NyaMenuItem};

fn effort_label(value: &str) -> String {
    serde_json::from_value(serde_json::Value::String(value.to_owned()))
        .map(|effort| super::super::reasoning_effort_label(&effort))
        .unwrap_or_else(|_| value.to_owned())
}

impl AiPanel {
    pub(super) fn codex_model_control(
        &self,
        controls: &CodexControls,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let catalog = controls.catalog.as_deref();
        let name = |id: &str| {
            catalog
                .and_then(|c| c.model(id))
                .map_or_else(|| id.to_owned(), |m| m.name.clone())
        };
        let auto = t!("ai.reasoningEffort.auto").to_string();
        let default = controls
            .default_model
            .as_deref()
            .map(|id| format!("{auto} · {}", name(id)))
            .unwrap_or_else(|| auto.clone());
        let selected = controls.selection.model.as_deref();
        let mut items = Vec::new();
        for (id, label) in std::iter::once((None, default)).chain(
            catalog
                .into_iter()
                .flat_map(|c| c.models.iter())
                .map(|m| (Some(m.id.clone()), m.name.clone())),
        ) {
            let target = controls.target.clone();
            let mut item = NyaMenuItem::action(label).checked(selected == id.as_deref());
            if let Some(id) = &id {
                item = item.tooltip(id.clone());
            }
            items.push(item.on_click(cx.listener(move |panel, _, window, cx| {
                panel.with_app(cx, |app, cx| {
                    app.ai.choose_codex_model(&target, id.clone());
                    app.focus_text_input_if_present("ai.chat.prompt", window, cx);
                    app.defer_ai_panel_snapshot_flush(cx);
                });
            })));
        }
        items.push(NyaMenuItem::separator());
        let target = controls.target.clone();
        let refresh = if controls.loading {
            t!("common.loading").to_string()
        } else if controls.failed {
            format!("{} · {}", t!("ai.refreshModels"), t!("common.retry"))
        } else {
            t!("ai.refreshModels").to_string()
        };
        items.push(
            NyaMenuItem::action(refresh)
                .disabled(controls.loading)
                .icon("icons/fe/refresh.svg")
                .on_click(cx.listener(move |panel, _, _, cx| {
                    panel.with_app(cx, |app, cx| {
                        if app.ai.codex_controls().is_some_and(|c| c.target == target) {
                            app.ensure_codex_models(true, cx);
                            app.defer_ai_panel_snapshot_flush(cx);
                        }
                    });
                })),
        );
        let label = controls.model_id().map(name).unwrap_or_else(|| {
            if controls.loading {
                t!("common.loading").to_string()
            } else {
                auto.clone()
            }
        });
        let tooltip = if let Some(id) = selected {
            format!("{} · {id}", t!("ai.model"))
        } else {
            format!("{} · {auto} · {label}", t!("ai.model"))
        };
        div()
            .debug_selector(|| "ai-codex-model-control".to_string())
            .min_w_0()
            .flex_1()
            .h(px(28.))
            .child(
                NyaDropdownMenu::new("ai-codex-model")
                    .select_trigger()
                    .label(label)
                    .tooltip(tooltip)
                    .disabled(disabled)
                    .anchor(NyaMenuAnchor::BottomLeft)
                    .min_width(px(212.))
                    .max_width(px(320.))
                    .items(items),
            )
            .into_any_element()
    }

    pub(super) fn codex_effort_control(
        &self,
        controls: &CodexControls,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let selected = controls.selection.effort.as_deref();
        let levels = controls.efforts();
        if levels.is_empty() && selected.is_none() {
            return None;
        }
        let title = |level: Option<&str>| {
            level
                .map(effort_label)
                .unwrap_or_else(|| t!("ai.reasoningEffort.auto").to_string())
        };
        let items = std::iter::once(None)
            .chain(levels.iter().map(|v| Some(v.as_str())))
            .map(|level| {
                let target = controls.target.clone();
                let value = level.map(str::to_owned);
                NyaMenuItem::action(title(level))
                    .checked(level == selected)
                    .on_click(cx.listener(move |panel, _, window, cx| {
                        panel.with_app(cx, |app, cx| {
                            app.ai.choose_codex_effort(&target, value.clone());
                            app.focus_text_input_if_present("ai.chat.prompt", window, cx);
                            app.defer_ai_panel_snapshot_flush(cx);
                        });
                    }))
            })
            .collect::<Vec<_>>();
        Some(
            div()
                .debug_selector(|| "ai-codex-effort-control".to_string())
                .min_w_0()
                .w(px(if self.layout.is_compact() { 78. } else { 102. }))
                .h(px(28.))
                .child(
                    NyaDropdownMenu::new("ai-codex-effort")
                        .select_trigger()
                        .label(title(selected))
                        .tooltip(format!(
                            "{} · {}",
                            t!("ai.reasoningIntensity"),
                            title(selected)
                        ))
                        .disabled(disabled)
                        .anchor(NyaMenuAnchor::BottomRight)
                        .min_width(px(148.))
                        .items(items),
                )
                .into_any_element(),
        )
    }
}
