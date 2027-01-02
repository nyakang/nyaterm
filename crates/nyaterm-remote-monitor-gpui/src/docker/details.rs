use super::docker_labels;
use crate::formatting::docker_state_color;
use crate::presentation::DockerDetailsSnapshot;
use gpui::{
    Context, EventEmitter, FontWeight, IntoElement, Render, SharedString, Window, div, prelude::*,
    rgb,
};
use nyaterm_i18n::t;
use nyaterm_remote_ops::docker::DockerContainerDetails;
use nyaterm_ui::presentation::gpui_code_font_family;
use nyaterm_ui::visual::radius;
use nyaterm_ui::{
    NyaButton, NyaDialogHandle, NyaDialogWindowExt, ThemePalette, small_button, status_pill,
};

pub enum DockerDetailsAction {
    Refresh,
    Copy {
        value: SharedString,
        label: SharedString,
    },
}

pub struct DockerDetailsDialog {
    snapshot: Option<DockerDetailsSnapshot>,
    palette: ThemePalette,
    handle: Option<NyaDialogHandle>,
}

impl EventEmitter<DockerDetailsAction> for DockerDetailsDialog {}

impl DockerDetailsDialog {
    pub fn new(snapshot: DockerDetailsSnapshot, palette: ThemePalette) -> Self {
        Self {
            snapshot: Some(snapshot),
            palette,
            handle: None,
        }
    }

    pub fn track(&mut self, handle: NyaDialogHandle) {
        self.handle = Some(handle);
    }

    pub fn width(viewport_width: f32) -> f32 {
        (viewport_width - 24.).clamp(1., 620.)
    }

    /// Once invalidated, a covered dialog cannot become live again if a
    /// future container happens to have the same ID.
    pub fn sync(
        &mut self,
        snapshot: Option<DockerDetailsSnapshot>,
        palette: ThemePalette,
        cx: &mut Context<Self>,
    ) {
        if self.snapshot.is_some() {
            self.snapshot = snapshot;
            self.palette = palette;
            cx.notify();
        }
    }
}

