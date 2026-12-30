use std::rc::Rc;

use gpui::{AnyElement, App, IntoElement, SharedString, Window, div, prelude::*};
use nyaterm_core::AppSettingsSummary;
use nyaterm_i18n::t;
use nyaterm_ui::{NyaButton, NyaButtonVariant, ThemePalette};

use crate::forms::{
    settings_preference_row, settings_preference_rows, settings_preference_section_with_action,
    settings_preference_toggle_row, settings_switch,
};
use crate::models::SettingsControlHost;

pub enum RemoteMonitoringAction {
    ResetDefaults,
    ToggleShowUsers,
}

pub type RemoteMonitoringHandler = Rc<dyn Fn(RemoteMonitoringAction, &mut Window, &mut App)>;

pub fn remote_monitoring_is_default(summary: &AppSettingsSummary) -> bool {
    let defaults = AppSettingsSummary::default();
    summary.ui_remote_stats_interval == defaults.ui_remote_stats_interval
        && summary.ui_gpu_monitor_interval == defaults.ui_gpu_monitor_interval
        && summary.ui_ascend_npu_monitor_interval == defaults.ui_ascend_npu_monitor_interval
        && summary.ui_process_manager_interval == defaults.ui_process_manager_interval
        && summary.ui_docker_manager_interval == defaults.ui_docker_manager_interval
        && summary.ui_remote_stats_show_users == defaults.ui_remote_stats_show_users
}

pub fn render_remote_monitoring_settings_section(
    palette: ThemePalette,
    content_width: f32,
    summary: &AppSettingsSummary,
    host: &mut dyn SettingsControlHost,
    on_action: RemoteMonitoringHandler,
) -> AnyElement {
    let is_default = remote_monitoring_is_default(summary);
    let on_reset = on_action.clone();
    let on_users = on_action;
    let reset_action = div()
        .debug_selector(|| "remote-monitoring-reset".to_string())
        .child(
            NyaButton::new(
                "remote-monitoring-reset",
                t!("settings.remoteMonitoringReset"),
            )
            .form_control()
            .variant(NyaButtonVariant::Ghost)
            .disabled(is_default)
            .on_click(move |_, window, cx| {
                on_reset(RemoteMonitoringAction::ResetDefaults, window, cx)
            }),
        )
        .into_any_element();

    let mut rows = settings_preference_rows(palette);
    for (label, description, input) in [
        (
            "settings.remoteStatsInterval",
            "settings.remoteStatsIntervalDesc",
            "settings.number.remote-stats-interval",
        ),
        (
            "settings.gpuMonitorInterval",
            "settings.gpuMonitorIntervalDesc",
            "settings.number.gpu-monitor-interval",
        ),
        (
            "settings.ascendNpuMonitorInterval",
            "settings.ascendNpuMonitorIntervalDesc",
            "settings.number.ascend-npu-monitor-interval",
        ),
        (
            "settings.processManagerInterval",
            "settings.processManagerIntervalDesc",
            "settings.number.process-manager-interval",
        ),
        (
            "settings.dockerManagerInterval",
            "settings.dockerManagerIntervalDesc",
            "settings.number.docker-manager-interval",
        ),
    ] {
        let control = host.number_input_box(input);
        rows = rows.child(
            host.wrap_search_item(
                label,
                settings_preference_row(
                    palette,
                    content_width,
                    t!(label),
                    Some(SharedString::from(t!(description))),
                    control,
                )
                .into_any_element(),
            ),
        );
    }
    rows = rows.child(
        host.wrap_search_item(
            "settings.remoteStatsShowUsers",
            settings_preference_toggle_row(
                palette,
                content_width,
                t!("settings.remoteStatsShowUsers"),
                Some(SharedString::from(t!("settings.remoteStatsShowUsersDesc"))),
                settings_switch(
                    palette,
                    "remote-stats-show-users",
                    summary.ui_remote_stats_show_users,
                    move |_, window, cx| {
                        on_users(RemoteMonitoringAction::ToggleShowUsers, window, cx)
                    },
                ),
            )
            .into_any_element(),
        ),
    );
    host.wrap_search_item(
        "settings.remoteMonitoring",
        settings_preference_section_with_action(
            palette,
            Some(t!("settings.remoteMonitoring")),
            Some(t!("settings.remoteMonitoringDesc")),
            Some(reset_action),
            rows,
        )
        .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use nyaterm_core::AppSettingsSummary;

    use crate::sections::remote_monitoring::remote_monitoring_is_default;

    #[test]
    fn remote_monitoring_default_check_tracks_intervals_and_user_visibility() {
        let mut summary = AppSettingsSummary::default();
        assert!(remote_monitoring_is_default(&summary));

        summary.ui_remote_stats_show_users = true;
        assert!(!remote_monitoring_is_default(&summary));

        summary.ui_remote_stats_show_users = false;
        summary.ui_docker_manager_interval = 15;
        assert!(!remote_monitoring_is_default(&summary));
    }
}
