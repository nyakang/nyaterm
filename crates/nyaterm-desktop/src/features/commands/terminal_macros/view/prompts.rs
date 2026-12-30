use gpui::{AnyElement, Context, FontWeight, IntoElement, div, prelude::*, px, rgb};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaButtonVariant, NyaScrollable as _};

use super::{button, field_label, footer};
use crate::features::{NyaTermApp, text_inputs::TextInputSetup};

impl NyaTermApp {
    pub(in crate::features) fn macro_variables_view(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let name = self
            .commands
            .macros
            .pending_run
            .as_ref()
            .map(|document| document.name.clone())
            .unwrap_or_default();
        let variables: Vec<_> = self
            .commands
            .macros
            .variables
            .iter()
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        let mut fields = div()
            .w_full()
            .max_w(px(600.))
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(palette.text_muted))
                    .child(t!("automation.variablesHelp")),
            );
        for (index, (name, value)) in variables.into_iter().enumerate() {
            let input = self
                .text_input_box(
                    format!("macro.variable.{index}"),
                    &value,
                    TextInputSetup::default(),
                    cx,
                )
                .height(px(32.));
            fields = fields.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(field_label(palette, name))
                    .child(input),
            );
        }
        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("macro-variable-fields")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(div().p_6().flex().justify_center().child(fields)),
            )
            .child(
                footer(palette)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .text_color(rgb(palette.warning))
                            .child(self.commands.macros.status.clone()),
                    )
                    .child(
                        button("macro-variable-cancel", t!("macro.cancel"))
                            .variant(NyaButtonVariant::Ghost)
                            .on_click(
                                cx.listener(|this, _, _, cx| this.cancel_automation_prompt(cx)),
                            ),
                    )
                    .child(
                        button("macro-variable-run", t!("macro.run"))
                            .variant(NyaButtonVariant::Primary)
                            .icon("icons/play.svg")
                            .on_click(cx.listener(|this, _, _, cx| this.start_macro_run(cx))),
                    ),
            )
            .into_any_element()
    }

    pub(in crate::features) fn macro_input_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.theme_palette();
        let Some(identity) = self.macro_prompt_identity() else {
            return div().into_any_element();
        };
        let Some((prompt, sensitive, _)) = self
            .commands
            .macros
            .running
            .as_ref()
            .and_then(|run| run.prompt.clone())
        else {
            return div().into_any_element();
        };
        let value = self.commands.macros.input.to_string();
        let waiting = self.commands.macros.input_ready;
        let input = self
            .text_input_box(
                "macro.input",
                &value,
                if sensitive {
                    TextInputSetup::secret()
                } else {
                    TextInputSetup::default()
                },
                cx,
            )
            .height(px(32.));
        if let Some(input) = self.existing_text_input("macro.input") {
            input.update(cx, |input, cx| input.set_disabled(waiting, cx));
        }
        let cancel_identity = identity.clone();
        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("macro-input-fields")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(
                        div().p_6().flex().justify_center().child(
                            div()
                                .w_full()
                                .max_w(px(600.))
                                .flex()
                                .flex_col()
                                .gap_4()
                                .child(
                                    div()
                                        .text_lg()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(prompt),
                                )
                                .child(input)
                                .when(waiting, |view| {
                                    view.child(
                                        div()
                                            .text_sm()
                                            .text_color(rgb(palette.text_muted))
                                            .child(t!("automation.sending")),
                                    )
                                }),
                        ),
                    ),
            )
            .child(
                footer(palette)
                    .child(div().flex_1())
                    .child(
                        button("macro-input-cancel", t!("macro.stop"))
                            .variant(NyaButtonVariant::Ghost)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.cancel_macro_input(cancel_identity.clone(), cx)
                            })),
                    )
                    .child(
                        button("macro-input-submit", t!("macro.send"))
                            .variant(NyaButtonVariant::Primary)
                            .disabled(waiting)
                            .loading(waiting)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.submit_macro_input(identity.clone(), cx)
                            })),
                    ),
            )
            .into_any_element()
    }
}