impl Render for DockerDetailsDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(state) = &self.snapshot else {
            if let Some(handle) = self.handle.clone() {
                window.defer(cx, move |window, cx| {
                    if handle.is_top(window, cx) {
                        window.close_nya_dialog(cx);
                    }
                });
            }
            return div().into_any_element();
        };
        let palette = self.palette;
        let labels = docker_labels();
        // Dialog padding and border take 17px on each side.
        let width = Self::width(f32::from(window.viewport_size().width)) - 34.;
        let pending = state.pending;
        let details = state.details.as_deref();
        let container = state.overview.as_ref().and_then(|overview| {
            overview
                .containers
                .iter()
                .find(|c| Some(c.id.as_str()) == state.details_container_id.as_deref())
        });
        let mut body = div().w_full().min_w_0().flex().flex_col().gap_3();
        let mut heading = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2();
        if let Some(container) = container {
            heading = heading
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .whitespace_normal()
                        .text_sm()
                        .font_weight(FontWeight(600.))
                        .child(container.name.clone()),
                )
                .child(status_pill(
                    labels.state_label(&container.state),
                    docker_state_color(palette, &container.state),
                    rgb(palette.surface),
                ));
        }
        body = body.child(
            heading.child(
                NyaButton::new("docker-details-refresh", labels.refresh.clone())
                    .disabled(pending)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(DockerDetailsAction::Refresh))),
            ),
        );
        let Some(details) = details else {
            return body
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(palette.text_muted))
                        .child(if pending {
                            labels.loading.clone()
                        } else {
                            labels.error.clone()
                        }),
                )
                .into_any_element();
        };
        body = body.child(
            div()
                .w_full()
                .min_w_0()
                .grid()
                .grid_cols(if width < 360. { 1 } else { 3 })
                .gap_2()
                .child(docker_metric(
                    palette,
                    labels.cpu.clone(),
                    details
                        .stats
                        .as_ref()
                        .and_then(|s| s.cpu_percent)
                        .map(|value| format!("{value:.1}%"))
                        .unwrap_or_else(|| t!("containerManager.unavailable").to_string()),
                ))
                .child(docker_metric(
                    palette,
                    labels.memory.clone(),
                    details
                        .stats
                        .as_ref()
                        .and_then(|s| s.memory_percent)
                        .map(|value| format!("{value:.1}%"))
                        .unwrap_or_else(|| t!("containerManager.unavailable").to_string()),
                ))
                .child(docker_metric(
                    palette,
                    labels.pids.clone(),
                    details
                        .stats
                        .as_ref()
                        .map(|s| s.pids.clone())
                        .filter(|value| !value.is_empty())
                        .unwrap_or_else(|| t!("containerManager.unavailable").to_string()),
                )),
        );
        if let Some(container) = container {
            let mut identity =
                docker_section(palette).child(section_title(palette, labels.identity.clone()));
            for (label, value, copyable) in [
                (labels.container_name.clone(), container.name.clone(), true),
                (labels.container_id.clone(), container.id.clone(), true),
                (labels.image.clone(), container.image.clone(), true),
                (labels.status.clone(), container.status.clone(), false),
                (
                    labels.created_at.clone(),
                    container.created_at.clone(),
                    false,
                ),
                (labels.size.clone(), container.size.clone(), false),
            ] {
                identity = identity.child(docker_detail_line(
                    palette,
                    label,
                    value,
                    copyable,
                    labels.copy.clone(),
                    cx,
                ));
            }
            body = body.child(identity);
        }
        let mut lifecycle = docker_section(palette);
        for (label, value, copyable) in [
            (labels.started_at.clone(), details.started_at.clone(), false),
            (
                labels.finished_at.clone(),
                details.finished_at.clone(),
                false,
            ),
            (
                labels.restart_count.clone(),
                details.restart_count.to_string(),
                false,
            ),
            (labels.entrypoint.clone(), details.entrypoint.clone(), true),
            (labels.command.clone(), details.command.clone(), true),
        ] {
            lifecycle = lifecycle.child(docker_detail_line(
                palette,
                label,
                value,
                copyable,
                labels.copy.clone(),
                cx,
            ));
        }
        let mut network =
            docker_section(palette).child(section_title(palette, labels.networking.clone()));
        if let Some(container) = container {
            network = network.child(docker_detail_line(
                palette,
                labels.ports.clone(),
                docker_ports_value(&container.ports),
                true,
                labels.copy.clone(),
                cx,
            ));
        }
        network = network.child(docker_detail_line(
            palette,
            labels.networks.clone(),
            docker_networks_value(details),
            true,
            labels.copy.clone(),
            cx,
        ));
        body = body.child(
            div()
                .w_full()
                .min_w_0()
                .grid()
                .grid_cols(if width < 520. { 1 } else { 2 })
                .gap_3()
                .child(lifecycle)
                .child(network),
        );
        body.child(
            docker_section(palette)
                .child(section_title(palette, labels.io.clone()))
                .child(docker_detail_line(
                    palette,
                    labels.net_io.clone(),
                    details
                        .stats
                        .as_ref()
                        .map(|s| s.net_io.clone())
                        .unwrap_or_default(),
                    false,
                    labels.copy.clone(),
                    cx,
                ))
                .child(docker_detail_line(
                    palette,
                    labels.block_io.clone(),
                    details
                        .stats
                        .as_ref()
                        .map(|s| s.block_io.clone())
                        .unwrap_or_default(),
                    false,
                    labels.copy.clone(),
                    cx,
                )),
        )
        .child(docker_section(palette).child(docker_detail_line(
            palette,
            labels.mounts.clone(),
            docker_mounts_value(details),
            true,
            labels.copy.clone(),
            cx,
        )))
        .into_any_element()
    }
}

fn docker_section(palette: ThemePalette) -> gpui::Div {
    div()
        .w_full()
        .min_w_0()
        .flex_none()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded(radius::CONTROL)
        .border_1()
        .border_color(rgb(palette.border))
}

fn section_title(palette: ThemePalette, label: impl Into<SharedString>) -> gpui::Div {
    div()
        .min_w_0()
        .whitespace_normal()
        .text_sm()
        .font_weight(FontWeight(600.))
        .text_color(rgb(palette.text))
        .child(label.into())
}

fn docker_metric(
    palette: ThemePalette,
    label: impl Into<SharedString>,
    value: String,
) -> gpui::Div {
    div()
        .min_w_0()
        .px_3()
        .py_2()
        .rounded(radius::CONTROL)
        .bg(rgb(palette.surface))
        .child(
            div()
                .whitespace_normal()
                .text_xs()
                .text_color(rgb(palette.text_muted))
                .child(label.into()),
        )
        .child(
            div()
                .min_w_0()
                .whitespace_normal()
                .font_family(gpui_code_font_family())
                .text_sm()
                .text_color(rgb(palette.text))
                .child(value),
        )
}

