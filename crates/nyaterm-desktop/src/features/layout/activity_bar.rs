use nyaterm_i18n::t;

use std::borrow::Cow;

use gpui::{
    Context, DragMoveEvent, FontWeight, IntoElement, MouseButton, MouseDownEvent, SharedString,
    div, prelude::*, px, rgb, rgba, svg,
};

use crate::features::NyaTermApp;
use crate::features::runtime_jobs::ActivitySide;
use crate::features::shell::{
    ActivityBarDragPayload, ActivityBarDragPreview, ActivityBarDropTarget,
};
use crate::features::view_widgets::activity_icon;
use crate::models::{
    ActivityBarContextTarget, ActivityBarEntry, ActivityBarZone, PanelOpenMode, PanelSide,
};
use nyaterm_ui::{NyaScrollable, NyaTooltip};

use nyaterm_workspace_gpui::activity::{
    ActivityBarMenuRow, RailSide, activity_bar_menu_height, activity_bar_menu_rows,
    activity_bar_submenu_height,
};
impl NyaTermApp {
    fn hidden_activity_entry_ids_for_target(
        &self,
        target: &ActivityBarContextTarget,
    ) -> Vec<String> {
        match target {
            // Both rails offer recovery for every hidden entry, so an item
            // hidden on one side can be restored from the other.
            ActivityBarContextTarget::Bar { .. } => self.all_hidden_activity_entry_ids(),
            ActivityBarContextTarget::Entry { .. } => Vec::new(),
        }
    }

    /// Dispatch a Hidden Items row click. The open menu state records which
    /// rail was right-clicked, so an entry hidden on the opposite rail is
    /// moved here first. The overlay rows live in the window root (not a
    /// popup window), so this also serves as the seam the unit tests use to
    /// exercise the exact dispatch a real row click performs.
    fn restore_hidden_activity_entry_from_menu(
        &mut self,
        entry_id: String,
        cx: &mut Context<Self>,
    ) {
        let Some(&ActivityBarContextTarget::Bar { side }) = self
            .shell
            .activity_bar_context_menu()
            .map(|menu| &menu.target)
        else {
            return;
        };
        self.restore_hidden_activity_entry(entry_id, side, cx);
    }

