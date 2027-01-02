mod panel;
pub use panel::{CloudSyncPreviewPanel, PreviewCommand, PreviewRequest, PreviewSnapshot};

use nyaterm_ui::visual::radius;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use gpui::{
    AnyElement, AnyView, App, FontWeight, IntoElement, SharedString, Window, div, prelude::*, px,
    rgb, rgba,
};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaCheckbox, NyaScrollable as _, NyaTooltip, ThemePalette};

use crate::forms::settings_button;

/// Candidate previews are capped so text layout stays cheap, but the rendered
/// element width decides where the ellipsis lands. Hovering a preview reveals
/// the complete value.
const CANDIDATE_CHARS: usize = 120;
/// Full values wrap within a fixed width while row labels stay truncated.
const TOOLTIP_MAX_WIDTH: f32 = 420.;
/// Group headers name this many member fields in their hover tooltip before
/// switching to a count.
const GROUP_TOOLTIP_FIELDS: usize = 12;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncCategoryPreviewView {
    pub label: String,
    pub resources: usize,
    pub added: usize,
    pub modified: usize,
    pub deleted: usize,
    pub deferred: usize,
    pub conflicts: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncConflictView {
    pub index: usize,
    pub field: String,
    pub choices: Vec<String>,
    pub candidate_ids: Vec<String>,
    pub operation_ids: Vec<String>,
    pub local_candidate: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncPreviewView {
    pub can_restore: bool,
    pub needs_setup: Vec<String>,
    pub deferred_resources: Vec<String>,
    pub local_edits: usize,
    pub resources: usize,
    pub categories: Vec<SyncCategoryPreviewView>,
    pub browser_upgrade: bool,
    pub migration: bool,
    pub deferred: Vec<String>,
    pub conflicts: Vec<SyncConflictView>,
}

struct ConflictGroup<'a> {
    choices: &'a [String],
    candidate_ids: &'a [String],
    conflicts: Vec<&'a SyncConflictView>,
}

enum CloudSyncPreviewAction {
    RunPreview,
    Cancel,
    SelectAll(bool, usize),
    ClearSelection,
    KeepLocal,
    KeepRemote,
    ToggleDetails,
    Technical,
    ToggleGroup(Vec<usize>, bool),
    ApplyGroupChoice(Vec<(usize, usize)>),
    ToggleRow(usize, bool),
    ToggleRowChoice(usize, usize),
    ApplyStaged,
    ApplyPreview,
    Restore,
    Manage,
}

type CloudSyncPreviewHandler = Rc<dyn Fn(CloudSyncPreviewAction, &mut Window, &mut App)>;

/// Stable fingerprint of a conflict summary. Staged selections and choices are
/// dropped whenever it changes: a new preview or an applied batch re-derives
/// the conflict list, so old indices would point at different fields.
fn conflict_signature(conflicts: &[SyncConflictView]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for conflict in conflicts {
        conflict.field.hash(&mut hasher);
        conflict.candidate_ids.hash(&mut hasher);
        conflict.operation_ids.hash(&mut hasher);
        conflict.local_candidate.hash(&mut hasher);
    }
    hasher.finish()
}

/// Conflicts whose candidate sets are identical collapse into one group. In a
/// large sync this routinely reduces hundreds of fields to a few cards.
fn group_conflicts(conflicts: &[SyncConflictView]) -> Vec<ConflictGroup<'_>> {
    let mut groups = Vec::new();
    // Hash only the identity set. Encounter order determines both card order
    // and the order of labels inside each card.
    let mut positions = HashMap::new();
    for conflict in conflicts {
        let mut ids: Vec<_> = conflict.candidate_ids.iter().map(String::as_str).collect();
        ids.sort_unstable();
        ids.dedup();
        let position = positions.entry(ids).or_insert_with(|| {
            let position = groups.len();
            groups.push(ConflictGroup {
                choices: &conflict.choices,
                candidate_ids: &conflict.candidate_ids,
                conflicts: Vec::new(),
            });
            position
        });
        groups[*position].conflicts.push(conflict);
    }
    groups
}

pub fn truncated(label: &str, max: usize) -> String {
    if label.chars().count() <= max {
        return label.to_string();
    }
    format!("{}…", label.chars().take(max).collect::<String>())
}

