use rust_i18n::t;

use gpui::{Context, FontWeight, IntoElement, SharedString, div, prelude::*, px, relative, rgb};
use nyaterm_ui::NyaButton;

use super::super::super::NyaTermApp;
use crate::features::formatting::short_id;
use crate::features::view_widgets::connection_failure::FailedConnectionTarget;
use crate::features::view_widgets::connection_spinner;
use crate::models::{WorkspacePaneNode, WorkspaceSplitDirection};

impl NyaTermApp {
    fn workspace_reconnect_pending_state(&self, session_id: &str) -> impl IntoElement {
        let palette = self.theme_palette();
        let name = self
            .session
            .display_name(session_id)
            .unwrap_or_else(|| short_id(session_id).to_string());
        let detail = t!("savedConnections.connecting", name = name);
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .bg(self.shell_terminal_surface_color(self.theme_palette().ui_terminal_bg))
            .child(connection_spinner(
                SharedString::from(format!("reconnect-spinner-{session_id}")),
                rgb(palette.primary).into(),
                32.,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_1()
                    .max_w(px(320.))
                    .px_4()
                    .text_center()
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight(600.))
                            .text_color(rgb(palette.text))
                            .child(t!("tabCtx.reconnecting")),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(palette.text_dimmed))
                            .child(detail),
                    ),
            )
    }

    fn workspace_reconnect_failed_state(
        &mut self,
        session_id: String,
        error: String,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        self.connection_failure_state(
            Some(FailedConnectionTarget::Reconnect(session_id)),
            error,
            false,
            cx,
        )
    }

    pub(super) fn workspace_session_content(
        &mut self,
        session_id: String,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        // An orphaned session pane renders an empty terminal canvas: its view
        // state and/or catalog entry are gone while a stale tab/active id still
        // points at it. This happens when a failed RDP tab is closed and the
        // stale legacy split wins the next-tab selection, and when a backend
        // release error drops the view state before the UI cleanup.
        let reconnect_pending = self.session.start_reconnect_is_pending(&session_id);
        let terminal_tab = crate::models::WorkspaceTabId::from_layout_key(&session_id)
            .is_terminal_session();
        let remote_desktop_kind = self
            .session
            .metadata(&session_id)
            .is_some_and(|metadata| {
                matches!(
                    metadata.launch_config,
                    crate::models::SessionLaunchConfig::Rdp(_)
                        | crate::models::SessionLaunchConfig::Vnc(_)
                        | crate::models::SessionLaunchConfig::Spice(_)
                )
            });
        let orphan_session = terminal_tab
            && !self.session.has_session(&session_id)
            && !self.remote_desktop.is_session(&session_id)
            && !reconnect_pending
            && !self.session_is_sftp_only(&session_id);
        if orphan_session
            || (remote_desktop_kind
                && !self.remote_desktop.is_session(&session_id)
                && !reconnect_pending)
        {
            return self.empty_workspace_state(cx).into_any_element();
        }
        if self.is_remote_desktop_detached_fullscreen(&session_id)
            && let Some(host) = self.remote_desktop_fullscreen_window()
        {
            let palette = self.theme_palette();
            return div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .px_4()
                .text_center()
                .text_color(rgb(palette.text_muted))
                .child(t!("remoteDesktop.showingFullscreen"))
                .child(
                    NyaButton::new(
                        format!("rdp-return-from-fullscreen-{session_id}"),
                        t!("remoteDesktop.exitFullscreen"),
                    )
                    .icon("icons/session/exit-fullscreen.svg")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.exit_remote_desktop_fullscreen_from_window(
                            &session_id,
                            host.into(),
                            cx,
                        );
                    })),
                )
                .into_any_element();
        }
        let android_view = matches!(
            self.android.kind(&session_id),
            Some(
                nyaterm_core::models::android::AndroidViewKind::Files
                    | nyaterm_core::models::android::AndroidViewKind::Screen
            )
        );
        let terminal_view = !android_view
            && !self.remote_desktop.is_session(&session_id)
            && !self.session_is_sftp_only(&session_id);
        if !terminal_view && reconnect_pending {
            return self
                .workspace_reconnect_pending_state(&session_id)
                .into_any_element();
        }
        if !terminal_view
            && let Some(error) = self
                .session
                .start_reconnect_failure(&session_id)
                .map(str::to_string)
        {
            return self
                .workspace_reconnect_failed_state(session_id, error, cx)
                .into_any_element();
        }
        let content = if android_view {
            self.android_view(session_id.clone(), cx)
        } else if self.remote_desktop.is_session(&session_id) {
            // Detached fullscreen is handled above, including while reconnecting.
            // ActiveX remains on this window and still needs its normal viewport.
            self.remote_desktop_view(session_id.clone(), cx)
        } else if self.session_is_sftp_only(&session_id) {
            self.sftp_session_content(&session_id)
        } else {
            // Keep the input surface mounted so a failed retry still accepts
            // Enter and the existing scrollback remains available throughout.
            self.terminal_canvas_for(session_id.clone(), cx)
                .into_any_element()
        };
        self.with_session_notice_bar(&session_id, content, cx)
    }

    /// Content for one workspace tab: the owning root's pane tree when the
    /// session has a `pane_roots` projection (manual split or tmux control),
    /// otherwise the plain session view. tmux hosts also get their window
    /// strip under the tree. Both the workspace page and the terminal-window
    /// group renderer go through here so the projection cannot diverge.
    pub(super) fn workspace_tab_session_content(
        &mut self,
        session_id: String,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let tab_root = self.tab_root_for_session(&session_id);
        let Some(root) = self.shell.workspace_pane_root(&tab_root).cloned() else {
            return self.workspace_session_content(session_id, cx);
        };
        let host_is_hidden = !root.session_ids().iter().any(|id| id == &tab_root);
        let tree = self.render_workspace_pane_node(root, cx);
        let mut area = div()
            .size_full()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col();
        area = area.child(
            div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .flex()
                .flex_col()
                .child(tree),
        );
        if self.tmux.is_control_session(&tab_root) {
            area = area.child(self.tmux_window_strip(&tab_root, cx));
        }
        let content = area.into_any_element();
        if host_is_hidden {
            self.with_session_notice_bar(&tab_root, content, cx)
        } else {
            content
        }
    }

    pub(super) fn render_workspace_pane_node(
        &mut self,
        node: WorkspacePaneNode,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        match node {
            WorkspacePaneNode::Leaf { session_id } => {
                let content = self.workspace_session_content(session_id.clone(), cx);
                let focus_id = session_id.clone();
                let pane = div()
                    .id(SharedString::from(format!("workspace-leaf-{session_id}")))
                    .debug_selector(|| format!("workspace-leaf-{session_id}"))
                    .size_full()
                    .min_h_0()
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.activate_workspace_pane(focus_id.clone(), cx);
                        if this.android.kind(&focus_id)
                            == Some(nyaterm_core::models::android::AndroidViewKind::Files)
                        {
                            return;
                        }
                        if this.android.kind(&focus_id)
                            == Some(nyaterm_core::models::android::AndroidViewKind::Screen)
                        {
                            this.focus_android_screen(&focus_id, window, cx);
                        } else if this.remote_desktop.is_session(&focus_id) {
                            window.focus(this.remote_desktop.focus(), cx);
                        } else if !this.session_is_sftp_only(&focus_id) {
                            window.focus(this.terminal.input_focus(), cx);
                        }
                        cx.notify();
                    }));
                pane.child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .child(content),
                )
                .into_any_element()
            }
            WorkspacePaneNode::Split {
                id,
                direction,
                ratio_percent,
                first,
                second,
            } => {
                let first_el = self.render_workspace_pane_node(*first, cx);
                let second_el = self.render_workspace_pane_node(*second, cx);
                let divider = self.workspace_split_resize_handle(id.clone(), direction, cx);
                let primary_basis =
                    relative(WorkspacePaneNode::primary_weight(ratio_percent) / 100.);
                let secondary_basis =
                    relative(WorkspacePaneNode::secondary_weight(ratio_percent) / 100.);

                match direction {
                    WorkspaceSplitDirection::Horizontal => div()
                        .id(SharedString::from(format!("workspace-split-{id}")))
                        .size_full()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .flex_none()
                                .flex_basis(primary_basis)
                                .min_h(px(80.))
                                .overflow_hidden()
                                .child(first_el),
                        )
                        .child(divider)
                        .child(
                            div()
                                .flex_none()
                                .flex_basis(secondary_basis)
                                .min_h(px(80.))
                                .overflow_hidden()
                                .child(second_el),
                        )
                        .into_any_element(),
                    WorkspaceSplitDirection::Vertical => div()
                        .id(SharedString::from(format!("workspace-split-{id}")))
                        .size_full()
                        .min_h_0()
                        .min_w_0()
                        .flex()
                        .child(
                            div()
                                .flex_none()
                                .flex_basis(primary_basis)
                                .min_w(px(120.))
                                .overflow_hidden()
                                .child(first_el),
                        )
                        .child(divider)
                        .child(
                            div()
                                .flex_none()
                                .flex_basis(secondary_basis)
                                .min_w(px(120.))
                                .overflow_hidden()
                                .child(second_el),
                        )
                        .into_any_element(),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui::{
        AppContext as _, Context, Entity, Hsla, IntoElement, ParentElement as _, Render,
        RenderImage, Styled as _, TestAppContext, VisualTestContext, Window, div, rgb,
    };
    use nyaterm_core::test_support::TestTempDir;

    use crate::features::{NyaTermApp, test_support::app_with_visible_local_session};

    #[derive(Clone, Copy, Debug)]
    enum Stage {
        Empty,
        Pending,
        Failed,
        Terminal,
        ReconnectPending,
        ReconnectFailed,
    }

    struct WorkspaceBackgroundFixture {
        app: Entity<NyaTermApp>,
        stage: Stage,
    }

    impl Render for WorkspaceBackgroundFixture {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let stage = self.stage;
            let content = self.app.update(cx, |app, cx| match stage {
                Stage::Empty => app.empty_workspace_state(cx),
                Stage::Pending => app.pending_workspace_state().into_any_element(),
                Stage::Failed => app.failed_workspace_state(cx).into_any_element(),
                Stage::Terminal => app
                    .terminal_canvas_for("s0".to_string(), cx)
                    .into_any_element(),
                Stage::ReconnectPending => app
                    .workspace_reconnect_pending_state("s0")
                    .into_any_element(),
                Stage::ReconnectFailed => app
                    .workspace_reconnect_failed_state("s0".to_string(), String::new(), cx)
                    .into_any_element(),
            });
            div().size_full().flex().child(content)
        }
    }

    #[test]
    fn connecting_and_reconnecting_preserve_the_painted_workbench_background() {
        let root = TestTempDir::new("nyaterm-workspace-background");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "s0");
        let (terminal_color, expected_alpha) = cx.update_entity(&app, |app, cx| {
            app.sync_component_theme(cx);
            app.settings.set_background_content_opacity(35);
            let path = "wallpaper.png".to_string();
            app.shell.request_wallpaper(Some(path.clone()));
            app.shell.cache_wallpaper(
                path,
                Arc::new(RenderImage::new(vec![image::Frame::new(
                    image::RgbaImage::new(1, 1),
                )])),
                1,
                1,
            );
            let color = app.terminal_theme_palette().terminal_bg;
            let alpha = app.shell_surface_color(color).a;
            // The existing workbench paints this tint twice. Keep its appearance.
            (Hsla::from(rgb(color)), 1.0 - (1.0 - alpha).powi(2))
        });
        let fixture_app = app.clone();
        let (fixture, vcx) = cx.add_window_view(move |_, _| WorkspaceBackgroundFixture {
            app: fixture_app,
            stage: Stage::Empty,
        });
        let vcx: &mut VisualTestContext = vcx;
        for stage in [
            Stage::Empty,
            Stage::Pending,
            Stage::Failed,
            Stage::Terminal,
            Stage::ReconnectPending,
            Stage::ReconnectFailed,
        ] {
            vcx.update(|window, cx| {
                fixture.update(cx, |fixture, cx| {
                    fixture.stage = stage;
                    cx.notify();
                });
                _ = window.draw(cx);
                let mut transparency = 1.0;
                for quad in window.painted_quads() {
                    if quad.bounds.size.width.0 > 400.0
                        && quad.bounds.size.height.0 > 300.0
                        && let Some(color) = quad.background.as_solid()
                        && color.h == terminal_color.h
                        && color.s == terminal_color.s
                        && color.l == terminal_color.l
                    {
                        transparency *= 1.0 - color.a;
                    }
                }
                assert!(
                    (1.0 - transparency - expected_alpha).abs() < 0.0001,
                    "{stage:?} must preserve the workbench shading"
                );
            });
        }
    }
}
