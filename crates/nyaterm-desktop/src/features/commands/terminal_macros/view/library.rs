use gpui::{
    AnyElement, Context, FontWeight, IntoElement, SharedString, Window, div, prelude::*, px, rgb,
    svg,
};
use nyaterm_core::terminal_macro::TerminalMacro;
use nyaterm_i18n::t;
use nyaterm_ui::visual::radius;
use nyaterm_ui::{
    NyaButtonVariant, NyaConfirmDialog, NyaDialogFooter, NyaDialogWindowExt as _, NyaDropdownMenu,
    NyaMenuItem, NyaScrollable as _, NyaSelectOption, NyaSwitch, NyaTooltip,
};

use super::{button, field_label, footer};
use crate::features::commands::automation::{AutomationKind, AutomationPage};
use crate::features::{NyaTermApp, text_inputs::TextInputSetup};

impl NyaTermApp {
    pub(in crate::features) fn macro_library_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.theme_palette();
        let query = self.commands.automation.search.trim().to_lowercase();
        let selected_category = self.commands.automation.category.clone();
        let kind = self.commands.automation.kind;
        let documents = self.commands.macros.catalog.macros.clone();
        let categories: Vec<_> = self
            .commands
            .quick_command_categories()
            .iter()
            .map(|category| (category.id.clone(), category.name.clone()))
            .collect();
        let selected = if selected_category == "all"
            || selected_category == "uncategorized"
            || categories.iter().any(|(id, _)| id == &selected_category)
        {
            selected_category
        } else {
            "all".to_string()
        };
        let edit_blocked = self.commands.macros.busy || self.commands.macros.recording.is_some();
        let search_text = self.commands.automation.search.clone();
        let search = self
            .text_input_box(
                "macro.search",
                &search_text,
                TextInputSetup::placeholder(t!("automation.search")),
                cx,
            )
            .height(px(32.));
        let kind_select = self.form_select_control(
            "macro.kind",
            vec![
                NyaSelectOption::new("all", t!("automation.allTypes")),
                NyaSelectOption::new("macros", t!("automation.macros")),
                NyaSelectOption::new("scripts", t!("automation.scripts")),
                NyaSelectOption::new("triggers", t!("automation.triggers")),
            ],
            Some(
                match kind {
                    AutomationKind::All => "all",
                    AutomationKind::Macros => "macros",
                    AutomationKind::Scripts => "scripts",
                    AutomationKind::Triggers => "triggers",
                }
                .into(),
            ),
            false,
            cx,
        );
        let new_menu = NyaDropdownMenu::new("automation-new")
            .label(t!("automation.new"))
            .disabled(edit_blocked)
            .icon("icons/plus.svg")
            .items(vec![
                NyaMenuItem::action(t!("macro.new"))
                    .icon("icons/conn/terminal.svg")
                    .on_click(cx.listener(|this, _, _, cx| this.new_terminal_macro(cx))),
                NyaMenuItem::action(t!("script.new"))
                    .icon("icons/file/code.svg")
                    .on_click(cx.listener(|this, _, _, cx| this.new_terminal_script(cx))),
                NyaMenuItem::action(t!("trigger.new"))
                    .icon("icons/ai/send.svg")
                    .on_click(cx.listener(|this, _, _, cx| this.new_terminal_trigger(cx))),
            ]);
        let more = NyaDropdownMenu::new("automation-more")
            .icon("icons/conn/more.svg")
            .tooltip(t!("automation.more"))
            .items(vec![
                NyaMenuItem::action(t!("macro.import"))
                    .icon("icons/import.svg")
                    .on_click(cx.listener(|this, _, _, cx| this.import_macro_file(cx))),
                NyaMenuItem::action(t!("macro.exportAll"))
                    .icon("icons/menu/export.svg")
                    .on_click(cx.listener(|this, _, _, cx| this.export_macro_file(None, cx))),
            ]);
        let mut sidebar = div()
            .id("automation-categories")
            .w(px(180.))
            .flex_none()
            .h_full()
            .p_3()
            .flex()
            .flex_col()
            .gap_1()
            .border_r_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.surface));
        sidebar = sidebar.child(field_label(palette, t!("automation.category")).mb_2());
        for (id, name) in [
            (
                "all".to_string(),
                t!("quickCommands.allCategories").into_owned(),
            ),
            (
                "uncategorized".to_string(),
                t!("quickCommands.uncategorized").into_owned(),
            ),
        ]
        .into_iter()
        .chain(categories.iter().cloned())
        {
            let is_selected = id == selected;
            let category_id = id.clone();
            sidebar = sidebar.child(
                button(format!("automation-category-{id}"), name)
                    .variant(NyaButtonVariant::Ghost)
                    .selected(is_selected)
                    .full_width()
                    .label_left()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.commands.automation.category = category_id.clone();
                        cx.notify();
                    })),
            );
        }
        let mut rows = div().flex().flex_col();
        let mut visible = 0;
        for document in documents.iter().filter(|item| {
            let script = item.version == 2;
            let trigger = item.is_trigger();
            let category = item
                .category_id
                .as_deref()
                .filter(|id| categories.iter().any(|(known, _)| known == id))
                .unwrap_or("uncategorized");
            (item.name.to_lowercase().contains(&query)
                || item.description.to_lowercase().contains(&query))
                && (selected == "all" || selected == category)
                && match kind {
                    AutomationKind::All => true,
                    AutomationKind::Macros => !script && !trigger,
                    AutomationKind::Scripts => script,
                    AutomationKind::Triggers => trigger,
                }
        }) {
            visible += 1;
            let is_script = document.script_source().is_ok();
            let trigger_doc = document.trigger_document().ok();
            let is_trigger = trigger_doc.is_some();
            let supported = is_script || is_trigger || document.program().is_ok();
            let run = document.clone();
            let edit = document.clone();
            let toggle_doc = document.clone();
            let duplicate = document.clone();
            let delete = document.clone();
            let export = document.id.clone();
            let run_blocked = !supported
                || self.commands.macros.busy
                || self.commands.scripts.ui.busy
                || (!is_script
                    && (self.commands.macros.recording.is_some()
                        || self.commands.macros.running.is_some()));
            let row_more = NyaDropdownMenu::new(format!("automation-row-more-{}", document.id))
                .icon("icons/conn/more.svg")
                .tooltip(t!("automation.more"))
                .items(vec![
                    NyaMenuItem::action(t!("macro.copy"))
                        .disabled(!supported || edit_blocked)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let mut document = duplicate.clone();
                            document.id = nyaterm_core::uuid();
                            if is_trigger {
                                this.edit_terminal_trigger(document, None, cx);
                            } else if is_script {
                                this.edit_terminal_script(document, None, cx);
                            } else {
                                this.edit_terminal_macro(document, None, cx);
                            }
                        })),
                    NyaMenuItem::action(t!("macro.export")).on_click(cx.listener(
                        move |this, _, _, cx| this.export_macro_file(Some(export.clone()), cx),
                    )),
                    NyaMenuItem::separator(),
                    NyaMenuItem::action(t!("macro.delete"))
                        .disabled(self.commands.macros.busy)
                        .danger()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.confirm_macro_delete(delete.clone(), window, cx)
                        })),
                ]);
            let subtitle = if !supported {
                t!("macro.unsupported").into_owned()
            } else if let Some(trigger) = &trigger_doc {
                let scope_text = match &trigger.scope {
                    nyaterm_core::terminal_macro::trigger::TriggerScope::Global => {
                        t!("trigger.scopeGlobalShort").into_owned()
                    }
                    nyaterm_core::terminal_macro::trigger::TriggerScope::Connections {
                        connection_ids,
                    } => t!(
                        "trigger.scopeConnectionsCount",
                        count = connection_ids.len()
                    )
                    .into_owned(),
                };
                format!(
                    "{} · {} · {}",
                    t!("automation.triggers"),
                    scope_text,
                    nyaterm_commands_gpui::trigger_editor::trigger_action_summary(&trigger.action),
                )
            } else if is_script {
                "NyaScript".to_string()
            } else {
                t!("automation.stepCount", count = document.steps.len()).into_owned()
            };
            let primary_control = if let Some(trigger) = &trigger_doc {
                NyaSwitch::new(SharedString::from(format!(
                    "trigger-row-toggle-{}",
                    document.id
                )))
                .checked(trigger.enabled)
                .disabled(self.commands.macros.busy)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_terminal_trigger_enabled(toggle_doc.clone(), cx);
                }))
                .into_any_element()
            } else {
                button(format!("macro-run-{}", document.id), t!("macro.run"))
                    .variant(NyaButtonVariant::Ghost)
                    .icon("icons/play.svg")
                    .disabled(run_blocked)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if is_script {
                            this.request_script_run(run.clone(), cx);
                        } else {
                            this.request_macro_run(run.clone(), cx);
                        }
                    }))
                    .into_any_element()
            };
            rows = rows.child(
                div()
                    .id(SharedString::from(format!("macro-row-{}", document.id)))
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_3()
                    .py_3()
                    .border_b_1()
                    .border_color(rgb(palette.border))
                    .hover(|row| row.bg(rgb(palette.hover)))
                    .child(
                        div()
                            .w(px(34.))
                            .h(px(34.))
                            .flex_none()
                            .rounded(radius::CONTROL)
                            .bg(rgb(palette.surface_elevated))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                svg()
                                    .path(if is_trigger {
                                        "icons/ai/send.svg"
                                    } else if is_script {
                                        "icons/file/code.svg"
                                    } else {
                                        "icons/conn/terminal.svg"
                                    })
                                    .size(px(18.))
                                    .text_color(rgb(palette.primary)),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(document.name.clone())
                                    .when(document.shortcut.is_some(), |this| {
                                        this.child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(palette.text_muted))
                                                .child(
                                                    document.shortcut.clone().unwrap_or_default(),
                                                ),
                                        )
                                    }),
                            )
                            .when(!document.description.is_empty(), |row| {
                                row.child(
                                    div()
                                        .truncate()
                                        .text_xs()
                                        .text_color(rgb(palette.text_muted))
                                        .child(document.description.clone()),
                                )
                            })
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(if supported {
                                        palette.text_dimmed
                                    } else {
                                        palette.warning
                                    }))
                                    .child(subtitle),
                            ),
                    )
                    .child(primary_control)
                    .child(
                        button(format!("macro-edit-{}", document.id), t!("macro.edit"))
                            .variant(NyaButtonVariant::Ghost)
                            .disabled(!supported || edit_blocked)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if is_trigger {
                                    this.edit_terminal_trigger(
                                        edit.clone(),
                                        Some(edit.clone()),
                                        cx,
                                    );
                                } else if is_script {
                                    this.edit_terminal_script(edit.clone(), Some(edit.clone()), cx);
                                } else {
                                    this.edit_terminal_macro(edit.clone(), Some(edit.clone()), cx);
                                }
                            })),
                    )
                    .child(row_more),
            );
        }
        let loading = self.commands.macros.loading;
        let failed = self.commands.macros.load_error;
        let content = if loading && documents.is_empty() {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(palette.text_muted))
                .child(t!("automation.loading"))
                .into_any_element()
        } else if failed {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .child(t!("automation.loadFailed"))
                .child(
                    button("automation-load-retry", t!("automation.retry"))
                        .on_click(cx.listener(|this, _, _, cx| this.refresh_terminal_macros(cx))),
                )
                .into_any_element()
        } else if visible == 0 {
            div()
                .flex_1()
                .p_6()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .child(
                    svg()
                        .path("icons/conn/terminal.svg")
                        .size(px(40.))
                        .text_color(rgb(palette.text_dimmed)),
                )
                .child(div().text_lg().child(if documents.is_empty() {
                    t!("automation.emptyTitle")
                } else {
                    t!("automation.noResults")
                }))
                .when(documents.is_empty(), |view| {
                    view.child(
                        div()
                            .max_w(px(380.))
                            .text_sm()
                            .text_center()
                            .text_color(rgb(palette.text_muted))
                            .child(t!("automation.emptyDescription")),
                    )
                })
                .child(if documents.is_empty() {
                    button("automation-empty-new", t!("macro.new"))
                        .disabled(edit_blocked)
                        .variant(NyaButtonVariant::Primary)
                        .on_click(cx.listener(|this, _, _, cx| this.new_terminal_macro(cx)))
                } else {
                    button("automation-clear-filters", t!("automation.clearFilters")).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.commands.automation.search.clear();
                            this.commands.automation.category = "all".into();
                            this.commands.automation.kind = AutomationKind::All;
                            this.forget_text_inputs("macro.search");
                            cx.notify();
                        }),
                    )
                })
                .into_any_element()
        } else {
            div()
                .debug_selector(|| "automation-library-list".into())
                .flex_1()
                .min_h_0()
                .child(
                    div()
                        .id("automation-library-list")
                        .size_full()
                        .overflow_y_scrollbar()
                        .child(rows),
                )
                .into_any_element()
        };
        let feedback = self.commands.triggers.feedback(cx);
        let status = if !feedback.is_empty() {
            feedback.to_owned()
        } else if !self.commands.scripts.ui.status.is_empty() {
            self.commands.scripts.ui.status.clone()
        } else {
            self.commands.macros.status.clone()
        };
        let status_summary = status.lines().next().unwrap_or_default().to_string();
        let checking = self.commands.scripts.ui.busy;
        let has_macro = self.commands.macros.editor.is_some();
        let has_script = self.commands.scripts.ui.editor.is_some();
        let has_trigger = self.commands.triggers.editor.is_some();
        div()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .child(
                div()
                    .debug_selector(|| "automation-library-toolbar".into())
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_2()
                    .p_4()
                    .border_b_1()
                    .border_color(rgb(palette.border))
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t!("automation.library")),
                    )
                    .child(div().flex_1())
                    .when(has_macro || has_script || has_trigger, |toolbar| {
                        toolbar.child(
                            button("automation-continue", t!("automation.continueEditing"))
                                .variant(NyaButtonVariant::Ghost)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.open_automation_page(
                                        if has_macro {
                                            AutomationPage::MacroEditor
                                        } else if has_script {
                                            AutomationPage::ScriptEditor
                                        } else {
                                            AutomationPage::TriggerEditor
                                        },
                                        cx,
                                    );
                                })),
                        )
                    })
                    .child(
                        button("automation-runs", t!("script.runs"))
                            .variant(NyaButtonVariant::Ghost)
                            .on_click(cx.listener(|this, _, _, cx| this.open_terminal_scripts(cx))),
                    )
                    .child(
                        button("automation-record", t!("macro.record"))
                            .icon("icons/record.svg")
                            .disabled(
                                self.session.active_id().is_none()
                                    || self.commands.macros.recording.is_some()
                                    || self.commands.macros.running.is_some()
                                    || edit_blocked,
                            )
                            .on_click(
                                cx.listener(|this, _, _, cx| this.request_macro_recording(cx)),
                            ),
                    )
                    .child(new_menu)
                    .child(more),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(
                        div()
                            .w(px(180.))
                            .flex_none()
                            .min_h_0()
                            .overflow_y_scrollbar()
                            .child(sidebar),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .p_3()
                                    .child(
                                        div()
                                            .debug_selector(|| "automation-library-search".into())
                                            .flex_1()
                                            .min_w_0()
                                            .child(search),
                                    )
                                    .child(div().w(px(140.)).child(kind_select)),
                            )
                            .child(content),
                    ),
            )
            .child(
                footer(palette)
                    .debug_selector(|| "automation-library-footer".into())
                    .child(
                        div()
                            .id("automation-library-status")
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(rgb(palette.text_muted))
                            .child(status_summary)
                            .tooltip(move |window, cx| {
                                NyaTooltip::new(status.clone()).build(window, cx)
                            }),
                    )
                    .when(checking, |bar| {
                        bar.child(
                            button("automation-checking", t!("script.checking"))
                                .variant(NyaButtonVariant::Ghost)
                                .loading(true)
                                .disabled(true),
                        )
                    }),
            )
            .into_any_element()
    }

    fn confirm_macro_delete(
        &mut self,
        document: TerminalMacro,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app = cx.weak_entity();
        let message = t!("automation.deleteConfirm", name = document.name).into_owned();
        window.open_nya_dialog(cx, move |dialog, _, _| {
            let app = app.clone();
            let document = document.clone();
            NyaConfirmDialog::new(
                dialog.title(t!("macro.delete")).width(400.),
                NyaDialogFooter::new(t!("macro.cancel"), t!("macro.delete")).danger(),
            )
            .content(div().child(message.clone()))
            .on_confirm(move |_, _, cx| {
                app.update(cx, |app, cx| {
                    app.delete_terminal_macro(document.clone(), cx)
                })
                .is_ok()
            })
            .on_cancel(|_, _, _| true)
            .into_dialog()
        });
    }
}