fn candidate_source(conflict: &SyncConflictView, candidate_index: usize) -> String {
    if conflict.local_candidate == Some(candidate_index) {
        return t!("settings.syncCandidateLocal").to_string();
    }
    let remote_index = conflict
        .candidate_ids
        .iter()
        .enumerate()
        .filter(|(index, _)| Some(*index) != conflict.local_candidate)
        .position(|(index, _)| index == candidate_index)
        .map(|index| index + 1)
        .unwrap_or(1);
    t!("settings.syncCandidateRemote", index = remote_index).to_string()
}

fn full_text_tooltip(text: String) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |window, cx| {
        NyaTooltip::element({
            let text = text.clone();
            move |_, _| {
                div()
                    .max_w(px(TOOLTIP_MAX_WIDTH))
                    .whitespace_normal()
                    .child(text.clone())
            }
        })
        .build(window, cx)
    }
}

fn group_tooltip_fields<'a>(
    fields: impl IntoIterator<Item = &'a String, IntoIter: ExactSizeIterator>,
) -> (Vec<String>, usize) {
    let fields = fields.into_iter();
    let remaining = fields.len().saturating_sub(GROUP_TOOLTIP_FIELDS);
    (
        fields.take(GROUP_TOOLTIP_FIELDS).cloned().collect(),
        remaining,
    )
}

fn group_fields_tooltip(
    fields: (Vec<String>, usize),
    code_font_family: SharedString,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |window, cx| {
        let (listed, remaining) = fields.clone();
        let code_font_family = code_font_family.clone();
        NyaTooltip::element(move |_, _| {
            let mut column = div().flex().flex_col().gap_1().max_w(px(TOOLTIP_MAX_WIDTH));
            for field in &listed {
                column = column.child(
                    div()
                        .whitespace_nowrap()
                        .font_family(code_font_family.clone())
                        .child(field.clone()),
                );
            }
            if remaining > 0 {
                column = column.child(div().text_xs().child(
                    t!("settings.syncConflictGroupMoreFields", count = remaining).to_string(),
                ));
            }
            column
        })
        .build(window, cx)
    }
}

struct CloudSyncPreviewProps<'a> {
    pub palette: ThemePalette,
    pub pane_height: f32,
    pub actions_enabled: bool,
    pub summary: &'a SyncPreviewView,
    pub selection: &'a BTreeSet<usize>,
    pub choices: &'a BTreeMap<usize, usize>,
    pub rows_visible: bool,
    pub technical: bool,
    pub search: Option<(&'a gpui::Entity<nyaterm_ui::NyaInputState>, String)>,
    pub code_font_family: SharedString,
    pub on_action: CloudSyncPreviewHandler,
}

