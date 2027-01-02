use nyaterm_core::quick_command_script::QuickCommandTextMode;
use nyaterm_i18n::t;
use nyaterm_ui::icons::QUICK_COMMAND_ICON_OPTIONS;
use nyaterm_ui::visual::radius;

use gpui::{App, Context, IntoElement, KeyDownEvent, Window, div, prelude::*, px, rgb, svg};
use nyaterm_core::truncate_preview;
use nyaterm_ui::{NyaButton, NyaPopover, NyaScrollable};

mod fields;
mod interaction;
pub(in crate::features) mod state;
use crate::features::{
    commands::QUICK_COMMAND_COLOR_OPTIONS,
    local_form::{AppearanceChanged, FormAppearance, FormPanel, LocalForm},
    text_inputs::TextInputSetup,
};
use crate::models::QuickCommandEditorField;
use fields::{
    QuickCommandEditorFieldSpec, quick_command_editor_field, quick_command_editor_script_field,
};

use gpui::{EventEmitter, FocusHandle, Render};
use state::{QuickCommandCategoryChoice, QuickEditorState};

pub(in crate::features) enum QuickEditorRequest {
    Close,
    ValidateShortcut(String),
    Save {
        generation: u64,
        command: Box<nyaterm_core::QuickCommand>,
        category_draft: String,
    },
}

pub(in crate::features) struct QuickCommandEditorPanel {
    pub(in crate::features) state: QuickEditorState,
    pub(in crate::features) form: LocalForm,
    pub(in crate::features) appearance: FormAppearance,
    pub(in crate::features) inline_colors: (gpui::Rgba, gpui::Rgba),
    pub(in crate::features) native: bool,
    #[cfg(test)]
    pub(in crate::features) renders: usize,
}

impl EventEmitter<QuickEditorRequest> for QuickCommandEditorPanel {}
impl EventEmitter<AppearanceChanged> for QuickCommandEditorPanel {}

impl FormPanel for QuickCommandEditorPanel {
    fn appearance(&self) -> &FormAppearance {
        &self.appearance
    }
    fn title(&self) -> String {
        self.editor_title().into_owned()
    }
    fn initial_focus(&self) -> Option<FocusHandle> {
        Some(self.state.quick_editor_focus().clone())
    }
}

impl QuickCommandEditorPanel {
    fn editor_title(&self) -> std::borrow::Cow<'static, str> {
        if self.state.draft.original.is_some() {
            t!("quickCommands.editCommand")
        } else {
            t!("quickCommands.addCommand")
        }
    }
    pub(in crate::features) fn close(&mut self, cx: &mut Context<Self>) {
        cx.emit(QuickEditorRequest::Close);
    }
}

