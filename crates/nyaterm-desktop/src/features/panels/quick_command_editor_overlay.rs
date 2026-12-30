use nyaterm_i18n::t;
use nyaterm_ui::icons::QUICK_COMMAND_ICON_OPTIONS;

use gpui::{
    AnyElement, App, ClickEvent, Context, FontWeight, IntoElement, KeyDownEvent, Rgba,
    SharedString, Window, div, prelude::*, px, rgb, rgba, svg,
};
use nyaterm_core::truncate_preview;
use nyaterm_ui::{NyaButton, NyaButtonVariant, NyaPopover, NyaScrollable, NyaSwitch};

use super::{
    QuickCommandEditorFieldSpec, quick_command_color, quick_command_editor_field,
    quick_command_editor_script_field, quick_command_icon_mark,
};
use crate::features::{
    NyaTermApp, commands::QUICK_COMMAND_COLOR_OPTIONS, commands::state::QuickCommandCategoryChoice,
    text_inputs::TextInputSetup,
};
use crate::models::{QuickCommandEditorField, QuickCommandEditorState};

impl NyaTermApp {
    pub(in crate::features) fn quick_command_editor_overlay(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.quick_command_editor_surface(self.shell.viewport_size().0, false, cx)
    }

    pub(in crate::features) fn quick_command_editor_window_view(
        &mut self,
        viewport_width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.quick_command_editor_surface(viewport_width, true, cx)
    }