fn render_cloud_sync_preview(props: CloudSyncPreviewProps<'_>) -> AnyElement {
    let palette = props.palette;
    let conflicts = &props.summary.conflicts;
    let groups = group_conflicts(conflicts);
    let list_max_height = px((props.pane_height - 320.).clamp(240., 760.));
    let has_conflicts = !conflicts.is_empty();

    let mut content = div().flex().flex_col().gap_3().py_1();
    let mut summary_bar = div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_2()
        .px_3()
        .py_2()
        .rounded(radius::CONTROL)
        .border_1()
        .border_color(if has_conflicts {
            rgba((palette.warning << 8) | 0x66)
        } else {
            rgba(palette.card_border_rgba())
        })
        .bg(if has_conflicts {
            rgba((palette.warning << 8) | 0x12)
        } else {
            rgb(palette.surface_elevated)
        })
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                .font_weight(FontWeight(600.))
                .text_color(rgb(palette.text))
                .child(t!(
                    "settings.syncV3PreviewCounts",
                    resources = props.summary.resources,
                    conflicts = conflicts.len()
                )),
        );
    if props.summary.local_edits > 0 {
        summary_bar = summary_bar.child(
            div()
                .px_2()
                .py(px(2.))
                .rounded(radius::SMALL)
                .bg(rgb(palette.row_style().selected))
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .font_weight(FontWeight(500.))
                .text_color(rgb(palette.link))
                .child(t!(
                    "settings.syncLocalEdits",
                    count = props.summary.local_edits
                )),
        );
    }
    content = content.child(summary_bar);

    let changed: Vec<_> = props
        .summary
        .categories
        .iter()
        .filter(|category| {
            category.added
                + category.modified
                + category.deleted
                + category.deferred
                + category.conflicts
                > 0
        })
        .collect();
    if !changed.is_empty() {
        let mut category_list = div()
            .rounded(radius::CONTROL)
            .border_1()
            .border_color(rgba(palette.card_border_rgba()))
            .bg(rgb(palette.surface_elevated))
            .overflow_hidden()
            .flex()
            .flex_col();
        for (idx, category) in changed.iter().enumerate() {
            let mut chips = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_1p5()
                .flex_none();
            if category.added > 0 {
                chips = chips.child(preview_delta_chip(
                    palette.success,
                    format!("+{}", category.added),
                ));
            }
            if category.modified > 0 {
                chips = chips.child(preview_delta_chip(
                    palette.link,
                    format!("~{}", category.modified),
                ));
            }
            if category.deleted > 0 {
                chips = chips.child(preview_delta_chip(
                    palette.danger,
                    format!("−{}", category.deleted),
                ));
            }
            if category.deferred > 0 {
                chips = chips.child(preview_delta_chip(
                    palette.text_muted,
                    format!("⏸ {}", category.deferred),
                ));
            }
            if category.conflicts > 0 {
                chips = chips.child(preview_delta_chip(
                    palette.warning,
                    format!("!{}", category.conflicts),
                ));
            }
            category_list = category_list.child(
                div()
                    .px_3()
                    .py_2()
                    .when(idx > 0, |row| {
                        row.border_t_1()
                            .border_color(rgba(palette.divider_border_rgba()))
                    })
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .font_weight(FontWeight(500.))
                            .text_color(rgb(palette.text))
                            .child(category.label.clone()),
                    )
                    .child(chips),
            );
        }
        content = content.child(
            div()
                .flex()
                .flex_col()
                .gap_1p5()
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(if props.summary.can_restore {
                            t!("settings.syncRestoreHint")
                        } else {
                            t!("settings.syncLocalChanges")
                        }),
                )
                .child(category_list),
        );
    }
    if props.summary.browser_upgrade {
        content = content.child(
            div()
                .rounded(radius::CONTROL)
                .border_1()
                .border_color(rgba(palette.card_border_rgba()))
                .bg(rgb(palette.surface_elevated))
                .px_3()
                .py_2()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text_muted))
                .child(t!("settings.syncBrowserUpgradeNotice")),
        );
    }
    if props.summary.migration {
        content = content.child(
            div()
                .rounded(radius::CONTROL)
                .border_1()
                .border_color(rgba((palette.primary << 8) | 0x44))
                .bg(rgb(palette.row_style().inactive))
                .px_3()
                .py_2()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text_muted))
                .child(t!("settings.syncV3MigrationNotice")),
        );
    }
    let mut query = "";
    if let Some((input, filter)) = &props.search {
        query = filter.trim();
        content = content.child(
            div()
                .w_full()
                .h(px(32.))
                .child(nyaterm_ui::NyaInput::new(input)),
        );
    }
    if !props.summary.needs_setup.is_empty() {
        let manage = props.on_action.clone();
        content = content
            .child(div().text_color(rgb(palette.warning)).child(t!(
                "settings.syncNeedsSetup",
                count = props.summary.needs_setup.len()
            )))
            .child(issue_list(
                "sync-setup",
                &props.summary.needs_setup,
                palette,
                query,
            ))
            .child(div().flex().child(settings_button(
                "sync-manage",
                t!("settings.syncSelectionTitle"),
                move |_, window, cx| manage(CloudSyncPreviewAction::Manage, window, cx),
            )));
    }
    if !props.summary.deferred.is_empty() {
        let mut deferred_box = div()
            .rounded(radius::CONTROL)
            .border_1()
            .border_color(rgba((palette.warning << 8) | 0x55))
            .bg(rgba((palette.warning << 8) | 0x10))
            .px_3()
            .py_2()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .font_weight(FontWeight(500.))
                    .text_color(rgb(palette.text))
                    .child(t!(
                        "settings.syncV3Deferred",
                        count = props.summary.deferred.len()
                    )),
            );
        let toggle = props.on_action.clone();
        deferred_box = deferred_box
            .child(issue_list(
                "sync-deferred",
                &props.summary.deferred_resources,
                palette,
                query,
            ))
            .child(div().flex().child(settings_button(
                "sync-technical",
                t!("remoteDesktop.rdpTechnicalDetails"),
                move |_, window, cx| toggle(CloudSyncPreviewAction::Technical, window, cx),
            )));
        if props.technical {
            deferred_box = deferred_box.child(issue_list(
                "sync-technical-fields",
                &props.summary.deferred,
                palette,
                query,
            ));
        }
        content = content.child(deferred_box);
    }

    if !conflicts.is_empty() {
        content = content.child(render_conflict_toolbar(&props, conflicts.len()));

        let total = conflicts.len();
        let on_toggle_details = props.on_action.clone();
        content = content.child(div().flex().child(settings_button(
            "sync-conflict-toggle-details",
            if props.rows_visible {
                t!("settings.syncConflictHideDetails").to_string()
            } else {
                t!("settings.syncConflictShowDetails", count = total).to_string()
            },
            move |_, window, cx| {
                on_toggle_details(CloudSyncPreviewAction::ToggleDetails, window, cx)
            },
        )));

        content = content.child(render_conflict_groups(&props, &groups));

        if props.rows_visible {
            content = content.child(render_conflict_rows(&props, list_max_height));
        }

        let staged_count = props.choices.len();
        if props.actions_enabled && staged_count > 0 {
            let on_apply_staged = props.on_action.clone();
            content = content.child(div().flex().child(settings_button(
                "sync-conflict-apply-staged",
                t!("settings.syncConflictApplyStaged", count = staged_count),
                move |_, window, cx| {
                    on_apply_staged(CloudSyncPreviewAction::ApplyStaged, window, cx)
                },
            )));
        }
    }

    let on_restore = props.on_action.clone();
    let on_apply = props.on_action.clone();
    let on_preview = props.on_action.clone();
    let on_cancel = props.on_action;
    let apply_label = if conflicts.is_empty() {
        t!("settings.syncV3Apply")
    } else {
        t!("settings.syncDeferAndApply", count = conflicts.len())
    };
    content = content.child(
        div()
            .pt_2()
            .border_t_1()
            .border_color(rgba(palette.divider_border_rgba()))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .when(props.summary.can_restore, |row| {
                row.child(
                    settings_button(
                        "sync-restore",
                        t!("settings.syncRestore"),
                        move |_, window, cx| {
                            on_restore(CloudSyncPreviewAction::Restore, window, cx)
                        },
                    )
                    .variant(nyaterm_ui::NyaButtonVariant::Primary)
                    .disabled(!props.actions_enabled),
                )
            })
            .child(
                settings_button("sync-v3-apply", apply_label, move |_, window, cx| {
                    on_apply(CloudSyncPreviewAction::ApplyPreview, window, cx)
                })
                .when(!props.summary.can_restore, |button| {
                    button.variant(nyaterm_ui::NyaButtonVariant::Primary)
                })
                .disabled(!props.actions_enabled || !props.choices.is_empty()),
            )
            .child(
                settings_button(
                    "sync-v3-preview",
                    t!("settings.syncRecheck"),
                    move |_, window, cx| on_preview(CloudSyncPreviewAction::RunPreview, window, cx),
                )
                .disabled(!props.actions_enabled),
            )
            .child(settings_button(
                "sync-v3-cancel",
                t!("common.cancel"),
                move |_, window, cx| on_cancel(CloudSyncPreviewAction::Cancel, window, cx),
            )),
    );
    content.into_any_element()
}

