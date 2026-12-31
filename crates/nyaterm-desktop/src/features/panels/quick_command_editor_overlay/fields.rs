use nyaterm_core::quick_command_script::QuickCommandTextMode;
use std::borrow::Cow;

use gpui::{Context, IntoElement, SharedString, div, prelude::*, px, rgb, svg};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaSelectOption, NyaTooltip};

use super::{FormAppearance, LocalForm, QuickCommandEditorPanel};
use crate::features::text_inputs::TextInputSetup;
use crate::models::QuickCommandEditorField;

pub(super) struct EditorFields<'a> {
    pub form: &'a mut LocalForm,
    pub appearance: &'a FormAppearance,
}

/// One field of the quick command editor.
pub(super) struct QuickCommandEditorFieldSpec<'a> {
    pub field: QuickCommandEditorField,
    pub label: Cow<'static, str>,
    pub placeholder: Cow<'static, str>,
    pub value: &'a str,
    /// Shown beside the caption, as Tauri shows `errors.label` / `errors.command`.
    pub error: Option<String>,
}

/// A captioned box hosting one of the quick command editor's inputs.
pub(super) fn quick_command_editor_field(
    fields: &mut EditorFields<'_>,
    spec: QuickCommandEditorFieldSpec<'_>,
    cx: &mut Context<QuickCommandEditorPanel>,
) -> gpui::AnyElement {
    quick_command_editor_input(fields, spec, None, None, cx)
}

/// The script box, which is the one that takes newlines.
pub(super) fn quick_command_editor_script_field(
    fields: &mut EditorFields<'_>,
    spec: QuickCommandEditorFieldSpec<'_>,
    text_mode: QuickCommandTextMode,
    help: SharedString,
    cx: &mut Context<QuickCommandEditorPanel>,
) -> gpui::AnyElement {
    let selected = match text_mode {
        QuickCommandTextMode::Script => "script",
        QuickCommandTextMode::Plain => "plain",
        QuickCommandTextMode::Literal => "literal",
    };
    let select = fields.select(
        "quick-command-editor-text-mode",
        vec![
            NyaSelectOption::new("script", t!("quickCommands.scriptSend")),
            NyaSelectOption::new("plain", t!("quickCommands.plainSend")),
            NyaSelectOption::new("literal", t!("quickCommands.rawSend")),
        ],
        selected.to_string(),
        |panel, value, cx| {
            let mode = match value {
                "script" => QuickCommandTextMode::Script,
                "plain" => QuickCommandTextMode::Plain,
                "literal" => QuickCommandTextMode::Literal,
                _ => return,
            };
            panel.set_quick_command_editor_text_mode(mode, cx);
        },
        cx,
    );
    let control = div()
        .debug_selector(|| "quick-command-editor-text-mode-control".into())
        .flex_none()
        .flex()
        .items_center()
        .gap_2()
        .text_color(rgb(fields.appearance.palette.text_muted))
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
    quick_command_editor_input(fields, spec, Some(control), hint, cx)
}

fn quick_command_editor_input(
    fields: &mut EditorFields<'_>,
    spec: QuickCommandEditorFieldSpec<'_>,
    caption_action: Option<gpui::AnyElement>,
    hint: Option<Cow<'static, str>>,
    cx: &mut Context<QuickCommandEditorPanel>,
) -> gpui::AnyElement {
    let QuickCommandEditorFieldSpec {
        field,
        label,
        placeholder,
        value,
        error,
    } = spec;
    let palette = fields.appearance.palette;
    let multi_line = field == QuickCommandEditorField::Command;
    let setup = if multi_line {
        TextInputSetup::code(placeholder)
    } else {
        TextInputSetup::placeholder(placeholder)
    };
    let input = fields.input(field, value, setup, cx);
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
pub(super) fn quick_command_editor_field_key(field: QuickCommandEditorField) -> &'static str {
    match field {
        QuickCommandEditorField::Label => "label",
        QuickCommandEditorField::Command => "command",
        QuickCommandEditorField::Shortcut => "shortcut",
        QuickCommandEditorField::Category => "category",
        QuickCommandEditorField::Description => "description",
        QuickCommandEditorField::SegmentedInterval => "segmented-interval",
    }
}

impl EditorFields<'_> {
    pub(super) fn input(
        &mut self,
        field: QuickCommandEditorField,
        seed: &str,
        setup: TextInputSetup,
        cx: &mut Context<QuickCommandEditorPanel>,
    ) -> nyaterm_ui::NyaInputShell {
        let id: SharedString = format!(
            "quick-command.editor.{}",
            quick_command_editor_field_key(field)
        )
        .into();
        let multi_line = setup.multi_line;
        let input = self.form.input_with_language(
            id.clone(),
            seed,
            setup,
            multi_line.then(|| "bash".into()),
            move |panel: &mut QuickCommandEditorPanel, text, cx| {
                if panel.state.apply_quick_editor_input(field, text.into()) {
                    cx.notify();
                }
            },
            cx,
        );
        let shell = nyaterm_ui::NyaInputShell::new(id, &input).metrics(self.appearance.metrics);
        if multi_line {
            shell.multi_line()
        } else {
            shell
        }
    }

    pub(super) fn select(
        &mut self,
        id: &'static str,
        options: Vec<nyaterm_ui::NyaSelectOption>,
        value: String,
        changed: impl Fn(&mut QuickCommandEditorPanel, &str, &mut Context<QuickCommandEditorPanel>)
        + 'static,
        cx: &mut Context<QuickCommandEditorPanel>,
    ) -> gpui::Stateful<gpui::Div> {
        let select = self
            .form
            .select(id.into(), options, Some(value), false, changed, cx);
        div()
            .id(id)
            .w_full()
            .h(px(self.appearance.metrics.form_control_height()))
            .child(nyaterm_ui::NyaSelect::new(&select))
    }
}
