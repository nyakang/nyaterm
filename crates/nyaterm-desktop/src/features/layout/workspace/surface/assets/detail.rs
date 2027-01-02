use gpui::{
    AnyElement, ClipboardItem, ClipboardKind, Context, FontWeight, IntoElement, MouseButton,
    SharedString, div, prelude::*, px, rgb, svg,
};
use nyaterm_core::{
    AssetDiskPurpose, AssetDisplayLabels, ConnectionType, SavedConnection, format_accelerators,
    format_asset_address, format_asset_port, format_asset_system, format_bytes, format_cpu_summary,
};
use nyaterm_i18n::t;
use nyaterm_ui::visual::radius;
use nyaterm_ui::{NyaButton, NyaButtonVariant, NyaIconButton, NyaScrollable, NyaTooltip};

use crate::features::NyaTermApp;
use crate::features::formatting::{format_exact_timestamp_ms, format_last_used_ms};
use crate::features::view_widgets::connection_type_icon;
use nyaterm_ui::icons::resolve_connection_icon;

fn connection_username(connection: &SavedConnection) -> Option<&str> {
    let raw = match &connection.config {
        ConnectionType::Ssh { username, .. }
        | ConnectionType::Et { username, .. }
        | ConnectionType::Mosh { username, .. }
        | ConnectionType::Telnet { username, .. }
        | ConnectionType::Rdp { username, .. }
        | ConnectionType::Ftp { username, .. }
        | ConnectionType::Sftp { username, .. }
        | ConnectionType::Spice { username, .. }
        | ConnectionType::Browser { username, .. } => username.as_str(),
        ConnectionType::LocalTerminal { .. }
        | ConnectionType::Serial { .. }
        | ConnectionType::Vnc { .. }
        | ConnectionType::Adb { .. } => "",
    };
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then_some(trimmed)
}

fn is_copyable_address(
    connection: &SavedConnection,
    address: &str,
    labels: &AssetDisplayLabels,
) -> bool {
    !matches!(connection.config, ConnectionType::LocalTerminal { .. })
        && !address.is_empty()
        && address != labels.not_applicable
}