fn issue_list(id: &'static str, rows: &[String], palette: ThemePalette, query: &str) -> AnyElement {
    let rows: Vec<_> = rows
        .iter()
        .filter(|label| query.is_empty() || label.to_lowercase().contains(query))
        .cloned()
        .collect();
    if rows.is_empty() {
        return div().into_any_element();
    }
    let height = 26. * rows.len().min(6) as f32;
    gpui::uniform_list(id, rows.len(), move |range, _, _| {
        range
            .map(|index| {
                div()
                    .id((id, index))
                    .w_full()
                    .h(px(26.))
                    .truncate()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text))
                    .child(rows[index].clone())
                    .tooltip(full_text_tooltip(rows[index].clone()))
            })
            .collect()
    })
    .w_full()
    .h(px(height))
    .into_any_element()
}

fn preview_delta_chip(color: u32, text: String) -> gpui::Div {
    div()
        .px_1p5()
        .py(px(1.))
        .rounded(radius::SMALL)
        .bg(rgba((color << 8) | 0x1c))
        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
        .font_weight(FontWeight(600.))
        .text_color(rgb(color))
        .child(text)
}

fn render_conflict_toolbar(props: &CloudSyncPreviewProps<'_>, total: usize) -> gpui::Div {
    let palette = props.palette;
    let selected_count = props.selection.len();
    let staged_count = props.choices.len();
    let all_selected = selected_count == total;
    let on_select_all = props.on_action.clone();

    let mut toolbar = div().flex().flex_wrap().items_center().gap_2();
    toolbar = toolbar.child(
        NyaCheckbox::new("sync-conflict-select-all")
            .label(t!("settings.syncConflictSelectAll"))
            .checked(all_selected)
            .indeterminate(selected_count > 0 && !all_selected)
            .on_click(move |checked: &bool, window, cx| {
                on_select_all(
                    CloudSyncPreviewAction::SelectAll(*checked, total),
                    window,
                    cx,
                )
            }),
    );
    if props.actions_enabled {
        let on_clear = props.on_action.clone();
        let on_local = props.on_action.clone();
        let on_remote = props.on_action.clone();
        toolbar = toolbar
            .child(settings_button(
                "sync-conflict-clear",
                t!("settings.syncConflictClearSelection"),
                move |_, window, cx| on_clear(CloudSyncPreviewAction::ClearSelection, window, cx),
            ))
            .child(settings_button(
                "sync-conflict-keep-local",
                t!("settings.syncConflictKeepLocal"),
                move |_, window, cx| on_local(CloudSyncPreviewAction::KeepLocal, window, cx),
            ))
            .child(settings_button(
                "sync-conflict-keep-remote",
                t!("settings.syncConflictKeepRemote"),
                move |_, window, cx| on_remote(CloudSyncPreviewAction::KeepRemote, window, cx),
            ));
    }
    toolbar.child(
        div().text_xs().text_color(rgb(palette.text_muted)).child(
            t!(
                "settings.syncConflictSelectionSummary",
                selected = selected_count,
                total = total,
                staged = staged_count
            )
            .to_string(),
        ),
    )
}

