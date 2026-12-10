use super::super::panels::RemoteMonitorPanel;
use super::DockerLabels;
use super::rows::{docker_list_row, docker_row_action, docker_row_text};
use crate::actions::RemoteMonitorAction;
use crate::models::{DockerConfirmAction, DockerConfirmState};
use gpui::{
    Context, IntoElement, SharedString, UniformListScrollHandle, div, prelude::*, px, uniform_list,
};
use nyaterm_remote_ops::docker::{DockerImage, DockerNetwork, DockerVolume};
use nyaterm_ui::NyaScrollable;
use nyaterm_ui::ThemePalette;
use nyaterm_ui::empty_panel;
use nyaterm_ui::presentation::compact_id;
use std::sync::Arc;

pub(crate) fn docker_images_panel(
    palette: ThemePalette,
    metrics: nyaterm_ui::sizing::UiMetrics,
    images: Arc<[DockerImage]>,
    labels: DockerLabels,
    scroll: UniformListScrollHandle,
    guard: crate::actions::ContainerInteractionToken,
    cx: &mut Context<RemoteMonitorPanel>,
) -> impl IntoElement {
    if images.is_empty() {
        return docker_resource_empty(palette, "Images", labels.no_matches.clone());
    }

    let rows = uniform_list(
        "docker-image-rows",
        images.len(),
        cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
            range
                .filter_map(|index| images.get(index).cloned().map(|image| (index, image)))
                .map(|(row_index, image)| {
                    let image_id = image.id.clone();
                    let label = docker_image_label(&image);
                    let row_labels = labels.clone();
                    div()
                        .h(px(metrics.docker_row_height()))
                        .flex_none()
                        .child(
                            docker_resource_row(
                                palette,
                                metrics,
                                format!("docker-image-{row_index}"),
                                row_index + 1 < images.len(),
                                label.clone(),
                                format!(
                                    "{} · {} · {}",
                                    compact_id(&image.id),
                                    image.created_since,
                                    image.size
                                ),
                            )
                            .child(docker_row_action(
                                format!(
                                    "docker-image-remove-{row_index}-{}",
                                    compact_id(&image_id)
                                ),
                                "icons/fe/delete.svg",
                                SharedString::from(row_labels.remove_image.to_string()),
                                guard.listener(cx, move |panel, _, window, cx| {
                                    {
                                        panel.dispatch_in(
                                            RemoteMonitorAction::ConfirmDocker(
                                                DockerConfirmState {
                                                    title: row_labels
                                                        .confirm_action_title
                                                        .to_string(),
                                                    detail: row_labels.confirm_description(
                                                        &row_labels.remove_image,
                                                        &label,
                                                    ),
                                                    action: DockerConfirmAction::ImageRemove {
                                                        image_id: image_id.clone(),
                                                        force: false,
                                                    },
                                                },
                                            ),
                                            window,
                                            cx,
                                        );
                                    };
                                }),
                            )),
                        )
                        .into_any_element()
                })
                .collect()
        }),
    )
    .size_full()
    .track_scroll(&scroll);
    docker_resource_panel("Images", rows, &scroll)
}

pub(crate) fn docker_volumes_panel(
    palette: ThemePalette,
    metrics: nyaterm_ui::sizing::UiMetrics,
    volumes: Arc<[DockerVolume]>,
    labels: DockerLabels,
    scroll: UniformListScrollHandle,
    guard: crate::actions::ContainerInteractionToken,
    cx: &mut Context<RemoteMonitorPanel>,
) -> impl IntoElement {
    if volumes.is_empty() {
        return docker_resource_empty(palette, "Volumes", labels.no_matches.clone());
    }

    let rows = uniform_list(
        "docker-volume-rows",
        volumes.len(),
        cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
            range
                .filter_map(|index| volumes.get(index).cloned().map(|volume| (index, volume)))
                .map(|(index, volume)| {
                    let volume_name = volume.name.clone();
                    let row_labels = labels.clone();
                    div()
                        .h(px(metrics.docker_row_height()))
                        .flex_none()
                        .child(
                            docker_resource_row(
                                palette,
                                metrics,
                                format!("docker-volume-{}", volume.name),
                                index + 1 < volumes.len(),
                                volume.name,
                                row_labels.volume_driver_label(&volume.driver),
                            )
                            .child(docker_row_action(
                                format!("docker-volume-remove-{volume_name}"),
                                "icons/fe/delete.svg",
                                SharedString::from(row_labels.remove_volume.to_string()),
                                guard.listener(cx, move |panel, _, window, cx| {
                                    {
                                        panel.dispatch_in(
                                            RemoteMonitorAction::ConfirmDocker(
                                                DockerConfirmState {
                                                    title: row_labels
                                                        .confirm_action_title
                                                        .to_string(),
                                                    detail: row_labels.confirm_description(
                                                        &row_labels.remove_volume,
                                                        &volume_name,
                                                    ),
                                                    action: DockerConfirmAction::VolumeRemove {
                                                        volume_name: volume_name.clone(),
                                                        force: false,
                                                    },
                                                },
                                            ),
                                            window,
                                            cx,
                                        );
                                    };
                                }),
                            )),
                        )
                        .into_any_element()
                })
                .collect()
        }),
    )
    .size_full()
    .track_scroll(&scroll);
    docker_resource_panel("Volumes", rows, &scroll)
}

