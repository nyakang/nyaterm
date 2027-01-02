//! Legacy sync conflicts share branch details and actions across settings and history.
use crate::forms::settings_button;
use gpui::{
    AnyElement, App, FontWeight, IntoElement, SharedString, Window, div, prelude::*, px, rgb, rgba,
};
use nyaterm_core::cloud_sync::conflict::CloudConflictBranch;
use nyaterm_core::{CloudConflictKind, CloudConflictPreview, truncate_preview};
use nyaterm_i18n::t;
use nyaterm_ui::overlay::dialog_action_button;
use nyaterm_ui::presentation::{compact_id, gpui_code_font_family};
use nyaterm_ui::visual::radius;
use nyaterm_ui::{NyaScrollable as _, NyaSelectOption, ThemePalette, small_button};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ConflictAction {
    Pull,
    Push,
    Recover,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ConflictLayout {
    Settings,
    History,
}

pub struct ConflictCard<'a> {
    pub palette: ThemePalette,
    pub preview: &'a CloudConflictPreview,
    pub selected_revision: Option<&'a str>,
    pub provider_label: String,
    pub layout: ConflictLayout,
}

struct BranchRows {
    options: Vec<NyaSelectOption>,
    lines: Vec<String>,
}

fn branch_rows(branches: &[CloudConflictBranch], timestamp: impl Fn(u64) -> String) -> BranchRows {
    let mut options = Vec::new();
    let mut lines = Vec::with_capacity(branches.len());
    for branch in branches {
        let device = branch
            .device_name
            .as_deref()
            .filter(|name| !name.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| compact_id(&branch.device_id));
        let revision = compact_id(&branch.revision);
        let time = timestamp(branch.created_at_ms);
        if branch.readable {
            options.push(NyaSelectOption::new(
                branch.revision.clone(),
                format!("{device} / {time} / {revision}"),
            ));
        }
        let status = if branch.readable {
            t!("settings.syncBranchReadable")
        } else {
            t!("settings.syncBranchUnreadable")
        };
        lines.push(format!("{device} / {revision} / {time} / {status}"));
    }
    BranchRows { options, lines }
}

fn branch_details(
    preview: &CloudConflictPreview,
    selected_revision: Option<&str>,
    timestamp: impl Fn(u64) -> String,
    select: impl FnOnce(Vec<NyaSelectOption>) -> AnyElement,
) -> AnyElement {
    let selected = preview
        .branches
        .iter()
        .find(|b| Some(b.revision.as_str()) == selected_revision);
    let BranchRows { options, lines } = branch_rows(&preview.branches, timestamp);
    let mut branch_details = div()
        .flex()
        .flex_col()
        .gap_2()
        .children(lines.into_iter().map(|line| div().text_xs().child(line)));
    if let Some(branch) = selected {
        for difference in &branch.differences {
            let label = t!(format!(
                "settings.syncEntity.{}",
                difference.entity.replace('.', "_")
            ));
            branch_details = branch_details.child(
                div().text_xs().child(
                    t!(
                        "settings.syncBranchDifference",
                        entity = label,
                        added = difference.added,
                        removed = difference.removed,
                        modified = difference.modified
                    )
                    .to_string(),
                ),
            );
        }
        if branch.differences.is_empty() {
            branch_details =
                branch_details.child(div().text_xs().child(t!("settings.syncBranchIdentical")));
        }
    }
    let select = select(options);
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_2()
        .child(div().text_sm().child(t!("settings.syncChooseBranch")))
        .child(select)
        .child(
            div()
                .debug_selector(|| "cloud-sync-branch-scroll".to_string())
                .max_h(px(260.))
                .child(
                    div()
                        .max_h(px(260.))
                        .overflow_y_scrollbar()
                        .child(branch_details),
                ),
        )
        .child(div().text_xs().child(t!("settings.syncResolveObserved")))
        .into_any_element()
}

