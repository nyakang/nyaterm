use nyaterm_ui::visual::radius;
use std::time::{Duration, Instant};

use crate::models::{BottomPanelMode, NavItem, PanelResizeSide, PanelSide};
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, NavigationDirection, ObjectFit, Render,
    SharedString, Stateful, Window, canvas, deferred, div, img, prelude::*, px, rgb, rgba, svg,
};
use nyaterm_i18n::t;

use super::NyaTermApp;
use super::ai::AiFullAccessSetting;
use super::terminal::{FULL_SHELL_PAINT_COUNT, terminal_surface_paint_count};
use super::view_widgets::{
    full_window_input_layer, full_window_overlay_layer, modal_overlay_layer, modal_scrim_is_drawn,
    modal_scrim_owns_input, passive_overlay_layer, regional_overlay_layer,
    selectable_overlay_layer,
};
use crate::features::perf::{GpuiPerfContext, record_gpui_perf_sample};
use crate::features::runtime_jobs::ActivitySide;
use crate::theme::ThemePalette;

const WALLPAPER_TILE_ELEMENT_LIMIT: usize = 8192;
const WALLPAPER_TILE_MIN_SIZE: f32 = 8.;
pub(in crate::features) const SSH_AUTH_OVERLAY_PADDING_PX: f32 = 12.;

#[cfg(test)]
mod layout_tests;

/// Which overlays the root chrome should render this frame.
///
/// Computed from `NyaTermApp` directly. This used to be read back from a
/// snapshot the same `Render` pass had just published into `OverlayStore`,
/// with a fallback that recomputed exactly these expressions.
#[derive(Clone, Copy, Default)]
pub(in crate::features) struct OverlayFlags {
    tab_actions_open: bool,
    color_picker_open: bool,
    session_info_open: bool,
    multi_line_paste_open: bool,
    terminal_actions_open: bool,
    action_link_menu_open: bool,
    action_link_tooltip_open: bool,
    command_suggestions_open: bool,
    credential_suggestions_open: bool,
    locked: bool,
    quick_switch_open: bool,
    external_sync_open: bool,
    ssh_auth_open: bool,
    full_access_open: bool,
    mcp_approval_open: bool,
    job_menu_open: bool,
    favorites_menu_open: bool,
    path_menu_open: bool,
    upload_menu_open: bool,
    connection_editor_open: bool,
    quick_editor_open: bool,
    quick_details_open: bool,
    quick_variable_open: bool,
    activity_menu_open: bool,
    modal_child_open: bool,
    /// A dragged tab is previewing a dock zone over a pane.
    ///
    /// The preview is painted by this window, so a native page below it has to
    /// step aside for the duration of the drag.
    tab_dock_drop_open: bool,
    #[cfg(windows)]
    header_menu_open: bool,
    #[cfg(windows)]
    open_tabs_menu_open: bool,
    #[cfg(windows)]
    new_session_menu_open: bool,
}

impl OverlayFlags {
    /// Whether an overlay has to hide a native child painted in this window.
    ///
    /// This is [`Self::blocks_workspace_focus`] without the inline suggestion
    /// popups. Those are anchored to the terminal caret, take no workspace
    /// focus, and are usually nowhere near a page, so stepping the page aside
    /// for them makes it blink away on every keystroke and come back when the
    /// popup closes.
    pub(in crate::features) fn obscures_native_surface(self) -> bool {
        Self {
            command_suggestions_open: false,
            credential_suggestions_open: false,
            ..self
        }
        .blocks_workspace_focus()
    }

    pub(in crate::features) fn blocks_workspace_focus(self) -> bool {
        let Self {
            tab_actions_open,
            color_picker_open,
            session_info_open,
            multi_line_paste_open,
            terminal_actions_open,
            action_link_menu_open,
            action_link_tooltip_open: _,
            command_suggestions_open,
            credential_suggestions_open,
            locked,
            quick_switch_open,
            external_sync_open,
            ssh_auth_open,
            full_access_open,
            mcp_approval_open,
            job_menu_open,
            favorites_menu_open,
            path_menu_open,
            upload_menu_open,
            connection_editor_open,
            quick_editor_open,
            quick_details_open,
            quick_variable_open,
            activity_menu_open,
            modal_child_open,
            tab_dock_drop_open,
            #[cfg(windows)]
            header_menu_open,
            #[cfg(windows)]
            open_tabs_menu_open,
            #[cfg(windows)]
            new_session_menu_open,
        } = self;
        [
            tab_actions_open,
            color_picker_open,
            session_info_open,
            multi_line_paste_open,
            terminal_actions_open,
            action_link_menu_open,
            command_suggestions_open,
            credential_suggestions_open,
            locked,
            quick_switch_open,
            external_sync_open,
            ssh_auth_open,
            full_access_open,
            mcp_approval_open,
            job_menu_open,
            favorites_menu_open,
            path_menu_open,
            upload_menu_open,
            connection_editor_open,
            quick_editor_open,
            quick_details_open,
            quick_variable_open,
            activity_menu_open,
            modal_child_open,
            tab_dock_drop_open,
            #[cfg(windows)]
            header_menu_open,
            #[cfg(windows)]
            open_tabs_menu_open,
            #[cfg(windows)]
            new_session_menu_open,
        ]
        .into_iter()
        .any(|visible| visible)
    }
}

impl NyaTermApp {
    pub(in crate::features) fn copy_text_with_feedback(
        &self,
        key: &'static str,
        text: String,
        cx: &mut Context<Self>,
    ) -> bool {
        let target = cx
            .active_window()
            .or_else(|| self.shell.main_window().map(Into::into));
        self.copy_text_with_feedback_at(target, key, text, cx)
    }

    pub(in crate::features) fn copy_text_with_feedback_at(
        &self,
        target: Option<gpui::AnyWindowHandle>,
        key: &'static str,
        text: String,
        cx: &mut Context<Self>,
    ) -> bool {
        use nyaterm_i18n::t;
        use nyaterm_ui::notification::NyaNotificationKind;

        // Preserve whitespace and never include clipboard contents in feedback.
        let copied = !text.is_empty();
        if copied {
            cx.write_clipboard(
                gpui::ClipboardKind::Standard,
                gpui::ClipboardItem::new_string(text),
            );
        }
        self.notify_operation_at(
            target,
            key,
            if copied {
                NyaNotificationKind::Success
            } else {
                NyaNotificationKind::Warning
            },
            t!(if copied {
                "common.copied"
            } else {
                "common.nothingToCopy"
            })
            .to_string(),
            cx,
        );
        copied
    }

    /// Capture the initiating window before deferring across entity leases.
    pub(in crate::features) fn notify_operation(
        &self,
        key: impl Into<gpui::SharedString>,
        kind: nyaterm_ui::notification::NyaNotificationKind,
        message: String,
        cx: &mut Context<Self>,
    ) {
        let target = cx
            .active_window()
            .or_else(|| self.shell.main_window().map(Into::into));
        self.notify_operation_at(target, key, kind, message, cx);
    }

    pub(in crate::features) fn notify_background_operation(
        &self,
        key: impl Into<gpui::SharedString>,
        kind: nyaterm_ui::notification::NyaNotificationKind,
        message: String,
        cx: &mut Context<Self>,
    ) {
        self.notify_operation_at(
            self.shell.main_window().map(Into::into),
            key,
            kind,
            message,
            cx,
        );
    }

    pub(in crate::features) fn notify_operation_at(
        &self,
        target: Option<gpui::AnyWindowHandle>,
        key: impl Into<gpui::SharedString>,
        kind: nyaterm_ui::notification::NyaNotificationKind,
        message: String,
        cx: &mut Context<Self>,
    ) {
        let key = key.into();
        if let Some(target) = target {
            cx.defer(move |cx| {
                let _ = target.update(cx, |_, window, cx| {
                    use nyaterm_ui::notification::NyaNotificationWindowExt as _;
                    window.notify_operation(key, kind, message, cx);
                });
            });
        }
    }

    /// Run an app update after the current GPUI entity leases are released.
    ///
    /// The weak handle lets the deferred work disappear normally during application
    /// teardown instead of keeping the root entity alive until the callback runs.
    pub(in crate::features) fn defer_app_update(
        &self,
        cx: &mut Context<Self>,
        update: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
    ) {
        let app = cx.entity().downgrade();
        cx.defer(move |cx| {
            let Some(app) = app.upgrade() else {
                return;
            };
            app.update(cx, update);
        });
    }

    pub(in crate::features) fn gpui_perf_context(
        &self,
        flat_row_count: usize,
        cache_hit: Option<bool>,
    ) -> GpuiPerfContext {
        GpuiPerfContext {
            connection_count: self.connection_state.connections().len(),
            group_count: self.connection_state.groups().len(),
            flat_row_count,
            cache_hit,
            full_shell_paint_count: FULL_SHELL_PAINT_COUNT
                .load(std::sync::atomic::Ordering::Relaxed),
            surface_paint_count: terminal_surface_paint_count(),
            left_panel: self
                .current_left_panel()
                .map(|panel| panel.persistence_id()),
            right_panel: self
                .current_right_panel()
                .map(|panel| panel.persistence_id()),
            resize_active: self.shell.panel_resize_active(),
        }
    }