fn render_conflict_groups(
    props: &CloudSyncPreviewProps<'_>,
    groups: &[ConflictGroup<'_>],
) -> gpui::Div {
    let palette = props.palette;
    let mut group_section = div().flex().flex_col().gap_2();
    for (group_index, group) in groups.iter().enumerate() {
        let member_indices: Vec<usize> = group.conflicts.iter().map(|c| c.index).collect();
        let member_fields = group_tooltip_fields(group.conflicts.iter().map(|c| &c.field));
        let member_count = member_indices.len();
        let all_members = member_indices
            .iter()
            .all(|index| props.selection.contains(index));
        let on_toggle_group = props.on_action.clone();
        let mut card = div()
            .border_t_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.surface))
            .p_2()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        NyaCheckbox::new(format!("sync-conflict-group-{group_index}"))
                            .label(t!("settings.syncConflictSelectGroup"))
                            .checked(all_members)
                            .on_click(move |checked: &bool, window, cx| {
                                on_toggle_group(
                                    CloudSyncPreviewAction::ToggleGroup(
                                        member_indices.clone(),
                                        *checked,
                                    ),
                                    window,
                                    cx,
                                )
                            }),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!(
                                "sync-conflict-group-fields-{group_index}"
                            )))
                            .text_xs()
                            .child(
                                t!(
                                    "settings.syncConflictGroupTitle",
                                    group = group_index + 1,
                                    count = member_count
                                )
                                .to_string(),
                            )
                            .tooltip(group_fields_tooltip(
                                member_fields,
                                props.code_font_family.clone(),
                            )),
                    ),
            );
        for (candidate_index, label) in group.choices.iter().enumerate() {
            let selected_id = &group.candidate_ids[candidate_index];
            let members = group
                .conflicts
                .iter()
                .filter_map(|conflict| {
                    conflict
                        .candidate_ids
                        .iter()
                        .position(|id| id == selected_id)
                        .map(|candidate| (conflict.index, candidate))
                })
                .collect::<Vec<_>>();
            let on_apply_group = props.on_action.clone();
            card = card.child(
                div()
                    .id(SharedString::from(format!(
                        "sync-conflict-group-row-{group_index}-{candidate_index}"
                    )))
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(radius::CONTROL)
                    .px_1()
                    .hover(|style| style.bg(rgb(palette.hover)))
                    .child(
                        div()
                            .id(SharedString::from(format!(
                                "sync-conflict-group-value-{group_index}-{candidate_index}"
                            )))
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_xs()
                            .text_color(rgb(palette.text_muted))
                            .child(format!(
                                "{} · {}",
                                truncated(label, CANDIDATE_CHARS),
                                group
                                    .conflicts
                                    .iter()
                                    .find_map(|conflict| {
                                        conflict
                                            .candidate_ids
                                            .iter()
                                            .position(|id| id == selected_id)
                                            .map(|index| candidate_source(conflict, index))
                                    })
                                    .unwrap_or_default()
                            ))
                            .tooltip(full_text_tooltip(label.clone())),
                    )
                    .child(settings_button(
                        format!("sync-conflict-group-{group_index}-{candidate_index}"),
                        t!("settings.syncConflictApplyGroupChoice"),
                        move |_, window, cx| {
                            on_apply_group(
                                CloudSyncPreviewAction::ApplyGroupChoice(members.clone()),
                                window,
                                cx,
                            )
                        },
                    )),
            );
        }
        group_section = group_section.child(card);
    }
    group_section
}

