use crate::features::pages::settings::global_search::item as settings_search_item;
use crate::features::pages::settings::settings_preference_toggle_row;
use crate::features::pages::settings::{
    settings_preference_row, settings_preference_rows, settings_preference_section,
};
use nyaterm_i18n::t;

use gpui::{
    AnyElement, App, ClickEvent, Context, FontWeight, IntoElement, SharedString, Window, div,
    prelude::*, rgb, rgba,
};
use nyaterm_core::CloudConflictKind;
use nyaterm_ui::NyaSelectOption;

use crate::features::pages::settings::settings_button;
use crate::features::sync::cloud_sync_validation_key;
use crate::features::{
    formatting::compact_id, formatting::configured_cloud_sync_provider,
    formatting::format_cloud_provider, formatting::format_history_timestamp_ms,
    pages::settings::panel::SettingsPanel, view_widgets::dialog_action_button,
};
use crate::models::{CloudSyncConflictState, CloudSyncInputField, SettingsTab};
use crate::theme::ThemePalette;

use super::super::{
    settings_form_row, settings_form_section, settings_input_control, settings_switch_with_enabled,
};

mod preview;
mod providers;
mod selection;
impl SettingsPanel {
    fn cloud_sync_provider_select(
        &mut self,
        active_provider: &str,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let options = [
            ("webdav", "WebDAV"),
            ("s3", "S3 Compatible"),
            ("gitee_snippet", "Gitee Snippet"),
            ("github_gist", "GitHub Gist"),
            ("google_drive", "Google Drive"),
            ("onedrive", "OneDrive"),
            ("aliyun_drive", "AliyunDrive"),
        ]
        .into_iter()
        .map(|(provider, label)| NyaSelectOption::new(provider, label))
        .collect();
        self.select_control(
            "cloud-provider-select",
            options,
            Some(active_provider.to_string()),
            !enabled,
            cx,
        )
        .into_any_element()
    }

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

