use std::collections::HashMap;

use super::super::{
    settings_preference_row, settings_preference_rows, settings_preference_section,
    settings_preference_section_with_action, settings_preference_toggle_row, settings_switch,
};
use crate::features::pages::settings::global_search::item as settings_search_item;
use crate::features::pages::settings::panel::SettingsPanel;
use crate::models::{AiActionEditorField, AiActionListKind};
use gpui::{AnyElement, Context, FocusHandle, IntoElement, div, prelude::*, px, rgb};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaButton, NyaButtonVariant, NyaIconButton};

/// Focus handles belong to the panel; disclosure state belongs to AI settings.
#[derive(Default)]
pub(in crate::features::pages::settings) struct AiRuleFocus {
    handles: HashMap<(&'static str, Option<String>), FocusHandle>,
}

impl AiRuleFocus {
    fn handle(
        &mut self,
        kind: AiActionListKind,
        id: Option<&str>,
        cx: &mut Context<SettingsPanel>,
    ) -> FocusHandle {
        self.handles
            .entry((kind.input_key(), id.map(str::to_owned)))
            .or_insert_with(|| cx.focus_handle())
            .clone()
    }
}

impl SettingsPanel {
    pub(in crate::features) fn ai_rules_settings_section(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let skills = settings_preference_rows(palette)
            .child(settings_search_item(
                "skills.autoMatch",
                settings_preference_toggle_row(
                    palette,
                    self.content_width,
                    t!("skills.autoMatch"),
                    Some(t!("skills.autoHint").into()),
                    settings_switch(
                        palette,
                        "ai-skills-toggle",
                        self.ai.settings_config().agent_auto_match_skills,
                        cx.listener(|panel, _, _, cx| panel.toggle_ai_agent_auto_match_skills(cx)),
                    ),
                )
                .into_any_element(),
                cx,
            ))
            .child(settings_search_item(
                "skills.local",
                settings_preference_row(
                    palette,
                    self.content_width,
                    t!("skills.local"),
                    None,
                    NyaButton::new("ai-manage-skills", t!("skills.manage"))
                        .form_control()
                        .icon("icons/menu/book.svg")
                        .on_click(cx.listener(|panel, _, window, cx| {
                            panel.with_app(cx, |app, cx| app.open_skill_manager(window, cx));
                        })),
                ),
                cx,
            ));
        let limit = settings_search_item(
            "ai.maxAiFileSize",
            settings_preference_row(
                palette,
                self.content_width,
                format!("{} (MiB)", t!("ai.maxAiFileSize")),
                Some(t!("ai.maxAiFileSizeDesc").into()),
                // Keep the historical input ID; its numeric value is measured in MiB.
                self.existing_number_input_box("ai.number.file-size-mb"),
            )
            .into_any_element(),
            cx,
        );
        let terminal = self.ai_action_editor(AiActionListKind::Terminal, cx);
        let file = self.ai_action_editor(AiActionListKind::File, cx);
        div()
            .flex()
            .flex_col()
            .gap_6()
            .child(settings_search_item(
                "ai.rules",
                settings_preference_section(palette, Some(t!("skills.management")), None, skills),
                cx,
            ))
            .child(settings_preference_section(palette, None, None, limit))
            .child(settings_search_item("ai.terminalActions", terminal, cx))
            .child(settings_search_item("ai.fileActions", file, cx))
    }

