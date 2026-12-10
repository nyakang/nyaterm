use rust_i18n::t;

use gpui::{ClickEvent, Context, IntoElement, SharedString, div, prelude::*, px, rgb};
use nyaterm_core::truncate_preview;
use nyaterm_ui::{NyaButton, NyaButtonVariant, NyaScrollable};

use crate::features::NyaTermApp;
use crate::features::session::state::command_history::{
    CommandHistoryFilter, CommandHistorySource,
};

impl NyaTermApp {
    pub(in crate::features) fn command_history_panel(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let session_id = self.session.active_id_owned().unwrap_or_default();
        let filter = self.session.command_history_filter(&session_id);
        let history = self.session.session_history_snapshot(&session_id);
        let mut filters = div().flex().flex_wrap().gap_1().p_2();
        for (id, value, label) in [
            (
                "history-all",
                CommandHistoryFilter::All,
                t!("panel.historyAll"),
            ),
            (
                "history-manual",
                CommandHistoryFilter::Manual,
                t!("panel.historyManual"),
            ),
            (
                "history-automatic",
                CommandHistoryFilter::Automatic,
                t!("panel.historyAutomatic"),
            ),
        ] {
            let target = session_id.clone();
            filters = filters.child(
                NyaButton::new(id, label)
                    .small()
                    .compact()
                    .variant(if value == filter {
                        NyaButtonVariant::Primary
                    } else {
                        NyaButtonVariant::Secondary
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.session.set_command_history_filter(&target, value);
                        cx.notify();
                    })),
            );
        }
        let mut rows = div().flex().flex_col().gap_1().p_2();
        if history.is_empty() {
            rows = rows.child(crate::widgets::empty_panel_with_icon(
                t!("panel.noCommandsYet"),
                palette,
                "icons/history.svg",
            ));
        }
        for entry in history {
            let target = session_id.clone();
            let entry_id = entry.id.clone();
            let preview_target = session_id.clone();
            let preview_id = entry.id.clone();
            let copy_target = session_id.clone();
            let copy_id = entry.id.clone();
            let source = match entry.source {
                CommandHistorySource::Manual => t!("panel.historyManual").to_string(),
                CommandHistorySource::Ai => format!("AI · {}", t!("panel.historySent")),
                CommandHistorySource::Mcp => format!("MCP · {}", t!("panel.historySent")),
            };
            rows = rows.child(
                div()
                    .id(SharedString::from(format!(
                        "command-history-row-{}",
                        entry.id
                    )))
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .cursor_pointer()
                    .hover(|this| this.bg(rgb(palette.hover)))
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        if event.click_count() >= 2 {
                            this.activate_history_command(&target, &entry_id, window, cx);
                        }
                    }))
                    .child(
                        div()
                            .min_w_0()
                            .font_family(crate::features::shell::gpui_code_font_family())
                            .text_size(px(12.))
                            .text_color(rgb(palette.text))
                            .overflow_hidden()
                            .child(truncate_preview(
                                &entry.command.replace(['\r', '\n', '\t'], " "),
                                120,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .flex_1()
                                    .text_xs()
                                    .text_color(rgb(palette.text_dimmed))
                                    .child(source),
                            )
                            .child(
                                NyaButton::new(
                                    SharedString::from(format!("history-preview-{}", entry.id)),
                                    t!("panel.historyPreview"),
                                )
                                .variant(NyaButtonVariant::Secondary)
                                .small()
                                .compact()
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.preview_history_command(
                                            &preview_target,
                                            &preview_id,
                                            window,
                                            cx,
                                        );
                                    },
                                )),
                            )
                            .child(
                                NyaButton::new(
                                    SharedString::from(format!("history-copy-{}", entry.id)),
                                    t!("common.copyToClipboard"),
                                )
                                .variant(NyaButtonVariant::Secondary)
                                .small()
                                .compact()
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.copy_history_command(&copy_target, &copy_id, cx);
                                    },
                                )),
                            ),
                    ),
            );
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(rgb(palette.surface))
            .child(filters)
            .child(
                div()
                    .id("command-history-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_scrollbar()
                    .child(rows),
            )
    }
}