    pub(in crate::features) fn cloud_sync_conflict_banner(
        &mut self,
        conflict: CloudSyncConflictState,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let provider_action = conflict.provider_action;
        let selected_revision = conflict.selected_revision.clone();
        let preview = conflict.preview.clone();
        let can_resolve = preview.local_content_hash.is_some();
        let can_pull = can_resolve && selected_revision.is_some();
        let options = crate::features::view_widgets::cloud_sync_conflict::branch_options(&conflict);
        let branch_select = self
            .select_control(
                "cloud-conflict-branch",
                options,
                selected_revision.clone(),
                self.cloud_sync.job_running(),
                cx,
            )
            .into_any_element();
        let branches = crate::features::view_widgets::cloud_sync_conflict::branch_details(
            &conflict,
            branch_select,
        );
        let remote_inconsistent = preview.kind == CloudConflictKind::RemoteInconsistent;
        let overwrite_blocked = preview.overwrite_blocked;
        let has_recovery_candidate = preview.recovery_revision.is_some();
        let local_hash = compact_id(&preview.local_payload_hash);
        let remote_revision = format!(
            "{} / {}",
            compact_id(&preview.remote_revision),
            format_history_timestamp_ms(preview.remote_created_at_ms)
        );
        let recovery_candidate = preview.recovery_revision.as_deref().map(|revision| {
            let hash = preview
                .recovery_payload_hash
                .as_deref()
                .map(compact_id)
                .unwrap_or_else(|| "unknown".to_string());
            let timestamp = preview
                .recovery_created_at_ms
                .map(format_history_timestamp_ms)
                .unwrap_or_else(|| "unknown".to_string());
            format!("{} / {hash} / {timestamp}", compact_id(revision))
        });

        div()
            .rounded_md()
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
                    .child(format_cloud_provider(&preview.provider)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        if remote_inconsistent && has_recovery_candidate && !can_pull {
                            settings_button(
                                "cloud-conflict-recover-current",
                                t!("settings.useCurrentRemoteSnapshot"),
                                cx.listener(move |this, _, window, cx| {
                                    this.prompt_cloud_sync_recover_current(
                                        provider_action,
                                        window,
                                        cx,
                                    );
                                }),
                            )
                            .into_any_element()
                        } else if remote_inconsistent && !can_pull {
                            // Nothing on the remote can be recovered: pulling would
                            // download the same unreadable payload, so the explicit
                            // overwrite below is the only action offered.
                            div().into_any_element()
                        } else if can_pull {
                            settings_button(
                                "cloud-conflict-force-pull",
                                t!("settings.downloadRemoteVersion"),
                                cx.listener(move |this, _, window, cx| {
                                    this.prompt_cloud_sync_force_pull(provider_action, window, cx);
                                }),
                            )
                            .into_any_element()
                        } else {
                            div()
                                .text_xs()
                                .child(t!("settings.syncChooseBranch"))
                                .into_any_element()
                        },
                    )
                    .when(!overwrite_blocked && can_resolve, |this| {
                        this.child(dialog_action_button(
                            palette,
                            "cloud-conflict-force-push",
                            t!("settings.uploadLocalVersion"),
                            false,
                            cx.listener(move |this, _, window, cx| {
                                this.prompt_cloud_sync_force_push(provider_action, window, cx);
                            }),
                        ))
                    }),
            )
            .when(overwrite_blocked, |this| {
                this.child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .line_height(gpui::rems(1.0))
                        .text_color(rgb(palette.warning))
                        .child(t!("settings.overwriteBlockedNotice")),
                )
            })
    }

    pub(in crate::features) fn cloud_sync_settings_section(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let cloud_conflict = self.cloud_sync.conflict().cloned();
        let active_cloud_provider = configured_cloud_sync_provider(self.cloud_sync.settings());
        let form_enabled = self.cloud_sync_form_enabled();
        let cloud_sync_toggle_enabled = self.cloud_sync.settings().enabled || form_enabled;
        let auto_sync_enabled = form_enabled && self.cloud_sync.settings().enabled;
        let validation_key = cloud_sync_validation_key(&self.cloud_sync.pending_settings());
        let empty = self.cloud_sync.settings().selection.is_empty();
        let settings_dirty = self.settings_draft_dirty();
        let action_block_message = if !form_enabled {
            None
        } else if settings_dirty {
            Some(t!("settings.applySettingsFirst"))
        } else {
            validation_key
                .filter(|_| self.cloud_sync.settings().enabled)
                .map(|key| t!(key))
                .or_else(|| empty.then(|| t!("settings.syncSelectAtLeastOne")))
        };
        let prompt_busy = self.settings.snapshot_password_prompt_active()
            || self.settings.config_path_prompt_active();
        let actions_busy = prompt_busy || self.cloud_sync.job_running();
        let can_run_actions =
            form_enabled && !settings_dirty && validation_key.is_none() && !actions_busy;
        let can_run_enabled_actions = can_run_actions
            && self.cloud_sync.settings().enabled
            && !self.cloud_sync.settings().selection.is_empty();
        let causal = crate::features::sync::uses_causal_sync(self.cloud_sync.settings());
        let sync_state_key = self.cloud_sync.live_state().label_key();
        let sync_running = self.cloud_sync.job_running();
        let current_operation = if sync_running {
            self.cloud_sync.status().to_string()
        } else {
            t!("settings.none").to_string()
        };
        let provider_label = cloud_sync_provider_label(&active_cloud_provider).to_string();
        let last_checked = self
            .cloud_sync
            .state()
            .last_checked_at_ms
            .map(format_history_timestamp_ms)
            .unwrap_or_else(|| t!("settings.never").to_string());
        let last_synced = self
            .cloud_sync
            .state()
            .last_synced_at_ms
            .map(format_history_timestamp_ms)
            .unwrap_or_else(|| t!("settings.never").to_string());
        let provider_fields = self.cloud_sync_provider_fields(&active_cloud_provider, cx);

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
                                        self.cloud_sync.settings().enabled,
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
                                    .rounded_md()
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
                                    .rounded_md()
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
                                .grid()
                                .grid_cols(2)
                                .gap_2()
                                .child(cloud_sync_status_item(
                                    palette,
                                    t!("settings.syncStatus"),
                                    t!(sync_state_key).to_string(),
                                ))
                                .child(cloud_sync_status_item(
                                    palette,
                                    t!("settings.syncProvider"),
                                    provider_label,
                                ))
                                .child(cloud_sync_status_item(
                                    palette,
                                    t!("settings.lastSyncCheck"),
                                    last_checked,
                                ))
                                .child(cloud_sync_status_item(
                                    palette,
                                    t!("settings.lastSyncAt"),
                                    last_synced,
                                ))
                                .child(cloud_sync_status_item(
                                    palette,
                                    t!("settings.currentOperation"),
                                    current_operation,
                                )),
                        )
                        .when(!self.cloud_sync.status().is_empty(), |this| {
                            this.child(
                                div()
                                    .min_w_0()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(rgb(palette.border))
                                    .bg(rgb(palette.surface_elevated))
                                    .px_3()
                                    .py_2()
                                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                    .text_color(rgb(palette.text_muted))
                                    .child(self.cloud_sync.status().to_string()),
                            )
                        })
                        .when(!causal, |section| {
                            section.child(
                                div()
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
                                            &self.cloud_sync.settings().provider,
                                            self.cloud_sync.status(),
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
                        self.cloud_sync_preview(can_run_enabled_actions, cx)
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
                    None,
                    div()
                        .flex()
                        .flex_col()
                        .gap_0()
                        .child(settings_search_item(
                            "settings.syncProvider",
                            settings_form_row(
                                palette,
                                t!("settings.syncProvider"),
                                None,
                                self.cloud_sync_provider_select(
                                    &active_cloud_provider,
                                    form_enabled,
                                    cx,
                                ),
                            )
                            .into_any_element(),
                            cx,
                        ))
                        .child(settings_search_item(
                            "settings.deviceName",
                            settings_form_row(
                                palette,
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
                            settings_form_row(
                                palette,
                                t!("settings.remoteNamespace"),
                                None,
                                self.cloud_sync_input(
                                    t!("settings.remoteNamespace"),
                                    CloudSyncInputField::RemoteRoot,
                                ),
                            )
                            .into_any_element(),
                            cx,
                        ))
                        .child(provider_fields)
                        .child(cloud_sync_action_button(
                            palette,
                            "settings-provider-cloud-sync-test",
                            t!("settings.testConnection"),
                            can_run_actions,
                            cx.listener(|this, _, _, cx| {
                                this.run_provider_cloud_sync_test(cx);
                            }),
                        )),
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
                                    self.cloud_sync.settings().auto_check_on_startup,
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
                            let settings = self.cloud_sync.settings();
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
                                        self.cloud_sync.settings().auto_push_on_change,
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
                                        self.cloud_sync.settings().auto_pull_remote_changes,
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
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(settings_button(
                        "sync-advanced",
                        t!("settings.advanced"),
                        cx.listener(|this, _, _, cx| {
                            this.sync_advanced_open = !this.sync_advanced_open;
                            cx.notify();
                        }),
                    ))
                    .when(
                        self.sync_advanced_open
                            || matches!(
                                self.cloud_sync.live_state(),
                                crate::features::sync::CloudSyncLiveState::Failed
                                    | crate::features::sync::CloudSyncLiveState::Unpublished
                            ),
                        |section| {
                            section.child(cloud_sync_action_button(
                                palette,
                                "settings-provider-cloud-sync-repair",
                                t!("settings.syncRepairScan"),
                                can_run_enabled_actions,
                                cx.listener(|this, _, _, cx| {
                                    this.with_app(cx, |app, cx| {
                                        app.scan_cloud_sync_pointer_repair(cx);
                                    });
                                }),
                            ))
                        },
                    ),
            )
            .when_some(
                self.cloud_sync.compatibility_repair_candidates.clone(),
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
                                    let pointer = candidate.pointer.clone();
                                    let revision = pointer.revision_id.clone();
                                    let label = format!(
                                        "{} · {} · {} · {} · {} bytes",
                                        pointer.revision_id,
                                        pointer.device_id,
                                        pointer.created_at_ms,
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

fn cloud_sync_conflict_stat(
    palette: crate::theme::ThemePalette,
    label: impl Into<SharedString>,
    value: String,
) -> impl IntoElement {
    let label: SharedString = label.into();
    div()
        .min_w_0()
        .rounded_md()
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
                .font_family(crate::features::shell::gpui_code_font_family())
                .text_xs()
                .text_color(rgb(palette.text))
                .child(value),
        )
}

fn cloud_sync_provider_label(provider: &str) -> &'static str {
    match provider {
        "webdav" => "WebDAV",
        "s3" => "S3 Compatible",
        "gitee_snippet" => "Gitee Snippet",
        "github_gist" => "GitHub Gist",
        "google_drive" => "Google Drive",
        "onedrive" => "OneDrive",
        "aliyun_drive" => "AliyunDrive",
        _ => "-",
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

fn cloud_sync_status_item(
    palette: ThemePalette,
    label: impl Into<SharedString>,
    value: String,
) -> impl IntoElement {
    let label: SharedString = label.into();
    div()
        .px_3()
        .py_2()
        .min_w_0()
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .font_weight(FontWeight(600.))
                .text_color(rgb(palette.text_muted))
                .child(label),
        )
        .child(
            div()
                .mt_1()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text))
                .overflow_hidden()
                .child(value),
        )
}
