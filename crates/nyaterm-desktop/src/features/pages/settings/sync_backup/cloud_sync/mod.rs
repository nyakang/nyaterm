use crate::features::pages::settings::global_search::item as settings_search_item;
use crate::features::pages::settings::{
    settings_preference_disclosure_row, settings_preference_row, settings_preference_rows,
    settings_preference_section, settings_preference_toggle_row,
};
use nyaterm_i18n::t;
use nyaterm_settings_gpui::sections::cloud_conflict::{ConflictCard, ConflictLayout};
use nyaterm_settings_gpui::{
    cloud_sync::provider_label,
    sections::cloud_history::{cloud_sync_status_dot_color, format_cloud_provider},
};
use nyaterm_ui::visual::radius;

use gpui::{
    AnyElement, App, ClickEvent, Context, FontWeight, IntoElement, SharedString, Window, div,
    prelude::*, px, rgb, rgba,
};

use crate::features::pages::settings::settings_button;
use crate::features::{
    formatting::format_history_timestamp_ms, pages::settings::panel::SettingsPanel,
    sync::CloudSyncLiveState,
};
use crate::models::{CloudSyncConflictState, CloudSyncInputField, SettingsTab};
use crate::theme::ThemePalette;

use super::super::{settings_form_section, settings_input_control, settings_switch_with_enabled};

mod preview;
mod providers;
pub(in crate::features) mod selection;
impl SettingsPanel {
    fn cloud_sync_input(
        &mut self,
        label: impl Into<SharedString>,
        field: CloudSyncInputField,
    ) -> AnyElement {
        let label: SharedString = label.into();
        let enabled = self.cloud_sync_form_enabled();

        let input_id = format!("cloud-sync.input.{}", field.input_key());
        let selector = format!("cloud-provider-field-{}", field.input_key());
        // These fields already receive their labels from the shared settings row.
        let input = if matches!(
            field,
            CloudSyncInputField::DeviceName | CloudSyncInputField::RemoteRoot
        ) {
            self.existing_text_input_box(input_id, false)
                .into_any_element()
        } else {
            self.existing_text_input_field(input_id, label, false)
                .into_any_element()
        };
        let field = if matches!(
            field,
            CloudSyncInputField::DeviceName | CloudSyncInputField::RemoteRoot
        ) {
            settings_input_control(input)
        } else {
            div().w_full().min_w_0().child(input)
        };
        field
            .debug_selector(move || selector.clone())
            .opacity(if enabled { 1.0 } else { 0.45 })
            .into_any_element()
    }

    fn cloud_sync_conflict_banner(
        &mut self,
        conflict: &std::sync::Arc<CloudSyncConflictState>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let reviewed = conflict.clone();
        let on_action = cx.listener(move |this, action, window, cx| {
            this.with_app(cx, |app, cx| {
                app.request_conflict_action(&reviewed, action, window, cx)
            });
        });
        ConflictCard {
            palette: self.theme_palette(),
            layout: ConflictLayout::Settings,
            preview: &conflict.preview,
            selected_revision: conflict.selected_revision.as_deref(),
            provider_label: format_cloud_provider(&conflict.preview.provider),
        }
        .render(
            format_history_timestamp_ms,
            |options| {
                self.select_control(
                    "cloud-conflict-branch",
                    options,
                    conflict.selected_revision.clone(),
                    self.cloud_sync_view().job_running,
                    cx,
                )
                .into_any_element()
            },
            on_action,
        )
    }