    fn quick_command_editor_surface(
        &mut self,
        viewport_width: f32,
        native_window: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let editor = self
            .commands
            .quick_editor_snapshot()
            .unwrap_or_else(QuickCommandEditorState::blank);
        let title = self.quick_command_editor_title();
        let uncategorized_label = t!("quickCommands.uncategorized");
        let category_label_text = t!("quickCommands.category");
        let category_search_label = t!("quickCommands.searchOrCreateCategory");
        let description_label = t!("quickCommands.description");
        let description_placeholder = t!("quickCommands.descriptionPlaceholder");
        let label_name = t!("quickCommands.labelName");
        let label_placeholder = t!("quickCommands.labelPlaceholder");
        let color_tag_label = t!("quickCommands.colorTag");
        let pin_label = t!("quickCommands.pin");
        let execution_mode_label = t!("quickCommands.executionMode");
        let execute_label = t!("quickCommands.executeImmediately");
        let append_label = t!("quickCommands.appendOnly");
        let execute_hint = t!("quickCommands.executeHint");
        let append_hint = t!("quickCommands.appendHint");
        let command_script_label = t!("quickCommands.commandScript");
        let command_placeholder = if editor.raw_send {
            t!("quickCommands.rawCommandPlaceholder")
        } else if editor.execution_mode == "segmented" {
            t!("quickCommands.segmentedCommandPlaceholder")
        } else {
            t!("quickCommands.commandPlaceholder")
        };
        let cancel_label = t!("common.cancel");
        let save_label = t!("common.save");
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
        let execution_mode_select = self.form_select_control(
            "quick-command-editor-execution-mode",
            vec![
                nyaterm_ui::NyaSelectOption::new("execute", execute_label),
                nyaterm_ui::NyaSelectOption::new("append", append_label),
                nyaterm_ui::NyaSelectOption::new("segmented", t!("quickCommands.segmentedSend")),
            ],
            Some(editor.execution_mode.clone()),
            false,
            cx,
        );
        let segmented_mode_select = self.form_select_control(
            "quick-command-editor-segmented-mode",
            vec![
                nyaterm_ui::NyaSelectOption::new("line", t!("serialSend.lineByLine")),
                nyaterm_ui::NyaSelectOption::new(
                    "character",
                    t!("serialSend.characterByCharacter"),
                ),
            ],
            Some(
                match editor.segmented_send_mode {
                    nyaterm_core::QuickCommandSegmentedSendMode::Line => "line",
                    nyaterm_core::QuickCommandSegmentedSendMode::Character => "character",
                }
                .to_string(),
            ),
            false,
            cx,
        );
        let segmented_interval_input = self
            .text_input_box(
                "quick-command.editor.segmented-interval",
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
        // Built before the card, which reads `self` all the way down: creating
        // an input needs it mutably.
        let label_input = quick_command_editor_field(
            self,
            QuickCommandEditorFieldSpec {
                field: QuickCommandEditorField::Label,
                label: label_name,
                placeholder: label_placeholder,
                value: editor.label.clone(),
                error: label_error,
            },
            cx,
        );
        let description_input = quick_command_editor_field(
            self,
            QuickCommandEditorFieldSpec {
                field: QuickCommandEditorField::Description,
                label: description_label,
                placeholder: description_placeholder,
                value: editor.description.clone(),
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
                                focus: self.commands.quick_shortcut_recorder().clone(),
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
                                            this.apply_quick_command_editor_input(
                                                "shortcut",
                                                String::new(),
                                                cx,
                                            );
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
            self,
            QuickCommandEditorFieldSpec {
                field: QuickCommandEditorField::Command,
                label: command_script_label,
                placeholder: command_placeholder,
                value: editor.command.clone(),
                error: command_error,
            },
            editor.raw_send,
            if editor.raw_send {
                (editor.execution_mode == "segmented")
                    .then(|| t!("quickCommands.segmentedLegacyHint").into())
            } else if editor.execution_mode == "segmented" {
                Some(
                    format!(
                        "{}\n\n{}",
                        t!("quickCommands.syntaxHelp"),
                        t!("quickCommands.segmentedLegacyHint")
                    )
                    .into(),
                )
            } else {
                Some(t!("quickCommands.syntaxHelp").into())
            },
            cx,
        );
        let category_search_draft = self
            .commands
            .quick_editor_category_search_draft()
            .to_string();
        let category_app = cx.entity();
        let category_search_input = self
            .text_input_box(
                "quick-command.editor.category",
                &category_search_draft,
                TextInputSetup::placeholder(category_search_label),
                cx,
            )
            .on_plain_enter(move |window, cx| {
                category_app.update(cx, |this, cx| {
                    let index = this.commands.quick_editor_category_highlight();
                    this.commit_quick_command_editor_category_choice(index, window, cx);
                });
            })
            .on_vertical_navigation(cx.listener(|this, down, _, cx| {
                if this.commands.move_quick_editor_category_highlight(*down) {
                    cx.notify();
                }
            }));
        let category_label = editor
            .category_id
            .as_deref()
            .and_then(|id| {
                self.commands
                    .quick_command_categories()
                    .iter()
                    .find(|category| category.id == id)
            })
            .map(|category| category.name.clone())
            .unwrap_or_else(|| uncategorized_label.to_string());
        let category_display = if editor.category_draft.trim().is_empty() {
            category_label.clone()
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
        let icon_options = QUICK_COMMAND_ICON_OPTIONS
            .iter()
            .copied()
            .flatten()
            .collect::<Vec<_>>();
        let mut icon_grid = div().grid().grid_cols(6).gap_1();
        for option in icon_options {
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
        let category_scroll = self.commands.quick_editor_category_scroll().clone();
        let highlighted = self.commands.quick_editor_category_highlight();
        let mut category_choices = div()
            .id("quick-command-editor-category-list")
            .debug_selector(|| "quick-command-editor-category-list".to_string())
            .w_full()
            .max_h(px(258.))
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&category_scroll);
        for (index, choice) in self
            .commands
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
        let category_list = div()
            .w_full()
            .relative()
            .child(category_choices)
            .vertical_scrollbar(&category_scroll);
        let category_picker_open = self.commands.quick_editor_category_picker_is_open();
        let category_picker_trigger = div()
            .id("quick-command-editor-category-trigger")
            .debug_selector(|| "quick-command-editor-category-trigger".to_string())
            .track_focus(self.commands.quick_editor_category_trigger_focus())
            .min_h(gpui::rems(2.25))
            .w_full()
            .px_3()
            .rounded_sm()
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
            .rounded_md()
            .border_1()
            .border_color(rgb(palette.border))
            .bg(if native_window {
                rgb(palette.surface)
            } else {
                self.shell_surface_color(palette.surface)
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
                this.focus_text_input_if_present("quick-command.editor.category", window, cx);
            } else {
                window.focus(this.commands.quick_editor_category_trigger_focus(), cx);
            }
        }));

        let icon_picker_open = self.commands.quick_editor_icon_picker_is_open();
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
            .rounded_md()
            .border_1()
            .border_color(rgb(palette.border))
            .bg(if native_window {
                rgb(palette.surface)
            } else {
                self.shell_surface_color(palette.surface)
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
            && !self.commands.quick_editor_save_in_flight();
        let dialog_bg = if native_window {
            rgb(palette.bg)
        } else {
            self.shell_surface_color(palette.bg)
        };

        div()
            .id(SharedString::from("quick-command-editor-overlay"))
            .when(!native_window, |this| {
                this.absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .bg(rgba(0x00000080))
                    .p_4()
            })
            .when(native_window, |this| this.size_full().bg(rgb(palette.bg)))
            .flex()
            .flex_col()
            .items_center()
            .when(!native_window, |this| this.justify_center())
            .when(native_window, |this| this.justify_start())
            .overflow_hidden()
            .track_focus(self.commands.quick_editor_focus())
            // No blanket focus grab: it kept the surface "focused" for the old
            // label-div fields, and would now steal focus back from whichever
            // box the pointer just landed on, since click follows mouse-down.
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if this.handle_quick_command_editor_key_down(event, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .id(SharedString::from("quick-command-editor-dialog"))
                    .w_full()
                    .when(native_window, |this| this.size_full())
                    .when(!native_window, |this| this.max_w(px(560.)).max_h(px(640.)))
                    .when(!native_window, |this| {
                        this.rounded_md()
                            .border_1()
                            .border_color(rgb(palette.border))
                            .shadow_lg()
                    })
                    .bg(dialog_bg)
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .when(!native_window, |this| {
                        this.child(
                            div().flex().items_center().gap_3().px_4().pt_4().child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(palette.text))
                                    .child(title),
                            ),
                        )
                    })
                    .child(
                        div()
                            .id("quick-command-editor-body")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scrollbar()
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .when_some(general_error, |this, error| {
                                this.child(
                                    div()
                                        .rounded_sm()
                                        .border_1()
                                        .border_color(rgb(palette.danger))
                                        .bg(rgb(0x1f0b0b))
                                        .p_2()
                                        .text_xs()
                                        .text_color(rgb(palette.danger))
                                        .child(error),
                                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .when(wide_fields, |this| this.flex_row())
                                    .when(!wide_fields, |this| this.flex_col())
                                    .gap_3()
                                    .child(div().min_w_0().flex_1().child(label_input))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .child(
                                                div()
                                                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                                    .text_color(rgb(palette.text_muted))
                                                    .child(category_label_text),
                                            )
                                            .child(div().mt_1().child(category_picker)),
                                    ),
                            )
                            .child(description_input)
                            .child(shortcut_input)
                            .child(
                                div()
                                    .rounded_sm()
                                    .border_1()
                                    .border_color(rgb(palette.border))
                                    .bg(rgb(palette.input))
                                    .p_2()
                                    .flex()
                                    .items_start()
                                    .gap_4()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .child(
                                                div().flex().items_center().gap_2().child(
                                                    div()
                                                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                                        .text_color(rgb(palette.text_muted))
                                                        .child(color_tag_label),
                                                ),
                                            )
                                            .child(
                                                div()
                                                    .mt_2()
                                                    .flex()
                                                    .items_center()
                                                    .gap_2()
                                                    .child(color_swatches)
                                                    .when(editor.icon_tag.is_some(), |this| {
                                                        this.child(
                                                            div()
                                                                .size(px(24.))
                                                                .rounded_full()
                                                                .border_2()
                                                                .border_color(rgb(palette.text))
                                                                .bg(rgb(palette.input))
                                                                .flex()
                                                                .items_center()
                                                                .justify_center()
                                                                .child(quick_command_icon_mark(
                                                                    palette,
                                                                    editor.icon_tag.as_deref(),
                                                                    editor.color_tag.as_deref(),
                                                                    16.,
                                                                )),
                                                        )
                                                    })
                                                    .child(icon_picker),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .pl_4()
                                            .border_l_1()
                                            .border_color(rgb(palette.border))
                                            .flex()
                                            .flex_col()
                                            .items_end()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                                    .text_color(rgb(palette.text_muted))
                                                    .child(pin_label),
                                            )
                                            .child(
                                                NyaSwitch::new("quick-command-editor-pinned")
                                                    .checked(editor.pinned)
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.toggle_quick_command_editor_pinned(cx);
                                                    })),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .child(
                                        div()
                                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                            .text_color(rgb(palette.text_muted))
                                            .child(execution_mode_label),
                                    )
                                    .child(div().mt_2().child(execution_mode_select))
                                    .when(editor.execution_mode == "segmented", |this| {
                                        this.child(
                                            div()
                                                .mt_3()
                                                .flex()
                                                .items_start()
                                                .gap_3()
                                                .child(
                                                    div()
                                                        .min_w_0()
                                                        .flex_1()
                                                        .child(
                                                            div()
                                                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                                                .text_color(rgb(palette.text_muted))
                                                                .child(t!("serialSend.sendMode")),
                                                        )
                                                        .child(
                                                            div()
                                                                .mt_1()
                                                                .debug_selector(|| {
                                                                    "quick-command-editor-segmented-mode".into()
                                                                })
                                                                .child(segmented_mode_select),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .min_w_0()
                                                        .flex_1()
                                                        .child(
                                                            div()
                                                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                                                .text_color(rgb(palette.text_muted))
                                                                .child(t!("serialSend.interval")),
                                                        )
                                                        .child(
                                                            div()
                                                                .mt_1()
                                                                .debug_selector(|| {
                                                                    "quick-command.editor.segmented-interval".into()
                                                                })
                                                                .child(segmented_interval_input),
                                                        )
                                                        .when_some(
                                                            segmented_interval_error,
                                                            |this, error| {
                                                                this.child(
                                                                    div()
                                                                        .mt_1()
                                                                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                                                        .text_color(rgb(
                                                                            palette.danger,
                                                                        ))
                                                                        .child(error),
                                                                )
                                                            },
                                                        ),
                                                ),
                                        )
                                    })
                                    .child(
                                        div()
                                            .mt_1()
                                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                            .text_color(rgb(palette.text_muted))
                                            .child(if editor.execution_mode == "segmented" {
                                                t!("quickCommands.segmentedSendHint")
                                            } else if editor.execution_mode == "append" {
                                                append_hint
                                            } else {
                                                execute_hint
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .min_h(px(196.))
                                    .flex()
                                    .flex_col()
                                    .child(command_input),
                            ),
                    )
                    .child(
                        div()
                            .h(px(64.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap_3()
                            .px_4()
                            .py_3()
                            .border_t_1()
                            .border_color(rgb(palette.border))
                            .bg(rgb(palette.section_header))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .child(
                                        div().w(px(70.)).child(
                                            NyaButton::new(
                                                "quick-command-editor-cancel",
                                                cancel_label,
                                            )
                                            .variant(NyaButtonVariant::Secondary)
                                            .full_width()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.close_quick_command_editor(cx);
                                            })),
                                        ),
                                    )
                                    .child(
                                        div().w(px(70.)).child(
                                            NyaButton::new(
                                                "quick-command-editor-save",
                                                save_label,
                                            )
                                            .variant(NyaButtonVariant::Primary)
                                            .full_width()
                                            .disabled(!can_save)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.save_quick_command_editor(cx);
                                            })),
                                        ),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }
}

/// Fill for a category choice row. Selected rows use a wash built from the theme
/// primary color so they stay legible on both light and dark surfaces; hovering
/// deepens that wash instead of replacing it with the neutral hover color.
fn quick_command_category_choice_fill(
    palette: crate::theme::ThemePalette,
    selected: bool,
    hovered: bool,
) -> Rgba {
    if selected {
        rgba((palette.primary << 8) | if hovered { 0x29 } else { 0x1f })
    } else if hovered {
        rgb(palette.hover)
    } else {
        rgb(palette.surface)
    }
}

fn quick_command_category_choice(
    palette: crate::theme::ThemePalette,
    id: String,
    label: String,
    selected: bool,
    highlighted: bool,
    create: bool,
) -> gpui::Stateful<gpui::Div> {
    let selector = id.clone();
    div()
        .id(SharedString::from(id))
        .debug_selector(move || selector.clone())
        .min_h(gpui::rems(2.25))
        .flex_none()
        .w_full()
        .px_3()
        .bg(quick_command_category_choice_fill(
            palette,
            selected,
            highlighted,
        ))
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
        .text_color(if selected || create {
            rgb(palette.link)
        } else {
            rgb(palette.text)
        })
        .hover(move |style| style.bg(quick_command_category_choice_fill(palette, selected, true)))
        .child(div().min_w_0().text_ellipsis().child(label))
        .when(highlighted, |this| {
            this.child(
                div()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child("Enter ↵"),
            )
        })
        .when(selected, |this| {
            this.child(
                svg()
                    .size(px(14.))
                    .text_color(rgb(palette.link))
                    .path("icons/check.svg"),
            )
        })
}

fn quick_command_color_swatch(
    palette: crate::theme::ThemePalette,
    color_tag: Option<&'static str>,
    selected: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let id = format!(
        "quick-command-color-swatch-{}",
        color_tag.unwrap_or("default")
    );
    div()
        .id(SharedString::from(id))
        .size(px(24.))
        .flex_none()
        .rounded_full()
        .border_2()
        .border_color(if selected {
            rgba((palette.text << 8) | 0xff)
        } else {
            rgba(0x00000000)
        })
        .bg(quick_command_color(palette, color_tag))
        .cursor_pointer()
        .on_click(on_click)
        .hover(|style| style.border_color(rgb(palette.link)))
}

fn quick_command_icon_option(
    palette: crate::theme::ThemePalette,
    icon_tag: &'static str,
    color_tag: Option<&str>,
    selected: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(SharedString::from(format!(
            "quick-command-icon-option-{icon_tag}"
        )))
        .size(px(24.))
        .rounded_sm()
        .border_1()
        .border_color(if selected {
            rgb(palette.text)
        } else {
            rgb(palette.border)
        })
        .bg(if selected {
            rgb(palette.hover)
        } else {
            rgb(palette.input)
        })
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_center()
        .on_click(on_click)
        .hover(|style| style.border_color(rgb(palette.link)))
        .child(quick_command_icon_mark(
            palette,
            Some(icon_tag),
            color_tag,
            16.,
        ))
}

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
mod tests {
    use gpui::{rgb, rgba};

    use super::quick_command_category_choice_fill;
    use crate::theme::theme_palette;

    #[test]
    fn category_choice_fill_uses_theme_tokens_for_each_state() {
        for id in ["github-dark", "github-light"] {
            let palette = theme_palette(id);
            assert_eq!(
                quick_command_category_choice_fill(palette, true, false),
                rgba((palette.primary << 8) | 0x1f),
                "{id}: selected fill should be the theme primary wash",
            );
            assert_eq!(
                quick_command_category_choice_fill(palette, true, true),
                rgba((palette.primary << 8) | 0x29),
                "{id}: selected hover should deepen the primary wash",
            );
            assert_eq!(
                quick_command_category_choice_fill(palette, false, false),
                rgb(palette.surface),
                "{id}: idle fill should be the theme surface",
            );
            assert_eq!(
                quick_command_category_choice_fill(palette, false, true),
                rgb(palette.hover),
                "{id}: hover fill should be the theme hover token",
            );
        }
        // Light and dark appearances must resolve different selected fills.
        assert_ne!(
            quick_command_category_choice_fill(theme_palette("github-dark"), true, false),
            quick_command_category_choice_fill(theme_palette("github-light"), true, false),
        );
    }
}

#[cfg(test)]
mod category_picker_tests;