fn render_conflict_rows(
    props: &CloudSyncPreviewProps<'_>,
    list_max_height: gpui::Pixels,
) -> gpui::Div {
    let palette = props.palette;
    let mut rows = div().flex().flex_col().gap_2();
    for conflict in &props.summary.conflicts {
        let index = conflict.index;
        let staged = props.choices.get(&index).copied();
        let on_row_check = props.on_action.clone();
        let mut row = div()
            .rounded(radius::CONTROL)
            .border_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.surface))
            .p_2()
            .flex()
            .flex_col()
            .gap_1();
        if props.selection.contains(&index) {
            row = row.border_color(rgb(palette.accent));
        }
        row = row.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    NyaCheckbox::new(format!("sync-conflict-row-{index}"))
                        .checked(props.selection.contains(&index))
                        .on_click(move |checked: &bool, window, cx| {
                            on_row_check(
                                CloudSyncPreviewAction::ToggleRow(index, *checked),
                                window,
                                cx,
                            )
                        }),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("sync-conflict-field-{index}")))
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_xs()
                        .font_family(props.code_font_family.clone())
                        .child(conflict.field.clone())
                        .tooltip(full_text_tooltip(conflict.field.clone())),
                ),
        );
        for (candidate_index, label) in conflict.choices.iter().enumerate() {
            let staged_mark = if staged == Some(candidate_index) {
                "✓ "
            } else {
                ""
            };
            let on_choice = props.on_action.clone();
            row = row.child(settings_button(
                format!("sync-conflict-choice-{index}-{candidate_index}"),
                format!(
                    "{staged_mark}{} · {}",
                    truncated(label, CANDIDATE_CHARS),
                    candidate_source(conflict, candidate_index)
                ),
                move |_, window, cx| {
                    on_choice(
                        CloudSyncPreviewAction::ToggleRowChoice(index, candidate_index),
                        window,
                        cx,
                    )
                },
            ));
        }
        rows = rows.child(row);
    }
    div()
        .debug_selector(|| "cloud-sync-conflict-scroll".to_string())
        .max_h(list_max_height)
        .child(
            div()
                .max_h(list_max_height)
                .overflow_y_scrollbar()
                .child(rows),
        )
}

#[cfg(test)]
mod tests {
    use crate::sections::cloud_sync_preview::{
        GROUP_TOOLTIP_FIELDS, SyncConflictView, conflict_signature, group_conflicts,
        group_tooltip_fields, truncated,
    };

    fn conflict(index: usize, field: &str, choices: &[&str]) -> SyncConflictView {
        SyncConflictView {
            index,
            field: field.to_string(),
            choices: choices.iter().map(|c| (*c).to_string()).collect(),
            candidate_ids: choices.iter().map(|c| (*c).to_string()).collect(),
            operation_ids: choices.iter().map(|c| (*c).to_string()).collect(),
            local_candidate: None,
        }
    }

