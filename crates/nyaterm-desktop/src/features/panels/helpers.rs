use std::borrow::Cow;

use gpui::{Context, IntoElement, SharedString, div, prelude::*, px, rgb, svg};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaSwitch, NyaTooltip};

use crate::features::{NyaTermApp, text_inputs::TextInputSetup};
use crate::models::QuickCommandEditorField;

pub(in crate::features::panels) use nyaterm_commands_gpui::components::{
    QuickCommandCategoryOption, quick_command_category_options,
};
pub(in crate::features::panels) use nyaterm_core::quick_command_list::filtered_quick_commands;
/// One field of the quick command editor.
pub(in crate::features::panels) struct QuickCommandEditorFieldSpec {
    pub field: QuickCommandEditorField,
    pub label: Cow<'static, str>,
    pub placeholder: Cow<'static, str>,
    pub value: String,
    /// Shown beside the caption, as Tauri shows `errors.label` / `errors.command`.
    pub error: Option<String>,
}

/// A captioned box hosting one of the quick command editor's inputs.
pub(in crate::features::panels) fn quick_command_editor_field(
    app: &mut NyaTermApp,
    spec: QuickCommandEditorFieldSpec,
    cx: &mut Context<NyaTermApp>,
) -> gpui::AnyElement {
    quick_command_editor_input(app, spec, false, None, cx)
}

/// The script box, which is the one that takes newlines.
pub(in crate::features::panels) fn quick_command_editor_script_field(
    app: &mut NyaTermApp,
    spec: QuickCommandEditorFieldSpec,
    raw_send: bool,
    syntax_help: Option<SharedString>,
    cx: &mut Context<NyaTermApp>,
) -> gpui::AnyElement {
    let toggle = div()
        .debug_selector(|| "quick-command-editor-raw-send-control".into())
        .flex_none()
        .flex()
        .items_center()
        .gap_2()
        .text_xs()
        .text_color(rgb(app.theme_palette().text_muted))
        .when_some(syntax_help, |this, help| {
            this.child(
                div()
                    .id("quick-command-syntax-help")
                    .child(svg().size(px(14.)).path("icons/menu/info.svg"))
                    .tooltip(move |window, cx| NyaTooltip::new(help.clone()).build(window, cx)),
            )
        })
        .child(t!("quickCommands.rawSend"))
        .child(
            NyaSwitch::new("quick-command-editor-raw-send")
                .checked(raw_send)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.toggle_quick_command_editor_raw_send(cx);
                })),
        )
        .into_any_element();
    quick_command_editor_input(app, spec, true, Some(toggle), cx)
}

fn quick_command_editor_input(
    app: &mut NyaTermApp,
    spec: QuickCommandEditorFieldSpec,
    multi_line: bool,
    caption_action: Option<gpui::AnyElement>,
    cx: &mut Context<NyaTermApp>,
) -> gpui::AnyElement {
    let QuickCommandEditorFieldSpec {
        field,
        label,
        placeholder,
        value,
        error,
    } = spec;
    let palette = app.theme_palette();
    let input_id = format!(
        "quick-command.editor.{}",
        quick_command_editor_field_key(field)
    );
    let input = if multi_line {
        app.text_input_box_with_language(
            input_id,
            &value,
            TextInputSetup::code(placeholder),
            "bash".into(),
            cx,
        )
        .into_any_element()
    } else {
        app.text_input_box(
            input_id,
            &value,
            TextInputSetup::placeholder(placeholder),
            cx,
        )
        .into_any_element()
    };
    div()
        .min_w_0()
        .when(multi_line, |this| this.flex_1())
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(label),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_2()
                        .when_some(error, |this, error| {
                            this.child(
                                div()
                                    .min_w_0()
                                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                    .text_color(rgb(palette.danger))
                                    .truncate()
                                    .child(error),
                            )
                        })
                        .children(caption_action),
                ),
        )
        .child(input)
        .into_any_element()
}

/// The stable part of a quick command field's input id.
pub(in crate::features::panels) fn quick_command_editor_field_key(
    field: QuickCommandEditorField,
) -> &'static str {
    match field {
        QuickCommandEditorField::Label => "label",
        QuickCommandEditorField::Command => "command",
        QuickCommandEditorField::Shortcut => "shortcut",
        QuickCommandEditorField::Category => "category",
        QuickCommandEditorField::Description => "description",
        QuickCommandEditorField::SegmentedInterval => "segmented-interval",
    }
}

pub(in crate::features::panels) fn terminal_action_prompt_text(
    text: &str,
    max_chars: usize,
) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let tail = trimmed
        .chars()
        .rev()
        .take(max_chars)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<String>();
    format!("[truncated to last {max_chars} chars]\n{tail}")
}