impl ConflictCard<'_> {
    pub fn render(
        self,
        timestamp: fn(u64) -> String,
        select: impl FnOnce(Vec<NyaSelectOption>) -> AnyElement,
        on_action: impl Fn(&ConflictAction, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let Self {
            palette,
            preview,
            selected_revision,
            provider_label,
            layout,
        } = self;
        let branches = branch_details(preview, selected_revision, timestamp, select);
        let remote_inconsistent = preview.kind == CloudConflictKind::RemoteInconsistent;
        let can_resolve = preview.local_content_hash.is_some();
        let can_pull = can_resolve && selected_revision.is_some();
        let overwrite_blocked = preview.overwrite_blocked;
        let recovery_revision = preview.recovery_revision.as_deref();
        let settings = layout == ConflictLayout::Settings;
        let on_action = Rc::new(on_action);
        let action = if can_pull {
            Some((
                ConflictAction::Pull,
                "force-pull",
                t!("settings.downloadRemoteVersion"),
            ))
        } else if remote_inconsistent && recovery_revision.is_some() {
            Some((
                ConflictAction::Recover,
                "recover-current",
                t!("settings.useCurrentRemoteSnapshot"),
            ))
        } else {
            None
        };
        let primary = if let Some((action, suffix, label)) = action {
            let on_action = on_action.clone();
            let click = move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                on_action(&action, window, cx)
            };
            if settings {
                settings_button(format!("cloud-conflict-{suffix}"), label, click).into_any_element()
            } else {
                small_button(palette, format!("sync-panel-{suffix}"), label, click)
                    .into_any_element()
            }
        } else if remote_inconsistent {
            div().into_any_element()
        } else {
            div()
                .text_xs()
                .child(t!("settings.syncChooseBranch"))
                .into_any_element()
        };
        let actions = div()
            .flex()
            .gap_2()
            .when(settings, |row| row.flex_wrap())
            .when(!settings, |row| row.px_3().pb_3())
            .child(primary)
            .when(!overwrite_blocked && can_resolve, |row| {
                row.child(dialog_action_button(
                    palette,
                    if settings {
                        "cloud-conflict-force-push"
                    } else {
                        "sync-panel-force-push"
                    },
                    t!("settings.uploadLocalVersion"),
                    false,
                    move |_, window, cx| on_action(&ConflictAction::Push, window, cx),
                ))
            });
        let notice = || {
            div()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .line_height(gpui::rems(1.0))
                .text_color(rgb(palette.warning))
                .child(t!("settings.overwriteBlockedNotice"))
        };
        if !settings {
            return div()
                .flex_none()
                .m_2()
                .rounded(radius::CONTROL)
                .border_1()
                .border_color(rgb(palette.warning))
                .bg(rgb(palette.input))
                .child(div().p_3().child(branches))
                .child(
                    div()
                        .px_3()
                        .py_2()
                        .border_b_1()
                        .border_color(rgb(palette.warning))
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(palette.warning))
                                .child(if remote_inconsistent {
                                    t!("settings.syncRemoteIncompleteTitle")
                                } else {
                                    t!("settings.syncConflictTitle")
                                }),
                        ),
                )
                .child(
                    div()
                        .px_3()
                        .py_2()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text))
                        .child(if remote_inconsistent {
                            t!("settings.syncHistory.incompleteHint")
                        } else {
                            t!("settings.syncHistory.conflictExplanation")
                        }),
                )
                .child(
                    div()
                        .px_3()
                        .pb_2()
                        .grid()
                        .grid_cols(1)
                        .gap_2()
                        .child(
                            div()
                                .rounded(radius::CONTROL)
                                .border_1()
                                .border_color(rgb(palette.border))
                                .bg(rgb(palette.input))
                                .px_2()
                                .py_1()
                                .child(
                                    div()
                                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                        .text_color(rgb(palette.text_muted))
                                        .child(t!("settings.providerLabel")),
                                )
                                .child(
                                    div()
                                        .mt_0()
                                        .font_family(gpui_code_font_family())
                                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                        .text_color(rgb(palette.text))
                                        .child(provider_label),
                                ),
                        )
                        .when_some(recovery_revision, |this, revision| {
                            this.child(
                                div()
                                    .rounded(radius::CONTROL)
                                    .border_1()
                                    .border_color(rgb(palette.border))
                                    .bg(rgb(palette.input))
                                    .px_2()
                                    .py_1()
                                    .child(
                                        div()
                                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                            .text_color(rgb(palette.text_muted))
                                            .child(t!("settings.currentRemoteSnapshot")),
                                    )
                                    .child(
                                        div()
                                            .font_family(gpui_code_font_family())
                                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                            .text_color(rgb(palette.text))
                                            .child(truncate_preview(revision, 16)),
                                    ),
                            )
                        }),
                )
                .child(actions.when(overwrite_blocked, |row| row.child(notice())))
                .into_any_element();
        }
        let local_hash = compact_id(&preview.local_payload_hash);
        let remote_revision = format!(
            "{} / {}",
            compact_id(&preview.remote_revision),
            timestamp(preview.remote_created_at_ms)
        );
        let recovery_candidate = preview.recovery_revision.as_deref().map(|revision| {
            let hash = preview
                .recovery_payload_hash
                .as_deref()
                .map(compact_id)
                .unwrap_or_else(|| "unknown".to_string());
            let timestamp = preview
                .recovery_created_at_ms
                .map(timestamp)
                .unwrap_or_else(|| "unknown".to_string());
            format!("{} / {hash} / {timestamp}", compact_id(revision))
        });

        div()
            .rounded(radius::CONTROL)
            .border_1()
            .border_color(rgba((palette.warning << 8) | 0x4d))
            .bg(rgba((palette.warning << 8) | 0x1a))
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(branches)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight(700.))
                            .text_color(rgb(palette.text))
                            .child(if remote_inconsistent {
                                t!("settings.syncRemoteIncompleteTitle")
                            } else {
                                t!("settings.syncConflictTitle")
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .line_height(gpui::rems(1.125))
                            .text_color(rgb(palette.text_muted))
                            .child(preview.message.clone()),
                    ),
            )
            .child(
                div()
                    .grid()
                    .grid_cols(2)
                    .gap_2()
                    .child(cloud_sync_conflict_stat(
                        palette,
                        t!("settings.localSnapshot"),
                        local_hash,
                    ))
                    .child(cloud_sync_conflict_stat(
                        palette,
                        t!("settings.remoteSnapshot"),
                        remote_revision,
                    ))
                    .when_some(recovery_candidate, |this, recovery_candidate| {
                        this.child(cloud_sync_conflict_stat(
                            palette,
                            t!("settings.currentRemoteSnapshot"),
                            recovery_candidate,
                        ))
                    }),
            )
            .child(
                div()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child(provider_label),
            )
            .child(actions)
            .when(overwrite_blocked, |card| card.child(notice()))
            .into_any_element()
    }
}
fn cloud_sync_conflict_stat(
    palette: ThemePalette,
    label: impl Into<SharedString>,
    value: String,
) -> impl IntoElement {
    let label: SharedString = label.into();
    div()
        .min_w_0()
        .rounded(radius::CONTROL)
        .border_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.surface))
        .p_3()
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text_muted))
                .child(label),
        )
        .child(
            div()
                .mt_2()
                .font_family(gpui_code_font_family())
                .text_xs()
                .text_color(rgb(palette.text))
                .child(value),
        )
}