fn docker_detail_line(
    palette: ThemePalette,
    label: impl Into<SharedString>,
    value: String,
    copyable: bool,
    copy_label: impl Into<SharedString>,
    cx: &mut Context<impl EventEmitter<DockerDetailsAction>>,
) -> gpui::Div {
    let label: SharedString = label.into();
    let value_selector = format!("docker-detail-value-{label}");
    let copyable = copyable && !value.trim().is_empty() && value.trim() != "-";
    let value = SharedString::from(if value.trim().is_empty() {
        "-".to_owned()
    } else {
        value
    });
    let copy_value = value.clone();
    div()
        .w_full()
        .min_w_0()
        .flex_none()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .whitespace_normal()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(label.clone()),
                )
                .when(copyable, |this| {
                    this.child(small_button(
                        palette,
                        format!("docker-copy-{label}"),
                        copy_label,
                        cx.listener(move |_, _, _, cx| {
                            cx.emit(DockerDetailsAction::Copy {
                                value: copy_value.clone(),
                                label: label.clone(),
                            })
                        }),
                    ))
                }),
        )
        .child(
            div()
                .debug_selector(move || value_selector.clone())
                .w_full()
                .min_w_0()
                .whitespace_normal()
                .font_family(gpui_code_font_family())
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .line_height(gpui::rems(1.125))
                .text_color(rgb(palette.text))
                .child(value),
        )
}

fn docker_ports_value(ports: &str) -> String {
    let value = ports
        .split(',')
        .map(str::trim)
        .filter(|port| !port.is_empty())
        .map(|port| port.replace("->", " -> "))
        .collect::<Vec<_>>()
        .join("\n");
    if value.trim().is_empty() {
        "-".to_string()
    } else {
        value
    }
}

fn docker_networks_value(details: &DockerContainerDetails) -> String {
    let value = details
        .networks
        .iter()
        .map(|network| {
            if network.ip_address.trim().is_empty() {
                network.name.clone()
            } else {
                format!("{}: {}", network.name, network.ip_address)
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    if value.trim().is_empty() {
        "-".to_string()
    } else {
        value
    }
}

fn docker_mounts_value(details: &DockerContainerDetails) -> String {
    let value = details
        .mounts
        .iter()
        .map(|mount| {
            let access = if mount.rw { "rw" } else { "ro" };
            let mode = if mount.mode.trim().is_empty() {
                access.to_string()
            } else {
                format!("{access},{}", mount.mode)
            };
            format!(
                "{} {} -> {} ({mode})",
                if mount.kind.trim().is_empty() {
                    "mount"
                } else {
                    &mount.kind
                },
                if mount.source.trim().is_empty() {
                    "-"
                } else {
                    &mount.source
                },
                if mount.destination.trim().is_empty() {
                    "-"
                } else {
                    &mount.destination
                }
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    if value.trim().is_empty() {
        "-".to_string()
    } else {
        value
    }
}

#[cfg(test)]
mod tests {
    use super::{DockerDetailsAction, docker_detail_line};
    use crate::test_support::TestAppCleanup;
    use gpui::{
        Context, EventEmitter, IntoElement, Render, TestAppContext, VisualTestContext, Window, div,
        prelude::*, px, size,
    };

    struct Host;
    impl EventEmitter<DockerDetailsAction> for Host {}
    impl Render for Host {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().p_3().child(docker_detail_line(
                nyaterm_ui::theme_palette("github-dark"),
                "fixture",
                "registry.example/long-path-without-spaces".repeat(30),
                true,
                "Copy",
                cx,
            ))
        }
    }

    fn draw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| {
            _ = window.draw(cx);
        });
        cx.run_until_parked();
    }

    #[test]
    fn long_detail_values_wrap_inside_the_available_width_at_all_scales() {
        nyaterm_i18n::preload().unwrap();
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        cx.update(|cx| {
            nyaterm_ui::apply_component_theme(
                nyaterm_ui::theme_palette("github-dark"),
                gpui::font("monospace"),
                px(13.),
                cx,
            )
        });
        let (_, ref mut vcx) = cx.add_window_view(move |window, cx| {
            let host = cx.new(|_| Host);
            nyaterm_ui::nya_root(host, window, cx)
        });
        for scale in [1., 1.5, 2.] {
            vcx.simulate_scale_factor_change(scale);
            for width in [200., 280., 320., 430., 540., 600., 720.] {
                vcx.simulate_resize(size(px(width), px(900.)));
                draw(vcx);
                let bounds = vcx
                    .debug_bounds("docker-detail-value-fixture")
                    .expect("value painted");
                assert!(
                    bounds.right() <= px(width),
                    "value overflows at {width}/{scale}: {bounds:?}"
                );
                assert!(bounds.size.height > px(18.), "long unbroken text must wrap");
            }
        }
    }
}