    fn ai_action_editor(&mut self, kind: AiActionListKind, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.theme_palette();
        let (title, actions) = match kind {
            AiActionListKind::Terminal => (
                t!("ai.terminalActions"),
                self.ai.settings_config().terminal_ai_actions.clone(),
            ),
            AiActionListKind::File => (
                t!("ai.fileActions"),
                self.ai.settings_config().file_ai_actions.clone(),
            ),
        };
        self.ai_rule_focus.handles.retain(|(list, id), _| {
            *list != kind.input_key()
                || id
                    .as_ref()
                    .is_none_or(|id| actions.iter().any(|action| &action.id == id))
        });
        let add_focus = self.ai_rule_focus.handle(kind, None, cx);
        let add = NyaButton::new(format!("ai-action-add-{kind:?}"), t!("common.add"))
            .form_control()
            .track_focus(&add_focus)
            .icon("icons/settings/plus.svg")
            .on_click(
                cx.listener(move |panel, _, window, cx| panel.add_ai_action(kind, window, cx)),
            );
        let mut rows = settings_preference_rows(palette);
        if actions.is_empty() {
            rows = rows.child(
                div()
                    .py_4()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child(t!("ai.ruleEditor.empty")),
            );
        }
        for (index, action) in actions.iter().enumerate() {
            let expanded = self.ai.action_editor.expanded(kind) == Some(action.id.as_str());
            let toggle_id = action.id.clone();
            let delete_id = action.id.clone();
            let expand_id = action.id.clone();
            let focus = self.ai_rule_focus.handle(kind, Some(&action.id), cx);
            let click_focus = focus.clone();
            // Deletion restores focus to the next surviving row, then the previous,
            // or the Add button when the list becomes empty.
            let neighbor = actions
                .get(index + 1)
                .or_else(|| index.checked_sub(1).and_then(|i| actions.get(i)));
            let delete_focus =
                self.ai_rule_focus
                    .handle(kind, neighbor.map(|action| action.id.as_str()), cx);
            let summary = if action.prompt.trim().is_empty() {
                t!("ai.ruleEditor.noPrompt").into_owned()
            } else {
                action
                    .prompt
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            let name = if action.name.trim().is_empty() {
                t!("ai.ruleEditor.unnamed").into_owned()
            } else {
                action.name.clone()
            };
            let disclosure = NyaButton::new(
                format!("ai-action-expand-{}-{}", kind.input_key(), action.id),
                name.clone(),
            )
            .variant(NyaButtonVariant::Ghost)
            .track_focus(&focus)
            .full_width()
            .label_left()
            .height(px(56.))
            .icon(if expanded {
                "icons/chevron-down.svg"
            } else {
                "icons/fe/forward.svg"
            })
            .accessibility_label(format!(
                "{}: {name}",
                t!(if expanded {
                    "ai.ruleEditor.collapse"
                } else {
                    "ai.ruleEditor.expand"
                })
            ))
            .rich_label(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .truncate()
                            .text_size(nyaterm_ui::typography::UI_BODY_REMS)
                            .child(name),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(summary),
                    ),
            )
            .on_click(cx.listener(move |panel, _, window, cx| {
                window.focus(&click_focus, cx);
                panel.with_app(cx, |app, _| {
                    app.ai.toggle_settings_action_editor(kind, &expand_id)
                });
            }));
            let mut row = div()
                .id(format!("ai-action-{}-{}", kind.input_key(), action.id))
                .min_w_0()
                .flex()
                .flex_col()
                .py_1()
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            rule_control(kind, &action.id, "expand", disclosure)
                                .min_w(px(120.))
                                .flex_1(),
                        )
                        .child(rule_control(
                            kind,
                            &action.id,
                            "enabled",
                            settings_switch(
                                palette,
                                format!("ai-action-enabled-{}-{}", kind.input_key(), action.id),
                                action.enabled,
                                cx.listener(move |panel, _, _, cx| {
                                    panel.toggle_ai_action_enabled(kind, toggle_id.clone(), cx)
                                }),
                            ),
                        ))
                        .child(rule_control(
                            kind,
                            &action.id,
                            "delete",
                            NyaIconButton::new(
                                format!("ai-action-delete-{}-{}", kind.input_key(), action.id),
                                "icons/settings/trash.svg",
                            )
                            .form_control()
                            .tooltip(t!("common.delete"))
                            .on_click(cx.listener(
                                move |panel, _, window, cx| {
                                    panel.remove_ai_action(kind, delete_id.clone(), cx);
                                    window.focus(&delete_focus, cx);
                                },
                            )),
                        )),
                );
            if expanded {
                let name_input = self.existing_text_input_box(
                    Self::ai_action_text_input_id(kind, &action.id, AiActionEditorField::Name),
                    false,
                );
                let prompt_input = self.existing_text_input_box(
                    Self::ai_action_text_input_id(kind, &action.id, AiActionEditorField::Prompt),
                    true,
                );
                row = row.child(
                    div()
                        .debug_selector({
                            let id = action.id.clone();
                            move || format!("ai-action-editor-{}-{id}", kind.input_key())
                        })
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .pt_2()
                        .pb_3()
                        .child(
                            div()
                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                .text_color(rgb(palette.text_muted))
                                .child(t!("ai.ruleEditor.name")),
                        )
                        .child(div().w_full().min_w_0().child(name_input))
                        .child(
                            div()
                                .mt_2()
                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                .text_color(rgb(palette.text_muted))
                                .child(t!("ai.actionPrompt")),
                        )
                        .child(div().w_full().min_w_0().child(prompt_input)),
                );
            }
            rows = rows.child(row);
        }
        settings_preference_section_with_action(
            palette,
            Some(title),
            None,
            Some(rule_control(kind, "add", "button", add).into_any_element()),
            rows,
        )
        .into_any_element()
    }
}

fn rule_control(
    kind: AiActionListKind,
    id: &str,
    control: &str,
    element: impl IntoElement,
) -> gpui::Div {
    let selector = format!("ai-rule-{}-{id}-{control}", kind.input_key());
    div()
        .min_w_0()
        .debug_selector(move || selector.clone())
        .child(element)
}