    pub(crate) fn start_after_window_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.apply_page_scroll_overlap(cx);
        self.shell.capture_renderer(window);
        if let Some(handle) = window.window_handle().downcast::<nyaterm_ui::NyaRoot>() {
            self.shell.remember_main_window(handle);
        }
        self.sync_native_window_material(cx);
        self.observe_system_appearance(window, cx);
        self.sync_component_theme(cx);
        // The connections panel renders from a snapshot, so it needs one before its
        // first paint. Later ones come from store replies and panel interactions.
        self.flush_connection_panel_snapshot(cx);
        self.flush_transfer_panel_snapshot(cx);
        self.flush_ai_panel_snapshot(cx);
        self.ensure_visible_notes_loaded(cx);
        self.refresh_window_render_inputs(window, cx);
        cx.observe_window_bounds(window, |this, window, cx| {
            let browser_was_visible = this.transfer_browser_is_visible();
            this.refresh_window_render_inputs(window, cx);
            this.constrain_session_info_to_viewport();
            this.transfer_browser_visibility_changed(browser_was_visible, cx);
        })
        .detach();
        self.ensure_shortcut_interceptor(cx);
        self.queue_cloud_sync_history_refresh(None, cx);
        self.queue_wallpaper_refresh(cx);
        self.start_runtime_data_plane_drain(cx);
        self.start_tunnel_event_drain(cx);
        self.start_translation_event_drain(cx);
        self.start_github_gist_auth_event_drain(cx);
        self.start_command_persistence_event_drain(cx);
        self.start_stats_event_drain(cx);
        self.start_gpu_event_drain(cx);
        self.start_npu_event_drain(cx);
        self.start_process_event_drain(cx);
        self.start_docker_event_drain(cx);
        self.start_transfer_event_drain(cx);
        self.start_ai_chat_event_drain(cx);
        self.start_ai_discovery_event_drain(cx);
        self.start_mcp_host_request_drain(cx);
        self.observe_mcp_approval_notification_activation(window, cx);
        self.start_recording_event_drain(cx);
        self.start_session_start_event_drain(cx);
        self.start_credential_autofill_match_drain(cx);
        self.start_remote_desktop_event_drain(cx);
        self.observe_remote_desktop_window_visibility(window, cx);
        self.start_prompt_activation_drain(window, cx);
        self.start_shell_persistence_debounce(cx);
        // The restored panel width decides which process-table sort columns exist, and
        // nothing has resized yet, so this is where the initial value goes in.
        // The first snapshot. Nothing has mutated yet, so no boundary has fired, and a
        // panel with no snapshot renders empty.
        self.flush_remote_panel_snapshots(cx);
        self.ensure_cursor_blink_clock(cx);
        self.ensure_header_status_clock(cx);
        // A focus request can only be honoured once its element exists, which is a
        // result of this paint; arming here is both cheap and the earliest correct
        // point.
        self.ensure_pending_focus_clock(cx);
        self.ensure_post_start_work_clock(cx);
        self.resume_startup_restore_if_unlocked(window, cx);

        self.observe_startup_restore_focus_activation(window, cx);