    pub(in crate::features) fn activity_bar_context_menu_overlay(
        &mut self,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let Some(menu) = self.shell.activity_bar_context_menu().cloned() else {
            return div().into_any_element();
        };
        let show_labels = self.shell.activity_bar_layout().show_labels;
        let hidden_ids = self.hidden_activity_entry_ids_for_target(&menu.target);
        let has_hidden = !hidden_ids.is_empty();
        let is_entry = matches!(menu.target, ActivityBarContextTarget::Entry { .. });
        let submenu_row_count = if is_entry {
            ActivityBarZone::all().len()
        } else {
            hidden_ids.len().max(1)
        };
        let (viewport_w, viewport_h) = self.shell.viewport_size();
        let metrics = self.effective_ui_metrics();
        let row_height = metrics.menu_row_height();
        let margin = 8.;
        let available = (viewport_w - margin * 2.).max(1.);
        let max_height = (viewport_h - margin * 2.).max(1.);
        let measure = |label: &str| {
            let run = window.text_style().to_run(label.len());
            f32::from(
                window
                    .text_system()
                    .shape_line(
                        label.to_owned().into(),
                        px(metrics.menu_font_size()),
                        &[run],
                        None,
                    )
                    .width,
            )
            .ceil()
        };
        let mut submenu_w = metrics.menu_default_width(176.);
        let secondary_width = |label: &str| measure(label) + metrics.scale_px(24.) + 2.;
        let move_to_label = t!("activityBar.moveTo").to_string();
        let show_labels_label = t!("activityBar.showLabel").to_string();
        let show_hidden_label = t!("activityBar.hiddenItems").to_string();
        let reset_label = t!("activityBar.resetLayout").to_string();

        let entry_id = menu.entry_id().map(str::to_string);
        let entry_label = entry_id
            .as_deref()
            .and_then(ActivityBarEntry::from_persistence_id)
            .map(|entry| {
                entry
                    .i18n_key()
                    .map(|key| t!(key).to_string())
                    .unwrap_or_else(|| entry.label().to_string())
            })
            .unwrap_or_default();
        let hide_label = t!("activityBar.hideItem", name = entry_label).to_string();
        let entry_zone = menu.entry_zone();

        // Move-to submenu (entry target) or show-hidden submenu (bar target).
        let mut submenu = div().flex().flex_col();
        if is_entry {
            for zone in ActivityBarZone::all() {
                let target = zone;
                let label = t!(zone.i18n_key()).to_string();
                submenu_w = submenu_w.max(secondary_width(&label));
                let id = entry_id.clone().unwrap_or_default();
                let selected = Some(zone) == entry_zone;
                submenu = submenu.child(
                    div()
                        .id(SharedString::from(format!(
                            "activity-move-{}",
                            zone.persistence_key()
                        )))
                        .h(px(row_height))
                        .flex_none()
                        .truncate()
                        .mx_1()
                        .px_2()
                        .rounded(px(5.))
                        .flex()
                        .items_center()
                        .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                        .text_color(rgb(if selected {
                            palette.text_muted
                        } else {
                            palette.text
                        }))
                        .when(!selected, |this| {
                            this.cursor_pointer()
                                .hover(|this| this.bg(rgb(palette.hover)))
                        })
                        .child(label)
                        .when(!selected, |this| {
                            this.on_click(cx.listener(move |this, _, _, cx| {
                                this.move_activity_entry(id.clone(), target, None, cx);
                            }))
                        }),
                );
            }
        } else if hidden_ids.is_empty() {
            submenu_w = submenu_w.max(secondary_width(&t!("activityBar.noHiddenItems")));
            submenu = submenu.child(
                div()
                    .h(px(row_height))
                    .flex_none()
                    .truncate()
                    .mx_1()
                    .px_2()
                    .rounded(px(5.))
                    .flex()
                    .items_center()
                    .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child(t!("activityBar.noHiddenItems")),
            );
        } else {
            for hidden_id in hidden_ids {
                let label = crate::models::ActivityBarEntry::from_persistence_id(&hidden_id)
                    .map(|entry| {
                        entry
                            .i18n_key()
                            .map(|key| t!(key).to_string())
                            .unwrap_or_else(|| entry.label().to_string())
                    })
                    .unwrap_or_else(|| hidden_id.clone());
                submenu_w = submenu_w.max(secondary_width(&label));
                let id = hidden_id.clone();
                submenu = submenu.child(
                    div()
                        .id(SharedString::from(format!("activity-show-{hidden_id}")))
                        .h(px(row_height))
                        .flex_none()
                        .truncate()
                        .mx_1()
                        .px_2()
                        .rounded(px(5.))
                        .flex()
                        .items_center()
                        .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                        .text_color(rgb(palette.text))
                        .cursor_pointer()
                        .hover(|this| this.bg(rgb(palette.hover)))
                        .child(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.restore_hidden_activity_entry_from_menu(id.clone(), cx)
                        })),
                );
            }
        }

        let submenu_label = if is_entry {
            move_to_label
        } else {
            show_hidden_label.clone()
        };
        let floating_label = t!("panel.floatingMode").to_string();
        let labels: &[&str] = if is_entry {
            &[&submenu_label, &hide_label, &show_labels_label]
        } else {
            &[
                &submenu_label,
                &floating_label,
                &show_labels_label,
                &reset_label,
            ]
        };
        let menu_w = labels
            .iter()
            .map(|label| measure(label) + metrics.scale_px(40.) + metrics.menu_icon_size() + 16.)
            .fold(metrics.menu_default_width(200.), f32::max)
            .min(available);
        submenu_w = submenu_w.min(available);
        let menu_h = activity_bar_menu_height(is_entry, row_height).min(max_height);
        let menu_x = f32::from(menu.x).clamp(margin, (viewport_w - menu_w - margin).max(margin));
        let menu_y = f32::from(menu.y).clamp(margin, (viewport_h - menu_h - margin).max(margin));
        let submenu_x = if menu_x + menu_w + 4. + submenu_w <= viewport_w - margin {
            menu_x + menu_w + 4.
        } else {
            (menu_x - submenu_w - 4.).max(margin)
        };
        let submenu_h = activity_bar_submenu_height(submenu_row_count, row_height).min(max_height);
        let opener_y = if is_entry {
            menu_y
        } else {
            menu_y + row_height + 7.
        };
        let submenu_y = opener_y.clamp(margin, (viewport_h - submenu_h - margin).max(margin));

        let submenu_enabled = is_entry || has_hidden;
        let floating = self.shell.panel_is_floating();
        let icon_slot = || {
            div()
                .size(px(metrics.menu_icon_size()))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
        };
        let separator = || {
            div()
                .h(px(1.))
                .flex_none()
                .my(px(3.))
                .mx_3()
                .bg(rgba(palette.hairline_border_rgba()))
        };

        let parent_shell = div()
            .id(SharedString::from("activity-context-menu"))
            .absolute()
            .top(px(menu_y))
            .left(px(menu_x))
            .w(px(menu_w))
            .rounded_md()
            .border_1()
            .border_color(rgb(palette.border))
            .bg(self.shell_surface_color(palette.surface))
            .shadow_lg()
            .py(px(4.))
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation());

        let mut parent_menu = div().max_h(px((menu_h - 10.).max(1.))).flex().flex_col();
        for &row in activity_bar_menu_rows(is_entry) {
            parent_menu = match row {
                ActivityBarMenuRow::Separator => parent_menu.child(separator()),
                ActivityBarMenuRow::Submenu => {
                    let label_color = if submenu_enabled {
                        palette.text
                    } else {
                        palette.text_muted
                    };
                    parent_menu.child(
                        div()
                            .id(SharedString::from("activity-submenu-opener"))
                            .h(px(row_height))
                            .flex_none()
                            .truncate()
                            .mx_1()
                            .px_2()
                            .rounded(px(5.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                            .text_color(rgb(label_color))
                            .when(submenu_enabled, |this| {
                                this.cursor_pointer()
                                    .when(menu.move_submenu_open, |this| {
                                        this.bg(rgb(palette.hover))
                                    })
                                    .hover(|this| this.bg(rgb(palette.hover)))
                                    .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                                        if *hovered {
                                            this.open_activity_bar_move_submenu(cx);
                                        }
                                    }))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_activity_bar_move_submenu(cx);
                                    }))
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(icon_slot())
                                    .child(submenu_label.clone()),
                            )
                            .child(
                                svg()
                                    .size(px(12.))
                                    .path("icons/fe/forward.svg")
                                    .text_color(rgb(label_color)),
                            ),
                    )
                }
                ActivityBarMenuRow::Hide => {
                    let hide_id = entry_id.clone().unwrap_or_default();
                    parent_menu.child(
                        div()
                            .id(SharedString::from("activity-hide-entry"))
                            .h(px(row_height))
                            .flex_none()
                            .truncate()
                            .mx_1()
                            .px_2()
                            .rounded(px(5.))
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                            .text_color(rgb(palette.text))
                            .cursor_pointer()
                            .hover(|this| this.bg(rgb(palette.hover)))
                            .child(
                                icon_slot().child(
                                    svg()
                                        .size(px(metrics.menu_icon_size()))
                                        .path("icons/eye.svg")
                                        .text_color(rgb(palette.text_dimmed)),
                                ),
                            )
                            .child(hide_label.clone())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.hide_activity_entry(hide_id.clone(), cx);
                            })),
                    )
                }
                ActivityBarMenuRow::Floating => parent_menu.child(
                    div()
                        .id(SharedString::from("activity-toggle-floating"))
                        .h(px(row_height))
                        .flex_none()
                        .truncate()
                        .mx_1()
                        .px_2()
                        .rounded(px(5.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                        .text_color(rgb(palette.text))
                        .cursor_pointer()
                        .hover(|this| this.bg(rgb(palette.hover)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_panel_open_mode(
                                if floating {
                                    PanelOpenMode::Docked
                                } else {
                                    PanelOpenMode::Floating
                                },
                                cx,
                            );
                            this.close_activity_bar_context_menu(cx);
                        }))
                        .child(icon_slot().when(floating, |this| {
                            this.child(
                                svg()
                                    .size(px(metrics.menu_icon_size()))
                                    .path("icons/check.svg")
                                    .text_color(rgb(palette.link)),
                            )
                        }))
                        .child(floating_label.clone()),
                ),
                ActivityBarMenuRow::Labels => parent_menu.child(
                    div()
                        .id(SharedString::from("activity-toggle-labels"))
                        .h(px(row_height))
                        .flex_none()
                        .truncate()
                        .mx_1()
                        .px_2()
                        .rounded(px(5.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                        .text_color(rgb(palette.text))
                        .cursor_pointer()
                        .hover(|this| this.bg(rgb(palette.hover)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.toggle_activity_bar_labels(cx);
                            this.close_activity_bar_context_menu(cx);
                        }))
                        .child(icon_slot().when(show_labels, |this| {
                            this.child(
                                svg()
                                    .size(px(metrics.menu_icon_size()))
                                    .path("icons/check.svg")
                                    .text_color(rgb(palette.link)),
                            )
                        }))
                        .child(show_labels_label.clone()),
                ),
                ActivityBarMenuRow::Reset => parent_menu.child(
                    div()
                        .id(SharedString::from("activity-reset-layout"))
                        .h(px(row_height))
                        .flex_none()
                        .truncate()
                        .mx_1()
                        .px_2()
                        .rounded(px(5.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                        .text_color(rgb(palette.danger))
                        .cursor_pointer()
                        .hover(|this| this.bg(rgb(palette.hover)))
                        .child(
                            icon_slot().child(
                                svg()
                                    .size(px(metrics.menu_icon_size()))
                                    .path("icons/menu/reset.svg")
                                    .text_color(rgb(palette.danger)),
                            ),
                        )
                        .child(reset_label.clone())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_activity_bar_context_menu(cx);
                            this.confirm_reset_activity_bar_layout(window, cx);
                        })),
                ),
            };
        }

        div()
            .id(SharedString::from("activity-context-backdrop"))
            .absolute()
            .inset_0()
            .on_click(cx.listener(|this, _, _, cx| {
                this.close_activity_bar_context_menu(cx);
            }))
            .child(parent_shell.child(parent_menu.overflow_y_scrollbar()))
            .when(menu.move_submenu_open && submenu_enabled, |this| {
                this.child(
                    div()
                        .id(SharedString::from("activity-move-submenu"))
                        .absolute()
                        .top(px(submenu_y))
                        .left(px(submenu_x))
                        .w(px(submenu_w))
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(palette.border))
                        .bg(self.shell_surface_color(palette.surface))
                        .shadow_lg()
                        .py(px(4.))
                        .flex()
                        .flex_col()
                        .child(
                            submenu
                                .max_h(px((submenu_h - 10.).max(1.)))
                                .overflow_y_scrollbar(),
                        )
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(|_, _, cx| cx.stop_propagation()),
                )
            })
            .into_any_element()
    }

    pub(in crate::features) fn activity_bar(
        &mut self,
        side: ActivitySide,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (top_zone, bottom_zone) = match side {
            ActivitySide::Left => (ActivityBarZone::LeftTop, ActivityBarZone::LeftBottom),
            ActivitySide::Right => (ActivityBarZone::RightTop, ActivityBarZone::RightBottom),
        };
        let top_entries = self.activity_entries_for_zone(top_zone);
        let bottom_entries = self.activity_entries_for_zone(bottom_zone);
        let top_len = top_entries.len();
        let bottom_len = bottom_entries.len();
        let show_labels = self.shell.activity_bar_layout().show_labels;
        let palette = self.theme_palette();

        // Tauri DropZone: gap-0.5 pt-1
        let modern = self.workspace_modern_chrome();
        let mut top = div().flex().flex_col().items_center().gap(px(2.)).pt_1();
        let mut saw_non_monitor = false;
        let mut divider_inserted = false;
        for (index, entry) in top_entries.into_iter().enumerate() {
            let is_monitor_tool = matches!(
                entry,
                ActivityBarEntry::Panel(
                    crate::models::NavItem::Stats
                        | crate::models::NavItem::GpuMonitor
                        | crate::models::NavItem::AscendNpuMonitor
                        | crate::models::NavItem::Processes
                        | crate::models::NavItem::Docker
                        | crate::models::NavItem::Ports
                        | crate::models::NavItem::Services
                        | crate::models::NavItem::NetworkTools
                )
            );
            if modern && top_len > 6 && saw_non_monitor && is_monitor_tool && !divider_inserted {
                divider_inserted = true;
                top = top.child(
                    div()
                        .w(px(16.))
                        .h(px(1.))
                        .my(px(3.))
                        .flex_none()
                        .rounded_full()
                        .bg(rgba(palette.divider_border_rgba())),
                );
            }
            if !is_monitor_tool {
                saw_non_monitor = true;
            }
            top = top.child(self.activity_entry_button(
                entry,
                side,
                top_zone,
                index,
                show_labels,
                cx,
            ));
        }
        // End-of-zone drop target (append).
        top = top.child(self.activity_zone_end_drop_target(top_zone, top_len, cx));

        let mut bottom = div()
            .mt_auto()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(2.))
            .pb_1();
        for (index, entry) in bottom_entries.into_iter().enumerate() {
            bottom = bottom.child(self.activity_entry_button(
                entry,
                side,
                bottom_zone,
                index,
                show_labels,
                cx,
            ));
        }
        bottom = bottom.child(self.activity_zone_end_drop_target(bottom_zone, bottom_len, cx));

        nyaterm_workspace_gpui::activity::rail_with_chrome(
            match side {
                ActivitySide::Left => RailSide::Left,
                ActivitySide::Right => RailSide::Right,
            },
            self.effective_ui_metrics().activity_bar_width(show_labels),
            self.shell_surface_color(if modern {
                palette.modern_shell_canvas()
            } else {
                palette.surface
            }),
            palette,
            top,
            bottom,
            !modern,
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                let panel_side = match side {
                    ActivitySide::Left => PanelSide::Left,
                    ActivitySide::Right => PanelSide::Right,
                };
                this.open_activity_bar_side_context_menu(panel_side, event, cx);
            }),
        )
        // When the pointer leaves the recorded icon (blank gap, the
        // end-of-zone strip, or the other rail) the pending before/after
        // half is dropped so no stale insertion line lingers.
        .on_drag_move::<ActivityBarDragPayload>(cx.listener(
            |this, event: &DragMoveEvent<ActivityBarDragPayload>, _, cx| {
                let stale = this
                    .shell
                    .activity_bar_drop_target()
                    .is_some_and(|target| !target.bounds.contains(&event.event.position));
                if stale && this.shell.set_activity_bar_drop_target(None) {
                    cx.notify();
                }
            },
        ))
    }
    pub(in crate::features) fn activity_zone_end_drop_target(
        &self,
        zone: ActivityBarZone,
        end_index: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let zone_key = zone.persistence_key();
        let palette = self.theme_palette();
        let drop_line = rgb(palette.primary);
        let drop_wash = rgba((palette.primary << 8) | 0x16);
        div()
            .id(SharedString::from(format!("activity-zone-end-{zone_key}")))
            .w_full()
            .h(px(8.))
            .flex_none()
            // Keep the border in the normal layout so entering a drop target
            // only changes its color and never nudges the surrounding icons.
            .border_t_2()
            .border_color(rgba(0x00000000))
            .drag_over::<ActivityBarDragPayload>(move |this, payload, _, _| {
                if payload.entry_id.is_empty() {
                    this
                } else {
                    this.border_color(drop_line).bg(drop_wash)
                }
            })
            .on_drop(
                cx.listener(move |this, payload: &ActivityBarDragPayload, _, cx| {
                    if payload.entry_id.is_empty() {
                        return;
                    }
                    // The 8px strip keeps working as the explicit append
                    // fallback; it also consumes any pending icon half.
                    this.shell.set_activity_bar_drop_target(None);
                    this.move_activity_entry(payload.entry_id.clone(), zone, Some(end_index), cx);
                }),
            )
    }

    pub(in crate::features) fn activity_entry_button(
        &self,
        entry: ActivityBarEntry,
        side: ActivitySide,
        zone: ActivityBarZone,
        index: usize,
        show_labels: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let selected = self.activity_entry_selected(entry);
        let icon_path = entry.icon_path();
        let tooltip = entry
            .i18n_key()
            .map(|key| t!(key))
            .unwrap_or_else(|| Cow::Borrowed(entry.label()))
            .to_string();
        let short_key = entry.short_label_i18n_key();
        let translated_short = t!(short_key);
        let rail_label = if translated_short.as_ref() == short_key {
            entry.short_label().to_string()
        } else {
            translated_short.into_owned()
        };
        let palette = self.theme_palette();
        let modern = self.workspace_modern_chrome();
        let (modern_active_bg, modern_active_icon, modern_indicator) =
            palette.modern_activity_active_colors();
        let active_color = rgb(if modern {
            modern_active_icon
        } else {
            palette.primary
        });
        let icon_color = if selected {
            active_color
        } else {
            rgb(palette.text_muted)
        };
        let entry_id = entry.persistence_id().to_string();
        let context_entry_id = entry_id.clone();
        let indicator = if selected {
            rgb(if modern {
                modern_indicator
            } else {
                palette.primary
            })
        } else {
            rgba(0x00000000)
        };
        // Half of this icon a live drag is hovering over, if any: the
        // insertion line renders on the top edge for "before" and on the
        // bottom edge for "after" (appending when this is the last icon).
        let drop_line_after = self
            .shell
            .activity_bar_drop_target()
            .filter(|_| cx.has_active_drag())
            .filter(|target| target.zone == zone && target.index == index)
            .map(|target| target.after);

        div()
            .id(SharedString::from(format!("activity-{entry_id}")))
            .debug_selector({
                let entry_id = entry_id.clone();
                move || format!("activity-{entry_id}")
            })
            .relative()
            .when(show_labels, |this| {
                this.w_full()
                    .min_h(px(self.effective_ui_metrics().activity_item_height(true)))
                    .px(px(2.))
                    .py(px(5.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(3.))
            })
            .when(!show_labels, |this| {
                this.w_full()
                    .h(px(self.effective_ui_metrics().activity_item_height(false)))
                    .flex()
                    .items_center()
                    .justify_center()
            })
            .group("activity-button")
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .text_color(if selected {
                // Tauri ActivityBarButton uses primary color when active.
                active_color
            } else {
                rgb(palette.text_muted)
            })
            .bg(rgba(0x00000000))
            .child(
                div()
                    .absolute()
                    .inset(px(if modern { 3. } else { 4. }))
                    .rounded(px(nyaterm_ui::tokens::RADIUS_CONTROL))
                    .when(modern && selected, |this| {
                        this.bg(rgba(modern_active_bg))
                            .border_1()
                            .border_color(rgba(palette.selection_border_rgba()))
                    })
                    .group_hover("activity-button", move |style| {
                        if modern && selected {
                            style.bg(rgba(palette.selection_hover_rgba()))
                        } else {
                            style.bg(rgb(palette.hover))
                        }
                    }),
            )
            .when(modern && selected, |this| {
                this.child(
                    div()
                        .absolute()
                        .top(px(10.))
                        .bottom(px(10.))
                        .w(px(nyaterm_ui::tokens::ROW_INDICATOR_WIDTH_PX))
                        .rounded_full()
                        .bg(indicator)
                        .when(side == ActivitySide::Left, |this| this.left(px(0.5)))
                        .when(side == ActivitySide::Right, |this| this.right(px(0.5))),
                )
            })
            .when(!modern, |this| {
                this.child(
                    div()
                        .absolute()
                        .top(px(6.))
                        .bottom(px(6.))
                        .w(px(nyaterm_ui::tokens::ROW_INDICATOR_WIDTH_PX))
                        .rounded_full()
                        .bg(indicator)
                        .when(side == ActivitySide::Left, |this| this.left_0())
                        .when(side == ActivitySide::Right, |this| this.right_0()),
                )
            })
            .child(activity_icon(
                icon_path,
                icon_color.into(),
                self.effective_ui_metrics().activity_icon_size(),
            ))
            .when(show_labels, |this| {
                this.child(
                    div()
                        .w_full()
                        .text_size(nyaterm_ui::typography::UI_RAIL_LABEL_REMS)
                        .line_height(nyaterm_ui::typography::UI_RAIL_LABEL_LINE)
                        .font_weight(FontWeight::MEDIUM)
                        .text_center()
                        .whitespace_normal()
                        .line_clamp(2)
                        .text_ellipsis()
                        .text_color(if selected {
                            active_color
                        } else {
                            rgb(palette.text_muted)
                        })
                        .child(rail_label),
                )
            })
            // Every icon represents an insertion slot: its upper half inserts
            // before it and its lower half inserts after it (so dropping the
            // dragged icon onto the last icon's lower half appends to the
            // zone). A transparent border reserves the top line's space
            // outside a drag; both lines paint as overlays to avoid nudging
            // the surrounding icons.
            .border_t_2()
            .border_color(rgba(0x00000000))
            .when(matches!(drop_line_after, Some(true)), |this| {
                this.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .h(px(2.))
                        .bg(active_color),
                )
            })
            .when(matches!(drop_line_after, Some(false)), |this| {
                this.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top_0()
                        .h(px(2.))
                        .bg(active_color),
                )
            })
            .on_drag(
                ActivityBarDragPayload {
                    entry_id: entry_id.clone(),
                    label: tooltip.clone(),
                    icon_path,
                },
                {
                    let app = cx.weak_entity();
                    move |payload, position, _, cx| {
                        // Activation happens after drag-move capture listeners,
                        // so a new gesture must discard the previous target here.
                        let _ = app.update(cx, |app, cx| {
                            if app.shell.set_activity_bar_drop_target(None) {
                                cx.notify();
                            }
                        });
                        cx.new(|_| ActivityBarDragPreview::new(payload.clone(), position))
                    }
                },
            )
            .on_drag_move::<ActivityBarDragPayload>({
                let hover_entry_id = entry_id.clone();
                cx.listener(
                    move |this, event: &DragMoveEvent<ActivityBarDragPayload>, _, cx| {
                        // gpui invokes every registered drag-move listener on
                        // every move during a drag, in paint order; only act
                        // while the pointer is actually inside this icon.
                        if !event.bounds.contains(&event.event.position) {
                            return;
                        }
                        let payload = event.drag(cx);
                        if payload.entry_id.is_empty() || payload.entry_id == hover_entry_id {
                            if this.shell.set_activity_bar_drop_target(None) {
                                cx.notify();
                            }
                            return;
                        }
                        // Upper half inserts before, lower half inserts after.
                        let after = event.event.position.y >= event.bounds.center().y;
                        if this
                            .shell
                            .set_activity_bar_drop_target(Some(ActivityBarDropTarget {
                                zone,
                                index,
                                after,
                                bounds: event.bounds,
                            }))
                        {
                            cx.notify();
                        }
                    },
                )
            })
            .drag_over::<ActivityBarDragPayload>({
                let drop_entry_id = entry_id.clone();
                move |this, payload, _, _| {
                    if payload.entry_id.is_empty() || payload.entry_id == drop_entry_id {
                        this
                    } else {
                        this.bg(rgba((palette.primary << 8) | 0x16))
                    }
                }
            })
            .on_drop({
                let drop_zone = zone;
                let drop_index = index;
                cx.listener(move |this, payload: &ActivityBarDragPayload, _, cx| {
                    if payload.entry_id.is_empty() {
                        return;
                    }
                    let record = this.shell.activity_bar_drop_target();
                    // Consumed either way: a stale before/after half must
                    // never survive into a later drop.
                    this.shell.set_activity_bar_drop_target(None);
                    // Only honour the recorded half while this very icon owns
                    // the pending target; otherwise fall back to the legacy
                    // "insert before" behaviour (Tauri dropIndex == idx).
                    let insert_at = record
                        .filter(|target| target.zone == drop_zone && target.index == drop_index)
                        .map(|target| drop_index + usize::from(target.after))
                        .unwrap_or(drop_index);
                    this.move_activity_entry(
                        payload.entry_id.clone(),
                        drop_zone,
                        Some(insert_at),
                        cx,
                    );
                })
            })
            .tooltip({
                let title = tooltip.clone();
                move |window, cx| NyaTooltip::new(title.clone()).build(window, cx)
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.activate_activity_entry(entry, window, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.open_activity_bar_context_menu(
                        context_entry_id.clone(),
                        zone,
                        index,
                        event,
                        cx,
                    );
                }),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use gpui::{
        AppContext as _, Entity, InputEvent as _, InteractiveElement, IntoElement, Modifiers,
        MouseButton, ParentElement, PointerCancelEvent, PointerCancelReason, Render, Styled,
        TestAppContext, VisualTestContext, div, px,
    };
    use nyaterm_core::{AppRuntime, RuntimeMode};

    use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
    use crate::features::NyaTermApp;
    use crate::features::shell::ActivityBarDropTarget;
    use crate::models::{ActivityBarContextTarget, ActivityBarZone, PanelSide};
    use crate::test_support::TestConfigDir;

    struct AppHost {
        app: Entity<NyaTermApp>,
    }

    impl Render for AppHost {
        fn render(
            &mut self,
            window: &mut gpui::Window,
            cx: &mut gpui::Context<Self>,
        ) -> impl IntoElement {
            let has_menu = self
                .app
                .read(cx)
                .shell
                .activity_bar_context_menu()
                .is_some();
            let bar = self.app.update(cx, |app, cx| {
                app.activity_bar(crate::features::runtime_jobs::ActivitySide::Left, cx)
                    .into_any_element()
            });
            let overlay = has_menu.then(|| {
                self.app.update(cx, |app, cx| {
                    app.activity_bar_context_menu_overlay(window, cx)
                        .into_any_element()
                })
            });
            let focus = self.app.read(cx).terminal.input_focus().clone();
            window.focus(&focus, cx);
            let app = self.app.clone();
            let cancellation_layer = self
                .app
                .update(cx, |app, cx| app.session_tab_drag_listener_layer(cx));
            let mut root = div()
                .size_full()
                .relative()
                .flex()
                .track_focus(&focus)
                .capture_key_down(move |event, window, cx| {
                    app.update(cx, |app, cx| {
                        app.cancel_internal_drag_on_escape(event, window, cx);
                    });
                })
                .child(cancellation_layer)
                .child(bar);
            if let Some(overlay) = overlay {
                root = root.child(overlay);
            }
            root
        }
    }

    fn test_app(cx: &mut TestAppContext, root: &Path) -> Entity<NyaTermApp> {
        let runtime = AppRuntime::from_parts_for_test(
            RuntimeMode::Portable,
            root.to_path_buf(),
            root.join("config"),
            root.join("logs"),
            root.join("cache"),
            None,
        );
        let stores = UiStoreHandles {
            startup_restore: cx.new(|_| StartupRestoreStore::default()),
            overlays: cx.new(|_| OverlayStore::default()),
        };
        cx.new(|cx| NyaTermApp::new(runtime, stores, cx))
    }

    fn draw(app: &Entity<NyaTermApp>, cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| {
            app.update(cx, |_, cx| cx.notify());
            _ = window.draw(cx);
        });
        cx.run_until_parked();
    }

    #[test]
    fn entry_and_bar_menus_keep_distinct_tauri_grouping() {
        assert_eq!(
            super::activity_bar_menu_rows(true),
            &[
                super::ActivityBarMenuRow::Submenu,
                super::ActivityBarMenuRow::Separator,
                super::ActivityBarMenuRow::Hide,
                super::ActivityBarMenuRow::Separator,
                super::ActivityBarMenuRow::Labels,
            ]
        );
        assert_eq!(
            super::activity_bar_menu_rows(false),
            &[
                super::ActivityBarMenuRow::Floating,
                super::ActivityBarMenuRow::Separator,
                super::ActivityBarMenuRow::Submenu,
                super::ActivityBarMenuRow::Separator,
                super::ActivityBarMenuRow::Labels,
                super::ActivityBarMenuRow::Separator,
                super::ActivityBarMenuRow::Reset,
            ]
        );
        assert_eq!(super::activity_bar_menu_height(true, 30.), 114.);
        assert_eq!(super::activity_bar_menu_height(false, 30.), 151.);
        assert_eq!(super::activity_bar_submenu_height(4, 30.), 130.);
        assert_eq!(super::activity_bar_menu_height(false, 42.), 199.);
        assert_eq!(super::activity_bar_submenu_height(4, 42.), 178.);
    }

    #[test]
    fn right_click_keeps_entry_target_and_blank_space_uses_bar_target() {
        let test_dir = TestConfigDir::new("nyaterm-activity-bar-view");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = test_app(&mut cx, test_dir.path());
        cx.update_entity(&app, |app, cx| app.sync_component_theme(cx));
        let host_app = app.clone();
        let (_, ref mut cx) = cx.add_window_view(move |_, _| AppHost { app: host_app });
        draw(&app, cx);

        let entry_center = gpui::point(gpui::px(20.), gpui::px(22.));
        cx.simulate_mouse_down(entry_center, MouseButton::Right, Modifiers::default());
        draw(&app, cx);
        cx.update(|_, cx| {
            let menu = app
                .read(cx)
                .shell
                .activity_bar_context_menu()
                .expect("entry context menu should be open");
            assert!(matches!(
                &menu.target,
                ActivityBarContextTarget::Entry { entry_id, .. }
                    if entry_id == "fileExplorer"
            ));
        });

        cx.update(|_, cx| {
            app.update(cx, |app, cx| app.close_activity_bar_context_menu(cx));
        });
        draw(&app, cx);
        let bar_blank = gpui::point(gpui::px(20.), gpui::px(300.));
        cx.simulate_mouse_down(bar_blank, MouseButton::Right, Modifiers::default());
        draw(&app, cx);
        cx.update(|_, cx| {
            let menu = app
                .read(cx)
                .shell
                .activity_bar_context_menu()
                .expect("bar context menu should be open");
            assert_eq!(
                menu.target,
                ActivityBarContextTarget::Bar {
                    side: PanelSide::Left
                }
            );
        });
    }

    #[test]
    fn bar_menu_hidden_items_opener_tracks_current_side_recovery() {
        let test_dir = TestConfigDir::new("nyaterm-activity-bar-view");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = test_app(&mut cx, test_dir.path());
        cx.update_entity(&app, |app, cx| app.sync_component_theme(cx));
        let host_app = app.clone();
        let (_, ref mut cx) = cx.add_window_view(move |_, _| AppHost { app: host_app });
        draw(&app, cx);

        // Optional tools start hidden, so the default layout has recovery
        // items — and BOTH rails offer the identical cross-side list.
        app.read_with(cx, |app, _| {
            let expected = vec![
                "networktools",
                "gpuMonitor",
                "ascendNpuMonitor",
                "portsManager",
                "servicesManager",
            ];
            assert_eq!(
                app.hidden_activity_entry_ids_for_target(&ActivityBarContextTarget::Bar {
                    side: PanelSide::Left,
                }),
                expected
            );
            assert_eq!(
                app.hidden_activity_entry_ids_for_target(&ActivityBarContextTarget::Bar {
                    side: PanelSide::Right,
                }),
                expected
            );
        });
        let bar_blank = gpui::point(gpui::px(20.), gpui::px(300.));
        cx.simulate_mouse_down(bar_blank, MouseButton::Right, Modifiers::default());
        draw(&app, cx);
        // Floating occupies the first 30px row, followed by a 7px
        // separator. Hidden Items is the next row; if that row were omitted,
        // this click would hit the following action and dismiss the menu.
        let opener_center = gpui::point(gpui::px(100.), gpui::px(356.));
        cx.simulate_click(opener_center, Modifiers::default());
        draw(&app, cx);

        cx.update(|_, cx| {
            assert!(
                app.read(cx)
                    .shell
                    .activity_bar_context_menu()
                    .expect("default hidden tools should keep their parent menu open")
                    .move_submenu_open
            );
            app.update(cx, |app, cx| {
                for id in [
                    "networktools",
                    "gpuMonitor",
                    "ascendNpuMonitor",
                    "portsManager",
                    "servicesManager",
                ] {
                    app.show_activity_entry(id.to_string(), cx);
                }
            });
        });
        draw(&app, cx);
        cx.simulate_mouse_down(bar_blank, MouseButton::Right, Modifiers::default());
        draw(&app, cx);
        cx.simulate_click(opener_center, Modifiers::default());
        draw(&app, cx);

        cx.update(|_, cx| {
            let menu = app
                .read(cx)
                .shell
                .activity_bar_context_menu()
                .expect("disabled opener should not dismiss its menu");
            assert!(!menu.move_submenu_open);
        });

        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.hide_activity_entry("fileExplorer".to_string(), cx)
            });
        });
        draw(&app, cx);
        cx.simulate_mouse_down(bar_blank, MouseButton::Right, Modifiers::default());
        draw(&app, cx);
        cx.simulate_click(opener_center, Modifiers::default());
        draw(&app, cx);
        cx.update(|_, cx| {
            let menu = app
                .read(cx)
                .shell
                .activity_bar_context_menu()
                .expect("enabled opener should keep its parent menu open");
            assert!(menu.move_submenu_open);
        });
    }

    #[test]
    fn hidden_recovery_lists_both_rails_and_filters_invalid_entries() {
        let test_dir = TestConfigDir::new("nyaterm-activity-bar-view");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = test_app(&mut cx, test_dir.path());
        cx.update_entity(&app, |app, cx| {
            app.hide_activity_entry("fileExplorer".to_string(), cx);
            app.hide_activity_entry("aiAssistant".to_string(), cx);
            app.hide_activity_entry("gpuMonitor".to_string(), cx);

            let left = app.hidden_activity_entry_ids_for_target(&ActivityBarContextTarget::Bar {
                side: PanelSide::Left,
            });
            let right = app.hidden_activity_entry_ids_for_target(&ActivityBarContextTarget::Bar {
                side: PanelSide::Right,
            });

            // One identical recovery list on both rails, in rail-zone order.
            assert_eq!(left, right);
            assert_eq!(
                left,
                vec![
                    "fileExplorer",
                    "networktools",
                    "aiAssistant",
                    "gpuMonitor",
                    "ascendNpuMonitor",
                    "portsManager",
                    "servicesManager"
                ]
            );

            // The list has no duplicates (stale ids are filtered without
            // reordering) and both rails read the identical recovery list.
            let mut deduped = left.clone();
            deduped.dedup();
            assert_eq!(deduped, left);
        });
    }

    #[test]
    fn bar_menu_restore_dispatch_uses_the_clicked_rail() {
        let test_dir = TestConfigDir::new("nyaterm-activity-bar-cross-restore");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = test_app(&mut cx, test_dir.path());
        cx.update_entity(&app, |app, cx| app.sync_component_theme(cx));
        let host_app = app.clone();
        let (_, ref mut cx) = cx.add_window_view(move |_, _| AppHost { app: host_app });
        draw(&app, cx);
        cx.update_entity(&app, |app, cx| {
            app.hide_activity_entry("aiAssistant".to_string(), cx);
        });
        draw(&app, cx);
        cx.simulate_mouse_down(
            gpui::point(gpui::px(20.), gpui::px(300.)),
            MouseButton::Right,
            Modifiers::default(),
        );
        draw(&app, cx);
        // The left-rail blank-space menu records the clicked side and offers
        // the right-rail entry in its Hidden Items list.
        cx.update_entity(&app, |app, _| {
            let menu = app
                .shell
                .activity_bar_context_menu()
                .expect("bar context menu should be open");
            assert!(matches!(
                menu.target,
                ActivityBarContextTarget::Bar {
                    side: PanelSide::Left
                }
            ));
            assert!(
                app.hidden_activity_entry_ids_for_target(&menu.target)
                    .contains(&"aiAssistant".to_string())
            );
        });
        // The dispatch an overlay row click performs (restore_hidden_activity_entry_from_menu
        // is the on_click body) restores the icon onto the clicked rail
        // without opening any panel.
        cx.update_entity(&app, |app, cx| {
            app.restore_hidden_activity_entry_from_menu("aiAssistant".to_string(), cx);
        });
        app.read_with(cx, |app, _| {
            let layout = app.shell.activity_bar_layout();
            assert_eq!(layout.side_for_entry("aiAssistant"), Some(PanelSide::Left));
            assert!(!layout.is_hidden("aiAssistant"));
            assert!(
                app.activity_entries_for_zone(ActivityBarZone::LeftTop)
                    .iter()
                    .any(|entry| entry.persistence_id() == "aiAssistant")
            );
            assert_eq!(app.shell.panels.active_right, None);
            assert_eq!(app.shell.panels.active_left, None);
        });
    }

    #[test]
    fn activity_entry_released_outside_preserves_every_zone() {
        let test_dir = TestConfigDir::new("nyaterm-activity-external-drop");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = test_app(&mut cx, test_dir.path());
        app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
        let host_app = app.clone();
        let (_, ref mut cx) = cx.add_window_view(move |_, _| AppHost { app: host_app });
        draw(&app, cx);
        let zones = [
            ActivityBarZone::LeftTop,
            ActivityBarZone::LeftBottom,
            ActivityBarZone::RightTop,
            ActivityBarZone::RightBottom,
        ];
        let before = app.read_with(cx, |app, _| {
            zones.map(|zone| app.activity_entries_for_zone(zone))
        });
        let source = gpui::point(gpui::px(20.), gpui::px(22.));
        let outside = gpui::point(gpui::px(-30.), gpui::px(22.));
        cx.simulate_mouse_down(source, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(outside, MouseButton::Left, Modifiers::default());
        cx.read(|cx| assert!(cx.has_active_drag()));
        cx.simulate_mouse_up(outside, MouseButton::Left, Modifiers::default());
        cx.read(|cx| assert!(!cx.has_active_drag()));
        app.read_with(cx, |app, _| {
            assert_eq!(
                zones.map(|zone| app.activity_entries_for_zone(zone)),
                before
            );
        });
    }

    #[test]
    fn labeled_rail_widens_and_fits_short_labels_without_mid_word_breaks() {
        nyaterm_i18n::preload().unwrap();
        let test_dir = TestConfigDir::new("nyaterm-activity-short-labels");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = test_app(&mut cx, test_dir.path());
        app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
        let host_app = app.clone();
        let (_, ref mut cx) = cx.add_window_view(move |_, _| AppHost { app: host_app });
        draw(&app, cx);

        app.read_with(cx, |app, _| {
            assert_eq!(
                app.workspace_activity_bar_width(crate::features::runtime_jobs::ActivitySide::Left),
                40.
            );
        });
        cx.update(|_, cx| {
            app.update(cx, |app, cx| app.toggle_activity_bar_labels(cx));
        });
        draw(&app, cx);
        app.read_with(cx, |app, _| {
            assert_eq!(
                app.workspace_activity_bar_width(crate::features::runtime_jobs::ActivitySide::Left),
                56.
            );
        });

        let entries = [
            crate::models::ActivityBarEntry::Panel(crate::models::NavItem::Transfers),
            crate::models::ActivityBarEntry::Panel(crate::models::NavItem::Notes),
            crate::models::ActivityBarEntry::Panel(crate::models::NavItem::Tunnels),
            crate::models::ActivityBarEntry::Panel(crate::models::NavItem::SecurityAuth),
            crate::models::ActivityBarEntry::Panel(crate::models::NavItem::NetworkTools),
            crate::models::ActivityBarEntry::Panel(crate::models::NavItem::SyncBackupHistory),
            crate::models::ActivityBarEntry::Panel(crate::models::NavItem::Plugins),
            crate::models::ActivityBarEntry::Panel(crate::models::NavItem::Settings),
            crate::models::ActivityBarEntry::Panel(crate::models::NavItem::Connections),
            crate::models::ActivityBarEntry::Panel(crate::models::NavItem::AiAssistant),
            crate::models::ActivityBarEntry::Panel(crate::models::NavItem::ActiveSessions),
            crate::models::ActivityBarEntry::Panel(crate::models::NavItem::CommandHistory),
            crate::models::ActivityBarEntry::Panel(crate::models::NavItem::Stats),
            crate::models::ActivityBarEntry::Panel(crate::models::NavItem::GpuMonitor),
            crate::models::ActivityBarEntry::Panel(crate::models::NavItem::AscendNpuMonitor),
            crate::models::ActivityBarEntry::Panel(crate::models::NavItem::Processes),
            crate::models::ActivityBarEntry::Panel(crate::models::NavItem::Docker),
            crate::models::ActivityBarEntry::Panel(crate::models::NavItem::Ports),
            crate::models::ActivityBarEntry::Panel(crate::models::NavItem::Services),
            crate::models::ActivityBarEntry::QuickCommands,
            crate::models::ActivityBarEntry::CommandSend,
            crate::models::ActivityBarEntry::Recording,
            crate::models::ActivityBarEntry::Lock,
        ];

        cx.update(|window, _| {
            let font_size =
                nyaterm_ui::typography::UI_RAIL_LABEL_REMS.to_pixels(window.rem_size());
            // 1px rail hairline border + 2px horizontal padding on each side.
            let standard_inner_w =
                nyaterm_ui::sizing::UiMetrics::default().activity_bar_width(true) - 5.;
            let compact_inner_w =
                nyaterm_ui::sizing::UiMetrics::new(nyaterm_ui::sizing::UiDensity::Compact)
                    .activity_bar_width(true)
                    - 5.;

            let measure = |text: &str| {
                let mut style = window.text_style();
                style.font_weight = gpui::FontWeight::MEDIUM;
                let run = style.to_run(text.len());
                f32::from(
                    window
                        .text_system()
                        .shape_line(text.to_owned().into(), font_size, &[run], None)
                        .width,
                )
            };

            for entry in entries {
                let key = entry.short_label_i18n_key();
                let zh = nyaterm_i18n::t!(key, locale = "zh-CN");
                assert_ne!(zh.as_ref(), key);
                assert!(
                    measure(&zh) <= compact_inner_w,
                    "zh-CN short label {zh:?} ({}px) should fit on one line inside compact rail ({compact_inner_w}px)",
                    measure(&zh)
                );

                let en = nyaterm_i18n::t!(key, locale = "en");
                assert_ne!(en.as_ref(), key);
                for word in en.split_whitespace() {
                    assert!(
                        measure(word) <= compact_inner_w && measure(word) <= standard_inner_w,
                        "en word {word:?} in {en:?} ({}px) must not break mid-word inside compact rail ({compact_inner_w}px)",
                        measure(word)
                    );
                }
            }
        });
    }

    fn drag_bounds(
        cx: &mut VisualTestContext,
        id: &'static str,
    ) -> (gpui::Point<gpui::Pixels>, gpui::Point<gpui::Pixels>) {
        let bounds = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("{id} icon should be rendered"));
        (
            gpui::point(
                bounds.center().x,
                bounds.origin.y + bounds.size.height * 0.25,
            ),
            gpui::point(
                bounds.center().x,
                bounds.origin.y + bounds.size.height * 0.75,
            ),
        )
    }

    fn start_drag(
        app: &Entity<NyaTermApp>,
        cx: &mut VisualTestContext,
        id: &'static str,
    ) -> gpui::Point<gpui::Pixels> {
        let center = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("{id} icon should be rendered"))
            .center();
        cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
        // Exceed GPUI's drag threshold while remaining inside the source.
        // Activation consumes this motion before target hover tracking starts.
        let jitter = gpui::point(center.x, center.y + px(4.));
        cx.simulate_mouse_move(jitter, MouseButton::Left, Modifiers::default());
        draw(app, cx);
        cx.read(|cx| assert!(cx.has_active_drag()));
        jitter
    }

    fn visible_left_top(app: &Entity<NyaTermApp>, cx: &mut VisualTestContext) -> Vec<String> {
        app.read_with(cx, |app, _| {
            app.activity_entries_for_zone(ActivityBarZone::LeftTop)
                .iter()
                .map(|entry| entry.persistence_id().to_string())
                .collect()
        })
    }

    #[test]
    fn drag_lower_half_of_last_icon_appends_to_zone_end() {
        let test_dir = TestConfigDir::new("nyaterm-activity-drag-append");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = test_app(&mut cx, test_dir.path());
        app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
        let host_app = app.clone();
        let (_, ref mut cx) = cx.add_window_view(move |_, _| AppHost { app: host_app });
        draw(&app, cx);
        // Visible default rail: fileExplorer, notes, network, securityAuth.
        start_drag(&app, cx, "activity-fileExplorer");
        let (_, last_lower) = drag_bounds(cx, "activity-securityAuth");
        // Hovering the lower half records the pending "insert after" slot.
        cx.simulate_mouse_move(last_lower, MouseButton::Left, Modifiers::default());
        draw(&app, cx);
        app.read_with(cx, |app, _| {
            let target = app
                .shell
                .activity_bar_drop_target()
                .expect("pending drop half should be recorded");
            assert_eq!(target.zone, ActivityBarZone::LeftTop);
            assert_eq!(target.index, 3);
            assert!(target.after);
            assert!(target.bounds.contains(&last_lower));
        });
        cx.simulate_mouse_up(last_lower, MouseButton::Left, Modifiers::default());
        draw(&app, cx);
        assert_eq!(
            visible_left_top(&app, cx),
            ["notes", "network", "securityAuth", "fileExplorer"]
        );
        app.read_with(cx, |app, _| {
            assert!(app.shell.activity_bar_drop_target().is_none());
        });
        // The first icon's upper half still means "insert before": the next
        // drag puts securityAuth back at the very front.
        start_drag(&app, cx, "activity-securityAuth");
        let (notes_upper, _) = drag_bounds(cx, "activity-notes");
        cx.simulate_mouse_move(notes_upper, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(notes_upper, MouseButton::Left, Modifiers::default());
        draw(&app, cx);
        assert_eq!(
            visible_left_top(&app, cx),
            ["securityAuth", "notes", "network", "fileExplorer"]
        );
    }

    #[test]
    fn drag_middle_lower_half_inserts_after_that_icon() {
        let test_dir = TestConfigDir::new("nyaterm-activity-drag-middle");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = test_app(&mut cx, test_dir.path());
        app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
        let host_app = app.clone();
        let (_, ref mut cx) = cx.add_window_view(move |_, _| AppHost { app: host_app });
        draw(&app, cx);
        start_drag(&app, cx, "activity-fileExplorer");
        let (_, notes_lower) = drag_bounds(cx, "activity-notes");
        cx.simulate_mouse_move(notes_lower, MouseButton::Left, Modifiers::default());
        draw(&app, cx);
        app.read_with(cx, |app, _| {
            let target = app
                .shell
                .activity_bar_drop_target()
                .expect("pending drop half should be recorded");
            assert_eq!(target.index, 1);
            assert!(target.after);
        });
        cx.simulate_mouse_up(notes_lower, MouseButton::Left, Modifiers::default());
        draw(&app, cx);
        assert_eq!(
            visible_left_top(&app, cx),
            ["notes", "fileExplorer", "network", "securityAuth"]
        );
    }

    #[test]
    fn drop_on_icon_without_matching_pending_half_inserts_before() {
        for stale_target in [
            None,
            Some((ActivityBarZone::LeftTop, 2)),
            Some((ActivityBarZone::RightTop, 3)),
        ] {
            let test_dir = TestConfigDir::new("nyaterm-activity-drag-stale");
            let mut cx = TestAppContext::single();
            let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
            let app = test_app(&mut cx, test_dir.path());
            app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
            let host_app = app.clone();
            let (_, ref mut cx) = cx.add_window_view(move |_, _| AppHost { app: host_app });
            draw(&app, cx);
            start_drag(&app, cx, "activity-fileExplorer");
            let (auth_upper, _) = drag_bounds(cx, "activity-securityAuth");
            cx.simulate_mouse_move(auth_upper, MouseButton::Left, Modifiers::default());
            draw(&app, cx);
            // Replace the valid hover immediately before release, without a
            // move that could overwrite the missing or mismatched record.
            cx.update(|_, cx| {
                app.update(cx, |app, _| {
                    let bounds = app.shell.activity_bar_drop_target().unwrap().bounds;
                    app.shell
                        .set_activity_bar_drop_target(stale_target.map(|(zone, index)| {
                            ActivityBarDropTarget {
                                zone,
                                index,
                                after: true,
                                bounds,
                            }
                        }));
                });
            });
            cx.simulate_mouse_up(auth_upper, MouseButton::Left, Modifiers::default());
            draw(&app, cx);
            assert_eq!(
                visible_left_top(&app, cx),
                ["notes", "network", "fileExplorer", "securityAuth"],
                "missing or mismatched target {stale_target:?} must insert before"
            );
            app.read_with(cx, |app, _| {
                assert!(app.shell.activity_bar_drop_target().is_none());
            });
        }
    }

    #[test]
    fn zone_end_strip_still_appends_as_fallback() {
        let test_dir = TestConfigDir::new("nyaterm-activity-drag-zone-end");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = test_app(&mut cx, test_dir.path());
        app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
        let host_app = app.clone();
        let (_, ref mut cx) = cx.add_window_view(move |_, _| AppHost { app: host_app });
        draw(&app, cx);
        start_drag(&app, cx, "activity-fileExplorer");
        let (_, auth_lower) = drag_bounds(cx, "activity-securityAuth");
        cx.simulate_mouse_move(auth_lower, MouseButton::Left, Modifiers::default());
        draw(&app, cx);
        app.read_with(cx, |app, _| {
            assert!(app.shell.activity_bar_drop_target().unwrap().after);
        });
        // The 8px end-of-zone strip sits directly below the last icon of the
        // top zone; it has no debug selector so anchor on that icon.
        let last_icon = cx
            .debug_bounds("activity-securityAuth")
            .expect("securityAuth icon should be rendered");
        let strip = gpui::point(
            last_icon.center().x,
            last_icon.origin.y + last_icon.size.height + px(4.),
        );
        cx.simulate_mouse_move(strip, MouseButton::Left, Modifiers::default());
        draw(&app, cx);
        app.read_with(cx, |app, _| {
            assert!(
                app.shell.activity_bar_drop_target().is_none(),
                "leaving the icon bounds must clear the pending half"
            );
        });
        cx.simulate_mouse_up(strip, MouseButton::Left, Modifiers::default());
        draw(&app, cx);
        assert_eq!(
            visible_left_top(&app, cx),
            ["notes", "network", "securityAuth", "fileExplorer"]
        );
    }

    #[test]
    fn menu_close_clears_any_pending_drop_half() {
        let test_dir = TestConfigDir::new("nyaterm-activity-drag-menu-close");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = test_app(&mut cx, test_dir.path());
        app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
        let host_app = app.clone();
        let (_, ref mut cx) = cx.add_window_view(move |_, _| AppHost { app: host_app });
        draw(&app, cx);
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.shell
                    .set_activity_bar_drop_target(Some(ActivityBarDropTarget {
                        zone: ActivityBarZone::LeftTop,
                        index: 1,
                        after: true,
                        bounds: gpui::Bounds {
                            origin: gpui::point(px(0.), px(0.)),
                            size: gpui::size(px(100.), px(100.)),
                        },
                    }));
                app.close_activity_bar_context_menu(cx);
            });
        });
        app.read_with(cx, |app, _| {
            assert!(app.shell.activity_bar_drop_target().is_none());
        });
    }

    #[test]
    fn cancelled_drag_clears_half_before_the_next_quick_drop() {
        for reason in [
            None,
            Some(PointerCancelReason::CaptureLost),
            Some(PointerCancelReason::CancelMode),
        ] {
            let test_dir = TestConfigDir::new("nyaterm-activity-drag-cancel");
            let mut cx = TestAppContext::single();
            let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
            let app = test_app(&mut cx, test_dir.path());
            app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
            let host_app = app.clone();
            let (_, ref mut cx) = cx.add_window_view(move |_, _| AppHost { app: host_app });
            draw(&app, cx);
            start_drag(&app, cx, "activity-fileExplorer");
            let (auth_upper, auth_lower) = drag_bounds(cx, "activity-securityAuth");
            cx.simulate_mouse_move(auth_lower, MouseButton::Left, Modifiers::default());
            draw(&app, cx);
            app.read_with(cx, |app, _| {
                assert!(app.shell.activity_bar_drop_target().unwrap().after);
            });
            if let Some(reason) = reason {
                cx.update(|window, cx| {
                    window.dispatch_event(PointerCancelEvent { reason }.to_platform_input(), cx);
                });
            } else {
                cx.simulate_keystrokes("escape");
            }
            cx.read(|cx| assert!(!cx.has_active_drag()));
            app.read_with(cx, |app, _| {
                assert!(app.shell.activity_bar_drop_target().is_none());
            });
            cx.simulate_mouse_up(auth_lower, MouseButton::Left, Modifiers::default());
            draw(&app, cx);
            let source = cx.debug_bounds("activity-network").unwrap().center();
            cx.simulate_mouse_down(source, MouseButton::Left, Modifiers::default());
            // Release after the activation motion, before another move can
            // record the new target half. The cancelled gesture must not leak.
            cx.simulate_mouse_move(auth_upper, MouseButton::Left, Modifiers::default());
            cx.read(|cx| assert!(cx.has_active_drag()));
            draw(&app, cx);
            cx.simulate_mouse_up(auth_upper, MouseButton::Left, Modifiers::default());
            draw(&app, cx);
            assert_eq!(
                visible_left_top(&app, cx),
                ["fileExplorer", "notes", "network", "securityAuth"]
            );
        }
    }

    #[test]
    fn starting_a_new_drag_discards_a_previous_half() {
        let test_dir = TestConfigDir::new("nyaterm-activity-drag-start");
        let mut cx = TestAppContext::single();
        let _test_app_cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = test_app(&mut cx, test_dir.path());
        app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
        let host_app = app.clone();
        let (_, ref mut cx) = cx.add_window_view(move |_, _| AppHost { app: host_app });
        draw(&app, cx);
        let bounds = cx.debug_bounds("activity-securityAuth").unwrap();
        cx.update(|_, cx| {
            app.update(cx, |app, _| {
                app.shell
                    .set_activity_bar_drop_target(Some(ActivityBarDropTarget {
                        zone: ActivityBarZone::LeftTop,
                        index: 3,
                        after: true,
                        bounds,
                    }));
            });
        });
        start_drag(&app, cx, "activity-network");
        app.read_with(cx, |app, _| {
            assert!(app.shell.activity_bar_drop_target().is_none());
        });
    }
}
