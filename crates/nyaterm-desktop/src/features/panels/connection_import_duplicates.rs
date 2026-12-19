use rust_i18n::t;

use gpui::{
    AnyElement, Context, FontWeight, IntoElement, SharedString, Stateful, Window, div,
    prelude::{
        InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _, Styled as _,
    },
    px, rgb,
};
use nyaterm_core::{DuplicateConfidence, ImportAction};
use nyaterm_ui::NyaScrollable;

use crate::features::NyaTermApp;
use crate::theme::ThemePalette;

struct DuplicateRow {
    cluster_index: usize,
    existing_name: String,
    endpoint: String,
    kind: String,
    confidence: DuplicateConfidence,
    entry_count: usize,
    action: ImportAction,
}

impl NyaTermApp {
    /// Shown when the parsed import matches connections that are already stored.
    /// Nothing is written until the user picks an action for every match.
    pub(in crate::features) fn open_duplicate_import_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_form_dialog(
            (
                t!("savedConnections.importDuplicatesTitle").to_string(),
                560.,
                t!("savedConnections.importDuplicatesApply").to_string(),
                |app, _, cx| app.duplicate_import_dialog_content(cx),
                |app, window, cx| app.submit_duplicate_import(window, cx),
                |app, cx| app.cancel_duplicate_import(cx),
            ),
            window,
            cx,
        );
        cx.notify();
    }

    fn duplicate_import_dialog_content(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(context) = self.connection_state.duplicate_import_context() else {
            return div().into_any_element();
        };
        let palette = self.theme_palette();
        let cluster_count = context.plan.clusters.len();
        let duplicate_entries = context.plan.duplicate_entry_count();
        let mut rows = Vec::with_capacity(cluster_count);
        for (cluster_index, cluster) in context.plan.clusters.iter().enumerate() {
            let entry = cluster
                .entry_indices
                .first()
                .and_then(|index| context.plan.entry(*index));
            let existing_name = entry
                .and_then(|entry| entry.primary())
                .map(|candidate| candidate.existing_name.clone())
                .unwrap_or_else(|| cluster.identity.endpoint.clone());
            rows.push(DuplicateRow {
                cluster_index,
                existing_name,
                endpoint: cluster.identity.endpoint.clone(),
                kind: cluster.identity.kind.to_string(),
                confidence: cluster.confidence,
                entry_count: cluster.entry_indices.len(),
                action: cluster.default_action,
            });
        }

        let mut content = div()
            .id("duplicate-import-dialog-content")
            .debug_selector(|| "duplicate-import-dialog-content".to_owned())
            .flex()
            .flex_col()
            .w_full()
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(palette.text_muted))
                    .child(t!(
                        "savedConnections.importDuplicatesDesc",
                        clusters = cluster_count,
                        entries = duplicate_entries
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap_1()
                    .child(
                        div()
                            .flex_none()
                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(t!("savedConnections.importDuplicatesPreset")),
                    )
                    .child(
                        action_chip(
                            palette,
                            SharedString::from("duplicate-import.preset.merge"),
                            t!("savedConnections.importDuplicatesMerge").into(),
                            false,
                        )
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.apply_duplicate_import_preset(ImportAction::Merge, cx);
                        })),
                    )
                    .child(
                        action_chip(
                            palette,
                            SharedString::from("duplicate-import.preset.skip"),
                            t!("savedConnections.importDuplicatesSkip").into(),
                            false,
                        )
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.apply_duplicate_import_preset(ImportAction::Skip, cx);
                        })),
                    )
                    .child(
                        action_chip(
                            palette,
                            SharedString::from("duplicate-import.preset.replace"),
                            t!("savedConnections.importDuplicatesReplace").into(),
                            false,
                        )
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.apply_duplicate_import_preset(ImportAction::Replace, cx);
                        })),
                    ),
            )
            .child(
                div()
                    .id("duplicate-import-list")
                    .max_h(px(380.))
                    .overflow_y_scrollbar()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(
                        rows.iter()
                            .map(|row| self.duplicate_import_row(row, palette, cx)),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(palette.text_dimmed))
                    .child(t!("savedConnections.importDuplicatesHint")),
            );

        if rows
            .iter()
            .any(|row| row.confidence == DuplicateConfidence::Suspect)
        {
            content = content.child(
                div()
                    .text_xs()
                    .text_color(rgb(palette.warning))
                    .child(t!("savedConnections.importDuplicatesSuspectNotice")),
            );
        }

        content.into_any_element()
    }

    fn duplicate_import_row(
        &mut self,
        row: &DuplicateRow,
        palette: ThemePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cluster_index = row.cluster_index;
        let confidence = match row.confidence {
            DuplicateConfidence::ExactSourceId => {
                t!("savedConnections.importDuplicatesExactId").to_string()
            }
            DuplicateConfidence::ExactFingerprint => {
                t!("savedConnections.importDuplicatesExactEndpoint").to_string()
            }
            DuplicateConfidence::Suspect => {
                t!("savedConnections.importDuplicatesSuspectName").to_string()
            }
        };
        let summary = format!("{} · {}", row.kind, row.endpoint);

        div()
            .w_full()
            .p_3()
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.surface))
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_xs()
                            .font_weight(FontWeight(600.))
                            .text_color(rgb(palette.text))
                            .child(SharedString::from(row.existing_name.clone())),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(t!(
                                "savedConnections.importDuplicatesEntryCount",
                                count = row.entry_count
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(SharedString::from(summary)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                            .text_color(rgb(if row.confidence == DuplicateConfidence::Suspect {
                                palette.warning
                            } else {
                                palette.text_dimmed
                            }))
                            .child(SharedString::from(confidence)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap_1()
                    .child(
                        action_chip(
                            palette,
                            SharedString::from(format!("duplicate-import.{cluster_index}.merge")),
                            t!("savedConnections.importDuplicatesMerge").into(),
                            row.action == ImportAction::Merge,
                        )
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.set_duplicate_import_action(cluster_index, ImportAction::Merge, cx);
                        })),
                    )
                    .child(
                        action_chip(
                            palette,
                            SharedString::from(format!("duplicate-import.{cluster_index}.skip")),
                            t!("savedConnections.importDuplicatesSkip").into(),
                            row.action == ImportAction::Skip,
                        )
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.set_duplicate_import_action(cluster_index, ImportAction::Skip, cx);
                        })),
                    )
                    .child(
                        action_chip(
                            palette,
                            SharedString::from(format!("duplicate-import.{cluster_index}.replace")),
                            t!("savedConnections.importDuplicatesReplace").into(),
                            row.action == ImportAction::Replace,
                        )
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.set_duplicate_import_action(
                                cluster_index,
                                ImportAction::Replace,
                                cx,
                            );
                        })),
                    ),
            )
            .into_any_element()
    }
}

fn action_chip(
    palette: ThemePalette,
    id: SharedString,
    label: SharedString,
    active: bool,
) -> Stateful<gpui::Div> {
    div()
        .id(id)
        .px_2()
        .py(px(2.))
        .rounded_full()
        .border_1()
        .border_color(rgb(if active {
            palette.primary
        } else {
            palette.border
        }))
        .bg(rgb(if active {
            palette.surface_elevated
        } else {
            palette.surface
        }))
        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
        .text_color(rgb(if active {
            palette.text
        } else {
            palette.text_muted
        }))
        .cursor_pointer()
        .child(label)
}