impl NyaTermApp {
    pub(super) fn asset_detail_drawer(
        &self,
        connection: &SavedConnection,
        group_path: &str,
        connected: bool,
        labels: &AssetDisplayLabels,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let asset = connection.asset.as_ref();
        let icon_def = resolve_connection_icon(connection.icon.as_deref(), connection.kind_label());
        let custom_icon = connection
            .icon
            .as_ref()
            .and_then(|id| self.connection_state.custom_icons.images.get(id))
            .cloned();
        let address = format_asset_address(connection, labels);
        let copyable = is_copyable_address(connection, &address, labels);
        let copy_value = address.clone();
        let port = format_asset_port(connection, labels);
        let last_used = format_last_used_ms(connection.last_used_at_ms);
        let exact_time = format_exact_timestamp_ms(connection.last_used_at_ms);
        let last_used_display = match exact_time {
            Some(exact) => format!("{last_used} ({exact})"),
            None => last_used,
        };
        let connect_id = connection.id.clone();
        let edit_id = connection.id.clone();
        let system_summary = format_asset_system(asset, labels);
        let has_system = system_summary != labels.not_applicable
            || asset
                .and_then(|value| value.hostname.as_deref())
                .is_some_and(|value| !value.trim().is_empty())
            || asset
                .and_then(|value| value.architecture.as_deref())
                .is_some_and(|value| !value.trim().is_empty());
        let cpu_summary = format_cpu_summary(asset, labels);
        let memory_summary = format_bytes(asset.and_then(|value| value.memory_bytes), labels);
        let accel_summary = format_accelerators(
            asset.and_then(|value| value.accelerators.as_deref()),
            labels,
            None,
        );
        let disks = asset
            .and_then(|value| value.disks.as_deref())
            .unwrap_or(&[]);
        let has_hardware = cpu_summary != labels.not_applicable
            || memory_summary != labels.not_applicable
            || !disks.is_empty()
            || (accel_summary != labels.not_applicable && accel_summary != labels.none)
            || asset
                .and_then(|value| value.cpu_model.as_deref())
                .is_some_and(|value| !value.trim().is_empty());
        let notes = asset
            .and_then(|value| value.notes.as_deref())
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .or_else(|| {
                connection
                    .description
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
            });

        let mut body = div()
            .id("asset-detail-drawer-body")
            .flex_1()
            .min_h_0()
            .px_4()
            .py_3()
            .flex()
            .flex_col()
            .gap_4();

        // Connection section
        let mut conn_section = self.detail_section(t!("assets.detailsConnection"));
        conn_section = conn_section.child(self.detail_row(
            t!("assets.detailsProtocol"),
            connection.kind_label().to_string(),
        ));
        conn_section = conn_section.child(self.detail_row_with_copy(
            t!("assets.address"),
            address.clone(),
            copyable.then_some(copy_value.clone()),
            cx,
        ));
        if port != labels.not_applicable {
            conn_section = conn_section.child(self.detail_row(t!("assets.port"), port));
        }
        if let Some(username) = connection_username(connection) {
            conn_section = conn_section
                .child(self.detail_row(t!("assets.detailsUsername"), username.to_string()));
        }
        conn_section =
            conn_section.child(self.detail_row(t!("assets.connectionTime"), last_used_display));
        body = body.child(conn_section);

        // System section
        if has_system {
            let mut sys_section = self.detail_section(t!("assets.detailsOs"));
            if let Some(hostname) = asset
                .and_then(|value| value.hostname.as_deref())
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                sys_section = sys_section
                    .child(self.detail_row(t!("assets.detailsHostname"), hostname.to_string()));
            }
            if system_summary != labels.not_applicable {
                sys_section =
                    sys_section.child(self.detail_row(t!("assets.detailsOs"), system_summary));
            }
            if let Some(arch) = asset
                .and_then(|value| value.architecture.as_deref())
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                sys_section = sys_section
                    .child(self.detail_row(t!("assets.detailsArchitecture"), arch.to_string()));
            }
            body = body.child(sys_section);
        }

        // Hardware section
        if has_hardware {
            let mut hw_section = self.detail_section(t!("assets.detailsHardware"));
            if let Some(cpu_model) = asset
                .and_then(|value| value.cpu_model.as_deref())
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                hw_section = hw_section
                    .child(self.detail_row(t!("assets.detailsCpuModel"), cpu_model.to_string()));
            }
            if cpu_summary != labels.not_applicable {
                hw_section = hw_section.child(self.detail_row(t!("assets.cpu"), cpu_summary));
            }
            if memory_summary != labels.not_applicable {
                hw_section = hw_section.child(self.detail_row(t!("assets.memory"), memory_summary));
            }
            if accel_summary != labels.not_applicable && accel_summary != labels.none {
                hw_section =
                    hw_section.child(self.detail_row(t!("assets.accelerators"), accel_summary));
            }
            if !disks.is_empty() {
                let mut disk_list = div().flex().flex_col().gap_1();
                for disk in disks {
                    let name = disk
                        .model
                        .as_deref()
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .or_else(|| {
                            disk.purpose.as_ref().map(|purpose| match purpose {
                                AssetDiskPurpose::System => "System",
                                AssetDiskPurpose::Data => "Data",
                                AssetDiskPurpose::Cache => "Cache",
                                AssetDiskPurpose::Other => "Other",
                            })
                        })
                        .unwrap_or("Disk");
                    let size = format_bytes(disk.capacity_bytes, labels);
                    let count = match disk.count {
                        Some(count) if count > 1 => format!(" × {count}"),
                        _ => String::new(),
                    };
                    disk_list = disk_list.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_color(rgb(palette.text_muted))
                                    .child(name.to_string()),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_color(rgb(palette.text))
                                    .child(format!("{size}{count}")),
                            ),
                    );
                }
                hw_section = hw_section.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                .text_color(rgb(palette.text_dimmed))
                                .child(t!("assets.detailsDisks")),
                        )
                        .child(disk_list),
                );
            }
            body = body.child(hw_section);
        }

        // Tags section
        if !connection.tags.is_empty() {
            let mut tags_wrap = div().flex().flex_wrap().gap_1();
            for tag in &connection.tags {
                tags_wrap = tags_wrap.child(
                    div()
                        .px_2()
                        .py(px(2.))
                        .rounded(radius::SMALL)
                        .border_1()
                        .border_color(rgb(palette.border))
                        .bg(self.shell_surface_color(palette.surface))
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(tag.clone()),
                );
            }
            body = body.child(
                self.detail_section(t!("assets.detailsTags"))
                    .child(tags_wrap),
            );
        }

        // Notes section
        if let Some(notes) = notes {
            body = body.child(
                self.detail_section(t!("assets.detailsNotes")).child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(notes.to_string()),
                ),
            );
        }

        div()
            .id("asset-detail-drawer")
            .debug_selector(|| "asset-detail-drawer".to_string())
            .w(px(320.))
            .flex_none()
            .h_full()
            .min_h_0()
            .border_l_1()
            .border_color(rgb(palette.border))
            .bg(self.shell_surface_color(palette.surface))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(rgb(palette.border))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap_2()
                            .child(
                                div()
                                    .relative()
                                    .size(px(32.))
                                    .flex_none()
                                    .rounded(radius::SMALL)
                                    .border_1()
                                    .border_color(rgb(palette.border))
                                    .bg(self.shell_surface_color(palette.hover))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(if let Some(image) = custom_icon {
                                        gpui::img(image).size(px(18.)).into_any_element()
                                    } else {
                                        connection_type_icon(palette, icon_def, false, 18.)
                                            .into_any_element()
                                    })
                                    .when(connected, |this| {
                                        this.child(
                                            div()
                                                .absolute()
                                                .bottom(px(-2.))
                                                .right(px(-2.))
                                                .size(px(9.))
                                                .rounded_full()
                                                .border_1()
                                                .border_color(rgb(palette.surface))
                                                .bg(rgb(palette.success)),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .flex_1()
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .text_ellipsis()
                                                    .text_size(
                                                        nyaterm_ui::typography::UI_COMPACT_REMS,
                                                    )
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(palette.text))
                                                    .child(connection.name.clone()),
                                            )
                                            .when(connected, |this| {
                                                this.child(
                                                    div()
                                                        .flex_none()
                                                        .px(px(6.))
                                                        .py(px(1.))
                                                        .rounded(radius::SMALL)
                                                        .bg(rgb(palette.hover))
                                                        .text_size(
                                                            nyaterm_ui::typography::UI_MICRO_REMS,
                                                        )
                                                        .text_color(rgb(palette.success))
                                                        .child(t!("assets.connected")),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                            .text_color(rgb(palette.text_dimmed))
                                            .child(group_path.to_string()),
                                    ),
                            )
                            .child(
                                NyaIconButton::new("asset-detail-close", "icons/close.svg")
                                    .icon_size(px(14.))
                                    .tooltip(t!("common.close"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if this.start_workspace.set_inspected_asset(None) {
                                            cx.notify();
                                        }
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                NyaButton::new(
                                    "asset-detail-connect",
                                    t!("savedConnections.connect"),
                                )
                                .small()
                                .variant(NyaButtonVariant::Primary)
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.start_saved_connections_by_ids(
                                            std::slice::from_ref(&connect_id),
                                            window,
                                            cx,
                                        );
                                    },
                                )),
                            )
                            .child(
                                NyaButton::new("asset-detail-edit", t!("savedConnections.edit"))
                                    .small()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.edit_saved_connection_by_id(&edit_id, window, cx);
                                    })),
                            )
                            .when(copyable, |this| {
                                let copy_text = copy_value.clone();
                                this.child(
                                    NyaButton::new(
                                        "asset-detail-copy-address",
                                        t!("assets.copyAddress"),
                                    )
                                    .small()
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            cx.write_clipboard(
                                                ClipboardKind::Standard,
                                                ClipboardItem::new_string(copy_text.clone()),
                                            );
                                            this.shell.set_status(
                                                t!(
                                                    "assets.addressCopied",
                                                    address = copy_text.as_str()
                                                )
                                                .to_string(),
                                            );
                                            cx.notify();
                                        },
                                    )),
                                )
                            }),
                    ),
            )
            .child(body.overflow_y_scrollbar())
            .into_any_element()
    }

    fn detail_section(&self, title: impl Into<SharedString>) -> gpui::Div {
        let palette = self.theme_palette();
        div().flex().flex_col().gap_2().child(
            div()
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(palette.text_dimmed))
                .child(title.into()),
        )
    }

    fn detail_row(&self, label: impl Into<SharedString>, value: String) -> gpui::Div {
        let palette = self.theme_palette();
        div()
            .flex()
            .items_start()
            .justify_between()
            .gap_3()
            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
            .child(
                div()
                    .flex_none()
                    .text_color(rgb(palette.text_dimmed))
                    .child(label.into()),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .text_right()
                    .text_color(rgb(palette.text))
                    .child(value),
            )
    }

    fn detail_row_with_copy(
        &self,
        label: impl Into<SharedString>,
        value: String,
        copyable: Option<String>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let palette = self.theme_palette();
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
            .child(
                div()
                    .flex_none()
                    .text_color(rgb(palette.text_dimmed))
                    .child(label.into()),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_1()
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_color(rgb(palette.text))
                            .child(value),
                    )
                    .when_some(copyable, |this, copy_text| {
                        let tooltip = t!("assets.copyAddress");
                        this.child(
                            div()
                                .id("asset-detail-inline-copy")
                                .size(px(20.))
                                .flex_none()
                                .rounded(radius::SMALL)
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_center()
                                .hover(|style| style.bg(rgb(palette.hover)))
                                .tooltip(move |window, cx| {
                                    NyaTooltip::new(tooltip.clone()).build(window, cx)
                                })
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    cx.write_clipboard(
                                        ClipboardKind::Standard,
                                        ClipboardItem::new_string(copy_text.clone()),
                                    );
                                    this.shell.set_status(
                                        t!("assets.addressCopied", address = copy_text.as_str())
                                            .to_string(),
                                    );
                                    cx.notify();
                                }))
                                .child(
                                    svg()
                                        .path("icons/copy.svg")
                                        .size(px(12.))
                                        .text_color(rgb(palette.text_muted)),
                                ),
                        )
                    }),
            )
    }
}
