use std::borrow::Cow;

use gpui::{Context, IntoElement, SharedString, div, prelude::*, px, rgb, svg};
use nyaterm_core::quick_command_script::QuickCommandTextMode;
use nyaterm_i18n::t;
use nyaterm_ui::{NyaSelectOption, NyaTooltip};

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
    quick_command_editor_input(app, spec, None, None, cx)
}

/// The script box, which is the one that takes newlines.
pub(in crate::features::panels) fn quick_command_editor_script_field(
    app: &mut NyaTermApp,
    spec: QuickCommandEditorFieldSpec,
    text_mode: QuickCommandTextMode,
    help: SharedString,
    cx: &mut Context<NyaTermApp>,
) -> gpui::AnyElement {
    let selected = match text_mode {
        QuickCommandTextMode::Script => "script",
        QuickCommandTextMode::Plain => "plain",
        QuickCommandTextMode::Literal => "literal",
    };
    let select = app.form_select_control(
        "quick-command-editor-text-mode",
        vec![
            NyaSelectOption::new("script", t!("quickCommands.scriptSend")),
            NyaSelectOption::new("plain", t!("quickCommands.plainSend")),
            NyaSelectOption::new("literal", t!("quickCommands.rawSend")),
        ],
        Some(selected.to_string()),
        false,
        cx,
    );
    let control = div()
        .debug_selector(|| "quick-command-editor-text-mode-control".into())
        .flex_none()
        .flex()
        .items_center()
        .gap_2()
        .text_color(rgb(app.theme_palette().text_muted))
        .child(
            div()
                .id("quick-command-syntax-help")
                .child(svg().size(px(14.)).path("icons/menu/info.svg"))
                .tooltip(move |window, cx| NyaTooltip::new(help.clone()).build(window, cx)),
        )
        .child(div().w(px(176.)).child(select))
        .into_any_element();
    // Saved multiline commands hide the placeholder. Keep the PowerShell
    // guidance visible when reopening a command that sends bare line feeds.
    let hint = (text_mode == QuickCommandTextMode::Literal && spec.value.contains('\n'))
        .then(|| spec.placeholder.clone());
    quick_command_editor_input(app, spec, Some(control), hint, cx)
}

fn quick_command_editor_input(
    app: &mut NyaTermApp,
    spec: QuickCommandEditorFieldSpec,
    caption_action: Option<gpui::AnyElement>,
    hint: Option<Cow<'static, str>>,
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
    let multi_line = field == QuickCommandEditorField::Command;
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
        .when_some(hint, |this, hint| {
            this.child(
                div()
                    .debug_selector(|| "quick-command-literal-newline-hint".into())
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child(hint),
            )
        })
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