        self.ensure_terminal_focus_reporting(window, cx);
        self.ensure_rdp_focus_reporting(window, cx);
    }

    /// Occluding panels also hide the root hitbox. Share pointer lifecycle
    /// handlers so drags still update and finish over an open panel.
    fn workspace_pointer_boundary(
        &self,
        id: &'static str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(id)
            // Observe presses before child controls dismiss popups or toggle
            // panels. Popup dismissal and panel dismissal are separate clicks.
            .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, window, cx| {
                this.capture_floating_panel_press(event, window, cx);
            }))
            .capture_any_mouse_up(cx.listener(|this, event: &MouseUpEvent, window, cx| {
                if event.button == MouseButton::Left {
                    if cx.has_internal_drag() {
                        this.shell.panels.clear_floating_outside_press();
                    } else {
                        this.defer_floating_panel_outside_click(event.position, window, cx);
                    }
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| {
                    if this.dismiss_transfer_rename_if_open(cx) {
                        // 右键点击同样可能只关闭行内重命名，不能依赖后续菜单刷新。
                        this.defer_transfer_panel_snapshot_flush(cx);
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.shell
                    .panels
                    .cancel_floating_outside_drag(event.position);
                this.reconcile_root_pointer_interactions(event, cx);
                if event.dragging() {
                    this.update_transfer_browser_column_resize(event, cx);
                    this.update_asset_column_resize(f32::from(event.position.x), cx);
                    this.update_panel_resize(event, cx);
                    this.update_transfer_height_resize(event, cx);
                    this.update_ai_composer_resize(event, cx);
                    this.update_bottom_panel_resize(event, cx);
                    this.update_panel_stack_resize(event, cx);
                    this.update_workspace_split_resize(event, cx);
                }
                if this.maybe_send_terminal_any_motion_report(event, cx) {
                    return;
                }
                if this.update_terminal_local_mode_selection_drag(event, cx) {
                    return;
                }
                this.update_terminal_selection_drag(event, cx);
                if event.dragging() {
                    this.update_terminal_scrollbar_drag(event, cx);
                }
                this.update_action_link_hover(event, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, _, cx| {
                    this.finish_transfer_browser_column_resize(cx);
                    this.finish_asset_column_resize(cx);
                    this.finish_panel_resize(cx);
                    this.finish_transfer_height_resize(cx);
                    this.finish_ai_composer_resize(cx);
                    this.finish_bottom_panel_resize(cx);
                    this.finish_panel_stack_resize(cx);
                    this.finish_workspace_split_resize(cx);
                    if !this.finish_terminal_local_mode_selection(event, cx) {
                        this.finish_terminal_selection(event, cx);
                    }
                    this.finish_terminal_scrollbar_drag(cx);
                    this.clear_terminal_window_drop(cx);
                    this.clear_session_tab_drag(cx);
                }),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|this, event: &MouseUpEvent, _, cx| {
                    if this.finish_terminal_mouse_report(event, cx) {
                        cx.stop_propagation();
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|this, event: &MouseUpEvent, _, cx| {
                    if this.finish_terminal_mouse_report(event, cx) {
                        cx.stop_propagation();
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|this, _event: &MouseUpEvent, window, cx| {
                    if this.current_left_panel() == Some(NavItem::Transfers) {
                        cx.stop_propagation();
                        this.open_transfer_browser_history(1, window, cx);
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(|this, _event: &MouseUpEvent, window, cx| {
                    if this.current_left_panel() == Some(NavItem::Transfers) {
                        cx.stop_propagation();
                        this.open_transfer_browser_history(-1, window, cx);
                    }
                }),
            )
    }

    fn root_chrome(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        self.ensure_paint_theme_caches();
        let palette = self.theme_palette();
        let wallpaper = self.shell.wallpaper_asset().cloned();
        let wallpaper_opacity =
            (self.settings.summary().background_image_opacity.min(100) as f32) / 100.0;
        let wallpaper_fit = self.settings.summary().background_image_fit.clone();
        let root = self
            .workspace_pointer_boundary("nyaterm-root", cx)
            .key_context(crate::shortcuts::WORKSPACE_KEY_CONTEXT)
            .size_full()
            .relative()
            .bg(self.shell_background().root_color(palette.bg))
            .text_color(rgb(palette.text))
            .font(self.gpui_ui_font().font())
            .text_size(px(self.settings.summary().ui_font_size.clamp(12, 24) as f32))
            .child(self.session_tab_drag_listener_layer(cx))
            .child(self.spice_pointer_listener_layer(cx))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.cancel_internal_drag_on_escape(event, window, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.dismiss_workspace_menus_on_left_press(window, cx);
                }),
            )
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.handle_global_shortcut(event, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .when_some(wallpaper, |this, wallpaper| {
                if wallpaper_fit == "tile" {
                    let image = wallpaper.image().clone();
                    let dimensions = wallpaper.dimensions();
                    let layer = div()
                        .absolute()
                        .inset_0()
                        .overflow_hidden()
                        .opacity(wallpaper_opacity)
                        .child(
                            canvas(
                                |_, _, _| (),
                                move |bounds, (), window, _| {
                                    let viewport = (
                                        f32::from(bounds.size.width),
                                        f32::from(bounds.size.height),
                                    );
                                    let (tile_width, tile_height) = fit_wallpaper_tile_size(
                                        viewport,
                                        (dimensions.0 as f32, dimensions.1 as f32),
                                    );
                                    let (columns, rows) =
                                        wallpaper_tile_grid(viewport, (tile_width, tile_height));
                                    for row in 0..rows {
                                        for column in 0..columns {
                                            let tile_bounds = gpui::Bounds::new(
                                                gpui::point(
                                                    bounds.origin.x
                                                        + px(column as f32 * tile_width),
                                                    bounds.origin.y + px(row as f32 * tile_height),
                                                ),
                                                gpui::size(px(tile_width), px(tile_height)),
                                            );
                                            let _ = window.paint_image(
                                                tile_bounds,
                                                tile_bounds,
                                                gpui::Corners::default(),
                                                image.clone(),
                                                0,
                                                false,
                                            );
                                        }
                                    }
                                },
                            )
                            .size_full(),
                        );
                    return this.child(layer);
                }
                let object_fit = match wallpaper_fit.as_str() {
                    "contain" => ObjectFit::Contain,
                    "stretch" | "fill" => ObjectFit::Fill,
                    _ => ObjectFit::Cover,
                };
                let image = img(wallpaper.image().clone())
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .object_fit(object_fit)
                    .opacity(wallpaper_opacity);
                this.child(image)
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .size_full()
                    .child(self.title_bar(window, cx))
                    .child(self.workspace_surface(palette, window, cx)),
            );
        self.with_shortcut_action_handlers(root, cx)
    }

    fn workspace_surface(
        &mut self,
        palette: ThemePalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let started_at = Instant::now();
        let output = {
            let compact_layout = !cfg!(target_os = "macos");
            let focus = self.workspace_focus_active();
            let modern = self.workspace_modern_chrome();
            let left_rail_width = self.workspace_activity_bar_width(ActivitySide::Left);
            let right_rail_width = self.workspace_activity_bar_width(ActivitySide::Right);
            let has_left_activity_items = self.activity_side_has_items(ActivitySide::Left);
            let has_right_activity_items = self.activity_side_has_items(ActivitySide::Right);
            let left_overlay_mode = compact_layout && self.shell.viewport_size().0 < 1024.;
            let right_overlay_mode = compact_layout && self.shell.viewport_size().0 < 768.;
            // Floating selections are transient and independent from the
            // persisted docked active/open stacks.
            let floating_mode = self.shell.panel_is_floating();
            // While a native presentation scope exists a native child window is
            // composed above the owner's GPUI scene and owns the pointer inside
            // its rectangle. Panels that overlap it must join the owned overlay
            // popup instead of the owner scene, or they are both invisible and
            // unclickable. Every native child host registers in
            // `features::native_surface`; this reads that single answer.
            #[cfg(windows)]
            let native_presentation = self.native_surface_needed();
            #[cfg(not(windows))]
            let native_presentation = false;
            let left_floating = floating_mode
                .then(|| self.shell.floating_panel(PanelSide::Left))
                .flatten();
            let right_floating = floating_mode
                .then(|| self.shell.floating_panel(PanelSide::Right))
                .flatten();
            let left_drawer_open = has_left_activity_items
                && left_overlay_mode
                && self.shell.mobile_left_panel_open()
                && self.left_side_open();
            let right_drawer_open = has_right_activity_items
                && right_overlay_mode
                && self.shell.mobile_right_panel_open()
                && self.right_side_open();
            let mut surface = div()
                .flex()
                .flex_1()
                .min_h_0()
                .relative()
                .overflow_hidden()
                .bg(if modern {
                    self.shell_surface_color(palette.modern_shell_canvas())
                } else {
                    self.shell_transparent_color(palette.bg)
                })
                .when(modern, |this| {
                    this.pb(px(6.))
                        .when(!has_left_activity_items, |this| this.pl(px(6.)))
                        .when(!has_right_activity_items, |this| this.pr(px(6.)))
                })
                .when(has_left_activity_items && !focus, |this| {
                    this.child(self.activity_bar(ActivitySide::Left, cx))
                })
                .when(
                    has_left_activity_items
                        && self.left_side_open()
                        && !left_overlay_mode
                        && !floating_mode,
                    |this| {
                        this.child(self.sidebar(false, window, cx))
                            .child(self.panel_resize_handle(PanelResizeSide::Left, cx))
                    },
                )
                .when_some(
                    left_floating.filter(|_| self.workspace_focus_panel_pinned(PanelSide::Left)),
                    |this, panel| {
                        this.child(
                            div()
                                .w(px(self.shell.left_panel_width()))
                                .h_full()
                                .flex()
                                .flex_col()
                                .child(self.floating_side_panel(
                                    PanelSide::Left,
                                    panel,
                                    window,
                                    cx,
                                )),
                        )
                        .child(self.panel_resize_handle(PanelResizeSide::Left, cx))
                    },
                )
                .child(self.main_surface(cx))
                .when_some(
                    right_floating.filter(|_| self.workspace_focus_panel_pinned(PanelSide::Right)),
                    |this, panel| {
                        this.child(self.panel_resize_handle(PanelResizeSide::Right, cx))
                            .child(
                                div()
                                    .w(px(self.shell.right_panel_width()))
                                    .h_full()
                                    .flex()
                                    .flex_col()
                                    .child(self.floating_side_panel(
                                        PanelSide::Right,
                                        panel,
                                        window,
                                        cx,
                                    )),
                            )
                    },
                )
                .when(
                    has_right_activity_items
                        && self.right_side_open()
                        && !right_overlay_mode
                        && !floating_mode,
                    |this| {
                        this.child(self.panel_resize_handle(PanelResizeSide::Right, cx))
                            .child(self.right_panel(false, window, cx))
                    },
                )
                .when(has_right_activity_items && !focus, |this| {
                    this.child(self.activity_bar(ActivitySide::Right, cx))
                });

            if focus
                && (self.shell.bottom_panel_mode() != BottomPanelMode::Hidden
                    || self.shell.command_bar_visible())
            {
                let left = if self.workspace_focus_panel_pinned(PanelSide::Left)
                    && left_floating.is_some()
                {
                    self.shell.left_panel_width()
                } else {
                    0.
                };
                let right = if self.workspace_focus_panel_pinned(PanelSide::Right)
                    && right_floating.is_some()
                {
                    self.shell.right_panel_width()
                } else {
                    0.
                };
                // Temporary tools must not change the terminal grid. Side panels
                // explicitly pinned by the user still reserve their own space.
                let bottom = self
                    .workspace_pointer_boundary("focus-bottom-panel", cx)
                    .debug_selector(|| "focus-bottom-panel".into())
                    .absolute()
                    .bottom_0()
                    .left(px(left))
                    .right(px(right))
                    .flex()
                    .flex_col()
                    .occlude()
                    .shadow_lg()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(self.bottom_panel_resize_handle(cx))
                    .child(self.bottom_panel_view(cx))
                    .into_any_element();
                surface = surface.child(floating_panel_layer(native_presentation, bottom));
            }

            if let Some(panel) =
                left_floating.filter(|_| !self.workspace_focus_panel_pinned(PanelSide::Left))
            {
                let width = self.shell.left_panel_width();
                let panel = self
                    .workspace_pointer_boundary("floating-left-panel", cx)
                    .occlude()
                    .debug_selector(|| "floating-left-panel".into())
                    .absolute()
                    .when(modern, |this| {
                        this.top(px(6.))
                            .bottom(px(6.))
                            .left(px(left_rail_width + 6.))
                            .rounded(radius::FLOATING)
                            .overflow_hidden()
                            .border_1()
                            .border_color(rgba(palette.modern_card_border_rgba()))
                            .bg(self.shell_surface_color(palette.modern_island_surface()))
                    })
                    .when(!modern, |this| {
                        this.top_0()
                            .bottom_0()
                            .left(px(left_rail_width))
                            .border_r_1()
                            .border_color(rgb(palette.border))
                            .bg(self.shell_surface_color(palette.surface))
                    })
                    .w(px(width))
                    .flex()
                    .shadow_lg()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(div().flex_1().min_w_0().child(self.floating_side_panel(
                        PanelSide::Left,
                        panel,
                        window,
                        cx,
                    )))
                    .child(self.panel_resize_handle(PanelResizeSide::Left, cx))
                    .into_any_element();
                surface = surface.child(floating_panel_layer(native_presentation, panel));
            }

            if let Some(panel) =
                right_floating.filter(|_| !self.workspace_focus_panel_pinned(PanelSide::Right))
            {
                let width = self.shell.right_panel_width();
                let panel = self
                    .workspace_pointer_boundary("floating-right-panel", cx)
                    .occlude()
                    .debug_selector(|| "floating-right-panel".into())
                    .absolute()
                    .when(modern, |this| {
                        this.top(px(6.))
                            .bottom(px(6.))
                            .right(px(right_rail_width + 6.))
                            .rounded(radius::FLOATING)
                            .overflow_hidden()
                            .border_1()
                            .border_color(rgba(palette.modern_card_border_rgba()))
                            .bg(self.shell_surface_color(palette.modern_island_surface()))
                    })
                    .when(!modern, |this| {
                        this.top_0()
                            .bottom_0()
                            .right(px(right_rail_width))
                            .border_l_1()
                            .border_color(rgb(palette.border))
                            .bg(self.shell_surface_color(palette.surface))
                    })
                    .w(px(width))
                    .flex()
                    .shadow_lg()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(self.panel_resize_handle(PanelResizeSide::Right, cx))
                    .child(div().flex_1().min_w_0().child(self.floating_side_panel(
                        PanelSide::Right,
                        panel,
                        window,
                        cx,
                    )))
                    .into_any_element();
                surface = surface.child(floating_panel_layer(native_presentation, panel));
            }

            if left_drawer_open || right_drawer_open {
                surface = surface.child(
                    full_window_input_layer("mobile-panel-backdrop")
                        .bg(nyaterm_ui::dialog::Backdrop::Standard.color(palette))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let browser_was_visible = this.transfer_browser_is_visible();
                            this.shell.close_mobile_panels();
                            this.transfer_browser_visibility_changed(browser_was_visible, cx);
                            cx.notify();
                        })),
                );
            }

            if left_drawer_open {
                surface = surface.child(
                    div()
                        .id("mobile-left-drawer")
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(px(left_rail_width))
                        .flex()
                        .shadow_lg()
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .h_full()
                                .flex()
                                .flex_col()
                                .child(self.mobile_drawer_header("mobile-left-close", true, cx))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_h_0()
                                        .flex()
                                        .child(self.sidebar(true, window, cx)),
                                ),
                        ),
                );
            }

            if right_drawer_open {
                surface = surface.child(
                    div()
                        .id("mobile-right-drawer")
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right(px(right_rail_width))
                        .flex()
                        .shadow_lg()
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .h_full()
                                .flex()
                                .flex_col()
                                .child(self.mobile_drawer_header("mobile-right-close", false, cx))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_h_0()
                                        .flex()
                                        .child(self.right_panel(true, window, cx)),
                                ),
                        ),
                );
            }

            surface.into_any_element()
        };
        record_gpui_perf_sample(
            "workspace_surface",
            started_at.elapsed(),
            self.gpui_perf_context(0, None),
        );
        output
    }

    fn mobile_drawer_header(
        &self,
        id: &'static str,
        left: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        div()
            .h(px(40.))
            .flex_none()
            .flex()
            .items_center()
            .justify_end()
            .px_2()
            .border_b_1()
            .border_color(rgb(palette.border))
            .bg(self.shell_surface_color(palette.surface))
            .child(
                div()
                    .id(id)
                    .size(px(26.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(radius::SMALL)
                    .text_color(rgb(palette.text_muted))
                    .cursor_pointer()
                    .hover(|this| this.bg(rgb(palette.hover)).text_color(rgb(palette.text)))
                    .child(
                        svg()
                            .size(px(16.))
                            .path("icons/window/close.svg")
                            .text_color(rgb(palette.text_muted)),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let browser_was_visible = this.transfer_browser_is_visible();
                        if left {
                            this.shell.close_mobile_panel(PanelSide::Left);
                        } else {
                            this.shell.close_mobile_panel(PanelSide::Right);
                        }
                        this.transfer_browser_visibility_changed(browser_was_visible, cx);
                        cx.notify();
                    })),
            )
    }

    /// Derived once from the authoritative feature state; shared by root
    /// rendering and native child visibility. Never stored as mutable app state.
    pub(in crate::features) fn root_overlay_visibility(
        &mut self,
        cx: &mut Context<Self>,
    ) -> OverlayFlags {
        let terminal_overlays = self.terminal.overlay_visibility();
        OverlayFlags {
            tab_actions_open: self.session.dialog_tab_actions_target().is_some(),
            color_picker_open: self.session.dialog_color_picker_is_open(),
            session_info_open: self.session.dialog_session_info_is_open(),
            multi_line_paste_open: terminal_overlays.paste_review,
            terminal_actions_open: terminal_overlays.actions,
            action_link_menu_open: terminal_overlays.action_link_menu,
            action_link_tooltip_open: terminal_overlays.action_link_tooltip,
            command_suggestions_open: self.terminal.command_suggestions_open(),
            credential_suggestions_open: self.terminal.credential_suggestions_open(),
            locked: self.security.screen_locked(),
            quick_switch_open: self.quick_switch_open(cx),
            external_sync_open: self.active_external_editor_sync_prompt().is_some(),
            ssh_auth_open: self.session.prompt_has_active_ssh_auth(),
            full_access_open: self.pending_ai_full_access().is_some(),
            mcp_approval_open: !self.mcp_pending_approval_requests().is_empty(),
            job_menu_open: self.transfer.transfer_job_menu().is_some(),
            favorites_menu_open: self.transfer.browser_view().favorites_menu.is_some(),
            path_menu_open: self.transfer.browser_view().path_menu.is_some(),
            upload_menu_open: self.transfer.browser_view().upload_menu.is_some(),
            connection_editor_open: self.connection_state.inline_editor_panel_draft().is_some(),
            quick_editor_open: self.commands.quick_editor_is_inline(),
            quick_details_open: self.commands.quick_details().is_some(),
            quick_variable_open: self.commands.quick_variables_open(cx),
            activity_menu_open: self.shell.activity_bar_context_menu().is_some(),
            modal_child_open: self.modal_child_window_is_open_or_pending(),
            tab_dock_drop_open: self.shell.terminal_window_drop_active(),
            #[cfg(windows)]
            header_menu_open: self.shell.header_status_menu_is_open(),
            #[cfg(windows)]
            open_tabs_menu_open: self.shell.open_tabs_menu_is_open(),
            #[cfg(windows)]
            new_session_menu_open: self.shell.new_session_menu_is_open(),
        }
    }

    /// Puts the keyboard back in the application on any press it receives.
    ///
    /// A native child window - a page, an RDP or VNC surface - keeps the
    /// platform keyboard focus even when the press lands on the application's
    /// own pixels: no window system moves focus off a focused child because its
    /// parent was clicked. The pane the user just clicked then receives nothing
    /// and every keystroke keeps landing in the page's own input box.
    ///
    /// The listener has to be registered while an element paints, and GPUI only
    /// delivers a press to it when the press was the application's own: one a
    /// native child received is dispatched with `native_child_dispatch` and
    /// skipped here, so a page being clicked in cannot lose the keyboard to it.
    fn keyboard_press_probe(cx: &mut Context<Self>) -> impl IntoElement {
        let app = cx.weak_entity();
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let app = app.clone();
                window.on_mouse_event(move |_: &MouseDownEvent, phase, window, cx| {
                    if !phase.bubble() {
                        return;
                    }
                    let _ = app.update(cx, |this, cx| {
                        this.reclaim_keyboard_from_native_children(window, cx);
                    });
                });
            },
        )
        .absolute()
        .inset_0()
    }

    fn reclaim_keyboard_from_native_children(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focused = self.active_workspace_tab();
        // The page the press belongs to is the one whose pane is focused; every
        // other page has to hand the keyboard back.
        let released = self.browser.release_keyboards_except(focused.as_deref());
        crate::features::browser::focus_browser_chrome(window);
        if released {
            cx.notify();
        }
    }

    fn dismiss_workspace_menus_on_left_press(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let transfer_rename_dismissed = self.dismiss_transfer_rename_if_open(cx);
        let remote_menus_open = self.remote_ops.docker_menus_open();
        let ai_menus_open = self.ai.transient_menus_are_open();
        let changed = self.shell.close_root_menus() || remote_menus_open || ai_menus_open;
        if transfer_rename_dismissed {
            // 传输面板独立维护快照；根层点击关闭行内重命名后也要同步它。
            self.defer_transfer_panel_snapshot_flush(cx);
        }
        if changed {
            if remote_menus_open {
                self.remote_ops.close_docker_menus();
                self.defer_remote_panel_snapshot_flush(cx);
            }
            if ai_menus_open {
                if self.ai.history_is_open() {
                    self.close_ai_history(window, cx);
                }
                self.ai.close_transient_menus();
                self.defer_ai_panel_snapshot_flush(cx);
            }
            cx.notify();
        }
    }

    /// Observe the original press without consuming or replaying native input.
    pub(in crate::features) fn handle_native_overlay_outside_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button == MouseButton::Left {
            // Snapshot eligibility before closing menus. The same observation
            // can be followed by owner capture, which must preserve this result.
            self.defer_native_floating_panel_outside_press(event.position, window, cx);
            self.dismiss_workspace_menus_on_left_press(window, cx);
        } else {
            self.shell.panels.clear_floating_outside_press();
        }
        // Keep the existing native outside-menu behavior for auxiliary buttons.
        self.shell.close_root_menus();
        self.session.dialog_close_tab_actions();
        self.close_tab_color_picker(cx);
        self.close_action_link_menu(cx);
        self.close_activity_bar_context_menu(cx);
        self.close_transfer_job_menu(cx);
        self.close_transfer_browser_favorites_menu(cx);
        self.close_transfer_browser_path_menu(cx);
        self.close_transfer_browser_upload_menu(cx);
        cx.notify();
    }

    /// Everything this window draws while the application lock is up.
    ///
    /// Deliberately minimal: the workspace surface, its chrome and every overlay
    /// layer are absent, so nothing the lock covers is painted under or over the
    /// lock screen. Native surfaces are handled by the pre-render sync calls,
    /// which read the locked flag rather than this tree.
    fn locked_root(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        self.ensure_paint_theme_caches();
        let palette = self.theme_palette();
        div()
            .id("nyaterm-locked-root")
            .debug_selector(|| "nyaterm-locked-root".to_string())
            .size_full()
            .relative()
            .bg(self.shell_background().root_color(palette.bg))
            .text_color(rgb(palette.text))
            .font(self.gpui_ui_font().font())
            .text_size(px(self.settings.summary().ui_font_size.clamp(12, 24) as f32))
            .child(modal_overlay_layer(self.lock_screen_overlay(window, cx)))
    }

    fn overlay_host(
        &mut self,
        content: Stateful<Div>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let app = cx.weak_entity();
        window.on_native_overlay_outside_mouse_down(move |event, window, cx| {
            let _ = app.update(cx, |this, cx| {
                this.handle_native_overlay_outside_mouse_down(event, window, cx);
            });
        });
        let overlay = self.root_overlay_visibility(cx);
        let full_access_confirmation = self.pending_ai_full_access();
        self.schedule_mcp_approval_dialog(window, cx);

        content
            .child(Self::keyboard_press_probe(cx))
            .when(overlay.tab_actions_open, |this| {
                this.child(regional_overlay_layer(
                    "tab-actions-input-layer",
                    self.tab_actions_overlay(window, cx),
                ))
            })
            .when(overlay.color_picker_open, |this| {
                this.child(regional_overlay_layer(
                    "tab-color-input-layer",
                    self.tab_color_picker_overlay(cx),
                ))
            })
            .when(overlay.session_info_open, |this| {
                this.child(selectable_overlay_layer(
                    "session-info-input-layer",
                    self.session_info_overlay(cx),
                ))
            })
            .when(overlay.job_menu_open, |this| {
                this.child(full_window_overlay_layer(
                    "transfer-job-menu-input-layer",
                    self.transfer_job_menu_overlay(cx),
                ))
            })
            .when(overlay.external_sync_open, |this| {
                this.child(full_window_overlay_layer(
                    "transfer-external-sync-input-layer",
                    self.transfer_external_sync_prompt_overlay(cx),
                ))
            })
            .when(overlay.favorites_menu_open, |this| {
                this.child(full_window_overlay_layer(
                    "transfer-favorites-menu-input-layer",
                    self.transfer_browser_favorites_menu_overlay(window, cx),
                ))
            })
            .when(overlay.path_menu_open, |this| {
                this.child(full_window_overlay_layer(
                    "transfer-path-menu-input-layer",
                    self.transfer_browser_path_menu_overlay(window, cx),
                ))
            })
            .when(overlay.upload_menu_open, |this| {
                this.child(full_window_overlay_layer(
                    "transfer-upload-menu-input-layer",
                    self.transfer_browser_upload_menu_overlay(cx),
                ))
            })
            .when(overlay.multi_line_paste_open, |this| {
                this.child(full_window_overlay_layer(
                    "multi-line-paste-input-layer",
                    self.multi_line_paste_overlay(cx),
                ))
            })
            .when(overlay.terminal_actions_open, |this| {
                this.child(full_window_overlay_layer(
                    "terminal-actions-input-layer",
                    self.terminal_actions_overlay(cx),
                ))
            })
            .when(overlay.action_link_menu_open, |this| {
                this.child(regional_overlay_layer(
                    "action-link-menu-input-layer",
                    self.action_link_menu_overlay(cx),
                ))
            })
            .when(
                overlay.action_link_tooltip_open
                    && !overlay.action_link_menu_open
                    && !self.translation.dialog_is_open(),
                |this| this.child(passive_overlay_layer(self.action_link_tooltip_overlay(cx))),
            )
            .when(overlay.command_suggestions_open, |this| {
                this.child(regional_overlay_layer(
                    "command-suggestions",
                    self.command_suggestions_overlay(
                        nyaterm_ui::overlay::window_overlay_bounds(window),
                        cx,
                    ),
                ))
            })
            .when(overlay.credential_suggestions_open, |this| {
                this.child(regional_overlay_layer(
                    "credential-suggestions",
                    self.credential_suggestions_overlay(
                        nyaterm_ui::overlay::window_overlay_bounds(window),
                        cx,
                    ),
                ))
            })
            .when_some(
                overlay
                    .connection_editor_open
                    .then(|| self.connection_state.inline_editor_panel_draft())
                    .flatten(),
                |this, editor| {
                    this.child(full_window_overlay_layer(
                        "connection-editor-input-layer",
                        self.connection_editor_panel(
                            editor,
                            (
                                f32::from(window.viewport_size().width),
                                f32::from(window.viewport_size().height),
                            ),
                            cx,
                        ),
                    ))
                },
            )
            .when(
                self.commands.macros.recording.is_some()
                    || self.commands.macros.running.is_some()
                    || self.commands.scripts.runs.iter().any(|run| !run.finished)
                    || self.session.active_id().is_some_and(|id| {
                        let summary = self.session_triggers_summary(id);
                        summary.muted || summary.tripped
                    }),
                |this| {
                    this.child(
                        div()
                            .absolute()
                            .top(px(48.))
                            .right(px(16.))
                            .child(self.terminal_macro_controls(cx)),
                    )
                },
            )
            .when(overlay.quick_editor_open, |this| {
                this.child(full_window_overlay_layer(
                    "quick-command-editor-input-layer",
                    self.commands
                        .quick_editor()
                        .expect("inline editor")
                        .clone()
                        .cached(crate::features::layout::cached_panel_style())
                        .into_any_element(),
                ))
            })
            .when(overlay.quick_details_open, |this| {
                this.child(full_window_overlay_layer(
                    "quick-command-details-input-layer",
                    self.quick_command_details_overlay(cx),
                ))
            })
            .when(overlay.quick_variable_open, |this| {
                this.child(full_window_overlay_layer(
                    "quick-command-variable-input-layer",
                    self.quick_command_variable_prompt_overlay(cx),
                ))
            })
            .when(overlay.quick_switch_open, |this| {
                this.child(full_window_overlay_layer(
                    "quick-switch-input-layer",
                    self.quick_switch_overlay(cx),
                ))
            })
            .when(overlay.activity_menu_open, |this| {
                this.child(regional_overlay_layer(
                    "activity-context-input-layer",
                    self.activity_bar_context_menu_overlay(window, cx),
                ))
            })
            .when_some(
                overlay
                    .full_access_open
                    .then_some(full_access_confirmation)
                    .flatten(),
                |this, setting| {
                    this.child(full_window_overlay_layer(
                        "ai-full-access-confirmation-layer",
                        self.ai_full_access_confirmation_overlay(setting, cx),
                    ))
                },
            )
            // Below the lock screen on purpose: both layers share
            // `APP_OVERLAY_PRIORITY`, so insertion order decides, and a layer
            // painted above the lock screen would swallow the pointer input the
            // lock screen needs.
            //
            // Windows disables the owner HWND and X11/Wayland both set a modal
            // hint and have GPUI drop input to a blocked parent, so there the
            // scrim is a passive visual cue: an active layer would also let a
            // native-child overlay claim the whole client area with an owned
            // input popup raised above the dialog itself.
            //
            // macOS is the exception. Our fork's AppKit modal session is pumped
            // from a timer while `[NSApp run]` owns the event loop, so GPUI's own
            // view handlers still dispatch clicks to the owner. There the scrim
            // must be a real input boundary or the dimmed main window stays
            // clickable behind the child (see `modal_scrim_owns_input`).
            .when(modal_scrim_is_drawn() && overlay.modal_child_open, |this| {
                if modal_scrim_owns_input() {
                    this.child(full_window_overlay_layer(
                        "modal-owner-scrim-input-layer",
                        self.modal_owner_scrim(),
                    ))
                } else {
                    this.child(passive_overlay_layer(self.modal_owner_scrim()))
                }
            })
            // Background SSH operations can request credentials while another
            // overlay is open, so authentication must be the topmost overlay.
            // A native connection editor is a separate OS window and paints the
            // same prompt itself; keeping the main-window copy would show two
            // cards when the editor does not fully cover this window.
            .when(
                overlay.ssh_auth_open && !self.connection_state.editor_window_is_open_or_pending(),
                |this| this.child(self.ssh_auth_prompt_layer(cx)),
            )
    }

    fn ai_full_access_confirmation_overlay(
        &mut self,
        setting: AiFullAccessSetting,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let target = match setting {
            AiFullAccessSetting::ExternalAgent => t!("ai.externalPermission"),
            AiFullAccessSetting::Codex => t!("ai.codex.title"),
            AiFullAccessSetting::ClaudeCode => t!("ai.claude.title"),
            AiFullAccessSetting::McpHost => t!("ai.mcp.title"),
        };
        div()
            .id("ai-full-access-confirmation")
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(nyaterm_ui::dialog::Backdrop::Sensitive.color(self.theme_palette()))
            .on_click(cx.listener(|this, _, _, cx| this.cancel_ai_full_access(cx)))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    this.cancel_ai_full_access(cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .id("ai-full-access-confirmation-card")
                    .w(px(440.))
                    .p_5()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .rounded(radius::CARD)
                    .border_1()
                    .border_color(rgb(palette.danger))
                    .bg(rgb(palette.surface))
                    .shadow_lg()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_TITLE_REMS)
                            .text_color(rgb(palette.danger))
                            .child(t!("ai.fullAccess.confirmTitle")),
                    )
                    .child(format!(
                        "{}\n\n{}",
                        target,
                        t!("ai.fullAccess.confirmMessage")
                    ))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap_2()
                            .child(overlay_button(
                                "ai-full-access-cancel",
                                t!("common.cancel"),
                                palette,
                                false,
                                cx.listener(|this, _, _, cx| this.cancel_ai_full_access(cx)),
                            ))
                            .child(overlay_button(
                                "ai-full-access-confirm",
                                t!("common.confirm"),
                                palette,
                                true,
                                cx.listener(|this, _, _, cx| this.confirm_ai_full_access(cx)),
                            )),
                    ),
            )
    }

    fn reconcile_root_pointer_interactions(
        &mut self,
        event: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) {
        self.recover_terminal_mouse_report_after_lost_mouse_up(event, cx);
        if event.dragging() {
            return;
        }
        self.shell.panels.clear_floating_outside_press();
        self.finish_transfer_browser_column_resize(cx);
        self.finish_asset_column_resize(cx);
        self.finish_panel_resize(cx);
        self.finish_transfer_height_resize(cx);
        self.finish_bottom_panel_resize(cx);
        self.finish_panel_stack_resize(cx);
        self.finish_workspace_split_resize(cx);
        self.recover_terminal_selection_after_lost_mouse_up(cx);
        self.finish_terminal_scrollbar_drag(cx);
        self.clear_terminal_window_drop(cx);
        self.clear_session_tab_drag(cx);
    }

    pub(in crate::features) fn cancel_pointer_interactions(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.shell.set_activity_bar_drop_target(None) {
            cx.notify();
        }
        self.shell.panels.clear_floating_outside_press();
        if let Some(controller) = &self.desktop_controller {
            let _ = controller.update(cx, |controller, _| {
                controller.update_tab_drag(|drag| drag.cancel());
            });
        }
        self.finish_transfer_browser_column_resize(cx);
        self.finish_asset_column_resize(cx);
        self.finish_panel_resize(cx);
        self.finish_transfer_height_resize(cx);
        self.finish_bottom_panel_resize(cx);
        self.finish_panel_stack_resize(cx);
        self.finish_workspace_split_resize(cx);
        self.cancel_terminal_mouse_report(window.modifiers(), cx);
        self.cancel_terminal_selection_drag(cx);
        self.finish_terminal_scrollbar_drag(cx);
        self.clear_terminal_window_drop(cx);
        self.clear_drop_hover(cx);
        if self.transfer.finish_browser_drag_selection() {
            cx.notify();
        }
        self.transfer.cancel_browser_selection_click();
    }

    /// Whether the main window should be held back for a modal child window.
    ///
    /// These windows hold editable drafts or shared input state, so the main
    /// window must not be edited underneath them. Deliberately absent: the
    /// remote file editor, which is an independent document window, and the
    /// external-editor prompt, which is a topmost `PopUp` that must not block
    /// the workspace it is reporting on. Settings is also absent -- it is a
    /// workspace tab, so opening it must never disable the main window.
    ///
    /// The pending state counts: a child window is opened from a deferred
    /// callback, and without it the main window would be live for the frames in
    /// between.
    pub(in crate::features) fn modal_child_window_is_open_or_pending(&self) -> bool {
        self.commands.automation.window.is_open_or_pending()
            || self.connection_state.editor_window_is_open_or_pending()
            || self.export_wizard_is_open_or_pending()
            || self.commands.quick_editor_window_is_open_or_pending()
            || self.sync_input.window_is_open_or_pending()
            || self.networktools.config_window_is_open_or_pending()
    }

    /// Dims the main window while a modal child window owns a draft.
    ///
    /// The layer that mounts this decides whether it also owns pointer input:
    /// passive where the platform blocks the owner, active on macOS where the
    /// timer-pumped AppKit modal session cannot stop GPUI's own event dispatch.
    fn modal_owner_scrim(&self) -> impl IntoElement {
        div()
            .id("modal-owner-scrim")
            .absolute()
            .inset_0()
            .bg(rgba(0x00000066))
    }

    pub(in crate::features) fn ssh_auth_prompt_layer(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        full_window_overlay_layer(
            "ssh-auth-prompt-input-layer",
            self.ssh_auth_prompt_overlay(cx),
        )
    }

    pub(in crate::features) fn ssh_auth_prompt_overlay(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // Prompt activation and nested-dialog restore only request focus; the
        // request becomes satisfiable once this layer exists, which is a result
        // of a paint. Arming here is the point where "the input now exists"
        // first holds on every mount site (main window, editor child window).
        self.ensure_pending_focus_clock(cx);
        let host_key_prompt = self.session.prompt_active_host_key().cloned();
        let agent_prompt = self.session.prompt_active_agent().cloned();
        let credential_prompt = self.session.prompt_active_credential().cloned();
        let keyboard_interactive_prompt =
            self.session.prompt_active_keyboard_interactive().cloned();
        let dialog_width = if keyboard_interactive_prompt.is_some() {
            384.
        } else {
            416.
        };
        div()
            .id(SharedString::from("ssh-auth-prompt-overlay"))
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .right_0()
            .bg(nyaterm_ui::dialog::Backdrop::Sensitive.color(self.theme_palette()))
            .flex()
            .items_center()
            .justify_center()
            .p(px(SSH_AUTH_OVERLAY_PADDING_PX))
            .track_focus(self.session.prompt_credential_focus())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                if !this.focus_active_ssh_prompt_input(window, cx) {
                    window.focus(this.session.prompt_credential_focus(), cx);
                }
                cx.notify();
            }))
            .child(
                div()
                    .w(px(dialog_width))
                    .max_w_full()
                    .min_h_0()
                    .when_some(host_key_prompt, |this, prompt| {
                        this.child(self.host_key_prompt_banner(prompt, cx))
                    })
                    .when_some(agent_prompt, |this, prompt| {
                        this.child(self.agent_prompt_banner(prompt, cx))
                    })
                    .when_some(credential_prompt, |this, prompt| {
                        this.child(self.credential_prompt_banner(prompt, cx))
                    })
                    .when_some(keyboard_interactive_prompt, |this, prompt| {
                        this.child(self.keyboard_interactive_prompt_banner(prompt, cx))
                    }),
            )
    }
}