impl Render for QuickCommandEditorPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.renders += 1;
        }
        let viewport_width = f32::from(window.viewport_size().width);
        let native_window = self.native;
        let palette = self.appearance.palette;
        let title = self.editor_title();
        let editor = &self.state.draft;
        let mut fields = fields::EditorFields {
            form: &mut self.form,
            appearance: &self.appearance,
        };

        let uncategorized_label = t!("quickCommands.uncategorized");
        let category_search_label = t!("quickCommands.searchOrCreateCategory");
        let description_label = t!("quickCommands.description");
        let description_placeholder = t!("quickCommands.descriptionPlaceholder");
        let label_name = t!("quickCommands.labelName");
        let label_placeholder = t!("quickCommands.labelPlaceholder");
        let execute_label = t!("quickCommands.executeImmediately");
        let append_label = t!("quickCommands.appendOnly");
        let command_script_label = t!("quickCommands.commandScript");
        let command_placeholder = editor.command_placeholder();
        let mut syntax_help = match editor.text_mode {
            QuickCommandTextMode::Script => t!("quickCommands.syntaxHelp"),
            QuickCommandTextMode::Plain | QuickCommandTextMode::Literal => {
                command_placeholder.clone()
            }
        };
        if editor.execution_mode == "segmented" {
            syntax_help.to_mut().push_str("\n\n");
            syntax_help
                .to_mut()
                .push_str(&t!("quickCommands.segmentedLegacyHint"));
        }
        let wide_fields = viewport_width >= 768.;
        // A field-scoped error shows beside its caption, as Tauri's does; only a
        // general error gets the box at the top of the dialog.
        let field_error = |field: QuickCommandEditorField| {
            editor
                .error
                .clone()
                .filter(|_| editor.error_field == Some(field))
        };
        let label_error = field_error(QuickCommandEditorField::Label);
        let command_error = field_error(QuickCommandEditorField::Command);
        let general_error = editor
            .error
            .clone()
            .filter(|_| editor.error_field.is_none());
        let segmented_interval_error = field_error(QuickCommandEditorField::SegmentedInterval);
        let execution_mode_select = fields.select(
            "quick-command-editor-execution-mode",
            vec![
                nyaterm_ui::NyaSelectOption::new("execute", execute_label),
                nyaterm_ui::NyaSelectOption::new("append", append_label),
                nyaterm_ui::NyaSelectOption::new("segmented", t!("quickCommands.segmentedSend")),
            ],
            editor.execution_mode.clone(),
            Self::set_quick_command_editor_execution_mode,
            cx,
        );
        let segmented_mode_select = fields.select(
            "quick-command-editor-segmented-mode",
            vec![
                nyaterm_ui::NyaSelectOption::new("line", t!("serialSend.lineByLine")),
                nyaterm_ui::NyaSelectOption::new(
                    "character",
                    t!("serialSend.characterByCharacter"),
                ),
            ],
            match editor.segmented_send_mode {
                nyaterm_core::QuickCommandSegmentedSendMode::Line => "line",
                nyaterm_core::QuickCommandSegmentedSendMode::Character => "character",
            }
            .to_string(),
            |panel, value, cx| {
                panel.set_quick_command_editor_segmented_mode(
                    if value == "character" {
                        nyaterm_core::QuickCommandSegmentedSendMode::Character
                    } else {
                        nyaterm_core::QuickCommandSegmentedSendMode::Line
                    },
                    cx,
                )
            },
            cx,
        );
        let segmented_interval_input = fields
            .input(
                QuickCommandEditorField::SegmentedInterval,
                &editor.segmented_send_interval_input,
                TextInputSetup::default(),
                cx,
            )
            .trailing(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .child(t!("serialSend.seconds")),
            );
        let label_input = quick_command_editor_field(
            &mut fields,
            QuickCommandEditorFieldSpec {
                field: QuickCommandEditorField::Label,
                label: label_name,
                placeholder: label_placeholder,
                value: &editor.label,
                error: label_error,
            },
            cx,
        );
        let description_input = quick_command_editor_field(
            &mut fields,
            QuickCommandEditorFieldSpec {
                field: QuickCommandEditorField::Description,
                label: description_label,
                placeholder: description_placeholder,
                value: &editor.description,
                error: None,
            },
            cx,
        );
        let shortcut_input = div()
            .flex()
            .flex_col()
            .gap_1()
            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
            .text_color(rgb(palette.text_muted))
            .child(t!("settings.keybindings"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .debug_selector(|| "quick-command-shortcut-record".into())
                            .child(QuickShortcutRecorder {
                                focus: self.state.quick_shortcut_recorder().clone(),
                                shortcut: editor.shortcut.clone(),
                            }),
                    )
                    .when(!editor.shortcut.is_empty(), |row| {
                        row.child(
                            div()
                                .debug_selector(|| "quick-command-shortcut-clear".into())
                                .child(
                                    NyaButton::new(
                                        "quick-command-shortcut-clear",
                                        t!("common.remove"),
                                    )
                                    .height(px(32.))
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.state.apply_quick_editor_input(
                                                QuickCommandEditorField::Shortcut,
                                                String::new(),
                                            );
                                            cx.notify();
                                        },
                                    )),
                                ),
                        )
                    }),
            )
            .when_some(
                field_error(QuickCommandEditorField::Shortcut),
                |field, error| field.child(div().text_color(rgb(palette.danger)).child(error)),
            );
        let command_input = quick_command_editor_script_field(
            &mut fields,
            QuickCommandEditorFieldSpec {
                field: QuickCommandEditorField::Command,
                label: command_script_label,
                placeholder: command_placeholder,
                value: &editor.command,
                error: command_error,
            },
            editor.text_mode,
            syntax_help.into(),
            cx,
        );
        let category_search_draft = self.state.quick_editor_category_search_draft();
        let category_app = cx.entity();
        let category_search_input = fields
            .input(
                QuickCommandEditorField::Category,
                category_search_draft,
                TextInputSetup::placeholder(category_search_label),
                cx,
            )
            .on_plain_enter(move |window, cx| {
                category_app.update(cx, |this, cx| {
                    let index = this.state.quick_editor_category_highlight();
                    this.commit_quick_command_editor_category_choice(index, window, cx);
                });
            })
            .on_vertical_navigation(cx.listener(|this, down, _, cx| {
                if this.state.move_quick_editor_category_highlight(*down) {
                    cx.notify();
                }
            }));
        let category_label = editor
            .category_id
            .as_deref()
            .and_then(|id| {
                self.state
                    .categories
                    .iter()
                    .find(|category| category.id == id)
            })
            .map(|category| category.name.clone())
            .unwrap_or_else(|| uncategorized_label.to_string());
        let category_display = if editor.category_draft.trim().is_empty() {
            category_label
        } else {
            t!(
                "quickCommands.createCategory",
                name = editor.category_draft.trim()
            )
            .to_string()
        };
        let mut color_swatches = div().flex().items_center().gap_2().flex_wrap();
        for option in QUICK_COMMAND_COLOR_OPTIONS {
            let selected = editor.color_tag.as_deref() == option && editor.icon_tag.is_none();
            color_swatches = color_swatches.child(quick_command_color_swatch(
                palette,
                option,
                selected,
                cx.listener(move |this, _, _, cx| {
                    this.set_quick_command_editor_color(option, cx);
                }),
            ));
        }
        let icon_picker_open = self.state.quick_editor_icon_picker_is_open();
        let mut icon_grid = div().grid().grid_cols(6).gap_1();
        if icon_picker_open {
            for option in QUICK_COMMAND_ICON_OPTIONS.iter().copied().flatten() {
                let selected = editor.icon_tag.as_deref() == Some(option);
                icon_grid = icon_grid.child(quick_command_icon_option(
                    palette,
                    option,
                    editor.color_tag.as_deref(),
                    selected,
                    cx.listener(move |this, _, _, cx| {
                        this.set_quick_command_editor_icon(Some(option), cx);
                    }),
                ));
            }
        }
        let category_picker_open = self.state.quick_editor_category_picker_is_open();
        let category_scroll = self.state.quick_editor_category_scroll().clone();
        let mut category_choices = div()
            .id("quick-command-editor-category-list")
            .debug_selector(|| "quick-command-editor-category-list".to_string())
            .w_full()
            .max_h(px(258.))
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&category_scroll);
        if category_picker_open {
            let highlighted = self.state.quick_editor_category_highlight();
            for (index, choice) in self
                .state
                .quick_editor_category_choices()
                .into_iter()
                .enumerate()
            {
                let (id, label, selected, create) = match choice {
                    QuickCommandCategoryChoice::Uncategorized => (
                        "quick-command-editor-category-none".to_string(),
                        uncategorized_label.to_string(),
                        editor.category_id.is_none() && editor.category_draft.trim().is_empty(),
                        false,
                    ),
                    QuickCommandCategoryChoice::Existing { id, name } => (
                        format!("quick-command-editor-category-{id}"),
                        name,
                        editor.category_draft.trim().is_empty()
                            && editor.category_id.as_deref() == Some(id.as_str()),
                        false,
                    ),
                    QuickCommandCategoryChoice::Create(name) => (
                        "quick-command-editor-category-create".to_string(),
                        t!("quickCommands.createCategory", name = name).to_string(),
                        false,
                        true,
                    ),
                };
                category_choices = category_choices.child(
                    quick_command_category_choice(
                        palette,
                        id,
                        label,
                        selected,
                        index == highlighted,
                        create,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.commit_quick_command_editor_category_choice(index, window, cx);
                    }))
                    .on_hover(cx.listener(move |this, hovered, _, cx| {
                        if *hovered {
                            this.highlight_quick_command_editor_category(index, cx);
                        }
                    })),
                );
            }
        }
        let category_list = div()
            .w_full()
            .relative()
            .child(category_choices)
            .vertical_scrollbar(&category_scroll);
        let category_picker_trigger = div()
            .id("quick-command-editor-category-trigger")
            .debug_selector(|| "quick-command-editor-category-trigger".to_string())
            .track_focus(self.state.quick_editor_category_trigger_focus())
            .min_h(gpui::rems(2.25))
            .w_full()
            .px_3()
            .rounded(radius::SMALL)
            .border_1()
            .border_color(if category_picker_open {
                rgb(palette.focus_ring)
            } else {
                rgb(palette.border)
            })
            .bg(rgb(palette.input_surface()))
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .hover(|style| style.border_color(rgb(palette.link)))
            .child(
                div()
                    .min_w_0()
                    .text_sm()
                    .text_color(
                        if editor.category_id.is_some() || !editor.category_draft.trim().is_empty()
                        {
                            rgb(palette.text)
                        } else {
                            rgb(palette.text_muted)
                        },
                    )
                    .child(truncate_preview(&category_display, 48)),
            )
            .child(
                svg()
                    .size(px(14.))
                    .text_color(rgb(palette.text_muted))
                    .path("icons/chevron-down.svg"),
            );
        let category_picker_content = div()
            .w(px((viewport_width - 38.).clamp(320., 560.)))
            .rounded(radius::CONTROL)
            .border_1()
            .border_color(rgb(palette.border))
            .bg(if native_window {
                rgb(palette.surface)
            } else {
                self.inline_colors.1
            })
            .shadow_lg()
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.handle_quick_command_category_picker_key_down(event, window, cx);
            }))
            .child(div().p_1().child(category_search_input))
            .child(category_list);
        let category_picker = NyaPopover::new(
            "quick-command-editor-category-popover",
            category_picker_trigger,
            category_picker_content,
        )
        .appearance(false)
        .open(category_picker_open)
        .on_open_change(cx.listener(|this, open, window, cx| {
            this.set_quick_command_editor_category_picker_open(*open, cx);
            if *open {
                if let Some(input) = this.form.field("quick-command.editor.category") {
                    window.focus(&input.read(cx).focus_handle(), cx);
                }
            } else {
                window.focus(this.state.quick_editor_category_trigger_focus(), cx);
            }
        }));

        let icon_picker_trigger = div()
            .id("quick-command-editor-icon-trigger")
            .size(px(24.))
            .rounded_full()
            .border_2()
            .border_dashed()
            .border_color(if icon_picker_open {
                rgb(palette.focus_ring)
            } else {
                rgb(palette.text_muted)
            })
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_center()
            .hover(|style| style.border_color(rgb(palette.link)))
            .child(
                svg()
                    .size(px(12.))
                    .text_color(rgb(palette.text_muted))
                    .path("icons/plus.svg"),
            );
        let icon_picker_content = div()
            .w(px(192.))
            .max_h(px(220.))
            .p_2()
            .rounded(radius::CONTROL)
            .border_1()
            .border_color(rgb(palette.border))
            .bg(if native_window {
                rgb(palette.surface)
            } else {
                self.inline_colors.1
            })
            .shadow_lg()
            .child(icon_grid);
        let icon_picker = NyaPopover::new(
            "quick-command-editor-icon-popover",
            icon_picker_trigger,
            icon_picker_content,
        )
        .appearance(false)
        .open(icon_picker_open)
        .on_open_change(cx.listener(|this, open, _, cx| {
            this.set_quick_command_editor_icon_picker_open(*open, cx);
        }));
        let can_save = !editor.label.trim().is_empty()
            && !editor.command.trim().is_empty()
            && !self.state.quick_editor_save_in_flight();
        let dialog_bg = if native_window {
            rgb(palette.bg)
        } else {
            self.inline_colors.0
        };

        nyaterm_commands_gpui::editor::editor_surface(
            nyaterm_commands_gpui::editor::QuickCommandEditorProps {
                focus: self.state.quick_editor_focus().clone(),
                icon_tag: editor.icon_tag.clone(),
                color_tag: editor.color_tag.clone(),
                pinned: editor.pinned,
                execution_mode: editor.execution_mode.clone(),
                palette,
                native_window,
                title,
                general_error,
                segmented_interval_error,
                wide_fields,
                dialog_bg,
                can_save,
                label_input: label_input.into_any_element(),
                category_picker: category_picker.into_any_element(),
                description_input: description_input.into_any_element(),
                shortcut_input: shortcut_input.into_any_element(),
                color_swatches: color_swatches.into_any_element(),
                icon_picker: icon_picker.into_any_element(),
                execution_mode_select: execution_mode_select.into_any_element(),
                segmented_mode_select: segmented_mode_select.into_any_element(),
                segmented_interval_input: segmented_interval_input.into_any_element(),
                command_input: command_input.into_any_element(),
            },
            cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if this.handle_quick_command_editor_key_down(event, cx) {
                    cx.stop_propagation();
                }
            }),
            cx.listener(|this, _, _, cx| this.toggle_quick_command_editor_pinned(cx)),
            cx.listener(|this, _, _, cx| this.close(cx)),
            cx.listener(|this, _, _, cx| this.save_quick_command_editor(cx)),
        )
    }
}
use nyaterm_commands_gpui::editor::{
    quick_command_category_choice, quick_command_color_swatch, quick_command_icon_option,
};
#[derive(IntoElement)]
struct QuickShortcutRecorder {
    focus: gpui::FocusHandle,
    shortcut: String,
}

impl gpui::RenderOnce for QuickShortcutRecorder {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let recording = self.focus.is_focused(window);
        let label = if recording {
            t!("settings.keybindingsAddPrompt").into_owned()
        } else if self.shortcut.is_empty() {
            t!("settings.keybindingsAdd").into_owned()
        } else {
            format!(
                "{}  +",
                crate::shortcuts::format_hotkey_for_display(&self.shortcut)
            )
        };
        div().track_focus(&self.focus).child(
            NyaButton::new("quick-command-shortcut", label)
                .full_width()
                .label_left()
                .height(px(32.))
                .selected(recording)
                .tooltip(t!("settings.keybindingsAddPrompt"))
                .on_click(move |_, window, cx| window.focus(&self.focus, cx)),
        )
    }
}

#[cfg(test)]
mod category_picker_tests;
#[cfg(test)]
mod state_tests;