    pub(in crate::features) fn cloud_sync_settings_section(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let cloud = self.cloud_sync_view();
        let cloud_conflict = cloud.conflict.as_ref();
        let active_cloud_provider = cloud.provider_label_id.as_str();
        let form_enabled = self.cloud_sync_form_enabled();
        let cloud_sync_toggle_enabled = cloud.enabled || form_enabled;
        let auto_sync_enabled = form_enabled && cloud.enabled;
        let validation_key = cloud.validation_key;
        let empty = cloud.selection.is_empty();
        let settings_dirty = self.settings_draft_dirty();
        let action_block_message = if !form_enabled {
            None
        } else if settings_dirty {
            Some(t!("settings.applySettingsFirst"))
        } else {
            validation_key
                .filter(|_| cloud.enabled)
                .map(|key| t!(key))
                .or_else(|| empty.then(|| t!("settings.syncSelectAtLeastOne")))
        };
        let can_run_actions = self.sync_actions_enabled();
        let can_run_enabled_actions =
            can_run_actions && cloud.enabled && !cloud.selection.is_empty();
        let causal = cloud.causal;
        let sync_state_key = cloud.live_state.label_key();
        let sync_state_label = t!(sync_state_key);
        let sync_running = cloud.job_running;
        let sync_status_kind = match cloud.live_state {
            CloudSyncLiveState::Running
            | CloudSyncLiveState::Checking
            | CloudSyncLiveState::Applying => "running",
            CloudSyncLiveState::Success | CloudSyncLiveState::Current => "success",
            CloudSyncLiveState::Failed => "failed",
            CloudSyncLiveState::Conflict
            | CloudSyncLiveState::Preview
            | CloudSyncLiveState::Attention
            | CloudSyncLiveState::Unpublished
            | CloudSyncLiveState::Incomplete => "conflict",
            CloudSyncLiveState::Disabled => "disabled",
            CloudSyncLiveState::Idle => "idle",
        };
        let show_status_callout =
            !cloud.status.trim().is_empty() && cloud.status.trim() != sync_state_label.trim();
        let provider_label = provider_label(active_cloud_provider).to_string();
        let last_checked = cloud
            .last_checked_at_ms
            .map(format_history_timestamp_ms)
            .unwrap_or_else(|| t!("settings.never").to_string());
        let last_synced = cloud
            .last_synced_at_ms
            .map(format_history_timestamp_ms)
            .unwrap_or_else(|| t!("settings.never").to_string());
        let provider_fields = self.cloud_sync_provider_fields(active_cloud_provider, cx);
        let status_indicator = if sync_running {
            nyaterm_ui::chat::running_indicator("settings-cloud-sync-running", rgb(palette.link))
                .into_any_element()
        } else {
            div()
                .size(px(8.))
                .rounded_full()
                .flex_none()
                .bg(cloud_sync_status_dot_color(palette, sync_status_kind))
                .into_any_element()
        };
        let advanced_open = self.sync_advanced_open
            || matches!(
                cloud.live_state,
                CloudSyncLiveState::Failed | CloudSyncLiveState::Unpublished
            );

        div()
            .flex()
            .flex_col()
            .gap_6()
            .child(settings_search_item(
                "settings.manualSyncActions",
                settings_form_section(
                    palette,
                    Some(t!("settings.syncOverview")),
                    None,
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(settings_search_item(
                            "settings.enableCloudSync",
                            settings_preference_toggle_row(
                                palette,
                                self.content_width,
                                t!("settings.enableCloudSync"),
                                None,
                                div()
                                    .debug_selector(|| "cloud-sync-enabled-control".into())
                                    .child(settings_switch_with_enabled(
                                        palette,
                                        "cloud-sync-enabled",
                                        cloud.enabled,
                                        cloud_sync_toggle_enabled,
                                        cx.listener(|this, _, _, cx| {
                                            this.toggle_cloud_sync_enabled(cx);
                                        }),
                                    )),
                            )
                            .into_any_element(),
                            cx,
                        ))
                        .when(!form_enabled, |this| {
                            this.child(
                                div()
                                    .rounded(radius::CONTROL)
                                    .border_1()
                                    .border_color(rgb(palette.warning))
                                    .bg(rgba((palette.warning << 8) | 0x14))
                                    .p_3()
                                    .flex()
                                    .when(self.content_width < 620., |notice| {
                                        notice.flex_col().items_start()
                                    })
                                    .when(self.content_width >= 620., |notice| {
                                        notice.items_center()
                                    })
                                    .justify_between()
                                    .gap_3()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                            .text_color(rgb(palette.text_muted))
                                            .child(t!("settings.syncMasterPasswordMissingDesc")),
                                    )
                                    .child(settings_button(
                                        "cloud-open-security",
                                        t!("settings.openSecuritySettings"),
                                        cx.listener(|this, _, _, cx| {
                                            this.with_app(cx, |app, cx| {
                                                app.focus_settings_tab(SettingsTab::Security, cx);
                                            });
                                        }),
                                    )),
                            )
                        })
                        .when_some(action_block_message, |this, message| {
                            this.child(
                                div()
                                    .rounded(radius::CONTROL)
                                    .border_1()
                                    .border_color(rgb(palette.warning))
                                    .bg(rgba((palette.warning << 8) | 0x14))
                                    .px_3()
                                    .py_2()
                                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                    .text_color(rgb(palette.text_muted))
                                    .child(message),
                            )
                        })
                        .child(
                            div()
                                .pt_3()
                                .border_t_1()
                                .border_color(rgba(palette.divider_border_rgba()))
                                .grid()
                                .grid_cols(if self.content_width >= 460. { 2 } else { 1 })
                                .gap_2p5()
                                .child(cloud_sync_status_tile(
                                    palette,
                                    t!("settings.syncStatus"),
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .min_w_0()
                                        .child(status_indicator)
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                                                .font_weight(FontWeight(500.))
                                                .text_color(rgb(palette.text))
                                                .child(sync_state_label.to_string()),
                                        )
                                        .into_any_element(),
                                ))
                                .child(cloud_sync_status_tile(
                                    palette,
                                    t!("settings.syncProvider"),
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                                        .font_weight(FontWeight(500.))
                                        .text_color(rgb(palette.text))
                                        .child(provider_label)
                                        .into_any_element(),
                                ))
                                .child(cloud_sync_status_tile(
                                    palette,
                                    t!("settings.lastSyncCheck"),
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .font_family(
                                            nyaterm_ui::presentation::gpui_code_font_family(),
                                        )
                                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                        .text_color(rgb(palette.text))
                                        .child(last_checked)
                                        .into_any_element(),
                                ))
                                .child(cloud_sync_status_tile(
                                    palette,
                                    t!("settings.lastSyncAt"),
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .font_family(
                                            nyaterm_ui::presentation::gpui_code_font_family(),
                                        )
                                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                        .text_color(rgb(palette.text))
                                        .child(last_synced)
                                        .into_any_element(),
                                )),
                        )
                        .when(show_status_callout, |this| {
                            let (border_color, bg_color, text_color) = match cloud.live_state {
                                CloudSyncLiveState::Failed => (
                                    rgba((palette.danger << 8) | 0x66),
                                    rgba((palette.danger << 8) | 0x14),
                                    rgb(palette.danger),
                                ),
                                CloudSyncLiveState::Conflict
                                | CloudSyncLiveState::Attention
                                | CloudSyncLiveState::Unpublished => (
                                    rgba((palette.warning << 8) | 0x66),
                                    rgba((palette.warning << 8) | 0x14),
                                    rgb(palette.text),
                                ),
                                _ => (
                                    rgba(palette.card_border_rgba()),
                                    rgba((palette.surface_elevated << 8) | 0xff),
                                    rgb(palette.text_muted),
                                ),
                            };
                            this.child(
                                div()
                                    .min_w_0()
                                    .rounded(radius::CONTROL)
                                    .border_1()
                                    .border_color(border_color)
                                    .bg(bg_color)
                                    .px_3()
                                    .py_2()
                                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                    .line_height(nyaterm_ui::typography::UI_CAPTION_LINE)
                                    .text_color(text_color)
                                    .child(cloud.status.clone()),
                            )
                        })
                        .when(!causal, |section| {
                            section.child(
                                div()
                                    .pt_1()
                                    .flex()
                                    .flex_wrap()
                                    .gap_2()
                                    .child(cloud_sync_action_button(
                                        palette,
                                        "settings-provider-cloud-sync-push",
                                        t!("settings.syncPushNow"),
                                        can_run_enabled_actions,
                                        cx.listener(|this, _, window, cx| {
                                            this.prompt_provider_cloud_sync_push(window, cx);
                                        }),
                                    ))
                                    .when(
                                        nyaterm_core::cloud_sync::needs_gist_capacity_recovery(
                                            &cloud.provider,
                                            cloud.status.as_str(),
                                        ),
                                        |row| {
                                            row.child(cloud_sync_action_button(
                                                palette,
                                                "settings-provider-capacity-retry",
                                                t!("settings.syncCapacityRetry"),
                                                can_run_enabled_actions,
                                                cx.listener(|this, _, window, cx| {
                                                    this.prompt_provider_cloud_sync_push(window, cx)
                                                }),
                                            ))
                                        },
                                    )
                                    .child(cloud_sync_action_button(
                                        palette,
                                        "settings-provider-cloud-sync-pull",
                                        t!("settings.syncPullNow"),
                                        can_run_enabled_actions,
                                        cx.listener(|this, _, window, cx| {
                                            this.prompt_provider_cloud_sync_pull(window, cx);
                                        }),
                                    )),
                            )
                        }),
                )
                .into_any_element(),
                cx,
            ))
            .child(settings_search_item(
                "settings.syncConflictSection",
                settings_form_section(
                    palette,
                    Some(if causal {
                        t!("settings.syncPreviewTitle")
                    } else {
                        t!("settings.syncConflictSection")
                    }),
                    None,
                    if causal {
                        self.sync_preview.clone().into_any_element()
                    } else if let Some(conflict) = cloud_conflict {
                        self.cloud_sync_conflict_banner(conflict, cx)
                            .into_any_element()
                    } else {
                        div()
                            .px_4()
                            .py_5()
                            .text_center()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(t!("settings.noSyncConflict"))
                            .into_any_element()
                    },
                )
                .into_any_element(),
                cx,
            ))
            .child(settings_search_item(
                "settings.syncProviderConfig",
                settings_preference_section(
                    palette,
                    Some(t!("settings.syncProviderConfig")),
                    Some(t!("settings.syncProviderConfigDesc")),
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            settings_preference_rows(palette)
                                .child(settings_search_item(
                                    "settings.syncProvider",
                                    settings_preference_row(
                                        palette,
                                        self.content_width,
                                        t!("settings.syncProvider"),
                                        None,
                                        self.cloud_sync_provider_select(
                                            active_cloud_provider,
                                            form_enabled,
                                            cx,
                                        ),
                                    )
                                    .into_any_element(),
                                    cx,
                                ))
                                .child(settings_search_item(
                                    "settings.deviceName",
                                    settings_preference_row(
                                        palette,
                                        self.content_width,
                                        t!("settings.deviceName"),
                                        None,
                                        self.cloud_sync_input(
                                            t!("settings.deviceName"),
                                            CloudSyncInputField::DeviceName,
                                        ),
                                    )
                                    .into_any_element(),
                                    cx,
                                ))
                                .child(settings_search_item(
                                    "settings.remoteNamespace",
                                    settings_preference_row(
                                        palette,
                                        self.content_width,
                                        t!("settings.remoteNamespace"),
                                        None,
                                        self.cloud_sync_input(
                                            t!("settings.remoteNamespace"),
                                            CloudSyncInputField::RemoteRoot,
                                        ),
                                    )
                                    .into_any_element(),
                                    cx,
                                )),
                        )
                        .child(
                            div()
                                .mt_2()
                                .pt_4()
                                .border_t_1()
                                .border_color(rgba(palette.divider_border_rgba()))
                                .child(provider_fields),
                        )
                        .child(
                            div()
                                .mt_4()
                                .pt_3()
                                .pb_1()
                                .border_t_1()
                                .border_color(rgba(palette.divider_border_rgba()))
                                .flex()
                                .items_center()
                                .justify_end()
                                .gap_2()
                                .child(cloud_sync_action_button(
                                    palette,
                                    "settings-provider-cloud-sync-test",
                                    t!("settings.testConnection"),
                                    can_run_actions,
                                    cx.listener(|this, _, _, cx| {
                                        this.run_provider_cloud_sync_test(cx);
                                    }),
                                )),
                        ),
                )
                .into_any_element(),
                cx,
            ))
            .child(self.cloud_sync_selection_section(auto_sync_enabled, cx))
            .child(settings_search_item(
                "settings.autoSyncStrategy",
                settings_preference_section(
                    palette,
                    Some(t!("settings.autoSyncStrategy")),
                    None,
                    settings_preference_rows(palette)
                        .child(settings_search_item(
                            "settings.autoCheckOnStartup",
                            settings_preference_toggle_row(
                                palette,
                                self.content_width,
                                t!("settings.autoCheckOnStartup"),
                                None,
                                settings_switch_with_enabled(
                                    palette,
                                    "cloud-auto-check",
                                    cloud.auto_check_on_startup,
                                    auto_sync_enabled,
                                    cx.listener(|this, _, _, cx| {
                                        this.toggle_cloud_sync_auto_check(cx);
                                    }),
                                ),
                            )
                            .into_any_element(),
                            cx,
                        ))
                        .when(causal, |rows| {
                            let settings = &cloud;
                            let checked =
                                settings.auto_push_on_change && settings.auto_pull_remote_changes;
                            let mixed =
                                settings.auto_push_on_change != settings.auto_pull_remote_changes;
                            let row = settings_preference_toggle_row(
                                palette,
                                self.content_width,
                                t!("settings.syncAutomatic"),
                                Some(
                                    if mixed {
                                        t!("settings.syncMixed")
                                    } else {
                                        t!("settings.syncAutomaticHint")
                                    }
                                    .into(),
                                ),
                                settings_switch_with_enabled(
                                    palette,
                                    "cloud-auto-sync",
                                    checked,
                                    auto_sync_enabled,
                                    cx.listener(|this, _, _, cx| {
                                        this.toggle_cloud_sync_automatic(cx)
                                    }),
                                ),
                            );
                            rows.child(settings_search_item(
                                "settings.autoPushOnChange",
                                settings_search_item("settings.autoPullRemoteChanges", row, cx),
                                cx,
                            ))
                        })
                        .when(!causal, |rows| {
                            rows.child(settings_search_item(
                                "settings.autoPushOnChange",
                                settings_preference_toggle_row(
                                    palette,
                                    self.content_width,
                                    t!("settings.autoPushOnChange"),
                                    None,
                                    settings_switch_with_enabled(
                                        palette,
                                        "cloud-auto-push",
                                        cloud.auto_push_on_change,
                                        auto_sync_enabled,
                                        cx.listener(|this, _, _, cx| {
                                            this.toggle_cloud_sync_auto_push(cx);
                                        }),
                                    ),
                                )
                                .into_any_element(),
                                cx,
                            ))
                            .child(settings_search_item(
                                "settings.autoPullRemoteChanges",
                                settings_preference_toggle_row(
                                    palette,
                                    self.content_width,
                                    t!("settings.autoPullRemoteChanges"),
                                    None,
                                    settings_switch_with_enabled(
                                        palette,
                                        "cloud-auto-pull-remote-changes",
                                        cloud.auto_pull_remote_changes,
                                        auto_sync_enabled,
                                        cx.listener(|this, _, _, cx| {
                                            this.toggle_cloud_sync_auto_pull_remote_changes(cx);
                                        }),
                                    ),
                                )
                                .into_any_element(),
                                cx,
                            ))
                        })
                        .child(settings_search_item(
                            "settings.syncDebounceSeconds",
                            settings_preference_row(
                                palette,
                                self.content_width,
                                t!("settings.syncDebounceSeconds"),
                                None,
                                self.existing_number_input_box("cloud-sync.number.debounce"),
                            )
                            .into_any_element(),
                            cx,
                        )),
                )
                .into_any_element(),
                cx,
            ))
            .child(settings_preference_section(
                palette,
                None,
                None,
                div()
                    .flex()
                    .flex_col()
                    .child(
                        settings_preference_disclosure_row(
                            palette,
                            self.content_width,
                            "sync-advanced",
                            t!("settings.advanced").into(),
                            t!("settings.syncAdvancedDesc").into(),
                            advanced_open,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.sync_advanced_open = !this.sync_advanced_open;
                            cx.notify();
                        })),
                    )
                    .when(advanced_open, |section| {
                        section.child(
                            div()
                                .border_t_1()
                                .border_color(rgba(palette.divider_border_rgba()))
                                .child(settings_preference_toggle_row(
                                    palette,
                                    self.content_width,
                                    t!("settings.syncRepairScan"),
                                    Some(t!("settings.syncRepairScanDesc").into()),
                                    cloud_sync_action_button(
                                        palette,
                                        "settings-provider-cloud-sync-repair",
                                        t!("settings.syncRepairScan"),
                                        can_run_enabled_actions,
                                        cx.listener(|this, _, _, cx| {
                                            this.with_app(cx, |app, cx| {
                                                app.scan_cloud_sync_pointer_repair(cx);
                                            });
                                        }),
                                    ),
                                )),
                        )
                    }),
            ))
            .when_some(
                cloud.compatibility_repair_candidates.as_ref(),
                |page, candidates| {
                    page.child(settings_search_item(
                        "settings.syncPointerRepairCandidates",
                        settings_form_section(
                            palette,
                            Some(t!(
                                "settings.syncRepairMultipleCandidates",
                                count = candidates.len()
                            )),
                            None,
                            div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .children(candidates.iter().map(|candidate| {
                                    let pointer = &candidate.pointer;
                                    let revision = pointer.revision_id.clone();
                                    let label = format!(
                                        "{} · {} · {} · {} · {} bytes",
                                        pointer.revision_id,
                                        pointer.device_id,
                                        format_history_timestamp_ms(pointer.created_at_ms),
                                        pointer.payload_hash.chars().take(12).collect::<String>(),
                                        candidate.bytes
                                    );
                                    settings_button(
                                        format!("settings-sync-repair-{}", revision),
                                        label,
                                        cx.listener(move |this, _, _, cx| {
                                            this.with_app(cx, |app, cx| {
                                                app.repair_cloud_sync_pointer(revision.clone(), cx);
                                            });
                                        }),
                                    )
                                    .disabled(!can_run_enabled_actions)
                                })),
                        )
                        .into_any_element(),
                        cx,
                    ))
                },
            )
    }
}

fn cloud_sync_action_button(
    _palette: ThemePalette,
    id: &'static str,
    label: impl Into<SharedString>,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    settings_button(id, label, on_click).disabled(!enabled)
}

fn cloud_sync_status_tile(
    palette: ThemePalette,
    label: impl Into<SharedString>,
    value: AnyElement,
) -> impl IntoElement {
    let label: SharedString = label.into();
    div()
        .rounded(radius::CONTROL)
        .border_1()
        .border_color(rgba(palette.card_border_rgba()))
        .bg(rgb(palette.surface_elevated))
        .px_3()
        .py_2p5()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .font_weight(FontWeight(600.))
                .text_color(rgb(palette.text_muted))
                .child(label),
        )
        .child(value)
}