/// Presents a floating workspace panel above a native child window.
///
/// The panel keeps its layout slot, ids, focus handles and event tree; only its
/// primitives and input regions move into the owned overlay popup, which is the
/// only GPUI surface composed above the ActiveX RDP child. Painting it in the
/// owner scene instead would leave it behind the child window: invisible, and
/// with every click inside the RDP rectangle going to the remote session.
fn floating_panel_layer(present_above_native: bool, panel: AnyElement) -> AnyElement {
    // Main-surface dividers are deferred at priority 0 and registered first.
    // Keep that priority: this panel paints after them, its nested resize handle
    // paints after the panel, and app overlays at priority 1 remain above both.
    let panel = if present_above_native {
        nyaterm_ui::nya_region_overlay(panel).into_any_element()
    } else {
        panel
    };
    deferred(panel).into_any_element()
}

fn wallpaper_tile_grid(viewport: (f32, f32), tile: (f32, f32)) -> (usize, usize) {
    let columns = ((viewport.0.max(1.) / tile.0.max(WALLPAPER_TILE_MIN_SIZE)).ceil() as usize)
        .clamp(1, WALLPAPER_TILE_ELEMENT_LIMIT);
    let requested_rows =
        ((viewport.1.max(1.) / tile.1.max(WALLPAPER_TILE_MIN_SIZE)).ceil() as usize).max(1);
    let rows = requested_rows.min((WALLPAPER_TILE_ELEMENT_LIMIT / columns).max(1));
    (columns, rows)
}

