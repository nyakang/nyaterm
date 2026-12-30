use super::{
    format_resource_uptime, login_users_action, resource_info_cell,
    resource_section_card_with_action,
};
use gpui::{div, prelude::*};
use nyaterm_i18n::t;
use nyaterm_remote_ops::stats::RemoteStats;
use nyaterm_ui::ThemePalette;

pub(super) fn card(palette: ThemePalette, stats: &RemoteStats, show_users: bool) -> gpui::Div {
    let system_label = t!("resourceMonitor.system").to_string();
    let hostname_label = t!("resourceMonitor.hostname").to_string();
    let arch_label = t!("resourceMonitor.arch").to_string();
    let os_label = t!("resourceMonitor.os").to_string();
    let uptime_label = t!("resourceMonitor.uptime").to_string();
    resource_section_card_with_action(
        palette,
        "icons/conn/server.svg",
        system_label,
        show_users.then(|| login_users_action(stats, palette)),
        div()
            .grid()
            .grid_cols(2)
            .gap_x_3()
            .gap_y_1()
            .child(resource_info_cell(
                palette,
                hostname_label,
                if stats.system.hostname.trim().is_empty() {
                    "remote".to_string()
                } else {
                    stats.system.hostname.clone()
                },
            ))
            .child(resource_info_cell(palette, arch_label, stats.system.arch.clone()).text_right())
            .child(resource_info_cell(
                palette,
                os_label,
                stats.system.os.clone(),
            ))
            .child(
                resource_info_cell(
                    palette,
                    uptime_label,
                    format_resource_uptime(stats.system.uptime_sec),
                )
                .text_right(),
            ),
    )
}
