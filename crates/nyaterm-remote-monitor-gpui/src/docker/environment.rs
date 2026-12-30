use crate::actions::{ContainerInteractionToken, RemoteMonitorAction};
use crate::panels::RemoteMonitorPanel;
use crate::presentation::DockerPresentationState;
use gpui::{App, Context, IntoElement, Window, div, prelude::*, px};
use nyaterm_i18n::t;
use nyaterm_remote_ops::docker::runtime::{ContainerEngine, ContainerSelection};
use nyaterm_ui::{NyaButton, NyaTabItem, NyaTabs};

impl ContainerInteractionToken {
    /// Capture the target at render time, including callbacks retained by virtual lists.
    pub(crate) fn listener<E: 'static>(
        self,
        cx: &Context<RemoteMonitorPanel>,
        callback: impl Fn(&mut RemoteMonitorPanel, &E, &mut Window, &mut Context<RemoteMonitorPanel>)
        + 'static,
    ) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        cx.listener(move |panel, event, window, cx| {
            if panel.dispatch(RemoteMonitorAction::CheckContainer(self), cx) {
                callback(panel, event, window, cx);
            }
        })
    }
}

pub(crate) fn environment_bar(
    state: &DockerPresentationState,
    guard: ContainerInteractionToken,
    metrics: nyaterm_ui::sizing::UiMetrics,
    cx: &Context<RemoteMonitorPanel>,
) -> impl IntoElement {
    let selected = match state.selection {
        ContainerSelection::Automatic => 0,
        ContainerSelection::Docker => 1,
        _ => 2,
    };
    let is_podman = state
        .resolved
        .as_ref()
        .is_some_and(|r| r.engine == ContainerEngine::Podman)
        || matches!(
            state.selection,
            ContainerSelection::Podman | ContainerSelection::PodmanRoot
        );
    let sudo_visible = is_podman
        && (state.resolved.as_ref().is_some_and(|r| r.can_sudo)
            || state.selection == ContainerSelection::PodmanRoot);
    let identity_index = usize::from(state.selection == ContainerSelection::PodmanRoot);
    let mut bar = div()
        .flex()
        .flex_col()
        .w_full()
        .flex_none()
        .gap(px(4.))
        .child(
            div().w_full().h(px(metrics.form_control_height())).child(
                NyaTabs::new("container-engine")
                    .metrics(metrics)
                    .items([
                        NyaTabItem::new(t!("containerManager.automatic").to_string()),
                        NyaTabItem::new("Docker"),
                        NyaTabItem::new("Podman"),
                    ])
                    .selected_index(selected)
                    .on_select(guard.listener(cx, move |panel, index: &usize, _, cx| {
                        let selection = match index {
                            0 => ContainerSelection::Automatic,
                            1 => ContainerSelection::Docker,
                            _ => ContainerSelection::Podman,
                        };
                        panel.dispatch(RemoteMonitorAction::SelectContainer(selection), cx);
                    })),
            ),
        );
    if sudo_visible {
        bar = bar.child(
            div().w_full().h(px(metrics.form_control_height())).child(
                NyaTabs::new("container-identity")
                    .metrics(metrics)
                    .items([
                        NyaTabItem::new(t!("containerManager.currentUser").to_string()),
                        NyaTabItem::new("sudo root"),
                    ])
                    .selected_index(identity_index)
                    .on_select(guard.listener(cx, |panel, index: &usize, _, cx| {
                        panel.dispatch(
                            RemoteMonitorAction::SelectContainer(if *index == 0 {
                                ContainerSelection::Podman
                            } else {
                                ContainerSelection::PodmanRoot
                            }),
                            cx,
                        );
                    })),
            ),
        );
    }
    if let Some(runtime) = &state.resolved {
        bar = bar.child(div().text_xs().child(runtime.description()));
    }
    if is_podman {
        bar = bar.child(
            div()
                .text_xs()
                .child(t!("containerManager.composeUnsupported").to_string()),
        );
    }
    if state.authorization_required {
        bar = bar.child(
            NyaButton::new(
                "container-authorize",
                t!("containerManager.authorize").to_string(),
            )
            .on_click(guard.listener(cx, |panel, _, window, cx| {
                panel.dispatch_in(RemoteMonitorAction::AuthorizeContainer, window, cx);
            })),
        );
    }
    bar
}