fn fit_wallpaper_tile_size(viewport: (f32, f32), intrinsic: (f32, f32)) -> (f32, f32) {
    let mut tile = (
        intrinsic.0.max(WALLPAPER_TILE_MIN_SIZE),
        intrinsic.1.max(WALLPAPER_TILE_MIN_SIZE),
    );
    for _ in 0..4 {
        let columns = (viewport.0.max(1.) / tile.0).ceil().max(1.);
        let rows = (viewport.1.max(1.) / tile.1).ceil().max(1.);
        let count = columns * rows;
        if count <= WALLPAPER_TILE_ELEMENT_LIMIT as f32 {
            break;
        }
        let scale = (count / WALLPAPER_TILE_ELEMENT_LIMIT as f32).sqrt() * 1.01;
        tile.0 *= scale;
        tile.1 *= scale;
    }
    tile
}

impl Render for NyaTermApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        nyaterm_ui::sizing::publish_window_metrics(window, self.effective_ui_metrics(), cx);
        self.reconcile_spice_pointer(window, cx);
        self.schedule_browser_surface_sync(window, cx);
        self.sync_android_visibility(window, cx);
        for texture in self.android.retired_textures.drain(..) {
            texture.remove(window);
        }
        let render_started_at = Instant::now();
        // Reconcile viewport size and cell metrics here rather than on the runtime
        // tick. `render` already holds the window, and the chrome built below reads
        // `shell.viewport_size()`, so this paint sees the fresh values instead of
        // whatever the last tick recorded. Nothing here notifies *this* entity, so it
        // cannot loop: surfaces are separate entities.
        self.refresh_window_render_inputs(window, cx);
        // Each polling panel owns its own refresh clock; this starts the ones that are
        // wanted and stops the rest. `render` because every input it reads -- which
        // panels are on screen, what the header is showing, which panels settings
        // enable, whether an SSH session is active -- changes alongside a repaint, and
        // no single event covers all four.
        self.sync_remote_panel_demand(cx);
        FULL_SHELL_PAINT_COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let full_shell_paint_count = self.shell.note_full_shell_paint();
        let root_started_at = Instant::now();
        // While the application lock is up the workspace must not render at all.
        // gpui-kit paints popups (priority 100), notifications (101), dialogs
        // (>=1010) and toasts (TOP_PRIORITY) into deferred layers a workspace
        // layer at `APP_OVERLAY_PRIORITY` cannot outrank, and the SSH credential
        // prompt shares that priority while being mounted after the lock. A
        // native child surface or browser page is composited by the OS above
        // every GPUI layer, so no layer can cover it either. Replacing the root
        // leaves the lock screen as the only thing this window draws.
        let locked = self.security.screen_locked();
        let (output, root_duration, overlay_duration): (AnyElement, Duration, Duration) = if locked
        {
            let content = self.locked_root(window, cx);
            let root_duration = root_started_at.elapsed();
            (content.into_any_element(), root_duration, Duration::ZERO)
        } else {
            let content = self.root_chrome(window, cx);
            let root_duration = root_started_at.elapsed();
            let overlay_started_at = Instant::now();
            self.ensure_startup_restore_focus_handoff(window, cx);
            let output = self.overlay_host(content, window, cx).into_any_element();
            let overlay_duration = overlay_started_at.elapsed();
            (output, root_duration, overlay_duration)
        };
        let render_duration = render_started_at.elapsed();
        record_gpui_perf_sample(
            "root_chrome",
            root_duration,
            self.gpui_perf_context(0, None),
        );
        record_gpui_perf_sample(
            "root_render",
            render_duration,
            self.gpui_perf_context(0, None),
        );
        if render_duration >= Duration::from_millis(12)
            && self.should_log_slow_diagnostic("root_render", Instant::now())
        {
            tracing::warn!(
                diagnostic = "root_render",
                total_ms = render_duration.as_millis(),
                root_chrome_ms = root_duration.as_millis(),
                overlay_host_ms = overlay_duration.as_millis(),
                active_session_id = self.session.active_id().unwrap_or(""),
                visible_session_count = self.visible_terminal_session_ids().len(),
                connect_settle_active = self.shell.connect_settle_active(Instant::now()),
                output_pressure = self.runtime_output_pressure_active(),
                full_shell_paint_count,
                surface_paint_count = terminal_surface_paint_count(),
                "slow root render"
            );
        }
        output
    }
}