#[cfg(test)]
mod tests {
    use super::branch_rows;
    use nyaterm_core::cloud_sync::conflict::CloudConflictBranch;
    use std::cell::Cell;

    #[test]
    fn branches_format_once_and_only_readable_revisions_are_selectable() {
        let rows = [true, false, true]
            .into_iter()
            .enumerate()
            .map(|(n, readable)| CloudConflictBranch {
                revision: format!("revision-{n}"),
                device_id: format!("id-{n}"),
                device_name: Some(if n == 0 { "Named".into() } else { " ".into() }),
                created_at_ms: n as u64,
                readable,
                differences: vec![],
            })
            .collect::<Vec<_>>();
        let count = Cell::new(0);
        let result = branch_rows(&rows, |time| {
            count.set(count.get() + 1);
            format!("time-{time}")
        });
        assert_eq!(count.get(), rows.len());
        assert_eq!(result.lines.len(), 3);
        assert!(result.lines[1].starts_with("id-1 / revision-1 / time-1 / "));
        assert_eq!(result.options.len(), 2);
        assert_eq!(
            result.options[0].label().as_ref(),
            "Named / time-0 / revision-0"
        );
        assert_eq!(result.options[1].value(), "revision-2");
        assert_eq!(
            result.options[1].label().as_ref(),
            "id-2 / time-2 / revision-2"
        );
    }
}