pub(crate) fn docker_networks_panel(
    palette: ThemePalette,
    metrics: nyaterm_ui::sizing::UiMetrics,
    networks: Arc<[DockerNetwork]>,
    labels: DockerLabels,
    scroll: UniformListScrollHandle,
    guard: crate::actions::ContainerInteractionToken,
    cx: &mut Context<RemoteMonitorPanel>,
) -> impl IntoElement {
    if networks.is_empty() {
        return docker_resource_empty(palette, "Networks", labels.no_matches.clone());
    }

    let rows = uniform_list(
        "docker-network-rows",
        networks.len(),
        cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
            range
                .filter_map(|index| networks.get(index).cloned().map(|network| (index, network)))
                .map(|(index, network)| {
                    let network_id = network.id.clone();
                    let name = network.name.clone();
                    let row_labels = labels.clone();
                    div()
                        .h(px(metrics.docker_row_height()))
                        .flex_none()
                        .child(
                            docker_resource_row(
                                palette,
                                metrics,
                                format!("docker-network-{}", network.id),
                                index + 1 < networks.len(),
                                network.name,
                                format!(
                                    "{} · {} · {}",
                                    compact_id(&network.id),
                                    network.driver,
                                    network.scope
                                ),
                            )
                            .child(docker_row_action(
                                format!("docker-network-remove-{}", compact_id(&network_id)),
                                "icons/fe/delete.svg",
                                SharedString::from(row_labels.remove_network.to_string()),
                                guard.listener(cx, move |panel, _, window, cx| {
                                    {
                                        panel.dispatch_in(
                                            RemoteMonitorAction::ConfirmDocker(
                                                DockerConfirmState {
                                                    title: row_labels
                                                        .confirm_action_title
                                                        .to_string(),
                                                    detail: row_labels.confirm_description(
                                                        &row_labels.remove_network,
                                                        &name,
                                                    ),
                                                    action: DockerConfirmAction::NetworkRemove {
                                                        network_id: network_id.clone(),
                                                    },
                                                },
                                            ),
                                            window,
                                            cx,
                                        );
                                    };
                                }),
                            )),
                        )
                        .into_any_element()
                })
                .collect()
        }),
    )
    .size_full()
    .track_scroll(&scroll);
    docker_resource_panel("Networks", rows, &scroll)
}

fn docker_resource_empty(
    palette: ThemePalette,
    title: &'static str,
    message: impl Into<SharedString>,
) -> gpui::AnyElement {
    div()
        .id(SharedString::from(format!(
            "docker-resource-{}",
            title.to_ascii_lowercase()
        )))
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .child(empty_panel(message, palette))
        .into_any_element()
}

pub(crate) fn docker_resource_panel(
    title: &'static str,
    rows: impl IntoElement,
    scroll: &UniformListScrollHandle,
) -> gpui::AnyElement {
    div()
        .id(SharedString::from(format!(
            "docker-resource-{}",
            title.to_ascii_lowercase()
        )))
        .relative()
        .size_full()
        .overflow_hidden()
        .child(rows)
        .vertical_scrollbar(scroll)
        .into_any_element()
}

pub(crate) fn docker_resource_static_panel(
    _palette: ThemePalette,
    title: &'static str,
    _count: usize,
    rows: impl IntoElement,
) -> impl IntoElement {
    div()
        .id(SharedString::from(format!(
            "docker-resource-{}",
            title.to_ascii_lowercase()
        )))
        .size_full()
        .min_w_0()
        .overflow_y_scrollbar()
        .flex()
        .flex_col()
        .child(rows)
}

fn docker_resource_row(
    palette: ThemePalette,
    metrics: nyaterm_ui::sizing::UiMetrics,
    id: String,
    has_next: bool,
    title: String,
    detail: String,
) -> gpui::Stateful<gpui::Div> {
    docker_list_row(palette, has_next, 12., metrics)
        .id(SharedString::from(id.clone()))
        .debug_selector({
            let id = id.clone();
            move || id.clone()
        })
        .px(px(12.))
        .flex()
        .items_center()
        .gap_2()
        .child(docker_row_text(palette, &id, title, detail))
}

pub(crate) fn docker_image_label(image: &DockerImage) -> String {
    match (
        image.repository.trim().is_empty(),
        image.tag.trim().is_empty(),
    ) {
        (true, true) => compact_id(&image.id),
        (false, true) => image.repository.clone(),
        (true, false) => image.tag.clone(),
        (false, false) => format!("{}:{}", image.repository, image.tag),
    }
}