    #[test]
    fn equal_display_labels_do_not_merge_distinct_values() {
        let label = "x".repeat(160);
        let first = conflict(0, "first", &[&label, "other"]);
        let mut second = conflict(1, "second", &[&label, "other"]);
        second.candidate_ids[0].push_str("-different");
        assert_eq!(group_conflicts(&[first, second]).len(), 2);
    }

    #[test]
    fn reordered_candidates_group_by_value_and_stale_operations_reset_selection() {
        let first = conflict(0, "first", &["one", "two"]);
        let mut second = conflict(1, "second", &["two", "one"]);
        let conflicts = [first.clone(), second.clone()];
        let groups = group_conflicts(&conflicts);
        assert_eq!(groups.len(), 1);
        assert_eq!(
            groups[0].conflicts[1]
                .candidate_ids
                .iter()
                .position(|id| id == &groups[0].candidate_ids[0]),
            Some(1)
        );
        let signature = conflict_signature(&[first.clone(), second.clone()]);
        second.operation_ids[0] = "new operation for the same value".into();
        assert_ne!(signature, conflict_signature(&[first, second]));
    }

    #[test]
    fn many_distinct_groups_borrow_rows_and_keep_first_seen_order() {
        let mut conflicts: Vec<_> = (0..256)
            .map(|index| conflict(index, "field", &["shared", &index.to_string()]))
            .collect();
        conflicts.push(conflict(256, "last", &["7", "shared", "7"]));
        let groups = group_conflicts(&conflicts);
        assert_eq!(groups.len(), 256);
        for (index, group) in groups.iter().enumerate() {
            assert!(std::ptr::eq(group.conflicts[0], &conflicts[index]));
            assert!(std::ptr::eq(
                group.choices,
                conflicts[index].choices.as_slice()
            ));
            assert_eq!(group.candidate_ids[0], "shared");
        }
        assert!(std::ptr::eq(groups[7].conflicts[1], &conflicts[256]));
    }

    #[test]
    fn identical_candidate_sets_collapse_into_one_group() {
        let conflicts = vec![
            conflict(0, "connection / a / terminal", &["one", "two"]),
            conflict(1, "connection / b / terminal", &["one", "two"]),
            conflict(2, "connection / c / name", &["three"]),
            conflict(3, "connection / d / name", &["one", "two"]),
        ];
        let groups = group_conflicts(&conflicts);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].choices, vec!["one", "two"]);
        assert_eq!(
            groups[0]
                .conflicts
                .iter()
                .map(|c| c.index)
                .collect::<Vec<_>>(),
            vec![0, 1, 3]
        );
        assert_eq!(groups[1].choices, vec!["three"]);
    }

    #[test]
    fn signature_changes_when_conflicts_or_choices_change() {
        let base = vec![conflict(0, "connection / a / name", &["one", "two"])];
        let same = vec![conflict(7, "connection / a / name", &["one", "two"])];
        let different_choices = vec![conflict(0, "connection / a / name", &["one", "three"])];
        let removed = vec![];
        assert_eq!(conflict_signature(&base), conflict_signature(&same));
        assert_ne!(
            conflict_signature(&base),
            conflict_signature(&different_choices)
        );
        assert_ne!(conflict_signature(&base), conflict_signature(&removed));
    }

    #[test]
    fn truncation_keeps_short_values_and_marks_cut_ones() {
        assert_eq!(truncated("abc", 10), "abc");
        let cut = truncated("abcdef", 3);
        assert!(cut.starts_with("abc"));
        assert!(cut.ends_with('…'));
    }

    #[test]
    fn group_tooltip_lists_a_head_and_counts_the_remaining_fields() {
        let fields: Vec<String> = (0..20)
            .map(|index| format!("connection / {index} / terminal"))
            .collect();
        let (listed, remaining) = group_tooltip_fields(&fields);
        assert_eq!(listed.len(), GROUP_TOOLTIP_FIELDS);
        assert_eq!(remaining, 20 - GROUP_TOOLTIP_FIELDS);
        assert_eq!(listed[0], "connection / 0 / terminal");

        let (listed, remaining) = group_tooltip_fields(&fields[..3]);
        assert_eq!(listed.len(), 3);
        assert_eq!(remaining, 0);
    }
}
