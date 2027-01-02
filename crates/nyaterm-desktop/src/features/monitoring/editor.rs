use nyaterm_ui::visual::radius;
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use gpui::{
    AnyElement, Context, FontWeight, IntoElement, ParentElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px, rgb, svg, uniform_list,
};
use nyaterm_core::{
    ConnectionType, SavedConnection, collect_descendant_group_ids, is_ungrouped_connection,
};
use nyaterm_i18n::t;
use nyaterm_ui::icons::resolve_connection_icon;
use nyaterm_ui::{
    NyaButton, NyaButtonVariant, NyaDialog, NyaDialogFooter, NyaDialogWindowExt as _, NyaInput,
    NyaNumberInput, NyaScrollable, NyaSearchInput, NyaSelect, ThemePalette,
};

use crate::features::NyaTermApp;
use crate::features::monitoring::{
    LOCAL_TARGET_ID, MonitoringDraft, MonitoringNameValidation, UNGROUPED_FILTER_VALUE,
    connection_group_label,
};

const INTERVAL_PRESETS: [u32; 4] = [2, 5, 10, 30];
use nyaterm_remote_monitor_gpui::dashboard::editor::{
    HostAction, HostHandler, HostPresentation, HostSelectorRow, editor_layout, metric_toggle_card,
    render_host_selector_row,
};
impl NyaTermApp {
    pub(in crate::features) fn open_new_monitoring_dashboard_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let groups = self.connection_state.groups().to_vec();
        self.monitoring.begin_new(&groups, cx);
        self.present_monitoring_editor_dialog(false, window, cx);
    }

    pub(in crate::features) fn open_edit_monitoring_dashboard_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let groups = self.connection_state.groups().to_vec();
        if !self.monitoring.begin_edit(&groups, cx) {
            return;
        }
        self.present_monitoring_editor_dialog(true, window, cx);
    }

    fn present_monitoring_editor_dialog(
        &mut self,
        is_editing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.monitoring.name_input.read(cx).focus_handle(), cx);
        let title = if is_editing {
            t!("monitoring.editTitle")
        } else {
            t!("monitoring.newTitle")
        }
        .to_string();

        let content = self.reactive_dialog_content(
            |app, window, cx| app.render_monitoring_editor_modal_body(window, cx),
            cx,
        );
        let footer = self.reactive_dialog_content(
            |app, _, cx| app.render_monitoring_editor_modal_footer(cx),
            cx,
        );

        let app = cx.entity();
        let cancel_label = t!("common.cancel").to_string();
        let save_label = t!("monitoring.save").to_string();

        window.open_nya_dialog(cx, move |dialog, window, _| {
            let submit_app = app.clone();
            let cancel_app = app.clone();
            let dialog_width = (f32::from(window.viewport_size().width) - 40.).clamp(380., 880.);
            NyaDialog::confirm_with_footer(
                dialog
                    .title(title.clone())
                    .width(dialog_width)
                    .overlay_closable(false)
                    .close_button(true),
                NyaDialogFooter::new(cancel_label.clone(), save_label.clone()),
                footer.clone(),
            )
            .content(content.clone())
            .on_ok(move |_, _, cx| {
                submit_app.update(cx, |app, cx| app.try_submit_monitoring_dashboard(cx))
            })
            .on_cancel(move |_, _, cx| {
                cancel_app.update(cx, |app, cx| {
                    app.monitoring.cancel_edit(cx);
                    true
                })
            })
        });
        cx.notify();
    }

    fn render_monitoring_editor_modal_footer(&self, _cx: &mut Context<Self>) -> AnyElement {
        let palette = self.theme_palette();
        let Some(draft) = self.monitoring.draft.as_ref() else {
            return NyaDialogFooter::new(t!("common.cancel"), t!("monitoring.save"))
                .into_any_element();
        };
        let validation = self.monitoring.validate_draft_name(draft);
        let can_save = matches!(validation, MonitoringNameValidation::Valid);
        let summary_badge = div()
            .mr_auto()
            .flex()
            .items_center()
            .gap_2()
            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
            .text_color(rgb(palette.text_muted))
            .child(t!(
                "monitoring.targetsSelected",
                count = draft.targets.len()
            ))
            .child("·")
            .child(t!("monitoring.secondsValue", value = draft.interval_secs));

        NyaDialogFooter::new(t!("common.cancel"), t!("monitoring.save"))
            .leading_action(summary_badge)
            .action_disabled(!can_save)
            .into_any_element()
    }

    fn render_monitoring_editor_modal_body(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(draft) = self.monitoring.draft.clone() else {
            return div().into_any_element();
        };
        let palette = self.theme_palette();
        let viewport_height = f32::from(window.viewport_size().height);
        let body_height = (viewport_height - 230.).clamp(340., 470.);
        let narrow = f32::from(window.viewport_size().width) < 720.;

        let left = self.render_editor_settings_column(&draft, palette, narrow, cx);
        let right = self.render_editor_hosts_column(&draft, palette, body_height, cx);

        editor_layout(
            narrow,
            body_height,
            left.into_any_element(),
            right.into_any_element(),
        )
    }
    fn render_editor_settings_column(
        &self,
        draft: &MonitoringDraft,
        palette: ThemePalette,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let validation = self.monitoring.validate_draft_name(draft);
        let name_error = match validation {
            MonitoringNameValidation::Valid => None,
            MonitoringNameValidation::Empty if self.monitoring.name_validation_attempted => {
                Some(t!("monitoring.nameRequired").to_string())
            }
            MonitoringNameValidation::Empty => None,
            MonitoringNameValidation::Duplicate => Some(t!("monitoring.duplicateName").to_string()),
        };

        div()
            .when(!narrow, |col| col.w(px(286.)).flex_none().h_full())
            .when(narrow, |col| col.w_full())
            .flex()
            .flex_col()
            .gap_4()
            .p_3p5()
            .rounded(radius::CARD)
            .border_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.surface))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .font_weight(FontWeight(600.))
                            .text_color(rgb(palette.text))
                            .child(t!("monitoring.dashboardName")),
                    )
                    .child(
                        div()
                            .h(px(34.))
                            .w_full()
                            .child(NyaInput::new(&self.monitoring.name_input)),
                    )
                    .when_some(name_error, |col, err| {
                        col.child(
                            div()
                                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                .text_color(rgb(0xfb7185))
                                .child(err),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                    .font_weight(FontWeight(600.))
                                    .text_color(rgb(palette.text))
                                    .child(t!("monitoring.samplingInterval")),
                            )
                            .child(
                                div()
                                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                    .text_color(rgb(palette.text_dimmed))
                                    .child("1–60s"),
                            ),
                    )
                    .child(
                        div()
                            .h(px(34.))
                            .w_full()
                            .child(NyaNumberInput::new(&self.monitoring.interval_input)),
                    )
                    .child(div().flex().flex_wrap().gap_1p5().children(
                        INTERVAL_PRESETS.into_iter().map(|secs| {
                            let selected = draft.interval_secs == secs;
                            NyaButton::new(
                                format!("monitoring-interval-preset-{secs}"),
                                format!("{secs}s"),
                            )
                            .small()
                            .variant(NyaButtonVariant::Ghost)
                            .selected(selected)
                            .on_click(cx.listener(
                                move |app, _, _, cx| {
                                    app.monitoring.set_draft_interval(secs, cx);
                                },
                            ))
                        }),
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .font_weight(FontWeight(600.))
                            .text_color(rgb(palette.text))
                            .child(t!("monitoring.optionalMetrics")),
                    )
                    .child(metric_toggle_card(
                        palette,
                        "monitor-toggle-gpu",
                        "icons/gpu.svg",
                        t!("monitoring.gpu"),
                        t!("monitoring.gpuHint"),
                        draft.gpu,
                        cx.listener(|app, _, _, cx| {
                            if let Some(draft) = app.monitoring.draft.as_mut() {
                                draft.gpu = !draft.gpu;
                            }
                            cx.notify();
                        }),
                    ))
                    .child(metric_toggle_card(
                        palette,
                        "monitor-toggle-npu",
                        "icons/npu.svg",
                        t!("monitoring.npu"),
                        t!("monitoring.npuHint"),
                        draft.npu,
                        cx.listener(|app, _, _, cx| {
                            if let Some(draft) = app.monitoring.draft.as_mut() {
                                draft.npu = !draft.npu;
                            }
                            cx.notify();
                        }),
                    )),
            )
            .child(
                div()
                    .mt_auto()
                    .pt_2()
                    .border_t_1()
                    .border_color(rgb(palette.border))
                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                    .text_color(rgb(palette.text_dimmed))
                    .child(t!("monitoring.baseMetricsHint")),
            )
    }

    fn render_editor_hosts_column(
        &self,
        draft: &MonitoringDraft,
        palette: ThemePalette,
        body_height: f32,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let selected_ids: HashSet<&str> = draft
            .targets
            .iter()
            .map(|target| target.connection_id.as_str())
            .collect();
        let local_checked = selected_ids.contains(LOCAL_TARGET_ID);
        let local_available = self.session.active_is_local_pty();
        let query = self.monitoring.target_query.trim().to_lowercase();
        let groups = self.connection_state.groups();
        let ungrouped_label = t!("monitoring.ungrouped").into_owned();
        let group_filter = self.monitoring.selected_group_filter.as_deref();
        let allowed_group_ids: Option<HashSet<String>> = match group_filter {
            None | Some("") | Some(UNGROUPED_FILTER_VALUE) => None,
            Some(group_id) => Some(collect_descendant_group_ids(groups, Some(group_id))),
        };

        let ssh_connections: Vec<&SavedConnection> = self
            .connection_state
            .connections()
            .iter()
            .filter(|conn| matches!(conn.config, ConnectionType::Ssh { .. }))
            .collect();

        let matching_connections: Vec<&SavedConnection> = ssh_connections
            .iter()
            .copied()
            .filter(|connection| {
                let in_group = match group_filter {
                    None | Some("") => true,
                    Some(UNGROUPED_FILTER_VALUE) => is_ungrouped_connection(connection, groups),
                    Some(_) => connection.group_id.as_deref().is_some_and(|gid| {
                        allowed_group_ids
                            .as_ref()
                            .is_some_and(|set| set.contains(gid))
                    }),
                };
                if !in_group {
                    return false;
                }
                if self.monitoring.show_selected_targets
                    && !selected_ids.contains(connection.id.as_str())
                {
                    return false;
                }
                if query.is_empty() {
                    return true;
                }
                let group_label = connection_group_label(
                    groups,
                    connection.group_id.as_deref(),
                    &ungrouped_label,
                );
                let search_text = format!(
                    "{} {} {} {}",
                    connection.name,
                    connection.endpoint(),
                    group_label,
                    connection.description.as_deref().unwrap_or_default()
                )
                .to_lowercase();
                search_text.contains(&query)
            })
            .collect();

        let matching_targets: Vec<(String, String)> = matching_connections
            .iter()
            .map(|conn| (conn.id.clone(), conn.name.clone()))
            .collect();
        let all_matching_selected = !matching_targets.is_empty()
            && matching_targets
                .iter()
                .all(|(id, _)| selected_ids.contains(id.as_str()));

        let available_ssh_ids: HashSet<&str> =
            ssh_connections.iter().map(|c| c.id.as_str()).collect();

        let mut rows: Vec<HostSelectorRow> = Vec::new();

        // Pinned local shell target at top when unfiltered or matching query.
        let show_local = group_filter.is_none_or(str::is_empty)
            && (!self.monitoring.show_selected_targets || local_checked)
            && (query.is_empty()
                || t!("monitoring.localShell")
                    .to_lowercase()
                    .contains(query.as_str())
                || "local".contains(query.as_str()));
        if show_local && (local_available || local_checked) {
            rows.push(HostSelectorRow::Local {
                checked: local_checked,
                available: local_available,
            });
        }

        // Missing/deleted connections still referenced by this draft.
        for target in &draft.targets {
            if target.connection_id != LOCAL_TARGET_ID
                && !available_ssh_ids.contains(target.connection_id.as_str())
            {
                let label = if target.name_hint.trim().is_empty() {
                    target.connection_id.clone()
                } else {
                    target.name_hint.clone()
                };
                rows.push(HostSelectorRow::Missing {
                    id: target.connection_id.clone(),
                    label,
                });
            }
        }

        let has_group_filter = group_filter.is_some_and(|filter| !filter.is_empty());
        if has_group_filter {
            // When a specific group is selected in the filter dropdown, list its
            // matching connections directly instead of wrapping them in another group row.
            for conn in &matching_connections {
                rows.push(HostSelectorRow::Host {
                    connection: HostPresentation {
                        id: conn.id.clone(),
                        name: conn.name.clone(),
                        endpoint: conn.endpoint(),
                        icon: resolve_connection_icon(conn.icon.as_deref(), conn.kind_label()),
                        custom_icon: conn
                            .icon
                            .as_ref()
                            .and_then(|id| self.connection_state.custom_icons.images.get(id))
                            .cloned(),
                    },
                    checked: selected_ids.contains(conn.id.as_str()),
                    indented: false,
                });
            }
        } else {
            // Group matching SSH connections cleanly by their resolved group path.
            let mut grouped: BTreeMap<(bool, String), Vec<&SavedConnection>> = BTreeMap::new();
            for conn in &matching_connections {
                let is_ungrouped = is_ungrouped_connection(conn, groups);
                let label =
                    connection_group_label(groups, conn.group_id.as_deref(), &ungrouped_label);
                // Put named groups before "Ungrouped".
                grouped.entry((is_ungrouped, label)).or_default().push(conn);
            }

            for ((is_ungrouped, group_label), conns) in grouped {
                let group_key = if is_ungrouped {
                    UNGROUPED_FILTER_VALUE.to_string()
                } else {
                    format!("group:{group_label}")
                };
                let collapsed = self.monitoring.is_group_collapsed(&group_key);
                let selected_in_group = conns
                    .iter()
                    .filter(|c| selected_ids.contains(c.id.as_str()))
                    .count();
                let group_targets: Vec<(String, String)> = conns
                    .iter()
                    .map(|c| (c.id.clone(), c.name.clone()))
                    .collect();
                rows.push(HostSelectorRow::GroupHeader {
                    group_key,
                    label: group_label,
                    total: conns.len(),
                    selected: selected_in_group,
                    collapsed,
                    targets: group_targets,
                });
                if !collapsed {
                    for conn in conns {
                        rows.push(HostSelectorRow::Host {
                            connection: HostPresentation {
                                id: conn.id.clone(),
                                name: conn.name.clone(),
                                endpoint: conn.endpoint(),
                                icon: resolve_connection_icon(
                                    conn.icon.as_deref(),
                                    conn.kind_label(),
                                ),
                                custom_icon: conn
                                    .icon
                                    .as_ref()
                                    .and_then(|id| {
                                        self.connection_state.custom_icons.images.get(id)
                                    })
                                    .cloned(),
                            },
                            checked: selected_ids.contains(conn.id.as_str()),
                            indented: true,
                        });
                    }
                }
            }
        }

        let total_matching_hosts = matching_connections.len();
        let select_targets = matching_targets.clone();
        let clear_targets = matching_targets;
        let (pill_bg, pill_border, pill_fg) = palette.tinted_surface(palette.primary, 0.14);

        let rows_arc: Arc<[HostSelectorRow]> = rows.into();
        let list_rows = rows_arc.clone();
        let scroll = self.monitoring.editor_host_scroll.clone();
        let weak = cx.weak_entity();
        let handler: HostHandler = std::rc::Rc::new(move |action, cx| {
            let _ = weak.update(cx, |app, cx| {
                let state = &mut app.monitoring;
                if state.draft.is_none() {
                    return;
                }
                match action {
                    HostAction::Local(value) => state.toggle_local_target(value),
                    HostAction::Remove(id) => state.remove_target(&id),
                    HostAction::Fold(id) => state.toggle_group_collapsed(&id),
                    HostAction::Group(targets, value) => {
                        state.set_target_selection(&targets, value)
                    }
                    HostAction::Select(id, name, value) => {
                        state.set_single_target(&id, &name, value)
                    }
                }
                cx.notify();
            });
        });
        let list = uniform_list(
            "monitoring-editor-host-rows",
            list_rows.len(),
            move |range: std::ops::Range<usize>, _, _| {
                range
                    .filter_map(|idx| list_rows.get(idx))
                    .map(|row| render_host_selector_row(palette, row, &handler))
                    .collect::<Vec<_>>()
            },
        )
        .w_full()
        .flex_1()
        .min_h_0()
        .track_scroll(&scroll);

        div()
            .flex_1()
            .min_w_0()
            .min_h(px(body_height.min(320.)))
            .flex()
            .flex_col()
            .gap_2p5()
            .p_3p5()
            .rounded(radius::CARD)
            .border_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.surface))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                svg()
                                    .path("icons/connections.svg")
                                    .size(px(15.))
                                    .text_color(rgb(palette.primary)),
                            )
                            .child(
                                div()
                                    .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                                    .font_weight(FontWeight(600.))
                                    .text_color(rgb(palette.text))
                                    .child(t!("monitoring.hosts")),
                            ),
                    )
                    .child(
                        div()
                            .h(px(22.))
                            .px_2p5()
                            .rounded_full()
                            .border_1()
                            .border_color(rgb(pill_border))
                            .bg(rgb(pill_bg))
                            .flex()
                            .items_center()
                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                            .font_weight(FontWeight(600.))
                            .text_color(rgb(pill_fg))
                            .child(t!(
                                "monitoring.targetsSelected",
                                count = draft.targets.len()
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
                            .w(px(172.))
                            .flex_none()
                            .child(NyaSelect::new(&self.monitoring.group_filter_select)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h(px(32.))
                            .child(NyaSearchInput::new(
                                "monitoring-target-search",
                                &self.monitoring.target_search_input,
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .child(
                                NyaButton::new(
                                    "monitoring-target-select-all",
                                    t!("monitoring.selectAll"),
                                )
                                .small()
                                .disabled(total_matching_hosts == 0 || all_matching_selected)
                                .on_click(cx.listener(
                                    move |app, _, _, cx| {
                                        app.monitoring.set_target_selection(&select_targets, true);
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                NyaButton::new(
                                    "monitoring-target-clear-all",
                                    t!("monitoring.clearSelection"),
                                )
                                .small()
                                .disabled(total_matching_hosts == 0)
                                .on_click(cx.listener(
                                    move |app, _, _, cx| {
                                        app.monitoring.set_target_selection(&clear_targets, false);
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                NyaButton::new(
                                    "monitoring-target-selected-only",
                                    t!("monitoring.selectedOnly"),
                                )
                                .small()
                                .variant(NyaButtonVariant::Ghost)
                                .selected(self.monitoring.show_selected_targets)
                                .on_click(cx.listener(
                                    |app, _, _, cx| {
                                        app.monitoring.toggle_selected_target_filter(cx);
                                    },
                                )),
                            ),
                    )
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                            .text_color(rgb(palette.text_dimmed))
                            .child(if total_matching_hosts == 0 {
                                t!("monitoring.noHostsFound")
                            } else {
                                t!("monitoring.hostsVisible", count = total_matching_hosts)
                            }),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .rounded(radius::CONTROL)
                    .border_1()
                    .border_color(rgb(palette.border))
                    .bg(rgb(palette.bg))
                    .flex()
                    .flex_col()
                    .when(rows_arc.is_empty(), |box_el| {
                        box_el.child(
                            div()
                                .flex_1()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                .text_color(rgb(palette.text_muted))
                                .child(t!("monitoring.noHostsFound")),
                        )
                    })
                    .when(!rows_arc.is_empty(), |box_el| {
                        box_el.child(list).vertical_scrollbar(&scroll)
                    }),
            )
    }
}