fn overlay_button(
    id: &'static str,
    label: impl Into<SharedString>,
    palette: ThemePalette,
    danger: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px_3()
        .py_2()
        .rounded(radius::CONTROL)
        .border_1()
        .border_color(rgb(if danger {
            palette.danger
        } else {
            palette.border
        }))
        .bg(rgb(if danger {
            palette.danger
        } else {
            palette.surface_elevated
        }))
        .text_color(rgb(if danger { 0xffffff } else { palette.text }))
        .cursor_pointer()
        .hover(|this| this.opacity(0.85))
        .on_click(on_click)
        .child(label.into())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use gpui::{
        AppContext as _, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext,
        VisualTestContext, div,
    };
    use nyaterm_core::{AiExecutionProfile, AppRuntime, RuntimeMode, uuid};
    use nyaterm_transport::LocalSessionConfig;

    use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
    use crate::models::{SessionLaunchConfig, SessionRuntimeMetadata, TabDockEdge, TabDockZone};

    use super::{OverlayFlags, fit_wallpaper_tile_size, wallpaper_tile_grid};

    #[test]
    fn an_inline_suggestion_popup_does_not_hide_a_native_surface() {
        // The completion and credential popups are anchored to the terminal
        // caret and take no workspace focus. Blanking a page for them makes it
        // disappear on every keystroke and come back when the popup closes.
        let completion = OverlayFlags {
            command_suggestions_open: true,
            ..OverlayFlags::default()
        };
        assert!(completion.blocks_workspace_focus());
        assert!(!completion.obscures_native_surface());

        let credentials = OverlayFlags {
            credential_suggestions_open: true,
            ..OverlayFlags::default()
        };
        assert!(credentials.blocks_workspace_focus());
        assert!(!credentials.obscures_native_surface());

        // A real overlay still steps the page aside, even with a popup open.
        let dialog_behind_a_popup = OverlayFlags {
            command_suggestions_open: true,
            locked: true,
            ..OverlayFlags::default()
        };
        assert!(dialog_behind_a_popup.obscures_native_surface());
    }

    #[test]
    fn a_dock_preview_hides_the_native_surface_under_it() {
        use crate::features::test_support::app_with_visible_local_session;
        use crate::models::TabDockZone;
        use nyaterm_core::test_support::TestTempDir;
        let root = TestTempDir::new("nyaterm-dock-preview-overlay");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "local");
        app.update(&mut cx, |app, cx| {
            assert!(!app.root_overlay_visibility(cx).obscures_native_surface());
            // A page hosted as a native child cannot be painted over, so the
            // drop preview drawn above it would be invisible. The zone holder
            // only needs to name a leaf for this question.
            assert!(
                app.shell
                    .set_terminal_window_drop("leaf-a".into(), TabDockZone::Center)
            );
            assert!(app.shell.terminal_window_drop_active());
            assert!(app.root_overlay_visibility(cx).obscures_native_surface());
            // Moving off the pane, dropping, or cancelling brings the page back.
            assert!(app.shell.clear_terminal_window_drop());
            assert!(!app.root_overlay_visibility(cx).obscures_native_surface());
        });
    }

    #[test]
    fn paste_review_and_terminal_actions_share_the_overlay_snapshot() {
        use crate::features::test_support::{
            app_with_visible_local_session, session_focus_test_window,
        };
        use nyaterm_core::test_support::TestTempDir;
        let root = TestTempDir::new("nyaterm-paste-overlay-snapshot");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "local");
        app.update(&mut cx, |app, cx| {
            app.sync_component_theme(cx);
            let mut summary = app.settings.summary().clone();
            summary.terminal_show_multi_line_paste_dialog = true;
            app.settings.replace_summary(summary);
        });
        let cx = &mut session_focus_test_window(&mut cx, &app);
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.paste_terminal_text("one\ntwo".into(), window, cx);
                let overlay = app.root_overlay_visibility(cx);
                assert!(overlay.multi_line_paste_open && overlay.obscures_native_surface());
                app.open_terminal_actions(window, cx);
                app.close_multi_line_paste(window, cx);
                let overlay = app.root_overlay_visibility(cx);
                assert!(!overlay.multi_line_paste_open && overlay.terminal_actions_open);
                assert!(overlay.obscures_native_surface());
                app.close_terminal_actions(window, cx);
                assert!(!app.root_overlay_visibility(cx).obscures_native_surface());
            });
        });
    }

    #[test]
    fn overlay_snapshot_keeps_native_hidden_until_all_layers_close() {
        use crate::features::test_support::app_with_visible_local_session;
        use crate::models::{TransferBrowserUploadMenuState, TransferExternalSyncPromptState};
        use nyaterm_core::test_support::TestTempDir;
        let root = TestTempDir::new("nyaterm-overlay-snapshot");
        let mut cx = TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = app_with_visible_local_session(&mut cx, root.path(), "local");
        let other_root = TestTempDir::new("nyaterm-other-window-overlay-snapshot");
        let other = app_with_visible_local_session(&mut cx, other_root.path(), "other");
        app.update(&mut cx, |app, cx| {
            assert!(!app.root_overlay_visibility(cx).obscures_native_surface());
            app.transfer
                .open_browser_upload_menu(TransferBrowserUploadMenuState {
                    x: gpui::px(10.),
                    y: gpui::px(10.),
                });
            let snapshot = app.root_overlay_visibility(cx);
            assert!(snapshot.upload_menu_open && snapshot.obscures_native_surface());
            app.transfer.insert_external_sync_prompt(
                "prompt".into(),
                TransferExternalSyncPromptState {
                    session_id: Some("local".into()),
                    job_id: "job".into(),
                    remote_path: "/file".into(),
                    raw_path_token: None,
                    local_path: PathBuf::from("file"),
                },
            );
            app.transfer.close_browser_upload_menu();
            let snapshot = app.root_overlay_visibility(cx);
            assert!(!snapshot.upload_menu_open && snapshot.external_sync_open);
            assert!(snapshot.obscures_native_surface());
            other.update(cx, |other, cx| {
                assert!(!other.root_overlay_visibility(cx).obscures_native_surface())
            });
            app.transfer.dismiss_external_sync_prompt("prompt");
            assert!(!app.root_overlay_visibility(cx).obscures_native_surface());
        });
        other.update(&mut cx, |other, cx| {
            assert!(!other.root_overlay_visibility(cx).obscures_native_surface());
        });
    }

    #[test]
    fn wallpaper_tiles_cover_viewport_and_cap_extreme_counts() {
        assert_eq!(wallpaper_tile_grid((1280., 800.), (256., 256.)), (5, 4));
        assert_eq!(wallpaper_tile_grid((1280., 800.), (2048., 2048.)), (1, 1));
        let (columns, rows) = wallpaper_tile_grid((100_000., 100_000.), (1., 1.));
        assert!(columns * rows <= 8192);
        let tile = fit_wallpaper_tile_size((3840., 2160.), (1., 1.));
        let (columns, rows) = wallpaper_tile_grid((3840., 2160.), tile);
        assert!(columns * rows <= 8192);
        assert!(columns as f32 * tile.0 >= 3840.);
        assert!(rows as f32 * tile.1 >= 2160.);
    }

    /// A bare app entity, enough for the pure state predicates.
    ///
    /// The temp directory is keyed by pid *and* a uuid: a clock-derived name lets
    /// two parallel fixtures share one settings database on Windows.
    fn modal_predicate_app(cx: &mut TestAppContext) -> gpui::Entity<super::NyaTermApp> {
        let root = std::env::temp_dir().join(format!(
            "nyaterm-modal-predicate-{}-{}",
            std::process::id(),
            uuid()
        ));
        let runtime = AppRuntime::from_parts_for_test(
            RuntimeMode::Portable,
            root.clone(),
            root.join("config"),
            root.join("logs"),
            root.join("cache"),
            None,
        );
        let stores = UiStoreHandles {
            startup_restore: cx.new(|_| StartupRestoreStore::default()),
            overlays: cx.new(|_| OverlayStore::default()),
        };
        cx.new(|cx| super::NyaTermApp::new(runtime, stores, cx))
    }

    /// The remaining draft-owning child windows hold the main window back, each
    /// from the moment the open is requested -- a child window is opened from a
    /// deferred callback, so the pending state is the only thing covering the
    /// frames in between.
    #[gpui::test]
    fn every_draft_owning_child_window_holds_the_main_window_back(cx: &mut TestAppContext) {
        let app = modal_predicate_app(cx);

        cx.update_entity(&app, |app, cx| {
            assert!(
                !app.modal_child_window_is_open_or_pending(),
                "nothing is open yet"
            );

            assert!(app.connection_state.begin_editor_window_open());
            assert!(app.modal_child_window_is_open_or_pending());
            assert!(app.root_overlay_visibility(cx).modal_child_open);
            app.connection_state.clear_editor_window_pending();
            assert!(!app.modal_child_window_is_open_or_pending());
            assert!(!app.root_overlay_visibility(cx).modal_child_open);

            app.start_quick_editor(crate::models::QuickCommandEditorState::blank(), true, cx);
            assert!(app.commands.request_quick_editor_window());
            assert!(app.modal_child_window_is_open_or_pending());
            assert!(app.root_overlay_visibility(cx).modal_child_open);
            assert!(!app.commands.request_quick_editor_window());
            app.close_quick_command_editor(cx);
            assert!(app.commands.quick_editor().is_none());
            assert!(!app.modal_child_window_is_open_or_pending());
            assert!(!app.root_overlay_visibility(cx).modal_child_open);
        });
    }

    #[gpui::test]
    fn networktools_config_window_controls_modal_scrim_through_its_lifecycle(
        cx: &mut TestAppContext,
    ) {
        use nyaterm_transport::networktools::NetworkToolKind;

        let app = modal_predicate_app(cx);
        let kind = NetworkToolKind::Tftp;

        cx.update_entity(&app, |app, cx| {
            assert!(!app.root_overlay_visibility(cx).modal_child_open);

            assert!(app.networktools.begin_window_open(kind));
            assert!(app.root_overlay_visibility(cx).modal_child_open);

            app.networktools.suspend_config_windows();
            assert!(app.networktools.is_config_open(kind));
            assert!(
                !app.root_overlay_visibility(cx).modal_child_open,
                "a draft kept for unlocking has no modal window"
            );

            assert_eq!(app.networktools.take_reopen_kinds(), vec![kind]);
            assert!(app.networktools.begin_window_open(kind));
            assert!(app.root_overlay_visibility(cx).modal_child_open);

            app.networktools.end_config_session(kind);
            assert!(!app.root_overlay_visibility(cx).modal_child_open);

            assert!(app.networktools.begin_window_open(kind));
            assert!(app.root_overlay_visibility(cx).modal_child_open);
            app.networktools.end_config_session(kind);
            assert!(!app.root_overlay_visibility(cx).modal_child_open);

            // Ping Sweep is a document window: it must never dim or hold back
            // the main window while it is open.
            assert!(app.networktools.ping.begin_open());
            assert!(!app.root_overlay_visibility(cx).modal_child_open);
            assert!(!app.modal_child_window_is_open_or_pending());
            app.networktools.ping.cancel_open();
        });
    }

    fn root_render_benchmark_dir() -> PathBuf {
        std::env::temp_dir().join(format!(
            "nyaterm-root-render-benchmark-{}-{}",
            std::process::id(),
            uuid()
        ))
    }

    fn root_render_benchmark_session(name: String) -> SessionRuntimeMetadata {
        SessionRuntimeMetadata {
            temporary_encoding: None,
            confirmed_ssh_runtime_mode: None,
            pending_ssh_startup_command: None,
            ssh_config: None,
            ssh_multiplex_key: None,
            source_connection_id: None,
            ai_execution_profile: AiExecutionProfile::Posix,
            launch_config: SessionLaunchConfig::Local(LocalSessionConfig {
                name,
                ..LocalSessionConfig::default()
            }),
            disconnected: false,
        }
    }

    struct RootRenderBenchmarkFixture {
        app: gpui::Entity<super::NyaTermApp>,
    }

    impl Render for RootRenderBenchmarkFixture {
        fn render(
            &mut self,
            _window: &mut gpui::Window,
            _cx: &mut gpui::Context<Self>,
        ) -> impl IntoElement {
            div().size_full().child(self.app.clone())
        }
    }

    fn forced_root_draw(
        app: &gpui::Entity<super::NyaTermApp>,
        cx: &mut VisualTestContext,
    ) -> Duration {
        cx.run_until_parked();
        cx.update(|window, cx| {
            app.update(cx, |_, cx| cx.notify());
            let started_at = Instant::now();
            _ = window.draw(cx);
            started_at.elapsed()
        })
    }

    fn run_root_render_benchmark(cx: &mut TestAppContext) {
        let root = root_render_benchmark_dir();
        let runtime = AppRuntime::from_parts_for_test(
            RuntimeMode::Portable,
            root.clone(),
            root.join("config"),
            root.join("logs"),
            root.join("cache"),
            None,
        );
        let stores = UiStoreHandles {
            startup_restore: cx.new(|_| StartupRestoreStore::default()),
            overlays: cx.new(|_| OverlayStore::default()),
        };
        let app = cx.new(|cx| super::NyaTermApp::new(runtime, stores, cx));
        cx.update_entity(&app, |app, cx| {
            app.sync_component_theme(cx);
            let session_ids = (0..100)
                .map(|index| format!("benchmark-session-{index:03}"))
                .collect::<Vec<_>>();
            for (index, session_id) in session_ids.iter().enumerate() {
                app.session.register_session_metadata(
                    session_id,
                    root_render_benchmark_session(format!("Local session {index:03}")),
                );
                app.terminal
                    .seed_session_view(session_id.clone(), String::new(), "UTF-8");
            }
            let active_session_id = session_ids[0].clone();
            app.session.select_active_session(active_session_id.clone());
            app.shell.show_workspace();
            let target_leaf_id = app
                .shell
                .ensure_terminal_windows_root(session_ids.clone(), Some(active_session_id))
                .expect("benchmark terminal window root");
            let mut leaf_ids = vec![target_leaf_id.clone()];
            for session_id in session_ids.iter().skip(1).take(7) {
                let result = app.shell.dock_tab_on_terminal_window_leaf(
                    session_id,
                    &target_leaf_id,
                    TabDockZone::Edge(TabDockEdge::Right),
                );
                let crate::features::shell::TerminalWindowDockResult::Docked {
                    focused_leaf_id: Some(leaf_id),
                } = result
                else {
                    panic!("benchmark session should create a terminal leaf");
                };
                leaf_ids.push(leaf_id);
            }
            for (index, session_id) in session_ids.iter().skip(8).enumerate() {
                let leaf_id = &leaf_ids[index % leaf_ids.len()];
                if leaf_id == &target_leaf_id {
                    continue;
                }
                let result = app.shell.dock_tab_on_terminal_window_leaf(
                    session_id,
                    leaf_id,
                    TabDockZone::Center,
                );
                assert!(matches!(
                    result,
                    crate::features::shell::TerminalWindowDockResult::Docked { .. }
                ));
            }
        });
        let fixture_app = app.clone();
        let (_, ref mut cx) =
            cx.add_window_view(move |_, _| RootRenderBenchmarkFixture { app: fixture_app });

        for _ in 0..12 {
            _ = forced_root_draw(&app, cx);
        }
        let mut samples = (0..120)
            .map(|_| forced_root_draw(&app, cx))
            .collect::<Vec<_>>();
        samples.sort_unstable();
        let total = samples.iter().copied().sum::<Duration>();
        let average = total / samples.len() as u32;
        let p95_index = ((samples.len() * 95).div_ceil(100)).saturating_sub(1);
        let p95 = samples[p95_index];
        let max = *samples.last().expect("benchmark samples");

        eprintln!(
            "root render benchmark: sessions=100 leaves=8 samples=120 average={average:?} p95={p95:?} max={max:?}"
        );
    }

    #[test]
    #[ignore = "performance benchmark; run manually with --ignored --nocapture"]
    fn root_render_hundred_sessions_eight_terminal_leaves_benchmark() {
        std::thread::Builder::new()
            .name("nyaterm-root-render-benchmark".to_string())
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                let mut cx = TestAppContext::single();
                let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
                run_root_render_benchmark(&mut cx);
            })
            .expect("spawn root render benchmark thread")
            .join()
            .expect("root render benchmark thread");
    }
}
