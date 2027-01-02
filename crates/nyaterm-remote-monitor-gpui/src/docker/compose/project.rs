use super::super::super::panels::RemoteMonitorPanel;
use super::super::rows::{
    docker_list_row, docker_row_action, docker_row_separator, docker_row_text, docker_status_dot,
};
use super::super::{DockerRenderContext, resources::docker_resource_static_panel};
use super::menus::docker_compose_project_action_menu;
use super::service::docker_compose_services_panel;
use super::status::compose_status_label;
use crate::actions::RemoteMonitorAction;
use crate::formatting::docker_compose_project_key;
use gpui::{Context, IntoElement, SharedString, div, prelude::*, px, rgb, svg};
use nyaterm_i18n::t;
use nyaterm_remote_ops::docker::{DockerComposeProject, DockerComposeService};
use nyaterm_ui::empty_panel;
use nyaterm_ui::visual::radius;
use std::collections::{HashMap, HashSet};

pub(crate) struct DockerComposePanelState<'a> {
    pub projects: &'a [DockerComposeProject],
    pub expanded_projects: &'a HashSet<String>,
    pub services_by_project: &'a HashMap<String, Vec<DockerComposeService>>,
    pub service_errors: &'a HashMap<String, String>,
    pub open_menu_id: Option<&'a str>,
}

struct DockerComposeProjectRow<'a> {
    project: &'a DockerComposeProject,
    project_key: &'a str,
    expanded: bool,
    has_next: bool,
    menu_open: bool,
    menu_id: String,
    services: Option<Vec<DockerComposeService>>,
    error: Option<String>,
    open_menu_id: Option<&'a str>,
}

pub(crate) fn docker_compose_panel(
    context: DockerRenderContext,
    state: DockerComposePanelState<'_>,
    cx: &mut Context<RemoteMonitorPanel>,
) -> impl IntoElement {
    let DockerRenderContext {
        guard: _,
        palette,
        ref labels,
        ..
    } = context;
    let DockerComposePanelState {
        projects,
        expanded_projects,
        services_by_project,
        service_errors,
        open_menu_id,
    } = state;
    let mut rows = div().w_full().min_w_0().flex_none().flex().flex_col();
    if projects.is_empty() {
        rows = rows.child(empty_panel(labels.no_matches.clone(), palette));
    } else {
        for (index, project) in projects.iter().enumerate() {
            let config_files = Some(project.config_files.clone()).filter(|value| {
                !value.trim().is_empty() && !value.trim().eq_ignore_ascii_case("n/a")
            });
            let key = docker_compose_project_key(&project.name, config_files.as_deref());
            let expanded = expanded_projects.contains(&key);
            let services = services_by_project.get(&key).cloned();
            let error = service_errors.get(&key).cloned();
            let project_menu_id = format!("compose-project:{key}");
            let project_menu_open = open_menu_id == Some(project_menu_id.as_str());
            rows = rows.child(docker_compose_project_row(
                context.clone(),
                DockerComposeProjectRow {
                    project,
                    project_key: &key,
                    expanded,
                    has_next: index + 1 < projects.len(),
                    menu_open: project_menu_open,
                    menu_id: project_menu_id,
                    services,
                    error,
                    open_menu_id,
                },
                cx,
            ));
        }
    }

    docker_resource_static_panel(palette, "Compose", projects.len(), rows)
}

fn docker_compose_project_row(
    context: DockerRenderContext,
    row: DockerComposeProjectRow<'_>,
    cx: &mut Context<RemoteMonitorPanel>,
) -> impl IntoElement {
    let DockerRenderContext {
        guard,
        palette,
        ref labels,
        ..
    } = context;
    let DockerComposeProjectRow {
        project,
        project_key,
        expanded,
        has_next,
        menu_open,
        menu_id,
        services,
        error,
        open_menu_id,
    } = row;
    let project_name = project.name.clone();
    let config_files = Some(project.config_files.clone())
        .filter(|value| !value.trim().is_empty() && !value.trim().eq_ignore_ascii_case("n/a"));
    let status_label = compose_status_label(&project.status);
    let display_status = if status_label == "not created" {
        labels.not_created.clone()
    } else if project.status.trim().is_empty() {
        "-".into()
    } else {
        labels.state_label(status_label)
    };
    let key_for_toggle = project_key.to_string();

    let row_id = format!("docker-compose-project-{project_key}");
    div()
        .id(SharedString::from(row_id.clone()))
        .relative()
        .w_full()
        .min_w_0()
        .flex_none()
        .flex()
        .flex_col()
        .child(
            docker_list_row(palette, expanded, 28., context.metrics)
                .id(SharedString::from(format!(
                    "docker-compose-body-{project_key}"
                )))
                .debug_selector({
                    let row_id = row_id.clone();
                    move || row_id.clone()
                })
                .px(px(12.))
                .pr(px(70.))
                .flex()
                .items_center()
                .gap(px(10.))
                .cursor_pointer()
                .on_click(guard.listener(cx, {
                    let project_name = project_name.clone();
                    let config_files = config_files.clone();
                    move |panel, _, window, cx| {
                        panel.dispatch(RemoteMonitorAction::CloseComposeMenu, cx);
                        panel.dispatch_in(
                            RemoteMonitorAction::ToggleComposeProject(
                                project_name.clone(),
                                config_files.clone(),
                            ),
                            window,
                            cx,
                        );
                    }
                }))
                .child(docker_status_dot(palette, status_label, display_status))
                .child(docker_row_text(
                    palette,
                    &row_id,
                    project.name.clone(),
                    project.config_files.clone(),
                ))
                .child(
                    div()
                        .id(SharedString::from(format!(
                            "docker-compose-chevron-{project_key}"
                        )))
                        .absolute()
                        .top(px(16.))
                        .right(px(36.))
                        .size(px(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(radius::CONTROL)
                        .text_color(rgb(palette.text_muted))
                        .hover(|this| this.bg(rgb(palette.surface_elevated)))
                        .child(
                            svg()
                                .size(px(14.))
                                .path(if expanded {
                                    "icons/chevron-down.svg"
                                } else {
                                    "icons/fe/forward.svg"
                                })
                                .text_color(rgb(palette.text_muted)),
                        ),
                )
                .child(
                    div().absolute().top(px(16.)).right(px(8.)).child(
                        div()
                            .relative()
                            .child(docker_row_action(
                                format!("docker-compose-menu-{project_key}"),
                                "icons/session/more.svg",
                                t!("dockerManager.moreActions").to_string(),
                                guard.listener(cx, {
                                    let menu_id = menu_id.clone();
                                    move |panel, _, _, cx| {
                                        {
                                            cx.stop_propagation();
                                            panel.dispatch(
                                                RemoteMonitorAction::ToggleComposeMenu(
                                                    menu_id.clone(),
                                                ),
                                                cx,
                                            );
                                        };
                                    }
                                }),
                            ))
                            .when(menu_open, |this| {
                                this.child(super::super::docker_menu_layer(
                                    docker_compose_project_action_menu(
                                        context.clone(),
                                        project_name.clone(),
                                        config_files.clone(),
                                        &key_for_toggle,
                                        cx,
                                    ),
                                ))
                            }),
                    ),
                ),
        )
        .when(expanded, |this| {
            this.child(docker_compose_services_panel(
                context,
                super::service::DockerComposeServicesPanel {
                    project_name,
                    config_files,
                    project_key: project_key.to_string(),
                    services,
                    error,
                    open_menu_id,
                },
                cx,
            ))
        })
        .when(has_next, |this| {
            this.child(docker_row_separator(palette, 28.))
        })
}
